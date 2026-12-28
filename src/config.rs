use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_WINDOW_W: f32 = 1280.0;
pub const DEFAULT_WINDOW_H: f32 = 720.0;
pub const MIN_WINDOW_W: f32 = 480.0;
pub const MIN_WINDOW_H: f32 = 300.0;

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "mov", "avi", "webm", "flv", "wmv", "m4v", "ts", "mts", "mpg", "mpeg", "3gp",
    "ogv",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub last_trim_dir: Option<PathBuf>,
    #[serde(default = "default_volume")]
    pub volume: f64,
    #[serde(default)]
    pub window_x: Option<f32>,
    #[serde(default)]
    pub window_y: Option<f32>,
    #[serde(default)]
    pub window_w: Option<f32>,
    #[serde(default)]
    pub window_h: Option<f32>,
    /// DPI-accurate physical screen rect `[left, top, right, bottom]` on Windows.
    #[serde(default)]
    pub window_phys_rect: Option<[i32; 4]>,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default)]
    pub window_fullscreen: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            last_trim_dir: None,
            volume: default_volume(),
            window_x: None,
            window_y: None,
            window_w: None,
            window_h: None,
            window_phys_rect: None,
            window_maximized: false,
            window_fullscreen: false,
        }
    }
}

fn default_volume() -> f64 {
    100.0
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        ProjectDirs::from("com", "Luma", "Luma")
            .map(|dirs| dirs.config_dir().join("config.json"))
    }

    fn legacy_config_paths() -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Some(dirs) = ProjectDirs::from("com", "Kadr", "Kadr") {
            out.push(dirs.config_dir().join("config.json"));
        }
        if let Some(dirs) = ProjectDirs::from("com", "KinoTVPlayer", "kinotv-player") {
            out.push(dirs.config_dir().join("config.json"));
        }
        out
    }

    pub fn load() -> Self {
        let data = Self::config_path()
            .and_then(|p| fs::read_to_string(p).ok())
            .or_else(|| {
                Self::legacy_config_paths()
                    .into_iter()
                    .find_map(|p| fs::read_to_string(p).ok())
            });
        let Some(data) = data else {
            return Self::default();
        };
        let mut cfg: Self = serde_json::from_str(&data).unwrap_or_default();
        cfg.volume = cfg.volume.clamp(0.0, 100.0);
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, &json).is_ok() {
                if fs::rename(&tmp, &path).is_err() {
                    let _ = fs::write(&path, &json);
                    let _ = fs::remove_file(&tmp);
                }
            } else {
                let _ = fs::write(&path, &json);
            }
        }
    }

    /// Returns persisted window inner size clamped to safe bounds, or the default 1280x720.
    pub fn validated_window_size(&self) -> [f32; 2] {
        let w = self
            .window_w
            .filter(|v| v.is_finite() && *v >= MIN_WINDOW_W && *v <= 16384.0)
            .unwrap_or(DEFAULT_WINDOW_W);
        let h = self
            .window_h
            .filter(|v| v.is_finite() && *v >= MIN_WINDOW_H && *v <= 16384.0)
            .unwrap_or(DEFAULT_WINDOW_H);
        [w, h]
    }

    /// Returns persisted logical window position (fallback when physical rect is unavailable).
    pub fn validated_window_pos(&self) -> Option<[f32; 2]> {
        let x = self.window_x.filter(|v| v.is_finite())?;
        let y = self.window_y.filter(|v| v.is_finite())?;
        if !(-32000.0..=32000.0).contains(&x) || !(-32000.0..=32000.0).contains(&y) {
            return None;
        }
        #[cfg(windows)]
        {
            // When `window_phys_rect` is present, Windows placement uses physical coordinates directly.
            if self.validated_phys_rect().is_some() {
                return None;
            }
            let [w, h] = self.validated_window_size();
            if !crate::win32::is_rect_on_any_monitor(
                x as i32,
                y as i32,
                (x + w) as i32,
                (y + h) as i32,
            ) {
                return None;
            }
        }
        Some([x, y])
    }

    /// Returns DPI-exact physical screen rect `[left, top, right, bottom]` if valid and visible on a monitor.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn validated_phys_rect(&self) -> Option<[i32; 4]> {
        let [l, t, r, b] = self.window_phys_rect?;
        let w = r.saturating_sub(l);
        let h = b.saturating_sub(t);
        if !(320..=16384).contains(&w) || !(200..=16384).contains(&h) {
            return None;
        }
        if !(-32000..=32000).contains(&l) || !(-32000..=32000).contains(&t) {
            return None;
        }
        #[cfg(windows)]
        {
            if !crate::win32::is_rect_on_any_monitor(l, t, r, b) {
                return None;
            }
        }
        Some([l, t, r, b])
    }

    /// Returns the preferred initial directory for the Save As dialog.
    pub fn preferred_trim_dir(&self, source_path: &Path) -> Option<PathBuf> {
        if let Some(dir) = &self.last_trim_dir {
            if dir.is_dir() {
                return Some(dir.clone());
            }
        }
        source_path.parent().map(Path::to_path_buf)
    }

    pub fn remember_trim_dir(&mut self, output_path: &Path) {
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                self.last_trim_dir = Some(parent.to_path_buf());
                self.save();
            }
        }
    }
}

/// Returns true if `path` has a supported video file extension (case-insensitive).
pub fn is_supported_video(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    VIDEO_EXTENSIONS.iter().any(|&v| v.eq_ignore_ascii_case(ext))
}

/// Windows Explorer-style case-insensitive natural comparison (`clip 2.mp4` < `clip 10.mp4`).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();

    while let (Some(&ca), Some(&cb)) = (ia.peek(), ib.peek()) {
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let mut sa = String::new();
            while let Some(&c) = ia.peek() {
                if c.is_ascii_digit() {
                    sa.push(c);
                    ia.next();
                } else {
                    break;
                }
            }
            let mut sb = String::new();
            while let Some(&c) = ib.peek() {
                if c.is_ascii_digit() {
                    sb.push(c);
                    ib.next();
                } else {
                    break;
                }
            }
            let ta = sa.trim_start_matches('0');
            let tb = sb.trim_start_matches('0');
            let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
            if ord != Ordering::Equal {
                return ord;
            }
            let len_ord = sa.len().cmp(&sb.len());
            if len_ord != Ordering::Equal {
                return len_ord;
            }
        } else {
            let la = ca.to_lowercase().next().unwrap_or(ca);
            let lb = cb.to_lowercase().next().unwrap_or(cb);
            let ord = la.cmp(&lb);
            if ord != Ordering::Equal {
                return ord;
            }
            ia.next();
            ib.next();
        }
    }

    ia.peek().is_some().cmp(&ib.peek().is_some())
}

fn same_filename(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if a == b {
        return true;
    }
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .to_lowercase()
            == b.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Fast single-pass sibling video discovery using `DirEntry::file_type()` (zero per-file `stat`
/// or `canonicalize` syscalls, staying sub-millisecond even in 2000-clip capture folders).
pub fn list_sibling_videos(current_path: &Path) -> (Vec<PathBuf>, Option<usize>) {
    let Some(dir) = current_path.parent() else {
        return (Vec::new(), None);
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return (Vec::new(), None);
    };

    let mut videos: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name_os = entry.file_name();
        let path_for_ext = Path::new(&name_os);
        if !is_supported_video(path_for_ext) {
            continue;
        }
        let is_file = match entry.file_type() {
            Ok(ft) if ft.is_file() => true,
            Ok(ft) if ft.is_symlink() => entry.path().is_file(),
            _ => false,
        };
        if is_file {
            let sort_name = name_os.to_string_lossy().into_owned();
            videos.push((sort_name, entry.path()));
        }
    }

    videos.sort_by(|a, b| natural_cmp(&a.0, &b.0));

    let cur_name = current_path.file_name();
    let idx = cur_name.and_then(|target| {
        videos.iter().position(|(_, p)| {
            p.file_name()
                .map(|n| same_filename(n, target))
                .unwrap_or(false)
        })
    });

    let paths = videos.into_iter().map(|(_, p)| p).collect();
    (paths, idx)
}

/// Extracts the display filename WITHOUT extension.
pub fn display_title_without_ext(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| path.file_name().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// Builds the default Save As filename for a trimmed clip:
/// `<Original stem> - Trim.<original extension>`
pub fn default_trim_filename(source_path: &Path) -> String {
    let stem = display_title_without_ext(source_path);
    match source_path.extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.is_empty() => format!("{stem} - Trim.{ext}"),
        _ => format!("{stem} - Trim"),
    }
}

/// Ensures the trim output path carries a recognized video container extension, appending
/// the source file's extension if missing (correctly handling dotted ShadowPlay stems like
/// `Counter-strike 2 2026.12.07 - 00.10.11.02.DVR - Trim`).
pub fn ensure_output_extension(source_path: &Path, output_path: PathBuf) -> PathBuf {
    if is_supported_video(&output_path) {
        return output_path;
    }
    if let Some(src_ext) = source_path.extension() {
        if !src_ext.is_empty() {
            let mut os = output_path.into_os_string();
            os.push(".");
            os.push(src_ext);
            return PathBuf::from(os);
        }
    }
    output_path
}

/// Returns true if two paths refer to the same file on disk.
pub fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

/// Formats seconds as `H:MM:SS` matching Windows Movies & TV style (`0:00:00`, `0:02:30`, `1:05:12`).
pub fn format_time(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds.floor() as u64
    } else {
        0
    };
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h}:{m:02}:{s:02}")
}

/// Formats seconds with two decimal places (`H:MM:SS.cc`) for precise timeline/trim tooltips.
pub fn format_time_precise(seconds: f64) -> String {
    let total_cs = if seconds.is_finite() && seconds > 0.0 {
        (seconds * 100.0).round() as u64
    } else {
        0
    };
    let cs = total_cs % 100;
    let total_sec = total_cs / 100;
    let h = total_sec / 3600;
    let m = (total_sec % 3600) / 60;
    let s = total_sec % 60;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_strips_only_last_extension() {
        let p = Path::new("C:/Videos/Counter-strike 2 2026.12.07 - 00.10.11.02.DVR.mp4");
        assert_eq!(
            display_title_without_ext(p),
            "Counter-strike 2 2026.12.07 - 00.10.11.02.DVR"
        );
    }

    #[test]
    fn default_trim_name_matches_spec() {
        let p = Path::new("D:/Clips/Counter-strike 2 2026.12.07 - 00.10.11.02.DVR.mp4");
        assert_eq!(
            default_trim_filename(p),
            "Counter-strike 2 2026.12.07 - 00.10.11.02.DVR - Trim.mp4"
        );
    }

    #[test]
    fn default_trim_name_without_extension() {
        let p = Path::new("D:/Clips/myvideo");
        assert_eq!(default_trim_filename(p), "myvideo - Trim");
    }

    #[test]
    fn ensure_output_extension_appends_when_missing() {
        let src = Path::new("D:/Clips/game.mkv");
        assert_eq!(
            ensure_output_extension(src, PathBuf::from("D:/Out/my_trim")),
            PathBuf::from("D:/Out/my_trim.mkv")
        );
        assert_eq!(
            ensure_output_extension(src, PathBuf::from("D:/Out/my_trim.mp4")),
            PathBuf::from("D:/Out/my_trim.mp4")
        );
    }

    #[test]
    fn default_config_has_full_volume_and_defaults() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.volume, 100.0);
        assert!(cfg.last_trim_dir.is_none());
        assert_eq!(cfg.validated_window_size(), [1280.0, 720.0]);
        assert!(!cfg.window_maximized);
        assert!(cfg.window_phys_rect.is_none());
    }

    #[test]
    fn config_deserializes_legacy_json_without_window_fields() {
        let json = r#"{"last_trim_dir": null, "volume": 75.0}"#;
        let cfg: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.volume, 75.0);
        assert_eq!(cfg.validated_window_size(), [1280.0, 720.0]);
        assert!(!cfg.window_maximized);
    }

    #[test]
    fn format_time_movies_tv_style() {
        assert_eq!(format_time(0.0), "0:00:00");
        assert_eq!(format_time(-5.0), "0:00:00");
        assert_eq!(format_time(f64::NAN), "0:00:00");
        assert_eq!(format_time(150.9), "0:02:30");
        assert_eq!(format_time(3912.0), "1:05:12");
    }

    #[test]
    fn format_time_precise_two_decimals_and_rollover() {
        assert_eq!(format_time_precise(0.0), "0:00:00.00");
        assert_eq!(format_time_precise(-1.5), "0:00:00.00");
        assert_eq!(format_time_precise(f64::NAN), "0:00:00.00");
        assert_eq!(format_time_precise(5.25), "0:00:05.25");
        assert_eq!(format_time_precise(59.996), "0:01:00.00");
        assert_eq!(format_time_precise(150.474), "0:02:30.47");
        assert_eq!(format_time_precise(3912.08), "1:05:12.08");
    }

    #[test]
    fn natural_sort_and_sibling_video_discovery() {
        assert_eq!(natural_cmp("clip 2.mp4", "clip 10.mp4"), Ordering::Less);
        assert_eq!(natural_cmp("Clip_A.mkv", "clip_b.mkv"), Ordering::Less);

        let dir = std::env::temp_dir().join(format!("luma_siblings_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let v1 = dir.join("clip 2.mp4");
        let v2 = dir.join("clip 10.MKV");
        let txt = dir.join("notes.txt");
        fs::write(&v1, b"a").unwrap();
        fs::write(&v2, b"b").unwrap();
        fs::write(&txt, b"c").unwrap();

        let (list, idx) = list_sibling_videos(&v1);
        assert_eq!(list.len(), 2);
        assert_eq!(idx, Some(0));
        assert!(list[0].ends_with("clip 2.mp4"));
        assert!(list[1].ends_with("clip 10.MKV"));

        let _ = fs::remove_dir_all(&dir);
    }
}
