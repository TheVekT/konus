use crate::config::format_time_precise;
use crate::i18n::Lang;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, LayerId, Order, Painter,
    Pos2, Rect, Stroke, Vec2,
};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TooltipPlacement {
    Above,
    Below,
}

/// Smooth cubic ease-out for responsive UI reveals.
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

/// Smooth cubic ease-in-out for soft UI dismissals.
#[inline]
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        let f = -2.0 * t + 2.0;
        1.0 - (f * f * f) * 0.5
    }
}

/// Continuous eased tween that re-anchors smoothly from its current rendered value
/// whenever the target reverses mid-flight — guaranteeing zero jump on reversal while
/// preserving ease-out reveals and ease-in-out dismissals.
#[derive(Debug, Clone, Copy)]
pub struct SmoothTween {
    from: f32,
    to: f32,
    t: f32,
}

impl SmoothTween {
    pub fn new(initial: f32) -> Self {
        let v = initial.clamp(0.0, 1.0);
        Self {
            from: v,
            to: v,
            t: 1.0,
        }
    }

    pub fn set_immediate(&mut self, value: f32) {
        let v = value.clamp(0.0, 1.0);
        self.from = v;
        self.to = v;
        self.t = 1.0;
    }

    #[inline]
    pub fn value(&self) -> f32 {
        if self.t >= 1.0 || (self.to - self.from).abs() <= 0.0005 {
            return self.to;
        }
        let eased = if self.to > self.from {
            ease_out_cubic(self.t)
        } else {
            ease_in_out_cubic(self.t)
        };
        (self.from + (self.to - self.from) * eased).clamp(0.0, 1.0)
    }

    /// Steps the tween toward `target` using `duration_in` (when increasing) or
    /// `duration_out` (when decreasing). Returns `true` while still animating.
    pub fn update(&mut self, target: f32, duration_in: f32, duration_out: f32, dt: f32) -> bool {
        let target = target.clamp(0.0, 1.0);
        if (target - self.to).abs() > 0.001 {
            let cur = self.value();
            self.from = cur;
            self.to = target;
            self.t = if (self.to - self.from).abs() <= 0.001 {
                1.0
            } else {
                0.0
            };
        }
        if self.t >= 1.0 {
            return false;
        }
        let dist = (self.to - self.from).abs().clamp(0.15, 1.0);
        let base_dur = if self.to > self.from {
            duration_in
        } else {
            duration_out
        };
        let dur = (base_dur * dist).max(0.03);
        self.t = (self.t + dt / dur).min(1.0);
        self.t < 1.0
    }
}

/// Steps linear progress `val` toward `target` (0.0 or 1.0) and returns true if still animating.
pub fn step_progress(val: &mut f32, target: f32, speed: f32, dt: f32) -> bool {
    if (*val - target).abs() <= 0.002 {
        *val = target;
        return false;
    }
    let step = speed * dt;
    if target > *val {
        *val = (*val + step).min(target);
    } else {
        *val = (*val - step).max(target);
    }
    (*val - target).abs() > 0.002
}

/// Draws a Movies & TV-style square button hover fill & crisp 1px border.
pub fn paint_square_button_hover(painter: &Painter, rect: Rect, hover_t: f32, alpha: f32) {
    if hover_t <= 0.01 {
        return;
    }
    let e = ease_out_cubic(hover_t);
    let a = |v: u8| ((v as f32) * alpha * e).clamp(0.0, 255.0) as u8;
    painter.rect_filled(
        rect,
        1.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, a(38)),
    );
    painter.rect_stroke(
        rect,
        1.0,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, a(64))),
        egui::StrokeKind::Inside,
    );
}

pub fn paint_vertical_gradient(
    painter: &Painter,
    rect: Rect,
    top_color: Color32,
    bottom_color: Color32,
    bands: usize,
) {
    let mut mesh = egui::Mesh::default();
    let bands = bands.max(1);
    for i in 0..=bands {
        let t = i as f32 / bands as f32;
        let te = t * t * (3.0 - 2.0 * t);
        let y = rect.top() + rect.height() * t;
        let c = Color32::from_rgba_unmultiplied(
            lerp_u8(top_color.r(), bottom_color.r(), te),
            lerp_u8(top_color.g(), bottom_color.g(), te),
            lerp_u8(top_color.b(), bottom_color.b(), te),
            lerp_u8(top_color.a(), bottom_color.a(), te),
        );
        mesh.colored_vertex(Pos2::new(rect.left(), y), c);
        mesh.colored_vertex(Pos2::new(rect.right(), y), c);
        if i > 0 {
            let base = (i * 2) as u32;
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base + 1, base);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).clamp(0.0, 255.0) as u8
}

/// Truncates `text` to fit within `max_w` pixels on a single line, appending `…` if needed.
pub fn truncate_with_ellipsis(painter: &Painter, text: &str, font: &FontId, max_w: f32) -> String {
    if text.is_empty() || max_w <= 20.0 {
        return text.to_owned();
    }
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
    if full.size().x <= max_w {
        return text.to_owned();
    }

    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let byte_end = if mid == chars.len() {
            text.len()
        } else {
            chars[mid].0
        };
        let candidate = format!("{}…", text[..byte_end].trim_end());
        let w = painter
            .layout_no_wrap(candidate, font.clone(), Color32::WHITE)
            .size()
            .x;
        if w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }

    if lo == 0 {
        return "…".to_owned();
    }
    let byte_end = if lo == chars.len() {
        text.len()
    } else {
        chars[lo].0
    };
    format!("{}…", text[..byte_end].trim_end())
}

/// Unified Windows 11 Fluent tooltip painted above or below any control or timeline position.
pub fn paint_fluent_tooltip(
    ctx: &egui::Context,
    screen: Rect,
    anchor_x: f32,
    anchor_y: f32,
    label: &str,
    alpha: f32,
    placement: TooltipPlacement,
) {
    if alpha <= 0.05 || label.is_empty() {
        return;
    }
    let a = |v: u8| ((v as f32) * alpha).clamp(0.0, 255.0) as u8;
    let painter = ctx.layer_painter(LayerId::new(
        Order::Tooltip,
        egui::Id::new("konus_fluent_tooltip"),
    ));

    let font = FontId::proportional(11.5);
    let text_col = Color32::from_rgba_unmultiplied(245, 245, 245, a(250));
    let galley = painter.layout_no_wrap(label.to_owned(), font, text_col);

    let pad_x = 8.0;
    let pad_y = 4.5;
    let box_w = galley.size().x + pad_x * 2.0;
    let box_h = galley.size().y + pad_y * 2.0;
    let pointer_h = 4.0;

    let half_w = box_w * 0.5;
    let min_cx = screen.left() + 8.0 + half_w;
    let max_cx = (screen.right() - 8.0 - half_w).max(min_cx);
    let cx = anchor_x.clamp(min_cx, max_cx);

    let rect = match placement {
        TooltipPlacement::Above => {
            let bottom_y = (anchor_y - pointer_h).max(screen.top() + box_h + 6.0);
            Rect::from_min_max(
                Pos2::new((cx - half_w).round(), (bottom_y - box_h).round()),
                Pos2::new((cx + half_w).round(), bottom_y.round()),
            )
        }
        TooltipPlacement::Below => {
            let top_y = (anchor_y + pointer_h).min(screen.bottom() - box_h - 6.0);
            Rect::from_min_max(
                Pos2::new((cx - half_w).round(), top_y.round()),
                Pos2::new((cx + half_w).round(), (top_y + box_h).round()),
            )
        }
    };

    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 2.0)).expand(1.0),
        5.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, a(115)),
    );
    let bg_col = Color32::from_rgba_unmultiplied(30, 30, 34, a(246));
    let border_col = Color32::from_rgba_unmultiplied(255, 255, 255, a(46));
    painter.rect_filled(rect, 4.0, bg_col);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, border_col),
        egui::StrokeKind::Inside,
    );

    let tip_x = anchor_x.clamp(rect.left() + 6.0, rect.right() - 6.0);
    let caret = match placement {
        TooltipPlacement::Above => vec![
            Pos2::new(tip_x - 4.0, rect.bottom() - 0.5),
            Pos2::new(tip_x + 4.0, rect.bottom() - 0.5),
            Pos2::new(tip_x, rect.bottom() + pointer_h),
        ],
        TooltipPlacement::Below => vec![
            Pos2::new(tip_x - 4.0, rect.top() + 0.5),
            Pos2::new(tip_x + 4.0, rect.top() + 0.5),
            Pos2::new(tip_x, rect.top() - pointer_h),
        ],
    };
    painter.add(egui::Shape::convex_polygon(caret, bg_col, Stroke::NONE));

    let text_pos = Pos2::new(
        (rect.center().x - galley.size().x * 0.5).round(),
        (rect.center().y - galley.size().y * 0.5).round(),
    );
    painter.galley(text_pos, galley, text_col);
}

/// Precision `H:MM:SS.cc` Fluent tooltip used on playback and trim timelines.
pub fn paint_time_tooltip(
    ctx: &egui::Context,
    screen: Rect,
    anchor_x: f32,
    anchor_y: f32,
    seconds: f64,
    alpha: f32,
) {
    let label = format_time_precise(seconds);
    paint_fluent_tooltip(
        ctx,
        screen,
        anchor_x,
        anchor_y,
        &label,
        alpha,
        TooltipPlacement::Above,
    );
}

pub fn configure_dark_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgba_unmultiplied(28, 28, 30, 238);
    visuals.panel_fill = Color32::BLACK;
    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
    visuals.window_corner_radius = CornerRadius::same(3);
    visuals.override_text_color = Some(Color32::from_gray(236));
    ctx.set_visuals(visuals);
}

fn windows_fonts_dir() -> PathBuf {
    std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

/// Loads the native OS UI font from `%WINDIR%\Fonts` (with conditional CJK fallback
/// including both Simplified `msyh.ttc` and Traditional `msjh.ttc` for `Lang::Zh`).
/// Installs into both `Proportional` and `Monospace` families since `egui`'s embedded
/// `default_fonts` are disabled to keep `konus.exe` lean.
pub fn install_system_font(ctx: &egui::Context, lang: Lang) {
    let primary_candidates: Vec<PathBuf> = if cfg!(windows) {
        let dir = windows_fonts_dir();
        vec![
            dir.join("segoeui.ttf"),
            dir.join("arial.ttf"),
            dir.join("tahoma.ttf"),
        ]
    } else {
        vec![
            PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
            PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
            PathBuf::from("/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf"),
            PathBuf::from("/usr/share/fonts/opentype/noto/NotoSans-Regular.ttf"),
        ]
    };

    let mut fonts = FontDefinitions::empty();

    for path in &primary_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_ui".to_owned(), FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("system_ui".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("system_ui".to_owned());
            break;
        }
    }

    if lang.is_cjk() {
        let cjk_candidates: Vec<PathBuf> = if cfg!(windows) {
            let dir = windows_fonts_dir();
            match lang {
                Lang::Zh => vec![
                    dir.join("msyh.ttc"),
                    dir.join("msjh.ttc"),
                    dir.join("simhei.ttf"),
                    dir.join("mingliu.ttc"),
                ],
                Lang::Ja => vec![
                    dir.join("YuGothR.ttc"),
                    dir.join("meiryo.ttc"),
                    dir.join("msgothic.ttc"),
                ],
                Lang::Ko => vec![dir.join("malgun.ttf"), dir.join("gulim.ttc")],
                _ => Vec::new(),
            }
        } else {
            vec![
                PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
                PathBuf::from("/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf"),
            ]
        };

        for path in &cjk_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("system_cjk".to_owned(), FontData::from_owned(bytes).into());
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .push("system_cjk".to_owned());
                fonts
                    .families
                    .entry(FontFamily::Monospace)
                    .or_default()
                    .push("system_cjk".to_owned());
                break;
            }
        }
    }

    if !fonts.font_data.is_empty() {
        ctx.set_fonts(fonts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_curves_hit_endpoints_monotonically() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);

        assert_eq!(ease_in_out_cubic(0.0), 0.0);
        assert_eq!(ease_in_out_cubic(1.0), 1.0);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn smooth_tween_reverses_mid_flight_without_discontinuous_jump() {
        let mut tw = SmoothTween::new(1.0);
        // Fade out halfway.
        for _ in 0..8 {
            tw.update(0.0, 0.14, 0.28, 0.016);
        }
        let before = tw.value();
        assert!(before > 0.1 && before < 0.9);

        // Immediately reverse direction back toward 1.0 (1 tiny step = 1ms).
        tw.update(1.0, 0.14, 0.28, 0.001);
        let after = tw.value();
        assert!(
            (after - before).abs() < 0.05,
            "reversal jumped discontinuously from {before} to {after}"
        );
    }
}
