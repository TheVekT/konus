use crate::app::{TrimDragTarget, VideoPlayerApp};
use crate::ui::widgets::{ease_out_cubic, paint_time_tooltip};
use crate::ui::{ACCENT_BLUE_BRIGHT, ACCENT_BLUE_GLOW, MIN_TRIM_GAP_SEC, SCRUB_SEEK_INTERVAL};
use egui::{Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};
use std::time::Instant;

impl VideoPlayerApp {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_playback_timeline(
        &mut self,
        ui: &mut egui::Ui,
        timeline_rect: Rect,
        timeline_y: f32,
        position: f64,
        duration: f64,
        alpha: f32,
        blue: Color32,
        blue_bright: Color32,
    ) {
        let locked = self.is_input_locked();
        let sense = if locked {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let resp = ui.interact(timeline_rect, egui::Id::new("timeline_bar"), sense);
        self.dragging_timeline = !locked && resp.dragged();

        if !locked && duration > 0.0 {
            if resp.drag_started() {
                if let Some(player) = self.player.as_mut() {
                    self.scrub_was_playing = !player.state.paused && !player.state.eof_reached;
                    if self.scrub_was_playing {
                        player.set_paused(true);
                    }
                }
                self.last_scrub_seek_target = -1.0;
                self.last_scrub_seek_time = Instant::now() - SCRUB_SEEK_INTERVAL;
            }

            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let frac =
                        ((pos.x - timeline_rect.left()) / timeline_rect.width()).clamp(0.0, 1.0);
                    let target = (frac as f64) * duration;
                    self.scrub_preview_pos = Some(target);
                    self.scrub_seek_throttled(target);
                    self.last_mouse_move = Instant::now();
                }
            } else if resp.drag_stopped() {
                let final_target = self.scrub_preview_pos.take();
                if let Some(t) = final_target {
                    self.seek_clamped(t);
                }
                if self.scrub_was_playing {
                    self.scrub_was_playing = false;
                    if let Some(player) = self.player.as_mut() {
                        player.set_paused(false);
                    }
                }
                self.last_mouse_move = Instant::now();
            } else if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let frac =
                        ((pos.x - timeline_rect.left()) / timeline_rect.width()).clamp(0.0, 1.0);
                    self.scrub_preview_pos = None;
                    self.seek_clamped((frac as f64) * duration);
                    self.last_mouse_move = Instant::now();
                }
            }
        }

        let display_pos = self.scrub_preview_pos.unwrap_or(position);
        let frac = if duration > 0.0 {
            (display_pos / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };

        let h = ease_out_cubic(self.anim(
            "timeline_bar",
            (resp.hovered() || resp.dragged()) && !locked,
            16.0,
        ));
        let a = |v: u8| ((v as f32) * alpha).clamp(0.0, 255.0) as u8;
        let track_h = 1.8 + 1.4 * h;
        let thumb_r = 6.2 + 1.8 * h;
        let painter = ui.painter();

        let track_rect = Rect::from_min_max(
            Pos2::new(timeline_rect.left(), timeline_y - track_h * 0.5),
            Pos2::new(timeline_rect.right(), timeline_y + track_h * 0.5),
        );
        painter.rect_filled(
            track_rect,
            track_h * 0.5,
            Color32::from_rgba_unmultiplied(255, 255, 255, a(90)),
        );

        let thumb_x = timeline_rect.left() + timeline_rect.width() * frac;
        painter.rect_filled(
            Rect::from_min_max(track_rect.left_top(), Pos2::new(thumb_x, track_rect.bottom())),
            track_h * 0.5,
            blue,
        );

        let center = Pos2::new(thumb_x, timeline_y);
        painter.circle_filled(center, thumb_r, Color32::from_rgba_unmultiplied(0, 0, 0, a(255)));
        painter.circle_stroke(center, thumb_r, Stroke::new(1.8_f32, blue_bright));

        // Instant precision time tooltip (`H:MM:SS.cc`) when hovering or dragging.
        if !locked && duration > 0.0 {
            let screen = ui.ctx().screen_rect();
            if resp.dragged() || resp.is_pointer_button_down_on() {
                paint_time_tooltip(
                    ui.ctx(),
                    screen,
                    thumb_x,
                    timeline_y - 16.0,
                    display_pos,
                    alpha,
                );
                self.instant_tooltip_drawn = true;
            } else if resp.hovered() {
                if let Some(pos) = ui.ctx().input(|i| i.pointer.hover_pos()) {
                    if (pos.x - thumb_x).abs() <= 12.0 {
                        paint_time_tooltip(
                            ui.ctx(),
                            screen,
                            thumb_x,
                            timeline_y - 16.0,
                            display_pos,
                            alpha,
                        );
                    } else {
                        let hover_frac = ((pos.x - timeline_rect.left()) / timeline_rect.width())
                            .clamp(0.0, 1.0);
                        let hover_sec = (hover_frac as f64) * duration;
                        paint_time_tooltip(
                            ui.ctx(),
                            screen,
                            pos.x,
                            timeline_y - 16.0,
                            hover_sec,
                            alpha,
                        );
                    }
                    self.instant_tooltip_drawn = true;
                }
            }
        }
    }

    pub(crate) fn draw_trim_timeline(
        &mut self,
        ui: &mut egui::Ui,
        timeline_rect: Rect,
        timeline_y: f32,
        position: f64,
        duration: f64,
        alpha: f32,
    ) {
        let locked = self.is_input_locked();
        let knob_y = timeline_y - 24.0;
        let interactive_rect = Rect::from_min_max(
            Pos2::new(timeline_rect.left() - 10.0, knob_y - 12.0),
            Pos2::new(timeline_rect.right() + 10.0, timeline_y + 15.0),
        );
        let sense = if locked {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let resp = ui.interact(interactive_rect, egui::Id::new("trim_timeline_bar"), sense);

        let to_x = |sec: f64| -> f32 {
            let frac = if duration > 0.0 {
                (sec / duration).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            timeline_rect.left() + timeline_rect.width() * frac
        };
        let to_sec = |x: f32| -> f64 {
            if duration <= 0.0 {
                return 0.0;
            }
            let frac = ((x - timeline_rect.left()) / timeline_rect.width()).clamp(0.0, 1.0) as f64;
            frac * duration
        };

        let start_x = to_x(self.trim_start);
        let end_x = to_x(self.trim_end);

        if !locked && (resp.drag_started() || resp.clicked()) {
            if let Some(pos) = resp.interact_pointer_pos() {
                if pos.y < timeline_y - 10.0 {
                    self.trim_drag = TrimDragTarget::Playhead;
                } else {
                    let d_start = (pos.x - start_x).abs();
                    let d_end = (pos.x - end_x).abs();
                    let grab_threshold = 12.0;
                    if d_start <= grab_threshold && d_end <= grab_threshold {
                        // When handles are very close, split cleanly by midpoint.
                        if pos.x <= (start_x + end_x) * 0.5 {
                            self.trim_drag = TrimDragTarget::Start;
                        } else {
                            self.trim_drag = TrimDragTarget::End;
                        }
                    } else if d_start <= grab_threshold {
                        self.trim_drag = TrimDragTarget::Start;
                    } else if d_end <= grab_threshold {
                        self.trim_drag = TrimDragTarget::End;
                    } else {
                        self.trim_drag = TrimDragTarget::Playhead;
                    }
                }
            }
            if resp.drag_started() {
                if let Some(player) = self.player.as_mut() {
                    if !player.state.paused {
                        player.set_paused(true);
                    }
                }
                self.last_scrub_seek_target = -1.0;
                self.last_scrub_seek_time = Instant::now() - SCRUB_SEEK_INTERVAL;
            }
        }

        if !locked && duration > 0.0 {
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let t = to_sec(pos.x);
                    match self.trim_drag {
                        TrimDragTarget::Start => {
                            let clamped = t.clamp(0.0, (self.trim_end - MIN_TRIM_GAP_SEC).max(0.0));
                            self.trim_start = clamped;
                            self.scrub_preview_pos = Some(clamped);
                            self.scrub_seek_throttled(clamped);
                        }
                        TrimDragTarget::End => {
                            let clamped = t.clamp(
                                (self.trim_start + MIN_TRIM_GAP_SEC).min(duration),
                                duration,
                            );
                            self.trim_end = clamped;
                            self.scrub_preview_pos = Some(clamped);
                            self.scrub_seek_throttled(clamped);
                        }
                        TrimDragTarget::Playhead => {
                            let clamped = t.clamp(self.trim_start, self.trim_end);
                            self.scrub_preview_pos = Some(clamped);
                            self.scrub_seek_throttled(clamped);
                        }
                        TrimDragTarget::None => {}
                    }
                    self.last_mouse_move = Instant::now();
                }
            } else if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let t = to_sec(pos.x);
                    let target = match self.trim_drag {
                        TrimDragTarget::Start => {
                            let clamped = t.clamp(0.0, (self.trim_end - MIN_TRIM_GAP_SEC).max(0.0));
                            self.trim_start = clamped;
                            Some(clamped)
                        }
                        TrimDragTarget::End => {
                            let clamped = t.clamp(
                                (self.trim_start + MIN_TRIM_GAP_SEC).min(duration),
                                duration,
                            );
                            self.trim_end = clamped;
                            Some(clamped)
                        }
                        TrimDragTarget::Playhead => Some(t.clamp(self.trim_start, self.trim_end)),
                        TrimDragTarget::None => None,
                    };
                    if let Some(sec) = target {
                        self.scrub_preview_pos = None;
                        if let Some(p) = self.player.as_mut() {
                            p.seek_abs(sec);
                        }
                    }
                    self.trim_drag = TrimDragTarget::None;
                    self.last_mouse_move = Instant::now();
                }
            }
        }

        if resp.drag_stopped() {
            let final_target = self.scrub_preview_pos.take();
            if let Some(sec) = final_target {
                if let Some(p) = self.player.as_mut() {
                    p.seek_abs(sec);
                }
            }
            self.trim_drag = TrimDragTarget::None;
        }
        self.dragging_timeline = !locked && self.trim_drag != TrimDragTarget::None;

        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        let mut hover_start = self.trim_drag == TrimDragTarget::Start;
        let mut hover_end = self.trim_drag == TrimDragTarget::End;
        let mut hover_playhead = self.trim_drag == TrimDragTarget::Playhead;

        let display_pos = self.scrub_preview_pos.unwrap_or(position);
        let clamped_pos = display_pos.clamp(self.trim_start, self.trim_end);
        let play_x = to_x(clamped_pos);

        if !locked {
            if let Some(p) = hover_pos {
                if interactive_rect.contains(p) {
                    if p.y < timeline_y - 10.0 && (p.x - play_x).abs() <= 14.0 {
                        hover_playhead = true;
                        ui.ctx().set_cursor_icon(CursorIcon::Grab);
                    } else if p.y >= timeline_y - 12.0 {
                        let d_s = (p.x - start_x).abs();
                        let d_e = (p.x - end_x).abs();
                        if d_s <= 11.0 && (d_e > 11.0 || p.x <= (start_x + end_x) * 0.5) {
                            hover_start = true;
                            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                        } else if d_e <= 11.0 {
                            hover_end = true;
                            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                        }
                    }
                }
            }
        }

        let h_start = ease_out_cubic(self.anim("trim_start_h", hover_start, 16.0));
        let h_end = ease_out_cubic(self.anim("trim_end_h", hover_end, 16.0));
        let h_head = ease_out_cubic(self.anim("trim_head_h", hover_playhead, 16.0));

        let start_x = to_x(self.trim_start);
        let end_x = to_x(self.trim_end);
        let play_x = to_x(clamped_pos);
        let a = |v: u8| ((v as f32) * alpha).clamp(0.0, 255.0) as u8;
        let painter = ui.painter();

        // Thin sleek background track.
        let bg_bar = Rect::from_min_max(
            Pos2::new(timeline_rect.left(), timeline_y - 1.8),
            Pos2::new(timeline_rect.right(), timeline_y + 1.8),
        );
        painter.rect_filled(
            bg_bar,
            1.8,
            Color32::from_rgba_unmultiplied(165, 168, 175, a(95)),
        );

        // Selected segment bar.
        let sel_bar = Rect::from_min_max(
            Pos2::new(start_x, timeline_y - 2.0),
            Pos2::new(end_x.max(start_x + 2.0), timeline_y + 2.0),
        );
        painter.rect_filled(
            sel_bar,
            2.0,
            Color32::from_rgba_unmultiplied(
                ACCENT_BLUE_BRIGHT.r(),
                ACCENT_BLUE_BRIGHT.g(),
                ACCENT_BLUE_BRIGHT.b(),
                a(235),
            ),
        );

        // Elevated playhead stem & glowing circular knob.
        let stem_col = Color32::from_rgba_unmultiplied(
            ACCENT_BLUE_GLOW.r(),
            ACCENT_BLUE_GLOW.g(),
            ACCENT_BLUE_GLOW.b(),
            a(245),
        );
        painter.line_segment(
            [Pos2::new(play_x, timeline_y), Pos2::new(play_x, knob_y)],
            Stroke::new(2.0_f32, stem_col),
        );
        let knob_center = Pos2::new(play_x, knob_y);
        painter.circle_filled(
            knob_center,
            8.5 + 2.0 * h_head,
            Color32::from_rgba_unmultiplied(
                ACCENT_BLUE_GLOW.r(),
                ACCENT_BLUE_GLOW.g(),
                ACCENT_BLUE_GLOW.b(),
                a((72.0 + 48.0 * h_head) as u8),
            ),
        );
        painter.circle_filled(
            knob_center,
            5.0 + 0.9 * h_head,
            Color32::from_rgba_unmultiplied(
                ACCENT_BLUE_GLOW.r(),
                ACCENT_BLUE_GLOW.g(),
                ACCENT_BLUE_GLOW.b(),
                a(255),
            ),
        );
        painter.circle_filled(
            knob_center,
            2.0 + 0.3 * h_head,
            Color32::from_rgba_unmultiplied(210, 240, 255, a(235)),
        );

        // Rounded blue start/end vertical pills with dark inner grip notch.
        for (hx, ht) in [(start_x, h_start), (end_x, h_end)] {
            let hw = 10.0 + 1.4 * ht;
            let hh = 24.0 + 2.0 * ht;
            let h_rect = Rect::from_center_size(Pos2::new(hx, timeline_y), Vec2::new(hw, hh));
            let r = (36.0 + 22.0 * ht).min(255.0) as u8;
            let g = (158.0 + 22.0 * ht).min(255.0) as u8;
            let b = 255u8;
            painter.rect_filled(h_rect, 3.5, Color32::from_rgba_unmultiplied(r, g, b, a(255)));
            painter.line_segment(
                [Pos2::new(hx, timeline_y - 5.0), Pos2::new(hx, timeline_y + 5.0)],
                Stroke::new(1.6_f32, Color32::from_rgba_unmultiplied(15, 32, 48, a(210))),
            );
        }

        // Instant precision time tooltip (`H:MM:SS.cc`).
        if !locked && duration > 0.0 {
            let screen = ui.ctx().screen_rect();
            let tooltip_target: Option<(f32, f32, f64)> = match self.trim_drag {
                TrimDragTarget::Start => Some((start_x, timeline_y - 20.0, self.trim_start)),
                TrimDragTarget::End => Some((end_x, timeline_y - 20.0, self.trim_end)),
                TrimDragTarget::Playhead => Some((play_x, knob_y - 14.0, clamped_pos)),
                TrimDragTarget::None => {
                    if hover_playhead {
                        Some((play_x, knob_y - 14.0, clamped_pos))
                    } else if hover_start {
                        Some((start_x, timeline_y - 20.0, self.trim_start))
                    } else if hover_end {
                        Some((end_x, timeline_y - 20.0, self.trim_end))
                    } else if let Some(p) = hover_pos {
                        if interactive_rect.contains(p) && p.y >= timeline_y - 12.0 {
                            Some((p.x, timeline_y - 16.0, to_sec(p.x)))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
            };
            if let Some((ax, ay, sec)) = tooltip_target {
                paint_time_tooltip(ui.ctx(), screen, ax, ay, sec, alpha);
                self.instant_tooltip_drawn = true;
            }
        }
    }
}
