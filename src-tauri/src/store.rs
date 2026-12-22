use crate::crypto::SecretKey;
use crate::note::{decode_note, encode_note, decode_deleted, encode_deleted, valid_id, Note, DELETED_MAGIC};
use crate::vault::{write_atomic, write_new_atomic};
use notify::RecursiveMode;
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, DebouncedEventBatch, Debouncer};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Most threads `scan` uses to read notes at once.
const SCAN_THREADS: usize = 8;

static MUTATION: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub type Hash = [u8; 32];
pub type WatchHandle = Debouncer<notify::RecommendedWatcher>;

#[derive(Debug, Clone)]
pub struct Entry {
    pub file: String,
    pub note: Note,
    pub hash: Hash,

}

#[derive(Debug)]
pub struct ScanResult {
    pub entries: Vec<Entry>,
    pub unreadable: usize,
    /// True when the folder itself could not be listed (e.g. Drive not mounted).
    pub pasta_indisponivel: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved { file: String, hash: Hash },
}

fn sha(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

fn is_vault_name(name: &str) -> bool {
    name.starts_with("cofre") && name.ends_with(".json")
}

// Read the physical files, authenticating IDs and deletion markers independently of filenames.
fn scan_raw(dir: &Path, key: &SecretKey) -> (ScanResult, HashSet<String>) {
    let mut entries: Vec<Entry> = Vec::new();
    let mut unreadable = 0;
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return (ScanResult { entries, unreadable, pasta_indisponivel: true }, HashSet::new()),
    };
    let mut candidates = Vec::new();
    for de in rd {
        let de = match de {
            Ok(d) => d,
            Err(_) => {
                unreadable += 1;
                continue;
            }
        };
        let name = match de.file_name().into_string() {
            Ok(n) => n,
            Err(os) => {
                // Non-UTF-8 name: cannot be addressed by the UI; count if it looks like a note.
                if os.to_string_lossy().contains(".note") {
                    unreadable += 1;
                }
                continue;
            }
        };
        if name.starts_with('.') || is_vault_name(&name) {
            continue;
        }
        // Regular files only (symlinks and directories are ignored).
        let md = match de.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        let looks_note = name.contains(".note") || name.contains(".deleted");
        if md.len() > MAX_FILE_BYTES {
            if looks_note {
                unreadable += 1;
            }
            continue;
        }
        candidates.push((name, de.path(), looks_note));
    }
    // Reading is the slow part on a network mount (each file is a round trip), so the files
    // are read and decrypted in parallel; the result is sorted below, so order does not matter.
    let workers = candidates.len().clamp(1, SCAN_THREADS);
    let chunk = candidates.len().div_ceil(workers).max(1);
    let results: Vec<(Vec<Entry>, HashSet<String>, usize)> = std::thread::scope(|scope| {
        let handles: Vec<_> = candidates
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    let mut found = Vec::new();
                    let mut bad = 0;
                    let mut deleted = HashSet::new();
                    for (name, path, looks_note) in part {
                        match fs::read(path) {
                            Ok(bytes) if bytes.len() as u64 <= MAX_FILE_BYTES => {
                                if bytes.starts_with(DELETED_MAGIC) {
                                    match decode_deleted(key, &bytes) {
                                        Some(id) => { deleted.insert(id); }
                                        None => bad += 1,
                                    }
                                } else {
                                    match decode_note(key, &bytes) {
                                        Ok(note) => found.push(Entry { file: name.clone(), note, hash: sha(&bytes) }),
                                        Err(_) if *looks_note => bad += 1,
                                        Err(_) => {}
                                    }
                                }
                            }
                            _ if *looks_note => bad += 1,
                            _ => {}
                        }
                    }
                    (found, deleted, bad)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    let mut deleted = HashSet::new();
    for (found, markers, bad) in results {
        entries.extend(found);
        deleted.extend(markers);
        unreadable += bad;
    }
    (ScanResult { entries, unreadable, pasta_indisponivel: false }, deleted)
}

fn canonical(id: &str) -> String { format!("{id}.note") }

fn id_from_file(file: &str) -> io::Result<&str> {
    let id = file.strip_suffix(".note").filter(|id| valid_id(id));
    id.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "id de nota inválido"))
}

// Delete a physical copy only if it is still the authenticated version we just read.
fn remove_copy(dir: &Path, entry: &Entry) -> io::Result<()> {
    let path = dir.join(&entry.file);
    match fs::symlink_metadata(&path) {
        Ok(md) if md.is_file() && md.len() <= MAX_FILE_BYTES => {}
        Ok(_) => return Err(io::Error::other("arquivo mudou")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    if sha(&fs::read(&path)?) != entry.hash {
        return Err(io::Error::other("arquivo mudou"));
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

// Latest timestamp wins. The canonical name wins equal timestamps; a hash makes other
// equal-timestamp choices deterministic across PCs, independent of provider rename order.
fn newer(a: &Entry, b: &Entry) -> bool {
    (a.note.editada_em, a.file == canonical(&a.note.id), a.hash)
        > (b.note.editada_em, b.file == canonical(&b.note.id), b.hash)
}

fn select_latest(raw: ScanResult, deleted: &HashSet<String>, dir: &Path) -> ScanResult {
    let mut by_id = HashMap::<String, Entry>::new();
    let mut unreadable = raw.unreadable;
    for e in raw.entries {
        if deleted.contains(&e.note.id) {
            // A sync tool may restore an old ciphertext after deletion. Never expose it.
            if remove_copy(dir, &e).is_err() { unreadable += 1; }
            continue;
        }
        let slot = by_id.entry(e.note.id.clone());
        match slot {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                if newer(&e, o.get()) { o.insert(e); }
            }
            std::collections::hash_map::Entry::Vacant(v) => { v.insert(e); }
        }
    }
    let mut entries: Vec<_> = by_id.into_values().map(|mut e| {
        e.file = canonical(&e.note.id); // logical identity, never the provider's filename
        e
    }).collect();
    entries.sort_by(|a, b| b.note.editada_em.cmp(&a.note.editada_em).then_with(|| a.file.cmp(&b.file)));
    ScanResult { entries, unreadable, pasta_indisponivel: raw.pasta_indisponivel }
}

pub fn scan(dir: &Path, key: &SecretKey) -> ScanResult {
    let _guard = MUTATION.lock().unwrap_or_else(|e| e.into_inner());
    let (raw, deleted) = scan_raw(dir, key);
    select_latest(raw, &deleted, dir)
}

/// Reads by stable logical filename; provider copies/renames are transparent.
pub fn read(dir: &Path, key: &SecretKey, file: &str) -> io::Result<(Note, Hash)> {
    let id = id_from_file(file)?;
    let _guard = MUTATION.lock().unwrap_or_else(|e| e.into_inner());
    let (raw, deleted) = scan_raw(dir, key);
    let r = select_latest(raw, &deleted, dir);
    if r.pasta_indisponivel { return Err(io::Error::other("pasta indisponível")); }
    if deleted.contains(id) { return Err(io::Error::new(io::ErrorKind::NotFound, "nota excluída")); }
    r.entries.into_iter().find(|e| e.file == file).map(|e| (e.note, e.hash))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nota não encontrada"))
}

pub fn save(
    dir: &Path,
    key: &SecretKey,
    note: &Note,
    file: Option<&str>,
    _expected_hash: Option<Hash>,
) -> io::Result<SaveOutcome> {
    let _guard = MUTATION.lock().unwrap_or_else(|e| e.into_inner());
    if !valid_id(&note.id) { return Err(io::Error::new(io::ErrorKind::InvalidInput, "id inválido")); }
    let name = canonical(&note.id);
    if let Some(f) = file {
        if f != name { return Err(io::Error::new(io::ErrorKind::InvalidInput, "id inválido")); }
    }
    let (raw, deleted) = scan_raw(dir, key);
    if raw.pasta_indisponivel { return Err(io::Error::other("pasta indisponível")); }
    if deleted.contains(&note.id) { return Err(io::Error::new(io::ErrorKind::NotFound, "nota excluída")); }
    let mut note = note.clone();
    let current = raw.entries.iter().filter(|e| e.note.id == note.id)
        .reduce(|a, b| if newer(b, a) { b } else { a });
    if file.is_none() {
        if current.is_some() { return Err(io::Error::new(io::ErrorKind::AlreadyExists, "id já existe")); }
    } else {
        let current = current.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nota não encontrada"))?;
        note.criada_em = current.note.criada_em;
        // Monotonic even with equal timestamps or clock skew; no conflict-copy creation.
        note.editada_em = note.editada_em.max(current.note.editada_em.saturating_add(1));
        if note.html == current.note.html && note.cor == current.note.cor &&
            current.file == name && raw.entries.iter().filter(|e| e.note.id == note.id).count() == 1 {
            return Ok(SaveOutcome::Saved { file: name, hash: current.hash });
        }
    }
    let bytes = encode_note(key, &note);
    let hash = sha(&bytes);
    // Do not overwrite an unrelated, unreadable, or symlinked canonical path.
    match fs::symlink_metadata(dir.join(&name)) {
        Ok(md) if file.is_some() && md.is_file() &&
            raw.entries.iter().any(|e| e.file == name && e.note.id == note.id) => {
            write_atomic(dir, &name, &bytes)?;
        }
        Ok(_) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "arquivo indisponível")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => write_new_atomic(dir, &name, &bytes)?,
        Err(e) => return Err(e),
    }
    // The canonical write succeeded. Remove old aliases only after that, and only if
    // unchanged; a provider may independently recreate them, but the list stays unique.
    for e in raw.entries.iter().filter(|e| e.note.id == note.id && e.file != name) {
        let _ = remove_copy(dir, e);
    }
    Ok(SaveOutcome::Saved { file: name, hash })
}

/// Permanently delete all authenticated copies of the logical note, before any sync can
/// recreate it. Only an encrypted ID marker remains, never the content.
pub fn delete(dir: &Path, key: &SecretKey, file: &str, expected_hash: Hash) -> io::Result<()> {
    let _guard = MUTATION.lock().unwrap_or_else(|e| e.into_inner());
    let id = id_from_file(file)?;
    let (raw, deleted) = scan_raw(dir, key);
    if raw.pasta_indisponivel { return Err(io::Error::other("pasta indisponível")); }
    let copies: Vec<_> = raw.entries.iter().filter(|e| e.note.id == id).collect();
    if !deleted.contains(id) {
        let latest = copies.iter().copied().reduce(|a, b| if newer(b, a) { b } else { a });
        // Caller already authenticated this logical ID. If sync removed the file just
        // before the explicit delete, still publish the marker so it cannot reappear.
        if latest.is_some_and(|e| e.hash != expected_hash) {
            return Err(io::Error::other("nota alterada por fora"));
        }
        write_new_atomic(dir, &format!("{id}.deleted"), &encode_deleted(key, id))?;
    }
    // On partial removal, the marker still prevents redisplay; scans retry cleanup.
    let mut result = Ok(());
    for e in copies {
        if let Err(err) = remove_copy(dir, e) { result = Err(err); }
    }
    result
}

/// True for paths whose change should trigger a refresh: non-dot file names.
fn relevant(path: &Path) -> bool {
    path.file_name()
        .map(|n| !n.to_string_lossy().starts_with('.'))
        .unwrap_or(false)
}

/// Keep the returned debouncer alive to keep watching.
pub fn watch(
    dir: &Path,
    on_change: impl Fn() + Send + 'static,
) -> notify::Result<WatchHandle> {
    let mut deb = new_debouncer(Duration::from_millis(500), move |res: DebounceEventResult| {
        match res {
            Ok(DebouncedEventBatch::Events(events)) => {
                if events.iter().any(|e| relevant(&e.path)) {
                    on_change();
                }
            }
            // Missed events: anything may have changed.
            Ok(DebouncedEventBatch::Rescan) => on_change(),
            Ok(_) => {}
            Err(_) => on_change(),
        }
    })?;
    deb.watcher().watch(dir, RecursiveMode::NonRecursive)?;
    Ok(deb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random_key;
    use crate::note::{Color, new_note_id};
    use std::collections::BTreeMap;
    use tempfile::TempDir;

    fn mk(id: &str, html: &str, ed: i64) -> Note {
        Note { id: id.into(), cor: Color::Amarelo, html: html.into(), criada_em: 1, editada_em: ed }
    }

    fn snapshot(d: &Path) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap_or_default()))
            .collect()
    }

    fn saved(o: SaveOutcome) -> (String, Hash) {
        let SaveOutcome::Saved { file, hash } = o;
        (file, hash)
    }

    #[test]
    fn save_new_then_scan_finds_it() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "<b>oi</b>", 5);
        let (file, hash) = saved(save(d.path(), &k, &n, None, None).unwrap());
        assert_eq!(file, format!("{}.note", n.id));
        let r = scan(d.path(), &k);
        assert_eq!(r.unreadable, 0);
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].note, n);
        assert_eq!(r.entries[0].hash, hash);

    }

    #[test]
    fn renamed_copies_are_one_note_and_newest_is_read() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "v1", 5);
        let (file, hash) = saved(save(d.path(), &k, &n, None, None).unwrap());
        let remote = mk(&n.id, "remoto", 6);
        fs::write(d.path().join("provider copy.note"), encode_note(&k, &remote)).unwrap();
        assert_eq!(scan(d.path(), &k).entries.len(), 1);
        assert_eq!(read(d.path(), &k, &file).unwrap().0.html, "remoto");
        let local = mk(&n.id, "local", 7);
        let (same, _) = saved(save(d.path(), &k, &local, Some(&file), Some(hash)).unwrap());
        assert_eq!(same, file);
        assert_eq!(scan(d.path(), &k).entries.len(), 1);
        assert_eq!(read(d.path(), &k, &file).unwrap().0.html, "local");
        assert_eq!(snapshot(d.path()).len(), 1); // older provider alias removed
    }

    #[test]
    fn sequential_bidirectional_sync_uses_one_id_and_monotonic_time() {
        let a = TempDir::new().unwrap();
        let b = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "Windows", 50);
        let (file, _) = saved(save(a.path(), &k, &n, None, None).unwrap());
        fs::copy(a.path().join(&file), b.path().join("renamed by provider.note")).unwrap();
        let (mut remote, h) = read(b.path(), &k, &file).unwrap();
        remote.html = "Omarchy".into();
        remote.cor = Color::Verde;
        remote.editada_em = 10; // clock can lag
        saved(save(b.path(), &k, &remote, Some(&file), Some(h)).unwrap());
        assert_eq!(snapshot(b.path()).len(), 1);
        fs::copy(b.path().join(&file), a.path().join(&file)).unwrap();
        let (n2, _) = read(a.path(), &k, &file).unwrap();
        assert_eq!((n2.id, n2.html, n2.cor, n2.editada_em), (n.id, "Omarchy".into(), Color::Verde, 51));
        assert_eq!(scan(a.path(), &k).entries.len(), 1);
    }

    #[test]
    fn no_recreation_when_missing_or_deleted() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "x", 5);
        let (file, hash) = saved(save(d.path(), &k, &n, None, None).unwrap());
        assert!(save(d.path(), &k, &n, None, None).is_err());
        fs::remove_file(d.path().join(&file)).unwrap();
        assert!(save(d.path(), &k, &n, Some(&file), Some(hash)).is_err());
        assert!(!d.path().join(&file).exists());
    }

    #[test]
    fn deletion_sync_removes_all_copies_and_prevents_resurrection() {
        let a = TempDir::new().unwrap();
        let b = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "secret", 1);
        let (file, _) = saved(save(a.path(), &k, &n, None, None).unwrap());
        let bytes = fs::read(a.path().join(&file)).unwrap();
        fs::write(b.path().join(&file), &bytes).unwrap();
        fs::write(a.path().join("duplicate.note"), &bytes).unwrap();
        let (_, hash) = read(a.path(), &k, &file).unwrap();
        delete(a.path(), &k, &file, hash).unwrap();
        let marker = format!("{}.deleted", n.id);
        assert_eq!(snapshot(a.path()).len(), 1);
        assert_eq!(decode_deleted(&k, &fs::read(a.path().join(&marker)).unwrap()), Some(n.id.clone()));
        fs::copy(a.path().join(&marker), b.path().join("renamed.deleted")).unwrap();
        assert!(scan(b.path(), &k).entries.is_empty());
        assert!(!b.path().join(&file).exists());
        fs::write(b.path().join("resurrected.note"), &bytes).unwrap();
        assert!(read(b.path(), &k, &file).is_err());
        assert!(!b.path().join("resurrected.note").exists());
        assert!(save(b.path(), &k, &n, Some(&file), Some(hash)).is_err());
    }

    #[test]
    fn deletion_during_temporary_absence_still_prevents_return() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "secret", 1);
        let (file, hash) = saved(save(d.path(), &k, &n, None, None).unwrap());
        let bytes = fs::read(d.path().join(&file)).unwrap();
        fs::remove_file(d.path().join(&file)).unwrap();
        delete(d.path(), &k, &file, hash).unwrap();
        fs::write(d.path().join(&file), bytes).unwrap();
        assert!(scan(d.path(), &k).entries.is_empty());
        assert!(!d.path().join(&file).exists());
    }

    #[test]
    fn save_with_matching_hash_overwrites() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "v1", 5);
        let (file, hash) = saved(save(d.path(), &k, &n, None, None).unwrap());
        let n2 = mk(&n.id, "v2", 6);
        let (file2, hash2) = saved(save(d.path(), &k, &n2, Some(&file), Some(hash)).unwrap());
        assert_eq!(file2, file);
        assert_ne!(hash2, hash);
        let r = scan(d.path(), &k);
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].note.html, "v2");
        assert_eq!(r.entries[0].hash, hash2);
        assert_eq!(snapshot(d.path()).len(), 1, "sem tmp sobrando");
    }

    #[test]
    fn scan_handles_sync_artifacts() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        let a = mk(&new_note_id(), "a", 1);
        let b = mk(&new_note_id(), "b", 2);
        fs::write(d.path().join("a (1).note"), encode_note(&k, &a)).unwrap();
        fs::write(d.path().join("b.note.conflict1"), encode_note(&k, &b)).unwrap();
        fs::write(d.path().join(".c.note.tmp"), b"meio escrito").unwrap();
        fs::write(d.path().join("junk.note"), [7u8; 100]).unwrap();
        fs::write(d.path().join("cofre (1).json"), b"{}").unwrap();
        fs::write(d.path().join("readme.txt"), b"oi").unwrap();
        fs::create_dir(d.path().join("sub.note")).unwrap();
        let before = snapshot(d.path());
        let r = scan(d.path(), &k);
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.unreadable, 1);
        assert_eq!(snapshot(d.path()), before);
    }

    #[test]
    fn scan_oversized_note_is_unreadable_without_reading() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        fs::write(d.path().join("big.note"), vec![0u8; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        fs::write(d.path().join("big.bin"), vec![0u8; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        let r = scan(d.path(), &k);
        assert_eq!((r.entries.len(), r.unreadable), (0, 1));
    }

    #[test]
    fn scan_with_wrong_key_counts_unreadable_and_keeps_files() {
        let d = TempDir::new().unwrap();
        let n = mk(&new_note_id(), "a", 1);
        save(d.path(), &random_key(), &n, None, None).unwrap();
        let before = snapshot(d.path());
        let r = scan(d.path(), &random_key());
        assert_eq!((r.entries.len(), r.unreadable), (0, 1));
        assert_eq!(snapshot(d.path()), before);
    }

    #[test]
    fn delete_rejects_path_traversal() {
        let d = TempDir::new().unwrap();
        let sub = d.path().join("pasta");
        fs::create_dir(&sub).unwrap();
        fs::write(d.path().join("fora.note"), b"x").unwrap();
        fs::write(sub.join("dentro.note"), b"x").unwrap();
        fs::write(sub.join(".oculto"), b"x").unwrap();
        for bad in ["../fora.note", "a/b", "a\\b", "..", "", ".oculto", "x..y"] {
            let e = delete(&sub, &random_key(), bad, [0; 32]).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
        assert!(d.path().join("fora.note").exists() && sub.join(".oculto").exists());
        // directories are refused
        fs::create_dir(sub.join("d.note")).unwrap();
        assert!(delete(&sub, &random_key(), "d.note", [0; 32]).is_err());
    }

    #[test]
    fn delete_requires_matching_hash_and_refuses_vault() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        fs::write(d.path().join("cofre.json"), b"{}").unwrap();
        let e = delete(d.path(), &k, "cofre.json", sha(b"{}")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert!(d.path().join("cofre.json").exists());
        let n = mk(&new_note_id(), "x", 1);
        let (file, hash) = saved(save(d.path(), &k, &n, None, None).unwrap());
        assert!(delete(d.path(), &k, &file, [9; 32]).is_err());
        assert!(d.path().join(&file).exists());
        delete(d.path(), &k, &file, hash).unwrap();
        assert!(!d.path().join(&file).exists());
        // save to a vault name is refused
        let e = save(d.path(), &k, &n, Some("cofre.json"), Some(sha(b"{}"))).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read(d.path().join("cofre.json")).unwrap(), b"{}");
    }

    #[test]
    fn scan_missing_dir_is_unavailable() {
        let d = TempDir::new().unwrap();
        let r = scan(&d.path().join("nao-existe"), &random_key());
        assert!(r.pasta_indisponivel && r.entries.is_empty());
        assert!(!scan(d.path(), &random_key()).pasta_indisponivel);
    }

    #[test]
    fn scan_sorted_by_edited_desc() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        for (h, ed) in [("a", 10), ("b", 30), ("c", 20)] {
            save(d.path(), &k, &mk(&new_note_id(), h, ed), None, None).unwrap();
        }
        let r = scan(d.path(), &k);
        let order: Vec<_> = r.entries.iter().map(|e| e.note.html.as_str()).collect();
        assert_eq!(order, ["b", "c", "a"]);
    }

    #[test]
    fn relevant_filters_dotfiles() {
        assert!(relevant(Path::new("/x/abc.note")));
        assert!(!relevant(Path::new("/x/.abc.note.1f.tmp")));
    }

    #[test]
    fn watch_fires_on_new_file() {
        let d = TempDir::new().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let _w = watch(d.path(), move || {
            let _ = tx.send(());
        })
        .unwrap();
        fs::write(d.path().join(".oculto.tmp"), b"x").unwrap();
        fs::write(d.path().join("novo.note"), b"x").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok());
    }

    #[test]
    fn read_returns_note_and_scan_hash() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        let n = mk(&new_note_id(), "<b>oi</b>", 5);
        let (file, hash) = saved(save(d.path(), &k, &n, None, None).unwrap());
        let (got, h) = read(d.path(), &k, &file).unwrap();
        assert_eq!(got, n);
        assert_eq!(h, hash);
        assert_eq!(scan(d.path(), &k).entries[0].hash, h);
    }

    #[test]
    fn read_refuses_bad_names_vault_and_undecryptable() {
        let d = TempDir::new().unwrap();
        let k = random_key();
        fs::write(d.path().join("cofre.json"), b"{}").unwrap();
        fs::write(d.path().join("lixo.note"), b"lixo").unwrap();
        for f in ["../x.note", ".x.note.tmp", "cofre.json", "lixo.note", "nao-existe.note"] {
            assert!(read(d.path(), &k, f).is_err(), "{f}");
        }
        assert!(d.path().join("lixo.note").exists());
    }
}
