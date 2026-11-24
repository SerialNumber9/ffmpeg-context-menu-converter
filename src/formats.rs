//! Supported container formats and their canonical ffmpeg muxer/extension.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub name: &'static str,
    pub ext: &'static str,
    pub format: &'static str,
    pub kind: Kind,
}

pub const FORMATS: &[Format] = &[
    // Video
    Format { name: "mp4", ext: "mp4", format: "mp4", kind: Kind::Video },
    Format { name: "mkv", ext: "mkv", format: "matroska", kind: Kind::Video },
    Format { name: "webm", ext: "webm", format: "webm", kind: Kind::Video },
    Format { name: "mov", ext: "mov", format: "mov", kind: Kind::Video },
    Format { name: "avi", ext: "avi", format: "avi", kind: Kind::Video },
    // Audio
    Format { name: "mp3", ext: "mp3", format: "mp3", kind: Kind::Audio },
    Format { name: "m4a", ext: "m4a", format: "ipod", kind: Kind::Audio },
    Format { name: "aac", ext: "m4a", format: "ipod", kind: Kind::Audio },
    Format { name: "flac", ext: "flac", format: "flac", kind: Kind::Audio },
    Format { name: "wav", ext: "wav", format: "wav", kind: Kind::Audio },
    Format { name: "ogg", ext: "ogg", format: "ogg", kind: Kind::Audio },
    // Image
    Format { name: "png", ext: "png", format: "image2", kind: Kind::Image },
    Format { name: "jpg", ext: "jpg", format: "image2", kind: Kind::Image },
    Format { name: "jpeg", ext: "jpg", format: "image2", kind: Kind::Image },
    Format { name: "webp", ext: "webp", format: "image2", kind: Kind::Image },
];

pub fn find(name: &str) -> Option<&'static Format> {
    let needle = name.trim().trim_start_matches('.').to_ascii_lowercase();
    FORMATS.iter().find(|f| f.name == needle)
}

/// Maps an input extension to a format entry so conversions can preserve
/// properties such as resolution, frame rate and bitrate in `closest` mode.
pub fn from_path(path: &std::path::Path) -> Option<&'static Format> {
    let ext = path.extension()?.to_str()?;
    find(ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_all_supported_formats() {
        for name in [
            "mp4", "mkv", "webm", "mov", "avi", "mp3", "m4a", "aac", "flac",
            "wav", "ogg", "png", "jpg", "webp",
        ] {
            assert!(find(name).is_some(), "missing format {name}");
        }
        assert_eq!(find(".JPG").unwrap().ext, "jpg");
        assert_eq!(find("aac").unwrap().ext, "m4a");
        assert!(find("exe").is_none());
    }
}
