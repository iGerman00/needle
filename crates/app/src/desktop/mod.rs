//! What the window toolkit leaves out: dragging files between programs on
//! Linux, and coming to the front when called.

use std::path::{Path, PathBuf};

pub mod bell;
pub mod link;
pub mod quick;
pub mod tray;
#[cfg(target_os = "linux")]
mod kde;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

// Elsewhere drops arrive through the window library instead.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum News {
    /// Files from another program are over the window, or have left it.
    Hover(bool),
    Dropped(Vec<PathBuf>),
    /// A drag that began here is over.
    DragEnded,
}

/// The session bus, with little patience: a window waits for the answer.
#[cfg(target_os = "linux")]
fn bus() -> zbus::Result<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::session()?.method_timeout(std::time::Duration::from_secs(1)).build()
}

/// Repaints the window from another thread.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

#[cfg(target_os = "linux")]
pub use linux::Desktop;
#[cfg(not(target_os = "linux"))]
pub use other::Desktop;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use std::sync::mpsc::{Receiver, Sender, channel};

    enum Back {
        Wayland(wayland::Link),
        X11 { window: u32 },
        None,
    }

    pub struct Desktop {
        back: Back,
        tx: Sender<News>,
        rx: Receiver<News>,
        wake: Wake,
    }

    impl Desktop {
        pub fn new(window: &(impl HasDisplayHandle + HasWindowHandle), wake: Wake) -> Self {
            let (tx, rx) = channel();
            let handles = (window.display_handle().map(|h| h.as_raw()), window.window_handle().map(|h| h.as_raw()));
            let back = match handles {
                (Ok(RawDisplayHandle::Wayland(d)), Ok(RawWindowHandle::Wayland(w))) => {
                    // SAFETY: both pointers belong to the live window; `close` runs before it goes away.
                    match unsafe { wayland::Link::new(d.display.as_ptr(), w.surface.as_ptr(), tx.clone(), wake.clone()) } {
                        Ok(link) => Back::Wayland(link),
                        Err(_) => Back::None,
                    }
                }
                (_, Ok(RawWindowHandle::Xlib(w))) => Back::X11 { window: w.window as u32 },
                (_, Ok(RawWindowHandle::Xcb(w))) => Back::X11 { window: w.window.get() },
                _ => Back::None,
            };
            Self { back, tx, rx, wake }
        }

        pub fn news(&self) -> Option<News> {
            self.rx.try_recv().ok()
        }

        /// Hand files to whatever the pointer is released over.
        pub fn drag(&self, _: &eframe::Frame, paths: &[PathBuf]) -> Result<(), String> {
            let uris = uri_list(paths);
            match &self.back {
                Back::Wayland(link) => link.drag(uris),
                Back::X11 { window } => {
                    let (window, tx, wake) = (*window, self.tx.clone(), self.wake.clone());
                    std::thread::spawn(move || {
                        let _ = x11::drag(window, &uris);
                        let _ = tx.send(News::DragEnded);
                        wake();
                    });
                }
                Back::None => return Err("this desktop does not support it".into()),
            }
            Ok(())
        }

        /// Brings the window up from any thread, even while it is hidden and not
        /// drawing, using the pass the desktop gave whoever called.
        pub fn raiser(&self) -> impl Fn(Option<String>) + Send + Sync + 'static {
            let link = if let Back::Wayland(l) = &self.back { l.remote() } else { None };
            move |token| {
                let Some(l) = &link else { return };
                if let Some(t) = token {
                    l.activate(t);
                }
                if quick::on_kde() {
                    let _ = kde::show();
                }
            }
        }

        pub fn is_wayland(&self) -> bool {
            matches!(self.back, Back::Wayland(_))
        }

        /// Whether the desktop has its own way of hiding, now done. `away`: off the
        /// taskbar as well.
        pub fn hide(&self, away: bool) -> bool {
            away && self.on_kwin() && kde::hide().is_ok()
        }

        fn on_kwin(&self) -> bool {
            self.is_wayland() && quick::on_kde()
        }

        /// Whether closing can leave the window somewhere it can be called back from.
        /// GNOME on Wayland only minimizes it. Other Wayland desktops may do neither.
        pub fn can_stay(&self) -> bool {
            let gnome = || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|p| p.eq_ignore_ascii_case("gnome")));
            !self.is_wayland() || quick::on_kde() || gnome()
        }

        /// Whether a minimized window can be taken off the taskbar.
        pub fn can_tuck(&self) -> bool {
            !self.is_wayland() || quick::on_kde()
        }

        /// Call before hiding a window that is already minimized.
        pub fn withdraw(&self) {
            if let Back::X11 { window } = &self.back {
                let _ = x11::withdraw(*window);
            }
        }

        /// True if the desktop takes care of minimized windows from here on.
        pub fn tuck_minimized(&self, on: bool) -> bool {
            self.on_kwin() && kde::follow(on).is_ok()
        }

        pub fn minimized(&self) -> Option<bool> {
            None
        }

        /// The session is ending, and a window that will not close would hold it up.
        pub fn leaving(&self) -> bool {
            quick::on_kde() && kde::leaving()
        }

        /// Must run while the window still exists.
        pub fn close(&mut self) {
            if self.on_kwin() {
                kde::tidy();
            }
            self.back = Back::None;
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod other {
    use super::*;
    use std::sync::mpsc::{Receiver, Sender, channel};

    pub struct Desktop {
        tx: Sender<News>,
        rx: Receiver<News>,
        wake: Wake,
    }

    impl Desktop {
        pub fn new<T>(_: &T, wake: Wake) -> Self {
            let (tx, rx) = channel();
            Self { tx, rx, wake }
        }

        pub fn news(&self) -> Option<News> {
            self.rx.try_recv().ok()
        }

        pub fn drag(&self, frame: &eframe::Frame, paths: &[PathBuf]) -> Result<(), String> {
            let image = drag::Image::Raw(include_bytes!("../../assets/drag.png").to_vec());
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            let done = move |_: drag::DragResult, _: drag::CursorPosition| {
                let _ = tx.send(News::DragEnded);
                wake();
            };
            drag::start_drag(frame, drag::DragItem::Files(paths.to_vec()), image, done, drag::Options::default()).map_err(|e| e.to_string())
        }

        pub fn raiser(&self) -> impl Fn(Option<String>) + Send + Sync + 'static {
            |_| {
                #[cfg(target_os = "macos")]
                mac::show();
            }
        }

        pub fn hide(&self, _: bool) -> bool {
            #[cfg(target_os = "macos")]
            mac::hide();
            cfg!(target_os = "macos")
        }

        pub fn can_stay(&self) -> bool {
            true
        }

        pub fn can_tuck(&self) -> bool {
            true
        }

        pub fn withdraw(&self) {}

        pub fn tuck_minimized(&self, _: bool) -> bool {
            false
        }

        /// Where the window library does not keep track of it.
        pub fn minimized(&self) -> Option<bool> {
            #[cfg(target_os = "macos")]
            return Some(mac::minimized());
            #[cfg(not(target_os = "macos"))]
            None
        }

        pub fn leaving(&self) -> bool {
            false
        }

        pub fn is_wayland(&self) -> bool {
            false
        }

        pub fn close(&mut self) {}
    }
}

/// Paths as `file://` lines, the format every file manager and DAW understands.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn uri_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for p in paths {
        out.push_str("file://");
        for &b in p.as_os_str().as_encoded_bytes() {
            if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out.push_str("\r\n");
    }
    out
}

/// Files named in dropped or pasted text: `file://` links or plain full paths.
pub fn paths_in(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(|l| l.trim_matches(['\0', ' ', '\r', '"', '\'']))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| match l.strip_prefix("file://") {
            // An optional host name comes before the path.
            Some(rest) => rest.find('/').map(|i| unescape(&rest[i..])),
            None => Path::new(l).is_absolute().then(|| PathBuf::from(l)),
        })
        .collect()
}

fn unescape(s: &str) -> PathBuf {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(out).into()
    }
    #[cfg(not(unix))]
    {
        // file:///C:/Samples
        String::from_utf8_lossy(&out).trim_start_matches('/').into()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn links_round_trip() {
        let odd = vec![PathBuf::from("/a b/100% #1 é.wav"), PathBuf::from("/x/日本.wav")];
        let text = uri_list(&odd);
        assert!(text.starts_with("file:///a%20b/100%25%20%231%20%C3%A9.wav\r\n"));
        assert_eq!(paths_in(&text), odd);
        assert_eq!(paths_in("file://localhost/a.wav\r\n# note\n/b c.wav\nhello\n%zz"), [PathBuf::from("/a.wav"), PathBuf::from("/b c.wav")]);
    }
}
