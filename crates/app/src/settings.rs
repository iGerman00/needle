use std::path::{Path, PathBuf};

use needle_core::{Key, Notation, key::Naming};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Effort {
    /// One worker.
    Gentle,
    #[default]
    Balanced,
    Everything,
}

impl Effort {
    pub const ALL: [Self; 3] = [Self::Gentle, Self::Balanced, Self::Everything];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gentle => "Gentle",
            Self::Balanced => "Balanced",
            Self::Everything => "Full speed",
        }
    }

    pub fn meaning(self) -> String {
        match (self, self.threads()) {
            (Self::Gentle, _) => "Listens to one sound at a time. For working in other programs meanwhile.".into(),
            (Self::Balanced, n) => format!("Listens to {n} at a time and leaves the rest of the processor free."),
            (Self::Everything, n) => format!("Listens to {n} at a time, on the whole processor. Quickest, but other audio may stutter."),
        }
    }

    pub fn threads(self) -> usize {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        match self {
            Self::Gentle => 1,
            Self::Balanced => (cores / 2).clamp(1, 8),
            Self::Everything => cores,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub folders: Vec<PathBuf>,
    pub notation: Notation,
    pub naming: Naming,
    /// Show how far each sound is from this key.
    pub target: Option<Key>,
    pub trust_labels: bool,
    /// Show the nearest key where none is clear.
    pub guess: bool,
    pub autoplay: bool,
    pub level_previews: bool,
    pub reduce_motion: bool,
    /// Flat black instead of the console.
    pub boring: bool,
    /// Say what renaming can break before doing it.
    pub warn_renaming: bool,
    pub effort: Effort,
    pub volume: f32,
    pub window: [f32; 2],
    /// Size of the small window.
    pub small: [f32; 2],
    pub compact: bool,
    /// Check is on show rather than the library.
    pub checking: bool,
    pub on_top: bool,
    /// Watch for the quick key while running, where the desktop does not do it for us.
    pub quick_key: bool,
    pub tray: bool,
    /// Closing the window only hides it.
    pub close_to_tray: bool,
    pub minimize_to_tray: bool,
    /// Ask GitHub once a day for a newer version.
    pub updates: bool,
    /// When that was last done, in seconds since 1970.
    pub asked: u64,
    /// The newest version it named.
    pub latest: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            notation: Notation::Sharps,
            naming: Naming::AsFound,
            target: None,
            trust_labels: true,
            guess: false,
            autoplay: true,
            level_previews: false,
            reduce_motion: false,
            boring: false,
            warn_renaming: true,
            effort: Effort::Balanced,
            volume: 0.8,
            window: [1240.0, 800.0],
            small: [460.0, 640.0],
            compact: false,
            checking: false,
            on_top: false,
            quick_key: false,
            tray: true,
            close_to_tray: true,
            minimize_to_tray: false,
            updates: true,
            asked: 0,
            latest: String::new(),
        }
    }
}

/// From this width the full console fits; below it the small layout takes over.
pub const WIDE: f32 = 880.0;
pub const LEAST: [f32; 2] = [400.0, 380.0];

/// Corrections made by hand. Kept with documents rather than caches.
pub fn fixes_file() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Needle").join("corrections.json")
}

/// Sounds removed from folders that stay in the library.
pub fn removed_file() -> PathBuf {
    fixes_file().with_file_name("removed.json")
}

pub fn config_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("Needle").join("settings.json")
}

pub fn cache_file() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("Needle").join("results.redb")
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::default() };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut s) => {
                s.volume = s.volume.clamp(0.0, 1.0);
                s.window = [s.window[0].clamp(WIDE, 8000.0), s.window[1].clamp(560.0, 8000.0)];
                s.small = [s.small[0].clamp(LEAST[0], WIDE - 1.0), s.small[1].clamp(LEAST[1], 8000.0)];
                s
            }
            Err(_) => {
                // Keep the unreadable file for the person to recover from.
                let _ = std::fs::rename(path, path.with_extension("unreadable.json"));
                Self::default()
            }
        }
    }

    /// Written beside the target, then swapped in, so a crash cannot leave half a file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temp, path)
    }
}
