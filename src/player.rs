use crate::file_watch::open_unlocked;
use crate::i18n::tr;
use crate::mpv_ffi::*;
use glow::HasContext;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const OBS_TIME_POS: u64 = 1;
const OBS_DURATION: u64 = 2;
const OBS_PAUSE: u64 = 3;
const OBS_EOF_REACHED: u64 = 4;
const OBS_VOLUME: u64 = 5;
const OBS_MUTE: u64 = 6;
const OBS_VIDEO_ASPECT: u64 = 7;
const HOOK_PRELOADED: u64 = 100;

/// Minimum interval between full `mpv_render_context_render` reallocations during
/// continuous window edge-dragging. Intermediate frames use a sub-millisecond
/// aspect-preserving GPU blit from the cached FBO so resizing stays silky smooth.
const RESIZE_RENDER_THROTTLE: Duration = Duration::from_millis(35);

/// Registry mapping numeric `unlocked://<id>` tokens to real OS paths.
/// Only our Rust callbacks open the file (with `FILE_SHARE_DELETE` on Windows),
/// so `libmpv` never locks the video file path on disk.
struct StreamRegistry {
    next_id: AtomicU64,
    paths: Mutex<HashMap<u64, PathBuf>>,
}

impl StreamRegistry {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            paths: Mutex::new(HashMap::new()),
        }
    }

    fn register(&self, path: PathBuf) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut map = self.paths.lock().unwrap();
        map.insert(id, path);
        // Prune older entries beyond the most recent 4 files so long sessions stay tidy.
        let min_keep = id.saturating_sub(3);
        map.retain(|&k, _| k >= min_keep);
        id
    }

    fn get(&self, id: u64) -> Option<PathBuf> {
        self.paths.lock().unwrap().get(&id).cloned()
    }
}

struct UnlockedStream {
    reader: BufReader<File>,
    size: i64,
}

unsafe extern "C" fn stream_open_cb(
    user_data: *mut c_void,
    uri: *mut c_char,
    info: *mut mpv_stream_cb_info,
) -> c_int {
    if user_data.is_null() || uri.is_null() || info.is_null() {
        return MPV_ERROR_LOADING_FAILED;
    }

    let registry = &*(user_data as *const StreamRegistry);
    let uri_str = match CStr::from_ptr(uri).to_str() {
        Ok(s) => s,
        Err(_) => return MPV_ERROR_LOADING_FAILED,
    };

    let Some(id_str) = uri_str.strip_prefix("unlocked://") else {
        return MPV_ERROR_LOADING_FAILED;
    };
    let Ok(id) = id_str.parse::<u64>() else {
        return MPV_ERROR_LOADING_FAILED;
    };
    let Some(path) = registry.get(id) else {
        return MPV_ERROR_LOADING_FAILED;
    };

    let file = match open_unlocked(&path) {
        Ok(f) => f,
        Err(_) => return MPV_ERROR_LOADING_FAILED,
    };

    let size = file.metadata().map(|m| m.len() as i64).unwrap_or(-1);
    // 128 KB strikes a great balance between fast sequential reads and minimal
    // wasted read-ahead during rapid random seeks while scrubbing.
    let reader = BufReader::with_capacity(128 * 1024, file);
    let stream = Box::new(UnlockedStream { reader, size });

    (*info).cookie = Box::into_raw(stream) as *mut c_void;
    (*info).read_fn = Some(stream_read_cb);
    (*info).seek_fn = Some(stream_seek_cb);
    (*info).size_fn = Some(stream_size_cb);
    (*info).close_fn = Some(stream_close_cb);
    (*info).cancel_fn = None;

    MPV_ERROR_SUCCESS
}

unsafe extern "C" fn stream_read_cb(cookie: *mut c_void, buf: *mut c_char, nbytes: u64) -> i64 {
    if cookie.is_null() || buf.is_null() {
        return -1;
    }
    let stream = &mut *(cookie as *mut UnlockedStream);
    let len = nbytes.min(i64::MAX as u64) as usize;
    let slice = std::slice::from_raw_parts_mut(buf as *mut u8, len);
    match stream.reader.read(slice) {
        Ok(n) => n as i64,
        Err(_) => -1,
    }
}

unsafe extern "C" fn stream_seek_cb(cookie: *mut c_void, offset: i64) -> i64 {
    if cookie.is_null() || offset < 0 {
        return MPV_ERROR_GENERIC as i64;
    }
    let stream = &mut *(cookie as *mut UnlockedStream);
    match stream.reader.seek(SeekFrom::Start(offset as u64)) {
        Ok(pos) => pos as i64,
        Err(_) => MPV_ERROR_GENERIC as i64,
    }
}

unsafe extern "C" fn stream_size_cb(cookie: *mut c_void) -> i64 {
    if cookie.is_null() {
        return MPV_ERROR_UNSUPPORTED as i64;
    }
    let stream = &*(cookie as *const UnlockedStream);
    if stream.size >= 0 {
        stream.size
    } else {
        MPV_ERROR_UNSUPPORTED as i64
    }
}

unsafe extern "C" fn stream_close_cb(cookie: *mut c_void) {
    if !cookie.is_null() {
        drop(Box::from_raw(cookie as *mut UnlockedStream));
    }
}

/// Builds the mpv `lavfi-complex` filter graph that mixes ALL audio tracks
/// simultaneously at full level (no 1/N attenuation), normalized to 48kHz stereo
/// so mixed mono mic + stereo game audio tracks always play cleanly together.
pub fn build_amix_lavfi(audio_track_ids: &[i64]) -> Option<String> {
    if audio_track_ids.len() < 2 {
        return None;
    }

    let mut graph = String::new();
    for (i, id) in audio_track_ids.iter().enumerate() {
        graph.push_str(&format!(
            "[aid{id}]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];"
        ));
    }
    for i in 0..audio_track_ids.len() {
        graph.push_str(&format!("[a{i}]"));
    }
    graph.push_str(&format!(
        "amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.95:level=false[ao]",
        audio_track_ids.len()
    ));
    Some(graph)
}

#[derive(Debug, Clone)]
pub struct PlaybackState {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub eof_reached: bool,
    pub volume: f64,
    pub muted: bool,
    pub file_loaded: bool,
    pub audio_track_count: usize,
    pub last_error: Option<String>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            position: 0.0,
            duration: 0.0,
            paused: false,
            eof_reached: false,
            volume: 100.0,
            muted: false,
            file_loaded: false,
            audio_track_count: 0,
            last_error: None,
        }
    }
}

/// Lock-free wakeup bridge shared with `mpv_set_wakeup_callback` and
/// `mpv_render_context_set_update_callback`. Wakes `egui` immediately when a new
/// video frame or mpv event arrives, eliminating blind polling and idle GPU load.
struct WakeupTarget {
    needs_redraw: AtomicBool,
    needs_events: AtomicBool,
    egui_ctx: OnceLock<egui::Context>,
}

impl WakeupTarget {
    fn new() -> Self {
        Self {
            needs_redraw: AtomicBool::new(false),
            needs_events: AtomicBool::new(false),
            egui_ctx: OnceLock::new(),
        }
    }

    fn wake_ui(&self) {
        if let Some(ctx) = self.egui_ctx.get() {
            ctx.request_repaint();
        }
    }
}

unsafe extern "C" fn render_update_callback(cb_ctx: *mut c_void) {
    if cb_ctx.is_null() {
        return;
    }
    let target = &*(cb_ctx as *const WakeupTarget);
    target.needs_redraw.store(true, Ordering::Release);
    target.wake_ui();
}

unsafe extern "C" fn mpv_wakeup_callback(d: *mut c_void) {
    if d.is_null() {
        return;
    }
    let target = &*(d as *const WakeupTarget);
    target.needs_events.store(true, Ordering::Release);
    target.wake_ui();
}

struct GlProcLoader {
    #[cfg(windows)]
    opengl32: Option<libloading::Library>,
    #[cfg(not(windows))]
    gl_lib: Option<libloading::Library>,
    #[cfg(not(windows))]
    egl_lib: Option<libloading::Library>,
}

impl GlProcLoader {
    fn new() -> Self {
        #[cfg(windows)]
        {
            Self {
                opengl32: unsafe { libloading::Library::new("opengl32.dll").ok() },
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                gl_lib: unsafe { libloading::Library::new("libGL.so.1").ok() },
                egl_lib: unsafe { libloading::Library::new("libEGL.so.1").ok() },
            }
        }
    }

    unsafe fn get_proc_address(&self, name: *const c_char) -> *mut c_void {
        if name.is_null() {
            return ptr::null_mut();
        }

        #[cfg(windows)]
        {
            type WglGetProcAddress = unsafe extern "system" fn(*const c_char) -> *mut c_void;
            type GenericFn = unsafe extern "system" fn();
            if let Some(lib) = &self.opengl32 {
                if let Ok(wgl) = lib.get::<WglGetProcAddress>(b"wglGetProcAddress\0") {
                    let p = wgl(name);
                    let addr = p as usize;
                    if addr != 0 && addr != 1 && addr != 2 && addr != 3 && addr != usize::MAX {
                        return p;
                    }
                }
                let c_name = CStr::from_ptr(name).to_bytes_with_nul();
                if let Ok(sym) = lib.get::<GenericFn>(c_name) {
                    return *sym as *mut c_void;
                }
            }
            ptr::null_mut()
        }

        #[cfg(not(windows))]
        {
            type ProcFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
            if let Some(egl) = &self.egl_lib {
                type EglGetCurrentContext = unsafe extern "C" fn() -> *mut c_void;
                let has_egl = egl
                    .get::<EglGetCurrentContext>(b"eglGetCurrentContext\0")
                    .map(|f| !f().is_null())
                    .unwrap_or(false);
                if has_egl {
                    if let Ok(get_proc) = egl.get::<ProcFn>(b"eglGetProcAddress\0") {
                        let p = get_proc(name);
                        if !p.is_null() {
                            return p;
                        }
                    }
                }
            }
            if let Some(gl) = &self.gl_lib {
                if let Ok(get_proc) = gl.get::<ProcFn>(b"glXGetProcAddressARB\0") {
                    let p = get_proc(name);
                    if !p.is_null() {
                        return p;
                    }
                }
            }
            ptr::null_mut()
        }
    }
}

unsafe extern "C" fn mpv_get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let loader = &*(ctx as *const GlProcLoader);
    loader.get_proc_address(name)
}

/// Computes an aspect-preserving centered rectangle `(x0, y0, x1, y1)` inside `(dst_w, dst_h)`
/// for a video with display aspect ratio `src_aspect` (`width / height`).
pub fn compute_aspect_fit_rect_f(src_aspect: f32, dst_w: i32, dst_h: i32) -> (i32, i32, i32, i32) {
    if !src_aspect.is_finite() || src_aspect <= 0.01 || dst_w <= 0 || dst_h <= 0 {
        return (0, 0, dst_w.max(0), dst_h.max(0));
    }
    let dst_aspect = dst_w as f32 / dst_h as f32;
    let (bw, bh) = if dst_aspect > src_aspect {
        let h = dst_h;
        let w = ((dst_h as f32) * src_aspect).round().clamp(1.0, dst_w as f32) as i32;
        (w, h)
    } else {
        let w = dst_w;
        let h = ((dst_w as f32) / src_aspect).round().clamp(1.0, dst_h as f32) as i32;
        (w, h)
    };
    let x0 = (dst_w - bw) / 2;
    let y0 = (dst_h - bh) / 2;
    (x0, y0, x0 + bw, y0 + bh)
}

/// Computes an aspect-preserving centered destination rectangle `(x0, y0, x1, y1)`
/// inside `(dst_w, dst_h)` for a cached source frame of size `(src_w, src_h)`.
pub fn compute_aspect_fit_rect(src_w: i32, src_h: i32, dst_w: i32, dst_h: i32) -> (i32, i32, i32, i32) {
    if src_w <= 0 || src_h <= 0 {
        return (0, 0, dst_w.max(0), dst_h.max(0));
    }
    compute_aspect_fit_rect_f(src_w as f32 / src_h as f32, dst_w, dst_h)
}

struct FboCache {
    fbo: Option<glow::NativeFramebuffer>,
    tex: Option<glow::NativeTexture>,
    w: i32,
    h: i32,
    has_content: bool,
    fbo_supported: bool,
    last_resize_render: Instant,
}

impl FboCache {
    fn new() -> Self {
        Self {
            fbo: None,
            tex: None,
            w: 0,
            h: 0,
            has_content: false,
            fbo_supported: true,
            last_resize_render: Instant::now() - Duration::from_secs(10),
        }
    }

    unsafe fn destroy(&mut self, gl: &glow::Context) {
        if let Some(fbo) = self.fbo.take() {
            gl.delete_framebuffer(fbo);
        }
        if let Some(tex) = self.tex.take() {
            gl.delete_texture(tex);
        }
        self.w = 0;
        self.h = 0;
        self.has_content = false;
    }

    unsafe fn ensure_size(&mut self, gl: &glow::Context, w: i32, h: i32) -> Option<i32> {
        if !self.fbo_supported || w <= 0 || h <= 0 {
            return None;
        }
        if self.w == w && self.h == h {
            if let Some(fbo) = self.fbo {
                return Some(fbo.0.get() as i32);
            }
        }

        let tex = match self.tex {
            Some(t) => t,
            None => match gl.create_texture() {
                Ok(t) => {
                    self.tex = Some(t);
                    t
                }
                Err(_) => {
                    self.fbo_supported = false;
                    return None;
                }
            },
        };
        let fbo = match self.fbo {
            Some(f) => f,
            None => match gl.create_framebuffer() {
                Ok(f) => {
                    self.fbo = Some(f);
                    f
                }
                Err(_) => {
                    self.destroy(gl);
                    self.fbo_supported = false;
                    return None;
                }
            },
        };

        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(tex),
            0,
        );

        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_texture(glow::TEXTURE_2D, None);
        if status != glow::FRAMEBUFFER_COMPLETE {
            self.destroy(gl);
            self.fbo_supported = false;
            return None;
        }

        self.w = w;
        self.h = h;
        Some(fbo.0.get() as i32)
    }
}

/// Shared wrapper passed into egui's `PaintCallback` to invoke `mpv_render_context_render`
/// on the GL thread without holding the rest of the app state.
pub struct RenderBridge {
    lib: Arc<MpvLib>,
    /// Guarded by a Mutex so `destroy_gl` (called on the GL thread during `on_exit`) and
    /// `MpvPlayer::drop` guarantee `mpv_render_context_free` runs exactly once and strictly
    /// before `mpv_terminate_destroy`, even if a `PaintCallback` still holds an `Arc` clone.
    render_ctx: Mutex<*mut mpv_render_context>,
    wakeup: Arc<WakeupTarget>,
    cache_invalidated: AtomicBool,
    video_aspect_bits: AtomicU32,
    fbo_cache: Mutex<FboCache>,
    // Heap-stable Arc kept alive for the full lifetime of `render_ctx`.
    _gl_loader: Arc<GlProcLoader>,
}

// `mpv_render_context` and `FboCache` are only invoked from eframe's single GL paint thread.
unsafe impl Send for RenderBridge {}
unsafe impl Sync for RenderBridge {}

impl RenderBridge {
    pub fn invalidate_cache(&self) {
        self.cache_invalidated.store(true, Ordering::Release);
    }

    pub fn set_video_aspect(&self, aspect: f32) {
        let bits = if aspect.is_finite() && aspect > 0.01 {
            aspect.to_bits()
        } else {
            0
        };
        self.video_aspect_bits.store(bits, Ordering::Release);
    }

    fn video_aspect(&self) -> f32 {
        let bits = self.video_aspect_bits.load(Ordering::Acquire);
        if bits == 0 {
            0.0
        } else {
            f32::from_bits(bits)
        }
    }

    unsafe fn consume_mpv_frame_ready(&self, rctx: *mut mpv_render_context) -> bool {
        if rctx.is_null() {
            return false;
        }
        if self.wakeup.needs_redraw.swap(false, Ordering::AcqRel) {
            let flags = (self.lib.render_context_update)(rctx);
            return (flags & MPV_RENDER_UPDATE_FRAME) != 0;
        }
        false
    }

    unsafe fn render_to_fbo_nonblocking(
        &self,
        rctx: *mut mpv_render_context,
        fbo_id: i32,
        width: i32,
        height: i32,
    ) {
        if rctx.is_null() || width <= 0 || height <= 0 {
            return;
        }
        let mut fbo = mpv_opengl_fbo {
            fbo: fbo_id,
            w: width,
            h: height,
            internal_format: 0,
        };
        let mut flip_y: c_int = 1;
        // Disable blocking sleep in mpv_render_context_render so UI animations, scrubbing,
        // and window resizing never stall on the video PTS clock.
        let mut block_for_target_time: c_int = 0;
        let mut params = [
            mpv_render_param {
                type_: MPV_RENDER_PARAM_OPENGL_FBO,
                data: &mut fbo as *mut _ as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_FLIP_Y,
                data: &mut flip_y as *mut _ as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: &mut block_for_target_time as *mut _ as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        let _ = (self.lib.render_context_render)(rctx, params.as_mut_ptr());
    }

    /// Renders the video using an offscreen FBO cache:
    /// - Re-renders mpv only when a new video frame arrived OR window size settled.
    /// - During rapid window resizing and idle UI animations, blits the cached frame
    ///   in <0.1ms with exact post-rotation aspect-ratio preservation.
    /// - Restores all GL state required by `egui_glow`.
    pub fn render_cached_and_blit(&self, gl: &glow::Context, dst_w: i32, dst_h: i32) {
        if dst_w <= 0 || dst_h <= 0 {
            return;
        }
        let rctx_guard = match self.render_ctx.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let rctx = *rctx_guard;
        if rctx.is_null() {
            return;
        }

        let mpv_has_new_frame = unsafe { self.consume_mpv_frame_ready(rctx) };
        let invalidated = self.cache_invalidated.swap(false, Ordering::AcqRel);

        unsafe {
            let prev_fbo = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
            let prev_fb_obj =
                std::num::NonZeroU32::new(prev_fbo as u32).map(glow::NativeFramebuffer);
            let prev_srgb = gl.is_enabled(glow::FRAMEBUFFER_SRGB);

            let mut deferred_resize = false;
            let mut used_cache = false;

            if let Ok(mut cache) = self.fbo_cache.lock() {
                if invalidated {
                    cache.has_content = false;
                }

                let size_changed = cache.w != dst_w || cache.h != dst_h;
                let throttle_elapsed = cache.last_resize_render.elapsed() >= RESIZE_RENDER_THROTTLE;

                if cache.fbo_supported {
                    let need_realloc = !cache.has_content || (size_changed && throttle_elapsed);
                    let target_w = if need_realloc { dst_w } else { cache.w.max(1) };
                    let target_h = if need_realloc { dst_h } else { cache.h.max(1) };

                    if let Some(cache_fbo_id) = cache.ensure_size(gl, target_w, target_h) {
                        let should_render_mpv =
                            !cache.has_content || mpv_has_new_frame || need_realloc;

                        if should_render_mpv {
                            self.render_to_fbo_nonblocking(rctx, cache_fbo_id, cache.w, cache.h);
                            if mpv_has_new_frame {
                                (self.lib.render_context_report_swap)(rctx);
                            }
                            cache.has_content = true;
                            // Reset throttle timer ONLY when we actually reallocated the FBO,
                            // so >=30fps video frames never starve the final post-drag reallocation!
                            if need_realloc && size_changed {
                                cache.last_resize_render = Instant::now();
                            }
                        }

                        if cache.w != dst_w || cache.h != dst_h {
                            deferred_resize = true;
                        }

                        // Blit cached FBO into egui's destination framebuffer.
                        gl.color_mask(true, true, true, true);
                        gl.disable(glow::SCISSOR_TEST);
                        gl.disable(glow::STENCIL_TEST);
                        gl.disable(glow::FRAMEBUFFER_SRGB);
                        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, prev_fb_obj);

                        if cache.w == dst_w && cache.h == dst_h {
                            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, cache.fbo);
                            gl.blit_framebuffer(
                                0,
                                0,
                                cache.w,
                                cache.h,
                                0,
                                0,
                                dst_w,
                                dst_h,
                                glow::COLOR_BUFFER_BIT,
                                glow::NEAREST,
                            );
                        } else {
                            // Blit ONLY the actual video content sub-rectangle from the cached FBO
                            // into its exact aspect-fitted rect inside the new window size.
                            gl.clear_color(0.0, 0.0, 0.0, 1.0);
                            gl.clear(glow::COLOR_BUFFER_BIT);
                            let aspect = self.video_aspect();
                            let (sx0, sy0, sx1, sy1, dx0, dy0, dx1, dy1) = if aspect > 0.01 {
                                let (sx0, sy0, sx1, sy1) =
                                    compute_aspect_fit_rect_f(aspect, cache.w, cache.h);
                                let (dx0, dy0, dx1, dy1) =
                                    compute_aspect_fit_rect_f(aspect, dst_w, dst_h);
                                (sx0, sy0, sx1, sy1, dx0, dy0, dx1, dy1)
                            } else {
                                let (dx0, dy0, dx1, dy1) =
                                    compute_aspect_fit_rect(cache.w, cache.h, dst_w, dst_h);
                                (0, 0, cache.w, cache.h, dx0, dy0, dx1, dy1)
                            };
                            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, cache.fbo);
                            gl.blit_framebuffer(
                                sx0,
                                sy0,
                                sx1,
                                sy1,
                                dx0,
                                dy0,
                                dx1,
                                dy1,
                                glow::COLOR_BUFFER_BIT,
                                glow::LINEAR,
                            );
                        }

                        used_cache = true;
                    }
                }
            }

            if !used_cache {
                self.render_to_fbo_nonblocking(rctx, prev_fbo, dst_w, dst_h);
                if mpv_has_new_frame {
                    (self.lib.render_context_report_swap)(rctx);
                }
            }

            // Restore GL state cleanly so egui_glow overlays and font uploads stay uncorrupted.
            gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fb_obj);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, None);
            let gl_ver = gl.version();
            if gl_ver.major > 3
                || (gl_ver.major == 3 && gl_ver.minor >= 3)
                || gl.supported_extensions().contains("GL_ARB_sampler_objects")
            {
                gl.bind_sampler(0, None);
            }
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.pixel_store_i32(glow::UNPACK_SKIP_PIXELS, 0);
            gl.pixel_store_i32(glow::UNPACK_SKIP_ROWS, 0);
            gl.color_mask(true, true, true, true);
            gl.disable(glow::STENCIL_TEST);
            if prev_srgb {
                gl.enable(glow::FRAMEBUFFER_SRGB);
            } else {
                gl.disable(glow::FRAMEBUFFER_SRGB);
            }
            gl.viewport(0, 0, dst_w, dst_h);
            gl.scissor(0, 0, dst_w, dst_h);

            if deferred_resize {
                if let Some(ctx) = self.wakeup.egui_ctx.get() {
                    ctx.request_repaint_after(Duration::from_millis(40));
                }
            }
        }
    }

    /// Frees the mpv render context explicitly if still alive.
    pub fn free_render_context(&self) {
        if let Ok(mut guard) = self.render_ctx.lock() {
            let rctx = *guard;
            if !rctx.is_null() {
                *guard = ptr::null_mut();
                unsafe {
                    (self.lib.render_context_set_update_callback)(rctx, None, ptr::null_mut());
                    (self.lib.render_context_free)(rctx);
                }
            }
        }
    }

    /// Destroys both the cached FBO and `mpv_render_context` while the OpenGL context is current.
    pub fn destroy_gl(&self, gl: &glow::Context) {
        self.free_render_context();
        if let Ok(mut cache) = self.fbo_cache.lock() {
            unsafe {
                cache.destroy(gl);
            }
        }
    }
}

impl Drop for RenderBridge {
    fn drop(&mut self) {
        self.free_render_context();
    }
}

pub struct MpvPlayer {
    lib: Arc<MpvLib>,
    handle: *mut mpv_handle,
    registry: Arc<StreamRegistry>,
    render_bridge: Arc<Mutex<Option<Arc<RenderBridge>>>>,
    wakeup: Arc<WakeupTarget>,
    pub state: PlaybackState,
    last_non_zero_volume: f64,
    /// Brief guard preventing stale queued `OBS_TIME_POS` events from snapping the
    /// timeline thumb backwards right after an async seek is issued.
    seek_guard: Option<(f64, Instant)>,
    /// Deferred exact seek applied once `MPV_EVENT_FILE_LOADED` arrives.
    pending_start_seek: Option<f64>,
}

impl MpvPlayer {
    pub fn new(initial_volume: f64) -> Result<Self, String> {
        let lib = Arc::new(MpvLib::load()?);
        let handle = unsafe { (lib.create)() };
        if handle.is_null() {
            return Err(tr().err_mpv_create.into());
        }

        let wakeup = Arc::new(WakeupTarget::new());

        let player = Self {
            lib,
            handle,
            registry: Arc::new(StreamRegistry::new()),
            render_bridge: Arc::new(Mutex::new(None)),
            wakeup,
            state: PlaybackState {
                volume: initial_volume.clamp(0.0, 100.0),
                ..PlaybackState::default()
            },
            last_non_zero_volume: if initial_volume > 1.0 {
                initial_volume.clamp(1.0, 100.0)
            } else {
                100.0
            },
            seek_guard: None,
            pending_start_seek: None,
        };

        // Configure fast-starting, hardware-accelerated, seek-friendly player options
        // with balanced local-SSD demuxer cache sizing to keep RAM lean.
        let opts = [
            ("vo", "libmpv"),
            ("profile", "fast"),
            // `auto-safe` prefers zero-copy hardware decoding (nvdec / d3d11va / vaapi)
            // and safely falls back to copy-back or software if the driver lacks interop.
            ("hwdec", "auto-safe"),
            ("opengl-pbo", "yes"),
            ("vd-lavc-threads", "0"),
            // Balanced in-memory seekable cache for snappy scrubbing without excessive RAM.
            ("cache", "yes"),
            ("cache-secs", "10"),
            ("demuxer-max-bytes", "24MiB"),
            ("demuxer-max-back-bytes", "12MiB"),
            ("demuxer-seekable-cache", "yes"),
            ("keep-open", "yes"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("sub", "no"),
            ("sid", "no"),
            ("sub-auto", "no"),
            ("audio-display", "no"),
            ("volume-max", "100"),
            ("hr-seek", "yes"),
            ("hr-seek-framedrop", "yes"),
            ("ytdl", "no"),
            ("load-scripts", "no"),
            ("load-stats-overlay", "no"),
            ("load-console", "no"),
            ("load-auto-profiles", "no"),
            ("load-osd-console", "no"),
            ("load-commands", "no"),
            ("gpu-shader-cache", "yes"),
            ("config", "no"),
            ("background-color", "#000000"),
            ("video-sync", "audio"),
            ("msg-level", "all=error"),
        ];
        for (k, v) in opts {
            let _ = player.set_option_string(k, v);
        }

        let vol_str = format!("{:.0}", player.state.volume);
        let _ = player.set_option_string("volume", &vol_str);

        let init_rc = unsafe { (player.lib.initialize)(player.handle) };
        if init_rc < 0 {
            return Err(format!("{}: {}", tr().err_mpv_init, player.err_str(init_rc)));
        }

        // Wake the UI immediately whenever mpv enqueues a property/event notification.
        let wakeup_ptr = Arc::as_ptr(&player.wakeup) as *mut c_void;
        unsafe {
            (player.lib.set_wakeup_callback)(
                player.handle,
                Some(mpv_wakeup_callback),
                wakeup_ptr,
            );
        }

        // Register our non-locking custom stream protocol (`unlocked://<id>`).
        let proto = CString::new("unlocked").unwrap();
        let registry_ptr = Arc::as_ptr(&player.registry) as *mut c_void;
        let rc = unsafe {
            (player.lib.stream_cb_add_ro)(
                player.handle,
                proto.as_ptr(),
                registry_ptr,
                Some(stream_open_cb),
            )
        };
        if rc < 0 {
            return Err(format!("{}: {}", tr().err_mpv_protocol, player.err_str(rc)));
        }

        // Observe playback properties for smooth UI updates.
        player.observe_property(OBS_TIME_POS, "time-pos", MPV_FORMAT_DOUBLE);
        player.observe_property(OBS_DURATION, "duration", MPV_FORMAT_DOUBLE);
        player.observe_property(OBS_PAUSE, "pause", MPV_FORMAT_FLAG);
        player.observe_property(OBS_EOF_REACHED, "eof-reached", MPV_FORMAT_FLAG);
        player.observe_property(OBS_VOLUME, "volume", MPV_FORMAT_DOUBLE);
        player.observe_property(OBS_MUTE, "mute", MPV_FORMAT_FLAG);
        // `video-out-params/aspect` accounts for rotation metadata (e.g. vertical 90°/270° clips).
        player.observe_property(OBS_VIDEO_ASPECT, "video-out-params/aspect", MPV_FORMAT_DOUBLE);

        // Hook `on_preloaded` to automatically configure multi-track audio mixing
        // before the first audio frame plays.
        let hook_name = CString::new("on_preloaded").unwrap();
        unsafe {
            let _ = (player.lib.hook_add)(player.handle, HOOK_PRELOADED, hook_name.as_ptr(), 50);
        }

        Ok(player)
    }

    /// Registers the `egui::Context` so mpv callbacks wake the UI thread directly.
    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        let _ = self.wakeup.egui_ctx.set(ctx);
    }

    /// Initializes the OpenGL render context once the `eframe` GL context is ready.
    pub fn init_gl(&self) -> Result<(), String> {
        let mut guard = self.render_bridge.lock().unwrap();
        if guard.is_some() {
            return Ok(());
        }

        let gl_loader = Arc::new(GlProcLoader::new());
        let loader_ptr = Arc::as_ptr(&gl_loader) as *mut c_void;

        let mut init_params = mpv_opengl_init_params {
            get_proc_address: Some(mpv_get_proc_address),
            get_proc_address_ctx: loader_ptr,
        };
        let mut params = [
            mpv_render_param {
                type_: MPV_RENDER_PARAM_API_TYPE,
                data: MPV_RENDER_API_TYPE_OPENGL.as_ptr() as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: &mut init_params as *mut _ as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];

        let mut render_ctx: *mut mpv_render_context = ptr::null_mut();
        let rc = unsafe {
            (self.lib.render_context_create)(&mut render_ctx, self.handle, params.as_mut_ptr())
        };
        if rc < 0 || render_ctx.is_null() {
            return Err(format!("{}: {}", tr().err_mpv_gl, self.err_str(rc)));
        }

        let wakeup_ptr = Arc::as_ptr(&self.wakeup) as *mut c_void;
        unsafe {
            (self.lib.render_context_set_update_callback)(
                render_ctx,
                Some(render_update_callback),
                wakeup_ptr,
            );
        }

        *guard = Some(Arc::new(RenderBridge {
            lib: Arc::clone(&self.lib),
            render_ctx: Mutex::new(render_ctx),
            wakeup: Arc::clone(&self.wakeup),
            cache_invalidated: AtomicBool::new(true),
            video_aspect_bits: AtomicU32::new(0),
            fbo_cache: Mutex::new(FboCache::new()),
            _gl_loader: gl_loader,
        }));
        Ok(())
    }

    pub fn render_bridge(&self) -> Option<Arc<RenderBridge>> {
        self.render_bridge.lock().unwrap().clone()
    }

    pub fn open_file(&mut self, path: &Path) -> Result<(), String> {
        self.open_file_with_opts(path, false, None)
    }

    pub fn open_file_paused_at(&mut self, path: &Path, start_sec: f64) -> Result<(), String> {
        let seek = if start_sec.is_finite() && start_sec > 0.05 {
            Some(start_sec)
        } else {
            None
        };
        self.open_file_with_opts(path, true, seek)
    }

    fn open_file_with_opts(
        &mut self,
        path: &Path,
        start_paused: bool,
        start_seek: Option<f64>,
    ) -> Result<(), String> {
        if !path.is_file() {
            return Err(format!("{}: {}", tr().err_file_not_found, path.display()));
        }

        // Clear any previous multi-track audio filter graph before loading a new file.
        self.set_property_string("lavfi-complex", "");
        self.state.file_loaded = false;
        self.state.position = start_seek.unwrap_or(0.0);
        self.state.duration = 0.0;
        self.state.eof_reached = false;
        self.state.audio_track_count = 0;
        self.state.last_error = None;
        self.seek_guard = None;
        self.pending_start_seek = start_seek;

        if let Some(bridge) = self.render_bridge() {
            bridge.set_video_aspect(0.0);
            bridge.invalidate_cache();
        }

        let id = self.registry.register(path.to_path_buf());
        let uri = format!("unlocked://{id}");
        self.set_paused(start_paused);
        self.command(&["loadfile", &uri, "replace"])?;
        self.set_paused(start_paused);
        self.wakeup.needs_redraw.store(true, Ordering::Release);
        self.wakeup.wake_ui();
        Ok(())
    }

    /// Stops playback synchronously so `libmpv` closes its `unlocked://` file handle immediately.
    pub fn stop(&mut self) {
        let _ = self.command(&["stop"]);
        self.set_property_string("lavfi-complex", "");
        self.state.file_loaded = false;
        self.state.position = 0.0;
        self.state.duration = 0.0;
        self.state.paused = true;
        self.state.eof_reached = false;
        self.state.audio_track_count = 0;
        self.seek_guard = None;
        self.pending_start_seek = None;
        if let Some(bridge) = self.render_bridge() {
            bridge.set_video_aspect(0.0);
            bridge.invalidate_cache();
        }
        self.wakeup.needs_redraw.store(true, Ordering::Release);
        self.wakeup.wake_ui();
    }

    pub fn poll_events(&mut self) -> bool {
        let mut dirty = self.wakeup.needs_redraw.load(Ordering::Acquire);
        self.wakeup.needs_events.store(false, Ordering::Release);

        loop {
            let ev_ptr = unsafe { (self.lib.wait_event)(self.handle, 0.0) };
            if ev_ptr.is_null() {
                break;
            }
            let ev = unsafe { &*ev_ptr };
            match ev.event_id {
                MPV_EVENT_NONE => break,
                MPV_EVENT_HOOK => {
                    if !ev.data.is_null() {
                        let hook = unsafe { &*(ev.data as *const mpv_event_hook) };
                        self.configure_multitrack_audio();
                        unsafe {
                            let _ = (self.lib.hook_continue)(self.handle, hook.id);
                        }
                    }
                    dirty = true;
                }
                MPV_EVENT_FILE_LOADED => {
                    self.state.file_loaded = true;
                    self.state.eof_reached = false;
                    // Fallback check in case track list wasn't finalized yet at hook time.
                    if self.state.audio_track_count == 0 {
                        self.configure_multitrack_audio();
                    }
                    if let Some(d) = self.get_property_f64("duration") {
                        if d.is_finite() && d > 0.0 {
                            self.state.duration = d;
                        }
                    }
                    if let Some(pos) = self.pending_start_seek.take() {
                        self.seek_abs(pos);
                    }
                    dirty = true;
                }
                MPV_EVENT_END_FILE => {
                    if !ev.data.is_null() {
                        let end = unsafe { &*(ev.data as *const mpv_event_end_file) };
                        if end.reason == MPV_END_FILE_REASON_ERROR && end.error < 0 {
                            self.state.last_error = Some(format!(
                                "{}: {}",
                                tr().err_playback,
                                self.err_str(end.error)
                            ));
                        }
                    }
                    dirty = true;
                }
                MPV_EVENT_PROPERTY_CHANGE => {
                    if !ev.data.is_null() {
                        let prop = unsafe { &*(ev.data as *const mpv_event_property) };
                        self.handle_property_change(ev.reply_userdata, prop);
                        dirty = true;
                    }
                }
                _ => {}
            }
        }

        dirty
    }

    fn handle_property_change(&mut self, id: u64, prop: &mpv_event_property) {
        if prop.data.is_null() {
            return;
        }
        unsafe {
            match (id, prop.format) {
                (OBS_TIME_POS, MPV_FORMAT_DOUBLE) => {
                    let pos = (*(prop.data as *const f64)).max(0.0);
                    if let Some((target, until)) = self.seek_guard {
                        if Instant::now() < until && (pos - target).abs() > 0.35 {
                            // Ignore stale pre-seek timestamp so the slider never snaps backward.
                            return;
                        }
                        self.seek_guard = None;
                    }
                    self.state.position = pos;
                }
                (OBS_DURATION, MPV_FORMAT_DOUBLE) => {
                    self.state.duration = (*(prop.data as *const f64)).max(0.0);
                }
                (OBS_PAUSE, MPV_FORMAT_FLAG) => {
                    self.state.paused = (*(prop.data as *const c_int)) != 0;
                }
                (OBS_EOF_REACHED, MPV_FORMAT_FLAG) => {
                    self.state.eof_reached = (*(prop.data as *const c_int)) != 0;
                }
                (OBS_VOLUME, MPV_FORMAT_DOUBLE) => {
                    self.state.volume = (*(prop.data as *const f64)).clamp(0.0, 100.0);
                }
                (OBS_MUTE, MPV_FORMAT_FLAG) => {
                    self.state.muted = (*(prop.data as *const c_int)) != 0;
                }
                (OBS_VIDEO_ASPECT, MPV_FORMAT_DOUBLE) => {
                    let aspect = *(prop.data as *const f64);
                    if let Some(bridge) = self.render_bridge() {
                        bridge.set_video_aspect(aspect as f32);
                    }
                }
                _ => {}
            }
        }
    }

    fn configure_multitrack_audio(&mut self) {
        let count = self.get_property_i64("track-list/count").unwrap_or(0);
        let mut audio_ids = Vec::new();
        for i in 0..count {
            let type_prop = format!("track-list/{i}/type");
            if self.get_property_string(&type_prop).as_deref() == Some("audio") {
                if let Some(id) = self.get_property_i64(&format!("track-list/{i}/id")) {
                    audio_ids.push(id);
                }
            }
        }
        self.state.audio_track_count = audio_ids.len();

        if let Some(graph) = build_amix_lavfi(&audio_ids) {
            let rc = self.set_property_string_rc("lavfi-complex", &graph);
            if rc < 0 {
                self.set_property_string("lavfi-complex", "");
            }
        } else {
            self.set_property_string("lavfi-complex", "");
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.state.eof_reached {
            self.seek_abs(0.0);
            self.set_paused(false);
            return;
        }
        let new_paused = !self.state.paused;
        self.set_paused(new_paused);
    }

    pub fn set_paused(&mut self, paused: bool) {
        let val: c_int = if paused { 1 } else { 0 };
        self.set_property_flag_async("pause", val);
        self.state.paused = paused;
        self.wakeup.needs_redraw.store(true, Ordering::Release);
    }

    /// Steps exactly one video frame forward (`.`) or backward (`,`), pausing playback.
    pub fn frame_step(&mut self, forward: bool) {
        let cmd = if forward { "frame-step" } else { "frame-back-step" };
        let _ = self.command_async(&[cmd]);
        self.state.paused = true;
        self.state.eof_reached = false;
        self.seek_guard = None;
        self.wakeup.needs_redraw.store(true, Ordering::Release);
    }

    fn clamp_seek_target(&self, seconds: f64) -> f64 {
        if self.state.duration > 0.0 {
            seconds.clamp(0.0, self.state.duration)
        } else {
            seconds.max(0.0)
        }
    }

    /// Exact non-blocking seek used for clicks, arrow keys, and drag release.
    pub fn seek_abs(&mut self, seconds: f64) {
        let target = self.clamp_seek_target(seconds);
        let s = format!("{target:.3}");
        let _ = self.command_async(&["seek", &s, "absolute+exact"]);
        self.state.position = target;
        self.state.eof_reached = false;
        self.seek_guard = Some((target, Instant::now() + Duration::from_millis(240)));
        self.wakeup.needs_redraw.store(true, Ordering::Release);
    }

    /// Fast keyframe non-blocking seek used while actively dragging the timeline
    /// or trim handles for fluid 30-60fps live frame preview without GOP stalls.
    pub fn seek_fast_scrub(&mut self, seconds: f64) {
        let target = self.clamp_seek_target(seconds);
        let s = format!("{target:.3}");
        let _ = self.command_async(&["seek", &s, "absolute+keyframes"]);
        self.state.position = target;
        self.state.eof_reached = false;
        self.seek_guard = Some((target, Instant::now() + Duration::from_millis(240)));
        self.wakeup.needs_redraw.store(true, Ordering::Release);
    }

    pub fn set_volume(&mut self, volume: f64) {
        let v = volume.clamp(0.0, 100.0);
        if v > 0.5 {
            self.last_non_zero_volume = v;
            if self.state.muted {
                self.set_muted(false);
            }
        }
        self.set_property_double_async("volume", v);
        self.state.volume = v;
    }

    pub fn toggle_mute(&mut self) {
        if self.state.muted || self.state.volume <= 0.5 {
            self.set_muted(false);
            if self.state.volume <= 0.5 {
                let restore = self.last_non_zero_volume.max(20.0);
                self.set_volume(restore);
            }
        } else {
            self.set_muted(true);
        }
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.set_property_flag_async("mute", if muted { 1 } else { 0 });
        self.state.muted = muted;
    }

    fn set_option_string(&self, name: &str, value: &str) -> Result<(), String> {
        let c_name = CString::new(name).unwrap();
        let c_val = CString::new(value).unwrap();
        let rc = unsafe { (self.lib.set_option_string)(self.handle, c_name.as_ptr(), c_val.as_ptr()) };
        if rc < 0 {
            Err(self.err_str(rc))
        } else {
            Ok(())
        }
    }

    pub(crate) fn set_property_string(&self, name: &str, value: &str) {
        let _ = self.set_property_string_rc(name, value);
    }

    fn set_property_string_rc(&self, name: &str, value: &str) -> c_int {
        let c_name = CString::new(name).unwrap();
        let c_val = CString::new(value).unwrap();
        unsafe { (self.lib.set_property_string)(self.handle, c_name.as_ptr(), c_val.as_ptr()) }
    }

    fn set_property_flag_async(&self, name: &str, mut val: c_int) {
        let c_name = CString::new(name).unwrap();
        unsafe {
            let _ = (self.lib.set_property_async)(
                self.handle,
                0,
                c_name.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut val as *mut _ as *mut c_void,
            );
        }
    }

    fn set_property_double_async(&self, name: &str, mut val: f64) {
        let c_name = CString::new(name).unwrap();
        unsafe {
            let _ = (self.lib.set_property_async)(
                self.handle,
                0,
                c_name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut val as *mut _ as *mut c_void,
            );
        }
    }

    fn get_property_i64(&self, name: &str) -> Option<i64> {
        let c_name = CString::new(name).ok()?;
        let mut val: i64 = 0;
        let rc = unsafe {
            (self.lib.get_property)(
                self.handle,
                c_name.as_ptr(),
                MPV_FORMAT_INT64,
                &mut val as *mut _ as *mut c_void,
            )
        };
        if rc >= 0 {
            Some(val)
        } else {
            None
        }
    }

    fn get_property_f64(&self, name: &str) -> Option<f64> {
        let c_name = CString::new(name).ok()?;
        let mut val: f64 = 0.0;
        let rc = unsafe {
            (self.lib.get_property)(
                self.handle,
                c_name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut val as *mut _ as *mut c_void,
            )
        };
        if rc >= 0 {
            Some(val)
        } else {
            None
        }
    }

    fn get_property_string(&self, name: &str) -> Option<String> {
        let c_name = CString::new(name).ok()?;
        let ptr = unsafe { (self.lib.get_property_string)(self.handle, c_name.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() };
        unsafe { (self.lib.free)(ptr as *mut c_void) };
        Some(s)
    }

    fn observe_property(&self, reply_userdata: u64, name: &str, format: mpv_format) {
        let c_name = CString::new(name).unwrap();
        unsafe {
            let _ = (self.lib.observe_property)(self.handle, reply_userdata, c_name.as_ptr(), format);
        }
    }

    fn command(&self, args: &[&str]) -> Result<(), String> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a).unwrap_or_default())
            .collect();
        let mut ptrs: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { (self.lib.command)(self.handle, ptrs.as_ptr()) };
        if rc < 0 {
            Err(self.err_str(rc))
        } else {
            Ok(())
        }
    }

    fn command_async(&self, args: &[&str]) -> Result<(), String> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a).unwrap_or_default())
            .collect();
        let mut ptrs: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { (self.lib.command_async)(self.handle, 0, ptrs.as_ptr()) };
        if rc < 0 {
            Err(self.err_str(rc))
        } else {
            Ok(())
        }
    }

    fn err_str(&self, code: c_int) -> String {
        unsafe {
            let p = (self.lib.error_string)(code);
            if p.is_null() {
                format!("code {code}")
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        // Guarantee `mpv_render_context_free` completes BEFORE `mpv_terminate_destroy`
        // even if an egui `PaintCallback` still holds an `Arc<RenderBridge>` clone.
        if let Ok(mut guard) = self.render_bridge.lock() {
            if let Some(bridge) = guard.take() {
                bridge.free_render_context();
            }
        }
        if !self.handle.is_null() {
            unsafe {
                (self.lib.set_wakeup_callback)(self.handle, None, ptr::null_mut());
                (self.lib.terminate_destroy)(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_fit_preserves_ratio_without_stretching() {
        // 16:9 frame into narrower 800x720 window -> letterboxed top/bottom (800x450)
        assert_eq!(compute_aspect_fit_rect(1280, 720, 800, 720), (0, 135, 800, 585));
        // 16:9 frame into wider 1600x720 window -> pillarboxed left/right (1280x720)
        assert_eq!(compute_aspect_fit_rect(1280, 720, 1600, 720), (160, 0, 1440, 720));
        // Exact same dimensions -> full rect
        assert_eq!(compute_aspect_fit_rect(1920, 1080, 1920, 1080), (0, 0, 1920, 1080));
    }

    #[test]
    fn amix_lavfi_none_for_zero_or_one_track() {
        assert_eq!(build_amix_lavfi(&[]), None);
        assert_eq!(build_amix_lavfi(&[1]), None);
    }

    #[test]
    fn amix_lavfi_mixes_two_tracks_without_attenuation() {
        let g = build_amix_lavfi(&[1, 2]).unwrap();
        assert!(g.contains("[aid1]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[a0];"));
        assert!(g.contains("[aid2]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[a1];"));
        assert!(g.contains("[a0][a1]amix=inputs=2:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.95:level=false[ao]"));
    }

    #[test]
    fn amix_lavfi_handles_non_contiguous_ids() {
        let g = build_amix_lavfi(&[1, 3, 5]).unwrap();
        assert!(g.contains("[aid1]"));
        assert!(g.contains("[aid3]"));
        assert!(g.contains("[aid5]"));
        assert!(g.contains("inputs=3"));
    }

    #[test]
    fn mpv_opens_two_track_mp4_via_unlocked_stream_and_applies_amix() {
        use std::process::Command;
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("konus_mpv_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("dual_audio.mp4");

        if let Ok(fixture) = std::env::var("KONUS_TEST_SAMPLE_MP4") {
            std::fs::copy(&fixture, &src).expect("failed to copy KONUS_TEST_SAMPLE_MP4");
        } else {
            let Some(ffmpeg) = crate::trim::find_ffmpeg() else {
                let _ = std::fs::remove_dir_all(&dir);
                return;
            };
            let status = Command::new(&ffmpeg)
                .args([
                    "-y", "-hide_banner", "-loglevel", "error",
                    "-f", "lavfi", "-i", "testsrc=duration=4:size=320x240:rate=30",
                    "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4",
                    "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=44100:duration=4",
                    "-map", "0:v", "-map", "1:a", "-map", "2:a",
                    "-c:v", "libx264", "-preset", "ultrafast",
                    "-c:a:0", "aac", "-ac:a:0", "2",
                    "-c:a:1", "aac", "-ac:a:1", "1",
                ])
                .arg(&src)
                .status()
                .expect("ffmpeg failed");
            assert!(status.success());
        }

        let mut player = MpvPlayer::new(80.0).expect("MpvPlayer should load libmpv");
        // Use null AO/VO so headless CI never stalls on missing speakers or OpenGL context.
        player.set_property_string("ao", "null");
        player.set_property_string("vo", "null");
        player
            .open_file_paused_at(&src, 0.0)
            .expect("open_file via unlocked:// should succeed");

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            player.poll_events();
            if player.state.file_loaded && player.state.duration > 1.0 && player.state.audio_track_count == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        assert!(player.state.file_loaded, "expected file_loaded == true via unlocked://");
        assert_eq!(player.state.audio_track_count, 2, "expected 2 audio tracks detected");
        assert!(
            player.state.duration > 3.5,
            "unexpected duration: {} (mpv duration={:?}, last_error={:?})",
            player.state.duration,
            player.get_property_string("duration"),
            player.state.last_error,
        );
        assert!(player.state.last_error.is_none(), "unexpected mpv error: {:?}", player.state.last_error);

        let lavfi = player.get_property_string("lavfi-complex").unwrap_or_default();
        assert!(lavfi.contains("amix=inputs=2"), "expected lavfi-complex amix active, got: {lavfi:?}");

        // Exercise async fast scrub + exact seek paths to ensure zero errors.
        player.seek_fast_scrub(1.5);
        player.seek_abs(2.0);
        std::thread::sleep(Duration::from_millis(50));
        player.poll_events();
        assert!(player.state.last_error.is_none(), "seek error: {:?}", player.state.last_error);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mpv_reports_end_file_error_for_corrupted_video() {
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("konus_mpv_corrupt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("not_a_video.mp4");
        std::fs::write(&bad, b"this is definitely not a valid video container").unwrap();

        let mut player = MpvPlayer::new(80.0).expect("MpvPlayer should load libmpv");
        player.set_property_string("ao", "null");
        player.set_property_string("vo", "null");
        player.open_file(&bad).expect("loadfile command should queue");

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            player.poll_events();
            if player.state.last_error.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        assert!(
            player.state.last_error.is_some(),
            "expected MPV_EVENT_END_FILE to surface playback error for corrupted file"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
