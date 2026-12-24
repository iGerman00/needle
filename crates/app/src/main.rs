#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod list;
mod motion;
mod player;
mod settings;
mod strip;
mod theme;
mod view;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    let settings = settings::Settings::load(&settings::config_file());
    let extra: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).filter(|p: &std::path::PathBuf| p.exists()).collect();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Needle")
            .with_app_id("needle")
            .with_icon(icon)
            .with_inner_size(settings.window)
            .with_min_inner_size([880.0, 560.0])
            .with_drag_and_drop(true),
        renderer: eframe::Renderer::Glow,
        multisampling: 4,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native("Needle", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, settings, extra)))))
}
