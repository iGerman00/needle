//! The icon beside the clock. Clicking it calls Needle up or puts it away.

use std::sync::Arc;

use super::bell::{Ask, Bell};

pub const PLACE: &str = if cfg!(target_os = "macos") { "menu bar" } else { "tray" };

const SHOW: &str = "Show Needle";
const CHOOSE: &str = "Check files…";
const QUIT: &str = "Quit Needle";

#[cfg(target_os = "linux")]
mod icon {
    use super::*;
    use ksni::blocking::TrayMethods;
    use ksni::menu::StandardItem;
    use ksni::{Icon, MenuItem, ToolTip};
    use std::sync::mpsc::{Sender, channel};

    struct Item {
        bell: Arc<Bell>,
        icons: Vec<Icon>,
    }

    impl Item {
        fn ring(&self, ask: Ask) {
            self.bell.ring(ask, ksni::current_xdg_activation_token());
        }
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "needle".into()
        }

        fn title(&self) -> String {
            "Needle".into()
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            self.icons.clone()
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip { title: "Needle".into(), ..Default::default() }
        }

        fn activate(&mut self, _: i32, _: i32) {
            self.ring(Ask::TrayClick);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let item = |label: &str, ask: fn() -> Ask| StandardItem { label: label.into(), activate: Box::new(move |t: &mut Self| t.ring(ask())), ..Default::default() }.into();
            vec![item(SHOW, || Ask::Show), item(CHOOSE, || Ask::ChooseFiles), MenuItem::Separator, item(QUIT, || Ask::Quit)]
        }
    }

    fn icons() -> Vec<Icon> {
        let Ok(full) = image::load_from_memory(include_bytes!("../../assets/tray.png")) else { return Vec::new() };
        [16, 22, 24, 32, 44, 48, 64]
            .map(|n| {
                let mut data = full.resize_exact(n, n, image::imageops::FilterType::Lanczos3).into_rgba8().into_vec();
                for pixel in data.as_chunks_mut::<4>().0 {
                    // The tray wants alpha first.
                    pixel.rotate_right(1);
                }
                Icon { width: n as i32, height: n as i32, data }
            })
            .into()
    }

    /// Whether the desktop has a tray at all. Without one a hidden window would be lost.
    pub fn in_place() -> bool {
        const WATCHER: &str = "org.kde.StatusNotifierWatcher";
        let ask = || -> zbus::Result<bool> {
            let answer = crate::desktop::bus()?.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some("org.freedesktop.DBus.Properties"), "Get", &(WATCHER, "IsStatusNotifierHostRegistered"))?;
            Ok(answer.body().deserialize::<zbus::zvariant::Value>()?.downcast()?)
        };
        ask().unwrap_or(false)
    }

    /// Shown for as long as it lives.
    pub struct Tray(#[allow(dead_code)] Sender<()>);

    impl Tray {
        pub fn new(bell: Arc<Bell>) -> Result<Self, String> {
            let (alive, dropped) = channel::<()>();
            // Talks to the desktop, which may be slow to answer or have no tray yet.
            std::thread::spawn(move || {
                if let Ok(shown) = (Item { bell, icons: icons() }).assume_sni_available(true).spawn() {
                    let _ = dropped.recv();
                    shown.shutdown().wait();
                }
            });
            Ok(Self(alive))
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod icon {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub fn in_place() -> bool {
        true
    }

    /// Shown for as long as it lives.
    pub struct Tray(#[allow(dead_code)] TrayIcon);

    #[cfg(windows)]
    fn icon() -> Result<Icon, String> {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetSystemMetrics(index: i32) -> i32;
        }
        const SMALL_ICON_WIDTH: i32 = 49;
        // SAFETY: only reads a number.
        let n = unsafe { GetSystemMetrics(SMALL_ICON_WIDTH) }.max(16) as u32;
        // The one built into the program holds a drawing for each common size.
        Icon::from_resource(1, Some((n, n))).map_err(|e| e.to_string())
    }

    #[cfg(not(windows))]
    fn icon() -> Result<Icon, String> {
        let image = image::load_from_memory(include_bytes!("../../assets/menubar.png")).map_err(|e| e.to_string())?.into_rgba8();
        let (w, h) = image.dimensions();
        Icon::from_rgba(image.into_vec(), w, h).map_err(|e| e.to_string())
    }

    impl Tray {
        /// Must run on the main thread.
        pub fn new(bell: Arc<Bell>) -> Result<Self, String> {
            let menu = Menu::new();
            let item = |id, text| MenuItem::with_id(id, text, true, None);
            menu.append_items(&[&item("show", SHOW), &item("choose", CHOOSE), &PredefinedMenuItem::separator(), &item("quit", QUIT)]).map_err(|e| e.to_string())?;
            #[cfg(target_os = "macos")]
            let icon = TrayIconBuilder::new().with_icon_templated(icon()?);
            #[cfg(not(target_os = "macos"))]
            let icon = TrayIconBuilder::new().with_icon(icon()?);
            let shown = icon
                .with_tooltip("Needle")
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .build()
                .map_err(|e| e.to_string())?;
            let b = bell.clone();
            TrayIconEvent::set_event_handler(Some(move |e| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    b.ring(Ask::TrayClick, None);
                }
            }));
            MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
                let ask = match e.id().as_ref() {
                    "show" => Ask::Show,
                    "choose" => Ask::ChooseFiles,
                    "quit" => Ask::Quit,
                    _ => return,
                };
                bell.ring(ask, None);
            })));
            Ok(Self(shown))
        }
    }
}

pub use icon::{Tray, in_place};
