//! Native Windows 11 integration:
//! - DWM dark frame & rounded corners (`DWMWA_WINDOW_CORNER_PREFERENCE`)
//! - Borderless `WM_NCCALCSIZE` (with auto-hide taskbar support) + `WM_NCHITTEST` subclass
//!   providing native edge/corner resize (including `HTTOPRIGHT`), Aero Snap, Windows 11
//!   Snap Layouts (`HTMAXBUTTON`), right-click system menu, and media keys (`WM_APPCOMMAND`)
//! - Display/system sleep prevention during active video playback (`SetThreadExecutionState`)
//! - DPI-accurate physical window placement & multi-monitor validation
//! - System UI language detection (`GetUserDefaultUILanguage` / `GetUserDefaultLocaleName`)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum MediaKeyEvent {
    PlayPause,
    Play,
    Pause,
    NextTrack,
    PrevTrack,
}

#[cfg(windows)]
mod imp {
    use super::MediaKeyEvent;
    use crate::i18n::Lang;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Globalization::{GetUserDefaultLocaleName, GetUserDefaultUILanguage};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, ScreenToClient, MONITORINFO,
        MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
    };
    use windows_sys::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GetClientRect, GetWindowLongPtrW, GetWindowRect,
        IsIconic, IsZoomed, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWLP_WNDPROC, GWL_STYLE,
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTMAXBUTTON, HTRIGHT,
        HTTOP, HTTOPLEFT, HTTOPRIGHT, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE,
        SW_RESTORE, WM_APPCOMMAND, WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY,
        WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE,
        WM_NCMOUSEMOVE, WM_NCPAINT, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP,
        WS_SYSMENU, WS_THICKFRAME,
    };

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_DONOTROUND: u32 = 1;
    const DWMWCP_ROUND: u32 = 2;

    const APPCOMMAND_MEDIA_NEXTTRACK: u32 = 11;
    const APPCOMMAND_MEDIA_PREVIOUSTRACK: u32 = 12;
    const APPCOMMAND_MEDIA_PLAY_PAUSE: u32 = 14;
    const APPCOMMAND_MEDIA_PLAY: u32 = 46;
    const APPCOMMAND_MEDIA_PAUSE: u32 = 47;

    const TOP_BTN_W_LOGICAL: f32 = 44.0;
    const TOP_BTN_H_LOGICAL: f32 = 30.0;
    const RESIZE_BORDER_LOGICAL: f32 = 6.0;
    const TOP_RESIZE_LIP_LOGICAL: f32 = 4.0;

    #[repr(C)]
    struct NCCALCSIZE_PARAMS {
        rgrc: [RECT; 3],
        lppos: *mut core::ffi::c_void,
    }

    struct SubclassState {
        orig_wndproc: AtomicIsize,
        egui_ctx: OnceLock<egui::Context>,
        is_fullscreen: AtomicBool,
        disable_nc: AtomicBool,
        nc_max_hovered: AtomicBool,
        nc_max_pressed: AtomicBool,
        nc_tracking: AtomicBool,
        media_events: Mutex<Vec<MediaKeyEvent>>,
    }

    static SUBCLASS: OnceLock<SubclassState> = OnceLock::new();

    fn state() -> &'static SubclassState {
        SUBCLASS.get_or_init(|| SubclassState {
            orig_wndproc: AtomicIsize::new(0),
            egui_ctx: OnceLock::new(),
            is_fullscreen: AtomicBool::new(false),
            disable_nc: AtomicBool::new(false),
            nc_max_hovered: AtomicBool::new(false),
            nc_max_pressed: AtomicBool::new(false),
            nc_tracking: AtomicBool::new(false),
            media_events: Mutex::new(Vec::new()),
        })
    }

    fn wake_ui() {
        if let Some(ctx) = state().egui_ctx.get() {
            ctx.request_repaint();
        }
    }

    fn window_dpi(hwnd: HWND) -> u32 {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            96
        } else {
            dpi
        }
    }

    pub fn install_window_subclass(hwnd: isize, ctx: egui::Context, start_fullscreen: bool) {
        let st = state();
        let _ = st.egui_ctx.set(ctx);
        st.is_fullscreen.store(start_fullscreen, Ordering::Release);

        let h = hwnd as HWND;
        apply_win11_dark_frame(hwnd);

        if st.orig_wndproc.load(Ordering::Acquire) == 0 {
            let prev = unsafe {
                SetWindowLongPtrW(h, GWLP_WNDPROC, custom_wnd_proc as *const () as isize)
            };
            st.orig_wndproc.store(prev, Ordering::Release);
        }

        if !start_fullscreen {
            ensure_borderless_snap_style(hwnd);
        }
    }

    /// Ensures the HWND carries `WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX | WS_MINIMIZEBOX | WS_SYSMENU`
    /// without `WS_POPUP`, while `WM_NCCALCSIZE` removes the standard titlebar — unlocking Aero Snap,
    /// Windows 11 Snap Layouts, DWM shadows, and native smooth edge resizing.
    pub fn ensure_borderless_snap_style(hwnd: isize) {
        let h = hwnd as HWND;
        let required =
            (WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX | WS_MINIMIZEBOX | WS_SYSMENU) as isize;
        let popup_mask = WS_POPUP as isize;
        unsafe {
            let cur = GetWindowLongPtrW(h, GWL_STYLE);
            let desired = (cur & !popup_mask) | required;
            if cur != desired {
                SetWindowLongPtrW(h, GWL_STYLE, desired);
                SetWindowPos(
                    h,
                    ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    pub fn sync_flags(hwnd: isize, is_fullscreen: bool, winit_fullscreen: bool, disable_nc: bool) {
        let st = state();
        st.is_fullscreen.store(is_fullscreen, Ordering::Release);
        st.disable_nc.store(disable_nc, Ordering::Release);
        if is_fullscreen || disable_nc {
            st.nc_max_hovered.store(false, Ordering::Release);
            st.nc_max_pressed.store(false, Ordering::Release);
            st.nc_tracking.store(false, Ordering::Release);
        }
        // Whenever genuinely in windowed mode (e.g., right after winit exits fullscreen),
        // guarantee borderless snap styles remain intact (O(1) bitmask check when already set).
        if !is_fullscreen && !winit_fullscreen {
            ensure_borderless_snap_style(hwnd);
        }
    }

    pub fn is_nc_max_hovered() -> bool {
        state().nc_max_hovered.load(Ordering::Acquire)
    }

    pub fn take_media_events() -> Vec<MediaKeyEvent> {
        let mut guard = state().media_events.lock().unwrap();
        std::mem::take(&mut *guard)
    }

    pub fn apply_win11_dark_frame(hwnd: isize) {
        let enabled: i32 = 1;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd as HWND,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &enabled as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    pub fn apply_win11_corner_rounding(hwnd: isize, rounded: bool) {
        let pref: u32 = if rounded {
            DWMWCP_ROUND
        } else {
            DWMWCP_DONOTROUND
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd as HWND,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    pub fn set_prevent_sleep(prevent: bool) {
        let flags = if prevent {
            ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        unsafe {
            SetThreadExecutionState(flags);
        }
    }

    pub fn is_rect_on_any_monitor(left: i32, top: i32, right: i32, bottom: i32) -> bool {
        let rect = RECT {
            left,
            top,
            right: right.max(left + 64),
            bottom: bottom.max(top + 64),
        };
        let hmon = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) };
        !hmon.is_null()
    }

    /// Reads the physical screen rect `[left, top, right, bottom]` of the window
    /// when it is in a normal (non-minimized, non-maximized) state.
    pub fn get_normal_physical_rect(hwnd: isize) -> Option<[i32; 4]> {
        let h = hwnd as HWND;
        unsafe {
            if IsIconic(h) != 0 || IsZoomed(h) != 0 {
                return None;
            }
            let mut rc: RECT = std::mem::zeroed();
            if GetWindowRect(h, &mut rc) == 0 {
                return None;
            }
            let w = rc.right - rc.left;
            let h_px = rc.bottom - rc.top;
            if w < 320 || h_px < 200 || w > 16384 || h_px > 16384 {
                return None;
            }
            Some([rc.left, rc.top, rc.right, rc.bottom])
        }
    }

    /// Moves and resizes a non-maximized HWND directly using validated physical screen pixels
    /// (accurate across mixed-DPI multi-monitor setups).
    pub fn apply_physical_rect(hwnd: isize, rect: [i32; 4]) {
        let h = hwnd as HWND;
        if unsafe { IsZoomed(h) != 0 || IsIconic(h) != 0 } {
            return;
        }
        let [l, t, r, b] = rect;
        if !is_rect_on_any_monitor(l, t, r, b) {
            return;
        }
        let w = (r - l).max(320);
        let h_px = (b - t).max(200);
        unsafe {
            SetWindowPos(
                h,
                ptr::null_mut(),
                l,
                t,
                w,
                h_px,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn detect_windows_lang() -> Option<Lang> {
        let ui_lang = unsafe { GetUserDefaultUILanguage() };
        if let Some(lang) = Lang::from_win32_langid(ui_lang) {
            return Some(lang);
        }
        let mut buf = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if len > 1 {
            let s = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
            return Lang::from_locale_str(&s);
        }
        None
    }

    /// Moves `path` **strictly** to the Windows Recycle Bin using `IFileOperation` with
    /// `FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOF_ALLOWUNDO` and a fail-closed
    /// `IFileOperationProgressSink` whose `PreDeleteItem` aborts with `E_ABORT` if
    /// `TSF_DELETE_RECYCLE_IF_POSSIBLE` is not set.
    ///
    /// Guarantees the file is **never** permanently deleted — even if the Recycle Bin is
    /// disabled (`NukeOnDelete`), the file exceeds the volume's Recycle Bin capacity,
    /// or the file resides on a network share or removable drive.
    pub fn move_to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
        use crate::i18n::tr;
        use std::os::windows::ffi::OsStrExt;
        use std::path::PathBuf;
        use std::sync::atomic::AtomicI32;
        use std::sync::Arc;
        use std::time::Duration;
        use windows::core::{implement, Error as WinError, HRESULT, PCWSTR};
        use windows::Win32::Foundation::{E_ABORT, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::{
            FileOperation, IFileOperation, IFileOperationProgressSink,
            IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
            FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
            FOF_NOERRORUI, FOF_SILENT, TSF_DELETE_RECYCLE_IF_POSSIBLE,
        };
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

        const DRIVE_FIXED: u32 = 3;
        const COPYENGINE_E_SHARING_VIOLATION_SRC: i32 = 0x8027_000Au32 as i32;
        const COPYENGINE_E_SHARING_VIOLATION_DEST: i32 = 0x8027_000Bu32 as i32;
        const COPYENGINE_E_RECYCLE_SIZE_TOO_BIG: i32 = 0x8027_003Au32 as i32;
        const COPYENGINE_E_RECYCLE_BIN_NOT_FOUND: i32 = 0x8027_003Bu32 as i32;
        const COPYENGINE_E_RECYCLE_FORCE_NUKE: i32 = 0x8027_003Cu32 as i32;
        const HRESULT_ERROR_SHARING_VIOLATION: i32 = 0x8007_0020u32 as i32;
        const HRESULT_ERROR_LOCK_VIOLATION: i32 = 0x8007_0021u32 as i32;
        const HRESULT_E_ACCESSDENIED: i32 = 0x8007_0005u32 as i32;

        #[implement(IFileOperationProgressSink)]
        struct RecycleOnlySink {
            refused_permanent: Arc<AtomicBool>,
            recycled_receipt: Arc<AtomicBool>,
            post_hr: Arc<AtomicI32>,
        }

        #[allow(non_snake_case)]
        impl IFileOperationProgressSink_Impl for RecycleOnlySink_Impl {
            fn StartOperations(&self) -> windows_core::Result<()> {
                Ok(())
            }
            fn FinishOperations(&self, _hrresult: HRESULT) -> windows_core::Result<()> {
                Ok(())
            }
            fn PreRenameItem(
                &self,
                _dwflags: u32,
                _psiitem: Option<&IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows_core::Result<()> {
                Err(WinError::from(E_ABORT))
            }
            fn PostRenameItem(
                &self,
                _dwflags: u32,
                _psiitem: Option<&IShellItem>,
                _psznewname: &PCWSTR,
                _hrrename: HRESULT,
                _psinewlycreated: Option<&IShellItem>,
            ) -> windows_core::Result<()> {
                Ok(())
            }
            fn PreMoveItem(
                &self,
                _dwflags: u32,
                _psiitem: Option<&IShellItem>,
                _psidestinationfolder: Option<&IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows_core::Result<()> {
                Err(WinError::from(E_ABORT))
            }
            fn PostMoveItem(
                &self,
                _dwflags: u32,
                _psiitem: Option<&IShellItem>,
                _psidestinationfolder: Option<&IShellItem>,
                _psznewname: &PCWSTR,
                _hrmove: HRESULT,
                _psinewlycreated: Option<&IShellItem>,
            ) -> windows_core::Result<()> {
                Ok(())
            }
            fn PreCopyItem(
                &self,
                _dwflags: u32,
                _psiitem: Option<&IShellItem>,
                _psidestinationfolder: Option<&IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows_core::Result<()> {
                Err(WinError::from(E_ABORT))
            }
            fn PostCopyItem(
                &self,
                _dwflags: u32,
                _psiitem: Option<&IShellItem>,
                _psidestinationfolder: Option<&IShellItem>,
                _psznewname: &PCWSTR,
                _hrcopy: HRESULT,
                _psinewlycreated: Option<&IShellItem>,
            ) -> windows_core::Result<()> {
                Ok(())
            }
            fn PreDeleteItem(
                &self,
                dwflags: u32,
                _psiitem: Option<&IShellItem>,
            ) -> windows_core::Result<()> {
                // Fail-closed: abort BEFORE Windows unlinks anything if Recycle Bin will not be used.
                if (dwflags & (TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32)) == 0 {
                    self.refused_permanent.store(true, Ordering::Release);
                    return Err(WinError::from(E_ABORT));
                }
                Ok(())
            }
            fn PostDeleteItem(
                &self,
                _dwflags: u32,
                _psiitem: Option<&IShellItem>,
                hrdelete: HRESULT,
                psinewlycreated: Option<&IShellItem>,
            ) -> windows_core::Result<()> {
                self.post_hr.store(hrdelete.0, Ordering::Release);
                if psinewlycreated.is_some() {
                    self.recycled_receipt.store(true, Ordering::Release);
                }
                Ok(())
            }
            fn PreNewItem(
                &self,
                _dwflags: u32,
                _psidestinationfolder: Option<&IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows_core::Result<()> {
                Err(WinError::from(E_ABORT))
            }
            fn PostNewItem(
                &self,
                _dwflags: u32,
                _psidestinationfolder: Option<&IShellItem>,
                _psznewname: &PCWSTR,
                _psztemplatename: &PCWSTR,
                _dwfileattributes: u32,
                _hrnew: HRESULT,
                _psinewitem: Option<&IShellItem>,
            ) -> windows_core::Result<()> {
                Ok(())
            }
            fn UpdateProgress(
                &self,
                _iworktotal: u32,
                _iworksofar: u32,
            ) -> windows_core::Result<()> {
                Ok(())
            }
            fn ResetTimer(&self) -> windows_core::Result<()> {
                Ok(())
            }
            fn PauseTimer(&self) -> windows_core::Result<()> {
                Ok(())
            }
            fn ResumeTimer(&self) -> windows_core::Result<()> {
                Ok(())
            }
        }

        fn run_on_sta(clean_path: &std::path::Path) -> Result<(), String> {
            let s = tr();
            let hr_com = unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
            };
            let need_uninit = hr_com == S_OK || hr_com == S_FALSE;
            if !need_uninit && hr_com != RPC_E_CHANGED_MODE {
                return Err(format!("{} (COM 0x{:08X})", s.err_delete_failed, hr_com.0 as u32));
            }
            struct ComGuard(bool);
            impl Drop for ComGuard {
                fn drop(&mut self) {
                    if self.0 {
                        unsafe { CoUninitialize() };
                    }
                }
            }
            let _com_guard = ComGuard(need_uninit);

            let wide_path: Vec<u16> = clean_path
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect();

            let mut last_hr: i32 = 0;
            for attempt in 0..8 {
                let refused = Arc::new(AtomicBool::new(false));
                let receipt = Arc::new(AtomicBool::new(false));
                let post_hr = Arc::new(AtomicI32::new(0));

                let file_op: IFileOperation = unsafe {
                    CoCreateInstance(&FileOperation, None, CLSCTX_ALL)
                }
                .map_err(|e| format!("{}: {e}", s.err_delete_failed))?;

                let flags = FOF_ALLOWUNDO
                    | FOF_NOCONFIRMATION
                    | FOF_NOERRORUI
                    | FOF_SILENT
                    | FOFX_RECYCLEONDELETE
                    | FOFX_ADDUNDORECORD;
                unsafe { file_op.SetOperationFlags(flags) }
                    .map_err(|e| format!("{}: {e}", s.err_delete_failed))?;

                let item: IShellItem = unsafe {
                    SHCreateItemFromParsingName(PCWSTR(wide_path.as_ptr()), None)
                }
                .map_err(|e| format!("{}: {e}", s.err_delete_failed))?;

                let sink: IFileOperationProgressSink = RecycleOnlySink {
                    refused_permanent: Arc::clone(&refused),
                    recycled_receipt: Arc::clone(&receipt),
                    post_hr: Arc::clone(&post_hr),
                }
                .into();

                unsafe { file_op.DeleteItem(&item, &sink) }
                    .map_err(|e| format!("{}: {e}", s.err_delete_failed))?;

                let perform_res = unsafe { file_op.PerformOperations() };
                let aborted = unsafe { file_op.GetAnyOperationsAborted() }
                    .map(|b| b.as_bool())
                    .unwrap_or(false);

                if refused.load(Ordering::Acquire) {
                    return Err(s.err_recycle_bin_unavailable.into());
                }

                if perform_res.is_ok()
                    && !aborted
                    && receipt.load(Ordering::Acquire)
                    && !clean_path.exists()
                {
                    return Ok(());
                }

                let hr = perform_res
                    .err()
                    .map(|e| e.code().0)
                    .filter(|&c| c != 0)
                    .unwrap_or_else(|| post_hr.load(Ordering::Acquire));

                if matches!(
                    hr,
                    COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
                        | COPYENGINE_E_RECYCLE_BIN_NOT_FOUND
                        | COPYENGINE_E_RECYCLE_FORCE_NUKE
                ) {
                    return Err(s.err_recycle_bin_unavailable.into());
                }

                last_hr = hr;
                let transient = matches!(
                    hr,
                    COPYENGINE_E_SHARING_VIOLATION_SRC
                        | COPYENGINE_E_SHARING_VIOLATION_DEST
                        | HRESULT_ERROR_SHARING_VIOLATION
                        | HRESULT_ERROR_LOCK_VIOLATION
                        | HRESULT_E_ACCESSDENIED
                );
                if transient && attempt < 7 {
                    std::thread::sleep(Duration::from_millis(45));
                    continue;
                }
                break;
            }

            Err(format!("{} (0x{:08X})", s.err_delete_failed, last_hr as u32))
        }

        let s = tr();
        if !path.exists() {
            return Err(format!("{}: {}", s.err_file_not_found, path.display()));
        }

        // Resolve absolute path and strip any `\\?\` verbatim prefix (`SHCreateItemFromParsingName`
        // expects a normal Win32 path for Shell Recycle Bin routing).
        let abs = if path.is_relative() {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        } else {
            path.to_path_buf()
        };
        let raw_str = abs.to_string_lossy();
        let clean_path = if let Some(stripped) = raw_str.strip_prefix(r"\\?\") {
            PathBuf::from(stripped)
        } else {
            abs
        };

        // Fast fail-closed pre-check: only fixed local volumes (`C:\`, `D:\`, ...) have a Recycle Bin.
        let clean_str = clean_path.to_string_lossy();
        let bytes = clean_str.as_bytes();
        if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
            return Err(s.err_recycle_bin_unavailable.into());
        }
        let root_str = format!("{}:\\", bytes[0] as char);
        let root_wide: Vec<u16> = root_str.encode_utf16().chain(Some(0)).collect();
        if unsafe { GetDriveTypeW(root_wide.as_ptr()) } != DRIVE_FIXED {
            return Err(s.err_recycle_bin_unavailable.into());
        }

        // If the calling thread is already initialized as MTA (`RPC_E_CHANGED_MODE`), hop to a
        // fresh STA helper thread since Shell `IFileOperation` requires an STA apartment.
        let probe = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
        };
        if probe == RPC_E_CHANGED_MODE {
            let owned = clean_path.clone();
            return std::thread::Builder::new()
                .name("recycle-bin-sta".into())
                .spawn(move || run_on_sta(&owned))
                .map_err(|e| format!("{}: {e}", s.err_delete_failed))?
                .join()
                .unwrap_or_else(|_| Err(s.err_delete_failed.into()));
        }
        if probe == S_OK || probe == S_FALSE {
            unsafe { CoUninitialize() };
        }
        run_on_sta(&clean_path)
    }

    unsafe extern "system" fn custom_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let st = state();
        let orig = st.orig_wndproc.load(Ordering::Acquire);
        let call_orig = |h, m, w, l| -> LRESULT {
            if orig != 0 {
                let proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
                    std::mem::transmute(orig);
                CallWindowProcW(Some(proc), h, m, w, l)
            } else {
                DefWindowProcW(h, m, w, l)
            }
        };

        match msg {
            WM_NCDESTROY => {
                if orig != 0 {
                    SetWindowLongPtrW(hwnd, GWLP_WNDPROC, orig);
                    st.orig_wndproc.store(0, Ordering::Release);
                }
                return call_orig(hwnd, msg, wparam, lparam);
            }

            WM_NCCALCSIZE => {
                if wparam != 0 && lparam != 0 {
                    let is_fs = st.is_fullscreen.load(Ordering::Acquire);
                    if !is_fs && IsZoomed(hwnd) != 0 {
                        let dpi = window_dpi(hwnd);
                        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                        let fx = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad;
                        let fy = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad;
                        let params = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                        params.rgrc[0].left += fx;
                        params.rgrc[0].right -= fx;
                        params.rgrc[0].top += fy;
                        params.rgrc[0].bottom -= fy;

                        // If the Windows taskbar is set to auto-hide (work area == full monitor),
                        // leave a 1px edge gap so hovering the bottom edge reveals the taskbar.
                        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        if !hmon.is_null() {
                            let mut mi: MONITORINFO = std::mem::zeroed();
                            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                            if GetMonitorInfoW(hmon, &mut mi) != 0
                                && mi.rcWork.left == mi.rcMonitor.left
                                && mi.rcWork.top == mi.rcMonitor.top
                                && mi.rcWork.right == mi.rcMonitor.right
                                && mi.rcWork.bottom == mi.rcMonitor.bottom
                            {
                                params.rgrc[0].bottom -= 1;
                            }
                        }
                    }
                    return 0;
                }
            }

            WM_NCHITTEST => {
                if st.is_fullscreen.load(Ordering::Acquire) {
                    return HTCLIENT as LRESULT;
                }

                let screen_x = (lparam & 0xFFFF) as i16 as i32;
                let screen_y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT {
                    x: screen_x,
                    y: screen_y,
                };
                if ScreenToClient(hwnd, &mut pt) == 0 {
                    return call_orig(hwnd, msg, wparam, lparam);
                }
                let mut client_rc: RECT = std::mem::zeroed();
                if GetClientRect(hwnd, &mut client_rc) == 0 {
                    return call_orig(hwnd, msg, wparam, lparam);
                }

                let cx = pt.x;
                let cy = pt.y;
                let cw = client_rc.right;
                let ch = client_rc.bottom;

                if cx < 0 || cy < 0 || cx >= cw || cy >= ch {
                    return call_orig(hwnd, msg, wparam, lparam);
                }

                let scale = window_dpi(hwnd) as f32 / 96.0;
                let btn_w = (TOP_BTN_W_LOGICAL * scale).round() as i32;
                let btn_h = (TOP_BTN_H_LOGICAL * scale).round() as i32;
                let disabled = st.disable_nc.load(Ordering::Acquire);
                let maximized = IsZoomed(hwnd) != 0;

                // Native resize borders when windowed (including thin 4px top/top-right resize lip
                // above `─ □ ×` just like native Windows 11 apps; disabled when maximized so `×`
                // extends to the exact corner pixel for Fitts's law).
                if !maximized && !disabled {
                    let b = (RESIZE_BORDER_LOGICAL * scale).round().max(5.0) as i32;
                    let lip = (TOP_RESIZE_LIP_LOGICAL * scale).round().max(4.0) as i32;
                    let left = cx < b;
                    let right = if cy < btn_h {
                        cx >= cw - lip
                    } else {
                        cx >= cw - b
                    };
                    let top = cy < lip;
                    let bottom = cy >= ch - b;

                    let hit = match (left, right, top, bottom) {
                        (true, _, true, _) => Some(HTTOPLEFT),
                        (_, true, true, _) => Some(HTTOPRIGHT),
                        (true, _, _, true) => Some(HTBOTTOMLEFT),
                        (_, true, _, true) => Some(HTBOTTOMRIGHT),
                        (true, _, _, _) => Some(HTLEFT),
                        (_, true, _, _) => Some(HTRIGHT),
                        (_, _, true, _) => Some(HTTOP),
                        (_, _, _, true) => Some(HTBOTTOM),
                        _ => None,
                    };
                    if let Some(h) = hit {
                        return h as LRESULT;
                    }
                }

                // Top-right 3 window buttons (`─ □ ×`):
                // - Maximize returns `HTMAXBUTTON` so Windows 11 shows native Snap Layouts!
                // - Close & Minimize stay `HTCLIENT` (handled smoothly by egui)
                if cy < btn_h && cx >= cw - btn_w * 3 {
                    if !disabled && cx >= cw - btn_w * 2 && cx < cw - btn_w {
                        return HTMAXBUTTON as LRESULT;
                    }
                    return HTCLIENT as LRESULT;
                }

                // Invisible top drag strip -> native HTCAPTION (Aero Snap, double-click max, system menu).
                if !disabled && cy < btn_h && cx < cw - btn_w * 3 {
                    return HTCAPTION as LRESULT;
                }

                return HTCLIENT as LRESULT;
            }

            WM_NCMOUSEMOVE => {
                if wparam == HTMAXBUTTON as usize {
                    let was_hovered = st.nc_max_hovered.swap(true, Ordering::AcqRel);
                    if !st.nc_tracking.swap(true, Ordering::AcqRel) {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_NONCLIENT | TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut tme);
                    }
                    if !was_hovered {
                        wake_ui();
                    }
                } else if st.nc_max_hovered.swap(false, Ordering::AcqRel) {
                    st.nc_max_pressed.store(false, Ordering::Release);
                    wake_ui();
                }
            }

            WM_NCMOUSELEAVE => {
                st.nc_tracking.store(false, Ordering::Release);
                st.nc_max_pressed.store(false, Ordering::Release);
                if st.nc_max_hovered.swap(false, Ordering::AcqRel) {
                    wake_ui();
                }
            }

            WM_MOUSEMOVE => {
                if st.nc_max_hovered.swap(false, Ordering::AcqRel) {
                    st.nc_tracking.store(false, Ordering::Release);
                    st.nc_max_pressed.store(false, Ordering::Release);
                    wake_ui();
                }
            }

            WM_NCPAINT => {
                // DWM renders Win11 rounded borders and shadows out-of-process; suppress legacy
                // GDI non-client painting so WS_CAPTION never flickers over the OpenGL canvas.
                return 0;
            }

            WM_NCACTIVATE => {
                // Pass lParam = -1 when not iconic per MSDN so activation state updates without GDI repaint.
                if IsIconic(hwnd) == 0 {
                    return call_orig(hwnd, msg, wparam, -1);
                }
            }

            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                if wparam == HTMAXBUTTON as usize && !st.disable_nc.load(Ordering::Acquire) {
                    st.nc_max_pressed.store(true, Ordering::Release);
                    wake_ui();
                    // Suppress legacy Win32 non-client button press repainting over OpenGL.
                    return 0;
                }
            }

            WM_NCLBUTTONUP => {
                if wparam == HTMAXBUTTON as usize && !st.disable_nc.load(Ordering::Acquire) {
                    if st.nc_max_pressed.swap(false, Ordering::AcqRel) {
                        let cmd = if IsZoomed(hwnd) != 0 {
                            SW_RESTORE
                        } else {
                            SW_MAXIMIZE
                        };
                        ShowWindow(hwnd, cmd);
                    }
                    wake_ui();
                    return 0;
                }
            }

            WM_APPCOMMAND => {
                let cmd = ((lparam as usize >> 16) & 0x0FFF) as u32;
                let ev = match cmd {
                    APPCOMMAND_MEDIA_PLAY_PAUSE => Some(MediaKeyEvent::PlayPause),
                    APPCOMMAND_MEDIA_PLAY => Some(MediaKeyEvent::Play),
                    APPCOMMAND_MEDIA_PAUSE => Some(MediaKeyEvent::Pause),
                    APPCOMMAND_MEDIA_NEXTTRACK => Some(MediaKeyEvent::NextTrack),
                    APPCOMMAND_MEDIA_PREVIOUSTRACK => Some(MediaKeyEvent::PrevTrack),
                    _ => None,
                };
                if let Some(ev) = ev {
                    if let Ok(mut q) = st.media_events.lock() {
                        q.push(ev);
                    }
                    wake_ui();
                    return 1;
                }
            }

            _ => {}
        }

        call_orig(hwnd, msg, wparam, lparam)
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
pub fn set_prevent_sleep(_prevent: bool) {}

#[cfg(not(windows))]
pub fn is_nc_max_hovered() -> bool {
    false
}

#[cfg(not(windows))]
pub fn take_media_events() -> Vec<MediaKeyEvent> {
    Vec::new()
}

/// Moves `path` to the user's FreeDesktop Trash (`$XDG_DATA_HOME/Trash` or `$HOME/.local/share/Trash`),
/// never permanently unlinking the file.
#[cfg(not(windows))]
pub fn move_to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
    use crate::i18n::tr;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    let s = tr();
    if !path.exists() {
        return Err(format!("{}: {}", s.err_file_not_found, path.display()));
    }

    let trash_root = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share"))
        })
        .ok_or_else(|| s.err_recycle_bin_unavailable.to_string())?
        .join("Trash");

    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    std::fs::create_dir_all(&files_dir)
        .and_then(|_| std::fs::create_dir_all(&info_dir))
        .map_err(|e| format!("{}: {e}", s.err_delete_failed))?;

    let base_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "deleted_video".into());
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut target_name = base_name.clone();
    if files_dir.join(&target_name).exists() {
        target_name = format!("{stamp}_{base_name}");
    }

    let abs = if path.is_relative() {
        std::env::current_dir()
            .map(|c| c.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let info_content = format!("[Trash Info]\nPath={}\n", abs.display());
    let _ = std::fs::write(info_dir.join(format!("{target_name}.trashinfo")), info_content);

    let dst = files_dir.join(&target_name);
    if std::fs::rename(path, &dst).is_err() {
        std::fs::copy(path, &dst).map_err(|e| format!("{}: {e}", s.err_delete_failed))?;
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", s.err_delete_failed))?;
    }
    Ok(())
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn recycle_bin_moves_file_into_xdg_trash_with_metadata() {
        let base = std::env::temp_dir().join(format!(
            "konus_trash_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let xdg = base.join("xdg_data");
        std::fs::create_dir_all(&xdg).unwrap();
        let clip = base.join("sample_clip.mp4");
        std::fs::write(&clip, b"fake video bytes").unwrap();

        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        std::env::set_var("XDG_DATA_HOME", &xdg);
        let res = move_to_recycle_bin(&clip);
        match prev_xdg {
            Some(v) => std::env::set_var("XDG_DATA_HOME", v),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }

        assert!(res.is_ok(), "unexpected error: {res:?}");
        assert!(!clip.exists(), "source file should be moved out");
        let trashed = xdg.join("Trash/files/sample_clip.mp4");
        let info = xdg.join("Trash/info/sample_clip.mp4.trashinfo");
        assert!(trashed.is_file(), "file should exist in Trash/files");
        assert_eq!(std::fs::read(&trashed).unwrap(), b"fake video bytes");
        assert!(info.is_file(), ".trashinfo metadata should exist");

        // Missing file must return an error cleanly.
        let missing = PathBuf::from(&clip);
        assert!(move_to_recycle_bin(&missing).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
