//! Per-PC state (`local.json`): chosen folder and open-note geometry. No note text.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Geometry {
    pub workspace: String,
    pub monitor: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub fonte: u8,
    pub opacidade: u8,
    pub lembrar: bool,
    pub atalhos: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self { fonte: 14, opacidade: 74, lembrar: true, atalhos: true }
    }
}

impl Preferences {
    pub fn normalized(mut self) -> Self {
        self.fonte = self.fonte.clamp(12, 24);
        self.opacidade = self.opacidade.clamp(60, 100);
        self
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct LocalState {
    pub pasta: Option<PathBuf>,
    #[serde(default)]
    pub abertas: BTreeMap<String, Geometry>,
    #[serde(default)]
    pub preferencias: Preferences,
    #[serde(default)]
    pub fixadas: BTreeSet<String>,
}

impl LocalState {
    // Closing a window does not remove its position. Turning restoration off skips
    // placement without destroying existing preferences.
    pub fn saved_position(&self, key: &str) -> Option<Geometry> {
        if !self.preferencias.lembrar { return None; }
        self.abertas.get(key).cloned()
    }
}

/// Config directory name. Versions before the rename to "Sec Notes" used `OLD_DIR_NAME`.
const DIR_NAME: &str = "sec-notes";
const OLD_DIR_NAME: &str = "notas-seguras";
const FILE_NAME: &str = "local.json";

#[cfg(windows)]
fn config_base() -> PathBuf {
    std::env::var_os("APPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|v| PathBuf::from(v).join("AppData/Roaming")))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(not(windows))]
fn config_base() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"),
    }
}

pub fn local_path() -> PathBuf {
    config_base().join(DIR_NAME).join(FILE_NAME)
}

/// One-time move of `~/.config/notas-seguras` to `~/.config/sec-notes`. On failure it logs
/// the error kind and carries on: the app then starts with no saved folder.
pub fn migrate_old_config() {
    let base = config_base();
    match migrate_config(&base.join(OLD_DIR_NAME), &base.join(DIR_NAME)) {
        Ok(true) => eprintln!("sec-notes: configuração movida de ~/.config/{OLD_DIR_NAME} para ~/.config/{DIR_NAME}"),
        Ok(false) => {}
        Err(e) => eprintln!("sec-notes: não foi possível mover a configuração antiga ({})", e.kind()),
    }
}

/// Moves the old config to `new_dir` when `new_dir/local.json` is missing and
/// `old_dir/local.json` exists. The whole directory is renamed when `new_dir` does not exist
/// yet; otherwise only `local.json` is moved (renamed, or copied and then removed if the
/// rename fails) and `old_dir` is removed only if that left it empty. The file content is
/// never changed. True if something was moved.
pub(crate) fn migrate_config(old_dir: &Path, new_dir: &Path) -> io::Result<bool> {
    let new_file = new_dir.join(FILE_NAME);
    let old_file = old_dir.join(FILE_NAME);
    if fs::symlink_metadata(&new_file).is_ok() || !old_file.is_file() {
        return Ok(false);
    }
    if fs::symlink_metadata(new_dir).is_err() && fs::rename(old_dir, new_dir).is_ok() {
        return Ok(true);
    }
    create_private_dir(new_dir)?;
    if fs::rename(&old_file, &new_file).is_err() {
        let bytes = fs::read(&old_file)?;
        crate::vault::write_atomic(new_dir, FILE_NAME, &bytes)?;
        fs::remove_file(&old_file)?;
    }
    let _ = fs::remove_dir(old_dir); // only succeeds when empty
    Ok(true)
}

/// Missing or corrupt file -> default (corrupt is kept as `.bad`). Any other read error
/// (e.g. permission denied) is logged to stderr and also yields the default; callers that
/// must not overwrite an unreadable file should use `load_local_from` and check the error.
pub fn load_local() -> LocalState {
    load_local_from(&local_path()).unwrap_or_else(|e| {
        eprintln!("sec-notes: não foi possível ler local.json: {}", e.kind());
        LocalState::default()
    })
}

pub fn save_local(s: &LocalState) -> io::Result<()> {
    save_local_to(&local_path(), s)
}

/// NotFound -> Ok(default); parse error -> renamed to `.bad`, Ok(default);
/// other read errors -> Err (file untouched).
pub(crate) fn load_local_from(path: &Path) -> io::Result<LocalState> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LocalState::default()),
        Err(e) => return Err(e),
    };
    Ok(match serde_json::from_slice(&bytes) {
        Ok(s) => s,
        Err(_) => {
            let mut bad = path.as_os_str().to_owned();
            bad.push(".bad");
            let _ = fs::rename(path, PathBuf::from(bad));
            LocalState::default()
        }
    })
}

pub(crate) fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

pub(crate) fn save_local_to(path: &Path, s: &LocalState) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::other("sem diretório"))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::other("nome inválido"))?;
    create_private_dir(dir)?;
    let json = serde_json::to_vec_pretty(s).map_err(io::Error::other)?;
    crate::vault::write_atomic(dir, name, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_are_backward_compatible_and_bounded() {
        let mut state: LocalState = serde_json::from_slice(OLD_JSON).unwrap();
        assert_eq!(state.preferencias, Preferences::default());
        assert!(state.fixadas.is_empty());
        state.fixadas.insert("abc".into());
        state.preferencias = Preferences { fonte: 100, opacidade: 1, lembrar: false, atalhos: false }.normalized();
        let copy: LocalState = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(copy.preferencias.fonte, 24);
        assert_eq!(copy.preferencias.opacidade, 60);
        assert!(!copy.preferencias.lembrar && !copy.preferencias.atalhos);
        assert_eq!(copy.fixadas, state.fixadas);
    }

    #[test]
    fn restore_per_file_is_optional_and_survives_reload() {
        let mut state = LocalState::default();
        state.abertas.insert("file".into(), g());
        let path = tempfile::tempdir().unwrap();
        let file = path.path().join("local.json");
        save_local_to(&file, &state).unwrap();
        let mut loaded = load_local_from(&file).unwrap();
        assert_eq!(loaded.saved_position("file"), Some(g()));
        assert_eq!(loaded.saved_position("file (1)"), None);
        loaded.preferencias.lembrar = false;
        assert_eq!(loaded.saved_position("file"), None);
        assert!(loaded.abertas.contains_key("file"));
    }

    fn g() -> Geometry {
        Geometry { workspace: "3".into(), monitor: "eDP-1".into(), x: 10, y: -20, w: 300, h: 200 }
    }

    #[test]
    fn local_state_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("cfg").join("local.json");
        let mut s = LocalState::default();
        s.pasta = Some(PathBuf::from("/x/y"));
        s.abertas.insert("a".repeat(32), g());
        save_local_to(&p, &s).unwrap();
        let back = load_local_from(&p).unwrap();
        assert_eq!(back.pasta, s.pasta);
        assert_eq!(back.abertas, s.abertas);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    const OLD_JSON: &[u8] = b"{\n  \"pasta\": \"/mnt/drive/notas\",\n  \"abertas\": {}\n}";

    fn old_config(base: &Path) -> PathBuf {
        let old = base.join("notas-seguras");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("local.json"), OLD_JSON).unwrap();
        fs::write(old.join("local.json.bad"), b"x").unwrap();
        old
    }

    #[test]
    fn migrate_renames_old_dir_when_new_is_missing() {
        let d = tempfile::tempdir().unwrap();
        let old = old_config(d.path());
        let new = d.path().join("sec-notes");
        assert!(migrate_config(&old, &new).unwrap());
        assert!(!old.exists());
        assert_eq!(fs::read(new.join("local.json")).unwrap(), OLD_JSON);
        assert_eq!(fs::read(new.join("local.json.bad")).unwrap(), b"x");
        assert_eq!(load_local_from(&new.join("local.json")).unwrap().pasta, Some(PathBuf::from("/mnt/drive/notas")));
        // Second run: nothing to do.
        assert!(!migrate_config(&old, &new).unwrap());
    }

    #[test]
    fn migrate_moves_only_local_json_into_existing_new_dir() {
        let d = tempfile::tempdir().unwrap();
        let old = old_config(d.path());
        let new = d.path().join("sec-notes");
        fs::create_dir(&new).unwrap();
        assert!(migrate_config(&old, &new).unwrap());
        assert_eq!(fs::read(new.join("local.json")).unwrap(), OLD_JSON);
        assert!(!old.join("local.json").exists());
        // The old dir still holds local.json.bad, so it is kept.
        assert_eq!(fs::read(old.join("local.json.bad")).unwrap(), b"x");
    }

    #[test]
    fn migrate_never_overwrites_new_local_json() {
        let d = tempfile::tempdir().unwrap();
        let old = old_config(d.path());
        let new = d.path().join("sec-notes");
        fs::create_dir(&new).unwrap();
        fs::write(new.join("local.json"), b"{}").unwrap();
        assert!(!migrate_config(&old, &new).unwrap());
        assert_eq!(fs::read(new.join("local.json")).unwrap(), b"{}");
        assert_eq!(fs::read(old.join("local.json")).unwrap(), OLD_JSON);
    }

    #[test]
    fn migrate_without_old_config_does_nothing() {
        let d = tempfile::tempdir().unwrap();
        let new = d.path().join("sec-notes");
        assert!(!migrate_config(&d.path().join("notas-seguras"), &new).unwrap());
        assert!(!new.exists());
    }

    #[test]
    fn load_local_missing_is_default() {
        let d = tempfile::tempdir().unwrap();
        let s = load_local_from(&d.path().join("local.json")).unwrap();
        assert!(s.pasta.is_none() && s.abertas.is_empty());
    }

    #[test]
    fn load_local_invalid_file_is_preserved_as_bad() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("local.json");
        fs::write(&p, b"{not json").unwrap();
        let s = load_local_from(&p).unwrap();
        assert!(s.pasta.is_none() && s.abertas.is_empty());
        assert!(!p.exists());
        assert_eq!(fs::read(d.path().join("local.json.bad")).unwrap(), b"{not json");
    }
}
