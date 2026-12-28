use egui::{Color32, ColorImage, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Vec2};
use std::f32::consts::TAU;

const UI_ICONS_ALPHA: &[u8] = include_bytes!("../assets/ui_icons_alpha.bin");
const TILE_SIZE: usize = 64;
const ICON_COUNT: usize = 22;
const ATLAS_W: usize = TILE_SIZE * ICON_COUNT;
const ATLAS_H: usize = TILE_SIZE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
#[repr(usize)]
pub enum UiIcon {
    VolMute = 0,
    Vol0 = 1,
    Vol1 = 2,
    Vol2 = 3,
    Vol3 = 4,
    SkipBack10 = 5,
    SkipFwd10 = 6,
    Play = 7,
    Pause = 8,
    Trim = 9,
    FullscreenEnter = 10,
    FullscreenExit = 11,
    WinMin = 12,
    WinMax = 13,
    WinRestore = 14,
    WinClose = 15,
    Check = 16,
    Error = 17,
    NavPrev = 18,
    NavNext = 19,
    Save = 20,
    Trash = 21,
}

/// GPU-backed Windows 11 Fluent icon atlas (4x-supersampled SVG alpha masks).
/// Rendering each icon as a single textured quad eliminates double-blended line joints
/// and keeps every glyph razor-sharp across 100%-200% Windows DPI scaling.
pub struct IconAtlas {
    texture: TextureHandle,
}

impl IconAtlas {
    pub fn load(ctx: &egui::Context) -> Self {
        debug_assert_eq!(UI_ICONS_ALPHA.len(), ATLAS_W * ATLAS_H);
        let mut pixels = Vec::with_capacity(ATLAS_W * ATLAS_H);
        for &a in UI_ICONS_ALPHA {
            // Store premultiplied white (a, a, a, a) so egui's vertex color tint
            // multiplies cleanly to any RGBA color without fringe or double-blending.
            pixels.push(Color32::from_rgba_premultiplied(a, a, a, a));
        }
        let image = ColorImage {
            size: [ATLAS_W, ATLAS_H],
            pixels,
        };
        let texture = ctx.load_texture("konus_ui_icons", image, TextureOptions::LINEAR);
        Self { texture }
    }

    pub fn paint(&self, painter: &Painter, icon: UiIcon, center: Pos2, size: f32, color: Color32) {
        if color.a() == 0 {
            return;
        }
        let idx = icon as usize;
        let half_u = 0.5 / ATLAS_W as f32;
        let half_v = 0.5 / ATLAS_H as f32;
        let u0 = (idx * TILE_SIZE) as f32 / ATLAS_W as f32 + half_u;
        let u1 = ((idx + 1) * TILE_SIZE) as f32 / ATLAS_W as f32 - half_u;
        let uv = Rect::from_min_max(Pos2::new(u0, half_v), Pos2::new(u1, 1.0 - half_v));

        // Snap center slightly to half-pixels so icons stay crisp without subpixel shimmer.
        let snapped = Pos2::new(center.x.round(), center.y.round());
        let rect = Rect::from_center_size(snapped, Vec2::splat(size));
        painter.image(self.texture.id(), rect, uv, color);
    }

    pub fn draw_volume(
        &self,
        painter: &Painter,
        rect: Rect,
        volume: f64,
        muted: bool,
        color: Color32,
    ) {
        let icon = if muted || volume <= 0.5 {
            UiIcon::VolMute
        } else if volume > 66.0 {
            UiIcon::Vol3
        } else if volume > 33.0 {
            UiIcon::Vol2
        } else {
            UiIcon::Vol1
        };
        self.paint(painter, icon, rect.center(), 20.0, color);
    }

    pub fn draw_skip_10(&self, painter: &Painter, rect: Rect, forward: bool, color: Color32) {
        let icon = if forward {
            UiIcon::SkipFwd10
        } else {
            UiIcon::SkipBack10
        };
        self.paint(painter, icon, rect.center(), 22.0, color);
    }

    pub fn draw_play_pause(&self, painter: &Painter, rect: Rect, paused: bool, color: Color32) {
        let icon = if paused { UiIcon::Play } else { UiIcon::Pause };
        self.paint(painter, icon, rect.center(), 21.0, color);
    }

    pub fn draw_trim_pencil(&self, painter: &Painter, rect: Rect, color: Color32) {
        self.paint(painter, UiIcon::Trim, rect.center(), 19.0, color);
    }

    pub fn draw_fullscreen(
        &self,
        painter: &Painter,
        rect: Rect,
        is_fullscreen: bool,
        color: Color32,
    ) {
        let icon = if is_fullscreen {
            UiIcon::FullscreenExit
        } else {
            UiIcon::FullscreenEnter
        };
        self.paint(painter, icon, rect.center(), 19.0, color);
    }

    pub fn draw_win_minimize(&self, painter: &Painter, rect: Rect, color: Color32, shadow: Color32) {
        if shadow.a() > 0 {
            self.paint(painter, UiIcon::WinMin, rect.center() + Vec2::new(0.0, 1.0), 15.0, shadow);
        }
        self.paint(painter, UiIcon::WinMin, rect.center(), 15.0, color);
    }

    pub fn draw_win_maximize(
        &self,
        painter: &Painter,
        rect: Rect,
        maximized: bool,
        color: Color32,
        shadow: Color32,
    ) {
        let icon = if maximized {
            UiIcon::WinRestore
        } else {
            UiIcon::WinMax
        };
        if shadow.a() > 0 {
            self.paint(painter, icon, rect.center() + Vec2::new(0.0, 1.0), 15.0, shadow);
        }
        self.paint(painter, icon, rect.center(), 15.0, color);
    }

    pub fn draw_win_close(&self, painter: &Painter, rect: Rect, color: Color32, shadow: Color32) {
        if shadow.a() > 0 {
            self.paint(painter, UiIcon::WinClose, rect.center() + Vec2::new(0.0, 1.0), 15.0, shadow);
        }
        self.paint(painter, UiIcon::WinClose, rect.center(), 15.0, color);
    }

    pub fn draw_check(&self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        self.paint(painter, UiIcon::Check, center, size, color);
    }

    pub fn draw_error_cross(&self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        self.paint(painter, UiIcon::Error, center, size, color);
    }

    pub fn draw_save(&self, painter: &Painter, rect: Rect, color: Color32) {
        self.paint(painter, UiIcon::Save, rect.center(), 18.0, color);
    }

    pub fn draw_trash(&self, painter: &Painter, rect: Rect, color: Color32) {
        self.paint(painter, UiIcon::Trash, rect.center(), 19.0, color);
    }

    /// Movies & TV-style transparent side chevron (`<` / `>`) with crisp dark edge contrast
    /// so it stays effortlessly readable over bright and dark video frames without a button box.
    pub fn draw_nav_chevron(
        &self,
        painter: &Painter,
        center: Pos2,
        size: f32,
        next: bool,
        color: Color32,
        shadow: Color32,
    ) {
        let icon = if next { UiIcon::NavNext } else { UiIcon::NavPrev };
        if shadow.a() > 0 {
            for offset in [
                Vec2::new(-1.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, -1.0),
                Vec2::new(0.0, 1.0),
            ] {
                self.paint(painter, icon, center + offset, size, shadow);
            }
        }
        self.paint(painter, icon, center, size, color);
    }
}

/// Smooth rotating progress arc for the trim-saving overlay.
pub fn draw_spinner_arc(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    angle_rad: f32,
    color: Color32,
) {
    let segs = 36usize;
    let sweep = TAU * 0.34;
    let pts: Vec<Pos2> = (0..=segs)
        .map(|i| {
            let t = i as f32 / segs as f32;
            let a = angle_rad + sweep * t;
            Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(4.0_f32, color)));
}
