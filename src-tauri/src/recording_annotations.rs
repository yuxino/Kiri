//! Live annotation is a single transparent window. Only ink is recorded.
//! The capture-excluded control panel owns the tools. No pointer coordinates
//! or document contents have to cross IPC or outlive the recording.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use uuid::Uuid;

use crate::core::geometry::Rect;
use crate::platform;
use crate::state::{AppState, RecordingFlow};

const INK: &str = "recording-ink";
const CONTROLS: &str = "control-panel";
const UNAVAILABLE: &str = "Live annotations are unavailable for this recording.";
const INPUT_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    #[default]
    Mouse,
    Pen,
    Arrow,
    Rectangle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    #[default]
    Cherry,
    Yellow,
    Blue,
    Mint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Undo,
    Clear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InkState {
    session_id: Uuid,
    ready: bool,
    tool: Tool,
    color: Color,
    continuous: bool,
    has_marks: bool,
    revision: u64,
    clear_id: u64,
    undo_id: u64,
}

impl InkState {
    fn drawing(self) -> bool {
        self.tool != Tool::Mouse
    }

    fn clear(&mut self) {
        self.release();
        self.has_marks = false;
        self.clear_id += 1;
    }

    fn release(&mut self) {
        self.tool = Tool::Mouse;
        self.continuous = false;
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Set {
                action: Some(Action::Clear),
                ..
            } => self.clear(),
            Change::Set {
                action: Some(Action::Undo),
                ..
            } => {
                if self.has_marks {
                    self.undo_id += 1;
                }
            }
            Change::Set {
                tool,
                continuous,
                color,
                ..
            } => {
                self.tool = tool.unwrap_or(self.tool);
                self.continuous = self.drawing() && continuous.unwrap_or(self.continuous);
                self.color = color.unwrap_or(self.color);
            }
            Change::Report {
                revision,
                has_marks,
                release,
            } if revision == self.revision => {
                self.has_marks = has_marks;
                if release {
                    self.release();
                }
            }
            Change::Pause => self.clear(),
            _ => {}
        }
    }
}

// Keep native WebView ownership out of the recording state machine. On
// Windows, dropping a WebviewWindow pulls GUI-only imports into headless
// test binaries that do not carry the application's activation manifest.
trait InkSurface: Send + Sync {
    fn set_drawing(&self, drawing: bool) -> Result<(), String>;
    fn hide_surface(&self);
    fn close_surface(&self);
    #[cfg(target_os = "macos")]
    fn capture_id(&self) -> Option<u32>;
}

impl InkSurface for WebviewWindow {
    fn set_drawing(&self, drawing: bool) -> Result<(), String> {
        set_input(self, drawing)
    }
    fn hide_surface(&self) {
        let _ = self.hide();
    }
    fn close_surface(&self) {
        let _ = self.close();
    }
    #[cfg(target_os = "macos")]
    fn capture_id(&self) -> Option<u32> {
        let window = self.clone();
        dispatch2::run_on_main(move |_| {
            let ptr = window.ns_window().ok()?;
            let native = unsafe { ptr.cast::<objc2_app_kit::NSWindow>().as_ref() }?;
            u32::try_from(native.windowNumber()).ok()
        })
    }
}

#[derive(Default)]
pub struct RecordingInk {
    // Keep the actual handle. Cleanup of a stale session must never find a
    // replacement window by label and turn off its input.
    window: Option<Arc<dyn InkSurface>>,
    renderer_ready: bool,
    state: InkState,
    last_report: Option<Instant>,
    foreground_pid: Option<u32>,
    // Same units as the click hook (Quartz points or Win32 physical pixels).
    controls: Option<Rect>,
}

impl RecordingInk {
    pub fn ready(&self) -> bool {
        self.state.ready
    }

    fn snapshot(&self, session_id: Uuid) -> InkState {
        InkState {
            session_id,
            ..self.state
        }
    }

    pub fn set_controls(&mut self, frame: Rect, scale: f64) {
        let factor = if cfg!(windows) { scale } else { 1.0 };
        self.controls = Some(Rect::new(
            frame.x * factor,
            frame.y * factor,
            frame.width * factor,
            frame.height * factor,
        ));
    }

    pub fn suppress_click(&self, x: f64, y: f64) -> bool {
        self.state.drawing()
            || self.controls.is_some_and(|bounds| {
                x >= bounds.x
                    && y >= bounds.y
                    && x < bounds.x + bounds.width
                    && y < bounds.y + bounds.height
            })
    }

    fn expired(&self, now: Instant) -> bool {
        (self.state.drawing() || self.state.has_marks)
            && self
                .last_report
                .is_none_or(|time| now.saturating_duration_since(time) >= INPUT_TIMEOUT)
    }

    fn observe_foreground(&mut self, revision: u64, pid: u32) {
        if revision != self.state.revision || !self.state.drawing() {
            return;
        }
        if self.foreground_pid.is_none_or(|previous| previous == pid) {
            return;
        }
        // The first mouse-down after a global shortcut can activate Kiri's
        // overlay on macOS. Track that handoff without invalidating pointer-up
        // or renewing the input timeout. Switching back still ends drawing.
        if cfg!(target_os = "macos") && pid == std::process::id() {
            self.foreground_pid = Some(pid);
        } else {
            self.state.release();
        }
    }

    fn changed(&mut self, before: InkState, now: Instant, foreground: Option<u32>) -> bool {
        self.state.ready = self.window.is_some() && self.renderer_ready;
        if self.state == before {
            return false;
        }
        self.state.revision += 1;
        if self.state.drawing() != before.drawing() {
            self.foreground_pid = foreground.filter(|_| self.state.drawing());
            self.last_report = Some(now);
        }
        true
    }
}

enum Change {
    RendererReady,
    Installed(Arc<dyn InkSurface>),
    Set {
        tool: Option<Tool>,
        continuous: Option<bool>,
        color: Option<Color>,
        action: Option<Action>,
    },
    Report {
        revision: u64,
        has_marks: bool,
        release: bool,
    },
    Pause,
    Foreground {
        revision: u64,
        pid: u32,
    },
}

fn require_session(flow: &RecordingFlow, id: Uuid) -> Result<(), String> {
    if flow.session_id == id && flow.configuration.is_some() && !flow.is_finalizing {
        Ok(())
    } else {
        Err("This recording is no longer active.".into())
    }
}

fn caller(window: &WebviewWindow, label: &str, session: Uuid) -> Result<(), String> {
    if window.label() == label
        && window.url().is_ok_and(|url| {
            url.query_pairs()
                .any(|(key, value)| key == "session" && value == session.to_string())
        })
    {
        Ok(())
    } else {
        Err("This command is unavailable from this window.".into())
    }
}

fn publish(app: &AppHandle, snapshot: InkState) {
    for label in [INK, CONTROLS] {
        let _ = app.emit_to(label, "recording-ink-state", snapshot);
    }
}

/// All native hit-testing changes, including shortcut and timeout actions,
/// run in order on the UI thread. Never dispatch with the recording lock held.
fn submit(app: &AppHandle, id: Uuid, change: Change) -> Result<InkState, String> {
    let handle = app.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    let issued = Instant::now();
    app.run_on_main_thread(move || {
        // Do not arm an overlay after an IPC/shortcut caller already timed out.
        if issued.elapsed() < INPUT_TIMEOUT
            || matches!(change, Change::Pause | Change::Foreground { .. })
        {
            let _ = sender.send(apply(&handle, id, change));
        }
    })
    .map_err(|error| error.to_string())?;
    receiver
        .recv_timeout(INPUT_TIMEOUT)
        .map_err(|_| UNAVAILABLE.to_string())?
}

fn apply(app: &AppHandle, id: Uuid, change: Change) -> Result<InkState, String> {
    let foreground = if matches!(change, Change::Set { tool: Some(_), .. }) {
        platform::frontmost_application().map(|(pid, _)| pid)
    } else {
        None
    };
    let now = Instant::now();
    let (snapshot, window, switched) = {
        let state = app.state::<AppState>();
        let mut flow = state.recording.lock().unwrap();
        require_session(&flow, id)?;
        let live = flow.is_recording && !flow.is_transitioning && !flow.is_paused;
        let ink = &mut flow.ink;
        let before = ink.state;
        match change {
            Change::RendererReady => ink.renderer_ready = true,
            Change::Installed(window) => ink.window = Some(window),
            Change::Pause | Change::Foreground { .. } if ink.window.is_none() => {
                return Ok(ink.snapshot(id));
            }
            Change::Foreground { revision, pid } => ink.observe_foreground(revision, pid),
            Change::Pause => ink.state.apply(change),
            _ if !live || !ink.ready() => return Err(UNAVAILABLE.into()),
            Change::Report { revision, .. } if revision != before.revision => {
                return Ok(ink.snapshot(id));
            }
            Change::Report { .. } => {
                ink.last_report = Some(now);
                ink.state.apply(change);
            }
            Change::Set { .. } => ink.state.apply(change),
        }
        if !ink.changed(before, now, foreground) {
            return Ok(ink.snapshot(id));
        }
        if before.ready != ink.ready() {
            crate::shortcut_settings::update_annotation_scope(app, live && ink.ready());
        }
        (
            ink.snapshot(id),
            ink.window.clone(),
            before.drawing() != ink.state.drawing(),
        )
    };
    if switched {
        let window = window.ok_or(UNAVAILABLE)?;
        if let Err(error) = window.set_drawing(snapshot.drawing()) {
            log::warn!("Could not change live drawing input: {error}");
            disable(app, id);
            return Err(UNAVAILABLE.into());
        }
    }
    publish(app, snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub fn get_recording_ink(
    app: AppHandle,
    window: WebviewWindow,
    session_id: Uuid,
) -> Result<InkState, String> {
    caller(&window, CONTROLS, session_id)?;
    let state = app.state::<AppState>();
    let flow = state.recording.lock().unwrap();
    require_session(&flow, session_id)?;
    Ok(flow.ink.snapshot(session_id))
}

#[tauri::command]
pub fn recording_ink_ready(
    app: AppHandle,
    window: WebviewWindow,
    session_id: Uuid,
) -> Result<InkState, String> {
    caller(&window, INK, session_id)?;
    submit(&app, session_id, Change::RendererReady)
}

#[tauri::command]
pub fn set_recording_ink(
    app: AppHandle,
    window: WebviewWindow,
    session_id: Uuid,
    tool: Option<Tool>,
    continuous: Option<bool>,
    color: Option<Color>,
    action: Option<Action>,
) -> Result<InkState, String> {
    caller(&window, CONTROLS, session_id)?;
    submit(
        &app,
        session_id,
        Change::Set {
            tool,
            continuous,
            color,
            action,
        },
    )
}

#[tauri::command]
pub fn report_recording_ink(
    app: AppHandle,
    window: WebviewWindow,
    session_id: Uuid,
    revision: u64,
    has_marks: bool,
    release: bool,
) -> Result<InkState, String> {
    caller(&window, INK, session_id)?;
    submit(
        &app,
        session_id,
        Change::Report {
            revision,
            has_marks,
            release,
        },
    )
}

pub fn shortcut(app: &AppHandle, session_id: Uuid, clear: bool) -> Result<(), String> {
    submit(
        app,
        session_id,
        Change::Set {
            tool: Some(Tool::Pen),
            continuous: Some(false),
            color: None,
            action: clear.then_some(Action::Clear),
        },
    )
    .map(|_| ())
}

pub fn pause(app: &AppHandle, session_id: Uuid) {
    if !cfg!(target_os = "linux") && submit(app, session_id, Change::Pause).is_err() {
        disable(app, session_id);
    }
}

pub fn watchdog(app: &AppHandle, session_id: Uuid) {
    let (expired, pid, revision) = {
        let state = app.state::<AppState>();
        let flow = state.recording.lock().unwrap();
        if flow.session_id != session_id || !flow.is_recording || !flow.ink.ready() {
            return;
        }
        (
            flow.ink.expired(Instant::now()),
            flow.ink.foreground_pid,
            flow.ink.state.revision,
        )
    };
    if expired {
        disable(app, session_id);
    } else if let Some(previous) = pid {
        if let Some((pid, _)) =
            platform::frontmost_application().filter(|(pid, _)| *pid != previous)
        {
            let _ = submit(app, session_id, Change::Foreground { revision, pid });
        }
    }
}

fn disable(app: &AppHandle, id: Uuid) {
    detach(app, id, false);
}

fn detach(app: &AppHandle, id: Uuid, destroyed: bool) {
    let (window, snapshot) = {
        let state = app.state::<AppState>();
        let mut flow = state.recording.lock().unwrap();
        if flow.session_id != id || flow.is_finalizing {
            return;
        }
        let ink = &mut flow.ink;
        let Some(window) = ink.window.take() else {
            return;
        };
        let before = ink.state;
        ink.state.clear();
        ink.changed(before, Instant::now(), None);
        crate::shortcut_settings::update_annotation_scope(app, false);
        (window, ink.snapshot(id))
    };
    if !destroyed {
        close(window);
    }
    publish(app, snapshot);
}

/// Release immediately, but keep the last painted frame until capture drains.
pub fn release(ink: &RecordingInk) {
    if let Some(window) = &ink.window {
        if window.set_drawing(false).is_err() {
            window.hide_surface();
        }
    }
}

pub fn close_session(ink: RecordingInk) {
    if let Some(window) = ink.window {
        close(window);
    }
}

fn close(window: Arc<dyn InkSurface>) {
    let _ = window.set_drawing(false);
    window.hide_surface();
    window.close_surface();
}

#[cfg(target_os = "macos")]
fn set_input(window: &WebviewWindow, drawing: bool) -> Result<(), String> {
    // Tao schedules set_ignore_cursor_events asynchronously on AppKit.
    // Change it synchronously so the next desktop click really passes through.
    let window = window.clone();
    dispatch2::run_on_main(move |_| {
        let ptr = window.ns_window().map_err(|error| error.to_string())?;
        let native =
            unsafe { ptr.cast::<objc2_app_kit::NSWindow>().as_ref() }.ok_or(UNAVAILABLE)?;
        native.setIgnoresMouseEvents(!drawing);
        if native.ignoresMouseEvents() == drawing {
            return Err(UNAVAILABLE.into());
        }
        Ok(())
    })
}

#[cfg(windows)]
fn set_input(window: &WebviewWindow, drawing: bool) -> Result<(), String> {
    platform::windows::set_recording_ink_input(window, drawing).map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn set_input(_: &WebviewWindow, _: bool) -> Result<(), String> {
    Err(UNAVAILABLE.into())
}

#[cfg(not(target_os = "linux"))]
pub fn prepare(app: &AppHandle, configuration: &crate::state::RecordingConfiguration, id: Uuid) {
    if let Err(error) = create(app, configuration, id) {
        log::warn!("Live annotations disabled for this recording: {error}");
    }
}

#[cfg(not(target_os = "linux"))]
fn create(
    app: &AppHandle,
    configuration: &crate::state::RecordingConfiguration,
    id: Uuid,
) -> Result<(), String> {
    use tauri::{WebviewUrl, WebviewWindowBuilder, WindowEvent};
    let controls = app.get_webview_window(CONTROLS).ok_or(UNAVAILABLE)?;
    #[cfg(windows)]
    platform::windows::require_window_capture_exclusion(&controls)
        .map_err(|error| error.to_string())?;
    let region = configuration.region;
    let frame = Rect::new(
        configuration.screen_frame.x + region.x,
        configuration.screen_frame.y + region.y,
        region.width,
        region.height,
    );
    let window = WebviewWindowBuilder::new(
        app,
        INK,
        WebviewUrl::App(format!("index.html?window={INK}&session={id}").into()),
    )
    .title("kiri")
    .inner_size(frame.width, frame.height)
    .position(frame.x, frame.y)
    .visible(false)
    .focused(false)
    .focusable(false)
    .accept_first_mouse(true)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .build()
    .map_err(|error| error.to_string())?;
    let install = || -> Result<(), String> {
        platform::place_transient_window(&window, frame, configuration.backing_scale)
            .map_err(|error| error.to_string())?;
        #[cfg(windows)]
        platform::windows::pin_webview_to_display_scale(&window, configuration.backing_scale);
        // build() on the async recording worker queues creation on Tao's
        // event loop. A direct main-queue AppKit call can run ahead of that
        // event, especially on a second recording. Read geometry through Tao
        // first so that the NSWindow exists before accessing its raw handle.
        #[cfg(target_os = "macos")]
        let _ = window
            .inner_size()
            .map_err(|error| format!("Creating ink surface: {error}"))?;
        set_input(&window, false).map_err(|error| format!("Preparing ink input: {error}"))?;
        for surface in [&window, &controls] {
            let app = app.clone();
            let is_ink = surface.label() == INK;
            surface.on_window_event(move |event| {
                if matches!(event, WindowEvent::Destroyed) {
                    // Never request a native handle from a destroyed window.
                    detach(&app, id, is_ink);
                }
            });
        }
        // This must be visible before ScreenCaptureKit enumerates on-screen
        // windows. Keep it empty and passive until drawing is explicitly armed.
        platform::show_window_without_activation(
            app,
            INK,
            platform::TransientWindowRole::RecordingInk,
        );
        if !window.is_visible().unwrap_or(false) {
            return Err(UNAVAILABLE.into());
        }
        submit(app, id, Change::Installed(Arc::new(window.clone())))?;
        Ok(())
    };
    if let Err(error) = install() {
        close(Arc::new(window));
        return Err(error);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn capture_window_id(app: &AppHandle, id: Uuid) -> Option<u32> {
    let window = {
        let state = app.state::<AppState>();
        let flow = state.recording.lock().unwrap();
        require_session(&flow, id).ok()?;
        flow.ink.window.clone()?
    };
    window.capture_id()
}

#[cfg(target_os = "macos")]
pub fn check_capture(app: &AppHandle, id: Uuid, included: bool) {
    if !included {
        disable(app, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(tool: Tool, continuous: bool) -> Change {
        Change::Set {
            tool: Some(tool),
            continuous: Some(continuous),
            color: None,
            action: None,
        }
    }

    fn action(action: Action) -> Change {
        Change::Set {
            tool: None,
            continuous: None,
            color: None,
            action: Some(action),
        }
    }

    fn report(revision: u64, has_marks: bool, release: bool) -> Change {
        Change::Report {
            revision,
            has_marks,
            release,
        }
    }

    fn transition(ink: &mut RecordingInk, change: Change, now: Instant) {
        let before = ink.state;
        if let Change::Foreground { revision, pid } = change {
            ink.observe_foreground(revision, pid);
        } else {
            ink.state.apply(change);
        }
        ink.changed(before, now, Some(42));
    }

    #[test]
    fn failed_passthrough_hides_the_surface_before_capture_drains() {
        #[derive(Default)]
        struct Surface(std::sync::Mutex<Vec<&'static str>>);
        impl InkSurface for Surface {
            fn set_drawing(&self, drawing: bool) -> Result<(), String> {
                assert!(!drawing);
                self.0.lock().unwrap().push("release");
                Err("native window unavailable".into())
            }
            fn hide_surface(&self) {
                self.0.lock().unwrap().push("hide");
            }
            fn close_surface(&self) {
                self.0.lock().unwrap().push("close");
            }
            #[cfg(target_os = "macos")]
            fn capture_id(&self) -> Option<u32> {
                None
            }
        }
        let surface = Arc::new(Surface::default());
        let ink = RecordingInk {
            window: Some(surface.clone()),
            ..Default::default()
        };
        release(&ink);
        assert_eq!(*surface.0.lock().unwrap(), ["release", "hide"]);
        close_session(ink);
        assert_eq!(
            *surface.0.lock().unwrap(),
            ["release", "hide", "release", "hide", "close"]
        );
    }

    #[test]
    fn single_stroke_returns_input_without_erasing_the_visible_mark() {
        let mut ink = RecordingInk::default();
        let now = Instant::now();
        assert!(!ink.ready());
        assert!(!ink.state.drawing());
        transition(&mut ink, set(Tool::Pen, false), now);
        assert!(ink.state.drawing());
        assert_eq!(ink.foreground_pid, Some(42));
        transition(&mut ink, report(1, true, true), now);
        assert!(!ink.state.drawing());
        assert!(ink.state.has_marks);
        assert_eq!(ink.foreground_pid, None);
        transition(&mut ink, report(2, false, false), now);
        assert!(!ink.state.has_marks);
        assert_eq!(ink.state.revision, 3);
    }

    #[test]
    fn undo_preserves_the_selected_tool_and_clear_invalidates_late_pointer_up() {
        let now = Instant::now();
        let mut ink = RecordingInk::default();
        transition(&mut ink, set(Tool::Arrow, true), now);
        transition(&mut ink, report(1, true, false), now);
        transition(&mut ink, action(Action::Undo), now);
        assert_eq!(ink.state.undo_id, 1);
        assert_eq!(ink.state.tool, Tool::Arrow);
        assert!(ink.state.continuous);
        transition(&mut ink, action(Action::Clear), now);
        assert!(!ink.state.has_marks);
        assert!(!ink.state.continuous);
        assert_eq!(ink.state.tool, Tool::Mouse);
        assert_eq!(ink.state.clear_id, 1);
        let cleared = ink.state;
        transition(&mut ink, report(3, true, false), now);
        assert_eq!(ink.state, cleared);
        transition(&mut ink, set(Tool::Rectangle, false), now);
        transition(&mut ink, report(3, true, true), now);
        assert_eq!(ink.state.tool, Tool::Rectangle);
        assert!(!ink.state.has_marks);
    }

    #[test]
    fn pause_resets_pending_input_and_visible_marks_but_not_color() {
        let now = Instant::now();
        let mut ink = RecordingInk::default();
        ink.state.color = Color::Mint;
        transition(&mut ink, set(Tool::Rectangle, true), now);
        transition(&mut ink, report(1, true, false), now);
        transition(&mut ink, Change::Pause, now);
        assert_eq!(ink.state.tool, Tool::Mouse);
        assert_eq!(ink.state.color, Color::Mint);
        assert_eq!(ink.state.clear_id, 1);
        assert!(!ink.state.has_marks);
        assert!(!ink.state.continuous);
        assert!(!ink.expired(now + INPUT_TIMEOUT));
    }

    #[test]
    fn first_click_after_a_shortcut_preserves_the_mac_stroke_until_pointer_up() {
        let now = Instant::now();
        let mut ink = RecordingInk::default();
        transition(&mut ink, set(Tool::Pen, false), now);
        let revision = ink.state.revision;
        let kiri = std::process::id();
        ink.foreground_pid = Some(kiri + 1);
        transition(
            &mut ink,
            Change::Foreground {
                revision,
                pid: kiri,
            },
            now,
        );
        assert_eq!(ink.state.drawing(), cfg!(target_os = "macos"));
        if cfg!(target_os = "macos") {
            assert_eq!(ink.foreground_pid, Some(kiri));
            assert_eq!(ink.state.revision, revision);
            assert!(ink.expired(now + INPUT_TIMEOUT));
            transition(&mut ink, report(revision, true, true), now);
            assert_eq!(ink.foreground_pid, None);
            assert!(ink.state.has_marks);
            assert!(!ink.state.drawing());
        }
    }

    #[test]
    fn switching_apps_ends_continuous_drawing_but_a_stale_focus_sample_cannot() {
        let now = Instant::now();
        let kiri = std::process::id();
        let origin = kiri + 1;
        for (start, next) in [(origin, origin), (origin, kiri + 2), (kiri, origin)] {
            let mut ink = RecordingInk::default();
            transition(&mut ink, set(Tool::Pen, true), now);
            let revision = ink.state.revision;
            ink.foreground_pid = Some(start);
            let focus = |pid| Change::Foreground { revision, pid };
            transition(&mut ink, focus(start), now);
            assert!(ink.state.drawing());
            if next == start && cfg!(target_os = "macos") {
                transition(&mut ink, focus(kiri), now);
                assert!(ink.state.drawing());
            } else if next == start {
                continue;
            }
            transition(&mut ink, focus(next), now);
            assert!(!ink.state.drawing());
            assert!(!ink.state.continuous);
            transition(&mut ink, set(Tool::Arrow, true), now);
            transition(&mut ink, focus(next), now);
            assert_eq!(ink.state.tool, Tool::Arrow);
            assert!(ink.state.continuous);
        }
    }

    #[test]
    fn active_input_has_a_native_deadline_and_idle_input_does_not() {
        let mut ink = RecordingInk::default();
        let now = Instant::now();
        assert!(!ink.expired(now));
        transition(&mut ink, set(Tool::Pen, true), now);
        assert!(!ink.expired(now + INPUT_TIMEOUT - Duration::from_millis(1)));
        assert!(ink.expired(now + INPUT_TIMEOUT));
        let revision = ink.state.revision;
        let pid = std::process::id() + 43;
        transition(&mut ink, Change::Foreground { revision, pid }, now);
        assert!(!ink.expired(now + INPUT_TIMEOUT));
        assert!(!ink.state.continuous);
        ink.state.has_marks = true;
        assert!(ink.expired(now + INPUT_TIMEOUT));
    }

    #[test]
    fn ripple_excludes_controls_and_drawing_even_on_negative_display_origins() {
        let mut ink = RecordingInk::default();
        let scale = if cfg!(windows) { 1.5 } else { 1.0 };
        ink.set_controls(Rect::new(-200.0, 0.0, 140.0, 52.0), 1.5);
        assert!(ink.suppress_click(-200.0 * scale, 0.0));
        assert!(!ink.suppress_click(-60.0 * scale, 0.0));
        assert!(!ink.suppress_click(-100.0 * scale, 52.0 * scale));
        assert!(!ink.suppress_click(100.0, 100.0));
        ink.state.tool = Tool::Pen;
        assert!(ink.suppress_click(100.0, 100.0));
    }

    #[test]
    fn session_reset_rejects_late_commands_and_discards_transient_state() {
        let mut flow = RecordingFlow::default();
        let previous = Uuid::new_v4();
        flow.session_id = previous;
        flow.ink.state.tool = Tool::Arrow;
        flow.ink.state.has_marks = true;
        flow.take_and_reset();
        assert!(require_session(&flow, previous).is_err());
        assert_eq!(flow.ink.state, InkState::default());
    }

    #[test]
    fn ipc_exposes_only_tool_state_and_accepts_no_text_or_image_payloads() {
        let id = Uuid::new_v4();
        let state = RecordingInk::default().snapshot(id);
        assert_eq!(
            serde_json::to_value(state).unwrap(),
            serde_json::json!({
                "sessionId": id, "tool": "mouse", "color": "cherry", "continuous": false,
                "hasMarks": false, "revision": 0, "clearId": 0, "undoId": 0, "ready": false,
            })
        );
        for unsupported in [r#""text""#, r#""mosaic""#, r#""select""#] {
            assert!(serde_json::from_str::<Tool>(unsupported).is_err());
        }
        assert!(serde_json::from_str::<Action>(r#""undo""#).is_ok());
    }
}
