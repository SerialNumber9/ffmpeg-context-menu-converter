<div align="center">

<h1>ffmpeg-context-menu-converter (ffctx)</h1>

<p>A lightweight, quality-aware FFmpeg CLI converter with a native Windows Explorer context menu.</p>

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <img src="https://img.shields.io/badge/platform-Windows-0078D6?logo=windows&logoColor=white" alt="Platform: Windows" />
  <img src="https://img.shields.io/badge/rust-2021-orange?logo=rust&logoColor=white" alt="Rust 2021" />
  <img src="https://img.shields.io/badge/version-v1.0.0-brightgreen.svg" alt="Version: v1.0.0" />
</p>

<p>
  <b>English</b> | <a href="README.zh-CN.md">简体中文</a>
</p>

</div>

---

## Overview

`ffctx` is a fast, lightweight command-line media converter powered by your system's `ffmpeg` and `ffprobe` (no bundled FFmpeg binaries), paired with a Windows File Explorer context menu extension and a standalone setup installer.

- **Zero-bloat CLI core**: Built with Rust's standard library (plus `anyhow` and `winreg` for the Windows menu installer).
- **Quality-aware presets**: `low`, `medium`, `high`, and `closest` (default — preserves source bitrate/quality as closely as possible).
- **Automatic GPU acceleration**: Auto-detects `NVENC → QSV → AMF` and transparently falls back to CPU encoding on failure.
- **File-type-aware context menu**: Shows only relevant target formats for images, videos (including audio extraction), and audio files.
- **Safe & reversible installation**: Writes only to `HKCU` (no administrator privileges required) with ownership markers for clean, idempotent uninstallation.

## Quick Start

```sh
ffctx self-test [--verbose]              # Check ffmpeg, ffprobe, and GPU encoders
ffctx probe <file> [--verbose]           # Inspect media stream metadata (JSON)
ffctx convert <input> <format> [quality] [--output <path>] [--gpu <on|off|auto>] [--overwrite] [--verbose]
ffctx help                               # Show CLI help
```

- **Supported formats**:
  - Video: `MP4`, `MKV`, `WebM`, `MOV`, `AVI`
  - Audio: `MP3`, `AAC` (`M4A`), `FLAC`, `WAV`, `OGG`
  - Image: `PNG`, `JPG`, `WEBP`
- On success, `stdout` prints only the output file path.

See [docs/CLI.md](docs/CLI.md) for the full CLI reference.

## Windows Context Menu

```powershell
ffctx install-menu                         # Register file context menu (HKCU only, no admin needed)
ffctx install-menu --exe C:\path\ffctx.exe # Override executable path during development
ffctx install-menu --directory-background  # Also register directory background menu
ffctx uninstall-menu                       # Remove menu entries owned by ffctx (idempotent)
```

The context menu automatically filters target formats by source file type (clicking a format converts with `closest` quality):

- **Image**: `Convert to → JPG / JPEG / PNG / WEBP`
- **Video**: `Convert to → MP4 / MKV / WebM / MP3 / M4A / FLAC / WAV / OGG` (last five extract audio)
- **Audio**: `Convert to → MP3 / M4A / FLAC / WAV / OGG`

See [docs/MENU.md](docs/MENU.md) for details.

## Project Structure

- `src/` — `ffctx` core CLI, format & quality policies, FFmpeg execution engine, and registry menu installer.
- `shell-ext/` — Windows Explorer COM `IExplorerCommand` shell extension (`ffctx_shell.dll`).
- `installer/` — `ffctx-setup` installer with `ffmpeg` detection and optional installation (see [docs/INSTALLER.md](docs/INSTALLER.md)).
- `docs/` — CLI, context menu, build, troubleshooting, and architecture documentation.

## Documentation

- [CLI Usage](docs/CLI.md)
- [Windows Context Menu Installer](docs/MENU.md)
- [Release Build Guide](docs/BUILD.md)
- [Setup Installer (with FFmpeg Detection)](docs/INSTALLER.md)
- [v1 Acceptance Checklist](docs/ACCEPTANCE.md)
- [Troubleshooting](docs/TROUBLESHOOT.md)
- [v1 Architecture Design](docs/ARCHITECTURE.md)

## Development

```sh
cargo test
cargo build --release   # target/release/ffctx(.exe)
```

## License

Licensed under the [MIT License](LICENSE).
