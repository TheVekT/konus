# Konus

A lightweight, minimalist video player for Windows inspired by Movies & TV, built with Rust and `libmpv`.

> Note: This project was written entirely by AI.

## What it does

- Clean dark interface that auto-hides controls and cursor during playback.
- Automatically mixes all audio tracks at once (useful for game recordings with separate game and mic tracks).
- Opens files without locking them, so you can move or delete a video in Explorer while watching — the player closes immediately if the file disappears.
- Built-in lossless trimming that preserves all audio tracks separately without re-encoding.
- Delete the current video straight to the Recycle Bin from the player (always asks for confirmation first).
- Quick folder navigation with previous/next arrows, window size/position memory, and simple controls (`Space`, arrows, `,`/`.` frame step, `M`, `F`/`F11`, `Delete`, `Esc`).
- Plays common formats: MP4, MKV, MOV, AVI, WebM, FLV, WMV, M4V, TS, MTS, MPG, MPEG, 3GP, OGV.

## Languages

The interface language is detected automatically from the OS:

English, Ukrainian, Russian, German, French, Spanish, Polish, Italian, Portuguese, Turkish, Chinese, Japanese, Korean.

## Download

Get the latest Windows build from [Releases](https://github.com/TheVekT/konus/releases) or the Microsoft Store:

- **Microsoft Store (MSIX)** — recommended if you want automatic updates.
- **Installer (`setup.exe`)** — installs Konus and registers it in "Open with" and Windows Default Apps. Manual updates only.
- **Portable (`portable.zip`)** — unpack and run, no installation needed. Manual updates only.

All prebuilt Windows packages already include a slim custom build of `libmpv` and `FFmpeg`.

## Building from source

### Windows

Requires Rust (`cargo`).

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File scripts\download-deps.ps1 -Component all -TargetDir dist
Copy-Item target\release\konus.exe dist\
```

`scripts\download-deps.ps1` downloads the slim `libmpv` and `FFmpeg` runtime files into `dist\` (use `-Source upstream` to pull full upstream builds instead).

### Linux

Konus can also be built and run on Linux (X11 and Wayland) if `libmpv2` (`libmpv.so.2`) and `ffmpeg` are installed:

```bash
cargo build --release
```

## License

Licensed under [GPL-3.0-or-later](LICENSE). See [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) for bundled third-party components (`libmpv` and `FFmpeg`).
