//! Streaming conversion for native encoder audio inputs.

use super::{AudioSampleFormat, AudioSpec};

#[derive(Default)]
pub(crate) struct NativeAudioResampler {
    spec: Option<AudioSpec>,
    // Remainder of input_frames * 48_000 / source_rate, always below source_rate.
    phase: u64,
    previous: Option<[i16; 2]>,
}

impl NativeAudioResampler {
    pub(crate) fn convert(&mut self, bytes: &[u8], spec: AudioSpec) -> Vec<i16> {
        const OUTPUT_RATE: u64 = 48_000;
        if self.spec != Some(spec) {
            self.spec = Some(spec);
            self.phase = 0;
            self.previous = None;
        }
        if spec.sample_rate == 0 || spec.channels == 0 {
            return Vec::new();
        }
        let bytes_per_sample = spec.format.bytes_per_sample() as usize;
        let channels = spec.channels as usize;
        let Some(frame_bytes) = bytes_per_sample.checked_mul(channels) else {
            return Vec::new();
        };
        let input_frames = bytes.len() / frame_bytes;
        let rate = u64::from(spec.sample_rate);
        let output_frames = (input_frames as u64 * OUTPUT_RATE + self.phase) / rate;
        let mut output = Vec::with_capacity(output_frames as usize * 2);
        for frame in bytes.chunks_exact(frame_bytes) {
            let sample = |channel: usize| {
                let offset = channel * bytes_per_sample;
                match spec.format {
                    AudioSampleFormat::F32 => {
                        let value =
                            f32::from_ne_bytes(frame[offset..offset + 4].try_into().unwrap());
                        (value.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
                    }
                    #[cfg(any(windows, test))]
                    AudioSampleFormat::I16 => {
                        i16::from_ne_bytes(frame[offset..offset + 2].try_into().unwrap())
                    }
                    #[cfg(any(windows, test))]
                    AudioSampleFormat::U16 => {
                        let value =
                            u16::from_ne_bytes(frame[offset..offset + 2].try_into().unwrap());
                        (i32::from(value) - 32_768) as i16
                    }
                }
            };
            let current = [sample(0), sample(usize::from(channels > 1))];
            let previous = self.previous.unwrap_or(current);
            self.phase += OUTPUT_RATE;
            while self.phase >= rate {
                self.phase -= rate;
                if self.phase == 0 {
                    output.extend(current);
                    continue;
                }
                // Sample each output frame at its end on a causal input grid.
                // 48 kHz selects current exactly. Other rates interpolate from
                // the trailing frame, even when it belongs to an earlier callback.
                let fraction = (OUTPUT_RATE - self.phase) as f64 / OUTPUT_RATE as f64;
                for channel in 0..2 {
                    let from = f64::from(previous[channel]);
                    let to = f64::from(current[channel]);
                    output.push((from + (to - from) * fraction).round() as i16);
                }
            }
            self.previous = Some(current);
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::super::NativeAudioMixer;
    use super::*;

    fn mono_spec(sample_rate: u32) -> AudioSpec {
        AudioSpec {
            sample_rate,
            channels: 1,
            format: AudioSampleFormat::F32,
        }
    }

    fn pcm(samples: &[f32]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| sample.to_ne_bytes())
            .collect()
    }

    #[test]
    fn streaming_resampler_keeps_cumulative_fractional_frames() {
        for pattern in [&[448][..], &[440], &[256], &[1, 448, 7, 440, 3, 256]] {
            let mut resampler = NativeAudioResampler::default();
            let mut input_frames = 0;
            let mut output_frames = 0;
            for frames in pattern.iter().cycle().take(512) {
                input_frames += frames;
                output_frames += resampler
                    .convert(&pcm(&vec![0.25; *frames]), mono_spec(44_100))
                    .len()
                    / 2;
                assert_eq!(
                    output_frames,
                    input_frames * 48_000 / 44_100,
                    "pattern {pattern:?}, input frames {input_frames}"
                );
            }
        }
    }

    #[test]
    fn streaming_resampler_is_independent_of_callback_boundaries() {
        let samples: Vec<f32> = (0..2_048)
            .map(|frame| (frame % 512) as f32 / 512.0 - 0.5)
            .collect();
        for rate in [32_000, 44_100, 48_000, 88_200, 96_000] {
            let expected = NativeAudioResampler::default().convert(&pcm(&samples), mono_spec(rate));
            let mut resampler = NativeAudioResampler::default();
            let mut actual = Vec::new();
            let mut offset = 0;
            for frames in [1, 448, 7, 440, 3, 256].into_iter().cycle() {
                let end = (offset + frames).min(samples.len());
                actual.extend(resampler.convert(&pcm(&samples[offset..end]), mono_spec(rate)));
                offset = end;
                if offset == samples.len() {
                    break;
                }
            }
            assert_eq!(actual.len(), expected.len(), "sample rate {rate}");
            let mismatch = actual
                .iter()
                .zip(&expected)
                .position(|(actual, expected)| actual != expected);
            assert_eq!(mismatch, None, "sample rate {rate}");
        }
    }

    #[test]
    fn streaming_resampler_interpolates_across_callbacks() {
        let mut resampler = NativeAudioResampler::default();
        assert_eq!(resampler.convert(&pcm(&[0.0]), mono_spec(44_100)), [0, 0]);
        // The next output lies 0.8375 of the way from the previous frame to this one.
        assert_eq!(
            resampler.convert(&pcm(&[0.5]), mono_spec(44_100)),
            [13_721, 13_721]
        );
    }

    #[test]
    fn streaming_resampler_preserves_native_formats_and_channel_selection() {
        let i16_bytes: Vec<u8> = [i16::MIN, i16::MAX, 9_000, -5, 8, 1]
            .into_iter()
            .flat_map(i16::to_ne_bytes)
            .collect();
        let u16_bytes: Vec<u8> = [0u16, u16::MAX, 32_768, 32_767]
            .into_iter()
            .flat_map(u16::to_ne_bytes)
            .collect();
        let mut resampler = NativeAudioResampler::default();
        assert_eq!(
            resampler.convert(
                &i16_bytes,
                AudioSpec {
                    sample_rate: 48_000,
                    channels: 3,
                    format: AudioSampleFormat::I16
                }
            ),
            [i16::MIN, i16::MAX, -5, 8]
        );
        assert_eq!(
            resampler.convert(
                &u16_bytes,
                AudioSpec {
                    sample_rate: 48_000,
                    channels: 2,
                    format: AudioSampleFormat::U16
                }
            ),
            [i16::MIN, i16::MAX, 0, -1]
        );
        assert_eq!(
            resampler.convert(&pcm(&[-2.0, 0.5, f32::NAN, 2.0]), mono_spec(48_000)),
            [-32_767, -32_767, 16_383, 16_383, 0, 0, 32_767, 32_767]
        );
    }

    #[test]
    fn streaming_resampler_handles_tiny_empty_invalid_and_changed_streams() {
        let mut resampler = NativeAudioResampler::default();
        for _ in 0..3 {
            assert!(resampler
                .convert(&pcm(&[0.25]), mono_spec(192_000))
                .is_empty());
        }
        assert_eq!(
            resampler.convert(&pcm(&[0.5]), mono_spec(192_000)),
            [16_383, 16_383]
        );
        assert!(resampler.convert(&[], mono_spec(192_000)).is_empty());
        assert!(resampler.convert(&pcm(&[0.25]), mono_spec(0)).is_empty());
        assert!(resampler
            .convert(
                &pcm(&[0.25]),
                AudioSpec {
                    channels: 0,
                    ..mono_spec(48_000)
                }
            )
            .is_empty());
        assert_eq!(
            resampler.convert(&pcm(&[0.25]), mono_spec(48_000)),
            [8_191, 8_191]
        );
        resampler.convert(&pcm(&vec![0.0; 448]), mono_spec(44_100));
        // A changed format starts a fresh phase and must not interpolate old audio.
        assert_eq!(
            resampler.convert(
                &3_200i16.to_ne_bytes(),
                AudioSpec {
                    sample_rate: 44_100,
                    channels: 1,
                    format: AudioSampleFormat::I16
                }
            ),
            [3_200, 3_200]
        );
        assert!(resampler.convert(&[0], mono_spec(48_000)).is_empty());
    }

    #[test]
    fn streaming_resampler_retains_only_bounded_phase_for_long_inputs() {
        for rate in [44_100, 48_000, 96_000, u32::MAX] {
            let mut resampler = NativeAudioResampler::default();
            let mut input_frames = 0u64;
            let mut output_frames = 0u64;
            let chunks: Vec<Vec<u8>> = [1, 448, 7, 440, 3, 256]
                .into_iter()
                .map(|frames| pcm(&vec![0.25; frames]))
                .collect();
            for chunk in chunks.iter().cycle().take(20_000) {
                input_frames += (chunk.len() / 4) as u64;
                output_frames += resampler.convert(chunk, mono_spec(rate)).len() as u64 / 2;
                assert_eq!(output_frames, input_frames * 48_000 / u64::from(rate));
                assert!(resampler.phase < u64::from(rate));
            }
            // The state contains only the format, a fractional phase and one frame.
            assert!(std::mem::size_of_val(&resampler) <= 64);
        }
    }

    #[test]
    fn streaming_resampler_keeps_mixed_rate_audio_within_existing_drift_cap() {
        let mut system = NativeAudioResampler::default();
        let mut microphone = NativeAudioResampler::default();
        let mut mixer = NativeAudioMixer::new(true, true);
        let mut captured = [0u64; 2];
        let totals = [240 * 48_000, 240 * 44_100];
        let mut encoded_frames = 0;
        while captured != totals {
            let system_chunk = 480.min(totals[0] - captured[0]);
            let mic_chunk = 440.min(totals[1] - captured[1]);
            let index = if mic_chunk == 0
                || (system_chunk > 0
                    && (captured[0] + system_chunk) * 44_100 <= (captured[1] + mic_chunk) * 48_000)
            {
                0
            } else {
                1
            };
            let (resampler, frames, rate) = if index == 0 {
                (&mut system, system_chunk, 48_000)
            } else {
                (&mut microphone, mic_chunk, 44_100)
            };
            mixer
                .push(
                    index,
                    resampler.convert(&pcm(&vec![0.0; frames as usize]), mono_spec(rate)),
                )
                .unwrap_or_else(|error| panic!("at input frames {captured:?}: {error}"));
            captured[index] += frames;
            encoded_frames += mixer
                .drain(false)
                .iter()
                .map(|block| block.len() / 4)
                .sum::<usize>();
        }
        encoded_frames += mixer
            .drain(true)
            .iter()
            .map(|block| block.len() / 4)
            .sum::<usize>();
        assert_eq!(encoded_frames, 240 * 48_000);
    }
}
