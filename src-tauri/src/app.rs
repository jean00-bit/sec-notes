//! App state, Tauri commands, windows, folder watcher and the lock/geometry pollers.
//!
//! Locking rules: the state mutex is never held while calling `hyprctl`, decrypting,
//! scanning the folder, writing `local.json` or waiting for the UI, and never across an
//! `.await` (every command does its work inside `spawn_blocking`).
use crate::crypto::SecretKey;
use crate::hypr::{LIST_TITLE, NOTE_TITLE_PREFIX};
#[cfg(not(windows))]
use crate::hypr;
use crate::local::{self, Geometry, LocalState};
use crate::note::{new_note_id, Color, Note};
use crate::sanitize::{preview_text, sanitize_html};
use crate::store::{self, Hash, SaveOutcome, WatchHandle};
use crate::vault::{self, FolderState};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
#[cfg(not(windows))]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Listener, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use zeroize::Zeroize;

pub const UNLOCK_LABEL: &str = "unlock";
pub const UNLOCK_TITLE: &str = "Sec Notes — desbloquear";
pub const LIST_LABEL: &str = "lista";
pub const NOTE_LABEL_PREFIX: &str = "note-";

pub const EV_NOTAS_MUDARAM: &str = "notas-mudaram";
pub const EV_SALVAR_AGORA: &str = "salvar-agora";
pub const EV_SALVO: &str = "salvo";
/// Note windows opened or closed: the list refreshes its "aberta" flags.
pub const EV_JANELAS_MUDARAM: &str = "janelas-mudaram";

const MSG_BLOQUEADO: &str = "Bloqueado";
const MSG_ALTERADA: &str = "Esta nota foi alterada em outro PC. Abra-a de novo antes de excluir.";
const MSG_SEM_PASTA: &str = "Nenhuma pasta escolhida";
const MSG_INTERNO: &str = "Erro interno";

const LOCK_POLL: Duration = Duration::from_secs(2);
const GEOMETRY_POLL: Duration = Duration::from_secs(3);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(1);
#[cfg(not(windows))]
const PLACE_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(not(windows))]
const PLACE_STEP: Duration = Duration::from_millis(30);
/// Size of a new note window.
const NOTE_SIZE: (i32, i32) = (300, 300);
/// Size of the list window.
const LIST_SIZE: (f64, f64) = (380.0, 560.0);
/// `store::scan`/`store::read` refuse files over 1 MiB; keep the plaintext JSON well under it.
const MAX_NOTE_JSON: usize = 1024 * 1024 - 4096;

// ---------------------------------------------------------------------------------------
// Pure helpers (unit tested)
// ---------------------------------------------------------------------------------------

pub fn geometry_changed(old: Option<&Geometry>, new: &Geometry) -> bool {
    old != Some(new)
}

/// Key used for local geometry and window titles. Canonical logical filenames are ID.note.
pub fn file_key(file: &str) -> String {
    file.strip_suffix(".note").unwrap_or(file).to_string()
}

/// `note-<id>` for the main file (`<id>.note`); `note-<id>-<8 hex>` for any other file with
/// that id (conflict copies). The suffix is the first 8 hex chars of sha256(file name) rather
/// than of the file stem: Drive copies are named `<id> (1).note`, `<id> (2).note`, whose stems
/// all start with the id and contain characters not allowed in labels.
pub fn note_label(id: &str, file: &str) -> String {
    if file_key(file) == id {
        format!("{NOTE_LABEL_PREFIX}{id}")
    } else {
        let h = Sha256::digest(file.as_bytes());
        format!("{NOTE_LABEL_PREFIX}{id}-{}", &hex::encode(h)[..8])
    }
}

/// `Sec Notes · nota <short key>`, shown in Omarchy's bar. The short key is the first 8
/// characters of the note id plus whatever follows the id in the file stem, so a Drive copy
/// `<id> (1).note` still gets its own title (`… nota 01234567 (1)`). A stem that does not
/// start with a 32-hex id is used whole.
pub fn note_title(file: &str) -> String {
    title_for_key(&file_key(file))
}

fn title_for_key(key: &str) -> String {
    let short = match key.get(..32) {
        Some(id) if id.bytes().all(|b| b.is_ascii_hexdigit()) => format!("{}{}", &key[..8], &key[32..]),
        _ => key.to_string(),
    };
    format!("{NOTE_TITLE_PREFIX}{short}")
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn note_url(file: &str, id: &str) -> String {
    format!("note.html?file={}&id={}", percent_encode(file), percent_encode(id))
}

/// Validate the editor ID and its last observed hash. The store uses the stable ID and
/// bumps the latest stored edit time; a stale hash no longer creates a duplicate.
pub fn save_expectation(
    base: Option<&str>,
    lido: Option<(&str, i64)>,
    id: &str,
    now: i64,
) -> Result<(Option<Hash>, i64), String> {
    let expected = base.and_then(|b| hex::decode(b).ok()).and_then(|v| <Hash>::try_from(v).ok());
    match lido {
        Some((lid, _)) if lid != id => Err("Nota inválida".into()),
        Some((_, criada_em)) => Ok((expected, criada_em)),
        None => Ok((expected, now)),
    }
}

/// Updates `abertas` from parsed `hyprctl clients` for note windows this run has open
/// (`open_keys`). True if anything changed.
pub fn merge_geometries(
    abertas: &mut BTreeMap<String, Geometry>,
    clients: &[(String, String, Geometry)],
    open_keys: &HashSet<String>,
) -> bool {
    // Titles are shortened, so map them back through the open keys. Two open notes whose ids
    // share the first 8 characters would have the same title: their geometry is not tracked.
    let mut by_title: HashMap<String, Option<&str>> = HashMap::new();
    for key in open_keys {
        by_title
            .entry(title_for_key(key))
            .and_modify(|k| *k = None)
            .or_insert(Some(key.as_str()));
    }
    let mut changed = false;
    for (title, _addr, g) in clients {
        let Some(&Some(key)) = by_title.get(title.as_str()) else { continue };
        if geometry_changed(abertas.get(key), g) {
            abertas.insert(key.to_string(), g.clone());
            changed = true;
        }
    }
    changed
}

pub fn lock_transition(prev: Option<bool>, now: Option<bool>) -> bool {
    now == Some(true) && prev != Some(true)
}

pub fn validate_new_password(senha: &str, confirmacao: &str) -> Result<(), String> {
    if senha != confirmacao {
        return Err("As senhas não conferem".into());
    }
    if senha.chars().count() < 8 {
        return Err("A senha precisa ter pelo menos 8 caracteres".into());
    }
    Ok(())
}

pub fn pasta_estado_str(s: Option<FolderState>) -> &'static str {
    match s {
        None => "none",
        Some(FolderState::Missing) => "missing",
        Some(FolderState::Empty) => "empty",
        Some(FolderState::HasVault) => "has_vault",
        Some(FolderState::NotEmptyNoVault) => "not_empty_no_vault",
        Some(FolderState::VaultLookalike) => "vault_lookalike",
    }
}

pub fn parse_color(s: &str) -> Result<Color, String> {
    match s {
        "verde" => Ok(Color::Verde),
        "amarelo" => Ok(Color::Amarelo),
        "vermelho" => Ok(Color::Vermelho),
        "azul" => Ok(Color::Azul),
        _ => Err("Cor inválida".into()),
    }
}

pub fn hash_for_delete(hashes: &HashMap<String, Hash>, file: &str) -> Result<Hash, String> {
    hashes.get(file).copied().ok_or_else(|| MSG_ALTERADA.to_string())
}

/// Step between notes that would open on the same spot.
const CASCADE_STEP: i32 = 30;

/// `target` moved down and right in `CASCADE_STEP`s until no window in `others` (same
/// workspace) sits on the same spot, so notes do not open exactly on top of each other.
/// Back to the monitor's top-left corner when a step would leave `monitor` `(x, y, w, h)`.
pub fn cascade(target: &Geometry, others: &[Geometry], monitor: Option<(i32, i32, i32, i32)>) -> Geometry {
    let mut g = target.clone();
    for _ in 0..16 {
        let busy = others.iter().any(|o| {
            o.workspace == g.workspace
                && (o.x - g.x).abs() < CASCADE_STEP / 2
                && (o.y - g.y).abs() < CASCADE_STEP / 2
        });
        if !busy {
            break;
        }
        g.x += CASCADE_STEP;
        g.y += CASCADE_STEP;
        if let Some((mx, my, mw, mh)) = monitor {
            if g.x + g.w > mx + mw || g.y + g.h > my + mh {
                g.x = mx + CASCADE_STEP;
                g.y = my + CASCADE_STEP;
            }
        }
    }
    g
}

/// Top-left for a note of `note_wh` beside the list `(x, y, w, h)`, on `monitor` `(x, y, w, h)`
/// (layout coordinates). Right of the list if it fits, else left of it, else 40 px into the list.
/// y is the list's y.
pub fn beside_list(list: (i32, i32, i32, i32), note_wh: (i32, i32), monitor: (i32, i32, i32, i32)) -> (i32, i32) {
    const GAP: i32 = 12;
    let (lx, ly, lw, _) = list;
    let (nw, _) = note_wh;
    let (mx, _, mw, _) = monitor;
    let right = lx + lw + GAP;
    if right + nw <= mx + mw {
        return (right, ly);
    }
    let left = lx - nw - GAP;
    if left >= mx {
        return (left, ly);
    }
    (lx + 40, ly)
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ---------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------

/// Id and creation time of a file this run last read or wrote. The expected hash for a save
/// is NOT kept here: it travels with the editor (`base`, see `save_expectation`), because a
/// read the editor discarded must not count as read.
#[derive(Clone)]
struct Lido {
    id: String,
    criada_em: i64,
}

#[derive(Default)]
pub struct AppState {
    /// `Arc` so commands can use the key without holding the mutex; dropping the last `Arc`
    /// zeroizes and munlocks it (`SecretKey: Drop`).
    key: Option<Arc<SecretKey>>,
    dir: Option<PathBuf>,
    /// Last hash seen per file (scan, read or save). Used by `excluir_nota`.
    hashes: HashMap<String, Hash>,
    lidos: HashMap<String, Lido>,
    /// One-use summaries from unlock, with the watcher flag that invalidates them.
    primeira_lista: Option<(Lista, Arc<AtomicBool>)>,
    local: LocalState,
    // Only windows open at lock get their old desktop back, once per unlock.
    #[cfg(not(windows))]
    locked_list: Option<Geometry>,
    #[cfg(not(windows))]
    locked_notes: HashSet<String>,
    local_writable: bool,
    watcher: Option<WatchHandle>,
    locking: bool,
    /// Bumped on every unlock and lock; pollers and in-flight commands from an older
    /// generation stop or discard their results.
    generation: u64,
    /// Open note windows: label -> file.
    janelas: HashMap<String, String>,
}

pub struct Shared {
    state: Mutex<AppState>,
    /// Serializes `local.json` writes so a stale snapshot can never land last.
    save_local_lock: Mutex<()>,
    // Serialize note creation/placement, independently of the state and save locks.
    open_lock: Mutex<()>,
    /// Set in `setup` (`init_data_dir`), i.e. only in the primary instance: a second launch
    /// is exited by the single-instance plugin before setup and creates nothing.
    data_dir: OnceLock<PathBuf>,
}

impl Shared {
    /// Loads `local.json` (an existing but unreadable file disables writes for this run)
    /// and prepares the per-run webview data directory.
    pub fn init() -> Shared {
        local::migrate_old_config();
        let (local, local_writable) = match local::load_local_from(&local::local_path()) {
            Ok(s) => (s, true),
            Err(e) => {
                eprintln!(
                    "sec-notes: local.json existe mas não pôde ser lido ({}); não será regravado nesta execução",
                    e.kind()
                );
                (LocalState::default(), false)
            }
        };
        Shared {
            state: Mutex::new(AppState { local, local_writable, ..Default::default() }),
            save_local_lock: Mutex::new(()),
            open_lock: Mutex::new(()),
            data_dir: OnceLock::new(),
        }
    }
}

/// Called from `setup`, before any window is created.
pub fn init_data_dir(app: &AppHandle) {
    let _ = app.state::<Shared>().data_dir.set(prepare_data_dir());
}

fn data_dir(app: &AppHandle) -> PathBuf {
    app.state::<Shared>().data_dir.get_or_init(prepare_data_dir).clone()
}

fn lock_ignoring_poison<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn st(app: &AppHandle) -> MutexGuard<'_, AppState> {
    lock_ignoring_poison(&app.state::<Shared>().inner().state)
}

#[cfg(not(windows))]
fn data_base_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("sec-notes")
}

#[cfg(windows)]
fn data_base_dir() -> PathBuf {
    std::env::temp_dir().join("sec-notes")
}

/// `$XDG_RUNTIME_DIR/sec-notes/<pid>` (tmpfs). Also removes directories left by runs
/// that were killed (their pid no longer exists).
fn prepare_data_dir() -> PathBuf {
    let base = data_base_dir();
    #[cfg(not(windows))]
    if let Ok(rd) = std::fs::read_dir(&base) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.parse::<u32>().is_ok() && !Path::new("/proc").join(&name).exists() {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let dir = base.join(std::process::id().to_string());
    if let Err(e) = local::create_private_dir(&dir) {
        eprintln!("sec-notes: não foi possível criar o diretório temporário do webview ({})", e.kind());
    }
    dir
}

fn persist_local(app: &AppHandle) {
    let _ = save_preferences(app);
}

fn save_preferences(app: &AppHandle) -> bool {
    let shared = app.state::<Shared>();
    let _g = lock_ignoring_poison(&shared.save_local_lock);
    let snap = {
        let s = lock_ignoring_poison(&shared.state);
        if !s.local_writable { return false; }
        s.local.clone()
    };
    if let Err(e) = local::save_local(&snap) {
        eprintln!("sec-notes: não foi possível gravar local.json ({})", e.kind());
        return false;
    }
    true
}

/// Key, folder and generation, or "Bloqueado". While a lock is in progress only the
/// flush (`salvar_nota`, `during_lock = true`) may still use the key.
fn unlocked(app: &AppHandle, during_lock: bool) -> Result<(Arc<SecretKey>, PathBuf, u64), String> {
    let s = st(app);
    match (&s.key, &s.dir) {
        (Some(k), Some(d)) if during_lock || !s.locking => Ok((k.clone(), d.clone(), s.generation)),
        _ => Err(MSG_BLOQUEADO.into()),
    }
}

fn is_unlocked(app: &AppHandle) -> bool {
    st(app).key.is_some()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|_| MSG_INTERNO.to_string())?
}

// ---------------------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------------------

fn builder<'a>(app: &'a AppHandle, label: &str, url: &str) -> tauri::Result<WebviewWindowBuilder<'a, tauri::Wry, AppHandle>> {
    let b = WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()));
    #[cfg(not(windows))]
    let b = b
        // All windows share one WebKit context whose data directory is the per-run tmpfs
        // directory (removed on exit), so nothing reaches the disk. Sharing it makes new
        // windows much cheaper than a fresh ephemeral context (and network process) each.
        .data_directory(data_dir(app))
        // Transparent surface: style.css paints a translucent background, so Hyprland's blur
        // shows through while the text stays opaque.
        .transparent(true)
        // The current theme is set before the page's first paint (no flash of the fallback
        // colors); tema.js applies it.
        .initialization_script(theme_script());
    #[cfg(windows)]
    let b = {
        // One data directory per window. Tauri keys its WebView context store by data
        // directory and registers the `tauri://` scheme only on the first webview of each
        // key, but `incognito` gives every webview a fresh ephemeral context. With a shared
        // key the second window has no `tauri://` handler and shows "The URL can't be shown".
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        b.incognito(true)
            .data_directory(data_dir(app).join(format!("w{n}")))
            // Transparent surface, as on Linux: style.css `.vidro` paints translucent
            // backgrounds and the desktop shows through (no blur behind it on Windows).
            .transparent(true)
            // No taskbar button: the app lives in the tray icon only (this also leaves the
            // windows out of Alt+Tab).
            .skip_taskbar(true)
    };
    // Every window carries the app icon (icons/icon.png, embedded at build time). The dock
    // and the launcher find the app by the window class `sec-notes` (sec-notes.desktop).
    match app.default_window_icon() {
        Some(icon) => b.icon(icon.clone()),
        None => Ok(b),
    }
}

#[cfg(not(windows))]
fn theme_script() -> String {
    let tema = serde_json::to_string(&crate::theme::load_tema()).unwrap_or_else(|_| "null".into());
    format!("window.__SEC_NOTES_TEMA__ = {tema};")
}

#[cfg(not(windows))]
fn hypr_address(title: &str) -> Option<String> {
    let clients = hypr::hyprctl_json(&["clients"])?;
    hypr::parse_clients(&clients, &HashMap::new(), title)
        .into_iter()
        .find(|(t, _, _)| t == title)
        .map(|(_, a, _)| a)
}

fn bring_to_front(w: &WebviewWindow, _title: &str) {
    let _ = w.show();
    let _ = w.unminimize();
    #[cfg(not(windows))]
    if hypr_address(_title).is_some_and(|a| hypr::focus_window(&a)) {
        return;
    }
    let _ = w.set_focus();
}

pub fn open_unlock(app: &AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(UNLOCK_LABEL) {
        bring_to_front(&w, UNLOCK_TITLE);
        return Ok(());
    }
    builder(app, UNLOCK_LABEL, "unlock.html")
        .and_then(|b| {
            b.title(UNLOCK_TITLE)
                .inner_size(420.0, 400.0)
                .center()
                .build()
        })
        .map(|_| ())
        .map_err(|_| "Não foi possível abrir a janela".to_string())
}

fn open_list(app: &AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(LIST_LABEL) {
        bring_to_front(&w, LIST_TITLE);
        return Ok(());
    }
    let b = builder(app, LIST_LABEL, "list.html").map_err(|_| "Não foi possível abrir a lista".to_string())?;
    let b = b.title(LIST_TITLE).inner_size(LIST_SIZE.0, LIST_SIZE.1).decorations(cfg!(windows));
    #[cfg(windows)]
    let b = b.center().maximized(false);
    let _w = b.build().map_err(|_| "Não foi possível abrir a lista".to_string())?;
    #[cfg(windows)]
    keep_normal(&_w, LIST_SIZE);
    Ok(())
}

/// On Windows the list and the notes came up maximized, filling the screen. They are built
/// with an explicit position and `maximized(false)`; if one still starts maximized it is
/// restored to `size` and centered.
#[cfg(windows)]
fn keep_normal(w: &WebviewWindow, size: (f64, f64)) {
    if w.is_maximized().unwrap_or(false) {
        let _ = w.unmaximize();
        let _ = w.set_size(tauri::LogicalSize::new(size.0, size.1));
        let _ = w.center();
    }
}

fn window_for_file(app: &AppHandle, file: &str) -> Option<(String, WebviewWindow)> {
    let label = st(app).janelas.iter().find(|(_, f)| f.as_str() == file).map(|(l, _)| l.clone())?;
    app.get_webview_window(&label).map(|w| (label, w))
}

/// Focuses the note's window if open, otherwise creates it and restores its geometry.
fn open_note_window(app: &AppHandle, file: &str, id: &str, generation: u64) -> Result<(), String> {
    let shared = app.state::<Shared>();
    let _opening = lock_ignoring_poison(&shared.open_lock);
    if !alive(app, generation) || st(app).locking { return Err(MSG_BLOQUEADO.into()); }
    if let Some((_, w)) = window_for_file(app, file) {
        bring_to_front(&w, &note_title(file));
        return Ok(());
    }
    let base = note_label(id, file);
    let mut label = base.clone();
    let mut n = 2;
    while app.get_webview_window(&label).is_some() {
        label = format!("{base}-{n}");
        n += 1;
    }
    let pinned = st(app).local.fixadas.contains(&file_key(file));
    #[cfg(not(windows))]
    let target = saved_hypr(app, file);
    #[cfg(not(windows))]
    pre_place(file, target.as_ref());
    let note_size = (NOTE_SIZE.0 as f64, NOTE_SIZE.1 as f64);
    let b = builder(app, &label, &note_url(file, id)).map_err(|_| "Não foi possível abrir a nota".to_string())?;
    #[cfg(windows)]
    let b = b.always_on_top(pinned);
    let b = b.title(note_title(file)).inner_size(note_size.0, note_size.1).decorations(cfg!(windows));
    // Start centered until the saved monitor or cascade position is resolved.
    #[cfg(windows)]
    let b = b.center().maximized(false);
    let _w = b.build().map_err(|_| "Não foi possível abrir a nota".to_string())?;
    #[cfg(windows)]
    keep_normal(&_w, note_size);
    {
        let mut state = st(app);
        if state.locking || state.key.is_none() || state.generation != generation {
            drop(state);
            let _ = _w.destroy();
            return Err(MSG_BLOQUEADO.into());
        }
        state.janelas.insert(label.clone(), file.to_string());
    }
    // A fast webview can request preferences before build() returns.
    let _ = app.emit_to(label.as_str(), "fixacao-inicial", pinned);
    let _ = app.emit(EV_JANELAS_MUDARAM, ());
    #[cfg(windows)]
    spawn_placement(app.clone(), file.to_string());
    #[cfg(not(windows))]
    {
        st(app).locked_notes.remove(&file_key(file));
        spawn_placement(app.clone(), Some(file.to_string()), target, generation);
    }
    #[cfg(not(windows))]
    if pinned && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        let _ = _w.set_always_on_top(true);
    }
    Ok(())
}

#[cfg(windows)]
fn saved_geometry(app: &AppHandle, file: &str) -> Option<Geometry> {
    st(app).local.saved_position(&file_key(file))
}

#[cfg(not(windows))]
fn saved_hypr(app: &AppHandle, file: &str) -> Option<Geometry> {
    let key = file_key(file);
    let (g, restore) = note_target(&st(app), &key)?;
    hypr_target(g, &hypr::hyprctl_json(&["monitors"])?, restore)
}

#[cfg(not(windows))]
fn note_target(s: &AppState, key: &str) -> Option<(Geometry, bool)> {
    let restore = s.locked_notes.contains(key) && !s.local.fixadas.contains(key);
    Some((s.local.saved_position(key)?, restore))
}

#[cfg(not(windows))]
fn hypr_target(mut g: Geometry, monitors: &str, restore: bool) -> Option<Geometry> {
    let rect = *hypr::parse_monitor_rects(monitors).get(&g.monitor)?;
    // Never restore into a minimized/special workspace. Ordinary manual opens
    // and pinned notes keep using the visible desktop on the saved monitor.
    if !restore || !hypr::valid_workspace(&g.workspace) || g.workspace.starts_with("special:") {
        let screens: Vec<serde_json::Value> = serde_json::from_str(monitors).ok()?;
        let screen = screens.iter().find(|m| m["name"].as_str() == Some(g.monitor.as_str()))?;
        g.workspace = screen["activeWorkspace"]["name"].as_str()?.to_string();
    }
    Some(crate::placement::fit(g, rect))
}

/// Reuse the pre-map target even if a poll sampled the new window in the meantime.
/// None for file indicates the list, which has no note data or pin state.
#[cfg(not(windows))]
fn spawn_placement(app: AppHandle, file: Option<String>, target: Option<Geometry>, generation: u64) {
    thread::spawn(move || {
        let title = file.as_deref().map(note_title).unwrap_or_else(|| LIST_TITLE.to_string());
        let deadline = Instant::now() + PLACE_TIMEOUT;
        loop {
            if let Some(clients) = hypr::hyprctl_json(&["clients"]) {
                let names = hypr::hyprctl_json(&["monitors"])
                    .map(|j| hypr::parse_monitor_names(&j))
                    .unwrap_or_default();
                let found = hypr::parse_clients(&clients, &names, &title)
                    .into_iter()
                    .find(|(t, _, _)| *t == title);
                if let Some((_, addr, current)) = found {
                    // The pre-placement rule has done its job for this opening.
                    let _ = hypr::clear_place_rule(&title);
                    let Some(ref file) = file else {
                        if alive(&app, generation) {
                            if let Some(g) = target.filter(|g| !same_place(&current, g)) {
                                let _ = hypr::place_window(&addr, &g);
                            }
                        }
                        return;
                    };
                    let key = file_key(file);
                    let open = || {
                        let s = st(&app);
                        s.generation == generation && !s.locking && s.key.is_some() && s.janelas.values().any(|f| f == file)
                    };
                    if !open() {
                        return;
                    }
                    let g = target.unwrap_or_else(|| {
                        let base = beside_list_target((current.w, current.h)).unwrap_or_else(|| current.clone());
                        free_spot(&base, &clients, &names, &title)
                    });
                    if !same_place(&current, &g) {
                        let _ = hypr::place_window(&addr, &g);
                    }
                    if st(&app).local.fixadas.contains(&key) && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
                        if let Err(e) = hypr::set_pinned(&title, true) {
                            st(&app).local.fixadas.remove(&key);
                            let _ = app.emit("erro-fixacao", (&file, e));
                        }
                    }
                    let geometry = g;
                    if open() {
                        st(&app).local.abertas.insert(key.clone(), geometry);
                        persist_local(&app);
                    }
                    return;
                }
            }
            if Instant::now() >= deadline {
                let _ = hypr::clear_place_rule(&title);
                return;
            }
            thread::sleep(PLACE_STEP);
        }
    });
}

/// Installs a Hyprland rule so the note window maps directly beside the list, instead of
/// showing up elsewhere and being moved. `spawn_placement` still corrects it if the rule did
/// not apply, and then neutralizes the rule.
#[cfg(not(windows))]
fn pre_place(file: &str, target: Option<&Geometry>) {
    if let Some(saved) = target {
        let _ = hypr::set_place_rule(&note_title(file), saved);
        return;
    }
    let Some(base) = beside_list_target(NOTE_SIZE) else { return };
    let title = note_title(file);
    let g = match hypr::hyprctl_json(&["clients"]) {
        Some(clients) => {
            let names = hypr::hyprctl_json(&["monitors"]).map(|j| hypr::parse_monitor_names(&j)).unwrap_or_default();
            free_spot(&base, &clients, &names, &title)
        }
        None => base,
    };
    let _ = hypr::set_place_rule(&title, &g);
}

/// `base` cascaded off the other open notes (all but the window titled `own_title`).
#[cfg(not(windows))]
fn free_spot(base: &Geometry, clients: &str, names: &HashMap<i64, String>, own_title: &str) -> Geometry {
    let others: Vec<Geometry> = hypr::parse_clients(clients, names, NOTE_TITLE_PREFIX)
        .into_iter()
        .filter(|(t, _, _)| t != own_title)
        .map(|(_, _, g)| g)
        .collect();
    let monitor = hypr::hyprctl_json(&["monitors"])
        .and_then(|j| hypr::parse_monitor_rects(&j).get(&base.monitor).copied());
    cascade(base, &others, monitor)
}


/// Same workspace, position and size.
#[cfg(not(windows))]
fn same_place(a: &Geometry, b: &Geometry) -> bool {
    a.workspace == b.workspace && (a.x, a.y, a.w, a.h) == (b.x, b.y, b.w, b.h)
}

/// Where a note of `note_wh` goes when it opens: beside the list window, on the
/// list's monitor and workspace. None if the list or its monitor is not visible to hyprctl, or
/// the list sits in a special (hidden) workspace.
#[cfg(not(windows))]
fn beside_list_target(note_wh: (i32, i32)) -> Option<Geometry> {
    let clients = hypr::hyprctl_json(&["clients"])?;
    let monitors = hypr::hyprctl_json(&["monitors"])?;
    let names = hypr::parse_monitor_names(&monitors);
    let (_, _, list) = hypr::parse_clients(&clients, &names, LIST_TITLE)
        .into_iter()
        .find(|(t, _, _)| t == LIST_TITLE)?;
    if list.workspace.starts_with("special:") {
        return None;
    }
    let mon = *hypr::parse_monitor_rects(&monitors).get(&list.monitor)?;
    let (x, y) = beside_list((list.x, list.y, list.w, list.h), note_wh, mon);
    Some(Geometry { workspace: list.workspace, monitor: list.monitor, x, y, w: note_wh.0, h: note_wh.1 })
}

/// Reads `hyprctl clients` and saves changed geometry of open notes.
#[cfg(not(windows))]
fn sync_geometries(app: &AppHandle) {
    sync_hypr(app, false);
}

#[cfg(not(windows))]
fn sync_hypr(app: &AppHandle, at_lock: bool) {
    let generation = st(app).generation;
    let Some(clients) = hypr::hyprctl_json(&["clients"]) else { return };
    let names = hypr::hyprctl_json(&["monitors"]).map(|j| hypr::parse_monitor_names(&j)).unwrap_or_default();
    let parsed = hypr::parse_clients(&clients, &names, LIST_TITLE);
    let changed = {
        let mut s = st(app);
        if s.key.is_none() || s.generation != generation || s.locking != at_lock {
            return;
        }
        let open: HashSet<String> = s.janelas.values().map(|f| file_key(f)).collect();
        if s.locking && s.local.preferencias.lembrar {
            s.locked_list = parsed.iter().find(|(t, _, _)| t == LIST_TITLE).map(|(_, _, g)| g.clone());
            s.locked_notes = open.clone();
        }
        merge_geometries(&mut s.local.abertas, &parsed, &open)
    };
    if changed {
        persist_local(app);
    }
}

#[cfg(windows)]
fn windows_geometry(window: &WebviewWindow) -> Option<Geometry> {
    if window.is_minimized().ok()? || window.is_maximized().ok()? {
        return None;
    }
    let position = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    Some(Geometry {
        workspace: String::new(),
        monitor: window.current_monitor().ok().flatten().and_then(|m| m.name().cloned()).unwrap_or_default(),
        x: position.x,
        y: position.y,
        w: i32::try_from(size.width).ok()?,
        h: i32::try_from(size.height).ok()?,
    })
}

#[cfg(windows)]
fn work_area(m: &tauri::Monitor) -> crate::placement::Rect {
    let area = m.work_area();
    (area.position.x, area.position.y, area.size.width as i32, area.size.height as i32)
}

#[cfg(windows)]
fn place_windows(w: &WebviewWindow, mut g: Geometry, rect: crate::placement::Rect) -> Result<(), String> {
    // Saved coordinates are outer positions, sizes are client pixels. Leave room for the frame.
    let frame = w.outer_size().ok().zip(w.inner_size().ok()).map(|(a, b)| {
        (a.width.saturating_sub(b.width) as i32, a.height.saturating_sub(b.height) as i32)
    }).unwrap_or_default();
    let client_area = (rect.0, rect.1, rect.2 - frame.0, rect.3 - frame.1);
    g = crate::placement::fit(g, client_area);
    w.set_position(tauri::PhysicalPosition::new(g.x, g.y)).map_err(|_| "Erro ao mover a nota")?;
    w.set_size(tauri::PhysicalSize::new(g.w as u32, g.h as u32)).map_err(|_| "Erro ao ajustar o tamanho".into())
}

#[cfg(windows)]
fn position_near_list(app: &AppHandle, w: &WebviewWindow, _file: &str) -> Result<(), String> {
    let list = app.get_webview_window(LIST_LABEL).unwrap_or_else(|| w.clone());
    let monitor = list.current_monitor().ok().flatten().ok_or("Monitor indisponível")?;
    let rect = work_area(&monitor);
    let mut target = windows_geometry(w).ok_or("Janela indisponível")?;
    if let Some(g) = windows_geometry(&list) {
        (target.x, target.y) = beside_list((g.x, g.y, g.w, g.h), (target.w, target.h), rect);
    }
    let others: Vec<_> = app.webview_windows().values()
        .filter(|other| other.label().starts_with(NOTE_LABEL_PREFIX) && other.label() != w.label())
        .filter_map(windows_geometry).collect();
    place_windows(w, cascade(&crate::placement::fit(target, rect), &others, Some(rect)), rect)
}

#[cfg(windows)]
fn spawn_placement(app: AppHandle, file: String) {
    let Some((_, w)) = window_for_file(&app, &file) else { return };
    let restored = saved_geometry(&app, &file).is_some_and(|g| {
        let monitors = w.available_monitors().unwrap_or_default();
        let monitor = monitors.iter().find(|m| {
            if g.monitor.is_empty() { crate::placement::contains(work_area(m), &g) }
            else { m.name() == Some(&g.monitor) }
        });
        monitor.is_some_and(|m| place_windows(&w, g, work_area(m)).is_ok())
    });
    if !restored { let _ = position_near_list(&app, &w, &file); }
    sync_geometries(&app);
}

#[cfg(not(windows))]
fn position_near_list(_app: &AppHandle, _w: &WebviewWindow, file: &str) -> Result<(), String> {
    let title = note_title(file);
    let clients = hypr::hyprctl_json(&["clients"]).ok_or("Hyprland indisponível")?;
    let names = hypr::hyprctl_json(&["monitors"]).map(|j| hypr::parse_monitor_names(&j)).unwrap_or_default();
    let (_, addr, current) = hypr::parse_clients(&clients, &names, &title).into_iter()
        .find(|(t, _, _)| *t == title).ok_or("Janela indisponível")?;
    let base = beside_list_target((current.w, current.h)).ok_or("Lista indisponível")?;
    let target = free_spot(&base, &clients, &names, &title);
    if !hypr::place_window(&addr, &target) { return Err("Não foi possível mover a nota.".into()); }
    Ok(())
}

#[cfg(windows)]
fn sync_geometries(app: &AppHandle) {
    let windows = st(app).janelas.clone();
    let measured: Vec<_> = windows.into_iter().filter_map(|(label, file)| {
        let window = app.get_webview_window(&label)?;
        let geometry = windows_geometry(&window)?;
        Some((label, file, geometry))
    }).collect();
    let changed = {
        let mut s = st(app);
        if s.key.is_none() { return }
        let mut changed = false;
        for (label, file, geometry) in measured {
            if s.janelas.get(&label) != Some(&file) { continue }
            let key = file_key(&file);
            if geometry_changed(s.local.abertas.get(&key), &geometry) {
                s.local.abertas.insert(key, geometry);
                changed = true;
            }
        }
        changed
    };
    if changed {
        persist_local(app);
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    #[cfg(windows)]
    if let WindowEvent::ThemeChanged(theme) = event {
        let _ = window.emit(crate::theme::EV_TEMA_MUDOU, crate::theme::windows_theme(*theme));
    }

    if !matches!(event, WindowEvent::Destroyed) || !window.label().starts_with(NOTE_LABEL_PREFIX) {
        return;
    }
    let app = window.app_handle();
    // Keep the last geometry even on an explicit close. Only deletion removes it.
    st(app).janelas.remove(window.label());
    let _ = app.emit(EV_JANELAS_MUDARAM, ());
}

pub fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        // Last window closed: exit, unless a lock is replacing the windows.
        RunEvent::ExitRequested { code: None, api, .. } => {
            if st(app).locking {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            #[cfg(windows)]
            let _ = crate::hotkeys::configure(app, false);
            let (key, watcher) = {
                let mut s = st(app);
                s.generation += 1;
                (s.key.take(), s.watcher.take())
            };
            drop(watcher);
            drop(key);
            if let Some(dir) = app.state::<Shared>().data_dir.get() {
                let _ = std::fs::remove_dir_all(dir);
                if let Some(parent) = dir.parent() {
                    let _ = std::fs::remove_dir(parent); // only if empty
                }
            }
        }
        _ => {}
    }
}

/// Second launch: bring the list forward, or the unlock window when locked.
pub fn on_second_instance(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        let _ = if is_unlocked(&app) { open_list(&app) } else { open_unlock(&app) };
    });
}

// ---------------------------------------------------------------------------------------
// Unlock / lock
// ---------------------------------------------------------------------------------------

fn post_unlock(app: &AppHandle, dir: PathBuf, key: SecretKey) -> Result<(), String> {
    let key = Arc::new(key);
    let alterada = Arc::new(AtomicBool::new(false));
    let sinal = Arc::clone(&alterada);
    let handle = app.clone();
    let watcher = match store::watch(&dir, move || {
        sinal.store(true, Ordering::Release);
        let _ = handle.emit(EV_NOTAS_MUDARAM, ());
    }) {
        Ok(w) => Some(w),
        Err(_) => {
            eprintln!("sec-notes: não foi possível observar a pasta");
            None
        }
    };
    let scan = store::scan(&dir, &key);
    let hashes = scan.entries.iter().map(|e| (e.file.clone(), e.hash)).collect();
    let lista = Lista::from(scan);
    let gen = {
        let mut s = st(app);
        if s.key.is_some() {
            // A concurrent unlock already won; the new key and watcher are dropped here.
            return Ok(());
        }
        s.key = Some(key);
        s.dir = Some(dir);
        s.hashes = hashes;
        s.primeira_lista = Some((lista, alterada));
        s.lidos.clear();
        s.janelas.clear();
        s.watcher = watcher;
        s.locking = false;
        s.generation += 1;
        s.generation
    };
    spawn_pollers(app, gen);
    // Unlocking opens only the list; notes open when the user asks for them.
    #[cfg(not(windows))]
    let target = {
        let list = st(app).locked_list.take();
        list.and_then(|g| hypr_target(g, &hypr::hyprctl_json(&["monitors"])?, true))
    };
    #[cfg(not(windows))]
    if let Some(g) = &target {
        let _ = hypr::set_place_rule(LIST_TITLE, g);
    }
    if let Err(e) = open_list(app) {
        #[cfg(not(windows))]
        if target.is_some() {
            let _ = hypr::clear_place_rule(LIST_TITLE);
        }
        return Err(e);
    }
    #[cfg(not(windows))]
    if target.is_some() {
        spawn_placement(app.clone(), None, target, gen);
    }
    if let Some(w) = app.get_webview_window(UNLOCK_LABEL) {
        let _ = w.destroy();
    }
    Ok(())
}

fn alive(app: &AppHandle, gen: u64) -> bool {
    let s = st(app);
    s.generation == gen && s.key.is_some()
}

fn spawn_pollers(app: &AppHandle, gen: u64) {
    let a = app.clone();
    thread::spawn(move || {
        let mut prev = None;
        loop {
            thread::sleep(LOCK_POLL);
            if !alive(&a, gen) {
                return;
            }
            #[cfg(not(windows))]
            let now = hypr::hyprctl_json(&["monitors"]).and_then(|j| hypr::parse_locked(&j));
            #[cfg(windows)]
            let now = crate::windows::session_locked();
            if lock_transition(prev, now) {
                do_lock(&a);
                return;
            }
            if now.is_some() {
                prev = now;
            }
        }
    });
    let a = app.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(15));
        if !alive(&a, gen) { return; }
        st(&a).primeira_lista = None;
        let _ = a.emit(EV_NOTAS_MUDARAM, ());
    });
    let a = app.clone();
    thread::spawn(move || loop {
        thread::sleep(GEOMETRY_POLL);
        if !alive(&a, gen) {
            return;
        }
        sync_geometries(&a);
    });
}

/// Emits `salvar-agora` to each note window and waits up to `timeout` in total for as many
/// `salvo` replies. Proceeds anyway on timeout.
fn flush_notes(app: &AppHandle, labels: &[String], timeout: Duration) {
    if labels.is_empty() {
        return;
    }
    let (tx, rx) = mpsc::channel::<()>();
    let id = app.listen_any(EV_SALVO, move |_| {
        let _ = tx.send(());
    });
    for l in labels {
        let _ = app.emit_to(l.as_str(), EV_SALVAR_AGORA, ());
    }
    let deadline = Instant::now() + timeout;
    let mut got = 0;
    while got < labels.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || rx.recv_timeout(left).is_err() {
            break;
        }
        got += 1;
    }
    app.unlisten(id);
}

/// Flush notes, close every window, drop the key, stop the watcher, show the unlock window.
/// Must not run on the main thread (it waits for the UI).
pub fn do_lock(app: &AppHandle) {
    let labels: Vec<String> = {
        let mut s = st(app);
        if s.locking || s.key.is_none() {
            return;
        }
        s.locking = true;
        #[cfg(not(windows))]
        {
            s.locked_list = None;
            s.locked_notes.clear();
        }
        s.primeira_lista = None;
        s.janelas.keys().cloned().collect()
    };
    // The list saves its dirty cards on salvar-agora too, so it is flushed before it closes.
    let mut labels = labels;
    if app.get_webview_window(LIST_LABEL).is_some() {
        labels.push(LIST_LABEL.to_string());
    }
    #[cfg(not(windows))]
    sync_hypr(app, true);
    #[cfg(windows)]
    sync_geometries(app);
    flush_notes(app, &labels, FLUSH_TIMEOUT);
    let unlock_ok = open_unlock(app).is_ok();
    for (label, w) in app.webview_windows() {
        if label != UNLOCK_LABEL {
            let _ = w.destroy();
        }
    }
    let (key, watcher) = {
        let mut s = st(app);
        s.generation += 1;
        s.hashes.clear();
        s.lidos.clear();
        s.janelas.clear();
        s.dir = None;
        s.locking = false;
        (s.key.take(), s.watcher.take())
    };
    drop(watcher);
    drop(key); // zeroized when in-flight commands release their Arc clones
    if !unlock_ok {
        eprintln!("sec-notes: não foi possível abrir a tela de senha; saindo");
        app.exit(0);
    }
}

// ---------------------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct EstadoInicial {
    pasta: Option<String>,
    pasta_estado: &'static str,
}

/// Never creates anything.
#[tauri::command]
pub async fn estado_inicial(app: AppHandle) -> Result<EstadoInicial, String> {
    blocking(move || {
        let pasta = st(&app).local.pasta.clone();
        let estado = pasta.as_deref().map(vault::folder_state);
        Ok(EstadoInicial {
            pasta: pasta.map(|p| p.to_string_lossy().into_owned()),
            pasta_estado: pasta_estado_str(estado),
        })
    })
    .await
}

/// Native folder picker. Saves the choice; if a different folder is chosen while unlocked,
/// locks (the key belongs to the old folder's vault).
#[tauri::command]
pub async fn escolher_pasta(app: AppHandle) -> Result<Option<String>, String> {
    blocking(move || {
        let current = st(&app).local.pasta.clone();
        let mut dialog = app.dialog().file().set_title("Escolha a pasta das notas");
        if let Some(p) = current.as_ref().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(p);
        }
        let Some(picked) = dialog.blocking_pick_folder() else { return Ok(None) };
        let path = picked.into_path().map_err(|_| "Pasta inválida".to_string())?;
        let (changed, was_unlocked) = {
            let mut s = st(&app);
            let changed = s.local.pasta.as_ref() != Some(&path);
            s.local.pasta = Some(path.clone());
            (changed, s.key.is_some())
        };
        persist_local(&app);
        if changed && was_unlocked {
            do_lock(&app);
        }
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
}

fn chosen_folder(app: &AppHandle) -> Result<PathBuf, String> {
    let s = st(app);
    if s.key.is_some() {
        return Err("Já está desbloqueado".into());
    }
    s.local.pasta.clone().ok_or_else(|| MSG_SEM_PASTA.to_string())
}

/// Creates the vault in the chosen folder and unlocks (same follow-up as `desbloquear`).
#[tauri::command]
pub async fn criar_cofre(app: AppHandle, mut senha: String, mut confirmacao: String) -> Result<(), String> {
    blocking(move || {
        let valid = validate_new_password(&senha, &confirmacao);
        confirmacao.zeroize();
        let res = valid.and_then(|()| chosen_folder(&app)).and_then(|dir| {
            vault::create_vault(&dir, &senha).map(|k| (dir, k)).map_err(|e| e.to_string())
        });
        senha.zeroize();
        let (dir, key) = res?;
        post_unlock(&app, dir, key)
    })
    .await
}

#[tauri::command]
pub async fn desbloquear(app: AppHandle, mut senha: String) -> Result<(), String> {
    blocking(move || {
        let res = chosen_folder(&app).and_then(|dir| {
            vault::unlock_vault(&dir, &senha).map(|k| (dir, k)).map_err(|e| e.to_string())
        });
        senha.zeroize();
        let (dir, key) = res?;
        post_unlock(&app, dir, key)
    })
    .await
}

#[derive(Serialize)]
pub struct NotaResumo {
    id: String,
    file: String,
    cor: Color,
    preview: String,
    html: String,
    hash: String,
    editada_em: i64,
    /// A note window for this file is open (the list shows it read-only).
    aberta: bool,
}

#[derive(Serialize)]
pub struct Lista {
    notas: Vec<NotaResumo>,
    ilegiveis: usize,
    /// True when the folder could not be listed (e.g. Drive not mounted).
    pasta_indisponivel: bool,
}

impl From<store::ScanResult> for Lista {
    fn from(scan: store::ScanResult) -> Self {
        Self {
            notas: scan.entries.into_iter().map(|e| NotaResumo {
                aberta: false,
                preview: preview_text(&e.note.html, 120),
                hash: hex::encode(e.hash),
                id: e.note.id,
                file: e.file,
                cor: e.note.cor,
                editada_em: e.note.editada_em,
                html: e.note.html,
            }).collect(),
            ilegiveis: scan.unreadable,
            pasta_indisponivel: scan.pasta_indisponivel,
        }
    }
}

impl Lista {
    fn atualizar_abertas(&mut self, state: &AppState) {
        let abertas: HashSet<_> = state.janelas.values().collect();
        for nota in &mut self.notas {
            nota.aberta = abertas.contains(&nota.file);
        }
    }
}

#[tauri::command]
pub async fn listar(app: AppHandle) -> Result<Lista, String> {
    blocking(move || {
        let (key, dir, gen) = unlocked(&app, false)?;
        {
            let mut s = st(&app);
            if s.generation != gen || s.locking {
                return Err(MSG_BLOQUEADO.into());
            }
            if let Some((mut lista, alterada)) = s.primeira_lista.take() {
                if !alterada.load(Ordering::Acquire) {
                    lista.atualizar_abertas(&s);
                    return Ok(lista);
                }
            }
        }
        let scan = store::scan(&dir, &key);
        drop(key);
        let hashes = (!scan.pasta_indisponivel)
            .then(|| scan.entries.iter().map(|e| (e.file.clone(), e.hash)).collect());
        let mut lista = Lista::from(scan);
        let mut s = st(&app);
        if s.generation != gen || s.locking {
            return Err(MSG_BLOQUEADO.into());
        }
        if let Some(hashes) = hashes {
            s.hashes = hashes;
        }
        lista.atualizar_abertas(&s);
        Ok(lista)
    })
    .await
}

#[derive(Serialize)]
pub struct NotaLida {
    id: String,
    file: String,
    cor: Color,
    html: String,
    /// Hex sha256 of the file read. The editor keeps it as its `base` only if it applies
    /// this content, and sends it back with the next save.
    hash: String,
}

#[tauri::command]
pub async fn ler_nota(app: AppHandle, file: String) -> Result<NotaLida, String> {
    blocking(move || {
        let (key, dir, gen) = unlocked(&app, false)?;
        let (note, hash) = store::read(&dir, &key, &file).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound if e.to_string() == "nota excluída" => "Nota excluída".to_string(),
            std::io::ErrorKind::NotFound => "Nota não encontrada".to_string(),
            _ => "Não foi possível ler a nota".to_string(),
        })?;
        drop(key);
        {
            let mut s = st(&app);
            if s.generation == gen {
                s.hashes.insert(file.clone(), hash);
                s.lidos.insert(file.clone(), Lido { id: note.id.clone(), criada_em: note.criada_em });
            }
        }
        Ok(NotaLida { id: note.id, file, cor: note.cor, html: note.html, hash: hex::encode(hash) })
    })
    .await
}

#[derive(Serialize)]
pub struct Salvo {
    file: String,
    /// Hex sha256 of what was written: the editor's new `base`.
    hash: String,
}

#[tauri::command]
pub async fn salvar_nota(
    app: AppHandle,
    file: Option<String>,
    id: String,
    cor: String,
    html: String,
    base: Option<String>,
) -> Result<Salvo, String> {
    blocking(move || {
        let cor = parse_color(&cor)?;
        if !valid_id(&id) {
            return Err("Nota inválida".into());
        }
        let (key, dir, gen) = unlocked(&app, true)?;
        let now = now_ms();
        let (expected, criada_em) = match &file {
            Some(f) => {
                let lido = st(&app).lidos.get(f).map(|l| (l.id.clone(), l.criada_em));
                save_expectation(base.as_deref(), lido.as_ref().map(|(i, c)| (i.as_str(), *c)), &id, now)?
            }
            None => (None, now),
        };
        let note = Note { id: id.clone(), cor, html: sanitize_html(&html), criada_em, editada_em: now };
        if serde_json::to_vec(&note).map(|v| v.len()).unwrap_or(usize::MAX) > MAX_NOTE_JSON {
            return Err("A nota ficou grande demais".into());
        }
        let out = store::save(&dir, &key, &note, file.as_deref(), expected)
            .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound {
                if e.to_string() == "nota excluída" { "Nota excluída".to_string() }
                else { "Nota não encontrada; aguarde a sincronização".to_string() }
            } else { "Não foi possível salvar a nota".to_string() })?;
        drop(key);
        let SaveOutcome::Saved { file: new_file, hash } = out;
        {
            let mut s = st(&app);
            if s.generation == gen {
                s.primeira_lista = None;
                s.hashes.insert(new_file.clone(), hash);
                s.lidos.insert(new_file.clone(), Lido { id, criada_em });
            }
        }
        let _ = app.emit(EV_NOTAS_MUDARAM, ());
        Ok(Salvo { file: new_file, hash: hex::encode(hash) })
    })
    .await
}

/// New `amarelo` note with empty html, saved, opened in the current workspace.
#[tauri::command]
pub async fn nova_nota(app: AppHandle) -> Result<(), String> {
    blocking(move || create_note(app)).await
}

fn create_note(app: AppHandle) -> Result<(), String> {
    let (key, dir, gen) = unlocked(&app, false)?;
    let now = now_ms();
    let note = Note { id: new_note_id(), cor: Color::Amarelo, html: String::new(), criada_em: now, editada_em: now };
    let out = store::save(&dir, &key, &note, None, None).map_err(|_| "Não foi possível criar a nota".to_string())?;
    drop(key);
    let SaveOutcome::Saved { file, hash } = out;
    {
        let mut s = st(&app);
        if s.generation != gen {
            return Err(MSG_BLOQUEADO.into());
        }
        s.primeira_lista = None;
        s.hashes.insert(file.clone(), hash);
        s.lidos.insert(file.clone(), Lido { id: note.id.clone(), criada_em: now });
    }
    let _ = app.emit(EV_NOTAS_MUDARAM, ());
    open_note_window(&app, &file, &note.id, gen)
}

#[tauri::command]
pub async fn abrir_nota(app: AppHandle, file: String) -> Result<(), String> {
    blocking(move || {
        let (key, dir, gen) = unlocked(&app, false)?;
        if let Some((_, w)) = window_for_file(&app, &file) {
            bring_to_front(&w, &note_title(&file));
            return Ok(());
        }
        let (note, _) = store::read(&dir, &key, &file).map_err(|_| "Não foi possível ler a nota".to_string())?;
        drop(key);
        open_note_window(&app, &file, &note.id, gen)
    })
    .await
}

/// Delete all authenticated copies using a permanent, content-free deletion marker.
/// Flush the open window before removing the logical note.
#[tauri::command]
pub async fn excluir_nota(app: AppHandle, file: String) -> Result<(), String> {
    blocking(move || {
        let (key, dir, _) = unlocked(&app, false)?;
        if let Some((label, _)) = window_for_file(&app, &file) {
            flush_notes(&app, &[label], FLUSH_TIMEOUT);
        }
        let hash = hash_for_delete(&st(&app).hashes, &file)?;
        match store::delete(&dir, &key, &file, hash) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // already gone
            Err(e) if e.to_string() == "nota alterada por fora" => return Err(MSG_ALTERADA.into()),
            Err(_) => return Err("Não foi possível excluir a nota".into()),
        }
        // destroy() skips the close request, so the deleted note is not saved again.
        if let Some((_, w)) = window_for_file(&app, &file) {
            let _ = w.destroy();
        }
        {
            let mut s = st(&app);
            s.primeira_lista = None;
            s.hashes.remove(&file);
            s.lidos.remove(&file);
            s.local.abertas.remove(&file_key(&file));
            s.local.fixadas.remove(&file_key(&file));
        }
        persist_local(&app);
        let _ = app.emit(EV_NOTAS_MUDARAM, ());
        Ok(())
    })
    .await
}

/// Global shortcuts never unlock the vault or create notes in a locked session.
pub fn shortcut(app: &AppHandle, action: &'static str) {
    let app = app.clone();
    thread::spawn(move || {
        if action == "bloquear" {
            do_lock(&app);
            return;
        }
        if unlocked(&app, false).is_err() {
            let _ = open_unlock(&app);
        } else if action == "nova" {
            if let Err(e) = create_note(app.clone()) {
                if unlocked(&app, false).is_err() { return; }
                let _ = open_list(&app);
                let _ = app.emit_to(LIST_LABEL, "erro-atalho", e);
            }
        } else {
            let _ = open_list(&app);
        }
    });
}

#[cfg(windows)]
pub fn start_shortcuts(app: &AppHandle) {
    let enabled = st(app).local.preferencias.atalhos;
    if let Err(e) = crate::hotkeys::configure(app, enabled) {
        eprintln!("sec-notes: {e}");
    }
}

#[derive(Clone, Serialize)]
pub struct Options {
    preferencias: local::Preferences,
    fixada: Option<bool>,
    windows: bool,
    indisponiveis: Vec<String>,
}

fn options(app: &AppHandle, label: &str) -> Result<Options, String> {
    let (preferencias, fixada) = {
        let s = st(app);
        if s.key.is_none() || s.locking { return Err(MSG_BLOQUEADO.into()); }
        let pinned = s.janelas.get(label).map(|f| s.local.fixadas.contains(&file_key(f)));
        (s.local.preferencias.clone().normalized(), pinned)
    };
    #[cfg(windows)]
    let indisponiveis = crate::hotkeys::unavailable();
    #[cfg(not(windows))]
    let indisponiveis = Vec::new();
    Ok(Options { preferencias, fixada, windows: cfg!(windows), indisponiveis })
}

#[tauri::command]
pub async fn preferencias(app: AppHandle, window: WebviewWindow) -> Result<Options, String> {
    blocking(move || options(&app, window.label())).await
}

#[tauri::command]
pub async fn configurar(app: AppHandle, window: WebviewWindow, ajustes: local::Preferences) -> Result<Options, String> {
    blocking(move || {
        if window.label() != LIST_LABEL { return Err(MSG_INTERNO.into()); }
        let ajustes = ajustes.normalized();
        let previous = {
            let mut s = st(&app);
            if s.key.is_none() || s.locking { return Err(MSG_BLOQUEADO.into()); }
            std::mem::replace(&mut s.local.preferencias, ajustes.clone())
        };
        if !save_preferences(&app) {
            st(&app).local.preferencias = previous;
            return Err("Não foi possível gravar as preferências.".into());
        }
        #[cfg(windows)]
        if let Err(e) = crate::hotkeys::configure(&app, ajustes.atalhos) {
            st(&app).local.preferencias = previous;
            persist_local(&app);
            return Err(e);
        }
        let _ = app.emit("preferencias-mudaram", &ajustes);
        options(&app, window.label())
    }).await
}

#[tauri::command]
pub async fn fixar_nota(app: AppHandle, window: WebviewWindow, fixada: bool) -> Result<(), String> {
    blocking(move || {
        let file = {
            let s = st(&app);
            if s.key.is_none() || s.locking { return Err(MSG_BLOQUEADO.into()); }
            s.janelas.get(window.label()).cloned().ok_or("Nota fechada")?
        };
        set_pin(&window, &file, fixada)?;
        {
            let mut s = st(&app);
            if s.janelas.get(window.label()) != Some(&file) { return Err("Nota fechada".into()); }
            if fixada { s.local.fixadas.insert(file_key(&file)); }
            else { s.local.fixadas.remove(&file_key(&file)); }
        }
        if !save_preferences(&app) {
            let _ = set_pin(&window, &file, !fixada);
            let mut s = st(&app);
            if fixada { s.local.fixadas.remove(&file_key(&file)); }
            else { s.local.fixadas.insert(file_key(&file)); }
            return Err("Não foi possível salvar a fixação.".into());
        }
        Ok(())
    }).await
}

fn set_pin(window: &WebviewWindow, _file: &str, pinned: bool) -> Result<(), String> {
    #[cfg(not(windows))]
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return hypr::set_pinned(&note_title(_file), pinned);
    }
    window.set_always_on_top(pinned).map_err(|_| "Não foi possível alterar a fixação.".to_string())
}

/// Capture the last drag/resize even when the user closes before the next poll.
#[tauri::command]
pub async fn guardar_posicao(app: AppHandle) -> Result<(), String> {
    blocking(move || { sync_geometries(&app); Ok(()) }).await
}

#[tauri::command]
pub async fn gerenciar_janelas(app: AppHandle, window: WebviewWindow, acao: String) -> Result<(), String> {
    blocking(move || {
        if window.label() != LIST_LABEL { return Err(MSG_INTERNO.into()); }
        let (_, _, generation) = unlocked(&app, false)?;
        let mut entries: Vec<_> = st(&app).janelas.clone().into_iter().collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        if entries.is_empty() { return Err("Nenhuma nota aberta.".into()); }
        if acao == "recolher" { sync_geometries(&app); }
        for (label, file) in entries {
            if !alive(&app, generation) || st(&app).locking { return Err(MSG_BLOQUEADO.into()); }
            let Some(w) = app.get_webview_window(&label) else { continue };
            match acao.as_str() {
                "recolher" => w.close().map_err(|_| "Não foi possível recolher a nota")?,
                "organizar" => {
                    let _ = w.unminimize();
                    let _ = w.unmaximize();
                    position_near_list(&app, &w, &file)?;
                }
                _ => return Err("Ação inválida".into()),
            }
        }
        if acao == "organizar" { sync_geometries(&app); }
        Ok(())
    }).await
}

#[tauri::command]
pub async fn abrir_lista(app: AppHandle) -> Result<(), String> {
    blocking(move || if is_unlocked(&app) { open_list(&app) } else { open_unlock(&app) }).await
}

#[tauri::command]
pub async fn bloquear(app: AppHandle) -> Result<(), String> {
    blocking(move || {
        do_lock(&app);
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hypr::{LIST_TITLE, NOTE_TITLE_PREFIX};

    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn g(ws: &str, x: i32) -> Geometry {
        Geometry { workspace: ws.into(), monitor: "eDP-1".into(), x, y: 10, w: 300, h: 300 }
    }

    #[cfg(not(windows))]
    #[test]
    fn lock_restores_original_desktop_even_when_another_is_active() {
        let monitors = r#"[{"name":"eDP-1","x":0,"y":0,"width":1920,"height":1080,"activeWorkspace":{"name":"5"}}]"#;
        assert_eq!(hypr_target(g("2", 10), monitors, true), Some(g("2", 10)));
        assert_eq!(hypr_target(g("2", 10), monitors, false), Some(g("5", 10)));
        assert_eq!(hypr_target(g("special:minimized", 10), monitors, true), Some(g("5", 10)));
        assert_eq!(hypr_target(g("2", 10), "[]", true), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn only_unpinned_notes_open_at_lock_restore_with_remember_enabled() {
        let mut s = AppState::default();
        s.local.abertas.insert(ID.into(), g("2", 10));
        assert_eq!(note_target(&s, ID), Some((g("2", 10), false)));
        s.locked_notes.insert(ID.into());
        assert_eq!(note_target(&s, ID), Some((g("2", 10), true)));
        s.local.fixadas.insert(ID.into());
        assert_eq!(note_target(&s, ID), Some((g("2", 10), false)));
        s.local.preferencias.lembrar = false;
        assert_eq!(note_target(&s, ID), None);
    }

    #[test]
    fn geometry_changed_detects_move_and_ws() {
        assert!(geometry_changed(None, &g("1", 0)));
        assert!(geometry_changed(Some(&g("1", 0)), &g("1", 5)));
        assert!(geometry_changed(Some(&g("1", 0)), &g("2", 0)));
        let mut other_mon = g("1", 0);
        other_mon.monitor = "HDMI-A-1".into();
        assert!(geometry_changed(Some(&g("1", 0)), &other_mon));
        let mut resized = g("1", 0);
        resized.h = 200;
        assert!(geometry_changed(Some(&g("1", 0)), &resized));
    }

    #[test]
    fn geometry_unchanged_is_false() {
        assert!(!geometry_changed(Some(&g("1", 0)), &g("1", 0)));
    }

    #[test]
    fn file_key_strips_note_suffix_only() {
        assert_eq!(file_key(&format!("{ID}.note")), ID);
        assert_eq!(file_key("x (1).note"), "x (1)");
        assert_eq!(file_key("x.note.conflict1"), "x.note.conflict1");
    }

    fn label_safe(l: &str) -> bool {
        l.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | ':' | '_'))
    }

    #[test]
    fn note_label_main_and_conflict_copies_are_distinct_and_safe() {
        let main = note_label(ID, &format!("{ID}.note"));
        assert_eq!(main, format!("note-{ID}"));
        let copies = [
            format!("{ID} (1).note"),
            format!("{ID} (2).note"),
            format!("{ID}.note.conflict1"),
            "fedcba9876543210fedcba9876543210.note".to_string(),
        ];
        let mut seen = HashSet::from([main.clone()]);
        for f in &copies {
            let l = note_label(ID, f);
            assert!(l.starts_with(&format!("note-{ID}-")), "{l}");
            assert_eq!(l.len(), main.len() + 9, "{l}");
            assert!(label_safe(&l), "{l}");
            assert!(seen.insert(l), "rótulo repetido para {f}");
        }
        // Deterministic.
        assert_eq!(note_label(ID, &copies[0]), note_label(ID, &copies[0]));
    }

    #[test]
    fn note_title_has_prefix_and_is_unique_per_file() {
        assert_eq!(note_title(&format!("{ID}.note")), "Sec Notes · nota 01234567");
        assert_eq!(note_title(&format!("{ID} (1).note")), "Sec Notes · nota 01234567 (1)");
        assert_ne!(note_title(&format!("{ID}.note")), note_title(&format!("{ID} (1).note")));
        assert_eq!(note_title("x (1).note"), format!("{NOTE_TITLE_PREFIX}x (1)"));
        // The list title is matched exactly and is not a note title.
        assert!(!LIST_TITLE.starts_with(NOTE_TITLE_PREFIX));
        assert!(!UNLOCK_TITLE.starts_with(NOTE_TITLE_PREFIX) && UNLOCK_TITLE != LIST_TITLE);
    }

    #[test]
    fn note_url_encodes_file() {
        assert_eq!(note_url(&format!("{ID}.note"), ID), format!("note.html?file={ID}.note&id={ID}"));
        assert_eq!(note_url("x (1)&y=+%.note", ID), format!("note.html?file=x%20%281%29%26y%3D%2B%25.note&id={ID}"));
        assert_eq!(note_url("ção.note", ID), format!("note.html?file=%C3%A7%C3%A3o.note&id={ID}"));
    }

    #[test]
    fn save_expectation_uses_only_the_editors_base() {
        let base = [7u8; 32];
        let hex_base = hex::encode(base);
        // The base the editor sent is the expected hash; criada_em comes from the read.
        assert_eq!(save_expectation(Some(&hex_base), Some((ID, 11)), ID, 99).unwrap(), (Some(base), 11));
        // No base: no observed hash.
        assert_eq!(save_expectation(None, Some((ID, 11)), ID, 99).unwrap(), (None, 11));
        // Garbage base is treated as no base.
        assert_eq!(save_expectation(Some("zz"), None, ID, 99).unwrap(), (None, 99));
        assert_eq!(save_expectation(Some(&hex_base[..10]), None, ID, 99).unwrap(), (None, 99));
        // Never read in this run: criada_em = now.
        assert_eq!(save_expectation(Some(&hex_base), None, ID, 99).unwrap(), (Some(base), 99));
        // The id must match what was read.
        assert!(save_expectation(Some(&hex_base), Some(("ffffffffffffffffffffffffffffffff", 11)), ID, 99).is_err());
    }

    #[test]
    fn beside_list_right() {
        let mon = (0, 0, 1920, 1080);
        assert_eq!(beside_list((100, 50, 380, 560), (300, 300), mon), (492, 50));
    }

    #[test]
    fn beside_list_left_when_no_room() {
        let mon = (0, 0, 1920, 1080);
        // Right edge would be 1992 > 1920; left edge 1600 - 312 = 1288 fits.
        assert_eq!(beside_list((1600, 50, 380, 560), (300, 300), mon), (1288, 50));
    }

    #[test]
    fn beside_list_offset_when_neither() {
        let mon = (0, 0, 500, 400);
        assert_eq!(beside_list((100, 50, 380, 560), (300, 300), mon), (140, 50));
    }

    #[test]
    fn beside_list_negative_monitor_origin() {
        let mon = (-1920, 0, 1920, 1080);
        // Right: -1800 + 380 + 12 = -1408, end -1108 fits on the left monitor.
        assert_eq!(beside_list((-1800, 50, 380, 560), (300, 300), mon), (-1408, 50));
        // Left of the list at -400 is -712 (fits). Narrow monitor: neither side fits, offset.
        assert_eq!(beside_list((-400, 50, 380, 560), (300, 300), mon), (-712, 50));
        let narrow = (-1920, 0, 500, 400);
        assert_eq!(beside_list((-1800, 50, 380, 560), (300, 300), narrow), (-1760, 50));
    }

    #[test]
    fn beside_list_uses_monitor_origin() {
        let mon = (1920, 0, 1920, 1080);
        assert_eq!(beside_list((1920, 10, 380, 560), (300, 300), mon), (2312, 10));
        // Right would end at 4212 > 3840; left 3520 - 312 = 3208 is still on this monitor.
        assert_eq!(beside_list((3520, 10, 380, 560), (300, 300), mon), (3208, 10));
    }

    #[test]
    fn merge_geometries_updates_only_open_notes_that_moved() {
        let mut a = BTreeMap::from([("a".to_string(), g("1", 0)), ("b".to_string(), g("1", 0))]);
        let open = HashSet::from(["a".to_string(), "b".to_string(), "c".to_string()]);
        let clients = vec![
            (format!("{NOTE_TITLE_PREFIX}a"), "0x1".into(), g("1", 0)), // unchanged
            (format!("{NOTE_TITLE_PREFIX}b"), "0x2".into(), g("3", 7)), // moved
            (format!("{NOTE_TITLE_PREFIX}c"), "0x3".into(), g("2", 1)), // newly seen
            (format!("{NOTE_TITLE_PREFIX}z"), "0x4".into(), g("2", 1)), // not ours (no window)
            (LIST_TITLE.to_string(), "0x5".into(), g("2", 1)),
        ];
        assert!(merge_geometries(&mut a, &clients, &open));
        assert_eq!(a["a"], g("1", 0));
        assert_eq!(a["b"], g("3", 7));
        assert_eq!(a["c"], g("2", 1));
        assert!(!a.contains_key("z"));
        assert_eq!(a.len(), 3);
        assert!(!merge_geometries(&mut a, &clients, &open));
    }

    #[test]
    fn merge_geometries_maps_short_titles_and_skips_ambiguous_ones() {
        let other = "01234567ffffffffffffffffffffffff"; // same first 8 chars as ID
        let copy = format!("{ID} (1)");
        let mut a = BTreeMap::new();
        let open = HashSet::from([ID.to_string(), copy.clone()]);
        let clients = vec![
            (note_title(&format!("{ID}.note")), "0x1".into(), g("1", 5)),
            (note_title(&format!("{copy}.note")), "0x2".into(), g("2", 6)),
        ];
        assert!(merge_geometries(&mut a, &clients, &open));
        assert_eq!(a[ID], g("1", 5));
        assert_eq!(a[&copy], g("2", 6));
        // A second open note with the same short title: neither is updated from that title.
        let open = HashSet::from([ID.to_string(), other.to_string()]);
        let mut b = BTreeMap::new();
        assert!(!merge_geometries(&mut b, &clients[..1], &open));
        assert!(b.is_empty());
    }

    #[test]
    fn lock_transition_only_on_entering_locked() {
        assert!(lock_transition(None, Some(true)));
        assert!(lock_transition(Some(false), Some(true)));
        assert!(!lock_transition(Some(true), Some(true)));
        assert!(!lock_transition(Some(false), Some(false)));
        assert!(!lock_transition(Some(false), None));
    }

    #[test]
    fn validate_new_password_rules() {
        assert!(validate_new_password("12345678", "12345678").is_ok());
        assert_eq!(validate_new_password("12345678", "12345679").unwrap_err(), "As senhas não conferem");
        assert_eq!(
            validate_new_password("1234567", "1234567").unwrap_err(),
            "A senha precisa ter pelo menos 8 caracteres"
        );
        // Counts characters, not bytes.
        assert!(validate_new_password("çççç", "çççç").is_err());
        assert!(validate_new_password("çççççççç", "çççççççç").is_ok());
    }

    #[test]
    fn pasta_estado_strings() {
        assert_eq!(pasta_estado_str(None), "none");
        assert_eq!(pasta_estado_str(Some(FolderState::Missing)), "missing");
        assert_eq!(pasta_estado_str(Some(FolderState::Empty)), "empty");
        assert_eq!(pasta_estado_str(Some(FolderState::HasVault)), "has_vault");
        assert_eq!(pasta_estado_str(Some(FolderState::NotEmptyNoVault)), "not_empty_no_vault");
        assert_eq!(pasta_estado_str(Some(FolderState::VaultLookalike)), "vault_lookalike");
    }

    #[test]
    fn parse_color_accepts_the_four() {
        assert_eq!(parse_color("verde").unwrap(), Color::Verde);
        assert_eq!(parse_color("amarelo").unwrap(), Color::Amarelo);
        assert_eq!(parse_color("vermelho").unwrap(), Color::Vermelho);
        assert_eq!(parse_color("azul").unwrap(), Color::Azul);
        assert!(parse_color("roxo").is_err());
        assert!(parse_color("Verde").is_err());
    }

    #[test]
    fn hash_for_delete_requires_cached_hash() {
        let h = HashMap::from([("a.note".to_string(), [1u8; 32])]);
        assert_eq!(hash_for_delete(&h, "a.note").unwrap(), [1u8; 32]);
        assert_eq!(
            hash_for_delete(&h, "b.note").unwrap_err(),
            "Esta nota foi alterada em outro PC. Abra-a de novo antes de excluir."
        );
    }

    #[test]
    fn cascade_steps_off_notes_on_the_same_spot() {
        let at = |ws: &str, x, y| Geometry { workspace: ws.into(), monitor: "m".into(), x, y, w: 300, h: 300 };
        let alvo = at("3", 500, 200);
        assert_eq!(cascade(&alvo, &[], None), alvo);
        assert_eq!(cascade(&alvo, &[at("5", 500, 200)], None), alvo);
        assert_eq!(cascade(&alvo, &[at("3", 505, 195)], None), at("3", 530, 230));
        let duas = [at("3", 500, 200), at("3", 530, 230)];
        assert_eq!(cascade(&alvo, &duas, None), at("3", 560, 260));
        // Leaving the monitor goes back to its top-left corner.
        let monitor = Some((0, 0, 820, 520));
        assert_eq!(cascade(&alvo, &[at("3", 500, 200)], monitor), at("3", 30, 30));
    }

}
