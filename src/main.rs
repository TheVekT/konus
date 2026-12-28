#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod file_watch;
mod i18n;
mod icons;
mod mpv_ffi;
mod player;
mod trim;
mod ui;
mod win32;

use app::VideoPlayerApp;
use config::{display_title_without_ext, AppConfig, MIN_WINDOW_H, MIN_WINDOW_W};
use std::path::PathBuf;

const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

fn main() -> eframe::Result<()> {
    let initial_file = std::env::args_os().nth(1).map(PathBuf::from);
    let initial_title = initial_file
        .as_deref()
        .map(display_title_without_ext)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Konus".to_string());

    let config = AppConfig::load();
    let icon = egui::IconData {
        rgba: APP_ICON_RGBA.to_vec(),
        width: 64,
        height: 64,
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(initial_title)
        .with_icon(icon)
        .with_inner_size(config.validated_window_size())
        .with_min_inner_size([MIN_WINDOW_W, MIN_WINDOW_H])
        .with_decorations(false)
        .with_drag_and_drop(true)
        .with_active(true);

    if let Some(pos) = config.validated_window_pos() {
        viewport = viewport.with_position(pos);
    }
    // On Windows with a saved DPI-exact physical rect, `VideoPlayerApp::new` applies
    // `apply_physical_rect` first so maximizing lands on the exact previously used monitor!
    let defer_win_maximize = cfg!(windows) && config.validated_phys_rect().is_some();
    if !config.window_fullscreen && config.window_maximized && !defer_win_maximize {
        viewport = viewport.with_maximized(true);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "Konus",
        native_options,
        Box::new(move |cc| Ok(Box::new(VideoPlayerApp::new(cc, config, initial_file)))),
    )
}
