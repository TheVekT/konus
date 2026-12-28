use crate::config::{
    default_trim_filename, display_title_without_ext, ensure_output_extension, list_sibling_videos,
    paths_refer_to_same_file, AppConfig, MIN_WINDOW_H, MIN_WINDOW_W, VIDEO_EXTENSIONS,
};
use crate::file_watch::FileDeletionWatcher;
use crate::i18n::{current_lang, tr};
use crate::icons::IconAtlas;
use crate::player::MpvPlayer;
use crate::trim::{run_lossless_trim_cancellable, TrimOutcome};
use crate::ui::overlays::ToastRepaint;
use crate::ui::widgets::{
    configure_dark_visuals, install_system_font, paint_fluent_tooltip, step_progress, SmoothTween,
    TooltipPlacement,
};
use crate::ui::{
    AUTO_HIDE_DELAY, BOTTOM_CONTROLS_HIT_H, SCRUB_MIN_DELTA_SEC, SCRUB_SEEK_INTERVAL,
    SINGLE_CLICK_DELAY, TITLE_AUTO_HIDE_DELAY, TOOLTIP_HOVER_DELAY, TOP_BTN_H,
    WINDOW_SAVE_DEBOUNCE,
};
use crate::win32::MediaKeyEvent;
use egui::{
    Color32, CursorIcon, Event, Key, LayerId, Order, Painter, Pos2, Rect, Sense, ViewportCommand,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrimDragTarget {
    None,
    Start,
    End,
    Playhead,
}

pub(crate) struct Toast {
    pub message: String,
    pub is_error: bool,
    pub created_at: Instant,
}

struct HoverTooltip {
    key: &'static str,
    anchor_x: f32,
    anchor_y: f32,
    label: &'static str,
    placement: TooltipPlacement,
}

enum DialogResult {
    OpenFile(Option<PathBuf>),
    SaveTrim {
        source: PathBuf,
        start: f64,
        end: f64,
        output: Option<PathBuf>,
    },
}

/// Time-based deferred window transition (immune to 144–240 Hz frame-rate variations).
#[derive(Debug, Clone, Copy)]
struct WindowTransition {
    skip_first_frame: bool,
    next_retry_at: Instant,
    deadline: Instant,
}

impl WindowTransition {
    fn new(skip_first_frame: bool, initial_delay: Duration, max_duration: Duration) -> Self {
        let now = Instant::now();
        Self {
            skip_first_frame,
            next_retry_at: now + initial_delay,
            deadline: now + max_duration,
        }
    }
}

pub struct VideoPlayerApp {
    pub(crate) player: Option<MpvPlayer>,
    pub(crate) init_error: Option<String>,
    pub(crate) config: AppConfig,
    pub(crate) icons: IconAtlas,

    pub(crate) current_file: Option<PathBuf>,
    pub(crate) display_title: String,
    pub(crate) folder_videos: Vec<PathBuf>,
    pub(crate) folder_index: Option<usize>,
    watcher: Option<FileDeletionWatcher>,

    // Continuous zero-jump eased animations
    overlay_tween: SmoothTween,
    pub(crate) overlay_alpha: f32,
    title_tween: SmoothTween,
    pub(crate) title_layer_alpha: f32,
    pub(crate) top_slide_tween: SmoothTween,
    pub(crate) saving_overlay_tween: SmoothTween,
    pub(crate) delete_confirm_tween: SmoothTween,
    hover_anims: HashMap<&'static str, f32>,
    pub(crate) anim_active: bool,

    // Unified hover tooltip tracking (with subtle hover delay + instant-tooltip dedup)
    active_tip_key: Option<&'static str>,
    active_tip_since: Instant,
    frame_tip_candidate: Option<HoverTooltip>,
    pub(crate) instant_tooltip_drawn: bool,
    pub(crate) volume_tip_until: Option<Instant>,

    // Mouse, auto-hide, single-vs-double-click, and press-origin focus-activation guard
    last_mouse_pos: Option<Pos2>,
    pub(crate) last_mouse_move: Instant,
    last_title_activity: Instant,
    ui_manually_hidden: bool,
    manual_hide_mouse_pos: Option<Pos2>,
    pending_single_click: Option<(Instant, Option<Pos2>)>,
    was_focused: bool,
    press_started_focused: bool,
    prev_paused: bool,
    last_frame_time: Instant,
    pub(crate) last_dt: f32,
    pub(crate) dragging_timeline: bool,
    pub(crate) dragging_volume: bool,
    gl_initialized: bool,

    // Native Windows 11 DWM, Win32 subclass, sleep guard & geometry persistence state
    #[cfg(windows)]
    win_hwnd: Option<isize>,
    #[cfg(windows)]
    win_corners_rounded: Option<bool>,
    sleep_prevented: bool,
    window_geometry_ready_at: Instant,
    window_state_dirty_since: Option<Instant>,

    // Smooth scrubbing state (throttled async keyframe seeks + exact seek on release)
    pub(crate) scrub_was_playing: bool,
    pub(crate) scrub_preview_pos: Option<f64>,
    pub(crate) last_scrub_seek_time: Instant,
    pub(crate) last_scrub_seek_target: f64,

    // Fullscreen & maximize state transitions (time-based retries)
    pub(crate) is_fullscreen: bool,
    was_maximized_before_fs: bool,
    pending_enter_fs: Option<WindowTransition>,
    pending_restore_max: Option<WindowTransition>,

    // Async non-blocking file dialog state
    dialog_open: bool,
    dialog_rx: Option<Receiver<DialogResult>>,
    restore_fs_after_dialog: bool,

    // Trim mode state
    pub(crate) trim_mode: bool,
    pub(crate) trim_start: f64,
    pub(crate) trim_end: f64,
    pub(crate) trim_drag: TrimDragTarget,
    last_trim_clamp_at: Instant,
    pub(crate) saving_trim: bool,
    pub(crate) saving_started_at: Instant,
    pub(crate) trim_progress: Arc<AtomicU32>,
    pub(crate) trim_display_pct: f32,
    pub(crate) trim_last_completed_ok: bool,
    trim_cancel: Arc<AtomicBool>,
    trim_rx: Option<Receiver<TrimOutcome>>,
    trim_worker_handle: Option<JoinHandle<()>>,

    // Mandatory Recycle Bin confirmation modal state
    pub(crate) confirm_delete: bool,
    delete_was_playing: bool,
    pub(crate) delete_confirm_filename: String,

    // In-window notification toast
    pub(crate) toast: Option<Toast>,
}

impl VideoPlayerApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: AppConfig,
        initial_file: Option<PathBuf>,
    ) -> Self {
        let lang = current_lang();
        install_system_font(&cc.egui_ctx, lang);
        configure_dark_visuals(&cc.egui_ctx);
        let icons = IconAtlas::load(&cc.egui_ctx);

        let start_fullscreen = config.window_fullscreen;
        let start_was_max = start_fullscreen && config.window_maximized;
        // On Windows with a saved physical rect, move the hidden window to the target monitor
        // FIRST and then maximize on frame 1 so Monitor-2 maximization restores accurately.
        let defer_win_maximize = cfg!(windows)
            && !start_fullscreen
            && config.window_maximized
            && config.validated_phys_rect().is_some();

        #[cfg(windows)]
        let start_rounded = !start_fullscreen && !config.window_maximized;
        #[cfg(windows)]
        let win_hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let hwnd = cc.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            });
            if let Some(h) = hwnd {
                crate::win32::install_window_subclass(h, cc.egui_ctx.clone(), start_fullscreen);
                crate::win32::apply_win11_corner_rounding(h, start_rounded);
                if let Some(phys_rect) = config.validated_phys_rect() {
                    crate::win32::apply_physical_rect(h, phys_rect);
                }
            }
            hwnd
        };

        let (player, init_error) = match MpvPlayer::new(config.volume) {
            Ok(p) => {
                p.attach_egui_ctx(cc.egui_ctx.clone());
                (Some(p), None)
            }
            Err(e) => (None, Some(e)),
        };

        let now = Instant::now();
        let mut app = Self {
            player,
            init_error,
            config,
            icons,
            current_file: None,
            display_title: String::new(),
            folder_videos: Vec::new(),
            folder_index: None,
            watcher: None,
            overlay_tween: SmoothTween::new(1.0),
            overlay_alpha: 1.0,
            title_tween: SmoothTween::new(0.0),
            title_layer_alpha: 0.0,
            top_slide_tween: SmoothTween::new(if start_fullscreen { 0.0 } else { 1.0 }),
            saving_overlay_tween: SmoothTween::new(0.0),
            delete_confirm_tween: SmoothTween::new(0.0),
            hover_anims: HashMap::new(),
            anim_active: false,
            active_tip_key: None,
            active_tip_since: now,
            frame_tip_candidate: None,
            instant_tooltip_drawn: false,
            volume_tip_until: None,
            last_mouse_pos: None,
            last_mouse_move: now,
            last_title_activity: now,
            ui_manually_hidden: false,
            manual_hide_mouse_pos: None,
            pending_single_click: None,
            was_focused: true,
            press_started_focused: true,
            prev_paused: false,
            last_frame_time: now,
            last_dt: 0.016,
            dragging_timeline: false,
            dragging_volume: false,
            gl_initialized: false,
            #[cfg(windows)]
            win_hwnd,
            #[cfg(windows)]
            win_corners_rounded: Some(start_rounded),
            sleep_prevented: false,
            window_geometry_ready_at: now + Duration::from_millis(450),
            window_state_dirty_since: None,
            scrub_was_playing: false,
            scrub_preview_pos: None,
            last_scrub_seek_time: now - Duration::from_secs(1),
            last_scrub_seek_target: -1.0,
            is_fullscreen: start_fullscreen,
            was_maximized_before_fs: start_was_max,
            pending_enter_fs: if start_fullscreen {
                Some(WindowTransition::new(
                    true,
                    Duration::ZERO,
                    Duration::from_millis(500),
                ))
            } else {
                None
            },
            pending_restore_max: if defer_win_maximize {
                Some(WindowTransition::new(
                    true,
                    Duration::ZERO,
                    Duration::from_millis(500),
                ))
            } else {
                None
            },
            dialog_open: false,
            dialog_rx: None,
            restore_fs_after_dialog: false,
            trim_mode: false,
            trim_start: 0.0,
            trim_end: 0.0,
            trim_drag: TrimDragTarget::None,
            last_trim_clamp_at: now - Duration::from_secs(1),
            saving_trim: false,
            saving_started_at: now,
            trim_progress: Arc::new(AtomicU32::new(0)),
            trim_display_pct: 0.0,
            trim_last_completed_ok: false,
            trim_cancel: Arc::new(AtomicBool::new(false)),
            trim_rx: None,
            trim_worker_handle: None,
            confirm_delete: false,
            delete_was_playing: false,
            delete_confirm_filename: String::new(),
            toast: None,
        };

        if let Some(path) = initial_file {
            app.open_file(path, &cc.egui_ctx);
        }

        app
    }

    pub(crate) fn is_input_locked(&self) -> bool {
        self.saving_trim || self.dialog_open || self.confirm_delete
    }

    pub(crate) fn register_hover_tooltip(
        &mut self,
        key: &'static str,
        anchor_x: f32,
        anchor_y: f32,
        label: &'static str,
        placement: TooltipPlacement,
    ) {
        self.frame_tip_candidate = Some(HoverTooltip {
            key,
            anchor_x,
            anchor_y,
            label,
            placement,
        });
    }

    pub(crate) fn clear_hover_keys(&mut self, keys: &[&'static str]) {
        for &k in keys {
            if let Some(v) = self.hover_anims.get_mut(k) {
                *v = 0.0;
            }
        }
    }

    pub(crate) fn clear_bottom_hovers(&mut self) {
        self.clear_hover_keys(&[
            "timeline_bar",
            "trim_start_h",
            "trim_end_h",
            "trim_head_h",
            "btn_volume",
            "volume_slider",
            "btn_back_10",
            "btn_play_pause",
            "btn_fwd_10",
            "btn_trim",
            "btn_delete",
            "btn_fullscreen",
            "btn_save_trim",
            "btn_cancel_trim",
            "nav_prev_video",
            "nav_next_video",
        ]);
    }

    fn sync_win11_window_state(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            if let Some(hwnd) = self.win_hwnd {
                let (is_max, winit_fs) = ctx.input(|i| {
                    (
                        i.viewport().maximized.unwrap_or(false),
                        i.viewport().fullscreen.unwrap_or(false),
                    )
                });
                crate::win32::sync_flags(
                    hwnd,
                    self.is_fullscreen,
                    winit_fs,
                    self.is_input_locked(),
                );
                let should_round = !self.is_fullscreen && !is_max;
                if self.win_corners_rounded != Some(should_round) {
                    crate::win32::apply_win11_corner_rounding(hwnd, should_round);
                    self.win_corners_rounded = Some(should_round);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    fn sync_sleep_prevention(&mut self, playing: bool) {
        if playing != self.sleep_prevented {
            crate::win32::set_prevent_sleep(playing);
            self.sleep_prevented = playing;
        }
    }

    /// Flushes debounced config changes unconditionally (including while fullscreen/minimized)
    /// so keyboard volume edits never cause an idle repaint spin loop.
    fn flush_dirty_config(&mut self, now: Instant) {
        if let Some(since) = self.window_state_dirty_since {
            if now.duration_since(since) >= WINDOW_SAVE_DEBOUNCE {
                self.config.save();
                self.window_state_dirty_since = None;
            }
        }
    }

    /// Tracks window position, size, physical Win32 rect, and maximized state.
    fn track_window_geometry(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if now < self.window_geometry_ready_at
            || self.is_fullscreen
            || self.pending_enter_fs.is_some()
            || self.pending_restore_max.is_some()
        {
            return;
        }

        let vp = ctx.input(|i| i.viewport().clone());
        if vp.minimized.unwrap_or(false) {
            return;
        }

        let mut changed = false;
        let is_max = vp.maximized.unwrap_or(false);
        if is_max != self.config.window_maximized {
            self.config.window_maximized = is_max;
            changed = true;
        }

        if !is_max {
            #[cfg(windows)]
            if let Some(hwnd) = self.win_hwnd {
                if let Some(phys) = crate::win32::get_normal_physical_rect(hwnd) {
                    if self.config.window_phys_rect != Some(phys) {
                        self.config.window_phys_rect = Some(phys);
                        changed = true;
                    }
                }
            }

            if let Some(inner) = vp.inner_rect {
                let w = inner.width();
                let h = inner.height();
                if w >= MIN_WINDOW_W && h >= MIN_WINDOW_H {
                    let w_diff = self
                        .config
                        .window_w
                        .map(|v| (v - w).abs() >= 1.0)
                        .unwrap_or(true);
                    let h_diff = self
                        .config
                        .window_h
                        .map(|v| (v - h).abs() >= 1.0)
                        .unwrap_or(true);
                    if w_diff || h_diff {
                        self.config.window_w = Some(w.round());
                        self.config.window_h = Some(h.round());
                        changed = true;
                    }
                }
            }
            if let Some(outer) = vp.outer_rect {
                let x = outer.min.x;
                let y = outer.min.y;
                if x.is_finite() && y.is_finite() {
                    let x_diff = self
                        .config
                        .window_x
                        .map(|v| (v - x).abs() >= 1.0)
                        .unwrap_or(true);
                    let y_diff = self
                        .config
                        .window_y
                        .map(|v| (v - y).abs() >= 1.0)
                        .unwrap_or(true);
                    if x_diff || y_diff {
                        self.config.window_x = Some(x.round());
                        self.config.window_y = Some(y.round());
                        changed = true;
                    }
                }
            }
        }

        if changed {
            self.window_state_dirty_since = Some(now);
        }
    }

    pub(crate) fn has_prev_video(&self) -> bool {
        self.folder_index.map(|i| i > 0).unwrap_or(false)
    }

    pub(crate) fn has_next_video(&self) -> bool {
        self.folder_index
            .map(|i| i + 1 < self.folder_videos.len())
            .unwrap_or(false)
    }

    pub(crate) fn refresh_sibling_videos(&mut self) {
        if let Some(cur) = self.current_file.as_deref() {
            let (siblings, idx) = list_sibling_videos(cur);
            self.folder_videos = siblings;
            self.folder_index = idx;
        }
    }

    pub(crate) fn navigate_sibling(&mut self, delta: isize, ctx: &egui::Context) {
        if self.trim_mode || self.is_input_locked() {
            return;
        }
        let Some(cur) = self.current_file.clone() else {
            return;
        };
        let (siblings, idx) = list_sibling_videos(&cur);
        self.folder_videos = siblings;
        self.folder_index = idx;

        let Some(cur_idx) = self.folder_index else {
            return;
        };
        let Some(target_idx) = cur_idx.checked_add_signed(delta) else {
            return;
        };
        if let Some(target_path) = self.folder_videos.get(target_idx).cloned() {
            self.open_file(target_path, ctx);
        }
    }

    pub(crate) fn anim(&mut self, key: &'static str, target_on: bool, speed: f32) -> f32 {
        let target = if target_on { 1.0 } else { 0.0 };
        let val = self.hover_anims.entry(key).or_insert(target);
        if step_progress(val, target, speed * 0.45, self.last_dt) {
            self.anim_active = true;
        }
        *val
    }

    fn open_file(&mut self, raw_path: PathBuf, ctx: &egui::Context) {
        self.open_file_internal(raw_path, ctx, None);
    }

    fn open_file_paused_at(&mut self, raw_path: PathBuf, ctx: &egui::Context, pos: f64) {
        self.open_file_internal(raw_path, ctx, Some(pos));
    }

    fn open_file_internal(
        &mut self,
        raw_path: PathBuf,
        ctx: &egui::Context,
        paused_at_pos: Option<f64>,
    ) {
        let s = tr();
        // Resolve relative CLI paths (e.g. `konus.exe clip.mp4`) so `parent()` is always valid.
        let path = if raw_path.is_relative() {
            std::env::current_dir()
                .map(|cwd| cwd.join(&raw_path))
                .unwrap_or(raw_path)
        } else {
            raw_path
        };

        if !path.is_file() {
            self.show_toast(format!("{}: {}", s.err_file_not_found, path.display()), true);
            return;
        }

        if let Some(player) = self.player.as_mut() {
            let open_res = match paused_at_pos {
                Some(pos) => player.open_file_paused_at(&path, pos),
                None => player.open_file(&path),
            };
            match open_res {
                Ok(()) => {
                    let title = display_title_without_ext(&path);
                    ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
                    self.display_title = title;
                    let (siblings, idx) = list_sibling_videos(&path);
                    self.folder_videos = siblings;
                    self.folder_index = idx;
                    self.current_file = Some(path.clone());
                    self.trim_mode = false;
                    self.trim_drag = TrimDragTarget::None;
                    self.confirm_delete = false;
                    self.delete_was_playing = false;
                    self.scrub_was_playing = false;
                    self.scrub_preview_pos = None;
                    self.last_scrub_seek_target = -1.0;
                    self.ui_manually_hidden = false;
                    self.manual_hide_mouse_pos = None;
                    self.pending_single_click = None;
                    let now = Instant::now();
                    self.last_mouse_move = now;
                    self.last_title_activity = now;
                    self.title_tween.set_immediate(0.0);
                    self.title_layer_alpha = 0.0;
                    self.prev_paused = paused_at_pos.is_some();

                    // Cancel any active trim cleanly before exiting if source file is deleted.
                    let trim_cancel = Arc::clone(&self.trim_cancel);
                    self.watcher = Some(FileDeletionWatcher::start(
                        path,
                        Duration::from_millis(120),
                        move || {
                            trim_cancel.store(true, Ordering::Release);
                            std::process::exit(0);
                        },
                    ));
                }
                Err(err) => {
                    self.show_toast(format!("{}: {err}", s.err_open_failed), true);
                }
            }
        }
    }

    pub(crate) fn show_toast(&mut self, message: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            message: message.into(),
            is_error,
            created_at: Instant::now(),
        });
    }

    pub(crate) fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.pending_single_click = None;
        if !self.is_fullscreen {
            let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            self.is_fullscreen = true;
            self.top_slide_tween.set_immediate(0.0);
            self.pending_restore_max = None;

            if is_max {
                self.was_maximized_before_fs = true;
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                self.pending_enter_fs = Some(WindowTransition::new(
                    false,
                    Duration::from_millis(30),
                    Duration::from_millis(450),
                ));
            } else {
                self.was_maximized_before_fs = false;
                self.pending_enter_fs = None;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            }
            self.config.window_fullscreen = true;
            self.config.window_maximized = self.was_maximized_before_fs;
        } else {
            self.is_fullscreen = false;
            self.top_slide_tween.set_immediate(1.0);
            self.pending_enter_fs = None;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            let restore_max = self.was_maximized_before_fs;
            if restore_max {
                self.was_maximized_before_fs = false;
                self.pending_restore_max = Some(WindowTransition::new(
                    false,
                    Duration::from_millis(30),
                    Duration::from_millis(450),
                ));
            }
            self.config.window_fullscreen = false;
            self.config.window_maximized = restore_max;
        }
        // Immediately sync Win32 `SUBCLASS.is_fullscreen` before winit processes `ViewportCommand`.
        self.sync_win11_window_state(ctx);
        self.window_state_dirty_since = None;
        self.config.save();
        self.ui_manually_hidden = false;
        self.manual_hide_mouse_pos = None;
        self.last_mouse_move = Instant::now();
    }

    fn process_pending_window_transitions(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let (is_max, is_fs) = ctx.input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().fullscreen.unwrap_or(false),
            )
        });

        if let Some(mut tr) = self.pending_enter_fs {
            if is_fs || now >= tr.deadline {
                if !is_fs {
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
                }
                self.pending_enter_fs = None;
            } else if tr.skip_first_frame {
                tr.skip_first_frame = false;
                tr.next_retry_at = now + Duration::from_millis(16);
                self.pending_enter_fs = Some(tr);
                ctx.request_repaint_after(Duration::from_millis(16));
            } else {
                if now >= tr.next_retry_at && !is_max {
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
                    tr.next_retry_at = now + Duration::from_millis(35);
                }
                self.pending_enter_fs = Some(tr);
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }

        if let Some(mut tr) = self.pending_restore_max {
            if is_max || now >= tr.deadline {
                if !is_max {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
                }
                self.pending_restore_max = None;
            } else if tr.skip_first_frame {
                tr.skip_first_frame = false;
                tr.next_retry_at = now + Duration::from_millis(16);
                self.pending_restore_max = Some(tr);
                ctx.request_repaint_after(Duration::from_millis(16));
            } else {
                if now >= tr.next_retry_at && !is_fs {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
                    tr.next_retry_at = now + Duration::from_millis(35);
                }
                self.pending_restore_max = Some(tr);
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }

        // Reconcile if the OS/window manager exited fullscreen externally.
        if self.is_fullscreen
            && self.pending_enter_fs.is_none()
            && now >= self.window_geometry_ready_at
            && !is_fs
        {
            self.is_fullscreen = false;
            self.top_slide_tween.set_immediate(1.0);
            self.config.window_fullscreen = false;
            self.window_state_dirty_since = Some(now);
            self.sync_win11_window_state(ctx);
        }
    }

    pub(crate) fn enter_trim_mode(&mut self) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        if self.current_file.is_none() || player.state.duration <= 0.05 {
            return;
        }
        player.set_paused(true);
        self.trim_mode = true;
        self.trim_start = 0.0;
        self.trim_end = player.state.duration;
        self.trim_drag = TrimDragTarget::None;
        self.scrub_was_playing = false;
        self.scrub_preview_pos = None;
        self.last_scrub_seek_target = -1.0;
        self.pending_single_click = None;
        let clamped = player.state.position.clamp(self.trim_start, self.trim_end);
        if (clamped - player.state.position).abs() > 0.02 {
            player.seek_abs(clamped);
        }
        self.last_mouse_move = Instant::now();
    }

    pub(crate) fn cancel_trim_mode(&mut self) {
        if self.is_input_locked() {
            return;
        }
        self.trim_mode = false;
        self.trim_drag = TrimDragTarget::None;
        self.scrub_preview_pos = None;
        self.last_mouse_move = Instant::now();
    }

    pub(crate) fn seek_clamped(&mut self, target_sec: f64) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let clamped = if self.trim_mode {
            target_sec.clamp(self.trim_start, self.trim_end)
        } else if player.state.duration > 0.0 {
            target_sec.clamp(0.0, player.state.duration)
        } else {
            target_sec.max(0.0)
        };
        player.seek_abs(clamped);
    }

    pub(crate) fn scrub_seek_throttled(&mut self, target_sec: f64) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let clamped = if player.state.duration > 0.0 {
            target_sec.clamp(0.0, player.state.duration)
        } else {
            target_sec.max(0.0)
        };
        let delta_ok = self.last_scrub_seek_target < 0.0
            || (clamped - self.last_scrub_seek_target).abs() >= SCRUB_MIN_DELTA_SEC;
        let time_ok = self.last_scrub_seek_time.elapsed() >= SCRUB_SEEK_INTERVAL;
        if delta_ok && time_ok {
            player.seek_fast_scrub(clamped);
            self.last_scrub_seek_time = Instant::now();
            self.last_scrub_seek_target = clamped;
        }
    }

    pub(crate) fn seek_rel_clamped(&mut self, delta_sec: f64) {
        let cur = self
            .player
            .as_ref()
            .map(|p| p.state.position)
            .unwrap_or(0.0);
        self.seek_clamped(cur + delta_sec);
    }

    pub(crate) fn toggle_pause_clamped(&mut self) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        if self.trim_mode {
            if player.state.paused && player.state.position >= self.trim_end - 0.04 {
                player.seek_abs(self.trim_start);
                player.set_paused(false);
                return;
            }
            if player.state.eof_reached {
                player.seek_abs(self.trim_start);
                player.set_paused(false);
                return;
            }
            player.set_paused(!player.state.paused);
        } else {
            player.toggle_pause();
        }
    }

    pub(crate) fn toggle_mute_and_sync(&mut self) {
        if let Some(p) = self.player.as_mut() {
            p.toggle_mute();
            if (self.config.volume - p.state.volume).abs() >= 0.5 {
                self.config.volume = p.state.volume;
                self.window_state_dirty_since = Some(Instant::now());
            }
        }
    }

    fn adjust_volume_by(&mut self, delta: f64) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let base = if player.state.muted {
            0.0
        } else {
            player.state.volume
        };
        let next = (base + delta).clamp(0.0, 100.0).round();
        player.set_volume(next);
        self.config.volume = next;
        let now = Instant::now();
        self.window_state_dirty_since = Some(now);
        self.volume_tip_until = Some(now + Duration::from_millis(1100));
        self.ui_manually_hidden = false;
        self.manual_hide_mouse_pos = None;
        self.last_mouse_move = now;
    }

    fn step_frame_clamped(&mut self, forward: bool) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        if self.trim_mode {
            if !forward && player.state.position <= self.trim_start + 0.01 {
                return;
            }
            if forward && player.state.position >= self.trim_end - 0.01 {
                return;
            }
        }
        player.frame_step(forward);
        self.ui_manually_hidden = false;
        self.manual_hide_mouse_pos = None;
        self.last_mouse_move = Instant::now();
    }

    /// Enforces trim boundaries without fighting active keyframe handle scrubbing or
    /// causing infinite re-seeks on 24/25/30 fps frame-PTS rounding.
    fn enforce_trim_bounds(&mut self) {
        if !self.trim_mode || self.trim_drag != TrimDragTarget::None {
            return;
        }
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let now = Instant::now();
        // Tolerance of 85ms (~2 frames at 24fps) prevents endless re-seek loops when a video's
        // nearest frame PTS differs slightly from the floating-point boundary.
        let tol = 0.085;
        if !player.state.paused {
            if player.state.position >= self.trim_end {
                player.set_paused(true);
                player.seek_abs(self.trim_end);
                self.last_trim_clamp_at = now;
            } else if player.state.position < self.trim_start - tol
                && now.duration_since(self.last_trim_clamp_at) >= Duration::from_millis(300)
            {
                player.seek_abs(self.trim_start);
                self.last_trim_clamp_at = now;
            }
        } else if now.duration_since(self.last_trim_clamp_at) >= Duration::from_millis(500) {
            if player.state.position < self.trim_start - tol {
                player.seek_abs(self.trim_start);
                self.last_trim_clamp_at = now;
            } else if player.state.position > self.trim_end + tol {
                player.seek_abs(self.trim_end);
                self.last_trim_clamp_at = now;
            }
        }
    }

    /// Temporarily leaves fullscreen before spawning a native Windows file dialog so the
    /// dialog is never trapped behind a DWM-promoted fullscreen OpenGL window.
    fn leave_fullscreen_for_dialog(&mut self, ctx: &egui::Context) {
        if self.is_fullscreen {
            self.restore_fs_after_dialog = true;
            self.is_fullscreen = false;
            self.pending_enter_fs = None;
            self.top_slide_tween.set_immediate(1.0);
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            self.sync_win11_window_state(ctx);
        } else {
            self.restore_fs_after_dialog = false;
        }
    }

    fn restore_fullscreen_after_dialog(&mut self, ctx: &egui::Context) {
        if self.restore_fs_after_dialog {
            self.restore_fs_after_dialog = false;
            if !self.is_fullscreen {
                self.toggle_fullscreen(ctx);
            }
        }
    }

    /// Opens the system Open File dialog on a background thread so the player window stays responsive.
    pub(crate) fn open_file_dialog_async(&mut self, ctx: &egui::Context) {
        if self.is_input_locked() {
            return;
        }
        self.leave_fullscreen_for_dialog(ctx);

        let s = tr();
        let filter_videos = s.filter_videos;
        let filter_all = s.filter_all_files;
        let (tx, rx) = mpsc::channel();
        let ctx_clone = ctx.clone();

        let spawned = thread::Builder::new()
            .name("open-dialog".into())
            .spawn(move || {
                let picked = rfd::FileDialog::new()
                    .add_filter(filter_videos, VIDEO_EXTENSIONS)
                    .add_filter(filter_all, &["*"])
                    .pick_file();
                let _ = tx.send(DialogResult::OpenFile(picked));
                ctx_clone.request_repaint();
            });

        match spawned {
            Ok(_) => {
                self.dialog_open = true;
                self.dialog_rx = Some(rx);
            }
            Err(e) => {
                self.restore_fullscreen_after_dialog(ctx);
                self.show_toast(format!("{}: {e}", s.err_open_failed), true);
            }
        }
    }

    /// Opens the system Save As dialog on a background thread so the player window never freezes.
    pub(crate) fn save_trim_dialog_async(&mut self, ctx: &egui::Context) {
        if self.is_input_locked() {
            return;
        }
        let Some(source_path) = self.current_file.clone() else {
            return;
        };
        if let Some(player) = self.player.as_mut() {
            player.set_paused(true);
        }
        self.leave_fullscreen_for_dialog(ctx);

        let default_name = default_trim_filename(&source_path);
        let initial_dir = self.config.preferred_trim_dir(&source_path);
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty())
            .map(str::to_owned);
        let filter_all = tr().filter_all_files;
        let start = self.trim_start;
        let end = self.trim_end;

        let (tx, rx) = mpsc::channel();
        let ctx_clone = ctx.clone();

        let spawned = thread::Builder::new()
            .name("save-dialog".into())
            .spawn(move || {
                let mut dialog = rfd::FileDialog::new().set_file_name(&default_name);
                if let Some(dir) = initial_dir {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(ref ext_str) = ext {
                    dialog = dialog
                        .add_filter(ext_str.to_ascii_uppercase(), &[ext_str.as_str()])
                        .add_filter(filter_all, &["*"]);
                }
                let output = dialog.save_file();
                let _ = tx.send(DialogResult::SaveTrim {
                    source: source_path,
                    start,
                    end,
                    output,
                });
                ctx_clone.request_repaint();
            });

        match spawned {
            Ok(_) => {
                self.dialog_open = true;
                self.dialog_rx = Some(rx);
            }
            Err(e) => {
                self.restore_fullscreen_after_dialog(ctx);
                self.show_toast(format!("{}: {e}", tr().err_save_failed), true);
            }
        }
    }

    fn poll_file_dialog(&mut self, ctx: &egui::Context) {
        let mut received: Option<Option<DialogResult>> = None;
        if let Some(rx) = &self.dialog_rx {
            match rx.try_recv() {
                Ok(val) => received = Some(Some(val)),
                Err(TryRecvError::Disconnected) => received = Some(None),
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some(maybe_result) = received else {
            return;
        };
        self.dialog_open = false;
        self.dialog_rx = None;
        self.last_mouse_move = Instant::now();
        self.restore_fullscreen_after_dialog(ctx);

        let Some(result) = maybe_result else {
            return;
        };

        match result {
            DialogResult::OpenFile(Some(path)) => {
                self.open_file(path, ctx);
            }
            DialogResult::OpenFile(None) => {}
            DialogResult::SaveTrim {
                source,
                start,
                end,
                output: Some(raw_output),
            } => {
                self.start_trim_worker(source, raw_output, start, end, ctx);
            }
            DialogResult::SaveTrim { output: None, .. } => {}
        }
    }

    fn start_trim_worker(
        &mut self,
        source_path: PathBuf,
        raw_output: PathBuf,
        start: f64,
        end: f64,
        ctx: &egui::Context,
    ) {
        let output_path = ensure_output_extension(&source_path, raw_output);
        if paths_refer_to_same_file(&source_path, &output_path) {
            self.show_toast(tr().err_cannot_overwrite_source, true);
            return;
        }

        if let Some(player) = self.player.as_mut() {
            player.set_paused(true);
        }

        self.config.remember_trim_dir(&output_path);

        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let progress_worker = Arc::clone(&progress);
        let cancel_worker = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let ctx_clone = ctx.clone();

        let spawned = thread::Builder::new()
            .name("trim-worker".into())
            .spawn(move || {
                let outcome = run_lossless_trim_cancellable(
                    &source_path,
                    &output_path,
                    start,
                    end,
                    progress_worker,
                    cancel_worker,
                );
                let _ = tx.send(outcome);
                ctx_clone.request_repaint();
            });

        match spawned {
            Ok(handle) => {
                self.trim_progress = progress;
                self.trim_display_pct = 0.0;
                self.trim_last_completed_ok = false;
                self.trim_cancel = cancel;
                self.saving_trim = true;
                self.saving_started_at = Instant::now();
                self.trim_rx = Some(rx);
                self.trim_worker_handle = Some(handle);
            }
            Err(e) => {
                self.show_toast(format!("{}: {e}", tr().err_ffmpeg_spawn), true);
            }
        }
    }

    pub(crate) fn cancel_saving_trim(&mut self) {
        if self.saving_trim {
            self.trim_cancel.store(true, Ordering::Release);
        }
    }

    fn poll_trim_result(&mut self) {
        let mut done: Option<TrimOutcome> = None;
        if let Some(rx) = &self.trim_rx {
            match rx.try_recv() {
                Ok(res) => done = Some(res),
                Err(TryRecvError::Disconnected) => {
                    done = Some(TrimOutcome::Error(tr().err_save_failed.into()));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(outcome) = done {
            let s = tr();
            self.saving_trim = false;
            self.trim_rx = None;
            if let Some(h) = self.trim_worker_handle.take() {
                let _ = h.join();
            }
            match outcome {
                TrimOutcome::Success(out_path) => {
                    self.trim_last_completed_ok = true;
                    let name = out_path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| out_path.display().to_string());
                    self.trim_mode = false;
                    self.trim_drag = TrimDragTarget::None;
                    if let Some(cur) = self.current_file.as_deref() {
                        if cur.parent() == out_path.parent() {
                            self.refresh_sibling_videos();
                        }
                    }
                    self.show_toast(format!("{}: {name}", s.toast_saved_prefix), false);
                }
                TrimOutcome::Cancelled => {
                    self.trim_last_completed_ok = false;
                    self.show_toast(s.toast_trim_cancelled, false);
                }
                TrimOutcome::Error(err) => {
                    self.trim_last_completed_ok = false;
                    self.show_toast(err, true);
                }
            }
            self.last_mouse_move = Instant::now();
        }
    }

    /// Opens the mandatory Recycle Bin confirmation modal for the currently open video.
    pub(crate) fn request_delete_confirmation(&mut self) {
        if self.current_file.is_none() || self.trim_mode || self.is_input_locked() {
            return;
        }
        self.pending_single_click = None;
        self.delete_confirm_filename = self
            .current_file
            .as_deref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.display_title.clone());
        self.delete_was_playing = self
            .player
            .as_ref()
            .map(|p| !p.state.paused && !p.state.eof_reached)
            .unwrap_or(false);
        if let Some(player) = self.player.as_mut() {
            player.set_paused(true);
        }
        self.confirm_delete = true;
        self.ui_manually_hidden = false;
        self.manual_hide_mouse_pos = None;
        self.last_mouse_move = Instant::now();
    }

    pub(crate) fn cancel_delete_confirmation(&mut self) {
        if !self.confirm_delete {
            return;
        }
        self.confirm_delete = false;
        if self.delete_was_playing {
            if let Some(player) = self.player.as_mut() {
                player.set_paused(false);
            }
        }
        self.delete_was_playing = false;
        self.last_mouse_move = Instant::now();
    }

    /// Moves the currently open video strictly to the OS Recycle Bin (never permanent delete),
    /// then opens the next sibling video in the folder or returns to the empty state.
    pub(crate) fn confirm_delete_current_file(&mut self, ctx: &egui::Context) {
        self.confirm_delete = false;
        self.delete_was_playing = false;
        let Some(path) = self.current_file.clone() else {
            return;
        };
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.display_title.clone());
        let prev_pos = self
            .player
            .as_ref()
            .map(|p| p.state.position)
            .unwrap_or(0.0);

        // Snapshot sibling list BEFORE moving to Recycle Bin so we pick the next (or previous) video.
        let (siblings, cur_idx) = list_sibling_videos(&path);
        let next_target = cur_idx.and_then(|idx| {
            siblings
                .get(idx + 1)
                .or_else(|| idx.checked_sub(1).and_then(|prev| siblings.get(prev)))
                .cloned()
        });

        // Stop watcher first so our own delete never triggers auto-exit, and close mpv's file handle.
        self.watcher = None;
        if let Some(player) = self.player.as_mut() {
            player.stop();
        }

        match crate::win32::move_to_recycle_bin(&path) {
            Ok(()) => {
                if let Some(next_path) = next_target {
                    self.open_file(next_path, ctx);
                } else {
                    self.current_file = None;
                    self.display_title.clear();
                    self.folder_videos.clear();
                    self.folder_index = None;
                    self.trim_mode = false;
                    self.trim_drag = TrimDragTarget::None;
                    self.scrub_preview_pos = None;
                    self.ui_manually_hidden = false;
                    self.manual_hide_mouse_pos = None;
                    ctx.send_viewport_cmd(ViewportCommand::Title("Konus".to_owned()));
                }
                self.show_toast(format!("{}: {file_name}", tr().toast_deleted_prefix), false);
            }
            Err(err) => {
                // Recycle Bin refused or failed — keep file intact and restore paused frame.
                self.open_file_paused_at(path, ctx, prev_pos);
                self.show_toast(err, true);
            }
        }
        self.last_mouse_move = Instant::now();
    }

    fn handle_media_keys(&mut self, ctx: &egui::Context) {
        let events = crate::win32::take_media_events();
        if events.is_empty() || self.is_input_locked() || self.current_file.is_none() {
            return;
        }
        for ev in events {
            match ev {
                MediaKeyEvent::PlayPause => self.toggle_pause_clamped(),
                MediaKeyEvent::Play => {
                    if let Some(p) = self.player.as_mut() {
                        if p.state.paused {
                            self.toggle_pause_clamped();
                        }
                    }
                }
                MediaKeyEvent::Pause => {
                    if let Some(p) = self.player.as_mut() {
                        p.set_paused(true);
                    }
                }
                MediaKeyEvent::NextTrack => self.navigate_sibling(1, ctx),
                MediaKeyEvent::PrevTrack => self.navigate_sibling(-1, ctx),
            }
        }
    }

    fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        if self.dialog_open {
            return;
        }

        let (
            space,
            left,
            right,
            up,
            down,
            esc,
            enter,
            key_del,
            key_f,
            key_f11,
            alt_enter,
            key_m,
            step_back,
            step_fwd,
            page_up,
            page_down,
            alt_left,
            alt_right,
        ) = ctx.input(|i| {
            let no_mods = !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.command;
            let alt_only = i.modifiers.alt && !i.modifiers.ctrl && !i.modifiers.command;

            // Support `,`/`.` frame-stepping on BOTH Latin AND Cyrillic (RU/UK: `б`/`ю`) layouts.
            let mut text_back = false;
            let mut text_fwd = false;
            if no_mods {
                for ev in &i.events {
                    if let Event::Text(t) = ev {
                        match t.as_str() {
                            "," | "б" | "Б" => text_back = true,
                            "." | "ю" | "Ю" => text_fwd = true,
                            _ => {}
                        }
                    }
                }
            }

            (
                no_mods && i.key_pressed(Key::Space),
                no_mods && i.key_pressed(Key::ArrowLeft),
                no_mods && i.key_pressed(Key::ArrowRight),
                no_mods && i.key_pressed(Key::ArrowUp),
                no_mods && i.key_pressed(Key::ArrowDown),
                no_mods && i.key_pressed(Key::Escape),
                no_mods && i.key_pressed(Key::Enter),
                no_mods && i.key_pressed(Key::Delete),
                no_mods && i.key_pressed(Key::F),
                no_mods && i.key_pressed(Key::F11),
                alt_only && i.key_pressed(Key::Enter),
                no_mods && i.key_pressed(Key::M),
                (no_mods && i.key_pressed(Key::Comma)) || text_back,
                (no_mods && i.key_pressed(Key::Period)) || text_fwd,
                no_mods && i.key_pressed(Key::PageUp),
                no_mods && i.key_pressed(Key::PageDown),
                alt_only && i.key_pressed(Key::ArrowLeft),
                alt_only && i.key_pressed(Key::ArrowRight),
            )
        });

        if self.confirm_delete {
            if esc {
                self.cancel_delete_confirmation();
            } else if enter {
                self.confirm_delete_current_file(ctx);
            }
            return;
        }

        if self.saving_trim {
            if esc {
                self.cancel_saving_trim();
            }
            return;
        }

        if esc {
            if self.trim_mode {
                self.cancel_trim_mode();
            } else if self.is_fullscreen {
                self.toggle_fullscreen(ctx);
            }
        }

        if key_f || key_f11 || alt_enter {
            self.toggle_fullscreen(ctx);
        }

        if self.current_file.is_none() {
            return;
        }

        if key_del && !self.trim_mode {
            self.request_delete_confirmation();
            return;
        }
        if space {
            self.toggle_pause_clamped();
            self.ui_manually_hidden = false;
            self.manual_hide_mouse_pos = None;
            let now = Instant::now();
            self.last_mouse_move = now;
            self.last_title_activity = now;
        }
        if left {
            self.seek_rel_clamped(-5.0);
            self.ui_manually_hidden = false;
            self.manual_hide_mouse_pos = None;
            self.last_mouse_move = Instant::now();
        }
        if right {
            self.seek_rel_clamped(5.0);
            self.ui_manually_hidden = false;
            self.manual_hide_mouse_pos = None;
            self.last_mouse_move = Instant::now();
        }
        if up {
            self.adjust_volume_by(5.0);
        }
        if down {
            self.adjust_volume_by(-5.0);
        }
        if key_m {
            self.toggle_mute_and_sync();
            let now = Instant::now();
            self.volume_tip_until = Some(now + Duration::from_millis(1100));
            self.ui_manually_hidden = false;
            self.manual_hide_mouse_pos = None;
            self.last_mouse_move = now;
        }
        if step_back {
            self.step_frame_clamped(false);
        }
        if step_fwd {
            self.step_frame_clamped(true);
        }
        if (page_up || alt_left) && !self.trim_mode {
            self.navigate_sibling(-1, ctx);
        }
        if (page_down || alt_right) && !self.trim_mode {
            self.navigate_sibling(1, ctx);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) -> bool {
        if self.is_input_locked() {
            return false;
        }
        let (dropped, hovering) = ctx.input(|i| {
            (
                i.raw.dropped_files.clone(),
                !i.raw.hovered_files.is_empty(),
            )
        });

        if let Some(file) = dropped.into_iter().next() {
            if let Some(path) = file.path {
                self.open_file(path, ctx);
            }
        }
        hovering
    }

    #[cfg(not(windows))]
    fn handle_edge_resize(&self, ctx: &egui::Context, screen: Rect) {
        use crate::ui::TOP_BTN_W;
        use egui::ResizeDirection;

        if self.is_fullscreen || self.is_input_locked() {
            return;
        }
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if is_maximized {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };

        let top_controls_zone = Rect::from_min_max(
            Pos2::new(screen.right() - TOP_BTN_W * 3.0, screen.top()),
            Pos2::new(screen.right(), screen.top() + TOP_BTN_H),
        );
        if top_controls_zone.contains(pos) {
            return;
        }

        let edge = 5.0;
        let left = (pos.x - screen.left()).abs() < edge;
        let right = (pos.x - screen.right()).abs() < edge;
        let top = (pos.y - screen.top()).abs() < edge;
        let bottom = (pos.y - screen.bottom()).abs() < edge;

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        };

        if let Some(d) = dir {
            let icon = match d {
                ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
                ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
            };
            ctx.set_cursor_icon(icon);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }

    fn draw_video_layer(&self, painter: &Painter, rect: Rect) {
        painter.rect_filled(rect, 0.0, Color32::BLACK);

        if self.current_file.is_none() || self.init_error.is_some() {
            return;
        }
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let Some(bridge) = player.render_bridge() else {
            return;
        };

        let callback = egui::PaintCallback {
            rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, glow_painter| {
                    let gl = glow_painter.gl();
                    let vp = info.screen_size_px;
                    let w = vp[0] as i32;
                    let h = vp[1] as i32;
                    bridge.render_cached_and_blit(gl, w, h);
                },
            )),
        };
        painter.add(callback);
    }

    fn commit_single_click_toggle(&mut self, mouse_pos: Option<Pos2>) {
        if self.overlay_alpha > 0.15 || self.title_layer_alpha > 0.15 {
            self.ui_manually_hidden = true;
            self.manual_hide_mouse_pos = mouse_pos;
        } else {
            self.ui_manually_hidden = false;
            self.manual_hide_mouse_pos = None;
            let click_now = Instant::now();
            self.last_mouse_move = click_now;
            self.last_title_activity = click_now;
        }
    }
}

impl eframe::App for VideoPlayerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        self.last_dt = (now - self.last_frame_time).as_secs_f32().clamp(0.001, 0.08);
        self.last_frame_time = now;
        self.anim_active = false;
        self.frame_tip_candidate = None;
        self.instant_tooltip_drawn = false;

        // Track window focus & press-origin focus so clicking an inactive window to focus it
        // never toggles UI visibility, regardless of click hold duration.
        let (focused, primary_pressed) = ctx.input(|i| {
            (
                i.viewport().focused.unwrap_or(true),
                i.pointer.primary_pressed(),
            )
        });
        if primary_pressed {
            self.press_started_focused = self.was_focused && focused;
        }
        if focused && !self.was_focused {
            self.pending_single_click = None;
        }
        self.was_focused = focused;

        // Fire deferred single-click once double-click window elapses (eliminates UI flicker).
        let mut pending_click_remaining: Option<Duration> = None;
        if let Some((clicked_at, mouse_pos)) = self.pending_single_click {
            let elapsed = now.duration_since(clicked_at);
            if elapsed >= SINGLE_CLICK_DELAY {
                self.pending_single_click = None;
                if !self.trim_mode && !self.is_input_locked() {
                    self.commit_single_click_toggle(mouse_pos);
                }
            } else {
                pending_click_remaining = Some(SINGLE_CLICK_DELAY.saturating_sub(elapsed));
            }
        }

        // Window transitions, Win32 state, geometry tracking, and unconditional config flush.
        self.process_pending_window_transitions(ctx);
        self.sync_win11_window_state(ctx);
        self.track_window_geometry(ctx);
        self.flush_dirty_config(now);

        // Initialize mpv OpenGL render context lazily on first frame (guaranteed GL current).
        if !self.gl_initialized {
            self.gl_initialized = true;
            if let Some(player) = self.player.as_ref() {
                if let Err(err) = player.init_gl() {
                    self.init_error = Some(err);
                }
            }
        }

        // Poll mpv events, async file dialogs, background trim worker, and media keys.
        let mut pending_err = None;
        if let Some(player) = self.player.as_mut() {
            let _ = player.poll_events();
            pending_err = player.state.last_error.take();
        }
        if let Some(err) = pending_err {
            self.show_toast(err, true);
        }
        self.enforce_trim_bounds();
        self.poll_file_dialog(ctx);
        self.poll_trim_result();

        let hovering_file = self.handle_dropped_files(ctx);
        self.handle_media_keys(ctx);
        self.handle_hotkeys(ctx);

        let paused_or_eof_now = self
            .player
            .as_ref()
            .map(|p| p.state.paused || p.state.eof_reached)
            .unwrap_or(true);
        if paused_or_eof_now && !self.prev_paused {
            self.ui_manually_hidden = false;
            self.manual_hide_mouse_pos = None;
            self.last_mouse_move = now;
            self.last_title_activity = now;
        }
        self.prev_paused = paused_or_eof_now;

        let cur_mouse = ctx.input(|i| i.pointer.hover_pos());
        if cur_mouse != self.last_mouse_pos {
            if let Some(pos) = cur_mouse {
                if self.ui_manually_hidden {
                    let moved_enough = self
                        .manual_hide_mouse_pos
                        .map(|orig| pos.distance(orig) >= 5.0)
                        .unwrap_or(true);
                    if moved_enough {
                        self.ui_manually_hidden = false;
                        self.manual_hide_mouse_pos = None;
                        self.last_mouse_move = now;
                        self.last_title_activity = now;
                    }
                } else {
                    self.last_mouse_move = now;
                    self.last_title_activity = now;
                }
            }
            self.last_mouse_pos = cur_mouse;
        }

        let screen = ctx.screen_rect();
        let mut auto_hide_remaining: Option<Duration> = None;
        let mut title_hide_remaining: Option<Duration> = None;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                self.draw_video_layer(ui.painter(), screen);

                #[cfg(not(windows))]
                self.handle_edge_resize(ctx, screen);

                let mut hovering_bottom = false;
                let mut hovering_nav = false;
                if self.init_error.is_some() || self.current_file.is_none() {
                    self.draw_empty_state(ui, screen);
                } else {
                    let bottom_reserved = if self.overlay_alpha > 0.15 {
                        BOTTOM_CONTROLS_HIT_H
                    } else {
                        0.0
                    };
                    let top_reserved = TOP_BTN_H;
                    let video_hit = Rect::from_min_max(
                        Pos2::new(screen.left(), screen.top() + top_reserved),
                        Pos2::new(
                            screen.right(),
                            (screen.bottom() - bottom_reserved).max(screen.top() + top_reserved),
                        ),
                    );
                    let video_resp = if !self.is_input_locked() {
                        Some(ui.interact(
                            video_hit,
                            egui::Id::new("video_surface_click"),
                            Sense::click(),
                        ))
                    } else {
                        None
                    };

                    let (nav_hover, prev_rect, next_rect) =
                        self.draw_side_nav_arrows(ui, ctx, screen, self.overlay_alpha);
                    hovering_nav = nav_hover;

                    if let Some(resp) = video_resp {
                        let click_pos = resp.interact_pointer_pos();
                        let on_side_nav = click_pos
                            .map(|p| {
                                prev_rect.map(|r| r.contains(p)).unwrap_or(false)
                                    || next_rect.map(|r| r.contains(p)).unwrap_or(false)
                            })
                            .unwrap_or(false);

                        if !on_side_nav {
                            if resp.double_clicked() {
                                self.pending_single_click = None;
                                self.toggle_fullscreen(ctx);
                            } else if resp.clicked()
                                && !self.trim_mode
                                && self.press_started_focused
                            {
                                self.pending_single_click = Some((now, cur_mouse));
                                pending_click_remaining = Some(SINGLE_CLICK_DELAY);
                            }
                        }
                    }

                    hovering_bottom = self.draw_bottom_overlay(
                        ui,
                        ctx,
                        screen,
                        self.overlay_alpha,
                        self.title_layer_alpha,
                    );
                }

                // Top-right window controls (`─ □ ×`) with opaque `#202020` backdrop + fullscreen slide-down.
                self.draw_top_window_controls(ui, ctx, screen);

                if hovering_file {
                    self.draw_drag_drop_overlay(ui.painter(), screen);
                }

                // Two-layer continuous eased opacity animations (zero jump on reversal).
                let now = Instant::now();
                let paused_or_eof = self
                    .player
                    .as_ref()
                    .map(|p| p.state.paused || p.state.eof_reached)
                    .unwrap_or(true);
                let since_mouse = now.duration_since(self.last_mouse_move);
                let recent_mouse = since_mouse < AUTO_HIDE_DELAY;
                let sticky_controls = self.current_file.is_none()
                    || self.init_error.is_some()
                    || self.trim_mode
                    || self.is_input_locked()
                    || self.dragging_timeline
                    || self.dragging_volume
                    || hovering_bottom
                    || hovering_nav
                    || (paused_or_eof && !self.ui_manually_hidden);
                let keep_controls = sticky_controls || (!self.ui_manually_hidden && recent_mouse);
                if !sticky_controls && !self.ui_manually_hidden && recent_mouse {
                    auto_hide_remaining = Some(AUTO_HIDE_DELAY.saturating_sub(since_mouse));
                }

                let target_overlay = if keep_controls { 1.0 } else { 0.0 };
                if self
                    .overlay_tween
                    .update(target_overlay, 0.14, 0.28, self.last_dt)
                {
                    self.anim_active = true;
                }
                self.overlay_alpha = self.overlay_tween.value();

                let since_title = now.duration_since(self.last_title_activity);
                let title_recent = since_title < TITLE_AUTO_HIDE_DELAY;
                let keep_title = self.current_file.is_some()
                    && self.init_error.is_none()
                    && paused_or_eof
                    && !self.ui_manually_hidden
                    && !self.trim_mode
                    && !self.is_input_locked()
                    && title_recent;
                if keep_title {
                    title_hide_remaining = Some(TITLE_AUTO_HIDE_DELAY.saturating_sub(since_title));
                }

                let target_title = if keep_title { 1.0 } else { 0.0 };
                let title_fade_out = if !paused_or_eof { 0.12 } else { 0.26 };
                if self
                    .title_tween
                    .update(target_title, 0.16, title_fade_out, self.last_dt)
                {
                    self.anim_active = true;
                }
                self.title_layer_alpha = self.title_tween.value();

                // Hide cursor when the entire UI is hidden, window is focused, and pointer is over video.
                let pointer_in_window = cur_mouse.map(|p| screen.contains(p)).unwrap_or(false);
                let over_top_btns = cur_mouse
                    .map(|p| {
                        p.y <= screen.top() + TOP_BTN_H
                            && p.x >= screen.right() - crate::ui::TOP_BTN_W * 3.0
                    })
                    .unwrap_or(false);
                if self.current_file.is_some()
                    && self.init_error.is_none()
                    && !self.is_input_locked()
                    && !self.trim_mode
                    && focused
                    && pointer_in_window
                    && !over_top_btns
                    && self.overlay_alpha < 0.05
                    && self.title_layer_alpha < 0.05
                    && (!self.is_fullscreen || self.top_slide_tween.value() < 0.05)
                {
                    ctx.set_cursor_icon(CursorIcon::None);
                }
            });

        // Paint unified delayed Fluent tooltip for hovered buttons (suppressed if an instant tooltip is visible).
        let mut tooltip_wait_remaining: Option<Duration> = None;
        if let Some(tip) = self.frame_tip_candidate.take() {
            if !self.instant_tooltip_drawn {
                if self.active_tip_key != Some(tip.key) {
                    self.active_tip_key = Some(tip.key);
                    self.active_tip_since = now;
                }
                let hovered_for = now.duration_since(self.active_tip_since);
                if hovered_for >= TOOLTIP_HOVER_DELAY {
                    paint_fluent_tooltip(
                        ctx,
                        screen,
                        tip.anchor_x,
                        tip.anchor_y,
                        tip.label,
                        1.0,
                        tip.placement,
                    );
                } else {
                    tooltip_wait_remaining = Some(TOOLTIP_HOVER_DELAY.saturating_sub(hovered_for));
                }
            }
        } else {
            self.active_tip_key = None;
        }

        // Full-window modal saving progress overlay (with Cancel button) and delete confirmation modal.
        self.draw_saving_overlay(ctx, screen);
        self.draw_delete_confirm_overlay(ctx, screen);

        // Toast notifications float on top (zero-spin during static middle hold).
        let toast_painter = ctx.layer_painter(LayerId::new(
            Order::Tooltip,
            egui::Id::new("toast_overlay"),
        ));
        let toast_schedule = self.draw_toast(&toast_painter, screen);

        let playing = self
            .player
            .as_ref()
            .map(|p| !p.state.paused && !p.state.eof_reached && self.current_file.is_some())
            .unwrap_or(false);
        self.sync_sleep_prevention(playing);

        let window_save_remaining = self
            .window_state_dirty_since
            .map(|since| WINDOW_SAVE_DEBOUNCE.saturating_sub(since.elapsed()));

        let volume_tip_remaining = self.volume_tip_until.and_then(|until| {
            if now < until {
                Some(until.saturating_duration_since(now))
            } else {
                self.volume_tip_until = None;
                None
            }
        });

        let toast_animating = matches!(toast_schedule, ToastRepaint::Animating);
        let toast_hold = match toast_schedule {
            ToastRepaint::HoldFor(d) => Some(d),
            _ => None,
        };

        // Event-driven repaint scheduling: 0% idle CPU/GPU when paused & quiet.
        if self.anim_active || self.saving_trim || toast_animating {
            ctx.request_repaint();
        } else {
            let mut next_wake: Option<Duration> = None;
            for rem_opt in [
                pending_click_remaining,
                tooltip_wait_remaining,
                toast_hold,
                auto_hide_remaining,
                title_hide_remaining,
                window_save_remaining,
                volume_tip_remaining,
            ] {
                if let Some(rem) = rem_opt {
                    let d = rem.max(Duration::from_millis(16));
                    next_wake = Some(next_wake.map_or(d, |cur| cur.min(d)));
                }
            }
            if playing {
                let d = Duration::from_millis(250);
                next_wake = Some(next_wake.map_or(d, |cur| cur.min(d)));
            }
            if let Some(delay) = next_wake {
                ctx.request_repaint_after(delay);
            }
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        // Cancel and reap any active ffmpeg trim worker cleanly so no orphan process or temp file remains.
        if self.saving_trim {
            self.trim_cancel.store(true, Ordering::Release);
            if let Some(h) = self.trim_worker_handle.take() {
                let _ = h.join();
            }
        }
        self.sync_sleep_prevention(false);
        if self.window_state_dirty_since.take().is_some() {
            self.config.save();
        }
        // Destroy both cached FBO and `mpv_render_context` while OpenGL context is still current.
        if let (Some(gl), Some(player)) = (gl, self.player.as_ref()) {
            if let Some(bridge) = player.render_bridge() {
                bridge.destroy_gl(gl);
            }
        }
    }
}
