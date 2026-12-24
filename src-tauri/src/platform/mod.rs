//! Cross-platform helpers: clipboard, focus, file reveal, global click
//! and key monitoring, and capture-exclusion of Kiri's own windows.

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "linux")]
pub mod linux_recording_indicator;

#[cfg(target_os = "macos")]
pub use macos as current;

#[cfg(windows)]
pub use windows as current;

#[cfg(target_os = "linux")]
pub use linux as current;

use std::path::Path;
use std::sync::Arc;

#[cfg(any(windows, test))]
use std::time::Duration;

use anyhow::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicrophoneAccess {
    Authorized,
    Unsupported,
    Denied,
}

/// Native presentation roles for Kiri's short-lived capture and feedback
/// windows. The role keeps macOS Space behavior centralized without changing
/// the corresponding Windows window configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransientWindowRole {
    CaptureOverlay,
    RecordingCountdown,
    RecordingControls,
    RecordingRegion,
    RecordingInk,
    ScrollCaptureRegion,
    CompletionFeedback,
    ClickRipple,
    KeystrokeOverlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TransientWindowPolicy {
    pub can_join_all_spaces: bool,
    pub full_screen_auxiliary: bool,
    pub stationary: bool,
    pub screen_saver_level: bool,
    pub accessibility_hidden: bool,
}

impl TransientWindowRole {
    const fn policy(self) -> TransientWindowPolicy {
        TransientWindowPolicy {
            can_join_all_spaces: true,
            full_screen_auxiliary: true,
            stationary: matches!(
                self,
                Self::ClickRipple | Self::KeystrokeOverlay | Self::RecordingRegion
                    | Self::RecordingInk | Self::ScrollCaptureRegion
            ),
            // Preserve the existing native levels: capture UI and completion
            // feedback use the screen-saver level, while the click ripple and
            // the keystroke overlay continue to rely on their always-on-top
            // window configuration.
            screen_saver_level: !matches!(
                self,
                Self::ClickRipple | Self::KeystrokeOverlay | Self::RecordingRegion | Self::RecordingInk
            ),
            // Only the passive scrolling mask is decorative; its sibling
            // controls and every other existing role retain their AX behavior.
            accessibility_hidden: matches!(self, Self::ScrollCaptureRegion),
        }
    }
}

/// Applies the native policy for a transient Kiri window. macOS requires
/// explicit collection behavior to appear in another app's full-screen Space.
pub fn configure_transient_window(window: &tauri::WebviewWindow, role: TransientWindowRole) {
    #[cfg(target_os = "macos")]
    macos::configure_transient_window(window, role.policy());

    #[cfg(target_os = "linux")]
    if linux::is_wayland_session()
        && matches!(
            role,
            TransientWindowRole::CaptureOverlay | TransientWindowRole::RecordingCountdown
        )
    {
        // The compositor controls Wayland top-level placement. The Linux first
        // release uses one display, so full-screen is the portable way to
        // guarantee the capture canvas matches that display.
        if let Err(error) = window.set_fullscreen(true) {
            log::warn!("Could not make the capture window full-screen: {error}");
        }
    }

    #[cfg(windows)]
    let _ = (window, role);
}

#[cfg(any(windows, test))]
fn physical_transient_frame(
    frame: crate::core::geometry::Rect,
    backing_scale: f64,
) -> (i32, i32, u32, u32) {
    let scale = backing_scale.max(1.0);
    (
        (frame.x * scale).round() as i32,
        (frame.y * scale).round() as i32,
        (frame.width * scale).round().max(1.0) as u32,
        (frame.height * scale).round().max(1.0) as u32,
    )
}

/// Corrects transient window geometry after creation. Tao chooses a monitor
/// for logical builder coordinates by trying each monitor's scale factor;
/// that is ambiguous on Windows mixed-DPI desktops. Repositioning with an
/// explicit physical frame keeps overlays on the display that was captured.
pub fn place_transient_window(
    window: &tauri::WebviewWindow,
    frame: crate::core::geometry::Rect,
    backing_scale: f64,
) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        let (x, y, width, height) = physical_transient_frame(frame, backing_scale);
        window.set_position(tauri::PhysicalPosition::new(x, y))?;
        window.set_size(tauri::PhysicalSize::new(width, height))?;
    }

    #[cfg(not(windows))]
    let _ = (window, frame, backing_scale);

    Ok(())
}

/// Writes PNG bytes to the system clipboard as an image.
pub fn write_image_to_clipboard(png: &[u8]) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux::write_image_to_clipboard(png)
    }
    #[cfg(windows)]
    {
        windows::write_image_to_clipboard(png)
    }
    #[cfg(target_os = "macos")]
    {
        let image = image::load_from_memory(png).map_err(|error| anyhow::anyhow!(error))?;
        let rgba = image.into_rgba8();
        let (width, height) = rgba.dimensions();
        let data = rgba.into_raw();
        let mut clipboard = arboard::Clipboard::new().map_err(|error| anyhow::anyhow!(error))?;
        clipboard
            .set_image(arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: std::borrow::Cow::Owned(data),
            })
            .map_err(|error| anyhow::anyhow!(error))
    }
}

// ---------------------------------------------------------------------------
// Clipboard contention and failure reporting (Windows)
// ---------------------------------------------------------------------------

/// How a clipboard write failed, as far as Kiri can tell. Copy commands return
/// their error text to the renderer, which shows it through `t()`, so every
/// failure maps to a dictionary key and never to native or crate text.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClipboardFailure {
    /// Another application or thread holds the clipboard open.
    Busy,
    /// The payload could not be prepared or placed on the clipboard.
    Failed,
}

#[cfg(any(windows, test))]
impl ClipboardFailure {
    /// The user-facing message key for this failure.
    const fn message(self) -> &'static str {
        match self {
            Self::Busy => "The clipboard is busy. Try copying again.",
            Self::Failed => "Couldn't copy this capture.",
        }
    }

    fn failed(error: impl std::fmt::Display) -> Self {
        // The native reason (for example a Win32 message) belongs in the log
        // for diagnosis; it must never reach the user interface.
        log::error!("Clipboard write failed: {error}");
        Self::Failed
    }
}

/// A copy command returns its error text to the renderer, so the `anyhow`
/// error carries only the dictionary key.
#[cfg(windows)]
impl From<ClipboardFailure> for anyhow::Error {
    fn from(failure: ClipboardFailure) -> Self {
        anyhow::anyhow!(failure.message())
    }
}

/// A positive DIB height keeps compatibility with apps that cannot paste
/// top-down bitmaps. Preserve the original straight alpha channel.
#[cfg(any(windows, test))]
fn write_bottom_up_bgra(rgba: &image::RgbaImage, out: &mut [u8]) {
    let stride = rgba.width() as usize * 4;
    for (dest, src) in out.chunks_exact_mut(stride).zip(rgba.chunks_exact(stride).rev()) {
        for (dst, pixel) in dest.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            dst.copy_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
}

/// Bound contention with clipboard managers and other applications. Only
/// opening the clipboard is retried; payload preparation runs once.
#[cfg(any(windows, test))]
const CLIPBOARD_BUSY_ATTEMPTS: usize = 8;
#[cfg(any(windows, test))]
const CLIPBOARD_BUSY_RETRY_DELAY: Duration = Duration::from_millis(50);

/// Runs `operation` until it stops reporting a busy clipboard, at most
/// `CLIPBOARD_BUSY_ATTEMPTS` times. A busy clipboard is always reported before
/// anything is written, so every attempt starts from the untouched clipboard.
#[cfg(any(windows, test))]
fn retry_clipboard_busy<T>(
    mut operation: impl FnMut() -> Result<T, ClipboardFailure>,
    mut wait: impl FnMut(Duration),
) -> Result<T, ClipboardFailure> {
    let mut attempts = CLIPBOARD_BUSY_ATTEMPTS;
    loop {
        let outcome = operation();
        if !matches!(outcome, Err(ClipboardFailure::Busy)) || attempts == 1 {
            return outcome;
        }
        attempts -= 1;
        wait(CLIPBOARD_BUSY_RETRY_DELAY);
    }
}

/// Reads image pixels only for an explicit Paste Image action.
pub fn read_image_from_clipboard() -> Result<Vec<u8>> {
    #[cfg(target_os = "linux")]
    {
        linux::read_image_from_clipboard()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| anyhow::anyhow!(error))?;
        let image = clipboard.get_image().map_err(|_| anyhow::anyhow!("The clipboard has no image."))?;
        let width = u32::try_from(image.width).map_err(|_| anyhow::anyhow!("Clipboard image is too large."))?;
        let height = u32::try_from(image.height).map_err(|_| anyhow::anyhow!("Clipboard image is too large."))?;
        if !clipboard_image_dimensions_supported(width, height) {
            return Err(anyhow::anyhow!("Clipboard image is too large."));
        }
        let pixels = image::RgbaImage::from_raw(width, height, image.bytes.into_owned())
            .ok_or_else(|| anyhow::anyhow!("Clipboard image is invalid."))?;
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(pixels).write_to(&mut png, image::ImageFormat::Png)?;
        Ok(png.into_inner())
    }
}

fn clipboard_image_dimensions_supported(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= crate::core::scroll_document::MAX_SCROLL_WIDTH
        && height <= crate::core::scroll_document::MAX_SCROLL_HEIGHT
        && u64::from(width) * u64::from(height) * 4 <= 128 * 1024 * 1024
}

/// Writes plain text to the system clipboard.
pub fn write_text_to_clipboard(text: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux::write_text_to_clipboard(text)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| anyhow::anyhow!(error))?;
        clipboard
            .set_text(text.to_string())
            .map_err(|error| anyhow::anyhow!(error))
    }
}

/// Writes an existing regular file to the system clipboard as a file item.
pub fn write_file_to_clipboard(path: &Path) -> Result<()> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        anyhow::anyhow!(
            "The file could not be accessed for copying ({}): {error}",
            path.display()
        )
    })?;
    if !metadata.is_file() {
        anyhow::bail!(
            "Only an existing regular file can be copied ({}).",
            path.display()
        );
    }

    #[cfg(target_os = "linux")]
    {
        linux::write_file_to_clipboard(path)
    }
    #[cfg(windows)]
    { windows::write_file_to_clipboard(path) }
    #[cfg(target_os = "macos")]
    {
        let mut clipboard = arboard::Clipboard::new()
            .map_err(|error| anyhow::anyhow!("The system clipboard is unavailable: {error}"))?;
        clipboard.set().file_list(&[path]).map_err(|error| {
            anyhow::anyhow!("The file could not be copied to the clipboard: {error}")
        })
    }
}

/// Shows a window without activating Kiri or moving keyboard focus to it.
pub fn show_window_without_activation(
    app: &tauri::AppHandle,
    label: &str,
    role: TransientWindowRole,
) {
    #[cfg(target_os = "macos")]
    current::show_window_without_activation(app, label, role.policy());

    #[cfg(any(windows, target_os = "linux"))]
    {
        let _ = role;
        current::show_window_without_activation(app, label);
    }
}

/// Activate the application with the given PID (focus restoration).
pub fn activate_application(pid: u32) {
    current::activate_application(pid);
}

/// Reveal a file in Finder / Explorer.
pub fn reveal_path(path: &Path) -> Result<()> {
    #[cfg(windows)]
    { current::reveal_path(path) }
    #[cfg(not(windows))]
    { current::reveal_path(path); Ok(()) }
}

/// Returns (pid, name) of the frontmost application.
pub fn frontmost_application() -> Option<(u32, Option<String>)> {
    current::frontmost_application()
}

/// Starts a global click listener (mouse down anywhere on the system).
/// The callback receives the click position in the primary display's
/// top-left-oriented coordinates.
pub fn start_click_monitor(
    callback: Arc<dyn Fn(f64, f64) + Send + Sync>,
) -> Result<Box<dyn ClickMonitorHandle + Send>> {
    current::start_click_monitor(callback)
}

pub trait ClickMonitorHandle: Send + Sync {
    fn stop(self: Box<Self>);
}

/// Starts a global key listener (key down anywhere on the system). The
/// callback receives one non-modifier key press; its label exists only for
/// the on-screen overlay and is never logged or stored.
pub fn start_key_monitor(
    callback: Arc<dyn Fn(crate::core::key_combo::KeyStroke) + Send + Sync>,
) -> Result<Box<dyn KeyMonitorHandle + Send>> {
    current::start_key_monitor(callback)
}

pub trait KeyMonitorHandle: Send + Sync {
    fn stop(self: Box<Self>);
}

/// Excludes (or re-includes) one of Kiri's windows from screen capture.
pub fn set_window_capture_excluded(app: &tauri::AppHandle, label: &str, excluded: bool) {
    current::set_window_capture_excluded(app, label, excluded);
}

/// macOS-only: the CGWindowID of a window (used for SCK exceptingWindows).
#[cfg(target_os = "macos")]
pub fn window_capture_id(app: &tauri::AppHandle, label: &str) -> Option<u32> {
    macos::window_capture_id(app, label)
}

#[cfg(any(windows, target_os = "linux"))]
pub fn window_capture_id(_app: &tauri::AppHandle, _label: &str) -> Option<u32> {
    None
}

/// Windows-only activation hook for the capture overlay.
#[cfg(windows)]
pub fn activate_self() {
    current::activate_self();
}

/// True when microphone capture is available (macOS 15+; Windows: always).
pub fn mic_supported() -> bool {
    current::mic_supported()
}

/// Requests microphone access when the platform supports recording it.
/// A denied or restricted grant is reported explicitly so recording never
/// starts with a silently empty microphone track.
pub fn request_microphone_access() -> Result<MicrophoneAccess> {
    current::request_microphone_access()
}

/// Makes a window click-through so it never blocks the cursor.
pub fn set_window_click_through(app: &tauri::AppHandle, label: &str) {
    current::set_window_click_through(app, label);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        physical_transient_frame, retry_clipboard_busy, ClipboardFailure, TransientWindowRole,
        CLIPBOARD_BUSY_ATTEMPTS, CLIPBOARD_BUSY_RETRY_DELAY,
    };

    #[test]
    fn clipboard_dib_rows_are_bottom_up_bgra_with_straight_alpha() {
        let rgba = image::RgbaImage::from_raw(
            2, 2, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0, 13, 14, 15, 255],
        ).unwrap();
        let mut pixels = [0; 16];
        super::write_bottom_up_bgra(&rgba, &mut pixels);
        assert_eq!(pixels, [11, 10, 9, 0, 15, 14, 13, 255, 3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn a_busy_clipboard_is_retried_until_the_write_succeeds() {
        let mut waits = Vec::new();
        let mut calls = 0;
        let outcome = retry_clipboard_busy(
            || {
                calls += 1;
                if calls < 4 {
                    Err(ClipboardFailure::Busy)
                } else {
                    Ok(calls)
                }
            },
            |delay| waits.push(delay),
        );

        assert_eq!(outcome, Ok(4));
        assert_eq!(waits, vec![CLIPBOARD_BUSY_RETRY_DELAY; 3]);
    }

    #[test]
    fn a_persistently_busy_clipboard_stops_after_the_bounded_attempts() {
        let mut waits = Vec::new();
        let mut calls = 0;
        let outcome = retry_clipboard_busy(
            || {
                calls += 1;
                Err::<(), _>(ClipboardFailure::Busy)
            },
            |delay| waits.push(delay),
        );

        assert_eq!(outcome, Err(ClipboardFailure::Busy));
        assert_eq!(calls, CLIPBOARD_BUSY_ATTEMPTS);
        assert_eq!(waits.len(), CLIPBOARD_BUSY_ATTEMPTS - 1);
        assert!(waits.iter().all(|delay| *delay == CLIPBOARD_BUSY_RETRY_DELAY));
        assert!(waits.iter().sum::<Duration>() <= Duration::from_millis(500));
    }

    #[test]
    fn only_a_busy_clipboard_is_retried() {
        let mut waits = Vec::new();
        let mut calls = 0;
        let failed = retry_clipboard_busy(
            || {
                calls += 1;
                Err::<(), _>(ClipboardFailure::Failed)
            },
            |delay| waits.push(delay),
        );
        assert_eq!(failed, Err(ClipboardFailure::Failed));
        assert_eq!((calls, waits.len()), (1, 0));

        let mut calls = 0;
        let copied = retry_clipboard_busy(
            || {
                calls += 1;
                Ok::<_, ClipboardFailure>(())
            },
            |_| waits.push(CLIPBOARD_BUSY_RETRY_DELAY),
        );
        assert_eq!(copied, Ok(()));
        assert_eq!((calls, waits.len()), (1, 0));
    }

    #[test]
    fn clipboard_failures_report_dictionary_keys_without_native_text() {
        assert_eq!(
            ClipboardFailure::Busy.message(),
            "The clipboard is busy. Try copying again."
        );
        assert_eq!(
            ClipboardFailure::Failed.message(),
            "Couldn't copy this capture."
        );
        // The reported Win32 failure ("Thread does not have a clipboard open")
        // must never become the message the user sees.
        let failure = ClipboardFailure::failed("SetClipboardData failed: 线程没有打开的剪贴板");
        assert_eq!(failure, ClipboardFailure::Failed);
        assert!(!failure.message().contains("剪贴板"));
    }

    #[test]
    fn clipboard_images_allow_long_captures_within_the_rgba_budget() {
        use super::clipboard_image_dimensions_supported as supported;
        use crate::core::scroll_document::MAX_SCROLL_HEIGHT;

        assert!(supported(1440, 12_000));
        assert!(supported(1024, MAX_SCROLL_HEIGHT));
        assert!(supported(8192, 4096));
        assert!(!supported(8192, 4097));
        assert!(!supported(1025, MAX_SCROLL_HEIGHT));
        assert!(!supported(1, MAX_SCROLL_HEIGHT + 1));
        assert!(!supported(8193, 1));
        assert!(!supported(0, 1));
        assert!(!supported(1, 0));
        assert!(!supported(u32::MAX, u32::MAX));
    }

    #[test]
    fn transient_windows_join_full_screen_spaces() {
        for role in [
            TransientWindowRole::CaptureOverlay,
            TransientWindowRole::RecordingCountdown,
            TransientWindowRole::RecordingControls,
            TransientWindowRole::RecordingRegion,
            TransientWindowRole::RecordingInk,
            TransientWindowRole::ScrollCaptureRegion,
            TransientWindowRole::CompletionFeedback,
            TransientWindowRole::ClickRipple,
            TransientWindowRole::KeystrokeOverlay,
        ] {
            let policy = role.policy();
            assert!(policy.can_join_all_spaces, "{role:?}");
            assert!(policy.full_screen_auxiliary, "{role:?}");
        }
    }

    #[test]
    fn recording_feedback_is_stationary_without_changing_existing_window_levels() {
        for role in [
            TransientWindowRole::CaptureOverlay,
            TransientWindowRole::RecordingCountdown,
            TransientWindowRole::RecordingControls,
            TransientWindowRole::CompletionFeedback,
        ] {
            let policy = role.policy();
            assert!(!policy.stationary, "{role:?}");
            assert!(policy.screen_saver_level, "{role:?}");
        }

        let ripple = TransientWindowRole::ClickRipple.policy();
        assert!(ripple.stationary);
        assert!(!ripple.screen_saver_level);
        let keys = TransientWindowRole::KeystrokeOverlay.policy();
        assert!(keys.stationary);
        assert!(!keys.screen_saver_level);
        let ink = TransientWindowRole::RecordingInk.policy();
        assert!(ink.stationary);
        assert!(!ink.screen_saver_level, "ink must stay beneath controls");
    }

    #[test]
    fn only_passive_scroll_region_is_hidden_from_accessibility() {
        for role in [
            TransientWindowRole::CaptureOverlay,
            TransientWindowRole::RecordingCountdown,
            TransientWindowRole::RecordingControls,
            TransientWindowRole::RecordingRegion,
            TransientWindowRole::RecordingInk,
            TransientWindowRole::ScrollCaptureRegion,
            TransientWindowRole::CompletionFeedback,
            TransientWindowRole::ClickRipple,
            TransientWindowRole::KeystrokeOverlay,
        ] {
            assert_eq!(role.policy().accessibility_hidden,
                role == TransientWindowRole::ScrollCaptureRegion, "{role:?}");
        }
    }

    #[test]
    fn windows_mixed_dpi_frames_round_trip_to_physical_monitor_bounds() {
        assert_eq!(
            physical_transient_frame(
                crate::core::geometry::Rect::new(960.0, 0.0, 1280.0, 720.0),
                2.0,
            ),
            (1920, 0, 2560, 1440)
        );
        assert_eq!(
            physical_transient_frame(
                crate::core::geometry::Rect::new(-1280.0, 180.0, 1280.0, 720.0),
                2.0,
            ),
            (-2560, 360, 2560, 1440)
        );
    }
}
