//! Windows platform helpers — hotkey, focus, click monitoring, and capture
//! exclusion via Win32.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use tauri::Manager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EnumWindows, GetForegroundWindow, GetMessageW,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PeekMessageW, PostThreadMessageW, SetForegroundWindow, SetWindowDisplayAffinity,
    SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx, KBDLLHOOKSTRUCT, MSG,
    MSLLHOOKSTRUCT, PM_NOREMOVE, SW_HIDE, SW_RESTORE, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE, WH_KEYBOARD_LL, WH_MOUSE_LL, WINDOWS_HOOK_ID, WM_KEYDOWN, WM_LBUTTONDOWN, WM_QUIT,
    WM_KEYUP, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::{ClickMonitorHandle, KeyMonitorHandle, MicrophoneAccess};
use crate::core::key_combo::{HeldKeys, KeyModifiers, KeyStroke};

// ---------------------------------------------------------------------------
// Focus / reveal
// ---------------------------------------------------------------------------

pub fn activate_application(pid: u32) {
    if let Some(hwnd) = find_main_window(pid) {
        unsafe {
            // SW_RESTORE also unmaximizes a visible source window. Only a
            // minimized application needs restoring before focus is returned.
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn show_window_without_activation(app: &tauri::AppHandle, label: &str) {
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    let Ok(hwnd) = window.hwnd() else {
        let _ = window.show();
        return;
    };
    unsafe {
        // Tao does not observe this native visibility change. Capture hiding
        // therefore also reconciles the actual HWND after updating Tao's flag.
        let _ = ShowWindow(HWND(hwnd.0 as *mut _), SW_SHOWNOACTIVATE);
    }
}

/// Synchronize both Tao's visibility flag and the actual HWND before waiting
/// for the compositor. Non-activating native shows do not update Tao's flag.
pub fn hide_window_for_capture(window: &tauri::WebviewWindow) -> Result<()> {
    use windows::Win32::Graphics::Dwm::{
        DwmFlush, DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED,
    };

    struct RestoreTransitions(HWND);
    impl Drop for RestoreTransitions {
        fn drop(&mut self) {
            unsafe {
                let enabled = windows::core::BOOL(0);
                let _ = DwmSetWindowAttribute(
                    self.0,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    &enabled as *const _ as *const _,
                    std::mem::size_of_val(&enabled) as u32,
                );
            }
        }
    }

    if !window.is_visible()? {
        return Ok(());
    }
    let hwnd = HWND(window.hwnd()?.0 as *mut _);
    unsafe {
        let disabled = windows::core::BOOL(1);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disabled as *const _ as *const _,
            std::mem::size_of_val(&disabled) as u32,
        )?;
    }
    // Only Kiri's owned windows are changed. Restore their normal transition
    // policy on every exit; this never changes the user's system animation setting.
    let _restore = RestoreTransitions(hwnd);
    window.hide()?;
    // hide() only queues a message off the UI thread. This getter is a
    // round-trip on the same queue, so it also acknowledges that hide ran.
    if window.is_visible()? {
        // A toast shown through SW_SHOWNOACTIVATE can still have Tao's cached
        // VISIBLE flag unset. Its false -> false hide is then a no-op, even
        // though IsWindowVisible reports a visible HWND. Tao now agrees that
        // it is hidden; apply that state to Win32 without showing or focusing
        // anything merely to refresh the cache.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if unsafe { IsWindowVisible(hwnd).as_bool() } {
            bail!("Kiri's window could not be hidden before capture.");
        }
    }
    unsafe { DwmFlush()? };
    Ok(())
}

fn find_main_window(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        if search.found.is_some() {
            return windows::core::BOOL(0);
        }
        let mut window_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut window_pid));
        }
        if window_pid == search.pid && unsafe { IsWindowVisible(hwnd).as_bool() } {
            search.found = Some(hwnd);
            return windows::core::BOOL(0);
        }
        windows::core::BOOL(1)
    }
    let mut search = Search { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut search as *mut Search as isize));
    }
    search.found
}

const WM_SHELL_REVEAL: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x41;
const SHELL_SUBCLASS_ID: usize = 1;

struct RevealRequest {
    path: std::path::PathBuf,
    reply: mpsc::Sender<Result<()>>,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
struct RevealQueue {
    requests: Mutex<std::collections::VecDeque<RevealRequest>>,
    processing: AtomicBool,
    stopped: AtomicBool,
}

impl RevealQueue {
    fn process(&self) {
        // Shell calls can pump COM messages and reenter the window procedure.
        // Keep one FIFO processor, without holding the queue lock in Shell.
        if self.processing.swap(true, Ordering::AcqRel) {
            return;
        }
        loop {
            let request = self
                .requests
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .pop_front();
            let Some(request) = request else {
                break;
            };
            if request.cancelled.load(Ordering::Acquire) {
                continue;
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                reveal_path_in_apartment(&request.path, self, &request.cancelled)
            }))
            .unwrap_or_else(|_| Err(anyhow!("The file manager request did not finish.")));
            let _ = request.reply.send(result);
        }
        self.processing.store(false, Ordering::Release);
    }

    fn stop(&self) {
        let mut requests = self
            .requests
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.stopped.store(true, Ordering::Release);
        for request in requests.drain(..) {
            let _ = request
                .reply
                .send(Err(anyhow!("The file manager request did not finish.")));
        }
    }
}

unsafe extern "system" fn reveal_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{PostQuitMessage, WM_NCDESTROY};
    let queue = unsafe { &*(data as *const RevealQueue) };
    if message == WM_SHELL_REVEAL {
        queue.process();
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        queue.stop();
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(reveal_window_proc), SHELL_SUBCLASS_ID);
            PostQuitMessage(0);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

struct RevealWorker {
    hwnd: isize,
    queue: Arc<RevealQueue>,
}

impl RevealWorker {
    fn start() -> Result<Self> {
        use windows::core::{w, PCWSTR};
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::{RemoveWindowSubclass, SetWindowSubclass};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
        };
        let queue = Arc::new(RevealQueue::default());
        let thread_queue = queue.clone();
        let (ready, startup) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("kiri-shell-sta".into())
            .spawn(move || {
                if let Err(error) = unsafe {
                    CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()
                } {
                    let _ = ready.send(Err(error.to_string()));
                    return;
                }
                struct Apartment;
                impl Drop for Apartment {
                    fn drop(&mut self) {
                        unsafe {
                            CoUninitialize();
                        }
                    }
                }
                let _apartment = Apartment;
                let window = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        w!("STATIC"),
                        PCWSTR::null(),
                        WINDOW_STYLE(0),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        None,
                        None,
                    )
                };
                let hwnd = match window {
                    Ok(hwnd) => hwnd,
                    Err(error) => {
                        let _ = ready.send(Err(error.to_string()));
                        return;
                    }
                };
                // A window message survives COM/modal pumps, unlike a bare thread
                // message. Subclass the built-in hidden control on its own STA.
                if !unsafe {
                    SetWindowSubclass(
                        hwnd,
                        Some(reveal_window_proc),
                        SHELL_SUBCLASS_ID,
                        Arc::as_ptr(&thread_queue) as usize,
                    )
                }
                .as_bool()
                {
                    let _ = ready.send(Err("The file manager request did not finish.".to_string()));
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return;
                }
                if ready.send(Ok(hwnd.0 as isize)).is_ok() {
                    let mut message = MSG::default();
                    loop {
                        let status = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
                        if status <= 0 {
                            if status < 0 {
                                log::warn!(
                                    "Shell message pump failed: {}",
                                    windows::core::Error::from_thread()
                                );
                            }
                            break;
                        }
                        unsafe {
                            let _ = TranslateMessage(&message);
                            DispatchMessageW(&message);
                        }
                    }
                }
                thread_queue.stop();
                unsafe {
                    let _ = RemoveWindowSubclass(hwnd, Some(reveal_window_proc), SHELL_SUBCLASS_ID);
                    let _ = DestroyWindow(hwnd);
                }
            })?;
        let hwnd = startup
            .recv()
            .map_err(|_| anyhow!("The file manager request did not finish."))?
            .map_err(|error| anyhow!(error))?;
        Ok(Self { hwnd, queue })
    }

    fn reveal(&self, path: &Path) -> Result<()> {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let (reply, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut requests = self
                .queue
                .requests
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if self.queue.stopped.load(Ordering::Acquire) {
                bail!("The file manager request did not finish.");
            }
            requests.push_back(RevealRequest {
                path: path.to_owned(),
                reply,
                cancelled: cancelled.clone(),
            });
        }
        if let Err(error) = unsafe {
            PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                WM_SHELL_REVEAL,
                WPARAM(0),
                LPARAM(0),
            )
        } {
            cancelled.store(true, Ordering::Release);
            return Err(error.into());
        }
        result
            .recv()
            .map_err(|_| anyhow!("The file manager request did not finish."))?
    }
}

pub fn reveal_path(path: &Path) -> Result<()> {
    // Shell requests may finish activation after the API returns. Keep one
    // STA alive with a native message pump instead of immediately shutting
    // down each request's apartment. Tauri's worker pool may already be MTA.
    static WORKER: std::sync::OnceLock<std::result::Result<RevealWorker, String>> =
        std::sync::OnceLock::new();
    match WORKER.get_or_init(|| RevealWorker::start().map_err(|error| error.to_string())) {
        Ok(worker) => worker.reveal(path),
        Err(error) => Err(anyhow!(error.clone())),
    }
}

struct ShellItemIdList(*mut windows::Win32::UI::Shell::Common::ITEMIDLIST);

impl ShellItemIdList {
    fn new(pointer: *mut windows::Win32::UI::Shell::Common::ITEMIDLIST) -> Result<Self> {
        if pointer.is_null() {
            bail!("The capture could not be located in its folder.");
        }
        Ok(Self(pointer))
    }
}

impl Drop for ShellItemIdList {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::System::Com::CoTaskMemFree(Some(
                self.0.cast::<std::ffi::c_void>().cast_const(),
            ));
        }
    }
}

fn reveal_path_in_apartment(
    path: &Path,
    queue: &RevealQueue,
    cancelled: &AtomicBool,
) -> Result<()> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::{
        ILClone, ILCreateFromPathW, ILFindLastID, ILRemoveLastID, SHOpenFolderAndSelectItems,
        ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let metadata = std::fs::metadata(path)?;
    let encoded = shell_encoded_path(path)?;
    if metadata.is_dir() {
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(encoded.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            bail!("The capture folder could not be opened.");
        }
    } else {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let item = ShellItemIdList::new(unsafe { ILCreateFromPathW(PCWSTR(encoded.as_ptr())) })?;
        let parent = ShellItemIdList::new(unsafe { ILClone(item.0) })?;
        // Pass the containing folder and one relative child. The child borrows
        // the full path PIDL only during this native open/select request.
        let child = unsafe { ILFindLastID(item.0) };
        if child.is_null() || !unsafe { ILRemoveLastID(Some(parent.0)) }.as_bool() {
            bail!("The capture folder could not be located.");
        }
        let children = [child.cast_const()];
        unsafe { SHOpenFolderAndSelectItems(parent.0, Some(&children), 0) }?;
        // A successful open/select request is not the selection postcondition:
        // the first navigation can leave the correct Explorer folder unselected.
        // Confirm the actual view and use its own relative child to select it.
        confirm_explorer_selection(path, &parent, &item, queue, cancelled, deadline)?;
    }
    Ok(())
}

fn canonical_shell_items_equal(
    folder: &windows::Win32::UI::Shell::IShellFolder,
    left: &ShellItemIdList,
    right: &ShellItemIdList,
) -> Result<bool> {
    use windows::Win32::UI::Shell::SHCIDS_CANONICALONLY;
    let comparison =
        unsafe { folder.CompareIDs(LPARAM(SHCIDS_CANONICALONLY as isize), left.0, right.0) };
    comparison.ok()?;
    // CompareIDs returns the signed comparison in the successful HRESULT's
    // low word. Succeeded alone is not equality; PIDL bytes are not identity.
    Ok(comparison.0 as i16 == 0)
}

fn select_in_explorer_view(
    dispatch: &windows::Win32::System::Com::IDispatch,
    desktop: &windows::Win32::UI::Shell::IShellFolder,
    parent: &ShellItemIdList,
    item: &ShellItemIdList,
    filename: &[u16],
    check_request: &impl Fn() -> Result<()>,
) -> Result<bool> {
    use windows::core::{IUnknown, Interface, PCWSTR};
    use windows::Win32::System::Com::{IBindCtx, IServiceProvider};
    use windows::Win32::UI::Shell::{
        IFolderView2, IPersistFolder2, IShellBrowser, IShellFolder, SHGetIDListFromObject,
        SID_STopLevelBrowser, SVSI_DESELECTOTHERS, SVSI_ENSUREVISIBLE, SVSI_FOCUSED, SVSI_SELECT,
    };
    let services: IServiceProvider = dispatch.cast()?;
    let browser: IShellBrowser = unsafe { services.QueryService(&SID_STopLevelBrowser) }?;
    let view = unsafe { browser.QueryActiveShellView() }?;
    let folder_view: IFolderView2 = view.cast()?;
    let persisted: IPersistFolder2 = unsafe { folder_view.GetFolder() }?;
    let actual_pointer = unsafe { persisted.GetCurFolder() }?;
    if actual_pointer.is_null() {
        return Ok(false);
    }
    let actual = ShellItemIdList::new(actual_pointer)?;
    if !canonical_shell_items_equal(desktop, &actual, parent)? {
        log::debug!("Explorer candidate is not at the reveal folder");
        return Ok(false);
    }
    let folder: IShellFolder = unsafe { folder_view.GetFolder() }?;
    let mut child = std::ptr::null_mut();
    unsafe {
        folder.ParseDisplayName(
            HWND::default(),
            None::<&IBindCtx>,
            PCWSTR(filename.as_ptr()),
            None,
            &mut child,
            std::ptr::null_mut(),
        )
    }?;
    let child = ShellItemIdList::new(child)?;
    let selected = SVSI_SELECT.0 as u32;
    let already_single = unsafe { folder_view.GetSelectionState(child.0) }? & selected != 0
        && unsafe { folder_view.GetSelection(false)?.GetCount() }? == 1;
    if !already_single {
        // COM calls above can dispatch a cancellation or worker shutdown.
        // Check again before changing selection in the user's Explorer view.
        check_request()?;
        let flags = SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0;
        unsafe { view.SelectItem(child.0, flags as u32) }?;
    }
    if unsafe { folder_view.GetSelectionState(child.0) }? & selected == 0 {
        log::debug!("Explorer view has not selected the requested item");
        return Ok(false);
    }
    // The user may have navigated during cross-process COM calls. A retained
    // old view is not proof of the browser's current active folder/selection.
    let active = unsafe { browser.QueryActiveShellView() }?;
    if active.cast::<IUnknown>()? != view.cast::<IUnknown>()? {
        return Ok(false);
    }
    let current: IFolderView2 = active.cast()?;
    let persisted: IPersistFolder2 = unsafe { current.GetFolder() }?;
    let current_pointer = unsafe { persisted.GetCurFolder() }?;
    if current_pointer.is_null() {
        return Ok(false);
    }
    let actual = ShellItemIdList::new(current_pointer)?;
    if !canonical_shell_items_equal(desktop, &actual, parent)? {
        return Ok(false);
    }
    if unsafe { current.GetSelectionState(child.0) }? & selected == 0 {
        return Ok(false);
    }
    let selection = unsafe { current.GetSelection(false) }?;
    if unsafe { selection.GetCount() }? != 1 {
        log::debug!("Explorer view does not have exactly one selected item");
        return Ok(false);
    }
    let selected_item = unsafe { selection.GetItemAt(0) }?;
    let selected_id = ShellItemIdList::new(unsafe { SHGetIDListFromObject(&selected_item) }?)?;
    if !canonical_shell_items_equal(desktop, &selected_id, item)? {
        log::debug!("Explorer selected item does not match the reveal target");
        return Ok(false);
    }
    // Recheck after obtaining the selected-item snapshot as well: those COM
    // calls can navigate the browser and leave a previously active view alive.
    let latest = unsafe { browser.QueryActiveShellView() }?;
    if latest.cast::<IUnknown>()? != view.cast::<IUnknown>()? {
        log::debug!("Explorer active view changed while confirming selection");
        return Ok(false);
    }
    let latest: IFolderView2 = latest.cast()?;
    let persisted: IPersistFolder2 = unsafe { latest.GetFolder() }?;
    let latest_pointer = unsafe { persisted.GetCurFolder() }?;
    if latest_pointer.is_null() {
        return Ok(false);
    }
    let latest = ShellItemIdList::new(latest_pointer)?;
    let same_folder = canonical_shell_items_equal(desktop, &latest, parent)?;
    check_request()?;
    if same_folder {
        log::debug!("Explorer confirmed the requested single selection in its active folder");
    }
    Ok(same_folder)
}

fn confirm_explorer_selection(
    path: &Path,
    parent: &ShellItemIdList,
    item: &ShellItemIdList,
    queue: &RevealQueue,
    cancelled: &AtomicBool,
    deadline: std::time::Instant,
) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::IUnknown;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{IShellWindows, SHGetDesktopFolder, ShellWindows};
    use windows::Win32::UI::WindowsAndMessaging::{
        MsgWaitForMultipleObjectsEx, PostQuitMessage, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT,
    };
    let shell: IShellWindows =
        unsafe { CoCreateInstance(&ShellWindows, None::<&IUnknown>, CLSCTX_ALL) }?;
    let desktop = unsafe { SHGetDesktopFolder() }?;
    let mut filename: Vec<u16> = path
        .file_name()
        .ok_or_else(|| anyhow!("The capture could not be located in its folder."))?
        .encode_wide()
        .collect();
    filename.push(0);
    let check_request = || {
        if cancelled.load(Ordering::Acquire) || queue.stopped.load(Ordering::Acquire) {
            bail!("The file manager request did not finish.");
        }
        if std::time::Instant::now() >= deadline {
            bail!("The capture could not be located in its folder.");
        }
        Ok(())
    };
    loop {
        check_request()?;
        let count = unsafe { shell.Count() }?;
        for index in 0..count {
            if cancelled.load(Ordering::Acquire) || queue.stopped.load(Ordering::Acquire) {
                bail!("The file manager request did not finish.");
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            let Ok(dispatch) = (unsafe { shell.Item(&VARIANT::from(index)) }) else {
                continue;
            };
            match select_in_explorer_view(
                &dispatch,
                &desktop,
                parent,
                item,
                &filename,
                &check_request,
            ) {
                Ok(true) => {
                    if cancelled.load(Ordering::Acquire) || queue.stopped.load(Ordering::Acquire) {
                        bail!("The file manager request did not finish.");
                    }
                    if std::time::Instant::now() < deadline {
                        return Ok(());
                    }
                    break;
                }
                Ok(false) => {}
                Err(error) => log::debug!("Explorer view is not ready for selection: {error}"),
            }
        }
        // Observe actual view state as messages arrive, with a bounded poll
        // cadence for Explorer state changes that have no local notification.
        // No delay is taken as evidence that navigation or selection completed.
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        let wait_ms = remaining.as_millis().min(25) as u32;
        let wait =
            unsafe { MsgWaitForMultipleObjectsEx(None, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if wait == windows::Win32::Foundation::WAIT_FAILED {
            return Err(windows::core::Error::from_thread().into());
        }
        let mut message = MSG::default();
        // Limit each drain so sustained window traffic cannot starve the
        // selection predicate or its deadline. Reentrant requests stay queued.
        for _ in 0..64 {
            if !unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                break;
            }
            if message.message == WM_QUIT {
                queue.stop();
                unsafe { PostQuitMessage(message.wParam.0 as i32) };
                bail!("The file manager request did not finish.");
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            if cancelled.load(Ordering::Acquire) || queue.stopped.load(Ordering::Acquire) {
                bail!("The file manager request did not finish.");
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
        }
    }
}

fn shell_encoded_path(path: &Path) -> Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::PathCchStripPrefix;
    let mut encoded: Vec<u16> = path.as_os_str().encode_wide().collect();
    if !path.is_absolute() || encoded.contains(&0) {
        bail!("The capture path is not an absolute local path.");
    }
    encoded.push(0);
    // Library migration persists canonicalized filesystem paths. The Shell
    // expects DOS/UNC paths rather than their \\?\ extended-length spelling.
    // Strip only that prefix through the native UTF-16 API, preserving names.
    unsafe {
        PathCchStripPrefix(&mut encoded).ok()?;
    }
    if let Some(end) = encoded.iter().position(|unit| *unit == 0) {
        encoded.truncate(end + 1);
    }
    Ok(encoded)
}

/// Classifies a raw Win32 clipboard failure. ERROR_CLIPBOARD_NOT_OPEN means
/// this thread does not hold the clipboard, which in Kiri only happens when
/// arboard's own open lost to another application.
fn clipboard_failure(error: windows::core::Error) -> super::ClipboardFailure {
    use windows::Win32::Foundation::ERROR_CLIPBOARD_NOT_OPEN;
    if error.code() == windows::core::HRESULT::from_win32(ERROR_CLIPBOARD_NOT_OPEN.0) {
        super::ClipboardFailure::Busy
    } else {
        log::error!("Clipboard write failed: {error}");
        super::ClipboardFailure::Failed
    }
}

fn clipboard_image(png: &[u8]) -> Result<arboard::ImageData<'static>, super::ClipboardFailure> {
    let image = image::load_from_memory(png).map_err(|error| {
        log::error!("Clipboard image could not be decoded: {error}");
        super::ClipboardFailure::Failed
    })?;
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: std::borrow::Cow::Owned(rgba.into_raw()),
    })
}

pub fn write_image_to_clipboard(png: &[u8]) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new().map_err(super::ClipboardFailure::from_arboard)?;
    // arboard reports a busy clipboard before it writes anything, so a retry
    // decodes the capture again instead of keeping a second copy of its pixels
    // alive for every attempt.
    super::retry_clipboard_busy(
        || {
            clipboard
                .set_image(clipboard_image(png)?)
                .map_err(super::ClipboardFailure::from_arboard)
        },
        thread::sleep,
    )?;
    Ok(())
}

pub fn write_file_to_clipboard(path: &Path) -> Result<()> {
    super::retry_clipboard_busy(|| offer_file_to_clipboard(path), thread::sleep)?;
    Ok(())
}

fn offer_file_to_clipboard(path: &Path) -> Result<(), super::ClipboardFailure> {
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{
        EmptyClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::DROPEFFECT_COPY;
    let mut clipboard = arboard::Clipboard::new().map_err(super::ClipboardFailure::from_arboard)?;
    // The Set builder holds the clipboard only when its own open won the race
    // against other applications. A raw call that reports
    // ERROR_CLIPBOARD_NOT_OPEN therefore means the clipboard is busy: report
    // that so the whole offer is retried, never the raw Win32 text.
    // arboard's file_list does not clear old text or a previous Explorer cut
    // offer. Replace both formats under that same lock and request COPY.
    let offer = clipboard.set();
    unsafe {
        let format = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if format == 0 {
            return Err(clipboard_failure(windows::core::Error::from_thread()));
        }
        let memory = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<u32>())
            .map_err(clipboard_failure)?;
        let pointer = GlobalLock(memory);
        if pointer.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(clipboard_failure(error));
        }
        pointer.cast::<u32>().write(DROPEFFECT_COPY.0);
        let _ = GlobalUnlock(memory);
        let result =
            EmptyClipboard().and_then(|_| SetClipboardData(format, Some(HANDLE(memory.0))));
        if let Err(error) = result {
            let _ = GlobalFree(Some(memory));
            return Err(clipboard_failure(error));
        }
    }
    offer.file_list(&[path]).map_err(super::ClipboardFailure::from_arboard)
}

pub fn frontmost_application() -> Option<(u32, Option<String>)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let name = window_title(hwnd);
        Some((pid, name))
    }
}

fn window_title(hwnd: HWND) -> Option<String> {
    unsafe {
        let length = GetWindowTextLengthW(hwnd) as usize;
        if length == 0 {
            return None;
        }
        let mut buffer = vec![0u16; length + 1];
        let written = GetWindowTextW(hwnd, &mut buffer);
        Some(String::from_utf16_lossy(&buffer[..written as usize]))
    }
}

pub fn activate_self() {
    // set_focus on the overlay window already foregrounds it.
}

pub fn mic_supported() -> bool {
    true
}

pub fn request_microphone_access() -> Result<MicrophoneAccess> {
    Ok(MicrophoneAccess::Authorized)
}

pub fn set_window_click_through(app: &tauri::AppHandle, label: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    unsafe {
        let hwnd = HWND(hwnd.0 as *mut _);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let _ = SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            style | WS_EX_LAYERED.0 as isize | WS_EX_TRANSPARENT.0 as isize,
        );
    }
}

/// Windows' "text size" accessibility setting (Accessibility > Text size) is
/// folded into the WebView2 rasterization scale, so a page's CSS pixel no
/// longer maps to one display point. The capture overlay draws the frozen
/// screenshot in display points and must stay pixel-exact, so pin the webview
/// to the display's scale factor instead of the OS text scale.
pub fn pin_webview_to_display_scale(window: &tauri::WebviewWindow, display_scale: f64) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller3;
    use windows_core::Interface;

    let scale = if display_scale.is_finite() && display_scale > 0.0 {
        display_scale
    } else {
        1.0
    };
    if let Err(error) = window.with_webview(move |platform| {
        let controller = platform.controller();
        let Ok(controller3) = controller.cast::<ICoreWebView2Controller3>() else {
            // Older WebView2 runtimes have no rasterization scale control; the
            // overlay keeps the legacy behavior there.
            return;
        };
        unsafe {
            // WebView2 re-derives the rasterization scale from the monitor DPI
            // multiplied by the system text scale, so stop the detection before
            // pinning the value.
            if let Err(error) = controller3.SetShouldDetectMonitorScaleChanges(false) {
                log::warn!(
                    "overlay webview automatic scale detection could not be disabled: {error}"
                );
                // Do not set a scale that WebView2 could immediately overwrite.
                return;
            }
            if let Err(error) = controller3.SetRasterizationScale(scale) {
                log::warn!("overlay webview scale could not be pinned: {error}");
            }
        }
    }) {
        log::warn!("overlay webview scale pinning could not be dispatched: {error}");
    }
}

/// Required exclusion for scrolling controls that may sit inside the capture
/// region. Unlike the best-effort recording helper below, startup must fail if
/// Windows cannot apply the native EXCLUDEFROMCAPTURE policy to this HWND.
pub(crate) fn require_window_capture_exclusion(window: &tauri::WebviewWindow) -> Result<()> {
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::Graphics::Dwm::DwmIsCompositionEnabled;
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    unsafe { RtlGetVersion(&mut version) }
        .ok()
        .map_err(|error| anyhow!("Could not verify scrolling control capture exclusion: {error}"))?;
    // Earlier Windows accepts the value but treats it as WDA_MONITOR, which
    // replaces the control window with a blank area instead of removing it.
    if version.dwMajorVersion < 10
        || (version.dwMajorVersion == 10 && version.dwBuildNumber < 19041)
    {
        bail!("Scrolling capture requires Windows 10 version 2004 or later.");
    }
    if !unsafe { DwmIsCompositionEnabled() }
        .map_err(|error| anyhow!("Could not verify desktop composition: {error}"))?
        .as_bool()
    {
        bail!("Scrolling capture requires desktop composition to exclude its controls.");
    }
    let hwnd = HWND(window.hwnd()?.0 as *mut _);
    // A successful call applies the requested policy to our top-level window.
    // The OS/build and DWM checks above prevent its documented blank-window
    // compatibility fallback. WGC is the native consumer of this policy.
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }
        .map_err(|error| anyhow!("Could not exclude scrolling capture controls: {error}"))
}

pub fn set_window_capture_excluded(app: &tauri::AppHandle, label: &str, excluded: bool) {
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    unsafe {
        let affinity = if excluded {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        let _ = SetWindowDisplayAffinity(HWND(hwnd.0 as *mut _), affinity);
    }
}

// ---------------------------------------------------------------------------
// Global input monitors (WH_MOUSE_LL, WH_KEYBOARD_LL)
// ---------------------------------------------------------------------------

type ClickCallback = Arc<dyn Fn(f64, f64) + Send + Sync>;
type KeyCallback = Arc<dyn Fn(KeyStroke) + Send + Sync>;

static CLICK_CALLBACK: Mutex<Option<ClickCallback>> = Mutex::new(None);
static KEY_CALLBACK: Mutex<Option<KeyCallback>> = Mutex::new(None);

thread_local! {
    static HELD_KEYS: std::cell::RefCell<HeldKeys> =
        const { std::cell::RefCell::new(HeldKeys::new()) };
}

struct MessageLoopWorker {
    thread_id: Option<u32>,
    thread: Option<thread::JoinHandle<()>>,
}

impl MessageLoopWorker {
    fn shutdown(&mut self) {
        let Some(thread) = self.thread.take() else {
            self.thread_id = None;
            return;
        };

        if let Some(thread_id) = self.thread_id.take() {
            if let Err(error) = post_thread_quit(thread_id) {
                // A finished message loop has no queue, so a failed post is
                // harmless when the worker already exited. Joining below
                // still reaps it and makes shutdown deterministic.
                if !thread.is_finished() {
                    log::warn!("Windows input monitor could not request shutdown: {error}");
                }
            }
        }

        // A callback could theoretically own the final handle. Never join the
        // current thread; WM_QUIT will be consumed after that callback returns.
        if thread.thread().id() != thread::current().id() && thread.join().is_err() {
            log::warn!("Windows input monitor thread panicked during shutdown");
        }
    }
}

impl Drop for MessageLoopWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The keystroke overlay shares the click monitor's message-loop lifecycle:
/// the hook is removed before the worker is considered stopped.
pub struct KeyMonitor {
    worker: MessageLoopWorker,
}

impl KeyMonitor {
    fn shutdown(&mut self) {
        self.worker.shutdown();
    }
}

impl KeyMonitorHandle for KeyMonitor {
    fn stop(mut self: Box<Self>) {
        self.shutdown();
    }
}

impl Drop for KeyMonitor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct ClickMonitor {
    worker: MessageLoopWorker,
}

impl ClickMonitor {
    fn shutdown(&mut self) {
        self.worker.shutdown();
    }
}

impl ClickMonitorHandle for ClickMonitor {
    fn stop(mut self: Box<Self>) {
        self.shutdown();
    }
}

impl Drop for ClickMonitor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Installs one low-level hook on a dedicated message-loop thread and waits
/// until the hook exists. `slot` holds the callback the hook procedure reads;
/// it is cleared before the worker returns.
fn start_hook_monitor<C>(
    name: &str,
    hook_id: WINDOWS_HOOK_ID,
    procedure: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
    callback: C,
    slot: &'static Mutex<Option<C>>,
) -> Result<MessageLoopWorker>
where
    C: Send + Sync + Clone + 'static,
{
    {
        let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.is_some() {
            bail!("The Windows input monitor is already running.");
        }
        *guard = Some(callback);
    }

    let (ready_tx, ready_rx) = mpsc::sync_channel::<std::result::Result<u32, String>>(1);
    let installing_thread_id = Arc::new(AtomicU32::new(0));
    let thread_id_slot = Arc::clone(&installing_thread_id);
    let installation_cancelled = Arc::new(AtomicBool::new(false));
    let cancelled_slot = Arc::clone(&installation_cancelled);
    let thread = match thread::Builder::new().name(name.into()).spawn(move || {
        run_hook_loop(
            hook_id,
            procedure,
            slot,
            ready_tx,
            &thread_id_slot,
            &cancelled_slot,
        )
    }) {
        Ok(thread) => thread,
        Err(error) => {
            clear_slot(slot);
            return Err(error.into());
        }
    };

    let thread_id = match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(thread_id)) => thread_id,
        Ok(Err(error)) => {
            let _ = thread.join();
            return Err(anyhow!(error));
        }
        Err(error) => {
            installation_cancelled.store(true, Ordering::Release);
            let thread_id = installing_thread_id.load(Ordering::Acquire);
            let mut worker = MessageLoopWorker {
                thread_id: (thread_id != 0).then_some(thread_id),
                thread: Some(thread),
            };
            worker.shutdown();
            clear_slot(slot);
            return Err(anyhow!(
                "Windows input monitor did not become ready: {error}"
            ));
        }
    };

    Ok(MessageLoopWorker {
        thread_id: Some(thread_id),
        thread: Some(thread),
    })
}

fn run_hook_loop<C>(
    hook_id: WINDOWS_HOOK_ID,
    procedure: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
    slot: &Mutex<Option<C>>,
    ready_tx: mpsc::SyncSender<std::result::Result<u32, String>>,
    installing_thread_id: &AtomicU32,
    installation_cancelled: &AtomicBool,
) {
    unsafe {
        // Thread messages are delivered only after the receiver owns a message
        // queue. Create it before publishing the thread id so WM_QUIT cannot
        // race startup and disappear.
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let thread_id = GetCurrentThreadId();
        installing_thread_id.store(thread_id, Ordering::Release);

        let hook = match SetWindowsHookExW(hook_id, Some(procedure), None, 0) {
            Ok(hook) => hook,
            Err(error) => {
                let _ = ready_tx.send(Err(format!(
                    "The Windows input monitor hook could not be installed: {error}"
                )));
                clear_slot(slot);
                return;
            }
        };

        if installation_cancelled.load(Ordering::Acquire) {
            let _ = UnhookWindowsHookEx(hook);
            clear_slot(slot);
            return;
        }

        if ready_tx.send(Ok(thread_id)).is_err() {
            let _ = UnhookWindowsHookEx(hook);
            clear_slot(slot);
            return;
        }

        loop {
            let status = GetMessageW(&mut message, None, 0, 0).0;
            if status == 0 {
                break;
            }
            if status == -1 {
                log::error!("Windows input monitor message loop failed");
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        if let Err(error) = UnhookWindowsHookEx(hook) {
            log::warn!("Windows input monitor hook could not be removed: {error}");
        }
        clear_slot(slot);
    }
}

fn clear_slot<C>(slot: &Mutex<Option<C>>) {
    *slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

fn post_thread_quit(thread_id: u32) -> windows::core::Result<()> {
    unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let message = wparam.0 as u32;
        if message == WM_LBUTTONDOWN || message == WM_RBUTTONDOWN {
            let data = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let callback = CLICK_CALLBACK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some(callback) = callback {
                callback(data.pt.x as f64, data.pt.y as f64);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

pub fn start_click_monitor(
    callback: Arc<dyn Fn(f64, f64) + Send + Sync>,
) -> Result<Box<dyn ClickMonitorHandle + Send>> {
    let worker = start_hook_monitor(
        "kiri-click-monitor",
        WH_MOUSE_LL,
        mouse_hook_proc,
        callback,
        &CLICK_CALLBACK,
    )?;
    Ok(Box::new(ClickMonitor { worker }))
}

pub fn start_key_monitor(
    callback: Arc<dyn Fn(KeyStroke) + Send + Sync>,
) -> Result<Box<dyn KeyMonitorHandle + Send>> {
    let worker = start_hook_monitor(
        "kiri-key-monitor",
        WH_KEYBOARD_LL,
        keyboard_hook_proc,
        callback,
        &KEY_CALLBACK,
    )?;
    Ok(Box::new(KeyMonitor { worker }))
}

/// The modifier keys physically held right now. Reading the live state keeps
/// the label correct even when a key was pressed before the hook was
/// installed, or when a key-up happened while another application was hung.
unsafe fn held_modifiers() -> KeyModifiers {
    let down = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| {
        (GetAsyncKeyState(key.0 as i32) as u16 & 0x8000) != 0
    };
    KeyModifiers {
        control: down(VK_CONTROL),
        alt: down(VK_MENU),
        shift: down(VK_SHIFT),
        meta: down(VK_LWIN) || down(VK_RWIN),
    }
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let message = wparam.0 as u32;
        let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
        if down || matches!(message, WM_KEYUP | WM_SYSKEYUP) {
            let data = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            // KBDLLHOOKSTRUCT has no repeat bit. Track transitions on this
            // monitor's message-loop thread, including Alt combinations.
            if HELD_KEYS.with_borrow_mut(|keys| keys.first_press(data.vkCode, down)) {
                let stroke = KeyStroke::from_windows(data.vkCode, unsafe { held_modifiers() });
                let callback = KEY_CALLBACK
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                if let (Some(stroke), Some(callback)) = (stroke, callback) {
                    callback(stroke);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_paths_preserve_names_and_remove_canonical_prefixes() {
        for (input, expected) in [
            (
                r"C:\素材 test, 🐈\Kiri Library",
                r"C:\素材 test, 🐈\Kiri Library",
            ),
            (
                r"\\?\C:\素材 test, 🐈\Kiri Library\Assets\说明.png",
                r"C:\素材 test, 🐈\Kiri Library\Assets\说明.png",
            ),
            (
                r"\\?\UNC\server\share\素材 test, 🐈\说明.png",
                r"\\server\share\素材 test, 🐈\说明.png",
            ),
        ] {
            let encoded = shell_encoded_path(Path::new(input)).unwrap();
            assert_eq!(encoded.last(), Some(&0));
            assert_eq!(
                String::from_utf16(&encoded[..encoded.len() - 1]).unwrap(),
                expected
            );
        }
        assert!(shell_encoded_path(Path::new("relative.png")).is_err());
        assert!(shell_encoded_path(Path::new("C:\\bad\0path")).is_err());
    }

    #[test]
    fn message_loop_shutdown_wakes_joins_and_is_idempotent() {
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (stopped_tx, stopped_rx) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || unsafe {
            let mut message = MSG::default();
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
            ready_tx.send(GetCurrentThreadId()).unwrap();
            let stopped_by_quit = GetMessageW(&mut message, None, 0, 0).0 == 0;
            stopped_tx.send(stopped_by_quit).unwrap();
        });
        let thread_id = ready_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("test message loop should become ready");
        let mut worker = MessageLoopWorker {
            thread_id: Some(thread_id),
            thread: Some(thread),
        };

        worker.shutdown();
        worker.shutdown();

        assert!(stopped_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("WM_QUIT should wake the test message loop"));
        assert!(worker.thread_id.is_none());
        assert!(worker.thread.is_none());
    }
}
