//! GIF size/quality levels. One pure function maps a level to encoder settings.

use serde::{Deserialize, Serialize};

use super::policy::RecordingPolicy;

/// User-selectable GIF export quality. `High` is the historical export, so a
/// missing, unreadable, or unknown preference keeps the previous GIF bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GifQuality {
    #[default]
    High,
    Medium,
    Low,
}

/// Scaling and frame sampling for one export. GIF size follows pixels × frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GifExportSettings {
    pub max_long_edge: u32,
    pub frames_per_second: u32,
}

impl GifQuality {
    pub fn processing_detail(self) -> &'static str {
        match self {
            Self::High => "12 fps · 720 px long edge",
            Self::Medium => "10 fps · 540 px long edge",
            Self::Low => "8 fps · 360 px long edge",
        }
    }

    /// The only place that maps a level to encoder settings. Every value stays
    /// inside what all three platform exporters accept (edge > 0, 1..=60 fps).
    pub fn export_settings(self) -> GifExportSettings {
        match self {
            Self::High => GifExportSettings {
                max_long_edge: RecordingPolicy::MAXIMUM_GIF_LONG_EDGE,
                frames_per_second: RecordingPolicy::GIF_FRAMES_PER_SECOND,
            },
            Self::Medium => GifExportSettings {
                max_long_edge: 540,
                frames_per_second: 10,
            },
            Self::Low => GifExportSettings {
                max_long_edge: 360,
                frames_per_second: 8,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::gif_timing::GifFrameClock;

    #[test]
    fn default_quality_keeps_the_historical_export() {
        assert_eq!(GifQuality::default(), GifQuality::High);
        let settings = GifQuality::default().export_settings();
        assert_eq!(settings.max_long_edge, 720);
        assert_eq!(settings.frames_per_second, 12);
        assert_eq!(settings.max_long_edge, RecordingPolicy::MAXIMUM_GIF_LONG_EDGE);
        assert_eq!(settings.frames_per_second, RecordingPolicy::GIF_FRAMES_PER_SECOND);
    }

    #[test]
    fn every_level_is_encodable_and_only_ever_shrinks_the_export() {
        let levels = [
            GifQuality::High.export_settings(),
            GifQuality::Medium.export_settings(),
            GifQuality::Low.export_settings(),
        ];
        for level in levels {
            assert!(level.max_long_edge > 0);
            assert!(GifFrameClock::new(level.frames_per_second).is_some());
        }
        for pair in levels.windows(2) {
            assert!(pair[0].max_long_edge > pair[1].max_long_edge);
            assert!(pair[0].frames_per_second > pair[1].frames_per_second);
        }
        // Pixel × frame budget: Medium does under half the encoder work of
        // High, and Low under a fifth.
        let relative_work = |level: GifExportSettings| {
            (f64::from(level.max_long_edge) / 720.0).powi(2)
                * (f64::from(level.frames_per_second) / 12.0)
        };
        assert!(relative_work(levels[1]) < 0.5);
        assert!(relative_work(levels[2]) < 0.2);
    }

    #[test]
    fn processing_detail_matches_the_encoder_for_every_quality() {
        for level in [GifQuality::High, GifQuality::Medium, GifQuality::Low] {
            let settings = level.export_settings();
            assert_eq!(
                level.processing_detail(),
                format!("{} fps · {} px long edge", settings.frames_per_second, settings.max_long_edge)
            );
        }
    }

    #[test]
    fn levels_round_trip_and_unknown_values_are_rejected() {
        for (level, text) in [
            (GifQuality::High, "\"high\""),
            (GifQuality::Medium, "\"medium\""),
            (GifQuality::Low, "\"low\""),
        ] {
            assert_eq!(serde_json::to_string(&level).unwrap(), text);
            assert_eq!(serde_json::from_str::<GifQuality>(text).unwrap(), level);
        }
        for unknown in ["\"ultra\"", "\"High\"", "null", "3", "{}"] {
            assert!(serde_json::from_str::<GifQuality>(unknown).is_err(), "{unknown}");
        }
    }
}
