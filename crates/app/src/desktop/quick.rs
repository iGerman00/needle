//! The quick key: Ctrl+Alt+N from anywhere brings Needle up, ready to search.

/// In words, as the font has no signs for the Mac keys.
pub const KEYS: &str = if cfg!(target_os = "macos") { "Control+Option+N" } else { "Ctrl+Alt+N" };

/// Who watches the keyboard for us.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// We do, while Needle is running.
    Ourselves,
    /// KDE does, through our app menu entry. Also starts Needle when it is closed.
    Kde,
    /// Nobody can: the person binds a key to the `needle` command themselves.
    ByHand,
}

pub fn on_kde() -> bool {
    cfg!(target_os = "linux") && std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|p| p.eq_ignore_ascii_case("kde")))
}

pub fn way(wayland: bool) -> Way {
    match (on_kde(), wayland) {
        (true, _) => Way::Kde,
        (_, true) => Way::ByHand,
        _ => Way::Ourselves,
    }
}

/// Holds the key for as long as it lives.
pub struct Watch(#[allow(dead_code)] global_hotkey::GlobalHotKeyManager);

impl Watch {
    pub fn start(pressed: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        use global_hotkey::hotkey::{Code, HotKey, Modifiers};
        use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        manager.register(HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyN)).map_err(|e| e.to_string())?;
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state == HotKeyState::Pressed {
                pressed();
            }
        }));
        Ok(Self(manager))
    }
}

#[cfg(target_os = "linux")]
pub mod menu {
    //! An app menu entry in the person's own folder, written only when asked for.

    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::Duration;

    const SHORTCUT: &str = "X-KDE-Shortcuts=Ctrl+Alt+N";

    fn entry() -> Option<PathBuf> {
        Some(dirs::data_dir()?.join("applications/needle.desktop"))
    }

    pub fn has_shortcut() -> bool {
        entry().and_then(|e| std::fs::read_to_string(e).ok()).is_some_and(|t| t.lines().any(|l| l == SHORTCUT))
    }

    /// Linux marks the path of a running program whose file was replaced, as an update does.
    fn unmarked(path: PathBuf) -> PathBuf {
        match path.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
            Some(p) if !path.exists() => p.into(),
            _ => path,
        }
    }

    /// The program an entry starts, unless its name needed escaping.
    fn program(entry: &str) -> Option<&Path> {
        let path = entry.lines().find_map(|l| l.strip_prefix("Exec=\""))?.split('"').next()?;
        (!path.contains(['\\', '%'])).then(|| Path::new(path))
    }

    /// Point the entry here if the program it starts is gone: moved, or badly noted.
    pub fn repair() {
        let text = entry().and_then(|e| std::fs::read_to_string(e).ok()).unwrap_or_default();
        if program(&text).is_some_and(|p| !p.exists()) {
            let _ = write(text.lines().any(|l| l == SHORTCUT));
        }
    }

    /// Quote for an `Exec` line.
    fn quoted(p: &Path) -> String {
        let mut out = String::from("\"");
        for c in p.to_string_lossy().chars() {
            match c {
                '"' | '`' | '$' => out.extend(["\\\\", &c.to_string()]),
                '\\' => out.push_str("\\\\\\\\"),
                '%' => out.push_str("%%"),
                c => out.push(c),
            }
        }
        out + "\""
    }

    pub fn write(shortcut: bool) -> io::Result<()> {
        let entry = entry().ok_or(io::ErrorKind::NotFound)?;
        let icon = dirs::data_dir().ok_or(io::ErrorKind::NotFound)?.join("icons/hicolor/512x512/apps/needle.png");
        for d in [&entry, &icon].into_iter().filter_map(|f| f.parent()) {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&icon, include_bytes!("../../assets/icon.png"))?;
        let mut text = include_str!("../../../../packaging/needle.desktop").replace("Exec=needle ", &format!("Exec={} ", quoted(&unmarked(std::env::current_exe()?))));
        if shortcut {
            text = format!("{}\n{SHORTCUT}\n", text.trim_end());
        }
        let old = std::fs::read_to_string(&entry).ok();
        std::fs::write(&entry, &text)?;
        if super::on_kde() {
            let stale = old.is_some_and(|o| o != text);
            std::thread::spawn(move || tell_kde(&entry, stale));
        }
        Ok(())
    }

    static TELLING: Mutex<()> = Mutex::new(());

    /// KDE notices new entries by itself, sooner or later. This makes it now. It never reads
    /// the program or shortcut of an entry it knows again, so a changed one has to go and return.
    fn tell_kde(entry: &Path, stale: bool) {
        let _one = TELLING.lock();
        let sync = || std::process::Command::new("kbuildsycoca6").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        if stale && let Ok(text) = std::fs::read(entry) {
            let _ = std::fs::remove_file(entry);
            let _ = sync();
            for _ in 0..30 {
                if !known_to_kde() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            // Unless it was written anew meanwhile.
            if !entry.exists() {
                let _ = std::fs::write(entry, text);
            }
        }
        let _ = sync();
    }

    fn known_to_kde() -> bool {
        let names = |bus: zbus::blocking::Connection| {
            bus.call_method(Some("org.kde.kglobalaccel"), "/component/needle_desktop", Some("org.kde.kglobalaccel.Component"), "shortcutNames", &())
        };
        crate::desktop::bus().and_then(names).is_ok()
    }

    /// Wait for an entry on its way back, so that quitting doesn't lose it.
    pub fn settle() {
        drop(TELLING.lock());
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_replaced_program_keeps_its_name() {
            assert_eq!(unmarked("/nowhere/needle (deleted)".into()), Path::new("/nowhere/needle"));
            assert_eq!(unmarked("/nowhere/needle".into()), Path::new("/nowhere/needle"));
        }

        #[test]
        fn reads_the_program_back() {
            assert_eq!(program("Name=Needle\nExec=\"/a b/needle\" %F\n"), Some(Path::new("/a b/needle")));
            assert_eq!(program("Exec=\"/a%%b/needle\" %F"), None);
            assert_eq!(program(""), None);
        }
    }
}
