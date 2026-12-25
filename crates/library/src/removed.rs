//! Sounds taken out of the library while their folder stays in it. Kept in a file
//! of its own, so that scanning the folder again does not bring them back.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Removed {
    file: Option<PathBuf>,
    paths: BTreeSet<PathBuf>,
}

impl Removed {
    pub fn open(file: &Path) -> Self {
        let paths = match std::fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                let _ = std::fs::rename(file, file.with_extension("unreadable.json"));
                BTreeSet::new()
            }),
            Err(_) => BTreeSet::new(),
        };
        Self { file: Some(file.to_path_buf()), paths }
    }

    pub fn has(&self, path: &Path) -> bool {
        self.paths.contains(path)
    }

    pub fn within(&self, path: &Path) -> usize {
        self.paths.iter().filter(|p| p.starts_with(path)).count()
    }

    pub fn add(&mut self, path: PathBuf) {
        self.paths.insert(path);
    }

    /// Forget about this file, or everything in this folder. Returns how many there were.
    pub fn forget(&mut self, path: &Path) -> usize {
        let before = self.paths.len();
        self.paths.retain(|p| !p.starts_with(path));
        before - self.paths.len()
    }

    /// Written beside the target, then swapped in, so a crash cannot leave half a file.
    pub fn save(&self) -> io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = file.with_extension("tmp");
        // A name that is not valid Unicode cannot be written as JSON, and lasts until Needle closes.
        let paths: Vec<&str> = self.paths.iter().filter_map(|p| p.to_str()).collect();
        std::fs::write(&temp, serde_json::to_vec_pretty(&paths)?)?;
        std::fs::rename(temp, file)
    }
}
