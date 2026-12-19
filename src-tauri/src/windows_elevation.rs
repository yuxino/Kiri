//! Windows User Interface Privilege Isolation (UIPI): administrator relaunch
//! and an event-driven hint while an elevated window owns the foreground.
//!
//! Shortcuts can fail while an elevated window such as Task Manager is in
//! front. Integrity is a hint, not evidence that a WM_HOTKEY was dropped.
//! Kiri never raises its own privilege on its own:
//!
//! * "Relaunch as Administrator" is an explicit action. It hands the
//!   single-instance lock to a new elevated process through a short-lived
//!   helper mode of this executable, and Windows still asks for consent.
//! * A foreground watcher reports, at most once per cooldown, that shortcuts
//!   are blocked while an elevated window is active.

use std::time::{Duration, Instant};

/// Turns this executable into the short-lived relaunch helper instead of an app.
#[cfg(any(windows, test))]
pub const HELPER_FLAG: &str = "--kiri-elevated-relaunch";
/// A hint is due again only after this much time without one.
#[cfg(any(windows, test))]
pub const HINT_COOLDOWN: Duration = Duration::from_secs(300);
/// Passive hints stay readable; ordinary status notices keep their short time.
#[cfg(windows)]
pub const HINT_DWELL_MS: u64 = 6_000;
#[cfg(windows)]
pub const HINT: &str =
    "Shortcuts are blocked while an administrator window is active. Relaunch Kiri as administrator.";
#[cfg(windows)]
pub const RELAUNCH_FAILED: &str = "Couldn't relaunch Kiri as administrator.";
#[cfg(windows)]
pub const ALREADY_ELEVATED: &str = "Kiri is already running as administrator.";
#[cfg(windows)]
pub const BUSY: &str = "Finish or cancel the current capture or recording before relaunching.";
/// Existing, already-translated command error for callers that cannot use this.
const UNAVAILABLE: &str = "This command is unavailable from this window.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElevationStatusDto {
    pub supported: bool,
    pub elevated: bool,
}

#[tauri::command]
pub fn get_elevation_status() -> ElevationStatusDto {
    ElevationStatusDto {
        supported: cfg!(windows),
        elevated: native::is_elevated(),
    }
}

#[tauri::command]
pub fn relaunch_as_administrator(window: tauri::WebviewWindow) -> Result<(), String> {
    use tauri::Manager;
    if window.label() != "library" {
        return Err(UNAVAILABLE.into());
    }
    native::relaunch(window.app_handle())
}

// ---------------------------------------------------------------------------
// Pure decisions (unit-tested on every platform)
// ---------------------------------------------------------------------------

/// What the probe learned about the process that owns the foreground window.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForegroundIntegrity {
    /// Mandatory integrity RID of the foreground process.
    Integrity(u32),
    /// The process may not be inspected (protected or more privileged).
    Denied,
    /// The window or process vanished before it could be inspected.
    Unavailable,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForegroundState {
    AllowsShortcuts,
    BlocksShortcuts,
    Unknown,
}

/// Only suggest elevation when the foreground process is known to have a
/// higher integrity level. Access denied alone does not establish this.
#[cfg(any(windows, test))]
pub fn classify(own_integrity: u32, foreground: ForegroundIntegrity) -> ForegroundState {
    match foreground {
        ForegroundIntegrity::Integrity(rid) if rid > own_integrity => {
            ForegroundState::BlocksShortcuts
        }
        ForegroundIntegrity::Integrity(_) => ForegroundState::AllowsShortcuts,
        ForegroundIntegrity::Denied | ForegroundIntegrity::Unavailable => ForegroundState::Unknown,
    }
}

/// Rate-limits the hint to one per cooldown and only on entering the blocked
/// state, so switching to and from an elevated window does not repeat it.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
pub struct HintGate {
    blocked: bool,
    last_hint: Option<Instant>,
}

#[cfg(any(windows, test))]
impl HintGate {
    /// Records the foreground state and reports whether a hint is due.
    pub fn observe(&mut self, now: Instant, state: ForegroundState) -> bool {
        let blocked = match state {
            ForegroundState::BlocksShortcuts => true,
            ForegroundState::AllowsShortcuts => false,
            // Keep the previous state: a window that vanished mid-probe says
            // nothing about what replaced it.
            ForegroundState::Unknown => return false,
        };
        let entered = blocked && !self.blocked;
        self.blocked = blocked;
        if !entered {
            return false;
        }
        if self
            .last_hint
            .is_some_and(|last| now.checked_duration_since(last).is_none_or(|since| since < HINT_COOLDOWN))
        {
            return false;
        }
        self.last_hint = Some(now);
        true
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperRequest {
    /// Process the helper waits for before it launches the replacement.
    pub parent_pid: u32,
    /// Keep a background launch quiet, without replaying one-shot commands.
    pub launch_args: Vec<String>,
}

/// `None` for an ordinary launch. A helper invocation must name the process to
/// wait for, so a malformed command line can never start a second app.
#[cfg(any(windows, test))]
pub fn helper_request(args: &[String]) -> Option<HelperRequest> {
    let mut args = args.iter();
    args.next()?;
    if args.next()? != HELPER_FLAG {
        return None;
    }
    let parent_pid = args.next()?.parse::<u32>().ok().filter(|pid| *pid != 0)?;
    Some(HelperRequest {
        parent_pid,
        launch_args: args
            .find(|arg| arg.as_str() == "--autostart")
            .cloned()
            .into_iter()
            .collect(),
    })
}

/// The current process must keep running if the helper cannot watch it.
/// A failed handshake or timeout must never start a competing instance.
#[cfg(any(windows, test))]
fn handoff<T>(
    parent: Option<T>,
    mut ready: impl std::io::Write,
    wait_for_exit: impl FnOnce(T) -> bool,
) -> bool {
    let Some(parent) = parent else { return false };
    if ready.write_all(b"1").and_then(|_| ready.flush()).is_err() {
        return false;
    }
    wait_for_exit(parent)
}

/// Quotes arguments for `ShellExecuteExW.lpParameters` so the replacement's
/// command-line parser reads exactly `args` back (`CommandLineToArgvW` rules).
#[cfg(any(windows, test))]
pub fn shell_parameters(args: &[String]) -> Vec<u16> {
    let mut line = String::new();
    for arg in args {
        if !line.is_empty() {
            line.push(' ');
        }
        if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '"')) {
            line.push_str(arg);
            continue;
        }
        line.push('"');
        let mut backslashes = 0usize;
        for character in arg.chars() {
            match character {
                '\\' => backslashes += 1,
                '"' => {
                    // Backslashes before a quote are doubled, plus one to escape it.
                    line.push_str(&"\\".repeat(backslashes * 2 + 1));
                    line.push('"');
                    backslashes = 0;
                }
                other => {
                    line.push_str(&"\\".repeat(backslashes));
                    line.push(other);
                    backslashes = 0;
                }
            }
        }
        // Backslashes before the closing quote are doubled as well.
        line.push_str(&"\\".repeat(backslashes * 2));
        line.push('"');
    }
    line.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Windows implementation
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod native {
    use std::io::Read;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::{mpsc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use tauri::Manager;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, HWND, ERROR_ACCESS_DENIED, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenElevation,
        TokenIntegrityLevel, TOKEN_ELEVATION, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, WaitForSingleObject,
        CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, PeekMessageW, TranslateMessage,
        CHILDID_SELF, EVENT_SYSTEM_FOREGROUND, MSG, OBJID_WINDOW, PM_NOREMOVE, SW_SHOWNORMAL,
        WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    };

    use super::{
        classify, handoff, helper_request, shell_parameters, ForegroundIntegrity, ForegroundState, HintGate,
        ALREADY_ELEVATED, BUSY, HELPER_FLAG, HINT, HINT_DWELL_MS, RELAUNCH_FAILED,
    };

    /// The parent waits for the helper's ready byte before it exits.
    const HELPER_READY_TIMEOUT: Duration = Duration::from_secs(5);
    /// The parent exits as soon as it is told the helper is ready.
    const PARENT_EXIT_TIMEOUT_MS: u32 = 30_000;

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn win32_code(error: &windows::core::Error) -> u32 {
        (error.code().0 as u32) & 0xFFFF
    }

    fn own_token() -> Option<OwnedHandle> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
            .ok()
            .map(|_| OwnedHandle(token))
    }

    /// True when this process runs with an elevated (administrator) token.
    pub fn is_elevated() -> bool {
        let Some(token) = own_token() else {
            return false;
        };
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0u32;
        unsafe {
            GetTokenInformation(
                token.0,
                TokenElevation,
                Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut length,
            )
        }
        .is_ok()
            && elevation.TokenIsElevated != 0
    }

    /// Last sub-authority of the token's mandatory integrity SID: 0x2000 is
    /// medium, 0x3000 high, 0x4000 system.
    fn integrity_rid(token: HANDLE) -> Option<u32> {
        let mut length = 0u32;
        // The sizing call reports ERROR_INSUFFICIENT_BUFFER and fills `length`.
        let _ = unsafe { GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut length) };
        if length < std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 {
            return None;
        }
        // TOKEN_MANDATORY_LABEL holds a pointer, so the buffer must be aligned.
        let mut buffer = vec![0u64; (length as usize).div_ceil(std::mem::size_of::<u64>())];
        unsafe {
            GetTokenInformation(
                token,
                TokenIntegrityLevel,
                Some(buffer.as_mut_ptr().cast()),
                length,
                &mut length,
            )
        }
        .ok()?;
        let label = unsafe { &*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>() };
        let count = unsafe { *GetSidSubAuthorityCount(label.Label.Sid) } as u32;
        if count == 0 {
            return None;
        }
        Some(unsafe { *GetSidSubAuthority(label.Label.Sid, count - 1) })
    }

    fn process_integrity(pid: u32) -> ForegroundIntegrity {
        let process = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            Ok(handle) => OwnedHandle(handle),
            Err(error) if win32_code(&error) == ERROR_ACCESS_DENIED.0 => {
                return ForegroundIntegrity::Denied
            }
            Err(_) => return ForegroundIntegrity::Unavailable,
        };
        let mut token = HANDLE::default();
        if let Err(error) = unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) } {
            return if win32_code(&error) == ERROR_ACCESS_DENIED.0 {
                ForegroundIntegrity::Denied
            } else {
                ForegroundIntegrity::Unavailable
            };
        }
        let token = OwnedHandle(token);
        integrity_rid(token.0).map_or(ForegroundIntegrity::Unavailable, ForegroundIntegrity::Integrity)
    }

    fn foreground_state(hwnd: HWND, own_integrity: u32) -> ForegroundState {
        if hwnd.0.is_null() {
            return ForegroundState::Unknown;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return ForegroundState::Unknown;
        }
        if pid == unsafe { GetCurrentProcessId() } {
            return ForegroundState::AllowsShortcuts;
        }
        classify(own_integrity, process_integrity(pid))
    }

    // -----------------------------------------------------------------------
    // Foreground watcher (EVENT_SYSTEM_FOREGROUND, out of context)
    // -----------------------------------------------------------------------

    struct Watcher {
        app: tauri::AppHandle,
        own_integrity: u32,
        gate: HintGate,
    }

    static WATCHER: Mutex<Option<Watcher>> = Mutex::new(None);

    /// Starts the event-driven watcher. Nothing polls: the hook thread only
    /// runs when Windows reports a new foreground window.
    pub fn start_foreground_watch(app: &tauri::AppHandle) {
        if is_elevated() {
            log::info!("[elevation] Kiri is elevated; shortcut hints are not needed");
            return;
        }
        let Some(own_integrity) = own_token().and_then(|token| integrity_rid(token.0)) else {
            log::warn!("[elevation] own integrity level is unavailable; shortcut hints are off");
            return;
        };
        *WATCHER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Watcher {
            app: app.clone(),
            own_integrity,
            gate: HintGate::default(),
        });
        let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
        let started = thread::Builder::new()
            .name("kiri-elevation-watch".into())
            .spawn(move || run_watch_loop(&ready_tx));
        if started.is_ok() && ready_rx.recv_timeout(HELPER_READY_TIMEOUT) == Ok(true) {
            log::info!("[elevation] foreground watcher installed");
        } else {
            *WATCHER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
            log::warn!("[elevation] foreground watcher did not start");
        }
    }

    fn run_watch_loop(ready: &mpsc::SyncSender<bool>) {
        unsafe {
            // Out-of-context events arrive through this thread's message queue,
            // which must exist before the hook is installed.
            let mut message = MSG::default();
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(foreground_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_invalid() {
                let _ = ready.send(false);
                return;
            }
            if ready.send(true).is_err() {
                let _ = UnhookWinEvent(hook);
                return;
            }
            loop {
                let status = GetMessageW(&mut message, None, 0, 0).0;
                if status <= 0 {
                    break;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let _ = UnhookWinEvent(hook);
        }
    }

    unsafe extern "system" fn foreground_event(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        idobject: i32,
        idchild: i32,
        _event_thread: u32,
        _event_time: u32,
    ) {
        if event != EVENT_SYSTEM_FOREGROUND
            || idobject != OBJID_WINDOW.0
            || idchild != CHILDID_SELF as i32
            || hwnd != unsafe { GetForegroundWindow() }
        {
            return;
        }
        let app = {
            let mut guard = WATCHER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(watcher) = guard.as_mut() else {
                return;
            };
            // Kiri's own feedback window owns the screen while it is visible:
            // a hint must never replace a completion card. The state is left
            // unchanged, so the next foreground change can still report it.
            if crate::state::toast_is_visible(&watcher.app) {
                return;
            }
            let state = foreground_state(hwnd, watcher.own_integrity);
            watcher.gate.observe(Instant::now(), state).then(|| watcher.app.clone())
        };
        if let Some(app) = app {
            log::info!("[elevation] foreground window blocks shortcuts; showing hint");
            crate::state::emit_hint(
                &app,
                HINT.into(),
                "exclamationmark.triangle".into(),
                HINT_DWELL_MS,
            );
        }
    }

    // -----------------------------------------------------------------------
    // Relaunch as administrator
    // -----------------------------------------------------------------------

    /// Quitting mid-session would discard work the user cannot get back.
    fn session_active(app: &tauri::AppHandle) -> bool {
        let state = app.state::<crate::state::AppState>();
        if state.capture_schedule.is_active() || state.capture_start.is_active() {
            return true;
        }
        // The tray command may run on the UI thread. Don't wait on a worker
        // that could itself be waiting for the event loop.
        let Ok(recording) = state.recording.try_lock() else { return true };
        let recording_active = recording.is_starting
            || recording.is_recording
            || recording.is_paused
            || recording.is_transitioning
            || recording.is_finalizing
            || recording.configuration.is_some();
        drop(recording);
        // Finalization continues on a worker after RecordingFlow resets.
        recording_active
            || state.recording_save_jobs.try_lock().map_or(true, |jobs| jobs.is_active())
            || state.capture.try_lock().map_or(true, |flow| flow.session.is_some())
            || state.pending_capture_completion.try_lock().map_or(true, |pending| pending.is_some())
            || state.scroll_capture.is_active()
    }

    /// Starts the handoff and exits. The single-instance plugin makes a second
    /// process hand its arguments to the first and exit, so the running Kiri
    /// must be gone before the elevated one starts. It cannot launch the
    /// elevated process itself and then exit: UAC may be declined, and the
    /// replacement would find the lock still held. A helper process therefore
    /// waits for this one to exit, then asks Windows for elevation and falls
    /// back to an ordinary launch when the user declines.
    pub fn relaunch(app: &tauri::AppHandle) -> Result<(), String> {
        if is_elevated() {
            return Err(ALREADY_ELEVATED.into());
        }
        if session_active(app) {
            return Err(BUSY.into());
        }
        let executable = std::env::current_exe().map_err(|_| RELAUNCH_FAILED.to_string())?;
        let mut helper = Command::new(executable);
        helper
            .arg(HELPER_FLAG)
            .arg(std::process::id().to_string())
            .args(std::env::args().skip(1))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0);
        let mut child = helper.spawn().map_err(|error| {
            log::warn!("[elevation] relaunch helper did not start: {error}");
            RELAUNCH_FAILED.to_string()
        })?;
        let mut stdout = child.stdout.take().ok_or_else(|| RELAUNCH_FAILED.to_string())?;
        // The helper answers only once it holds a handle to this process, so
        // the PID it waits on cannot have been recycled when Kiri exits.
        let (ready_tx, ready_rx) = mpsc::channel();
        thread::spawn(move || {
            let mut byte = [0u8; 1];
            let _ = ready_tx.send(stdout.read_exact(&mut byte).is_ok() && byte == *b"1");
        });
        let ready = matches!(ready_rx.recv_timeout(HELPER_READY_TIMEOUT), Ok(true));
        // A capture may have started while the helper was starting.
        if !ready || session_active(app) {
            let _ = child.kill();
            let _ = child.wait();
            if ready {
                return Err(BUSY.into());
            }
            log::warn!("[elevation] relaunch helper did not become ready");
            return Err(RELAUNCH_FAILED.into());
        }
        log::info!("[elevation] relaunching as administrator");
        app.exit(0);
        Ok(())
    }

    fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn shell_execute(verb: PCWSTR, file: &[u16], parameters: &[u16], directory: Option<&[u16]>) -> bool {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
            lpVerb: verb,
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            lpDirectory: directory.map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let launched = unsafe { ShellExecuteExW(&mut info) }.is_ok();
        if !info.hProcess.is_invalid() {
            let _ = unsafe { CloseHandle(info.hProcess) };
        }
        launched
    }

    /// Runs the relaunch helper when this process was started as one. A helper
    /// never initializes Tauri, so it cannot become a second Kiri instance.
    /// Returns `false` for an ordinary launch.
    pub fn run_relaunch_helper() -> bool {
        let args = std::env::args().collect::<Vec<_>>();
        let Some(request) = helper_request(&args) else {
            return false;
        };
        let parent = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, request.parent_pid) }
            .ok()
            .map(OwnedHandle);
        if !handoff(parent, std::io::stdout().lock(), |parent| {
            unsafe { WaitForSingleObject(parent.0, PARENT_EXIT_TIMEOUT_MS) == WAIT_OBJECT_0 }
        }) {
            // This is still a helper invocation. Never fall through to Tauri.
            return true;
        }
        crate::diagnostics::init();
        log::info!("[elevation] parent exited; starting replacement");
        let Ok(executable) = std::env::current_exe() else {
            return true;
        };
        let file = wide(executable.as_os_str());
        let directory = executable.parent().map(|dir| wide(dir.as_os_str()));
        let parameters = shell_parameters(&request.launch_args);
        if !shell_execute(w!("runas"), &file, &parameters, directory.as_deref()) {
            // Declined or failed elevation: Kiri must come back as it was.
            log::warn!("[elevation] elevated launch was not granted; restarting normally");
            shell_execute(w!("open"), &file, &parameters, directory.as_deref());
        }
        true
    }
}

#[cfg(not(windows))]
mod native {
    pub fn is_elevated() -> bool {
        false
    }

    pub fn relaunch(_app: &tauri::AppHandle) -> Result<(), String> {
        Err(super::UNAVAILABLE.into())
    }
}

#[cfg(windows)]
pub use native::{is_elevated, relaunch, run_relaunch_helper, start_foreground_watch};

#[cfg(test)]
mod tests {
    use super::*;

    /// `CommandLineToArgvW`-compatible parsing, to prove the quoting round-trips.
    fn parse_command_line(line: &str) -> Vec<String> {
        let mut args = Vec::new();
        let mut current = String::new();
        let mut started = false;
        let mut in_quotes = false;
        let mut characters = line.chars().peekable();
        while let Some(character) = characters.next() {
            match character {
                ' ' | '\t' if !in_quotes => {
                    if started {
                        args.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                '\\' => {
                    let mut backslashes = 1;
                    while characters.peek() == Some(&'\\') {
                        characters.next();
                        backslashes += 1;
                    }
                    started = true;
                    if characters.peek() == Some(&'"') {
                        current.push_str(&"\\".repeat(backslashes / 2));
                        characters.next();
                        if backslashes % 2 == 1 {
                            current.push('"');
                        } else {
                            in_quotes = !in_quotes;
                        }
                    } else {
                        current.push_str(&"\\".repeat(backslashes));
                    }
                }
                '"' => {
                    in_quotes = !in_quotes;
                    started = true;
                }
                other => {
                    current.push(other);
                    started = true;
                }
            }
        }
        if started {
            args.push(current);
        }
        args
    }

    #[test]
    fn only_a_higher_integrity_foreground_window_blocks_shortcuts() {
        use ForegroundIntegrity::{Denied, Integrity, Unavailable};
        use ForegroundState::{AllowsShortcuts, BlocksShortcuts, Unknown};
        const MEDIUM: u32 = 0x2000;
        assert_eq!(classify(MEDIUM, Integrity(MEDIUM)), AllowsShortcuts);
        assert_eq!(classify(MEDIUM, Integrity(0x1000)), AllowsShortcuts);
        assert_eq!(classify(MEDIUM, Integrity(0x3000)), BlocksShortcuts);
        assert_eq!(classify(MEDIUM, Integrity(0x4000)), BlocksShortcuts);
        assert_eq!(classify(0x3000, Integrity(0x3000)), AllowsShortcuts);
        assert_eq!(classify(0x3000, Integrity(0x4000)), BlocksShortcuts);
        assert_eq!(classify(MEDIUM, Denied), Unknown);
        assert_eq!(classify(MEDIUM, Unavailable), Unknown);
    }

    #[test]
    fn the_hint_appears_once_per_cooldown_and_only_on_entering_the_blocked_state() {
        use ForegroundState::{AllowsShortcuts, BlocksShortcuts, Unknown};
        let now = Instant::now();
        let second = Duration::from_secs(1);
        let mut gate = HintGate::default();
        assert!(!gate.observe(now, AllowsShortcuts));
        assert!(gate.observe(now + second, BlocksShortcuts));
        assert!(!gate.observe(now + second * 2, BlocksShortcuts));
        assert!(!gate.observe(now + second * 3, AllowsShortcuts));
        assert!(!gate.observe(now + second * 4, BlocksShortcuts));
        assert!(!gate.observe(now + second * 5, Unknown));
        assert!(!gate.observe(now + second * 6, BlocksShortcuts));
        assert!(!gate.observe(now + second * 7, AllowsShortcuts));
        assert!(gate.observe(now + second + HINT_COOLDOWN, BlocksShortcuts));
        assert!(!gate.observe(now + second + HINT_COOLDOWN, BlocksShortcuts));
        // A clock that did not advance past the last hint never repeats it.
        assert!(!gate.observe(now + second * 8, AllowsShortcuts));
        assert!(!gate.observe(now, BlocksShortcuts));
    }

    #[test]
    fn an_unknown_foreground_window_keeps_the_previous_state() {
        use ForegroundState::{AllowsShortcuts, BlocksShortcuts, Unknown};
        let now = Instant::now();
        let mut gate = HintGate::default();
        assert!(gate.observe(now, BlocksShortcuts));
        assert!(!gate.observe(now, Unknown));
        assert!(!gate.observe(now, BlocksShortcuts));
        assert!(!gate.observe(now, AllowsShortcuts));
        assert!(!gate.observe(now, Unknown));
        assert!(!gate.observe(now, BlocksShortcuts));
    }

    #[test]
    fn only_an_exact_helper_invocation_with_a_process_id_is_recognized() {
        let request = |parts: &[&str]| helper_request(&parts.iter().map(|part| part.to_string()).collect::<Vec<_>>());
        assert_eq!(
            request(&["kiri.exe", HELPER_FLAG, "4321", "--autostart"]),
            Some(HelperRequest { parent_pid: 4321, launch_args: vec!["--autostart".into()] })
        );
        assert_eq!(
            request(&["kiri.exe", HELPER_FLAG, "4321"]),
            Some(HelperRequest { parent_pid: 4321, launch_args: Vec::new() })
        );
        for parts in [
            vec!["kiri.exe"],
            vec!["kiri.exe", "--autostart"],
            vec!["kiri.exe", HELPER_FLAG],
            vec!["kiri.exe", HELPER_FLAG, "0"],
            vec!["kiri.exe", HELPER_FLAG, "not-a-pid"],
            vec!["kiri.exe", HELPER_FLAG, "-1"],
            vec!["kiri.exe", HELPER_FLAG, "4321x"],
            vec![HELPER_FLAG, "4321"],
        ] {
            assert_eq!(request(&parts), None, "{parts:?}");
        }
    }

    #[test]
    fn relaunch_does_not_repeat_a_desktop_command() {
        for flag in ["--capture", "--ocr", "--record", "--finish-scroll-capture"] {
            let args = ["kiri.exe", HELPER_FLAG, "42", flag].map(String::from);
            assert!(helper_request(&args).unwrap().launch_args.is_empty());
        }
    }

    #[test]
    fn relaunch_requires_a_ready_helper_and_a_confirmed_parent_exit() {
        let mut ready = Vec::new();
        assert!(!handoff(None::<u32>, &mut ready, |_| panic!("no handle")));
        assert!(ready.is_empty(), "the parent must remain open");
        assert!(!handoff(Some(42), &mut [] as &mut [u8], |_| panic!("broken pipe")));
        assert!(!handoff(Some(42), &mut ready, |_| false), "timeout");
        assert_eq!(ready, b"1");
        ready.clear();
        assert!(handoff(Some(42), &mut ready, |pid| pid == 42));
        assert_eq!(ready, b"1");
    }

    #[test]
    fn forwarded_arguments_survive_shell_quoting() {
        let cases = [
            vec![],
            vec!["--autostart".to_string()],
            vec!["--capture".to_string(), "--library".to_string()],
            vec![
                String::new(),
                "with space".into(),
                "tab\there".into(),
                "quote\"inside".into(),
                "back\\slash".into(),
                "trailing\\\\".into(),
                "\\\"quoted\\\"".into(),
                "C:\\Program Files\\Kiri\\".into(),
                "素材 库".into(),
                "  leading and trailing  ".into(),
            ],
        ];
        for args in cases {
            let encoded = shell_parameters(&args);
            assert_eq!(encoded.last(), Some(&0));
            let line = String::from_utf16(&encoded[..encoded.len() - 1]).unwrap();
            assert_eq!(parse_command_line(&line), args, "{line:?}");
        }
        assert_eq!(shell_parameters(&[]), vec![0u16]);
        let plain = shell_parameters(&["--autostart".into()]);
        assert_eq!(String::from_utf16(&plain[..plain.len() - 1]).unwrap(), "--autostart");
    }
}
