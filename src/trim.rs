use crate::config::{ensure_output_extension, paths_refer_to_same_file};
use crate::i18n::tr;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrimOutcome {
    Success(PathBuf),
    Cancelled,
    Error(String),
}

/// Maps a target video file extension to its explicit FFmpeg muxer format name.
/// This allows writing to a `.konus_tmp` filename so Windows Explorer's thumbnail extractor
/// (`dllhost.exe`) and media indexers never lock the temporary file before atomic rename.
pub fn ffmpeg_muxer_for_ext(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => Some("mp4"),
        "mov" => Some("mov"),
        "mkv" => Some("matroska"),
        "webm" => Some("webm"),
        "avi" => Some("avi"),
        "flv" => Some("flv"),
        "ts" | "mts" => Some("mpegts"),
        "mpg" | "mpeg" => Some("mpeg"),
        "wmv" => Some("asf"),
        "ogv" => Some("ogg"),
        "3gp" => Some("3gp"),
        _ => None,
    }
}

/// Locates `ffmpeg` executable next to the running binary, inside a `lib/` subfolder, or on `PATH`.
pub fn find_ffmpeg() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(dir) = exe_path.parent() {
            let direct = dir.join(exe_name);
            if direct.is_file() {
                return Some(direct);
            }
            let in_lib = dir.join("lib").join(exe_name);
            if in_lib.is_file() {
                return Some(in_lib);
            }
            let in_bin = dir.join("bin").join(exe_name);
            if in_bin.is_file() {
                return Some(in_bin);
            }
        }
    }

    let mut cmd = Command::new(exe_name);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if cmd.status().map(|s| s.success()).unwrap_or(false) {
        return Some(PathBuf::from(exe_name));
    }

    None
}

/// Builds the ffmpeg argument list for fast, lossless trimming that preserves
/// all real video streams (excluding embedded `attached_pic` thumbnails) and
/// all audio tracks separately without re-encoding or mixing down.
/// - Emits `-progress` updates every 50 ms (`-stats_period 0.05`) for smooth progress tracking.
/// - Passes explicit `-f <muxer>` when `muxer_override` is set (so temp files can end in `.konus_tmp`).
pub fn build_trim_args_with_muxer(
    input: &Path,
    output: &Path,
    final_output_for_flags: &Path,
    muxer_override: Option<&str>,
    start_sec: f64,
    end_sec: f64,
) -> Result<Vec<std::ffi::OsString>, String> {
    let s = tr();
    if !start_sec.is_finite() || !end_sec.is_finite() {
        return Err(s.err_invalid_trim_bounds.into());
    }
    let start = start_sec.max(0.0);
    let end = end_sec.max(start);
    let duration = end - start;
    if duration <= 0.05 {
        return Err(s.err_trim_too_short.into());
    }
    if paths_refer_to_same_file(input, output)
        || paths_refer_to_same_file(input, final_output_for_flags)
    {
        return Err(s.err_cannot_overwrite_source.into());
    }

    let mut args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostats".into(),
        // Report progress 20x/sec instead of default 2x/sec for smooth live percentage updates.
        "-stats_period".into(),
        "0.05".into(),
        "-progress".into(),
        "pipe:1".into(),
        // Input-side `-ss` + `-to` keeps trimming near-instant without cutting `end` early
        // when stream-copy snaps the start back to the preceding keyframe.
        "-ss".into(),
        format!("{start:.3}").into(),
        "-to".into(),
        format!("{end:.3}").into(),
        "-i".into(),
        input.as_os_str().to_os_string(),
        // Capital `V` copies only real video streams (skipping attached cover-art thumbnails
        // that break `-c copy` trims), plus all audio streams individually.
        "-map".into(),
        "0:V?".into(),
        "-map".into(),
        "0:a?".into(),
        "-c".into(),
        "copy".into(),
        "-avoid_negative_ts".into(),
        "make_zero".into(),
    ];

    // Add faststart for MP4/MOV/M4V containers so trimmed clips open instantly everywhere.
    if let Some(ext) = final_output_for_flags.extension().and_then(|e| e.to_str()) {
        match ext.to_ascii_lowercase().as_str() {
            "mp4" | "mov" | "m4v" => {
                args.push("-movflags".into());
                args.push("+faststart".into());
            }
            _ => {}
        }
    }

    if let Some(muxer) = muxer_override {
        args.push("-f".into());
        args.push(muxer.into());
    }

    args.push(output.as_os_str().to_os_string());
    Ok(args)
}

#[cfg(test)]
pub fn build_trim_args(
    input: &Path,
    output: &Path,
    start_sec: f64,
    end_sec: f64,
) -> Result<Vec<std::ffi::OsString>, String> {
    build_trim_args_with_muxer(input, output, output, None, start_sec, end_sec)
}

/// Parses a single `ffmpeg -progress` key=value line into a `0..=1000` permille progress value.
pub fn parse_ffmpeg_progress_line(line: &str, total_duration_sec: f64) -> Option<u32> {
    let line = line.trim();
    if line == "progress=end" {
        return Some(1000);
    }
    if total_duration_sec <= 0.0 || !total_duration_sec.is_finite() {
        return None;
    }
    let val_str = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?;
    let micros = val_str.trim().parse::<i64>().ok()?;
    let sec = (micros.max(0) as f64) / 1_000_000.0;
    let frac = (sec / total_duration_sec).clamp(0.0, 0.99);
    Some((frac * 1000.0).round() as u32)
}

/// Builds a unique sibling temp path. When `use_opaque_ext` is true (all known video formats),
/// uses `.konus_tmp` as the final extension so Windows Explorer thumbnailer (`dllhost.exe`)
/// never opens and locks the temporary file before atomic rename.
fn make_temp_output_path(output: &Path, use_opaque_ext: bool) -> PathBuf {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let stem = output
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "trim".to_string());
    let file_name = if use_opaque_ext {
        format!(".{stem}.{pid}_{seq}.konus_tmp")
    } else {
        match output.extension().and_then(|e| e.to_str()) {
            Some(ext) if !ext.is_empty() => format!(".{stem}.konus_tmp_{pid}_{seq}.{ext}"),
            _ => format!(".{stem}.{pid}_{seq}.konus_tmp"),
        }
    };
    match output.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(file_name),
        _ => PathBuf::from(file_name),
    }
}

fn is_transient_windows_lock_err(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        return true;
    }
    // ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
    matches!(err.raw_os_error(), Some(5) | Some(32) | Some(33))
}

fn remove_file_with_retry(path: &Path) {
    for attempt in 0..6 {
        match std::fs::remove_file(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) if is_transient_windows_lock_err(&e) && attempt < 5 => {
                thread::sleep(Duration::from_millis(40 * (attempt as u64 + 1)));
            }
            Err(_) => return,
        }
    }
}

/// Atomically replaces `dst` with `src`, retrying briefly if Windows Defender / Search Indexer
/// momentarily holds a scan handle on the newly finished temp file (`ERROR_SHARING_VIOLATION`).
fn replace_file_atomic_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..12 {
        match replace_file_atomic_once(src, dst) {
            Ok(()) => return Ok(()),
            Err(e) if is_transient_windows_lock_err(&e) && attempt < 11 => {
                last_err = Some(e);
                let delay_ms = (40 + attempt as u64 * 25).min(200);
                thread::sleep(Duration::from_millis(delay_ms));
            }
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

fn replace_file_atomic_once(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};
        let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
        let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
        let ok = unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), MOVEFILE_REPLACE_EXISTING) };
        if ok != 0 {
            return Ok(());
        }
        Err(std::io::Error::last_os_error())
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(src, dst)
    }
}

/// Runs lossless multi-track trimming while publishing progress (`0..=1000`) to `progress_permille`.
/// Uses `-stats_period 0.05` (20 updates/sec), deadlock-free `try_wait()` cancellation,
/// opaque `.konus_tmp` temp files (preventing Explorer thumbnailer locks), and retry-guarded
/// atomic replacement so Windows Defender scans never abort a finished trim.
pub fn run_lossless_trim_cancellable(
    input: &Path,
    raw_output: &Path,
    start_sec: f64,
    end_sec: f64,
    progress_permille: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
) -> TrimOutcome {
    let s = tr();
    progress_permille.store(0, Ordering::Release);

    let output = ensure_output_extension(input, raw_output.to_path_buf());
    if paths_refer_to_same_file(input, &output) {
        return TrimOutcome::Error(s.err_cannot_overwrite_source.into());
    }

    let Some(ffmpeg) = find_ffmpeg() else {
        return TrimOutcome::Error(s.err_ffmpeg_missing.into());
    };

    let duration = (end_sec - start_sec.max(0.0)).max(0.05);
    let muxer = ffmpeg_muxer_for_ext(&output);
    let temp_output = make_temp_output_path(&output, muxer.is_some());
    let args = match build_trim_args_with_muxer(input, &temp_output, &output, muxer, start_sec, end_sec)
    {
        Ok(a) => a,
        Err(e) => return TrimOutcome::Error(e),
    };

    if cancel.load(Ordering::Acquire) {
        return TrimOutcome::Cancelled;
    }

    let mut cmd = Command::new(&ffmpeg);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return TrimOutcome::Error(format!("{}: {e}", s.err_ffmpeg_spawn)),
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stdout_handle = stdout.map(|out_pipe| {
        let progress = Arc::clone(&progress_permille);
        let cancel_r = Arc::clone(&cancel);
        thread::spawn(move || {
            let reader = BufReader::new(out_pipe);
            for line in reader.lines().map_while(Result::ok) {
                if cancel_r.load(Ordering::Acquire) {
                    break;
                }
                if let Some(val) = parse_ffmpeg_progress_line(&line, duration) {
                    let prev = progress.load(Ordering::Acquire);
                    if val > prev {
                        progress.store(val, Ordering::Release);
                    }
                }
            }
        })
    });

    let stderr_handle = stderr.map(|mut err_pipe| {
        thread::spawn(move || {
            let mut buf = String::new();
            let _ = err_pipe.read_to_string(&mut buf);
            buf
        })
    });

    let mut cancelled = false;
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            cancelled = true;
            break None;
        }
        match child.try_wait() {
            Ok(Some(st)) => break Some(Ok(st)),
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => break Some(Err(format!("{}: {e}", s.err_ffmpeg_wait))),
        }
    };

    if let Some(h) = stdout_handle {
        let _ = h.join();
    }
    let stderr_text = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if cancelled || cancel.load(Ordering::Acquire) {
        remove_file_with_retry(&temp_output);
        return TrimOutcome::Cancelled;
    }

    let exit_status = match status {
        Some(Ok(st)) => st,
        Some(Err(e)) => {
            remove_file_with_retry(&temp_output);
            return TrimOutcome::Error(e);
        }
        None => {
            remove_file_with_retry(&temp_output);
            return TrimOutcome::Cancelled;
        }
    };

    if !exit_status.success() {
        remove_file_with_retry(&temp_output);
        let trimmed = stderr_text.trim();
        if trimmed.is_empty() {
            return TrimOutcome::Error(format!(
                "{} ({:?})",
                s.err_ffmpeg_exit_code,
                exit_status.code()
            ));
        }
        return TrimOutcome::Error(format!("{}: {trimmed}", s.err_save_failed));
    }

    if let Err(e) = replace_file_atomic_with_retry(&temp_output, &output) {
        remove_file_with_retry(&temp_output);
        return TrimOutcome::Error(format!("{}: {e}", s.err_save_failed));
    }

    progress_permille.store(1000, Ordering::Release);
    TrimOutcome::Success(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn maps_video_extensions_to_explicit_muxers() {
        assert_eq!(ffmpeg_muxer_for_ext(Path::new("clip.mp4")), Some("mp4"));
        assert_eq!(ffmpeg_muxer_for_ext(Path::new("clip.MKV")), Some("matroska"));
        assert_eq!(ffmpeg_muxer_for_ext(Path::new("clip.mov")), Some("mov"));
        assert_eq!(ffmpeg_muxer_for_ext(Path::new("clip.webm")), Some("webm"));
        assert_eq!(ffmpeg_muxer_for_ext(Path::new("clip.ts")), Some("mpegts"));
        assert_eq!(ffmpeg_muxer_for_ext(Path::new("clip.unknown")), None);
    }

    #[test]
    fn temp_path_uses_opaque_konus_tmp_ext_for_known_muxers() {
        let p = make_temp_output_path(Path::new("/tmp/my clip.mp4"), true);
        assert_eq!(p.extension().and_then(|e| e.to_str()), Some("konus_tmp"));
    }

    #[test]
    fn parses_ffmpeg_progress_lines() {
        assert_eq!(parse_ffmpeg_progress_line("out_time_us=-18667", 10.0), Some(0));
        assert_eq!(parse_ffmpeg_progress_line("out_time_us=2500000", 10.0), Some(250));
        assert_eq!(parse_ffmpeg_progress_line("out_time_ms=5000000", 10.0), Some(500));
        assert_eq!(parse_ffmpeg_progress_line("out_time_us=12000000", 10.0), Some(990));
        assert_eq!(parse_ffmpeg_progress_line("progress=end", 10.0), Some(1000));
        assert_eq!(parse_ffmpeg_progress_line("bitrate=123kbits/s", 10.0), None);
    }

    #[test]
    fn rejects_overwriting_source_file() {
        let dir = std::env::temp_dir().join(format!("konus_trim_same_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src = dir.join("clip.mp4");
        std::fs::write(&src, b"dummy").unwrap();

        let err = build_trim_args(&src, &src, 0.0, 2.0).unwrap_err();
        assert!(!err.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lossless_trim_preserves_all_audio_tracks_separately_and_never_clips_end() {
        let Some(ffmpeg) = find_ffmpeg() else {
            return;
        };

        let dir = std::env::temp_dir().join(format!("konus_trim_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src = dir.join("Counter-strike 2 2026.12.07 - 00.10.11.02.DVR.mp4");
        let dst_no_ext = dir.join("Counter-strike 2 2026.12.07 - 00.10.11.02.DVR - Trim");

        if let Ok(fixture) = std::env::var("KONUS_TEST_SAMPLE_MP4") {
            std::fs::copy(&fixture, &src).expect("failed to copy KONUS_TEST_SAMPLE_MP4");
        } else {
            let status = Command::new(&ffmpeg)
                .args([
                    "-y", "-hide_banner", "-loglevel", "error",
                    "-f", "lavfi", "-i", "testsrc=duration=10:size=320x240:rate=30",
                    "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=10",
                    "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=44100:duration=10",
                    "-map", "0:v", "-map", "1:a", "-map", "2:a",
                    "-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-keyint_min", "60", "-sc_threshold", "0",
                    "-c:a:0", "aac", "-ac:a:0", "2",
                    "-c:a:1", "aac", "-ac:a:1", "1",
                ])
                .arg(&src)
                .status()
                .expect("failed to generate synthetic 2-track mp4");
            assert!(status.success(), "ffmpeg synthetic clip generation failed");
        }

        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = run_lossless_trim_cancellable(
            &src,
            &dst_no_ext,
            3.5,
            7.5,
            Arc::clone(&progress),
            cancel,
        );
        let dst = match outcome {
            TrimOutcome::Success(p) => p,
            other => panic!("expected TrimOutcome::Success, got {other:?}"),
        };
        assert_eq!(dst.extension().and_then(|e| e.to_str()), Some("mp4"));
        assert!(dst.is_file(), "trimmed file should exist");
        assert_eq!(progress.load(Ordering::Acquire), 1000, "progress should end at 100%");

        if let Ok(out) = Command::new("ffprobe")
            .args([
                "-v", "error",
                "-show_entries", "stream=codec_type,codec_name,channels",
                "-show_entries", "format=duration",
                "-of", "json",
            ])
            .arg(&dst)
            .output()
        {
            assert!(out.status.success());
            let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let streams = json["streams"].as_array().unwrap();
            let video_count = streams.iter().filter(|s| s["codec_type"] == "video").count();
            let audio_streams: Vec<_> = streams.iter().filter(|s| s["codec_type"] == "audio").collect();
            assert_eq!(video_count, 1, "expected 1 video stream");
            assert_eq!(audio_streams.len(), 2, "expected BOTH audio streams preserved separately");
            assert_eq!(audio_streams[0]["channels"], 2);
            assert_eq!(audio_streams[1]["channels"], 1);

            let dur: f64 = json["format"]["duration"].as_str().unwrap().parse().unwrap();
            assert!((4.0..=6.2).contains(&dur), "unexpected trimmed duration: {dur}");
        } else {
            // Verify trimmed clip with libmpv when ffprobe is not bundled.
            let mut player = crate::player::MpvPlayer::new(80.0).expect("load libmpv to verify trim");
            player.set_property_string("ao", "null");
            player.set_property_string("vo", "null");
            player.open_file_paused_at(&dst, 0.0).expect("open trimmed file");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                player.poll_events();
                if player.state.file_loaded && player.state.duration > 1.0 && player.state.audio_track_count == 2 {
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
            assert!(player.state.file_loaded, "trimmed file should load cleanly");
            assert_eq!(player.state.audio_track_count, 2, "expected BOTH audio tracks preserved");
            assert!(
                (4.0..=6.2).contains(&player.state.duration),
                "unexpected trimmed duration: {}",
                player.state.duration
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelled_trim_preserves_preexisting_target_file_and_cleans_temp() {
        let dir = std::env::temp_dir().join(format!("konus_trim_cancel_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("clip.mp4");
        let dst = dir.join("existing.mp4");
        std::fs::write(&src, b"dummy_src").unwrap();
        std::fs::write(&dst, b"precious_existing_content").unwrap();

        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(true));
        let outcome = run_lossless_trim_cancellable(&src, &dst, 0.0, 2.0, progress, cancel);
        assert_eq!(outcome, TrimOutcome::Cancelled);
        assert_eq!(std::fs::read(&dst).unwrap(), b"precious_existing_content");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
