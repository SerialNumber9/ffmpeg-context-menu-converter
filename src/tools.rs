//! Locates ffmpeg/ffprobe and detects hardware encoders.
//!
//! No shell is involved: every executable is passed to `Command` as a plain
//! path, and all arguments are separate strings.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Create a child process command that never shows a console window.
///
/// On Windows the shell menu launches ffctx from Explorer; ffmpeg/ffprobe
/// spawned with default flags can still flash a console window.  The flag is
/// harmless for interactive use because it does not detach stdio: manual
/// command-line output still works normally.
pub fn command_no_window(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    Nvenc,
    Qsv,
    Amf,
}

impl Encoder {
    pub fn name(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf",
        }
    }
}

/// Finds a tool on PATH first, then a few common Windows install locations.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    if let Some(path) = find_on_path(&exe) {
        return Some(path);
    }

    let roots: &[&str] = if cfg!(windows) {
        &[
            "C:/ffmpeg/bin",
            "C:/Program Files/ffmpeg/bin",
            "C:/ProgramData/chocolatey/bin",
            "C:/tools/ffmpeg/bin",
        ]
    } else {
        &["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"]
    };
    for root in roots {
        let candidate = Path::new(root).join(&exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(exe);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        path.extension().and_then(OsStr::to_str).is_some_and(|ext| {
            matches!(ext.to_ascii_lowercase().as_str(), "exe" | "bat" | "cmd")
        })
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
}

/// Queries `ffmpeg -encoders` once and picks the first available GPU encoder
/// in priority order. Any failure is reported as "unavailable", never fatal.
pub fn detect_gpu_encoder(ffmpeg: &Path, verbose: bool) -> Option<Encoder> {
    let output = command_no_window(ffmpeg).arg("-hide_banner").arg("-encoders").output();
    let output = match output {
        Ok(output) if output.status.success() => output,
        Ok(output) => {
            if verbose {
                eprintln!(
                    "[ffctx] GPU probe unavailable: ffmpeg -encoders exited {}",
                    output.status
                );
            }
            return None;
        }
        Err(error) => {
            if verbose {
                eprintln!("[ffctx] GPU probe unavailable: {error}");
            }
            return None;
        }
    };

    let list = String::from_utf8_lossy(&output.stdout);
    for encoder in [Encoder::Nvenc, Encoder::Qsv, Encoder::Amf] {
        if list.lines().any(|line| line.contains(encoder.name())) {
            return Some(encoder);
        }
    }
    if verbose {
        eprintln!("[ffctx] GPU disabled: no NVENC/QSV/AMF encoder advertised by ffmpeg");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_names_are_ffmpeg_names() {
        assert_eq!(Encoder::Nvenc.name(), "h264_nvenc");
        assert_eq!(Encoder::Qsv.name(), "h264_qsv");
        assert_eq!(Encoder::Amf.name(), "h264_amf");
    }
}
