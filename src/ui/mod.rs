pub mod overlays;
pub mod timeline;
pub mod widgets;

use egui::Color32;
use std::time::Duration;

pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x00, 0x78, 0xD7);
pub const ACCENT_BLUE_BRIGHT: Color32 = Color32::from_rgb(0x1E, 0x96, 0xFF);
pub const ACCENT_BLUE_GLOW: Color32 = Color32::from_rgb(0x2A, 0xA4, 0xFF);
pub const CLOSE_RED: Color32 = Color32::from_rgb(0xE8, 0x11, 0x23);
pub const SUCCESS_GREEN: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);
pub const ERROR_RED: Color32 = Color32::from_rgb(0xE7, 0x4C, 0x3C);

pub const AUTO_HIDE_DELAY: Duration = Duration::from_millis(2400);
pub const TITLE_AUTO_HIDE_DELAY: Duration = Duration::from_millis(2600);
pub const TOAST_DURATION: Duration = Duration::from_secs(4);
pub const TOAST_FADE_IN_SEC: f32 = 0.16;
pub const TOAST_FADE_OUT_SEC: f32 = 0.40;
pub const SCRUB_SEEK_INTERVAL: Duration = Duration::from_millis(33);
pub const SCRUB_MIN_DELTA_SEC: f64 = 0.04;
pub const WINDOW_SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
pub const SINGLE_CLICK_DELAY: Duration = Duration::from_millis(190);
pub const TOOLTIP_HOVER_DELAY: Duration = Duration::from_millis(280);

pub const BOTTOM_CONTROLS_SCRIM_H: f32 = 82.0;
pub const BOTTOM_TITLE_SCRIM_H: f32 = 168.0;
pub const BOTTOM_CONTROLS_HIT_H: f32 = 86.0;
pub const TOP_BTN_H: f32 = 30.0;
pub const TOP_BTN_W: f32 = 44.0;
pub const SIDE_NAV_W: f32 = 34.0;
pub const SIDE_NAV_H: f32 = 78.0;
pub const MIN_TRIM_GAP_SEC: f64 = 0.1;
