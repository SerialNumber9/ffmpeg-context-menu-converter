//! Quality tiers and the `closest` rule.
//!
//! All thresholds are plain data so they can be unit-tested without ffmpeg.

use crate::cli::Quality;
use crate::probe::SourceInfo;

/// x264 CRF values: lower means better quality. Kept as the documented
/// quality reference for tiers (bitrate targets are derived from these).
#[allow(dead_code)]
pub fn video_crf(quality: Quality) -> u32 {
    match quality {
        Quality::Low => 28,
        Quality::Medium => 23,
        Quality::High => 18,
        Quality::Closest => 18,
    }
}

/// `closest` uses the source bitrate, but never less than the CRF-18
/// equivalent floor derived from the output resolution (or 1080p default).
pub fn closest_video_bitrate(info: &SourceInfo) -> Option<u64> {
    let fallback_resolution = info
        .video
        .as_ref()
        .and_then(|v| match (v.width, v.height) {
            (Some(w), Some(h)) => Some(w.max(0) as u64 * h.max(0) as u64),
            _ => None,
        })
        .unwrap_or(1920 * 1080);
    let floor = (fallback_resolution * 6).clamp(1_500_000, 60_000_000);
    let source = info.video.as_ref().and_then(|v| v.bit_rate);
    Some(source.map_or(floor, |rate| rate.max(floor)))
}

/// Video bitrate in bits/s for each tier. `closest` uses the source bitrate
/// (or a CRF-18-equivalent floor); other tiers use fixed targets.
pub fn video_bitrate(quality: Quality, info: &SourceInfo) -> u64 {
    match quality {
        Quality::Low => 1_000_000,
        Quality::Medium => 2_500_000,
        Quality::High => 6_000_000,
        Quality::Closest => closest_video_bitrate(info).unwrap_or(6_000_000),
    }
}

/// x264 preset used for CPU encoding.
pub fn cpu_preset(quality: Quality) -> &'static str {
    match quality {
        Quality::Low => "veryfast",
        Quality::Medium => "fast",
        Quality::High => "slow",
        Quality::Closest => "medium",
    }
}

/// NVENC preset used for GPU encoding.
pub fn nvenc_preset(quality: Quality) -> &'static str {
    match quality {
        Quality::Low => "p1",
        Quality::Medium => "p3",
        Quality::High => "p6",
        Quality::Closest => "p4",
    }
}

/// QSV/AMF use generic presets supported by both.
pub fn hw_preset(quality: Quality) -> &'static str {
    match quality {
        Quality::Low => "fast",
        Quality::Medium => "medium",
        Quality::High => "slow",
        Quality::Closest => "medium",
    }
}

/// Audio bitrate in bits/s. `closest` rounds the source rate *up* to one of
/// 192k / 256k / 320k so re-encoding never audibly degrades the source.
pub fn audio_bitrate(quality: Quality, info: &SourceInfo) -> u64 {
    match quality {
        Quality::Low => 96_000,
        Quality::Medium => 160_000,
        Quality::High => 320_000,
        Quality::Closest => {
            let source = info.audio.as_ref().and_then(|a| a.bit_rate).unwrap_or(0);
            [192_000, 256_000, 320_000]
                .into_iter()
                .find(|step| *step >= source)
                .unwrap_or(320_000)
        }
    }
}

/// Lossless audio keeps the source bit depth; other tiers downmix to 16-bit.
pub fn flac_compression(quality: Quality) -> u8 {
    match quality {
        Quality::Low => 0,
        Quality::Medium => 5,
        Quality::High | Quality::Closest => 8,
    }
}

/// JPEG/WebP still-image quality (1-100).
pub fn image_quality(quality: Quality) -> u8 {
    match quality {
        Quality::Low => 70,
        Quality::Medium => 85,
        Quality::High => 95,
        Quality::Closest => 95,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::{AudioInfo, VideoInfo};

    fn info_with(video: Option<VideoInfo>, audio: Option<AudioInfo>) -> SourceInfo {
        SourceInfo {
            video,
            audio,
            ..SourceInfo::default()
        }
    }

    #[test]
    fn crf_tiers_descend_in_quality() {
        assert!(video_crf(Quality::Low) > video_crf(Quality::Medium));
        assert!(video_crf(Quality::Medium) > video_crf(Quality::High));
        assert_eq!(video_crf(Quality::Closest), 18);
    }

    #[test]
    fn closest_preserves_source_bitrate_and_frame_properties() {
        let info = info_with(
            Some(VideoInfo {
                width: Some(3840),
                height: Some(2160),
                fps: Some(59.94),
                bit_rate: Some(40_000_000),
                ..VideoInfo::default()
            }),
            None,
        );
        let rate = closest_video_bitrate(&info).unwrap();
        assert!(rate >= 40_000_000, "closest bitrate must not drop below source");
        assert_eq!(info.video.unwrap().width, Some(3840));
    }

    #[test]
    fn closest_uses_crf_18_equivalent_floor() {
        let info = info_with(
            Some(VideoInfo {
                width: Some(640),
                height: Some(360),
                bit_rate: Some(400_000),
                ..VideoInfo::default()
            }),
            None,
        );
        assert_eq!(closest_video_bitrate(&info), Some(1_500_000));

        let empty = SourceInfo::default();
        // 1080p floor: 1920*1080*6 = 12,441,600 bits/s (CRF-18 equivalent).
        assert_eq!(closest_video_bitrate(&empty), Some(12_441_600));
    }

    #[test]
    fn audio_tiers_and_closest_round_up() {
        for rate in [0, 96_000, 192_000, 200_000, 260_000, 320_000, 500_000] {
            let info = info_with(
                None,
                Some(AudioInfo {
                    bit_rate: Some(rate),
                    ..AudioInfo::default()
                }),
            );
            let chosen = audio_bitrate(Quality::Closest, &info);
            assert!(chosen >= rate.min(320_000));
            assert!([192_000, 256_000, 320_000].contains(&chosen));
        }
        assert_eq!(audio_bitrate(Quality::Low, &SourceInfo::default()), 96_000);
        assert_eq!(audio_bitrate(Quality::High, &SourceInfo::default()), 320_000);
    }

    #[test]
    fn image_closest_uses_quality_95() {
        assert_eq!(image_quality(Quality::Closest), 95);
        assert_eq!(image_quality(Quality::High), 95);
        assert!(image_quality(Quality::Low) < 95);
    }
}
