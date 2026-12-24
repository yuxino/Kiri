//! GIF export.
//!
//! Windows uses Media Foundation plus the Rust GIF encoder. macOS uses
//! AVFoundation frame decoding plus the streaming Rust GIF encoder.

#[cfg(windows)]
use std::path::{Path, PathBuf};

#[cfg(any(windows, test))]
use anyhow::{bail, Context, Result};

pub const GIF_CANCELLED: &str = "GIF_CONVERSION_CANCELLED";

/// Cancellation and library import have one winner. Keep the job registered
/// until native work has stopped, so a retry cannot overlap the old encoder.
#[derive(Clone, Default)]
pub struct GifControl(std::sync::Arc<std::sync::atomic::AtomicU8>);

impl GifControl {
    pub fn request_cancel(&self) -> bool {
        use std::sync::atomic::Ordering;
        self.0.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_ok()
            || self.is_cancelled()
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire) == 1
    }

    pub fn check(&self) -> anyhow::Result<()> {
        if self.is_cancelled() { anyhow::bail!(GIF_CANCELLED); }
        Ok(())
    }

    pub fn begin_commit(&self) -> anyhow::Result<()> {
        use std::sync::atomic::Ordering;
        self.0.compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| anyhow::anyhow!(GIF_CANCELLED))?;
        Ok(())
    }
}

pub type GifProgress<'a> = &'a mut dyn FnMut(&'static str, Option<f64>);

#[cfg(any(windows, test))]
pub fn scaled_dimensions(width: u32, height: u32, max_long_edge: u32) -> (u32, u32) {
    if width == 0 || height == 0 || max_long_edge == 0 {
        return (width, height);
    }
    let long_edge = width.max(height);
    if long_edge <= max_long_edge {
        return (width, height);
    }
    let scaled_width =
        ((u64::from(width) * u64::from(max_long_edge)) / u64::from(long_edge)).max(1) as u32;
    let scaled_height =
        ((u64::from(height) * u64::from(max_long_edge)) / u64::from(long_edge)).max(1) as u32;
    (scaled_width, scaled_height)
}

#[cfg(windows)]
fn temporary_gif_path() -> PathBuf {
    std::env::temp_dir().join(format!(
        "kiri-gif-{}.gif",
        uuid::Uuid::new_v4().to_string().to_lowercase()
    ))
}

#[cfg(windows)]
struct MediaFoundationGuard;

#[cfg(windows)]
impl MediaFoundationGuard {
    fn start() -> Result<Self> {
        use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .context("could not initialize COM for GIF conversion")?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                windows::Win32::System::Com::CoUninitialize();
                return Err(error).context("could not start Windows Media Foundation");
            }
        }
        Ok(Self)
    }
}

#[cfg(windows)]
impl Drop for MediaFoundationGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Media::MediaFoundation::MFShutdown();
            windows::Win32::System::Com::CoUninitialize();
        }
    }
}

#[cfg(windows)]
pub(crate) struct WindowsVideoReader {
    reader: windows::Win32::Media::MediaFoundation::IMFSourceReader,
    width: u32,
    height: u32,
    stride: i32,
    // Fields are dropped in declaration order. Keep Media Foundation alive
    // until after the source reader has released all decoder resources.
    _foundation: MediaFoundationGuard,
}

#[cfg(windows)]
impl WindowsVideoReader {
    pub(crate) fn open(video: &Path) -> Result<Self> {
        use windows::Win32::Media::MediaFoundation::{
            MFCreateAttributes, MFCreateMediaType, MFMediaType_Video,
            MFVideoFormat_RGB32, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
            MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ALL_STREAMS,
            MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        };

        let foundation = MediaFoundationGuard::start()?;
        let mut attributes = None;
        unsafe { MFCreateAttributes(&mut attributes, 2) }
            .context("could not create Media Foundation reader attributes")?;
        let attributes = attributes.context("Media Foundation returned no reader attributes")?;
        unsafe {
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        }

        let reader = crate::media_source_windows::open_reader(video, Some(&attributes))?;
        unsafe {
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true)?;
        }

        let output_type = unsafe { MFCreateMediaType() }
            .context("could not create the Windows GIF video format")?;
        unsafe {
            output_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                None,
                &output_type,
            )?;
        }

        let current_type =
            unsafe { reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32) }
                .context("could not read the decoded Windows video format")?;
        let frame_size = unsafe { current_type.GetUINT64(&MF_MT_FRAME_SIZE) }
            .context("the decoded Windows video has no frame size")?;
        let width = (frame_size >> 32) as u32;
        let height = frame_size as u32;
        if width == 0 || height == 0 {
            bail!("the decoded Windows video has invalid dimensions");
        }
        let stride = unsafe { current_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
            .map(|value| value as i32)
            .unwrap_or_else(|_| (width * 4) as i32);
        if stride == 0 {
            bail!("the decoded Windows video has an invalid row stride");
        }

        Ok(Self {
            reader,
            width,
            height,
            stride,
            _foundation: foundation,
        })
    }

    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn read_frame(&self) -> Result<Option<(i64, image::RgbaImage)>> {
        Ok(self.read_timed_frame()?.map(|(time, _, image)| (time, image)))
    }

    fn read_timed_frame(&self) -> Result<Option<(i64, Option<i64>, image::RgbaImage)>> {
        use windows::Win32::Media::MediaFoundation::{
            MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        };

        loop {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample = None;
            unsafe {
                self.reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else { continue };
            let buffer = unsafe { sample.ConvertToContiguousBuffer() }
                .context("could not read a decoded Windows video frame")?;
            let rgba = self.copy_bgra_frame(&buffer)?;
            return Ok(Some((timestamp, unsafe { sample.GetSampleDuration() }.ok(), rgba)));
        }
    }

    fn copy_bgra_frame(
        &self,
        buffer: &windows::Win32::Media::MediaFoundation::IMFMediaBuffer,
    ) -> Result<image::RgbaImage> {
        let row_bytes = usize::try_from(self.width)
            .ok()
            .and_then(|width| width.checked_mul(4))
            .context("decoded Windows video row is too wide")?;
        let stride = self.stride.unsigned_abs() as usize;
        if stride < row_bytes {
            bail!("decoded Windows video row stride is too small");
        }
        let required = stride
            .checked_mul(self.height as usize)
            .context("decoded Windows video frame is too large")?;
        let mut pointer = std::ptr::null_mut();
        let mut length = 0u32;
        unsafe { buffer.Lock(&mut pointer, None, Some(&mut length)) }
            .context("could not lock a decoded Windows video frame")?;
        let copy_result = (|| -> Result<image::RgbaImage> {
            if pointer.is_null() || (length as usize) < required {
                bail!(
                    "decoded Windows video frame has {} bytes; expected at least {required}",
                    length
                );
            }
            let bytes = unsafe { std::slice::from_raw_parts(pointer, length as usize) };
            let mut rgba = vec![0u8; row_bytes * self.height as usize];
            for y in 0..self.height as usize {
                // Source Reader's contiguous RGB32 output starts with the
                // display's top row for the normal positive-stride case.
                let source_y = if self.stride < 0 {
                    self.height as usize - 1 - y
                } else {
                    y
                };
                let source = &bytes[source_y * stride..source_y * stride + row_bytes];
                let target = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
                for (bgra, rgba) in source.chunks_exact(4).zip(target.chunks_exact_mut(4)) {
                    rgba.copy_from_slice(&[bgra[2], bgra[1], bgra[0], 255]);
                }
            }
            image::RgbaImage::from_raw(self.width, self.height, rgba)
                .context("could not assemble the decoded Windows video frame")
        })();
        let unlock_result = unsafe { buffer.Unlock() };
        if let Err(error) = unlock_result {
            return Err(error).context("could not unlock a decoded Windows video frame");
        }
        copy_result
    }
}

#[cfg(windows)]
pub fn video_dimensions(video: &Path) -> Result<(u32, u32)> {
    WindowsVideoReader::open(video).map(|reader| reader.dimensions())
}

#[cfg(windows)]
pub fn video_first_frame(video: &Path, max_long_edge: u32) -> Result<Vec<u8>> {
    use image::imageops::FilterType;

    let reader = WindowsVideoReader::open(video)?;
    let (_, mut frame) = reader
        .read_frame()?
        .context("the video did not contain a decodable frame")?;
    let (width, height) = scaled_dimensions(frame.width(), frame.height(), max_long_edge);
    if frame.width() != width || frame.height() != height {
        frame = image::imageops::resize(&frame, width, height, FilterType::Lanczos3);
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(frame)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .context("could not encode the video thumbnail")?;
    Ok(cursor.into_inner())
}

/// Exports a Windows MP4 to a looping GIF without FFmpeg.
#[cfg(windows)]
pub fn export_gif(video: &Path, max_long_edge: u32, fps: u32) -> Result<(PathBuf, f64)> {
    export_gif_controlled(video, max_long_edge, fps, None, &GifControl::default(), &mut |_, _| {})
}

#[cfg(windows)]
pub fn export_gif_controlled(video: &Path, max_long_edge: u32, fps: u32,
    source_duration: Option<f64>, control: &GifControl, progress: GifProgress<'_>) -> Result<(PathBuf, f64)> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use std::io::Write;

    control.check()?;
    progress("checking", None);
    {
        let reader = WindowsVideoReader::open(video)?;
        let mut count = 0;
        loop {
            control.check()?;
            if reader.read_frame()?.is_none() { break; }
            count += 1;
        }
        if count == 0 { bail!("the video did not contain a decodable frame"); }
    }
    control.check()?;
    progress("encoding", None);
    let reader = WindowsVideoReader::open(video)?;
    let (output_width, output_height) =
        scaled_dimensions(reader.width, reader.height, max_long_edge);
    let out_path = temporary_gif_path();
    let result = (|| -> Result<f64> {
        let file = std::fs::File::create(&out_path).context("could not create the GIF file")?;
        let mut writer = std::io::BufWriter::new(file);
        let mut encoder = GifEncoder::new_with_speed(&mut writer, 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .context("could not configure GIF looping")?;
        let duration = encode_windows_frames(&mut encoder, || reader.read_timed_frame(),
            (output_width, output_height), fps, source_duration, control)?;
        control.check()?;
        progress("finalizing", Some(1.0));
        drop(encoder);
        writer.flush().context("could not finish writing the GIF")?;
        Ok(duration)
    })();
    if result.is_err() { let _ = std::fs::remove_file(&out_path); }
    Ok((out_path, result.context("Kiri could not create the GIF file.")?))
}

// Hold one decoded image until the next timestamp gives its actual duration.
// Only resize images visible on the output grid. Sparse frames need a longer
// GIF delay, not a queue of repeated images.
#[cfg(any(windows, test))]
fn encode_windows_frames(
    encoder: &mut image::codecs::gif::GifEncoder<impl std::io::Write>,
    mut read: impl FnMut() -> Result<Option<(i64, Option<i64>, image::RgbaImage)>>,
    size: (u32, u32),
    fps: u32,
    source_duration: Option<f64>,
    control: &GifControl,
) -> Result<f64> {
    const SECOND: i64 = 10_000_000;
    const MAX_HOLD: i64 = u16::MAX as i64 * (SECOND / 100);
    let mut clock = crate::core::gif_timing::GifFrameClock::new(fps)
        .context("GIF frame rate must be between 1 and 60")?;
    control.check()?;
    let (origin, mut duration, mut image) = read()?.context("the video did not contain a decodable frame")?;
    let mut start = 0;
    let mut written = 0u128;
    loop {
        control.check()?;
        let next = read()?;
        control.check()?;
        let end = if let Some((time, _, _)) = &next {
            time.checked_sub(origin).filter(|&t| t >= start)
                .context("invalid Windows video timestamps")?
        } else {
            // A source edit list can trim the last decoded sample. Ignore stale
            // metadata and still present the final sample if both lengths are absent.
            let remaining = source_duration.filter(|s| s.is_finite() && *s > 0.0)
                .map(|s| (s * SECOND as f64).round() as i64 - start)
                .filter(|&d| d > 0 && d <= MAX_HOLD);
            let tail = match (duration.filter(|&d| d > 0 && d <= MAX_HOLD), remaining) {
                (Some(sample), Some(container)) => sample.min(container),
                (sample, container) => sample.or(container).unwrap_or(1),
            };
            start.checked_add(tail).context("invalid Windows video duration")?
        };
        // Use absolute 100 ns timestamps, avoiding cumulative rounding drift.
        // Bound a corrupt gap before iterating. GIF delays are 16-bit centiseconds.
        if end - start > MAX_HOLD { bail!("GIF frame delay is too long"); }
        let slot = (end as u128 * u128::from(fps)).div_ceil(SECOND as u128);
        if slot > written {
            let delay: u32 = (written..slot).map(|_| clock.next_delay_ms()).sum();
            if delay > u32::from(u16::MAX) * 10 { bail!("GIF frame delay is too long"); }
            if image.dimensions() != size {
                image = image::imageops::resize(&image, size.0, size.1, image::imageops::FilterType::Lanczos3);
            }
            encoder.encode_frame(image::Frame::from_parts(image, 0, 0,
                image::Delay::from_numer_denom_ms(delay, 1))).context("could not encode a GIF frame")?;
            written = slot;
        }
        let Some((_, sample_duration, pixels)) = next else { return Ok(clock.duration_seconds()); };
        start = end;
        duration = sample_duration;
        image = pixels;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_and_library_commit_have_one_winner() {
        for _ in 0..100 {
            let control = GifControl::default();
            let worker = control.clone();
            let commit = std::thread::spawn(move || worker.begin_commit().is_ok());
            let cancelled = control.request_cancel();
            assert_ne!(cancelled, commit.join().unwrap());
            if cancelled {
                assert_eq!(control.check().unwrap_err().to_string(), GIF_CANCELLED);
                assert!(control.request_cancel());
            } else {
                assert!(!control.request_cancel());
            }
        }
    }

    #[test]
    fn scaling_caps_landscape_and_portrait_long_edges() {
        assert_eq!(scaled_dimensions(1920, 1080, 720), (720, 405));
        assert_eq!(scaled_dimensions(1080, 1920, 720), (405, 720));
        assert_eq!(scaled_dimensions(640, 480, 720), (640, 480));
    }

    fn timed_gif(samples: &[(i64, Option<i64>)], seconds: Option<f64>) -> Result<(f64, Vec<image::Frame>)> {
        use image::AnimationDecoder;
        let mut bytes = Vec::new();
        let mut samples = samples.iter().enumerate();
        let duration = encode_windows_frames(&mut image::codecs::gif::GifEncoder::new(&mut bytes),
            || Ok(samples.next().map(|(i, &(time, duration))| {
                (time, duration, image::RgbaImage::from_pixel(1, 1, image::Rgba([i as u8, 0, 0, 255])))
            })), (1, 1), 12, seconds, &GifControl::default())?;
        let frames = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))?
            .into_frames().collect_frames()?;
        Ok((duration, frames))
    }

    #[test]
    fn windows_gif_keeps_sparse_screen_updates_for_their_actual_duration() {
        let samples: Vec<_> = (0..40).map(|i| (i * 2_500_000 - 42, Some(2_500_000))).collect();
        let (duration, frames) = timed_gif(&samples, None).unwrap();
        assert_eq!(duration, 10.0);
        assert_eq!(frames.len(), 40);
        assert!(frames.iter().all(|f| f.delay().numer_denom_ms() == (250, 1)));

        // A burst followed by a long hold must show the newest image in the gap.
        let (duration, frames) = timed_gif(&[(0, None), (100_000, None), (200_000, None),
            (5_000_000, None)], Some(1.0)).unwrap();
        assert_eq!(duration, 1.0);
        assert_eq!(frames[1].buffer().get_pixel(0, 0).0[0], 2);
        assert_eq!(frames[1].delay().numer_denom_ms(), (420, 1));
        assert_eq!(frames[2].delay().numer_denom_ms(), (500, 1));
    }

    #[test]
    fn windows_gif_bounds_bad_timestamps_and_handles_missing_or_trimmed_tails() {
        let single = [(123, Some(5_000_000))];
        assert_eq!(timed_gif(&single, Some(0.25)).unwrap().0, 0.25);
        for invalid in [None, Some(-1.0), Some(f64::NAN), Some(f64::INFINITY), Some(f64::MAX)] {
            assert_eq!(timed_gif(&single, invalid).unwrap().0, 0.5);
            assert_eq!(timed_gif(&[(0, None)], invalid).unwrap().0, 0.08);
        }
        assert!(timed_gif(&[(1, None), (0, None)], None).is_err());
        assert!(timed_gif(&[(i64::MIN, None), (i64::MAX, None)], None).is_err());
        assert!(timed_gif(&[(0, None), (i64::MAX, None)], None).is_err());
        assert!(timed_gif(&[], None).is_err());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires KIRI_TEST_MP4 to point at a local H.264 MP4 fixture"]
    fn windows_media_foundation_export_smoke() {
        let fixture = std::env::var_os("KIRI_TEST_MP4").expect("KIRI_TEST_MP4 is not set");
        let (gif, _) = export_gif(Path::new(&fixture), 720, 12).unwrap();
        let bytes = std::fs::read(&gif).unwrap();
        assert!(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"));
        println!("native GIF fixture: {}", gif.display());
    }
}
