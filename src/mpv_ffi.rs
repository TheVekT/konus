#![allow(non_camel_case_types, dead_code)]

use libloading::Library;
use std::ffi::{c_char, c_double, c_int, c_void};
use std::path::PathBuf;

pub enum mpv_handle {}
pub enum mpv_render_context {}

pub type mpv_format = c_int;
pub const MPV_FORMAT_NONE: mpv_format = 0;
pub const MPV_FORMAT_STRING: mpv_format = 1;
pub const MPV_FORMAT_OSD_STRING: mpv_format = 2;
pub const MPV_FORMAT_FLAG: mpv_format = 3;
pub const MPV_FORMAT_INT64: mpv_format = 4;
pub const MPV_FORMAT_DOUBLE: mpv_format = 5;

pub type mpv_error = c_int;
pub const MPV_ERROR_SUCCESS: mpv_error = 0;
pub const MPV_ERROR_LOADING_FAILED: mpv_error = -13;
pub const MPV_ERROR_UNSUPPORTED: mpv_error = -18;
pub const MPV_ERROR_GENERIC: mpv_error = -20;

pub type mpv_event_id = c_int;
pub const MPV_EVENT_NONE: mpv_event_id = 0;
pub const MPV_EVENT_SHUTDOWN: mpv_event_id = 1;
pub const MPV_EVENT_END_FILE: mpv_event_id = 7;
pub const MPV_EVENT_FILE_LOADED: mpv_event_id = 8;
pub const MPV_EVENT_PROPERTY_CHANGE: mpv_event_id = 22;
pub const MPV_EVENT_HOOK: mpv_event_id = 25;

pub type mpv_render_param_type = c_int;
pub const MPV_RENDER_PARAM_INVALID: mpv_render_param_type = 0;
pub const MPV_RENDER_PARAM_API_TYPE: mpv_render_param_type = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: mpv_render_param_type = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: mpv_render_param_type = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: mpv_render_param_type = 4;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: mpv_render_param_type = 12;
pub const MPV_RENDER_PARAM_SKIP_RENDERING: mpv_render_param_type = 13;

pub const MPV_RENDER_UPDATE_FRAME: u64 = 1;

pub const MPV_RENDER_API_TYPE_OPENGL: &[u8] = b"opengl\0";

pub const MPV_END_FILE_REASON_ERROR: c_int = 4;

#[repr(C)]
pub struct mpv_event {
    pub event_id: mpv_event_id,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
}

#[repr(C)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: mpv_format,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_hook {
    pub name: *const c_char,
    pub id: u64,
}

#[repr(C)]
pub struct mpv_render_param {
    pub type_: mpv_render_param_type,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_init_params {
    pub get_proc_address: Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub type mpv_stream_cb_read_fn =
    Option<unsafe extern "C" fn(cookie: *mut c_void, buf: *mut c_char, nbytes: u64) -> i64>;
pub type mpv_stream_cb_seek_fn =
    Option<unsafe extern "C" fn(cookie: *mut c_void, offset: i64) -> i64>;
pub type mpv_stream_cb_size_fn = Option<unsafe extern "C" fn(cookie: *mut c_void) -> i64>;
pub type mpv_stream_cb_close_fn = Option<unsafe extern "C" fn(cookie: *mut c_void)>;
pub type mpv_stream_cb_cancel_fn = Option<unsafe extern "C" fn(cookie: *mut c_void)>;

#[repr(C)]
pub struct mpv_stream_cb_info {
    pub cookie: *mut c_void,
    pub read_fn: mpv_stream_cb_read_fn,
    pub seek_fn: mpv_stream_cb_seek_fn,
    pub size_fn: mpv_stream_cb_size_fn,
    pub close_fn: mpv_stream_cb_close_fn,
    pub cancel_fn: mpv_stream_cb_cancel_fn,
}

pub type mpv_stream_cb_open_ro_fn = Option<
    unsafe extern "C" fn(
        user_data: *mut c_void,
        uri: *mut c_char,
        info: *mut mpv_stream_cb_info,
    ) -> c_int,
>;

pub type mpv_render_update_fn = Option<unsafe extern "C" fn(cb_ctx: *mut c_void)>;
pub type mpv_wakeup_fn = Option<unsafe extern "C" fn(d: *mut c_void)>;

/// Dynamically loaded function pointers from `mpv-2.dll` / `libmpv.so.2`.
pub struct MpvLib {
    _lib: Library,
    pub create: unsafe extern "C" fn() -> *mut mpv_handle,
    pub initialize: unsafe extern "C" fn(*mut mpv_handle) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(*mut mpv_handle),
    pub free: unsafe extern "C" fn(*mut c_void),
    pub error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    pub set_option_string:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int,
    pub set_property:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, mpv_format, *mut c_void) -> c_int,
    pub set_property_async: unsafe extern "C" fn(
        *mut mpv_handle,
        u64,
        *const c_char,
        mpv_format,
        *mut c_void,
    ) -> c_int,
    pub set_property_string:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int,
    pub get_property:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, mpv_format, *mut c_void) -> c_int,
    pub get_property_string: unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> *mut c_char,
    pub command: unsafe extern "C" fn(*mut mpv_handle, *const *const c_char) -> c_int,
    pub command_async:
        unsafe extern "C" fn(*mut mpv_handle, u64, *const *const c_char) -> c_int,
    pub wait_event: unsafe extern "C" fn(*mut mpv_handle, c_double) -> *mut mpv_event,
    pub set_wakeup_callback: unsafe extern "C" fn(*mut mpv_handle, mpv_wakeup_fn, *mut c_void),
    pub observe_property:
        unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, mpv_format) -> c_int,
    pub hook_add: unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, c_int) -> c_int,
    pub hook_continue: unsafe extern "C" fn(*mut mpv_handle, u64) -> c_int,
    pub render_context_create:
        unsafe extern "C" fn(*mut *mut mpv_render_context, *mut mpv_handle, *mut mpv_render_param) -> c_int,
    pub render_context_set_update_callback:
        unsafe extern "C" fn(*mut mpv_render_context, mpv_render_update_fn, *mut c_void),
    pub render_context_update: unsafe extern "C" fn(*mut mpv_render_context) -> u64,
    pub render_context_render:
        unsafe extern "C" fn(*mut mpv_render_context, *mut mpv_render_param) -> c_int,
    pub render_context_report_swap: unsafe extern "C" fn(*mut mpv_render_context),
    pub render_context_free: unsafe extern "C" fn(*mut mpv_render_context),
    pub stream_cb_add_ro: unsafe extern "C" fn(
        *mut mpv_handle,
        *const c_char,
        *mut c_void,
        mpv_stream_cb_open_ro_fn,
    ) -> c_int,
}

unsafe impl Send for MpvLib {}
unsafe impl Sync for MpvLib {}

impl MpvLib {
    pub fn load() -> Result<Self, String> {
        let candidates = candidate_library_paths();
        let mut last_err = String::new();
        let mut loaded = None;

        for candidate in &candidates {
            match unsafe { Library::new(candidate) } {
                Ok(lib) => {
                    loaded = Some(lib);
                    break;
                }
                Err(e) => {
                    last_err = format!("{}: {e}", candidate.display());
                }
            }
        }

        let lib = loaded.ok_or_else(|| {
            let s = crate::i18n::tr();
            if cfg!(windows) {
                format!("{} ({last_err})", s.err_mpv_missing_win)
            } else {
                format!("{} ({last_err})", s.err_mpv_missing_unix)
            }
        })?;

        unsafe {
            macro_rules! sym {
                ($name:literal) => {
                    *lib.get($name).map_err(|e| {
                        let sym_name = std::str::from_utf8($name)
                            .unwrap_or("?")
                            .trim_end_matches('\0');
                        format!("{}: {sym_name} ({e})", crate::i18n::tr().err_mpv_init)
                    })?
                };
            }

            Ok(Self {
                create: sym!(b"mpv_create\0"),
                initialize: sym!(b"mpv_initialize\0"),
                terminate_destroy: sym!(b"mpv_terminate_destroy\0"),
                free: sym!(b"mpv_free\0"),
                error_string: sym!(b"mpv_error_string\0"),
                set_option_string: sym!(b"mpv_set_option_string\0"),
                set_property: sym!(b"mpv_set_property\0"),
                set_property_async: sym!(b"mpv_set_property_async\0"),
                set_property_string: sym!(b"mpv_set_property_string\0"),
                get_property: sym!(b"mpv_get_property\0"),
                get_property_string: sym!(b"mpv_get_property_string\0"),
                command: sym!(b"mpv_command\0"),
                command_async: sym!(b"mpv_command_async\0"),
                wait_event: sym!(b"mpv_wait_event\0"),
                set_wakeup_callback: sym!(b"mpv_set_wakeup_callback\0"),
                observe_property: sym!(b"mpv_observe_property\0"),
                hook_add: sym!(b"mpv_hook_add\0"),
                hook_continue: sym!(b"mpv_hook_continue\0"),
                render_context_create: sym!(b"mpv_render_context_create\0"),
                render_context_set_update_callback: sym!(b"mpv_render_context_set_update_callback\0"),
                render_context_update: sym!(b"mpv_render_context_update\0"),
                render_context_render: sym!(b"mpv_render_context_render\0"),
                render_context_report_swap: sym!(b"mpv_render_context_report_swap\0"),
                render_context_free: sym!(b"mpv_render_context_free\0"),
                stream_cb_add_ro: sym!(b"mpv_stream_cb_add_ro\0"),
                _lib: lib,
            })
        }
    }
}

fn candidate_library_paths() -> Vec<PathBuf> {
    // Only load libmpv ABI v2 (`mpv_opengl_init_params` dropped `extra_exts` in v2).
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll"]
    } else {
        &["libmpv.so.2", "libmpv.so"]
    };

    let mut out = Vec::new();
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(dir) = exe_path.parent() {
            for name in names {
                out.push(dir.join(name));
            }
            for name in names {
                out.push(dir.join("lib").join(name));
            }
            for name in names {
                out.push(dir.join("bin").join(name));
            }
        }
    }
    for name in names {
        out.push(PathBuf::from(name));
    }
    out
}
