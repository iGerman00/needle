#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod burn;
mod card;
mod correct;
mod deck;
mod desktop;
mod genie;
mod glyphs;
mod haze;
mod list;
mod litter;
mod motion;
mod page;
mod player;
mod remove;
mod rename;
mod settings;
mod stage;
mod strip;
mod theme;
mod update;
mod view;
mod widgets;

use desktop::link::{self, Call, Claim};
use eframe::egui;

fn main() -> eframe::Result {
    let settings = settings::Settings::load(&settings::config_file());
    let call = Call {
        paths: std::env::args_os().skip(1).map(std::path::PathBuf::from).filter(|p| p.exists()).filter_map(|p| std::path::absolute(p).ok()).collect(),
        token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
    };
    let listener = match link::claim(&call) {
        Claim::HandedOver => return Ok(()),
        Claim::First(l) => Some(l),
        Claim::Alone => None,
    };
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Needle")
            .with_app_id("needle")
            .with_icon(icon)
            .with_inner_size(if settings.compact { settings.small } else { settings.window })
            .with_min_inner_size(settings::LEAST)
            .with_drag_and_drop(true),
        renderer: eframe::Renderer::Glow,
        multisampling: 4,
        persist_window: false,
        ..Default::default()
    };
    let ran = eframe::run_native("Needle", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, settings, call.paths, listener)))));
    #[cfg(target_os = "linux")]
    desktop::quick::menu::settle();
    ran
}
