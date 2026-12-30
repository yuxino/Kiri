//! macOS, viewer-scoped. A stale version is always rejected, never redirected
//! to the current asset. No path crosses the IPC boundary.
use crate::{core::asset::CaptureKind, frame_core::Preview, state::AppState};
use std::{
    collections::HashMap,
    fs::File,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
};
use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;

type Reply<T> = Result<T, ()>;
type Generation = (u128, u128);
struct Slot {
    version: String,
    preview: Option<Arc<Preview>>,
}
static LIVE: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Mutex::default);

fn owned(owner: &str, id: &str) -> Reply<Uuid> {
    let asset = Uuid::parse_str(id).map_err(|_| ())?;
    (owner == format!("viewer-{asset}"))
        .then_some(asset)
        .ok_or(())
}

fn authorized<T>(
    state: &AppState,
    id: Uuid,
    work: impl FnOnce(PathBuf, Generation) -> Reply<T>,
) -> Reply<T> {
    let mut ctx = state.library.lock().map_err(|_| ())?;
    let generation = (
        ctx.expected_library_id().as_u128(),
        ctx.expected_library_generation().as_u128(),
    );
    let library = ctx.library().map_err(|_| ())?;
    let asset = library
        .asset_by_id(&id)
        .filter(|a| a.kind == CaptureKind::Video && a.trashed_at.is_none())
        .ok_or(())?;
    work(
        library.readable_asset_url(asset).map_err(|_| ())?,
        generation,
    )
}

pub fn retire(owner: &str, version: Option<&str>) {
    if let Ok(mut slots) = LIVE.lock() {
        if slots
            .get(owner)
            .is_some_and(|s| version.is_none_or(|v| s.version == v))
        {
            if let Some(preview) = slots.remove(owner).and_then(|s| s.preview) {
                preview.close();
            }
        }
    }
}
pub fn retire_all() {
    if let Ok(mut slots) = LIVE.lock() {
        for (_, slot) in slots.drain() {
            if let Some(p) = slot.preview {
                p.close()
            }
        }
    }
}
fn find(owner: &str, version: &str) -> Option<Arc<Preview>> {
    let slots = LIVE.lock().ok()?;
    let slot = slots.get(owner)?;
    if slot.version != version {
        return None;
    }
    slot.preview.clone()
}
fn current(state: &AppState, owner: &str, id: Uuid, source: &Arc<Preview>) -> bool {
    let ok = authorized(state, id, |path, gen| {
        source.current(&path, gen).then_some(()).ok_or(())
    })
    .is_ok()
        && find(owner, &source.version).is_some_and(|active| Arc::ptr_eq(&active, source));
    if !ok {
        retire(owner, Some(&source.version))
    }
    ok
}

#[tauri::command]
pub async fn open_video_preview(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
) -> Reply<Option<String>> {
    let owner = window.label().to_owned();
    let asset = owned(&owner, &id)?;
    let version = Uuid::new_v4().to_string();
    {
        let mut live = LIVE.lock().map_err(|_| ())?;
        let slot = Slot {
            version: version.clone(),
            preview: None,
        };
        if let Some(old) = live.insert(owner.clone(), slot).and_then(|s| s.preview) {
            old.close()
        }
    }
    let key = owner.clone();
    let v = version.clone();
    let ok = tauri::async_runtime::spawn_blocking(move || -> Reply<bool> {
        let state = app.state::<AppState>();
        let (file, gen, mov) = authorized(&state, asset, |path, gen| {
            use std::os::unix::fs::OpenOptionsExt;
            // Darwin O_NOFOLLOW: refuse a final-component symlink during open.
            let file = File::options()
                .read(true)
                .custom_flags(0x100)
                .open(&path)
                .map_err(|_| ())?;
            let mov = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("mov"));
            Ok((file, gen, mov))
        })?;
        let p = match Preview::open(&std::env::temp_dir(), v.clone(), gen, file, mov) {
            Ok(p) => p,
            // EXDEV, ENOTSUP and EOPNOTSUPP on Darwin. Keep normal playback
            // on other volumes without offering an independent still decoder.
            Err(e) if matches!(e.raw_os_error(), Some(18 | 45 | 102)) => return Ok(false),
            Err(_) => return Err(()),
        };
        authorized(&state, asset, |path, g| {
            p.current(&path, g).then_some(()).ok_or(())
        })?;
        if app.get_webview_window(&key).is_none() {
            return Err(());
        }
        let mut live = LIVE.lock().map_err(|_| ())?;
        let slot = live.get_mut(&key).filter(|x| x.version == v).ok_or(())?;
        slot.preview = Some(Arc::new(p));
        Ok(true)
    })
    .await;
    if matches!(ok, Ok(Ok(true))) {
        return Ok(Some(version));
    }
    retire(&owner, Some(&version));
    if matches!(ok, Ok(Ok(false))) {
        Ok(None)
    } else {
        Err(())
    }
}
pub fn range<T>(
    state: &AppState,
    owner: &str,
    id: &str,
    version: &str,
    read: impl FnOnce(File, &'static str) -> Option<T>,
) -> Option<T> {
    let asset = owned(owner, id).ok()?;
    let p = find(owner, version)?;
    if !current(state, owner, asset, &p) {
        return None;
    }
    let bytes = read(
        p.range_file()?,
        if p.quicktime {
            "video/quicktime"
        } else {
            "video/mp4"
        },
    )?;
    current(state, owner, asset, &p).then_some(bytes)
}

#[tauri::command]
pub async fn read_preview_frame(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    version: String,
    seq: u64,
    target_us: i64,
) -> Reply<tauri::ipc::Response> {
    let owner = window.label().to_owned();
    let asset = owned(&owner, &id)?;
    let p = find(&owner, &version).ok_or(())?;
    let job = p.begin(seq).ok_or(())?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if !current(&state, &owner, asset, &p) {
            return Err(());
        }
        let data = p.decode(&job, target_us);
        if !current(&state, &owner, asset, &p) {
            return Err(());
        }
        p.finish(&job, data)
            .map(tauri::ipc::Response::new)
            .ok_or(())
    })
    .await
    .map_err(|_| ())?
}
#[tauri::command]
pub fn cancel_preview_frame(window: WebviewWindow, version: String, seq: u64) {
    if let Some(preview) = find(window.label(), &version) {
        preview.cancel(seq)
    }
}
#[tauri::command]
pub fn close_video_preview(window: WebviewWindow, version: String) {
    retire(window.label(), Some(&version))
}
