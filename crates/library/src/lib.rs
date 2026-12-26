//! Keeps large folders analysed without getting in anyone's way: low-priority
//! workers, results cached by path, size and modification time.
//!
//! Audio files are only ever opened for reading. Their names change only in [`rename`].

pub mod export;
mod fixes;
mod removed;
pub mod rename;
mod store;
mod workers;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::UNIX_EPOCH;

use needle_core::{Analysis, Fix, NameHint, decode};

pub use store::{Record, Store};
use workers::{Job, Pool};

/// Bump when detection changes enough that cached results should be redone.
pub const ENGINE_VERSION: u32 = 3;

#[derive(Debug, Clone)]
pub enum Status {
    Waiting,
    Ready(Arc<Analysis>),
    Failed(Arc<str>),
}

impl Status {
    pub fn ready(&self) -> Option<&Analysis> {
        if let Self::Ready(a) = self { Some(a) } else { None }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// Lowercase name and nearest folders, for searching.
    pub haystack: String,
    pub root: usize,
    /// Added by itself rather than found in a folder.
    pub single: bool,
    pub size: u64,
    pub modified: u64,
    pub status: Status,
}

#[derive(Debug, Clone)]
pub struct Root {
    pub path: PathBuf,
    pub scanning: bool,
    pub missing: bool,
    pub files: usize,
}

struct Found {
    path: PathBuf,
    size: u64,
    modified: u64,
}

enum Event {
    Cache(HashMap<Vec<u8>, Record>),
    Found(usize, Vec<Found>),
    Scanned { root: usize, missing: bool },
    Done { id: usize, path: PathBuf, size: u64, modified: u64, result: Result<Box<Analysis>, String> },
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Library {
    pub entries: Vec<Entry>,
    pub roots: Vec<Option<Root>>,
    index: HashMap<PathBuf, usize>,
    cache: Option<HashMap<Vec<u8>, Record>>,
    waiting_roots: Vec<usize>,
    store: Option<store::Writer>,
    fixes: fixes::Fixes,
    removed: removed::Removed,
    /// Names files had before, which a scan under way may still report.
    left: HashSet<PathBuf>,
    pool: Pool,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    wake: Wake,
    done: usize,
    /// Set when the cache could not be opened; the app still works without it.
    pub cache_error: Option<String>,
}

fn cache_key(path: &Path) -> Vec<u8> {
    path.as_os_str().as_encoded_bytes().to_vec()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn haystack(path: &Path, root: &Path) -> String {
    let from = root.parent().unwrap_or(root);
    path.strip_prefix(from).unwrap_or(path).to_string_lossy().to_lowercase()
}

impl Library {
    /// `wake` is called from background threads whenever [`Self::poll`] has news.
    pub fn open(cache_file: &Path, threads: usize, wake: Wake) -> Self {
        match Store::open(cache_file) {
            Ok(s) => Self::new(Some(s), None, threads, wake),
            Err(e) => Self::new(None, Some(e), threads, wake),
        }
    }

    /// A library that writes nothing down: gone when dropped.
    pub fn unsaved(threads: usize, wake: Wake) -> Self {
        Self::new(None, None, threads, wake)
    }

    fn new(store: Option<Store>, cache_error: Option<String>, threads: usize, wake: Wake) -> Self {
        let (tx, rx) = channel();
        let mut lib = Self {
            entries: Vec::new(),
            roots: Vec::new(),
            index: HashMap::new(),
            cache: store.is_none().then(HashMap::new),
            waiting_roots: Vec::new(),
            store: None,
            fixes: fixes::Fixes::default(),
            removed: removed::Removed::default(),
            left: HashSet::new(),
            pool: Pool::new(threads, tx.clone(), wake.clone()),
            tx: tx.clone(),
            rx,
            wake: wake.clone(),
            done: 0,
            cache_error,
        };
        if let Some(store) = store {
            let store = Arc::new(store);
            lib.store = Some(store::Writer::new(store.clone()));
            std::thread::spawn(move || {
                let _ = tx.send(Event::Cache(store.load()));
                wake();
            });
        }
        lib
    }

    /// Read corrections from `file` and keep new ones there. Call before adding folders.
    pub fn keep_fixes_in(&mut self, file: &Path) {
        self.fixes = fixes::Fixes::open(file);
    }

    /// Remember removed sounds in `file`. Call before adding folders.
    pub fn keep_removed_in(&mut self, file: &Path) {
        self.removed = removed::Removed::open(file);
    }

    /// Go by the corrections in `other`, without adding to them.
    pub fn borrow_fixes(&mut self, other: &Self) {
        self.fixes = other.fixes.unsaved();
    }

    /// Take over what `other` knows about these sounds, so that adding them here
    /// needs no second analysis. The caller still adds the files or folders.
    pub fn learn(&mut self, other: &Self, ids: &[usize]) -> std::io::Result<()> {
        for e in ids.iter().filter_map(|&i| other.entries.get(i)) {
            let Status::Ready(a) = &e.status else { continue };
            if a.fix != self.fixes.get(&e.path, e.size) {
                self.fixes.set(&e.path, e.size, a.fix);
            }
            if let Some(&i) = self.index.get(&e.path) {
                if let Status::Ready(mine) = &mut self.entries[i].status {
                    Arc::make_mut(mine).fix = a.fix;
                }
                continue;
            }
            let record = Record { version: ENGINE_VERSION, size: e.size, modified: e.modified, result: Ok((**a).clone()) };
            if let Some(w) = &self.store {
                w.put(cache_key(&e.path), record.clone());
            }
            if let Some(c) = &mut self.cache {
                c.insert(cache_key(&e.path), record);
            }
        }
        self.fixes.save()
    }

    pub fn fix_count(&self) -> usize {
        self.fixes.len()
    }

    pub fn find(&self, path: &Path) -> Option<usize> {
        self.index.get(path).copied()
    }

    /// Correct these sounds by hand. `change` turns each one's corrections into new ones.
    pub fn fix(&mut self, ids: &[usize], change: impl Fn(&Analysis) -> Fix) -> std::io::Result<()> {
        for &id in ids {
            let Some(e) = self.entries.get_mut(id) else { continue };
            let Status::Ready(a) = &mut e.status else { continue };
            let a = Arc::make_mut(a);
            a.fix = change(a);
            self.fixes.set(&e.path, e.size, a.fix);
        }
        self.fixes.save()
    }

    /// Analyse these again, first in line. Corrections stay.
    pub fn redo(&mut self, ids: &[usize]) {
        let mut jobs = Vec::new();
        for &id in ids {
            let Some(e) = self.entries.get_mut(id) else { continue };
            if matches!(e.status, Status::Waiting) {
                continue;
            }
            e.status = Status::Waiting;
            self.done -= 1;
            jobs.push(Job::new(id, e));
        }
        self.pool.push(jobs);
        ids.iter().rev().for_each(|&id| self.pool.prioritise(id));
    }

    /// Add a folder or a single file. Adding it again rescans it.
    pub fn add(&mut self, path: &Path) -> usize {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let id = match self.roots.iter().position(|r| r.as_ref().is_some_and(|r| r.path == path)) {
            Some(i) => i,
            None => {
                self.roots.push(Some(Root { path, scanning: false, missing: false, files: 0 }));
                self.roots.len() - 1
            }
        };
        self.rescan(id);
        id
    }

    pub fn rescan(&mut self, id: usize) {
        let Some(Some(root)) = self.roots.get_mut(id) else { return };
        if root.scanning {
            return;
        }
        root.scanning = true;
        if self.cache.is_none() {
            self.waiting_roots.push(id);
            return;
        }
        let (path, tx, wake) = (root.path.clone(), self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || scan(id, &path, &tx, &wake));
    }

    /// Forget a folder. Files on disk and cached results stay.
    pub fn remove_root(&mut self, id: usize) {
        if let Some(root) = self.roots.get_mut(id).and_then(Option::take)
            && self.removed.forget(&root.path) > 0
        {
            // Worst case the list keeps a few names nothing refers to.
            let _ = self.removed.save();
        }
        self.drop_entries(|e| e.root == id);
    }

    /// Take single sounds out, and keep them out when their folder is scanned again.
    /// Files on disk stay. Entry numbers shift.
    pub fn remove(&mut self, ids: &[usize]) -> std::io::Result<()> {
        let mut gone = HashSet::new();
        for e in ids.iter().filter_map(|&i| self.entries.get(i)) {
            if e.single {
                self.roots[e.root] = None;
            } else if gone.insert(e.path.clone()) {
                self.removed.add(e.path.clone());
                if let Some(Some(r)) = self.roots.get_mut(e.root) {
                    r.files -= 1;
                }
            }
        }
        let roots = &self.roots;
        let lost: HashSet<usize> = (0..roots.len()).filter(|&i| roots[i].is_none()).collect();
        self.drop_entries(|e| lost.contains(&e.root) || gone.contains(&e.path));
        self.removed.save()
    }

    /// How many sounds were removed from this folder.
    pub fn removed_from(&self, folder: &Path) -> usize {
        self.removed.within(folder)
    }

    /// Keep track of files that were renamed, with their results and corrections. Entry
    /// numbers stay.
    pub fn follow(&mut self, moves: &[(PathBuf, PathBuf)]) -> std::io::Result<()> {
        let mut waiting = false;
        for (from, to) in moves {
            self.left.insert(from.clone());
            self.left.remove(to);
            let Some(id) = self.index.remove(from) else { continue };
            self.index.insert(to.clone(), id);
            let e = &mut self.entries[id];
            self.fixes.follow(from, to, e.size);
            self.removed.forget(to);
            e.path = to.clone();
            e.name = name_of(to);
            if let Some(Some(r)) = self.roots.get_mut(e.root) {
                if e.single {
                    r.path = to.clone();
                }
                e.haystack = haystack(to, &r.path);
            }
            match &mut e.status {
                Status::Ready(a) => {
                    // What the name says may have changed along with it.
                    Arc::make_mut(a).hint = NameHint::from_path(to);
                    let record = Record { version: ENGINE_VERSION, size: e.size, modified: e.modified, result: Ok((**a).clone()) };
                    if let Some(w) = &self.store {
                        w.put(cache_key(to), record);
                    }
                }
                Status::Waiting => waiting = true,
                Status::Failed(_) => {}
            }
        }
        if waiting {
            self.queue_again();
        }
        self.fixes.save()?;
        self.removed.save()
    }

    /// Let removed sounds back in: this file, or all in this folder. They appear when
    /// the folder is next scanned. Returns how many there were.
    pub fn bring_back(&mut self, path: &Path) -> std::io::Result<usize> {
        let n = self.removed.forget(path);
        if n > 0 {
            self.removed.save()?;
        }
        Ok(n)
    }

    fn drop_entries(&mut self, drop: impl Fn(&Entry) -> bool) {
        let (out, kept) = std::mem::take(&mut self.entries).into_iter().partition(|e| drop(e));
        self.entries = kept;
        // Remembered, so that adding these again needs no second analysis.
        if let Some(cache) = &mut self.cache {
            let out: Vec<Entry> = out;
            for e in out {
                if let Status::Ready(a) = e.status {
                    cache.insert(cache_key(&e.path), Record { version: ENGINE_VERSION, size: e.size, modified: e.modified, result: Ok(Arc::unwrap_or_clone(a)) });
                }
            }
        }
        self.index = self.entries.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect();
        self.done = self.entries.iter().filter(|e| !matches!(e.status, Status::Waiting)).count();
        self.queue_again();
    }

    fn queue_again(&self) {
        self.pool.clear();
        // Ids moved, so what was queued is queued again. Answers still on their way are
        // recognised by their path.
        let jobs = self.entries.iter().enumerate().filter(|(_, e)| matches!(e.status, Status::Waiting)).map(|(i, e)| Job::new(i, e)).collect();
        self.pool.push(jobs);
    }

    /// Analyse this one before anything else.
    pub fn prioritise(&self, id: usize) {
        self.pool.prioritise(id);
    }

    pub fn set_paused(&self, paused: bool) {
        self.pool.set_paused(paused);
    }

    /// Start no new analysis while `held`, so a preview gets the disk to itself.
    pub fn hold(&self, held: bool) {
        self.pool.hold(held);
    }

    pub fn set_threads(&mut self, n: usize) {
        self.pool.set_threads(n);
    }

    /// (finished, total)
    pub fn progress(&self) -> (usize, usize) {
        (self.done, self.entries.len())
    }

    pub fn busy(&self) -> bool {
        self.cache.is_none() || self.done < self.entries.len() || self.roots.iter().flatten().any(|r| r.scanning)
    }

    /// Apply background results. Returns true if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        // Bounded so a flood of results never stalls a frame.
        for _ in 0..4096 {
            let Ok(event) = self.rx.try_recv() else { break };
            changed = true;
            match event {
                Event::Cache(c) => {
                    self.cache = Some(c);
                    for id in std::mem::take(&mut self.waiting_roots) {
                        if let Some(Some(r)) = self.roots.get_mut(id) {
                            r.scanning = false;
                        }
                        self.rescan(id);
                    }
                }
                Event::Found(root, files) => self.take_files(root, files),
                Event::Scanned { root, missing } => {
                    if let Some(Some(r)) = self.roots.get_mut(root) {
                        r.scanning = false;
                        r.missing = missing;
                    }
                }
                Event::Done { id, path, size, modified, result } => {
                    // Its number may have changed since the work was handed out.
                    let id = if self.entries.get(id).is_some_and(|e| e.path == path) { Some(id) } else { self.index.get(&path).copied() };
                    let Some(e) = id.and_then(|i| self.entries.get_mut(i)) else { continue };
                    // Stale answer for a file that changed, or one answered twice.
                    if e.size != size || e.modified != modified || !matches!(e.status, Status::Waiting) {
                        continue;
                    }
                    if let Some(w) = &self.store {
                        w.put(cache_key(&e.path), Record { version: ENGINE_VERSION, size, modified, result: result.clone().map(|a| *a) });
                    }
                    e.status = match result {
                        Ok(mut a) => {
                            a.fix = self.fixes.get(&e.path, e.size);
                            Status::Ready(Arc::new(*a))
                        }
                        Err(e) => Status::Failed(e.into()),
                    };
                    self.done += 1;
                }
            }
        }
        changed
    }

    fn take_files(&mut self, root: usize, files: Vec<Found>) {
        let Some(Some(r)) = self.roots.get_mut(root) else { return };
        let base = r.path.clone();
        let mut jobs = Vec::new();
        for f in files {
            if f.path != base && self.removed.has(&f.path) || self.left.contains(&f.path) && !f.path.exists() {
                continue;
            }
            let cached = self.cache.as_mut().and_then(|c| c.remove(&cache_key(&f.path)));
            let status = match cached {
                Some(c) if c.version == ENGINE_VERSION && c.size == f.size && c.modified == f.modified => match c.result {
                    Ok(mut a) => {
                        a.fix = self.fixes.get(&f.path, f.size);
                        Status::Ready(Arc::new(a))
                    }
                    Err(e) => Status::Failed(e.into()),
                },
                _ => Status::Waiting,
            };
            let ready = !matches!(status, Status::Waiting);
            let id = match self.index.get(&f.path) {
                Some(&i) => {
                    let e = &mut self.entries[i];
                    if e.size == f.size && e.modified == f.modified {
                        continue;
                    }
                    if !matches!(e.status, Status::Waiting) {
                        self.done -= 1;
                    }
                    (e.size, e.modified, e.status) = (f.size, f.modified, status);
                    i
                }
                None => {
                    let name = name_of(&f.path);
                    let haystack = haystack(&f.path, &base);
                    self.index.insert(f.path.clone(), self.entries.len());
                    let single = f.path == base;
                    self.entries.push(Entry { path: f.path, name, haystack, root, single, size: f.size, modified: f.modified, status });
                    if let Some(Some(r)) = self.roots.get_mut(root) {
                        r.files += 1;
                    }
                    self.entries.len() - 1
                }
            };
            if ready {
                self.done += 1;
            } else {
                jobs.push(Job::new(id, &self.entries[id]));
            }
        }
        self.pool.push(jobs);
    }
}

/// Places in a Mac's home folder that make the system ask for permission and hold no
/// sample library. Skipped on the way through, but not when they were asked for.
fn off_limits(path: &Path, root: &Path, home: &Path) -> bool {
    const LIBRARIES: [&str; 4] = ["photoslibrary", "photolibrary", "musiclibrary", "tvlibrary"];
    let system = home.join("Library");
    let in_system = path.parent() == Some(&system) && !root.starts_with(&system) && path.file_name().is_some_and(|n| n != "Audio");
    in_system || path != root && path.extension().is_some_and(|e| LIBRARIES.iter().any(|l| e.eq_ignore_ascii_case(l)))
}

fn scan(root: usize, path: &Path, tx: &Sender<Event>, wake: &Wake) {
    // A Mac asks once for each thread waiting at the same folder, so there they take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = cfg!(target_os = "macos").then(|| TURN.lock());
    let home = if cfg!(target_os = "macos") { std::env::home_dir() } else { None };
    let missing = !path.exists();
    let mut batch = Vec::new();
    let walk = walkdir::WalkDir::new(path).follow_links(false).sort_by_file_name().into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        e.depth() == 0 || !(name.starts_with('.') || name == "__MACOSX" || name == "$RECYCLE.BIN" || name == "System Volume Information" || home.as_ref().is_some_and(|h| off_limits(e.path(), path, h)))
    });
    for entry in walk.flatten() {
        if !entry.file_type().is_file() || !decode::is_supported(entry.path()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        batch.push(Found { path: entry.into_path(), size: meta.len(), modified });
        if batch.len() == 512 {
            if tx.send(Event::Found(root, std::mem::take(&mut batch))).is_err() {
                return;
            }
            wake();
        }
    }
    let _ = tx.send(Event::Found(root, batch));
    let _ = tx.send(Event::Scanned { root, missing });
    wake();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_out_of_private_mac_folders() {
        let off = |path: &str, root: &str| off_limits(Path::new(path), Path::new(root), Path::new("/Users/me"));
        assert!(off("/Users/me/Library/Containers", "/Users/me"));
        assert!(off("/Users/me/Pictures/Photos Library.photoslibrary", "/Users/me/Pictures"));
        assert!(!off("/Users/me/Library", "/Users/me"));
        assert!(!off("/Users/me/Library/Audio", "/Users/me"));
        assert!(!off("/Users/me/Library/Audio/Apple Loops", "/Users/me"));
        assert!(!off("/Users/me/Library/Samples", "/Users/me/Library"));
        assert!(!off("/Users/me/Downloads/Library/Kicks", "/Users/me"));
    }
}
