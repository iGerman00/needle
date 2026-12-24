//! Keeps large folders analysed without getting in anyone's way: low-priority
//! workers, results cached by path, size and modification time.
//!
//! Audio files are only ever opened for reading.

pub mod export;
mod store;
mod workers;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::UNIX_EPOCH;

use needle_core::{Analysis, decode};

pub use store::{Record, Store};
use workers::{Job, Pool};

/// Bump when detection changes enough that cached results should be redone.
pub const ENGINE_VERSION: u32 = 2;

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
    Done { id: usize, size: u64, modified: u64, result: Result<Box<Analysis>, String> },
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Library {
    pub entries: Vec<Entry>,
    pub roots: Vec<Option<Root>>,
    index: HashMap<PathBuf, usize>,
    cache: Option<HashMap<Vec<u8>, Record>>,
    waiting_roots: Vec<usize>,
    store: Option<store::Writer>,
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

impl Library {
    /// `wake` is called from background threads whenever [`Self::poll`] has news.
    pub fn open(cache_file: &Path, threads: usize, wake: Wake) -> Self {
        let (tx, rx) = channel();
        let mut cache_error = None;
        let store = match Store::open(cache_file) {
            Ok(s) => Some(s),
            Err(e) => {
                cache_error = Some(e);
                None
            }
        };
        let mut lib = Self {
            entries: Vec::new(),
            roots: Vec::new(),
            index: HashMap::new(),
            cache: store.is_none().then(HashMap::new),
            waiting_roots: Vec::new(),
            store: None,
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
        if let Some(r) = self.roots.get_mut(id) {
            *r = None;
        }
        self.pool.clear();
        self.entries.retain(|e| e.root != id);
        self.index = self.entries.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect();
        self.done = self.entries.iter().filter(|e| !matches!(e.status, Status::Waiting)).count();
        // Ids moved, so anything still in flight is matched against the new generation.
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
                Event::Done { id, size, modified, result } => {
                    let Some(e) = self.entries.get_mut(id) else { continue };
                    // Stale answer for a file that changed or moved in the list.
                    if e.size != size || e.modified != modified || !matches!(e.status, Status::Waiting) {
                        continue;
                    }
                    if let Some(w) = &self.store {
                        w.put(cache_key(&e.path), Record { version: ENGINE_VERSION, size, modified, result: result.clone().map(|a| *a) });
                    }
                    e.status = match result {
                        Ok(a) => Status::Ready(Arc::new(*a)),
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
            let cached = self.cache.as_mut().and_then(|c| c.remove(&cache_key(&f.path)));
            let status = match cached {
                Some(c) if c.version == ENGINE_VERSION && c.size == f.size && c.modified == f.modified => match c.result {
                    Ok(a) => Status::Ready(Arc::new(a)),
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
                    let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let from = base.parent().unwrap_or(&base);
                    let haystack = f.path.strip_prefix(from).unwrap_or(&f.path).to_string_lossy().to_lowercase();
                    self.index.insert(f.path.clone(), self.entries.len());
                    self.entries.push(Entry { path: f.path, name, haystack, root, size: f.size, modified: f.modified, status });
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

fn scan(root: usize, path: &Path, tx: &Sender<Event>, wake: &Wake) {
    let missing = !path.exists();
    let mut batch = Vec::new();
    let walk = walkdir::WalkDir::new(path).follow_links(false).sort_by_file_name().into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        e.depth() == 0 || !(name.starts_with('.') || name == "__MACOSX" || name == "$RECYCLE.BIN" || name == "System Volume Information")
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
