use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    ERROR_DELETE_PENDING, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GetLastError,
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileStandardInfo,
    GetFileAttributesW, GetFileInformationByHandleEx, INVALID_FILE_ATTRIBUTES,
};

/// Opens a file for reading in a non-locking mode.
/// On Windows, sets `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`
/// so Windows Explorer can delete the file immediately while it is playing.
pub fn open_unlocked(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);

    #[cfg(windows)]
    {
        opts.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
    }

    opts.open(path)
}

/// Checks whether an already-open Windows handle has `DeletePending` set by NTFS.
#[cfg(windows)]
fn is_handle_delete_pending(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    let mut info: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            &mut info as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    ok != 0 && info.DeletePending != 0
}

/// Checks whether the given file path has been deleted from disk.
/// On Windows, returns `true` for `ERROR_FILE_NOT_FOUND`, `ERROR_PATH_NOT_FOUND`,
/// and `ERROR_DELETE_PENDING` (handles both Shift+Delete and moving to the Recycle Bin).
pub fn is_file_deleted(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            let err = unsafe { GetLastError() };
            return err == ERROR_FILE_NOT_FOUND
                || err == ERROR_PATH_NOT_FOUND
                || err == ERROR_DELETE_PENDING;
        }
        false
    }

    #[cfg(not(windows))]
    {
        match std::fs::metadata(path) {
            Ok(_) => false,
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        }
    }
}

/// Monitors the currently open video file on a lightweight background thread.
/// Uses a `Condvar` wait so stopping/switching videos joins immediately (<0.1 ms)
/// with zero UI stutter.
pub struct FileDeletionWatcher {
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl FileDeletionWatcher {
    pub fn start<F>(path: PathBuf, poll_interval: Duration, on_deleted: F) -> Self
    where
        F: FnOnce() + Send + 'static,
    {
        let stop_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let signal_thread = Arc::clone(&stop_signal);

        #[cfg(windows)]
        let watch_file = open_unlocked(&path).ok();

        let handle = thread::Builder::new()
            .name("file-watch".into())
            .spawn(move || {
                let (lock, cvar) = &*signal_thread;
                loop {
                    {
                        let stopped = lock.lock().unwrap();
                        if *stopped {
                            return;
                        }
                    }

                    #[cfg(windows)]
                    if let Some(ref wf) = watch_file {
                        if is_handle_delete_pending(wf) {
                            on_deleted();
                            return;
                        }
                    }
                    if is_file_deleted(&path) {
                        on_deleted();
                        return;
                    }

                    let guard = lock.lock().unwrap();
                    if *guard {
                        return;
                    }
                    let (guard, _) = cvar.wait_timeout(guard, poll_interval).unwrap();
                    if *guard {
                        return;
                    }
                }
            })
            .ok();

        Self {
            stop_signal,
            handle,
        }
    }

    pub fn stop(&mut self) {
        let (lock, cvar) = &*self.stop_signal;
        if let Ok(mut stopped) = lock.lock() {
            *stopped = true;
            cvar.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for FileDeletionWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::mpsc;
    use std::time::Instant;

    #[test]
    fn unlocked_open_allows_deleting_while_open() {
        let dir = std::env::temp_dir().join(format!("konus_watch_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join("sample.bin");
        std::fs::write(&file_path, b"hello video bytes").unwrap();

        let mut f = open_unlocked(&file_path).unwrap();
        let (tx, rx) = mpsc::channel();
        let _watcher = FileDeletionWatcher::start(
            file_path.clone(),
            Duration::from_millis(30),
            move || {
                let _ = tx.send(true);
            },
        );

        assert!(!is_file_deleted(&file_path));

        std::fs::remove_file(&file_path).unwrap();

        let detected = rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
        assert!(detected, "watcher should detect deleted file promptly");
        assert!(is_file_deleted(&file_path));

        let mut buf = String::new();
        f.read_to_string(&mut buf).unwrap();
        assert_eq!(buf, "hello video bytes");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watcher_stops_promptly_without_waiting_full_poll_interval() {
        let dir = std::env::temp_dir().join(format!("konus_watch_faststop_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join("stay.bin");
        std::fs::write(&file_path, b"stay").unwrap();

        let mut watcher = FileDeletionWatcher::start(
            file_path.clone(),
            Duration::from_secs(5),
            || {},
        );
        thread::sleep(Duration::from_millis(15));
        let t0 = Instant::now();
        watcher.stop();
        assert!(
            t0.elapsed() < Duration::from_millis(200),
            "stop() blocked for {:?}",
            t0.elapsed()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
