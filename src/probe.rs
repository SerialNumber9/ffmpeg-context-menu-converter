//! Source inspection through `ffprobe -show_streams -show_format -of json`.

use crate::formats;
use crate::json::{self, Json};
use crate::tools;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceInfo {
    pub path: String,
    pub kind: String,
    pub format_name: String,
    pub duration_seconds: Option<f64>,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoInfo {
    pub codec: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<f64>,
    pub bit_rate: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioInfo {
    pub codec: String,
    pub bit_rate: Option<u64>,
    pub sample_rate: Option<i64>,
    pub channels: Option<i64>,
}

impl SourceInfo {
    pub fn to_json(&self) -> Json {
        let video = match &self.video {
            Some(v) => Json::Obj(vec![
                ("codec".into(), Json::Str(v.codec.clone())),
                ("width".into(), num_opt(v.width)),
                ("height".into(), num_opt(v.height)),
                ("fps".into(), float_opt(v.fps)),
                ("bit_rate".into(), u64_opt(v.bit_rate)),
            ]),
            None => Json::Null,
        };
        let audio = match &self.audio {
            Some(a) => Json::Obj(vec![
                ("codec".into(), Json::Str(a.codec.clone())),
                ("bit_rate".into(), u64_opt(a.bit_rate)),
                ("sample_rate".into(), num_opt(a.sample_rate)),
                ("channels".into(), num_opt(a.channels)),
            ]),
            None => Json::Null,
        };
        Json::Obj(vec![
            ("path".into(), Json::Str(self.path.clone())),
            ("kind".into(), Json::Str(self.kind.clone())),
            ("format_name".into(), Json::Str(self.format_name.clone())),
            (
                "duration_seconds".into(),
                float_opt(self.duration_seconds),
            ),
            ("video".into(), video),
            ("audio".into(), audio),
        ])
    }
}

fn num_opt(value: Option<i64>) -> Json {
    value.map_or(Json::Null, |v| Json::Num(v as f64))
}

fn float_opt(value: Option<f64>) -> Json {
    value.map_or(Json::Null, Json::Num)
}

fn u64_opt(value: Option<u64>) -> Json {
    value.map_or(Json::Null, |v| Json::Num(v as f64))
}

fn text(value: Option<&Json>) -> String {
    value.and_then(Json::as_str).unwrap_or("").to_string()
}

fn integer(value: Option<&Json>) -> Option<i64> {
    value.and_then(Json::as_i64).filter(|v| *v > 0)
}

fn bitrate(value: Option<&Json>) -> Option<u64> {
    // ffprobe reports bit_rate as a string; "N/A" becomes None.
    value
        .and_then(Json::as_f64)
        .filter(|v| *v > 0.0)
        .map(|v| v as u64)
}

fn fps(value: Option<&Json>) -> Option<f64> {
    let text = value.and_then(Json::as_str)?;
    let (num, den) = text.split_once('/')?;
    let den: f64 = den.parse().ok()?;
    if den == 0.0 {
        return None;
    }
    let rate: f64 = num.parse().ok()?;
    if rate <= 0.0 || !rate.is_finite() {
        return None;
    }
    Some(rate / den)
}

pub fn probe(path: &Path, verbose: bool) -> Result<SourceInfo, String> {
    let ffprobe = tools::find_tool("ffprobe")
        .ok_or_else(|| "ffprobe not found; install ffmpeg or add it to PATH".to_string())?;
    let mut command = tools::command_no_window(ffprobe);
    command
        .arg("-v")
        .arg("error")
        .arg("-show_streams")
        .arg("-show_format")
        .arg("-of")
        .arg("json")
        .arg(path);
    if verbose {
        eprintln!("[ffctx] command: {}", describe(&command));
    }
    let output = command
        .output()
        .map_err(|e| format!("failed to run ffprobe: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "ffprobe failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&output.stdout))
        .map_err(|e| format!("could not parse ffprobe output: {e}"))?;

    Ok(from_probe_json(path, &parsed))
}

/// Pure conversion from ffprobe's JSON shape into our summary; separated so it
/// can be tested without invoking ffprobe.
pub fn from_probe_json(path: &Path, value: &Json) -> SourceInfo {
    let streams = value
        .get("streams")
        .and_then(Json::as_array)
        .unwrap_or(&[]);
    let format = value.get("format");

    let video_stream = streams
        .iter()
        .find(|s| text(s.get("codec_type")).eq_ignore_ascii_case("video"));
    let audio_stream = streams
        .iter()
        .find(|s| text(s.get("codec_type")).eq_ignore_ascii_case("audio"));

    let video = video_stream.map(|s| VideoInfo {
        codec: text(s.get("codec_name")),
        width: integer(s.get("width")),
        height: integer(s.get("height")),
        fps: fps(s.get("avg_frame_rate")).or_else(|| fps(s.get("r_frame_rate"))),
        bit_rate: bitrate(s.get("bit_rate")),
    });
    let audio = audio_stream.map(|s| AudioInfo {
        codec: text(s.get("codec_name")),
        bit_rate: bitrate(s.get("bit_rate")),
        sample_rate: integer(s.get("sample_rate")),
        channels: integer(s.get("channels")),
    });

    let kind = if video.is_some() {
        "video"
    } else if audio.is_some() {
        "audio"
    } else {
        "unknown"
    };

    SourceInfo {
        path: path.to_string_lossy().into_owned(),
        kind: kind.to_string(),
        format_name: text(format.and_then(|f| f.get("format_name"))),
        duration_seconds: format
            .and_then(|f| f.get("duration"))
            .and_then(Json::as_f64)
            .filter(|v| *v > 0.0),
        video,
        audio,
    }
}

/// Best-effort inspection used by `closest`. Missing ffprobe or unreadable
/// input yields empty metadata and never blocks the conversion.
pub fn probe_for_conversion(path: &Path, verbose: bool) -> SourceInfo {
    match probe(path, verbose) {
        Ok(info) => info,
        Err(error) => {
            if verbose {
                eprintln!("[ffctx] source inspection skipped: {error}");
            }
            SourceInfo::default()
        }
    }
}

pub fn source_kind(path: &Path, info: &SourceInfo) -> String {
    if info.kind != "unknown" {
        return info.kind.clone();
    }
    match formats::from_path(path) {
        Some(format) => match format.kind {
            formats::Kind::Video => "video".to_string(),
            formats::Kind::Audio => "audio".to_string(),
            formats::Kind::Image => "image".to_string(),
        },
        None => "unknown".to_string(),
    }
}

/// Human-readable command line for `--verbose`. Each argument is quoted
/// independently so filenames containing spaces stay unambiguous.
pub fn describe(command: &Command) -> String {
    command
        .get_args()
        .map(|arg| shell_quote(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shell_quote(arg: &std::ffi::OsStr) -> String {
    let text = arg.to_string_lossy();
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=+".contains(c)) {
        text.into_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_video_and_audio_metadata() {
        let value = json::parse(
            r#"{"streams":[
                {"codec_type":"video","codec_name":"hevc","width":3840,"height":2160,"avg_frame_rate":"30000/1001","bit_rate":"12000000"},
                {"codec_type":"audio","codec_name":"aac","sample_rate":"48000","channels":2,"bit_rate":"256000"}
            ],"format":{"format_name":"mov,mp4,m4a","duration":"60.25"}}"#,
        )
        .unwrap();
        let info = from_probe_json(Path::new("C:\\a b\\in.mkv"), &value);
        assert_eq!(info.kind, "video");
        assert_eq!(info.duration_seconds, Some(60.25));
        let video = info.video.as_ref().unwrap();
        assert_eq!(video.codec, "hevc");
        assert_eq!((video.width, video.height), (Some(3840), Some(2160)));
        assert!((video.fps.unwrap() - 29.97).abs() < 0.01);
        assert_eq!(video.bit_rate, Some(12_000_000));
        let audio = info.audio.as_ref().unwrap();
        assert_eq!(audio.sample_rate, Some(48000));
        assert_eq!(audio.channels, Some(2));
        assert_eq!(audio.bit_rate, Some(256_000));
        assert_eq!(info.to_json().get("path").unwrap().as_str(), Some("C:\\a b\\in.mkv"));
    }

    #[test]
    fn tolerates_missing_fields() {
        let value = json::parse(r#"{"streams":[],"format":{}}"#).unwrap();
        let info = from_probe_json(Path::new("x.bin"), &value);
        assert_eq!(info.kind, "unknown");
        assert!(info.video.is_none());
        assert!(info.audio.is_none());
    }
}
