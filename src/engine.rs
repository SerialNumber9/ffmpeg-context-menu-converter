//! Builds and runs ffmpeg conversions.
//!
//! Commands are built exclusively as argument vectors. A failed hardware
//! attempt is retried on CPU instead of failing the conversion.

use crate::cli::{GpuMode, Quality};
use crate::formats::{self, Format, Kind};
use crate::paths;
use crate::probe::{self, SourceInfo};
use crate::quality;
use crate::tools::{self, Encoder};
use std::path::Path;
use std::process::Command;

pub struct ConvertOptions<'a> {
    pub input: &'a Path,
    pub output_format: &'a str,
    pub quality: Quality,
    pub output: Option<&'a str>,
    pub gpu: GpuMode,
    pub overwrite: bool,
    pub verbose: bool,
}

/// Converts the file and returns the final output path.
pub fn convert(options: &ConvertOptions<'_>) -> Result<std::path::PathBuf, String> {
    let format = formats::find(options.output_format).ok_or_else(|| {
        format!(
            "unsupported output format '{}' (supported: {})",
            options.output_format,
            formats::FORMATS
                .iter()
                .map(|f| f.name)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;

    if !options.input.is_file() {
        return Err(format!(
            "input file '{}' does not exist or is not a file",
            options.input.display()
        ));
    }

    let ffmpeg = tools::find_tool("ffmpeg")
        .ok_or_else(|| "ffmpeg not found; install ffmpeg or add it to PATH".to_string())?;
    let info = probe::probe_for_conversion(options.input, options.verbose);
    let source = probe::source_kind(options.input, &info);
    if format.kind == Kind::Audio && source == "video" && info.video.is_some() && info.audio.is_none() {
        return Err(format!(
            "'{}' has no audio track; cannot extract audio to {}",
            options.input.display(),
            format.name
        ));
    }
    let output = paths::resolve_output(
        options.output,
        options.input,
        format.ext,
        options.overwrite,
    )?;
    let gpu_encoder = select_encoder(&ffmpeg, options, &source);

    let mut command = build_command(
        &ffmpeg,
        options.input,
        &output,
        format,
        options.quality,
        &info,
        gpu_encoder,
        options.overwrite,
    );

    if options.verbose {
        eprintln!("[ffctx] command: {}", probe::describe(&command));
    }
    let result = command
        .output()
        .map_err(|e| format!("failed to run ffmpeg: {e}"))?;

    if !result.status.success() {
        if gpu_encoder.is_some() {
            // Hardware encoders can be advertised by the build but still fail
            // on the current machine/driver. Retry once on CPU.
            eprintln!("[ffctx] GPU encoding failed; falling back to CPU");
            let _ = std::fs::remove_file(&output);
            let mut fallback = build_command(
                &ffmpeg,
                options.input,
                &output,
                format,
                options.quality,
                &info,
                None,
                options.overwrite,
            );
            if options.verbose {
                eprintln!("[ffctx] command: {}", probe::describe(&fallback));
            }
            let retry = fallback
                .output()
                .map_err(|e| format!("failed to run ffmpeg CPU fallback: {e}"))?;
            if !retry.status.success() {
                return Err(format!(
                    "ffmpeg failed: {}",
                    tail(&retry.stderr)
                ));
            }
        } else {
            return Err(format!("ffmpeg failed: {}", tail(&result.stderr)));
        }
    }

    if !output.is_file() {
        return Err(format!(
            "ffmpeg reported success but '{}' was not created",
            output.display()
        ));
    }
    Ok(output)
}

fn select_encoder(
    ffmpeg: &Path,
    options: &ConvertOptions<'_>,
    source: &str,
) -> Option<Encoder> {
    if source != "video" {
        return None;
    }
    match options.gpu {
        GpuMode::Off => None,
        GpuMode::On | GpuMode::Auto => {
            let encoder = tools::detect_gpu_encoder(ffmpeg, options.verbose);
            if encoder.is_none() {
                let reason = match options.gpu {
                    GpuMode::On => "GPU requested but no NVENC/QSV/AMF encoder available",
                    _ => "no NVENC/QSV/AMF encoder available",
                };
                eprintln!("[ffctx] {reason}; using CPU");
            }
            encoder
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_command(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    format: &Format,
    quality: Quality,
    info: &SourceInfo,
    encoder: Option<Encoder>,
    overwrite: bool,
) -> Command {
    let mut command = tools::command_no_window(ffmpeg);
    command.arg("-hide_banner").arg("-loglevel").arg("error").arg("-nostdin");
    if overwrite {
        command.arg("-y");
    } else {
        command.arg("-n");
    }
    command.arg("-i").arg(input);

    match format.kind {
        Kind::Video => {
            append_video_args(&mut command, quality, info, encoder);
            append_audio_args(&mut command, quality, info, format.name);
            command.arg("-c:s").arg("copy");
            command.arg("-f").arg(format.format);
        }
        Kind::Audio => {
            append_audio_args(&mut command, quality, info, format.name);
            command.arg("-vn");
            command.arg("-f").arg(format.format);
        }
        Kind::Image => {
            append_image_args(&mut command, quality, format);
            command.arg("-f").arg(format.format);
            command.arg("-update").arg("1");
        }
    }
    command.arg(output);
    command
}

fn append_video_args(
    command: &mut Command,
    quality: Quality,
    info: &SourceInfo,
    encoder: Option<Encoder>,
) {
    // `closest` keeps the source geometry and frame rate. Other tiers only
    // cap resolution (4K -> 1080p at low quality).
    if let Some(video) = &info.video {
        match quality {
            Quality::Closest => {
                if let (Some(w), Some(h)) = (video.width, video.height) {
                    command.arg("-s").arg(format!("{w}x{h}"));
                }
                if let Some(fps) = video.fps {
                    command.arg("-r").arg(fps.to_string());
                }
            }
            Quality::Low => {
                if video.width.unwrap_or(0) > 1920 || video.height.unwrap_or(0) > 1080 {
                    command.arg("-vf").arg("scale=-2:1080");
                }
            }
            _ => {}
        }
    }

    let bitrate = quality::video_bitrate(quality, info);
    match encoder {
        Some(Encoder::Nvenc) => {
            command.arg("-c:v").arg(Encoder::Nvenc.name());
            command.arg("-preset").arg(quality::nvenc_preset(quality));
            command.arg("-b:v").arg(bitrate.to_string());
            if quality == Quality::Closest {
                // VBR with a generous ceiling keeps the source rate as a
                // target without capping quality on complex scenes.
                command.arg("-maxrate").arg((bitrate * 2).to_string());
                command.arg("-bufsize").arg((bitrate * 4).to_string());
            }
        }
        Some(Encoder::Qsv) | Some(Encoder::Amf) => {
            command.arg("-c:v").arg(encoder.unwrap().name());
            command.arg("-preset").arg(quality::hw_preset(quality));
            command.arg("-b:v").arg(bitrate.to_string());
        }
        None => {
            command.arg("-c:v").arg("libx264");
            command.arg("-preset").arg(quality::cpu_preset(quality));
            command.arg("-b:v").arg(bitrate.to_string());
            if quality == Quality::Closest {
                command.arg("-maxrate").arg((bitrate * 2).to_string());
                command.arg("-bufsize").arg((bitrate * 4).to_string());
            }
            command.arg("-pix_fmt").arg("yuv420p");
        }
    }
}

fn append_audio_args(command: &mut Command, quality: Quality, info: &SourceInfo, container: &str) {
    let has_audio = info.audio.is_some();
    if !has_audio {
        if !matches!(container, "mp4" | "mkv" | "webm" | "mov" | "avi") {
            return;
        }
        command.arg("-an");
        return;
    }

    let bitrate = quality::audio_bitrate(quality, info);
    let codec = match container {
        "mp3" => "libmp3lame",
        "flac" => "flac",
        "wav" => "pcm_s16le",
        "ogg" => "libvorbis",
        "m4a" | "aac" => "aac",
        _ => "aac", // in-video audio stays AAC for broad compatibility
    };
    command.arg("-c:a").arg(codec);
    if codec != "flac" && codec != "pcm_s16le" {
        command.arg("-b:a").arg(format!("{bitrate}"));
    }
    if codec == "flac" {
        command
            .arg("-compression_level")
            .arg(quality::flac_compression(quality).to_string());
    }
}

fn append_image_args(command: &mut Command, quality: Quality, format: &Format) {
    match format.name {
        "png" => {
            // PNG is lossless; 0-100 maps to zlib's 0-9 compression effort.
            let effort = (quality::image_quality(quality) / 10).clamp(1, 9);
            command.arg("-compression_level").arg(effort.to_string());
        }
        "webp" => {
            command
                .arg("-quality")
                .arg(quality::image_quality(quality).to_string());
        }
        _ => {
            command
                .arg("-q:v")
                .arg(quality::image_quality(quality).to_string());
        }
    }
}

/// Trims ffmpeg's tail to a readable final line or two.
fn tail(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(2)..].join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn args(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|a: &OsStr| a.to_string_lossy().into_owned())
            .collect()
    }

    fn rich_info() -> SourceInfo {
        SourceInfo {
            video: Some(crate::probe::VideoInfo {
                width: Some(1920),
                height: Some(1080),
                fps: Some(30.0),
                bit_rate: Some(8_000_000),
                codec: "hevc".into(),
            }),
            audio: Some(crate::probe::AudioInfo {
                bit_rate: Some(256_000),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn command_uses_argument_array_not_shell() {
        let fmt = formats::find("mp4").unwrap();
        let cmd = build_command(
            Path::new("ffmpeg"),
            Path::new("C:/my videos/in;file.mkv"),
            Path::new("C:/my videos/out [final].mp4"),
            fmt,
            Quality::Closest,
            &rich_info(),
            None,
            false,
        );
        let a = args(&cmd);
        assert_eq!(a[0], "-hide_banner");
        assert!(a.contains(&"C:/my videos/in;file.mkv".to_string()));
        assert!(a.contains(&"C:/my videos/out [final].mp4".to_string()));
        assert!(a.contains(&"-n".to_string()));
        assert!(a.contains(&"1920x1080".to_string()));
        assert!(a.contains(&"30".to_string()));
    }

    #[test]
    fn gpu_command_uses_requested_encoder() {
        let fmt = formats::find("mp4").unwrap();
        let cmd = build_command(
            Path::new("ffmpeg"),
            Path::new("in.mkv"),
            Path::new("out.mp4"),
            fmt,
            Quality::High,
            &rich_info(),
            Some(Encoder::Nvenc),
            true,
        );
        let a = args(&cmd);
        assert!(a.contains(&"h264_nvenc".to_string()));
        assert!(a.contains(&"p6".to_string()));
        assert!(a.contains(&"-y".to_string()));
    }

    #[test]
    fn audio_command_does_not_add_video_codec() {
        let fmt = formats::find("mp3").unwrap();
        let cmd = build_command(
            Path::new("ffmpeg"),
            Path::new("in.wav"),
            Path::new("out.mp3"),
            fmt,
            Quality::Medium,
            &SourceInfo {
                audio: Some(crate::probe::AudioInfo::default()),
                ..Default::default()
            },
            None,
            false,
        );
        let a = args(&cmd);
        assert!(a.contains(&"libmp3lame".to_string()));
        assert!(a.contains(&"-vn".to_string()));
        assert!(!a.iter().any(|x| x == "libx264"));
    }

    #[test]
    fn video_to_audio_drops_video_stream() {
        let fmt = formats::find("mp3").unwrap();
        let cmd = build_command(
            Path::new("ffmpeg"),
            Path::new("in.mp4"),
            Path::new("in.mp3"),
            fmt,
            Quality::Closest,
            &rich_info(),
            None,
            false,
        );
        let a = args(&cmd);
        assert!(a.contains(&"-vn".to_string()));
        assert!(a.contains(&"libmp3lame".to_string()));
        assert!(a.contains(&"256000".to_string()));
        assert!(!a.iter().any(|x| x == "libx264" || x == "-c:s"));
    }

    #[test]
    fn image_command_uses_selected_quality() {
        let fmt = formats::find("jpg").unwrap();
        let cmd = build_command(
            Path::new("ffmpeg"),
            Path::new("in.png"),
            Path::new("out.jpg"),
            fmt,
            Quality::Closest,
            &SourceInfo::default(),
            None,
            false,
        );
        let a = args(&cmd);
        assert!(a.contains(&"95".to_string()));
        assert!(a.contains(&"-update".to_string()));
        assert!(!a.iter().any(|x| x == "libx264"));
    }
}
