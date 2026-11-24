//! Centralized configuration for the ffctx installer.
//!
//! All network locations and install paths live here so a fork can point at
//! another trusted ffmpeg mirror without touching flow logic.

use std::path::{Path, PathBuf};

/// Product default: per-user, on C:, writable without elevation.
pub const DEFAULT_INSTALL_DIR_ENV: &str = "LOCALAPPDATA";
pub const DEFAULT_INSTALL_DIR_SUFFIX: &str = "Programs/ffctx";
/// Owner's personal preference, available only as a custom path.
pub const OWNER_CUSTOM_INSTALL_DIR: &str = r"D:\Apps\ffctx";

pub const CLI_EXE: &str = "ffctx-v1.0.0.exe";
pub const SHELL_DLL: &str = "ffctx_shell.dll";
/// Tells the COM DLL which CLI to launch (the DLL runs inside explorer.exe).
pub const EXE_MARKER: &str = "ffctx-exe-path.txt";
pub const FFMPEG_DIR: &str = "ffmpeg";
pub const FFMPEG_BIN_DIR: &str = "ffmpeg/bin";
pub const FFMPEG_EXE: &str = "ffmpeg.exe";
pub const FFPROBE_EXE: &str = "ffprobe.exe";

/// Primary ffmpeg source: gyan.dev's official builds page. The installer
/// scrapes the newest `*-essentials_build.zip` link from it at install time.
pub const GYAN_BUILDS_PAGE: &str = "https://www.gyan.dev/ffmpeg/builds/";
/// URL template used with the version parsed from the builds page.
pub const GYAN_ZIP_TEMPLATE: &str =
    "https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-{version}-essentials_build.zip";
/// Fallback source: BtbN's GitHub release API (GPL static build).
pub const BTBN_RELEASE_API: &str =
    "https://api.github.com/repos/FFmpeg-Builds/FFmpeg-Builds/releases/latest";
/// Preferred asset stem in the BtbN release; matched as a substring.
pub const BTBN_ASSET_HINT: &str = "win64-gpl";

/// Network timeouts (seconds) applied to every HTTPS request.
pub const DOWNLOAD_TIMEOUT_SECS: u64 = 900;
pub const PROBE_TIMEOUT_SECS: u64 = 30;

/// HKCU registry location and marker values. Keep in sync with
/// `src/menu.rs` (CLI) and `shell-ext/src/lib.rs` (CLSID).
pub const CLSID: &str = "{7d4e8a31-9c62-4f1b-a3d8-526e1a9c3f07}";
pub const MENU_MARKER_VALUE: &str = "FFContextConverter";
pub const MENU_MARKER_DATA: &str = "ffctx-menu-v1";
pub const VERB_KEY: &str = "FFContextConverter.ConvertTo";

/// Product default install directory: `%LOCALAPPDATA%\Programs\ffctx`.
/// On Windows this is on C: and needs no admin rights.
pub fn default_install_dir() -> PathBuf {
    if let Some(local) = std::env::var_os(DEFAULT_INSTALL_DIR_ENV) {
        if !local.is_empty() {
            return PathBuf::from(local).join(DEFAULT_INSTALL_DIR_SUFFIX);
        }
    }
    // Defensive fallback if LOCALAPPDATA is missing from the environment.
    PathBuf::from(r"C:\Users\Default\AppData\Local").join(DEFAULT_INSTALL_DIR_SUFFIX)
}

/// HKCU PATH entry pointing at the installed ffmpeg binaries.
pub fn path_entry_for(install_dir: &Path) -> PathBuf {
    install_dir.join(FFMPEG_DIR).join("bin")
}
