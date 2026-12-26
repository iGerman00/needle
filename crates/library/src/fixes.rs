//! Corrections made by hand. Unlike results these cannot be recomputed, so they
//! live in their own readable file rather than in the cache.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use needle_core::Fix;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    /// With the file name, recognises a sound that has been moved.
    size: u64,
    #[serde(flatten)]
    fix: Fix,
}

#[derive(Default, Clone)]
pub(crate) struct Fixes {
    file: Option<PathBuf>,
    by_path: BTreeMap<String, Kept>,
    by_name: HashMap<(String, u64), Fix>,
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

impl Fixes {
    pub fn open(file: &Path) -> Self {
        let by_path: BTreeMap<String, Kept> = match std::fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // Never overwrite what a person typed in, even if it cannot be read.
                let _ = std::fs::rename(file, file.with_extension("unreadable.json"));
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        let by_name = by_path.iter().map(|(p, k)| ((name_of(Path::new(p)), k.size), k.fix)).collect();
        Self { file: Some(file.to_path_buf()), by_path, by_name }
    }

    /// The same corrections, where changes stay in memory.
    pub fn unsaved(&self) -> Self {
        Self { file: None, ..self.clone() }
    }

    pub fn len(&self) -> usize {
        self.by_path.len()
    }

    pub fn get(&self, path: &Path, size: u64) -> Fix {
        if self.by_path.is_empty() {
            return Fix::default();
        }
        match self.by_path.get(path.to_string_lossy().as_ref()) {
            Some(k) => k.fix,
            None => self.by_name.get(&(name_of(path), size)).copied().unwrap_or_default(),
        }
    }

    pub fn set(&mut self, path: &Path, size: u64, fix: Fix) {
        let (p, n) = (path.to_string_lossy().into_owned(), (name_of(path), size));
        if fix.is_empty() {
            // Also under a path it had before it was moved.
            self.by_path.retain(|q, k| *q != p && !(k.size == size && name_of(Path::new(q)) == n.0));
            self.by_name.remove(&n);
        } else {
            self.by_path.insert(p, Kept { size, fix });
            self.by_name.insert(n, fix);
        }
    }

    /// A file was renamed, and its correction goes along.
    pub fn follow(&mut self, from: &Path, to: &Path, size: u64) {
        let fix = self.get(from, size);
        self.by_path.remove(from.to_string_lossy().as_ref());
        if !fix.is_empty() {
            self.set(to, size, fix);
        }
    }

    /// Written beside the target, then swapped in, so a crash cannot leave half a file.
    pub fn save(&self) -> io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = file.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(&self.by_path)?)?;
        std::fs::rename(temp, file)
    }
}
