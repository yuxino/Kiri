//! Property-based and exhaustive invariant verification covering core Kiri
//! state machines, geometry, security boundaries, and historical bug classes.
//!
//! Uses a deterministic SplitMix64 generator with zero external crate
//! dependencies so every failure reproduces identically on every platform.

use image::{Rgba, RgbaImage};

use crate::core::annotation::{
    AnnotationAppearance, AnnotationAppearancePatch, AnnotationColor, AnnotationPixelSize,
    CalloutStyle, LabelDirection, MosaicIntensity, MosaicShape, MosaicStyle, TextBackground,
    WatermarkMode,
};
use crate::core::geometry::Rect;
use crate::core::gif_timing::GifFrameClock;
use crate::core::ocr_provider::{
    is_local_network_url, is_loopback_url, CredentialMetadataChange, OcrProviderError,
    OcrProviderPreset, OcrProviderProtocol, OcrProviderStore, SaveProfileMetadata,
};
use crate::core::pin_placement::{
    fitted_reference_frame, CapturePinPlacement, RecentCapturePinPlacements,
};
use crate::core::policy::{RecordingOptions, RecordingOutputFormat, RecordingPolicy};
use crate::core::scroll_document::{ScrollDocument, ScrollUpdate};
use crate::core::video_project::{
    ProjectEffect, ProjectEffectKind, ProjectSegment, VideoEdit, VideoProject, VideoProjectPreset,
};
use crate::qr;
use crate::record::native_audio::NativeAudioResampler;
use crate::record::{AudioSampleFormat, AudioSpec};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn range_i64(&mut self, min: i64, max_inclusive: i64) -> i64 {
        let span = (max_inclusive as i128 - min as i128 + 1) as u128;
        min + ((self.next_u64() as u128 % span) as i64)
    }

    fn range_f64(&mut self, min: f64, max: f64) -> f64 {
        let unit = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
        min + (max - min) * unit
    }

    fn next_bool(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }
}

#[test]
fn prop_recording_policy_math_and_counterexample_invariants() {
    let mut rng = Rng::new(0x5a17_0001);

    // Explicit extreme counterexamples (overflow, NaN, +/-inf).
    for (w, h) in [
        (i64::MIN, i64::MIN),
        (i64::MAX, i64::MAX),
        (1_000_000_000, 1_000_000_000),
        (0, 0),
        (-50, 100),
    ] {
        let rate = RecordingPolicy::high_quality_bit_rate(w, h);
        assert!(
            (4_000_000..=40_000_000).contains(&rate),
            "bit rate out of range for ({w}, {h}): {rate}"
        );
    }

    for invalid in [None, Some(0.0), Some(-1.0), Some(f64::NAN), Some(f64::INFINITY), Some(f64::NEG_INFINITY)] {
        assert!(!RecordingPolicy::is_gif_eligible(invalid), "invalid duration {invalid:?}");
    }

    for non_finite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -100.0] {
        assert_eq!(RecordingPolicy::elapsed_label(non_finite), "00:00");
    }

    // Randomized property sweep across 5,000 samples.
    for _ in 0..5_000 {
        let raw = rng.range_i64(-10_000, 50_000);
        let even = RecordingPolicy::even_dimension(raw);
        assert!(even >= 2 && even % 2 == 0, "even_dimension({raw}) = {even}");
        if raw >= 2 {
            assert!(even <= raw && raw - even <= 1);
        }

        let w = rng.range_i64(-100, 20_000);
        let h = rng.range_i64(-100, 20_000);
        let rate = RecordingPolicy::high_quality_bit_rate(w, h);
        assert!((4_000_000..=40_000_000).contains(&rate));

        let pts = rng.range_f64(-50.0, 4_000.0);
        let scale = rng.range_f64(-2.0, 4.0);
        let px = RecordingPolicy::pixel_dimension(pts, scale);
        assert!(px >= 2 && px % 2 == 0);

        let dur = rng.range_f64(-10.0, 100_000.0);
        let label = RecordingPolicy::elapsed_label(dur);
        let parts: Vec<_> = label.split(':').collect();
        assert!(matches!(parts.len(), 2 | 3), "unexpected elapsed_label({dur}) = {label}");
        assert!(parts.iter().all(|part| part.chars().all(|c| c.is_ascii_digit())));
        assert_eq!(RecordingPolicy::is_gif_eligible(Some(dur)), dur > 0.0);
    }

    // Exhaustive check over all boolean/option combinations of RecordingOptions::normalized().
    for format in [RecordingOutputFormat::Mp4, RecordingOutputFormat::Gif] {
        for uses_countdown in [false, true] {
            for shows_cursor in [false, true] {
                for highlights_clicks in [false, true] {
                    for shows_keystrokes in [false, true] {
                        for mic in [None, Some(String::new()), Some("mic-1".to_string())] {
                            let opts = RecordingOptions {
                                output_format: format,
                                uses_countdown,
                                captures_system_audio: true,
                                captures_microphone: mic.is_some(),
                                microphone_device_id: mic,
                                shows_cursor,
                                highlights_clicks,
                                shows_keystrokes,
                            };
                            let norm = opts.normalized();
                            assert!(norm.uses_countdown);
                            if !norm.shows_cursor {
                                assert!(!norm.highlights_clicks);
                            }
                            assert_eq!(norm.shows_keystrokes, shows_keystrokes);
                            if let Some(id) = &norm.microphone_device_id {
                                assert!(!id.is_empty());
                            }
                            assert_eq!(norm.normalized(), norm, "normalization must be idempotent");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn exhaustive_gif_frame_clock_invariants() {
    for invalid in [0, 61, 62, 120, 1000, u32::MAX] {
        assert!(GifFrameClock::new(invalid).is_none());
    }
    // Exhaustively prove all 60 valid framerates stay strictly within 0.5cs over 600 frames.
    for fps in 1..=60 {
        let mut clock = GifFrameClock::new(fps).unwrap();
        let mut prev_duration = 0.0;
        for frame in 1..=600 {
            let delay = clock.next_delay_ms();
            assert!(delay >= 10 && delay.is_multiple_of(10), "fps={fps} frame={frame} delay={delay}");
            let duration = clock.duration_seconds();
            assert!(duration > prev_duration);
            prev_duration = duration;
            let exact = f64::from(frame) / f64::from(fps);
            assert!(
                (duration - exact).abs() <= 0.005_000_001,
                "fps={fps} frame={frame} duration={duration} exact={exact}"
            );
        }
    }
}

#[test]
fn prop_pin_placement_always_fits_originating_monitor() {
    let mut rng = Rng::new(0x5a17_0002);

    // Explicit counterexamples: negative selection offset & non-finite fields.
    let display = Rect::new(-1440.0, -200.0, 1440.0, 900.0);
    for selection in [
        Rect::new(-50.0, -30.0, 200.0, 150.0),
        Rect::new(2000.0, 2000.0, 10.0, 10.0),
        Rect::new(f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::NAN),
    ] {
        let placement = CapturePinPlacement::new(display, selection, 2.0, (400, 300));
        let physical = Rect::new(
            display.x * 2.0,
            display.y * 2.0,
            display.width * 2.0,
            display.height * 2.0,
        );
        assert!(
            placement.fits_monitor(physical, 2.0),
            "placement {:?} escaped display {:?} for selection {:?}",
            placement.frame,
            display,
            selection
        );
    }

    for _ in 0..3_000 {
        let dx = rng.range_f64(-3840.0, 3840.0).round();
        let dy = rng.range_f64(-2160.0, 2160.0).round();
        let dw = rng.range_f64(100.0, 3840.0).round();
        let dh = rng.range_f64(80.0, 2160.0).round();
        let scale = [1.0, 1.25, 1.5, 2.0][rng.next_usize(4)];
        let display = Rect::new(dx, dy, dw, dh);
        let selection = Rect::new(
            rng.range_f64(-200.0, dw + 200.0),
            rng.range_f64(-200.0, dh + 200.0),
            rng.range_f64(-50.0, dw + 400.0),
            rng.range_f64(-50.0, dh + 400.0),
        );
        let placement = CapturePinPlacement::new(display, selection, scale, (300, 200));
        let physical = Rect::new(dx * scale, dy * scale, dw * scale, dh * scale);
        assert!(placement.fits_monitor(physical, scale));
        assert!(placement.frame.width >= 80.0_f64.min(dw));
        assert!(placement.frame.height >= 60.0_f64.min(dh));

        // Fitted reference frame must stay wholly inside work_area.
        let pw = rng.range_i64(-10, 12_000);
        let ph = rng.range_i64(-10, 12_000);
        let fitted = fitted_reference_frame((pw, ph), scale, display);
        assert!(fitted.x >= display.x - 1e-6);
        assert!(fitted.y >= display.y - 1e-6);
        assert!(fitted.x + fitted.width <= display.x + display.width + 1e-6);
        assert!(fitted.y + fitted.height <= display.y + display.height + 1e-6);
        assert!(fitted.width > 0.0 && fitted.height > 0.0);
    }

    // LRU cap and stale-dimension rejection.
    let mut recent = RecentCapturePinPlacements::default();
    let sample = CapturePinPlacement::new(
        Rect::new(0.0, 0.0, 1920.0, 1080.0),
        Rect::new(10.0, 10.0, 200.0, 120.0),
        1.0,
        (200, 120),
    );
    let mut ids = Vec::new();
    for _ in 0..96 {
        let id = uuid::Uuid::new_v4();
        ids.push(id);
        recent.remember(id, sample);
    }
    for old in &ids[..32] {
        assert_eq!(recent.get(*old, (200, 120)), None);
    }
    for kept in &ids[32..] {
        assert_eq!(recent.get(*kept, (200, 120)), Some(sample));
        assert_eq!(recent.get(*kept, (201, 120)), None);
    }
}

#[test]
fn prop_qr_link_security_and_suspicious_invariants() {
    let corners = [[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]];
    let bidi_chars = [
        '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}',
        '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    ];

    // Bidi control anywhere in a URL must always be rejected AND flagged suspicious.
    for ch in bidi_chars {
        for payload in [
            format!("https://example.com/{ch}path"),
            format!("https://{ch}example.com/"),
            format!("{ch}https://example.com/"),
        ] {
            assert_eq!(qr::link(&payload), None, "bidi char U+{:04X} accepted", ch as u32);
            let desc = qr::describe(0, corners, Some(payload));
            assert!(desc.url.is_none());
            assert!(desc.suspicious, "bidi char U+{:04X} must be suspicious", ch as u32);
        }
    }

    // Forbidden schemes, backslashes, whitespace, control chars, and userinfo.
    for dangerous in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,hi",
        "vbscript:msgbox(1)",
        "ftp://example.com/file",
        "https://user:pass@example.com/",
        "https://user@example.com/",
        "https://example.com\\evil",
        " https://example.com/",
        "https://example.com/\n",
        "https://example.com/a b",
    ] {
        assert_eq!(qr::link(dangerous), None, "dangerous input accepted: {dangerous}");
    }

    // Localhost, IP literals, and Punycode must be flagged suspicious even when valid URLs.
    for suspect in [
        "http://localhost:8080/admin",
        "https://sub.localhost/test",
        "http://127.0.0.1/status",
        "http://[::1]:3000/",
        "https://xn--pple-43d.com/",
        "https://localhost./",
    ] {
        let desc = qr::describe(0, corners, Some(suspect.to_string()));
        assert!(desc.url.is_some(), "expected valid web URL: {suspect}");
        assert!(desc.suspicious, "expected suspicious flag for: {suspect}");
    }

    // Safe public HTTPS URLs remain valid and non-suspicious.
    let mut rng = Rng::new(0x5a17_0003);
    for _ in 0..500 {
        let slug = format!("item-{}", rng.next_u64() % 1_000_000);
        let url = format!("https://docs.example.org/v1/{slug}");
        let desc = qr::describe(0, corners, Some(url));
        assert!(desc.url.is_some());
        assert_eq!(desc.host.as_deref(), Some("docs.example.org"));
        assert!(!desc.suspicious);
    }
}

#[test]
fn prop_annotation_appearance_normalization_and_patch_orthogonality() {
    let mut rng = Rng::new(0x5a17_0004);
    let colors = [
        AnnotationColor::Violet,
        AnnotationColor::Cherry,
        AnnotationColor::Orange,
        AnnotationColor::Yellow,
        AnnotationColor::Mint,
        AnnotationColor::Blue,
        AnnotationColor::White,
        AnnotationColor::Black,
    ];

    for _ in 0..2_000 {
        let raw = AnnotationAppearance {
            color_preset: colors[rng.next_usize(colors.len())],
            text_background_style: if rng.next_bool() {
                TextBackground::Transparent
            } else {
                TextBackground::Dark
            },
            label_direction: if rng.next_bool() {
                LabelDirection::Left
            } else {
                LabelDirection::Right
            },
            mosaic_intensity: [MosaicIntensity::Soft, MosaicIntensity::Standard, MosaicIntensity::Strong]
                [rng.next_usize(3)],
            mosaic_style: if rng.next_bool() { MosaicStyle::Pixel } else { MosaicStyle::Blur },
            mosaic_shape: [MosaicShape::Brush, MosaicShape::Rectangle, MosaicShape::Ellipse]
                [rng.next_usize(3)],
            pen_width: rng.next_u64() as u16,
            shape_width: rng.next_u64() as u16,
            text_font_size: rng.next_u64() as u16,
            mosaic_brush_diameter: rng.next_u64() as u16,
            callout_size: rng.next_u64() as u16,
            callout_style: if rng.next_bool() { CalloutStyle::Filled } else { CalloutStyle::Outline },
            watermark_color: colors[rng.next_usize(colors.len())],
            watermark_font_size: rng.next_u64() as u16,
            watermark_opacity: rng.next_u64() as u16,
            watermark_rotation: rng.next_u64() as i16,
            watermark_mode: if rng.next_bool() { WatermarkMode::Single } else { WatermarkMode::Tiled },
            watermark_spacing: rng.next_u64() as u16,
        };
        let norm = raw.normalized();
        assert!((1..=24).contains(&norm.pen_width));
        assert!((1..=16).contains(&norm.shape_width));
        assert!((12..=64).contains(&norm.text_font_size));
        assert!((12..=120).contains(&norm.mosaic_brush_diameter));
        assert!((24..=72).contains(&norm.callout_size));
        assert!((12..=128).contains(&norm.watermark_font_size));
        assert!((0..=100).contains(&norm.watermark_opacity));
        assert!((-180..=180).contains(&norm.watermark_rotation));
        assert!((16..=512).contains(&norm.watermark_spacing));
        assert_eq!(norm.normalized(), norm);

        // Single-field patch must leave all other fields unchanged.
        let patched = AnnotationAppearancePatch {
            pen_width: Some(999),
            ..Default::default()
        }
        .apply(norm);
        assert_eq!(patched.pen_width, 24);
        assert_eq!(patched.shape_width, norm.shape_width);
        assert_eq!(patched.text_font_size, norm.text_font_size);
        assert_eq!(patched.watermark_rotation, norm.watermark_rotation);
    }
}

#[test]
fn prop_video_project_validation_invariants() {
    let mut rng = Rng::new(0x5a17_0005);

    let base_project = |segments: Vec<ProjectSegment>, effects: Vec<ProjectEffect>, duration: f64, playhead: f64| VideoProject {
        schema_version: 1,
        source_size: AnnotationPixelSize { width: 1280, height: 720 },
        source_duration: duration,
        edit: VideoEdit {
            segments,
            effects,
            annotations: Vec::new(),
            stickers: Vec::new(),
        },
        preset: VideoProjectPreset::Original,
        playhead,
    };

    for _ in 0..500 {
        let duration = rng.range_f64(2.0, 120.0);
        let count = rng.next_usize(5) + 1;
        let step = duration / (count as f64 * 2.0);
        let mut segments = Vec::with_capacity(count);
        for i in 0..count {
            let start = i as f64 * 2.0 * step;
            let end = start + step.max(0.05);
            let speed = Some(rng.range_f64(0.25, 4.0));
            segments.push(ProjectSegment { start, end, speed });
        }
        // Reordering non-overlapping segments must remain valid.
        segments.reverse();
        let valid = base_project(segments.clone(), Vec::new(), duration, rng.range_f64(0.0, duration));
        assert!(valid.validate().is_ok());

        // Out-of-bounds speed must always fail.
        let mut bad_speed = segments.clone();
        bad_speed[0].speed = Some(if rng.next_bool() { 0.24 } else { 4.01 });
        assert!(base_project(bad_speed, Vec::new(), duration, 0.0).validate().is_err());

        // Overlapping segments must always fail.
        if count >= 2 {
            let mut overlap = segments;
            overlap[1].start = overlap[0].start + (overlap[0].end - overlap[0].start) * 0.5;
            overlap[1].end = (overlap[0].end + 0.1).min(duration);
            if overlap[1].end > overlap[1].start {
                assert!(base_project(overlap, Vec::new(), duration, 0.0).validate().is_err());
            }
        }
    }

    // Overlapping Zoom / Frame / Fade effects must always fail.
    for kind in [ProjectEffectKind::Zoom, ProjectEffectKind::Frame, ProjectEffectKind::Fade] {
        let e1 = ProjectEffect {
            id: "eff-1".into(),
            kind,
            start: 1.0,
            end: 4.0,
            x: 0.1,
            y: 0.1,
            width: 0.5,
            height: 0.5,
            mask_style: None,
            strength: Some(0.5),
            transition: Some(0.2),
            color: Some(0x112233),
            layer: Some(0),
        };
        let e2 = ProjectEffect {
            id: "eff-2".into(),
            start: 3.5,
            end: 6.0,
            ..e1.clone()
        };
        assert!(base_project(vec![ProjectSegment { start: 0.0, end: 10.0, speed: None }], vec![e1, e2], 10.0, 0.0)
            .validate()
            .is_err());
    }
}

#[test]
fn prop_native_audio_resampler_chunk_invariance_and_zero_drift() {
    let mut rng = Rng::new(0x5a17_0006);
    for &rate in &[16_000u32, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000] {
        for &channels in &[1u32, 2] {
            let spec = AudioSpec {
                sample_rate: rate,
                channels,
                format: AudioSampleFormat::F32,
            };
            let total_frames = 1_500usize;
            let mut raw = Vec::with_capacity(total_frames * channels as usize * 4);
            for i in 0..(total_frames * channels as usize) {
                let sample = ((i as f32 * 0.037).sin() * 0.9).clamp(-1.0, 1.0);
                raw.extend_from_slice(&sample.to_ne_bytes());
            }

            let reference = NativeAudioResampler::default().convert(&raw, spec);
            assert_eq!(reference.len() / 2, total_frames * 48_000 / rate as usize);

            // Split the same byte stream across random callback frame sizes.
            let frame_bytes = channels as usize * 4;
            for _ in 0..8 {
                let mut resampler = NativeAudioResampler::default();
                let mut streamed = Vec::with_capacity(reference.len());
                let mut frame_offset = 0usize;
                while frame_offset < total_frames {
                    let take = (rng.next_usize(120) + 1).min(total_frames - frame_offset);
                    let start = frame_offset * frame_bytes;
                    let end = (frame_offset + take) * frame_bytes;
                    streamed.extend(resampler.convert(&raw[start..end], spec));
                    frame_offset += take;
                    assert_eq!(
                        streamed.len() / 2,
                        frame_offset * 48_000 / rate as usize,
                        "drift at rate={rate} ch={channels} offset={frame_offset}"
                    );
                }
                assert_eq!(
                    streamed, reference,
                    "chunk boundary mismatch at rate={rate} ch={channels}"
                );
            }
        }
    }
}

#[test]
fn prop_scroll_document_random_bidirectional_walks_preserve_exact_pixels() {
    let mut rng = Rng::new(0x5a17_0007);
    let width = 128u32;
    let page_height = 960u32;
    let frame_height = 192u32;

    // Deterministic high-detail synthetic page where every row is uniquely identifiable.
    let source = RgbaImage::from_fn(width, page_height, |x, y| {
        let mut v = (u64::from(y) + 1).wrapping_mul(0x9e37_79b9);
        v ^= (u64::from(x) + 7).wrapping_mul(0x85eb_ca6b);
        v ^= v >> 16;
        Rgba([(v >> 2) as u8, (v >> 10) as u8, (v >> 18) as u8, 255])
    });

    for trial in 0..10 {
        let start_y = rng.range_i64(200, 500) as u32;
        let mut doc = ScrollDocument::new(width, frame_height).unwrap();
        let crop = |y: u32| image::imageops::crop_imm(&source, 0, y, width, frame_height).to_image();

        assert_eq!(doc.push(crop(start_y)).unwrap(), ScrollUpdate::Started);
        let mut cur_y = start_y;
        let mut min_y = start_y;
        let mut max_y = start_y + frame_height;

        for step in 0..30 {
            let delta = rng.range_i64(-90, 90);
            let next_y = (i64::from(cur_y) + delta).clamp(0, i64::from(page_height - frame_height)) as u32;
            let update = doc.push(crop(next_y)).unwrap();
            assert!(
                !matches!(update, ScrollUpdate::Unmatched | ScrollUpdate::LimitReached),
                "trial={trial} step={step} cur={cur_y} next={next_y}: {update:?}"
            );
            cur_y = next_y;
            min_y = min_y.min(cur_y);
            max_y = max_y.max(cur_y + frame_height);

            let (dw, dh) = doc.dimensions();
            assert_eq!((dw, dh), (width, max_y - min_y));
            let (vp_top, vp_h) = doc.viewport();
            assert_eq!(vp_top, cur_y - min_y);
            assert_eq!(vp_h, frame_height);
            assert!(vp_top + vp_h <= dh);
        }

        let assembled = doc.image().unwrap();
        let expected = image::imageops::crop_imm(&source, 0, min_y, width, max_y - min_y).to_image();
        assert_eq!(assembled, expected, "trial={trial} stitched pixels diverged");

        // Random preview subregions must match the full stitched image byte-for-byte.
        for _ in 0..5 {
            let px = rng.next_usize(width as usize) as u32;
            let py = rng.next_usize((max_y - min_y) as usize) as u32;
            let pw = (rng.next_usize(width as usize) as u32).max(1);
            let ph = (rng.next_usize(128) as u32).max(1);
            let preview = doc.preview_region(px, py, pw, ph).unwrap();
            let cw = pw.min(width - px);
            let ch = ph.min(max_y - min_y - py);
            assert_eq!(
                preview,
                image::imageops::crop_imm(&assembled, px, py, cw, ch).to_image()
            );
        }
    }
}

#[test]
fn prop_ocr_provider_url_and_revision_invariants() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = OcrProviderStore::open(dir.path()).unwrap();

    // Invalid URLs (userinfo, query, fragment, non-HTTP(S) schemes) must always be rejected.
    for bad_url in [
        "ftp://example.com/v1",
        "file:///etc/hosts",
        "https://user:pass@api.example.com/v1",
        "https://api.example.com/v1?key=123",
        "https://api.example.com/v1#frag",
        "not a url",
    ] {
        let res = store.plan_save(
            SaveProfileMetadata {
                id: None,
                revision: None,
                name: "Test".into(),
                provider: OcrProviderPreset::CustomOpenAi,
                protocol: OcrProviderProtocol::OpenAiChatCompletions,
                base_url: bad_url.into(),
                model: "gpt-5-mini".into(),
            },
            CredentialMetadataChange::Preserve,
        );
        assert!(matches!(res, Err(OcrProviderError::InvalidRequest)), "accepted bad url: {bad_url}");
    }

    // Both base URLs and full /chat/completions endpoints must resolve to exactly one /chat/completions suffix.
    for (i, raw_url) in [
        "https://api.example.com/v1",
        "https://api.example.com/v1/",
        "https://api.example.com/v1/chat/completions",
        "http://127.0.0.1:11434/v1/",
        "http://192.168.1.50:8000/v1/chat/completions/",
    ]
    .into_iter()
    .enumerate()
    {
        let (next, profile) = store
            .plan_save(
                SaveProfileMetadata {
                    id: None,
                    revision: None,
                    name: format!("P{i}"),
                    provider: OcrProviderPreset::CustomOpenAi,
                    protocol: OcrProviderProtocol::OpenAiChatCompletions,
                    base_url: raw_url.into(),
                    model: "m".into(),
                },
                CredentialMetadataChange::Preserve,
            )
            .unwrap();
        let endpoint = profile.endpoint().unwrap();
        assert!(endpoint.path().ends_with("/chat/completions"));
        assert!(!endpoint.path().ends_with("/chat/completions/chat/completions"));
        store.commit(next).unwrap();

        // Stale revision update must be rejected.
        let conflict = store.plan_save(
            SaveProfileMetadata {
                id: Some(profile.id.clone()),
                revision: Some(profile.revision + 99),
                name: "Conflict".into(),
                provider: OcrProviderPreset::CustomOpenAi,
                protocol: OcrProviderProtocol::OpenAiChatCompletions,
                base_url: raw_url.into(),
                model: "m".into(),
            },
            CredentialMetadataChange::Preserve,
        );
        assert!(matches!(conflict, Err(OcrProviderError::RevisionConflict)));
    }

    // Proxy-bypass classification stays strictly allowlisted to exact loopback
    // and canonical RFC 1918 IPv4 literals; non-canonical/mapped literals must
    // never silently bypass system proxies.
    for loopback in [
        "http://localhost:11434/v1",
        "http://127.0.0.1:8080/v1",
        "http://[::1]:8080/v1",
    ] {
        let u = url::Url::parse(loopback).unwrap();
        assert!(is_loopback_url(&u), "expected loopback: {loopback}");
        assert!(is_local_network_url(&u), "expected local network: {loopback}");
    }
    for private in [
        "http://10.0.0.5/v1",
        "http://172.16.0.1/v1",
        "http://192.168.1.1/v1",
    ] {
        let u = url::Url::parse(private).unwrap();
        assert!(!is_loopback_url(&u), "unexpected loopback: {private}");
        assert!(is_local_network_url(&u), "expected private local network: {private}");
    }
    for must_use_proxy in [
        "https://api.openai.com/v1",
        "http://127.0.0.2:8080/v1",
        "http://foo.localhost:8080/v1",
        "http://[::ffff:127.0.0.1]:8080/v1",
        "http://[::ffff:192.168.1.1]/v1",
        "http://169.254.169.254/latest/meta-data",
        "http://172.15.0.1/v1",
        "http://172.32.0.1/v1",
    ] {
        let u = url::Url::parse(must_use_proxy).unwrap();
        assert!(!is_loopback_url(&u), "unexpected loopback: {must_use_proxy}");
        assert!(!is_local_network_url(&u), "unexpected proxy bypass: {must_use_proxy}");
    }
}
