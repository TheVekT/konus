use crate::app::VideoPlayerApp;
use crate::config::format_time;
use crate::i18n::tr;
use crate::icons;
use crate::ui::widgets::{
    ease_out_cubic, paint_fluent_tooltip, paint_square_button_hover, paint_vertical_gradient,
    truncate_with_ellipsis, TooltipPlacement,
};
use crate::ui::{
    ACCENT_BLUE, ACCENT_BLUE_BRIGHT, ACCENT_BLUE_GLOW, BOTTOM_CONTROLS_HIT_H,
    BOTTOM_CONTROLS_SCRIM_H, BOTTOM_TITLE_SCRIM_H, CLOSE_RED, ERROR_RED, MIN_TRIM_GAP_SEC,
    SIDE_NAV_H, SIDE_NAV_W, SUCCESS_GREEN, TOAST_DURATION, TOAST_FADE_IN_SEC, TOAST_FADE_OUT_SEC,
    TOP_BTN_H, TOP_BTN_W,
};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Order, Painter, Pos2, Rect, Sense, Stroke,
    Vec2, ViewportCommand,
};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub enum ToastRepaint {
    None,
    Animating,
    HoldFor(Duration),
}

impl VideoPlayerApp {
    pub(crate) fn draw_empty_state(&mut self, ui: &mut egui::Ui, screen: Rect) {
        let s = tr();
        if let Some(err) = &self.init_error {
            let painter = ui.painter();
            let max_w = (screen.width() - 48.0).max(160.0);
            let title_font = FontId::proportional(19.0);
            let err_font = FontId::proportional(12.5);
            let title_galley = painter.layout(
                s.init_error_title.to_owned(),
                title_font,
                Color32::from_gray(235),
                max_w,
            );
            let err_galley = painter.layout(
                err.clone(),
                err_font,
                Color32::from_gray(180),
                max_w,
            );
            let total_h = title_galley.size().y + 10.0 + err_galley.size().y;
            let top_y = screen.center().y - total_h * 0.5;
            painter.galley(
                Pos2::new(screen.center().x - title_galley.size().x * 0.5, top_y),
                Arc::clone(&title_galley),
                Color32::from_gray(235),
            );
            painter.galley(
                Pos2::new(
                    screen.center().x - err_galley.size().x * 0.5,
                    top_y + title_galley.size().y + 10.0,
                ),
                err_galley,
                Color32::from_gray(180),
            );
            return;
        }

        let locked = self.is_input_locked();
        let resp = ui.interact(
            screen.shrink2(Vec2::new(0.0, TOP_BTN_H)),
            egui::Id::new("empty_drop_area"),
            if locked { Sense::hover() } else { Sense::click() },
        );
        if !locked && resp.clicked() {
            let ctx = ui.ctx().clone();
            self.open_file_dialog_async(&ctx);
        }

        let painter = ui.painter();
        painter.text(
            screen.center() - Vec2::new(0.0, 10.0),
            Align2::CENTER_CENTER,
            s.drop_prompt_title,
            FontId::proportional(20.0),
            Color32::from_rgba_unmultiplied(235, 235, 235, 205),
        );
        painter.text(
            screen.center() + Vec2::new(0.0, 18.0),
            Align2::CENTER_CENTER,
            s.drop_prompt_sub,
            FontId::proportional(13.0),
            Color32::from_rgba_unmultiplied(220, 220, 220, 115),
        );
    }

    /// Draws the 3 top-right window controls (`─ □ ×`) with a **fully opaque `#202020`** backdrop.
    /// In fullscreen, the controls smoothly **slide down from above the top edge** (and slide back up
    /// when leaving the top-right corner) matching Windows Movies & TV, with zero jump on reversal.
    pub(crate) fn draw_top_window_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        screen: Rect,
    ) {
        let s = tr();
        let locked = self.is_input_locked();
        let group_w = TOP_BTN_W * 3.0;

        #[cfg(not(windows))]
        if !self.is_fullscreen && !locked {
            let drag_rect = Rect::from_min_max(
                screen.left_top(),
                Pos2::new(screen.right() - group_w, screen.top() + TOP_BTN_H),
            );
            let drag_resp = ui.interact(
                drag_rect,
                egui::Id::new("top_drag_area"),
                Sense::click_and_drag(),
            );
            if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if drag_resp.double_clicked() {
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
        }

        let hover_pos = ctx.input(|i| i.pointer.hover_pos());
        let reveal_zone = Rect::from_min_max(
            Pos2::new(screen.right() - group_w - 80.0, screen.top()),
            Pos2::new(screen.right(), screen.top() + TOP_BTN_H + 30.0),
        );
        let pointer_near_buttons = hover_pos.map(|p| reveal_zone.contains(p)).unwrap_or(false);

        let target_slide = if self.is_fullscreen {
            if pointer_near_buttons && !locked {
                1.0
            } else {
                0.0
            }
        } else {
            1.0
        };

        if self.is_fullscreen {
            if self.top_slide_tween.update(target_slide, 0.16, 0.20, self.last_dt) {
                self.anim_active = true;
            }
        } else {
            self.top_slide_tween.set_immediate(1.0);
        }

        let slide_val = self.top_slide_tween.value();
        if slide_val <= 0.005 {
            self.clear_hover_keys(&["win_min", "win_max", "win_close"]);
            return;
        }

        let y_offset = if self.is_fullscreen {
            (-TOP_BTN_H * (1.0 - slide_val)).round()
        } else {
            0.0
        };
        let top_y = screen.top() + y_offset;
        let bot_y = top_y + TOP_BTN_H;

        let close_rect = Rect::from_min_max(
            Pos2::new(screen.right() - TOP_BTN_W, top_y),
            Pos2::new(screen.right(), bot_y),
        );
        let max_rect = Rect::from_min_max(
            Pos2::new(close_rect.left() - TOP_BTN_W, top_y),
            Pos2::new(close_rect.left(), bot_y),
        );
        let min_rect = Rect::from_min_max(
            Pos2::new(max_rect.left() - TOP_BTN_W, top_y),
            Pos2::new(max_rect.left(), bot_y),
        );
        let group_rect = Rect::from_min_max(min_rect.left_top(), close_rect.right_bottom());

        let interactive = !locked && slide_val > 0.35;
        let sense = if interactive {
            Sense::click()
        } else {
            Sense::hover()
        };

        let min_resp = ui.interact(min_rect, egui::Id::new("win_min"), sense);
        let max_resp = ui.interact(max_rect, egui::Id::new("win_max"), sense);
        let close_resp = ui.interact(close_rect, egui::Id::new("win_close"), sense);

        let win_nc_max = !self.is_fullscreen && crate::win32::is_nc_max_hovered();
        let max_hovered = (max_resp.hovered() || win_nc_max) && !locked;

        let h_min = ease_out_cubic(self.anim("win_min", min_resp.hovered() && !locked, 18.0));
        let h_max = ease_out_cubic(self.anim("win_max", max_hovered, 18.0));
        let h_close = ease_out_cubic(self.anim("win_close", close_resp.hovered() && !locked, 18.0));

        let fg = ui.painter().with_clip_rect(screen);

        // Fully OPAQUE `#202020` backdrop strictly behind the 3 top-right window controls.
        fg.rect_filled(group_rect, CornerRadius::ZERO, Color32::from_rgb(32, 32, 32));

        let shadow = Color32::TRANSPARENT;
        let icon_col = |h: f32| {
            let v = (232.0 + 23.0 * h) as u8;
            Color32::from_rgb(v, v, v)
        };

        if h_min > 0.01 {
            fg.rect_filled(
                min_rect,
                0.0,
                Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 * h_min) as u8),
            );
        }
        self.icons
            .draw_win_minimize(&fg, min_rect, icon_col(h_min), shadow);

        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let show_restore = self.is_fullscreen || is_max;
        if h_max > 0.01 {
            fg.rect_filled(
                max_rect,
                0.0,
                Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 * h_max) as u8),
            );
        }
        self.icons
            .draw_win_maximize(&fg, max_rect, show_restore, icon_col(h_max), shadow);

        if h_close > 0.01 {
            fg.rect_filled(
                close_rect,
                0.0,
                Color32::from_rgba_unmultiplied(
                    CLOSE_RED.r(),
                    CLOSE_RED.g(),
                    CLOSE_RED.b(),
                    (255.0 * h_close) as u8,
                ),
            );
        }
        self.icons
            .draw_win_close(&fg, close_rect, icon_col(h_close), shadow);

        if interactive {
            if min_resp.hovered() {
                self.register_hover_tooltip(
                    "win_min",
                    min_rect.center().x,
                    min_rect.bottom() + 4.0,
                    s.tip_minimize,
                    TooltipPlacement::Below,
                );
            }
            if max_hovered && (self.is_fullscreen || !cfg!(windows)) {
                let tip = if self.is_fullscreen {
                    s.tip_fs_exit
                } else if is_max {
                    s.tip_restore
                } else {
                    s.tip_maximize
                };
                self.register_hover_tooltip(
                    "win_max",
                    max_rect.center().x,
                    max_rect.bottom() + 4.0,
                    tip,
                    TooltipPlacement::Below,
                );
            }
            if close_resp.hovered() {
                self.register_hover_tooltip(
                    "win_close",
                    close_rect.center().x,
                    close_rect.bottom() + 4.0,
                    s.tip_close,
                    TooltipPlacement::Below,
                );
            }

            if min_resp.clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            if max_resp.clicked() {
                if self.is_fullscreen {
                    self.toggle_fullscreen(ctx);
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                }
            }
            if close_resp.clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    pub(crate) fn draw_bottom_overlay(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        screen: Rect,
        alpha: f32,
        title_alpha: f32,
    ) -> bool {
        if (alpha <= 0.005 && title_alpha <= 0.005) || self.current_file.is_none() {
            self.clear_bottom_hovers();
            return false;
        }

        let s = tr();
        let locked = self.is_input_locked();
        let controls_hit_rect = Rect::from_min_max(
            Pos2::new(screen.left(), screen.bottom() - BOTTOM_CONTROLS_HIT_H),
            screen.right_bottom(),
        );

        let a = |v: u8| ((v as f32) * alpha).clamp(0.0, 255.0) as u8;
        let ta = |v: u8| ((v as f32) * title_alpha).clamp(0.0, 255.0) as u8;

        if title_alpha > 0.005 {
            let title_scrim_rect = Rect::from_min_max(
                Pos2::new(screen.left(), screen.bottom() - BOTTOM_TITLE_SCRIM_H),
                screen.right_bottom(),
            );
            paint_vertical_gradient(
                ui.painter(),
                title_scrim_rect,
                Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                Color32::from_rgba_unmultiplied(0, 0, 0, ta(128)),
                20,
            );
        }

        if alpha > 0.005 {
            let controls_scrim_rect = Rect::from_min_max(
                Pos2::new(screen.left(), screen.bottom() - BOTTOM_CONTROLS_SCRIM_H),
                screen.right_bottom(),
            );
            paint_vertical_gradient(
                ui.painter(),
                controls_scrim_rect,
                Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                Color32::from_rgba_unmultiplied(0, 0, 0, a(178)),
                14,
            );
        }

        let pad_x = 18.0;
        let timeline_y = screen.bottom() - 64.0;

        if title_alpha > 0.005 && !self.display_title.is_empty() {
            let max_w = (screen.width() - pad_x * 2.0 - 4.0).max(80.0);
            let font_size = if screen.width() < 760.0 { 17.5 } else { 21.0 };
            let title_bottom = if self.trim_mode {
                timeline_y - 36.0
            } else {
                timeline_y - 18.0
            };
            let font = FontId::proportional(font_size);
            let title_col = Color32::from_rgba_unmultiplied(235, 235, 235, ta(238));
            let shadow_col = Color32::from_rgba_unmultiplied(0, 0, 0, ta(170));

            let p = ui.painter();
            let single_line = truncate_with_ellipsis(p, &self.display_title, &font, max_w);
            let galley = p.layout_no_wrap(single_line, font, title_col);
            let draw_pos = Pos2::new(screen.left() + pad_x + 1.0, title_bottom - galley.size().y);
            p.galley_with_override_text_color(
                draw_pos + Vec2::new(0.0, 1.5),
                Arc::clone(&galley),
                shadow_col,
            );
            p.galley(draw_pos, galley, title_col);
        }

        if alpha <= 0.005 {
            self.clear_bottom_hovers();
            return false;
        }

        let blue = Color32::from_rgba_unmultiplied(
            ACCENT_BLUE.r(),
            ACCENT_BLUE.g(),
            ACCENT_BLUE.b(),
            a(255),
        );
        let blue_bright = Color32::from_rgba_unmultiplied(
            ACCENT_BLUE_BRIGHT.r(),
            ACCENT_BLUE_BRIGHT.g(),
            ACCENT_BLUE_BRIGHT.b(),
            a(255),
        );
        let icon_color = |hover_t: f32| {
            let e = ease_out_cubic(hover_t);
            let v = (224.0 + 31.0 * e) as u8;
            Color32::from_rgba_unmultiplied(v, v, v, a((220.0 + 35.0 * e) as u8))
        };

        let timeline_rect = Rect::from_min_max(
            Pos2::new(screen.left() + pad_x, timeline_y - 12.0),
            Pos2::new(screen.right() - pad_x, timeline_y + 12.0),
        );

        let (position, duration, paused, volume, muted) = match self.player.as_ref() {
            Some(p) => (
                p.state.position,
                p.state.duration,
                p.state.paused,
                p.state.volume,
                p.state.muted,
            ),
            None => (0.0, 0.0, true, 100.0, false),
        };

        if self.trim_mode {
            self.draw_trim_timeline(ui, timeline_rect, timeline_y, position, duration, alpha);
        } else {
            self.draw_playback_timeline(
                ui,
                timeline_rect,
                timeline_y,
                position,
                duration,
                alpha,
                blue,
                blue_bright,
            );
        }

        let display_pos = self.scrub_preview_pos.unwrap_or(position);
        let time_y = timeline_y + 15.0;
        let time_font = FontId::proportional(11.5);
        let time_col = Color32::from_rgba_unmultiplied(218, 218, 218, a(210));
        {
            let p = ui.painter();
            p.text(
                Pos2::new(timeline_rect.left(), time_y),
                Align2::LEFT_CENTER,
                format_time(display_pos),
                time_font.clone(),
                time_col,
            );
            p.text(
                Pos2::new(timeline_rect.right(), time_y),
                Align2::RIGHT_CENTER,
                format_time(duration),
                time_font.clone(),
                time_col,
            );
            if self.trim_mode {
                let clip_len = (self.trim_end - self.trim_start).max(0.0);
                let label = if screen.width() < 560.0 {
                    format!("({})", format_time(clip_len))
                } else {
                    format!(
                        "{} — {}  ({})",
                        format_time(self.trim_start),
                        format_time(self.trim_end),
                        format_time(clip_len),
                    )
                };
                p.text(
                    Pos2::new(screen.center().x, time_y),
                    Align2::CENTER_CENTER,
                    label,
                    time_font,
                    Color32::from_rgba_unmultiplied(150, 206, 255, a(225)),
                );
            }
        }

        let row_y = screen.bottom() - 24.0;
        let sq = Vec2::new(42.0, 36.0);
        let active_sense = if locked { Sense::hover() } else { Sense::click() };

        let vol_btn_rect = Rect::from_center_size(Pos2::new(screen.left() + pad_x + 17.0, row_y), sq);
        let vol_resp = ui.interact(vol_btn_rect, egui::Id::new("btn_volume"), active_sense);
        let h_vol = self.anim("btn_volume", vol_resp.hovered() && !locked, 16.0);
        paint_square_button_hover(ui.painter(), vol_btn_rect, h_vol, alpha);
        self.icons
            .draw_volume(ui.painter(), vol_btn_rect, volume, muted, icon_color(h_vol));
        if !locked && vol_resp.hovered() {
            self.register_hover_tooltip(
                "btn_volume",
                vol_btn_rect.center().x,
                vol_btn_rect.top() - 4.0,
                if muted { s.tip_unmute } else { s.tip_mute },
                TooltipPlacement::Above,
            );
        }
        if vol_resp.clicked() && !locked {
            self.toggle_mute_and_sync();
            self.last_mouse_move = Instant::now();
        }

        let slider_rect = Rect::from_min_max(
            Pos2::new(vol_btn_rect.right() + 6.0, row_y - 12.0),
            Pos2::new(vol_btn_rect.right() + 86.0, row_y + 12.0),
        );
        let slider_sense = if locked {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let slider_resp = ui.interact(slider_rect, egui::Id::new("volume_slider"), slider_sense);
        self.dragging_volume = !locked && slider_resp.dragged();
        if !locked && (slider_resp.clicked() || slider_resp.dragged()) {
            if let Some(pos) = slider_resp.interact_pointer_pos() {
                let frac = ((pos.x - slider_rect.left()) / slider_rect.width()).clamp(0.0, 1.0);
                let new_vol = (frac as f64) * 100.0;
                if let Some(p) = self.player.as_mut() {
                    p.set_volume(new_vol);
                }
                self.config.volume = new_vol;
                self.last_mouse_move = Instant::now();
            }
        }
        if (slider_resp.clicked() || slider_resp.drag_stopped()) && !locked {
            self.config.save();
        }

        let h_vsl = ease_out_cubic(self.anim(
            "volume_slider",
            (slider_resp.hovered() || slider_resp.dragged()) && !locked,
            16.0,
        ));
        let display_vol = if muted { 0.0 } else { (volume / 100.0) as f32 };
        let track_h = 2.0 + 1.2 * h_vsl;
        let vol_thumb_r = 4.6 + 1.3 * h_vsl;
        let track_rect = Rect::from_min_max(
            Pos2::new(slider_rect.left(), row_y - track_h * 0.5),
            Pos2::new(slider_rect.right(), row_y + track_h * 0.5),
        );
        let p = ui.painter();
        p.rect_filled(
            track_rect,
            track_h * 0.5,
            Color32::from_rgba_unmultiplied(255, 255, 255, a(78)),
        );
        let thumb_x = slider_rect.left() + slider_rect.width() * display_vol;
        p.rect_filled(
            Rect::from_min_max(track_rect.left_top(), Pos2::new(thumb_x, track_rect.bottom())),
            track_h * 0.5,
            blue,
        );
        p.circle_filled(
            Pos2::new(thumb_x, row_y),
            vol_thumb_r,
            Color32::from_rgba_unmultiplied(0, 0, 0, a(255)),
        );
        p.circle_stroke(
            Pos2::new(thumb_x, row_y),
            vol_thumb_r,
            Stroke::new(1.6_f32, blue_bright),
        );

        let show_vol_tip = !locked
            && (slider_resp.hovered()
                || slider_resp.dragged()
                || self
                    .volume_tip_until
                    .map(|u| Instant::now() < u)
                    .unwrap_or(false));
        if show_vol_tip {
            let pct = if muted { 0 } else { volume.round() as i32 };
            let tip_label = format!("{pct}%");
            paint_fluent_tooltip(
                ctx,
                screen,
                thumb_x,
                row_y - 16.0,
                &tip_label,
                alpha,
                TooltipPlacement::Above,
            );
            self.instant_tooltip_drawn = true;
        }

        let center_x = screen.center().x;
        let back_rect = Rect::from_center_size(Pos2::new(center_x - 45.0, row_y), sq);
        let play_rect = Rect::from_center_size(Pos2::new(center_x, row_y), sq);
        let fwd_rect = Rect::from_center_size(Pos2::new(center_x + 45.0, row_y), sq);

        let back_resp = ui.interact(back_rect, egui::Id::new("btn_back_10"), active_sense);
        let h_back = self.anim("btn_back_10", back_resp.hovered() && !locked, 16.0);
        paint_square_button_hover(ui.painter(), back_rect, h_back, alpha);
        self.icons
            .draw_skip_10(ui.painter(), back_rect, false, icon_color(h_back));
        if !locked && back_resp.hovered() {
            self.register_hover_tooltip(
                "btn_back_10",
                back_rect.center().x,
                back_rect.top() - 4.0,
                s.tip_back_10,
                TooltipPlacement::Above,
            );
        }
        if back_resp.clicked() && !locked {
            self.seek_rel_clamped(-10.0);
            self.last_mouse_move = Instant::now();
        }

        let play_resp = ui.interact(play_rect, egui::Id::new("btn_play_pause"), active_sense);
        let h_play = self.anim("btn_play_pause", play_resp.hovered() && !locked, 16.0);
        paint_square_button_hover(ui.painter(), play_rect, h_play, alpha);
        self.icons
            .draw_play_pause(ui.painter(), play_rect, paused, icon_color(h_play));
        if !locked && play_resp.hovered() {
            self.register_hover_tooltip(
                "btn_play_pause",
                play_rect.center().x,
                play_rect.top() - 4.0,
                if paused { s.tip_play } else { s.tip_pause },
                TooltipPlacement::Above,
            );
        }
        if play_resp.clicked() && !locked {
            self.toggle_pause_clamped();
            self.last_mouse_move = Instant::now();
        }

        let fwd_resp = ui.interact(fwd_rect, egui::Id::new("btn_fwd_10"), active_sense);
        let h_fwd = self.anim("btn_fwd_10", fwd_resp.hovered() && !locked, 16.0);
        paint_square_button_hover(ui.painter(), fwd_rect, h_fwd, alpha);
        self.icons
            .draw_skip_10(ui.painter(), fwd_rect, true, icon_color(h_fwd));
        if !locked && fwd_resp.hovered() {
            self.register_hover_tooltip(
                "btn_fwd_10",
                fwd_rect.center().x,
                fwd_rect.top() - 4.0,
                s.tip_fwd_10,
                TooltipPlacement::Above,
            );
        }
        if fwd_resp.clicked() && !locked {
            self.seek_rel_clamped(10.0);
            self.last_mouse_move = Instant::now();
        }

        if self.trim_mode {
            let btn_font = FontId::proportional(12.5);
            let save_text_w = ui
                .painter()
                .layout_no_wrap(s.btn_save_as.to_owned(), btn_font.clone(), Color32::WHITE)
                .size()
                .x;
            let cancel_text_w = ui
                .painter()
                .layout_no_wrap(s.btn_cancel.to_owned(), btn_font.clone(), Color32::WHITE)
                .size()
                .x;
            let full_save_w = (save_text_w + 26.0).max(100.0);
            let full_cancel_w = (cancel_text_w + 24.0).max(76.0);
            let gap = 8.0;
            let full_needed = full_save_w + full_cancel_w + gap + pad_x;
            let avail_right = screen.right() - (fwd_rect.right() + 14.0);
            let icons_only = full_needed > avail_right;

            let (save_rect, cancel_rect) = if icons_only {
                let c_rect = Rect::from_center_size(
                    Pos2::new(screen.right() - pad_x - 19.0, row_y),
                    sq,
                );
                let s_rect = Rect::from_center_size(
                    Pos2::new(c_rect.left() - 25.0, row_y),
                    sq,
                );
                (s_rect, c_rect)
            } else {
                let c_rect = Rect::from_min_max(
                    Pos2::new(screen.right() - pad_x - full_cancel_w, row_y - 14.0),
                    Pos2::new(screen.right() - pad_x, row_y + 14.0),
                );
                let s_rect = Rect::from_min_max(
                    Pos2::new(c_rect.left() - gap - full_save_w, row_y - 14.0),
                    Pos2::new(c_rect.left() - gap, row_y + 14.0),
                );
                (s_rect, c_rect)
            };

            let save_enabled =
                !locked && (self.trim_end - self.trim_start) >= MIN_TRIM_GAP_SEC - 1e-4;
            let save_resp = ui.interact(save_rect, egui::Id::new("btn_save_trim"), active_sense);
            let h_save = ease_out_cubic(self.anim(
                "btn_save_trim",
                save_enabled && save_resp.hovered(),
                16.0,
            ));

            let save_r = (ACCENT_BLUE.r() as f32 + 22.0 * h_save).min(255.0) as u8;
            let save_g = (ACCENT_BLUE.g() as f32 + 24.0 * h_save).min(255.0) as u8;
            let save_b = (ACCENT_BLUE.b() as f32 + 20.0 * h_save).min(255.0) as u8;
            let save_alpha = if save_enabled { a(255) } else { a(115) };
            let save_fg = Color32::from_rgba_unmultiplied(
                245,
                245,
                245,
                a(if save_enabled { 255 } else { 170 }),
            );

            let p = ui.painter();
            p.rect_filled(
                save_rect,
                2.5,
                Color32::from_rgba_unmultiplied(save_r, save_g, save_b, save_alpha),
            );
            if icons_only {
                self.icons.draw_save(p, save_rect, save_fg);
            } else {
                p.text(
                    save_rect.center(),
                    Align2::CENTER_CENTER,
                    s.btn_save_as,
                    btn_font.clone(),
                    save_fg,
                );
            }
            if !locked && save_resp.hovered() {
                self.register_hover_tooltip(
                    "btn_save_trim",
                    save_rect.center().x,
                    save_rect.top() - 4.0,
                    s.btn_save_as,
                    TooltipPlacement::Above,
                );
            }
            if save_enabled && save_resp.clicked() {
                self.save_trim_dialog_async(ctx);
            }

            let cancel_resp =
                ui.interact(cancel_rect, egui::Id::new("btn_cancel_trim"), active_sense);
            let h_cancel = ease_out_cubic(self.anim(
                "btn_cancel_trim",
                !locked && cancel_resp.hovered(),
                16.0,
            ));
            let cancel_fg = Color32::from_rgba_unmultiplied(
                235,
                235,
                235,
                a(if locked { 130 } else { 240 }),
            );
            let p = ui.painter();
            p.rect_filled(
                cancel_rect,
                2.5,
                Color32::from_rgba_unmultiplied(255, 255, 255, a((22.0 + 30.0 * h_cancel) as u8)),
            );
            p.rect_stroke(
                cancel_rect,
                2.5,
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        a((68.0 + 55.0 * h_cancel) as u8),
                    ),
                ),
                egui::StrokeKind::Inside,
            );
            if icons_only {
                self.icons
                    .draw_win_close(p, cancel_rect, cancel_fg, Color32::TRANSPARENT);
            } else {
                p.text(
                    cancel_rect.center(),
                    Align2::CENTER_CENTER,
                    s.btn_cancel,
                    btn_font,
                    cancel_fg,
                );
            }
            if !locked && cancel_resp.hovered() {
                self.register_hover_tooltip(
                    "btn_cancel_trim",
                    cancel_rect.center().x,
                    cancel_rect.top() - 4.0,
                    s.btn_cancel,
                    TooltipPlacement::Above,
                );
            }
            if !locked && cancel_resp.clicked() {
                self.cancel_trim_mode();
            }
        } else {
            let fs_rect = Rect::from_center_size(
                Pos2::new(screen.right() - pad_x - 19.0, row_y),
                sq,
            );
            let del_rect = Rect::from_center_size(
                Pos2::new(fs_rect.left() - 25.0, row_y),
                sq,
            );
            let trim_rect = Rect::from_center_size(
                Pos2::new(del_rect.left() - 25.0, row_y),
                sq,
            );

            let trim_resp = ui.interact(trim_rect, egui::Id::new("btn_trim"), active_sense);
            let h_trim = self.anim("btn_trim", trim_resp.hovered() && !locked, 16.0);
            paint_square_button_hover(ui.painter(), trim_rect, h_trim, alpha);
            self.icons
                .draw_trim_pencil(ui.painter(), trim_rect, icon_color(h_trim));
            if !locked && trim_resp.hovered() {
                self.register_hover_tooltip(
                    "btn_trim",
                    trim_rect.center().x,
                    trim_rect.top() - 4.0,
                    s.tip_trim,
                    TooltipPlacement::Above,
                );
            }
            if trim_resp.clicked() && !locked {
                self.enter_trim_mode();
            }

            let del_resp = ui.interact(del_rect, egui::Id::new("btn_delete"), active_sense);
            let h_del = self.anim("btn_delete", del_resp.hovered() && !locked, 16.0);
            paint_square_button_hover(ui.painter(), del_rect, h_del, alpha);
            self.icons
                .draw_trash(ui.painter(), del_rect, icon_color(h_del));
            if !locked && del_resp.hovered() {
                self.register_hover_tooltip(
                    "btn_delete",
                    del_rect.center().x,
                    del_rect.top() - 4.0,
                    s.tip_delete,
                    TooltipPlacement::Above,
                );
            }
            if del_resp.clicked() && !locked {
                self.request_delete_confirmation();
            }

            let fs_resp = ui.interact(fs_rect, egui::Id::new("btn_fullscreen"), active_sense);
            let h_fs = self.anim("btn_fullscreen", fs_resp.hovered() && !locked, 16.0);
            paint_square_button_hover(ui.painter(), fs_rect, h_fs, alpha);
            self.icons.draw_fullscreen(
                ui.painter(),
                fs_rect,
                self.is_fullscreen,
                icon_color(h_fs),
            );
            if !locked && fs_resp.hovered() {
                self.register_hover_tooltip(
                    "btn_fullscreen",
                    fs_rect.center().x,
                    fs_rect.top() - 4.0,
                    if self.is_fullscreen {
                        s.tip_fs_exit
                    } else {
                        s.tip_fs_enter
                    },
                    TooltipPlacement::Above,
                );
            }
            if fs_resp.clicked() && !locked {
                self.toggle_fullscreen(ctx);
            }
        }

        ctx.input(|i| i.pointer.hover_pos())
            .map(|p| controls_hit_rect.contains(p))
            .unwrap_or(false)
    }

    pub(crate) fn draw_side_nav_arrows(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        screen: Rect,
        alpha: f32,
    ) -> (bool, Option<Rect>, Option<Rect>) {
        if self.current_file.is_none() || self.trim_mode || self.is_input_locked() {
            return (false, None, None);
        }

        let has_prev = self.has_prev_video();
        let has_next = self.has_next_video();
        if !has_prev && !has_next {
            return (false, None, None);
        }

        let s = tr();
        let mid_y = screen.center().y.round();
        let half_h = SIDE_NAV_H * 0.5;
        let clickable = alpha > 0.08;
        let sense = if clickable {
            Sense::click()
        } else {
            Sense::hover()
        };

        let a = |v: u8| ((v as f32) * alpha).clamp(0.0, 255.0) as u8;
        let mut hovering_any = false;
        let mut nav_delta: isize = 0;
        let mut prev_rect_out = None;
        let mut next_rect_out = None;

        if has_prev {
            let rect = Rect::from_min_max(
                Pos2::new(screen.left(), mid_y - half_h),
                Pos2::new(screen.left() + SIDE_NAV_W, mid_y + half_h),
            );
            prev_rect_out = Some(rect);
            let resp = ui.interact(rect, egui::Id::new("nav_prev_video"), sense);
            let hovered = resp.hovered();
            if hovered {
                hovering_any = true;
                if clickable {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                    self.register_hover_tooltip(
                        "nav_prev_video",
                        rect.center().x,
                        rect.top() - 6.0,
                        s.tip_prev_video,
                        TooltipPlacement::Above,
                    );
                }
            }
            let h = ease_out_cubic(self.anim("nav_prev_video", hovered && alpha > 0.01, 16.0));
            if alpha > 0.01 {
                let p = ui.painter();
                if h > 0.01 {
                    p.rect_filled(
                        rect,
                        CornerRadius::ZERO,
                        Color32::from_rgba_unmultiplied(42, 42, 46, a((195.0 * h) as u8)),
                    );
                    p.rect_stroke(
                        rect,
                        CornerRadius::ZERO,
                        Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(255, 255, 255, a((72.0 * h) as u8)),
                        ),
                        egui::StrokeKind::Inside,
                    );
                }
                let col = Color32::from_rgba_unmultiplied(
                    (230.0 + 25.0 * h) as u8,
                    (230.0 + 25.0 * h) as u8,
                    (230.0 + 25.0 * h) as u8,
                    a((225.0 + 30.0 * h) as u8),
                );
                let shadow = Color32::from_rgba_unmultiplied(0, 0, 0, a((140.0 * (1.0 - h)) as u8));
                self.icons
                    .draw_nav_chevron(p, rect.center(), 20.0, false, col, shadow);
            }
            if clickable && resp.clicked() {
                nav_delta = -1;
            }
        }

        if has_next {
            let rect = Rect::from_min_max(
                Pos2::new(screen.right() - SIDE_NAV_W, mid_y - half_h),
                Pos2::new(screen.right(), mid_y + half_h),
            );
            next_rect_out = Some(rect);
            let resp = ui.interact(rect, egui::Id::new("nav_next_video"), sense);
            let hovered = resp.hovered();
            if hovered {
                hovering_any = true;
                if clickable {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                    self.register_hover_tooltip(
                        "nav_next_video",
                        rect.center().x,
                        rect.top() - 6.0,
                        s.tip_next_video,
                        TooltipPlacement::Above,
                    );
                }
            }
            let h = ease_out_cubic(self.anim("nav_next_video", hovered && alpha > 0.01, 16.0));
            if alpha > 0.01 {
                let p = ui.painter();
                if h > 0.01 {
                    p.rect_filled(
                        rect,
                        CornerRadius::ZERO,
                        Color32::from_rgba_unmultiplied(42, 42, 46, a((195.0 * h) as u8)),
                    );
                    p.rect_stroke(
                        rect,
                        CornerRadius::ZERO,
                        Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(255, 255, 255, a((72.0 * h) as u8)),
                        ),
                        egui::StrokeKind::Inside,
                    );
                }
                let col = Color32::from_rgba_unmultiplied(
                    (230.0 + 25.0 * h) as u8,
                    (230.0 + 25.0 * h) as u8,
                    (230.0 + 25.0 * h) as u8,
                    a((225.0 + 30.0 * h) as u8),
                );
                let shadow = Color32::from_rgba_unmultiplied(0, 0, 0, a((140.0 * (1.0 - h)) as u8));
                self.icons
                    .draw_nav_chevron(p, rect.center(), 20.0, true, col, shadow);
            }
            if clickable && resp.clicked() {
                nav_delta = 1;
            }
        }

        if nav_delta != 0 {
            self.navigate_sibling(nav_delta, ctx);
        }

        (hovering_any, prev_rect_out, next_rect_out)
    }

    /// Full-window dimmed saving progress overlay with spinning arc, smoothly interpolated
    /// percentage (gliding through intermediate digits without sudden jumps), and Cancel button.
    pub(crate) fn draw_saving_overlay(&mut self, ctx: &egui::Context, screen: Rect) {
        let hold_for_completion =
            !self.saving_trim && self.trim_last_completed_ok && self.trim_display_pct < 99.5;
        let target = if self.saving_trim || hold_for_completion {
            1.0
        } else {
            0.0
        };
        if self
            .saving_overlay_tween
            .update(target, 0.16, 0.22, self.last_dt)
        {
            self.anim_active = true;
        }

        let alpha = self.saving_overlay_tween.value();
        if alpha <= 0.01 {
            return;
        }

        let s = tr();
        let permille = self.trim_progress.load(Ordering::Acquire).min(1000);
        let raw_target = if self.saving_trim {
            (permille as f32) / 10.0
        } else if self.trim_last_completed_ok {
            100.0
        } else {
            self.trim_display_pct
        };
        let target_pct = raw_target.max(self.trim_display_pct).clamp(0.0, 100.0);
        let gap = target_pct - self.trim_display_pct;
        if gap > 0.05 {
            let dt = self.last_dt;
            let step = if self.saving_trim {
                // Smooth damped glide that chases live 50ms FFmpeg updates without snapping.
                let smooth = gap * (1.0 - (-10.0 * dt).exp());
                let max_step = (140.0 * dt).max(gap * 0.28);
                let min_step = 24.0 * dt;
                smooth.clamp(min_step, max_step).min(gap)
            } else {
                // Smooth completion glide up to 100% before overlay fades out.
                let smooth = gap * (1.0 - (-14.0 * dt).exp());
                smooth.clamp(185.0 * dt, 340.0 * dt).min(gap)
            };
            self.trim_display_pct = (self.trim_display_pct + step).min(target_pct);
            self.anim_active = true;
        } else {
            self.trim_display_pct = target_pct;
        }

        let pct = self.trim_display_pct.round().clamp(0.0, 100.0) as u32;
        let angle = self.saving_started_at.elapsed().as_secs_f32() * 4.8;
        let a = |v: u8| ((v as f32) * alpha).clamp(0.0, 255.0) as u8;
        let mut cancel_clicked = false;

        egui::Area::new(egui::Id::new("saving_overlay_blocker"))
            .order(Order::Foreground)
            .fixed_pos(screen.left_top())
            .show(ctx, |ui| {
                let (_rect, _resp) =
                    ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                let painter = ui.painter();

                painter.rect_filled(
                    screen,
                    0.0,
                    Color32::from_rgba_unmultiplied(0, 0, 0, a(162)),
                );

                let center = screen.center() - Vec2::new(0.0, 20.0);
                let spinner_color = Color32::from_rgba_unmultiplied(
                    ACCENT_BLUE_GLOW.r(),
                    ACCENT_BLUE_GLOW.g(),
                    ACCENT_BLUE_GLOW.b(),
                    a(255),
                );
                icons::draw_spinner_arc(painter, center, 26.0, angle, spinner_color);

                painter.text(
                    Pos2::new(center.x, center.y + 52.0),
                    Align2::CENTER_CENTER,
                    format!("{pct}%"),
                    FontId::proportional(19.0),
                    Color32::from_rgba_unmultiplied(245, 245, 245, a(245)),
                );

                if self.saving_trim {
                    let font = FontId::proportional(12.5);
                    let tw = painter
                        .layout_no_wrap(s.btn_cancel.to_owned(), font.clone(), Color32::WHITE)
                        .size()
                        .x;
                    let btn_w = (tw + 32.0).max(96.0);
                    let cancel_rect = Rect::from_center_size(
                        Pos2::new(center.x, center.y + 92.0),
                        Vec2::new(btn_w, 30.0),
                    );
                    let resp = ui.interact(
                        cancel_rect,
                        egui::Id::new("saving_cancel_btn"),
                        Sense::click(),
                    );
                    let hovered = resp.hovered();
                    if hovered {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let h = ease_out_cubic(self.anim("saving_cancel_btn", hovered, 16.0));
                    let painter = ui.painter();
                    painter.rect_filled(
                        cancel_rect,
                        3.0,
                        Color32::from_rgba_unmultiplied(255, 255, 255, a((20.0 + 28.0 * h) as u8)),
                    );
                    painter.rect_stroke(
                        cancel_rect,
                        3.0,
                        Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(
                                255,
                                255,
                                255,
                                a((72.0 + 56.0 * h) as u8),
                            ),
                        ),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        cancel_rect.center(),
                        Align2::CENTER_CENTER,
                        s.btn_cancel,
                        font,
                        Color32::from_rgba_unmultiplied(240, 240, 240, a(240)),
                    );
                    if resp.clicked() {
                        cancel_clicked = true;
                    }
                }
            });

        if cancel_clicked {
            self.cancel_saving_trim();
        }
    }

    /// Mandatory dark Windows 11 Fluent confirmation dialog before moving the open video to Recycle Bin.
    pub(crate) fn draw_delete_confirm_overlay(&mut self, ctx: &egui::Context, screen: Rect) {
        let target = if self.confirm_delete { 1.0 } else { 0.0 };
        if self
            .delete_confirm_tween
            .update(target, 0.14, 0.16, self.last_dt)
        {
            self.anim_active = true;
        }

        let alpha = self.delete_confirm_tween.value();
        if alpha <= 0.01 {
            return;
        }

        let s = tr();
        let a = |v: u8| ((v as f32) * alpha).clamp(0.0, 255.0) as u8;
        let filename = self.delete_confirm_filename.clone();

        let mut do_confirm = false;
        let mut do_cancel = false;

        egui::Area::new(egui::Id::new("delete_confirm_blocker"))
            .order(Order::Foreground)
            .fixed_pos(screen.left_top())
            .show(ctx, |ui| {
                let (_bg_rect, bg_resp) =
                    ui.allocate_exact_size(screen.size(), Sense::click());

                let card_w = (screen.width() - 48.0).clamp(290.0, 410.0);
                let inner_w = card_w - 44.0;
                let title_font = FontId::proportional(16.0);
                let name_font = FontId::proportional(13.0);
                let btn_font = FontId::proportional(12.5);

                let (title_galley, name_galley, del_tw, can_tw) = {
                    let painter = ui.painter();
                    let tg = painter.layout(
                        s.confirm_delete_title.to_owned(),
                        title_font,
                        Color32::from_rgba_unmultiplied(245, 245, 245, a(250)),
                        inner_w,
                    );
                    let short_name = truncate_with_ellipsis(painter, &filename, &name_font, inner_w);
                    let ng = painter.layout_no_wrap(
                        short_name,
                        name_font,
                        Color32::from_rgba_unmultiplied(188, 188, 194, a(235)),
                    );
                    let dw = painter
                        .layout_no_wrap(s.btn_delete.to_owned(), btn_font.clone(), Color32::WHITE)
                        .size()
                        .x;
                    let cw = painter
                        .layout_no_wrap(s.btn_cancel.to_owned(), btn_font.clone(), Color32::WHITE)
                        .size()
                        .x;
                    (tg, ng, dw, cw)
                };

                let card_h =
                    (24.0 + title_galley.size().y + 10.0 + name_galley.size().y + 24.0 + 32.0 + 22.0)
                        .max(142.0);
                let card_rect = Rect::from_center_size(screen.center(), Vec2::new(card_w, card_h));

                let del_w = (del_tw + 28.0).max(96.0);
                let can_w = (can_tw + 28.0).max(92.0);
                let btn_h = 32.0;
                let btn_bottom = card_rect.bottom() - 20.0;
                let btn_top = btn_bottom - btn_h;

                let cancel_rect = Rect::from_min_max(
                    Pos2::new(card_rect.right() - 22.0 - can_w, btn_top),
                    Pos2::new(card_rect.right() - 22.0, btn_bottom),
                );
                let delete_rect = Rect::from_min_max(
                    Pos2::new(cancel_rect.left() - 10.0 - del_w, btn_top),
                    Pos2::new(cancel_rect.left() - 10.0, btn_bottom),
                );

                let sense = if self.confirm_delete {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let del_resp =
                    ui.interact(delete_rect, egui::Id::new("confirm_delete_ok"), sense);
                let can_resp =
                    ui.interact(cancel_rect, egui::Id::new("confirm_delete_cancel"), sense);

                if self.confirm_delete && (del_resp.hovered() || can_resp.hovered()) {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }

                let h_del = ease_out_cubic(self.anim(
                    "confirm_delete_ok",
                    self.confirm_delete && del_resp.hovered(),
                    16.0,
                ));
                let h_can = ease_out_cubic(self.anim(
                    "confirm_delete_cancel",
                    self.confirm_delete && can_resp.hovered(),
                    16.0,
                ));

                let painter = ui.painter();
                painter.rect_filled(
                    screen,
                    0.0,
                    Color32::from_rgba_unmultiplied(0, 0, 0, a(158)),
                );

                // Soft shadow + dark Fluent surface card.
                painter.rect_filled(
                    card_rect.translate(Vec2::new(0.0, 6.0)).expand(2.0),
                    8.0,
                    Color32::from_rgba_unmultiplied(0, 0, 0, a(110)),
                );
                painter.rect_filled(
                    card_rect,
                    6.0,
                    Color32::from_rgba_unmultiplied(32, 32, 36, a(248)),
                );
                painter.rect_stroke(
                    card_rect,
                    6.0,
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, a(42))),
                    egui::StrokeKind::Inside,
                );

                let text_x = card_rect.left() + 22.0;
                let title_y = card_rect.top() + 22.0;
                painter.galley(
                    Pos2::new(text_x, title_y),
                    Arc::clone(&title_galley),
                    Color32::WHITE,
                );
                let name_y = title_y + title_galley.size().y + 10.0;
                painter.galley(Pos2::new(text_x, name_y), name_galley, Color32::WHITE);

                let del_r = (196.0 + 36.0 * h_del).min(255.0) as u8;
                let del_g = (43.0 - 20.0 * h_del).max(0.0) as u8;
                let del_b = (28.0 + 7.0 * h_del).min(255.0) as u8;
                painter.rect_filled(
                    delete_rect,
                    3.0,
                    Color32::from_rgba_unmultiplied(del_r, del_g, del_b, a(248)),
                );
                painter.text(
                    delete_rect.center(),
                    Align2::CENTER_CENTER,
                    s.btn_delete,
                    btn_font.clone(),
                    Color32::from_rgba_unmultiplied(250, 250, 250, a(250)),
                );

                painter.rect_filled(
                    cancel_rect,
                    3.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, a((22.0 + 28.0 * h_can) as u8)),
                );
                painter.rect_stroke(
                    cancel_rect,
                    3.0,
                    Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(
                            255,
                            255,
                            255,
                            a((62.0 + 52.0 * h_can) as u8),
                        ),
                    ),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    cancel_rect.center(),
                    Align2::CENTER_CENTER,
                    s.btn_cancel,
                    btn_font,
                    Color32::from_rgba_unmultiplied(240, 240, 240, a(245)),
                );

                if self.confirm_delete {
                    if del_resp.clicked() {
                        do_confirm = true;
                    } else if can_resp.clicked() {
                        do_cancel = true;
                    } else if bg_resp.clicked() {
                        let clicked_outside = bg_resp
                            .interact_pointer_pos()
                            .map(|p| !card_rect.contains(p))
                            .unwrap_or(false);
                        if clicked_outside {
                            do_cancel = true;
                        }
                    }
                }
            });

        if do_confirm {
            self.confirm_delete_current_file(ctx);
        } else if do_cancel {
            self.cancel_delete_confirmation();
        }
    }

    /// Soft visual drop-zone veil when dragging a video file over the window.
    pub(crate) fn draw_drag_drop_overlay(&self, painter: &Painter, screen: Rect) {
        let s = tr();
        painter.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 128));
        painter.rect_stroke(
            screen.shrink(6.0),
            6.0,
            Stroke::new(2.0_f32, ACCENT_BLUE_BRIGHT),
            egui::StrokeKind::Inside,
        );

        let font = FontId::proportional(16.0);
        let galley = painter.layout_no_wrap(
            s.drop_overlay_label.to_owned(),
            font,
            Color32::from_gray(245),
        );
        let pill = Rect::from_center_size(
            screen.center(),
            Vec2::new(galley.size().x + 36.0, galley.size().y + 20.0),
        );
        painter.rect_filled(pill, 6.0, Color32::from_rgba_unmultiplied(24, 24, 28, 232));
        painter.rect_stroke(
            pill,
            6.0,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(30, 150, 255, 190)),
            egui::StrokeKind::Inside,
        );
        painter.galley(
            Pos2::new(
                (pill.center().x - galley.size().x * 0.5).round(),
                (pill.center().y - galley.size().y * 0.5).round(),
            ),
            galley,
            Color32::WHITE,
        );
    }

    /// Draws the in-window notification toast positioned safely below `─ □ ×` (`top_y = 38.0`),
    /// returning its repaint schedule so the static hold period (~3.4s) never spins at 144Hz.
    pub(crate) fn draw_toast(&mut self, painter: &Painter, screen: Rect) -> ToastRepaint {
        let Some(toast) = &self.toast else {
            return ToastRepaint::None;
        };
        let elapsed = toast.created_at.elapsed();
        if elapsed >= TOAST_DURATION {
            self.toast = None;
            return ToastRepaint::None;
        }

        let elapsed_s = elapsed.as_secs_f32();
        let remaining = TOAST_DURATION.saturating_sub(elapsed);
        let remaining_s = remaining.as_secs_f32();

        let (alpha, schedule) = if elapsed_s < TOAST_FADE_IN_SEC {
            let t = (elapsed_s / TOAST_FADE_IN_SEC).clamp(0.0, 1.0);
            (ease_out_cubic(t), ToastRepaint::Animating)
        } else if remaining_s < TOAST_FADE_OUT_SEC {
            let t = (remaining_s / TOAST_FADE_OUT_SEC).clamp(0.0, 1.0);
            (ease_out_cubic(t), ToastRepaint::Animating)
        } else {
            let wait = remaining.saturating_sub(Duration::from_secs_f32(TOAST_FADE_OUT_SEC));
            (1.0, ToastRepaint::HoldFor(wait.max(Duration::from_millis(16))))
        };

        let a = |v: u8| ((v as f32) * alpha) as u8;
        let font = FontId::proportional(13.0);
        let max_w = (screen.width() - 80.0).max(200.0);
        let galley = painter.layout(
            toast.message.clone(),
            font,
            Color32::from_rgba_unmultiplied(242, 242, 242, a(245)),
            max_w,
        );

        let box_w = galley.size().x + 46.0;
        let box_h = (galley.size().y + 18.0).max(36.0);
        let top_y = 38.0;
        let rect = Rect::from_center_size(
            Pos2::new(screen.center().x, top_y + box_h * 0.5),
            Vec2::new(box_w, box_h),
        );

        let accent = if toast.is_error {
            ERROR_RED
        } else {
            SUCCESS_GREEN
        };
        painter.rect_filled(
            rect,
            5.0,
            Color32::from_rgba_unmultiplied(22, 22, 26, a(232)),
        );
        painter.rect_stroke(
            rect,
            5.0,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), a(165)),
            ),
            egui::StrokeKind::Inside,
        );

        let icon_center = Pos2::new(rect.left() + 19.0, rect.center().y);
        let icon_color =
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), a(255));
        if toast.is_error {
            self.icons
                .draw_error_cross(painter, icon_center, 16.0, icon_color);
        } else {
            self.icons.draw_check(painter, icon_center, 16.0, icon_color);
        }

        let text_pos = Pos2::new(rect.left() + 33.0, rect.center().y - galley.size().y * 0.5);
        painter.galley(text_pos, galley, Color32::WHITE);

        schedule
    }
}
