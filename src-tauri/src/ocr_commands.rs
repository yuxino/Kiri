use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use crate::commands::{asset_dto, AssetDto};
use crate::core::asset::CaptureKind;
use crate::state::{emit_asset_content_changed, emit_library_changed};
use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::commands::RectDto;
use crate::core::ocr_provider::OcrEngineRef;
use crate::ocr_controller::{
    OcrProviderSettingsDto, OcrRequestLease, OcrRequestOwner, PreparedEngine, PreparedOcrRequestDto,
    SaveOcrProviderProfileRequest,
};
use crate::ocr_source::{
    read_saved_ocr_png, OcrImageVersion, SavedOcrSource, MAX_PREPARED_PNG_BYTES, SOURCE_CHANGED,
};
use crate::state::AppState;

static HISTORY_OCR_BUSY: AtomicBool = AtomicBool::new(false);
const HISTORY_OCR_FAILED: &str = "Couldn't recognize this text again.";

struct HistoryOcrPermit;
impl HistoryOcrPermit {
    fn acquire() -> Result<Self, String> {
        HISTORY_OCR_BUSY
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| "Another image is being recognized. Try again shortly.".into())
    }
}

impl Drop for HistoryOcrPermit {
    fn drop(&mut self) {
        HISTORY_OCR_BUSY.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub async fn get_ocr_provider_settings(
    window: WebviewWindow,
    app: AppHandle,
) -> Result<OcrProviderSettingsDto, String> {
    require_library_window(&window)?;
    let manager = app.state::<AppState>().ocr_providers.clone();
    tauri::async_runtime::spawn_blocking(move || manager.settings())
        .await
        .map_err(|_| "OCR settings could not be loaded.".to_string())
}

#[tauri::command]
pub async fn save_ocr_provider_profile(
    window: WebviewWindow,
    app: AppHandle,
    request: SaveOcrProviderProfileRequest,
) -> Result<OcrProviderSettingsDto, String> {
    require_library_window(&window)?;
    let manager = app.state::<AppState>().ocr_providers.clone();
    tauri::async_runtime::spawn_blocking(move || manager.save(request))
        .await
        .map_err(|_| "OCR settings could not be saved.".to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_ocr_provider_profile(
    window: WebviewWindow,
    app: AppHandle,
    profile_id: String,
    profile_revision: u64,
) -> Result<OcrProviderSettingsDto, String> {
    require_library_window(&window)?;
    let manager = app.state::<AppState>().ocr_providers.clone();
    tauri::async_runtime::spawn_blocking(move || manager.delete(&profile_id, profile_revision))
        .await
        .map_err(|_| "OCR settings could not be saved.".to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_active_ocr_engine(
    window: WebviewWindow,
    app: AppHandle,
    engine: OcrEngineRef,
) -> Result<OcrProviderSettingsDto, String> {
    require_library_window(&window)?;
    let manager = app.state::<AppState>().ocr_providers.clone();
    tauri::async_runtime::spawn_blocking(move || manager.set_active(engine))
        .await
        .map_err(|_| "OCR settings could not be saved.".to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn prepare_ocr_request(
    window: WebviewWindow,
    app: AppHandle,
    selection: RectDto,
) -> Result<PreparedOcrRequestDto, String> {
    let owner = require_active_overlay(&window, &app)?;
    let source = {
        let state = app.state::<AppState>();
        let capture = state.capture.lock().unwrap();
        let session = capture
            .session
            .as_ref()
            .filter(|session| {
                session.capture_id == owner.capture_id
                    && session
                        .overlay_labels
                        .iter()
                        .any(|label| label == &owner.label)
            })
            .ok_or_else(|| "No active capture session.".to_string())?;
        FrozenPngSource {
            png: session.display.png_data.clone(),
            declared_width: session.display.pixel_width,
            declared_height: session.display.pixel_height,
            display_width: session.display.screen_frame.width,
            display_height: session.display.screen_frame.height,
            scale: session.display.backing_scale,
        }
    };
    let cropped = tauri::async_runtime::spawn_blocking(move || crop_frozen_png(source, selection))
        .await
        .map_err(|_| "The OCR image could not be prepared.".to_string())??;
    if cropped.png.len() > MAX_PREPARED_PNG_BYTES {
        return Err("The OCR image exceeds the size limit.".into());
    }

    let (manager, requests) = {
        let state = app.state::<AppState>();
        (state.ocr_providers.clone(), state.ocr_requests.clone())
    };
    let engine = tauri::async_runtime::spawn_blocking(move || manager.prepared_engine())
        .await
        .map_err(|_| "OCR settings could not be loaded.".to_string())?
        .map_err(|error| error.to_string())?;
    // Keep the capture lock across the final owner check and insertion. All
    // capture teardown paths take this lock before clearing pending requests,
    // so cancel/Destroyed cannot race a request back into memory.
    let state = app.state::<AppState>();
    let capture = state.capture.lock().unwrap();
    let still_active = capture.session.as_ref().is_some_and(|session| {
        session.capture_id == owner.capture_id
            && session
                .overlay_labels
                .iter()
                .any(|overlay_label| overlay_label == &owner.label)
    });
    if !still_active || window.label() != owner.label {
        return Err("The active capture overlay changed.".into());
    }
    requests
        .prepare(owner, cropped.png, (cropped.width, cropped.height), engine, None)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn recognize_prepared_ocr_local(
    window: WebviewWindow,
    app: AppHandle,
    request_id: String,
) -> Result<OcrRecognitionDto, String> {
    let owner = require_active_overlay(&window, &app)?;
    let requests = app.state::<AppState>().ocr_requests.clone();
    let lease = requests
        .begin(&owner, &request_id)
        .map_err(|error| error.to_string())?;
    let png = lease.png.clone();
    let resources = app.path().resource_dir().ok();
    let result = tauri::async_runtime::spawn_blocking(move || {
        crate::ocr::recognize_text(&png, resources.as_deref())
    })
    .await;
    if lease.cancellation.is_cancelled() {
        return Err("The OCR request was canceled.".into());
    }
    match result {
        Ok(Ok(text)) => {
            let result = save_overlay_result(&app, &owner, &lease, text)?;
            requests.complete(&lease);
            Ok(result)
        }
        Ok(Err(error)) => {
            log::error!("local OCR recognition failed: {error:#}");
            requests.restore_after_failure(&lease);
            Err("Local OCR failed.".into())
        }
        Err(error) => {
            log::error!("local OCR worker failed: {error}");
            requests.restore_after_failure(&lease);
            Err("Local OCR failed.".into())
        }
    }
}

#[tauri::command]
pub async fn recognize_prepared_ocr_remote(
    window: WebviewWindow,
    app: AppHandle,
    request_id: String,
    profile_id: String,
    profile_revision: u64,
) -> Result<OcrRecognitionDto, String> {
    let owner = require_active_overlay(&window, &app)?;
    let (requests, manager, client) = {
        let state = app.state::<AppState>();
        (
            state.ocr_requests.clone(),
            state.ocr_providers.clone(),
            state.remote_ocr(),
        )
    };
    let lease = requests
        .begin(&owner, &request_id)
        .map_err(|error| error.to_string())?;
    if !matches!(
        &lease.engine,
        PreparedEngine::Profile { profile, .. }
            if profile.id == profile_id && profile.revision == profile_revision
    ) {
        requests.restore_after_failure(&lease);
        return Err("OCR provider profile changed; prepare the request again.".into());
    }

    let lookup_id = profile_id.clone();
    let resolved_task = tauri::async_runtime::spawn_blocking(move || {
        manager.resolve_remote(&lookup_id, profile_revision, false)
    });
    let resolved = tokio::select! {
        biased;
        _ = lease.cancellation.cancelled() => {
            return Err("The OCR request was canceled.".into());
        }
        resolved = resolved_task => resolved,
    };
    let resolved = match resolved {
        Ok(Ok(resolved)) => resolved,
        Ok(Err(error)) => {
            requests.restore_after_failure(&lease);
            return Err(error.to_string());
        }
        Err(_) => {
            requests.restore_after_failure(&lease);
            return Err("OCR provider settings could not be loaded.".into());
        }
    };
    let Some(client) = client else {
        requests.restore_after_failure(&lease);
        return Err("Remote OCR is unavailable.".into());
    };
    let endpoint = match resolved.profile.endpoint() {
        Ok(endpoint) => endpoint,
        Err(_) => {
            requests.restore_after_failure(&lease);
            return Err("Remote OCR endpoint is invalid.".into());
        }
    };
    if lease.cancellation.is_cancelled()
        || require_active_overlay(&window, &app).ok().as_ref() != Some(&owner)
    {
        return Err("The OCR request was canceled.".into());
    }
    let result = tokio::select! {
        biased;
        _ = lease.cancellation.cancelled() => {
            return Err("The OCR request was canceled.".into());
        }
        result = client.recognize(
            &endpoint,
            &resolved.profile.model,
            &resolved.api_key,
            &lease.png,
        ) => result,
    };
    match result {
        Ok(text) => {
            let result = save_overlay_result(&app, &owner, &lease, text)?;
            requests.complete(&lease);
            Ok(result)
        }
        Err(error) => {
            requests.restore_after_failure(&lease);
            Err(error.to_string())
        }
    }
}

#[tauri::command]
pub fn cancel_prepared_ocr(
    window: WebviewWindow,
    app: AppHandle,
    request_id: String,
) -> Result<(), String> {
    let owner = require_active_overlay(&window, &app)?;
    app.state::<AppState>()
        .ocr_requests
        .cancel(&owner, &request_id)
        .map_err(|error| error.to_string())
}

pub(crate) fn require_library_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "library" {
        Ok(())
    } else {
        Err("This command is only available from the library window.".into())
    }
}

pub(crate) fn require_active_overlay(
    window: &WebviewWindow,
    app: &AppHandle,
) -> Result<OcrRequestOwner, String> {
    let label = window.label().to_string();
    let state = app.state::<AppState>();
    let capture = state.capture.lock().unwrap();
    capture
        .session
        .as_ref()
        .filter(|session| {
            session
                .overlay_labels
                .iter()
                .any(|overlay_label| overlay_label == &label)
        })
        .map(|session| OcrRequestOwner {
            label,
            capture_id: session.capture_id,
        })
        .ok_or_else(|| "This command is only available from the active capture overlay.".into())
}

pub(crate) struct FrozenPngSource {
    pub(crate) png: Arc<[u8]>,
    pub(crate) declared_width: i64,
    pub(crate) declared_height: i64,
    pub(crate) display_width: f64,
    pub(crate) display_height: f64,
    pub(crate) scale: f64,
}

pub(crate) struct CroppedPng {
    pub(crate) png: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(crate) fn crop_frozen_png(source: FrozenPngSource, selection: RectDto) -> Result<CroppedPng, String> {
    let values = [
        selection.x,
        selection.y,
        selection.width,
        selection.height,
        source.display_width,
        source.display_height,
        source.scale,
    ];
    if values.iter().any(|value| !value.is_finite())
        || selection.x < 0.0
        || selection.y < 0.0
        || selection.width <= 0.0
        || selection.height <= 0.0
        || source.display_width <= 0.0
        || source.display_height <= 0.0
        || source.scale <= 0.0
        || selection.x + selection.width > source.display_width + 0.01
        || selection.y + selection.height > source.display_height + 0.01
    {
        return Err("The OCR selection is invalid.".into());
    }
    let image = image::load_from_memory_with_format(source.png.as_ref(), image::ImageFormat::Png)
        .map_err(|_| "The frozen capture image is invalid.".to_string())?;
    let actual_width = image.width();
    let actual_height = image.height();
    if u32::try_from(source.declared_width).ok() != Some(actual_width)
        || u32::try_from(source.declared_height).ok() != Some(actual_height)
    {
        return Err("The frozen capture dimensions do not match.".into());
    }

    let left = (selection.x * source.scale).floor().max(0.0) as u32;
    let top = (selection.y * source.scale).floor().max(0.0) as u32;
    let right = ((selection.x + selection.width) * source.scale)
        .ceil()
        .min(actual_width as f64) as u32;
    let bottom = ((selection.y + selection.height) * source.scale)
        .ceil()
        .min(actual_height as f64) as u32;
    let width = right.saturating_sub(left);
    let height = bottom.saturating_sub(top);
    if width == 0 || height == 0 || right > actual_width || bottom > actual_height {
        return Err("The OCR selection is invalid.".into());
    }
    let cropped = image.crop_imm(left, top, width, height);
    let mut output = std::io::Cursor::new(Vec::new());
    cropped
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|_| "The OCR image could not be prepared.".to_string())?;
    Ok(CroppedPng {
        png: output.into_inner(),
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_source() -> FrozenPngSource {
        let image = image::RgbaImage::from_fn(8, 6, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        FrozenPngSource {
            png: png.into_inner().into(),
            declared_width: 8,
            declared_height: 6,
            display_width: 4.0,
            display_height: 3.0,
            scale: 2.0,
        }
    }

    #[test]
    fn crops_selection_at_backing_scale() {
        let cropped = crop_frozen_png(
            fixture_source(),
            RectDto {
                x: 1.0,
                y: 0.5,
                width: 2.0,
                height: 1.5,
            },
        )
        .unwrap();
        assert_eq!((cropped.width, cropped.height), (4, 3));
        let decoded = image::load_from_memory(&cropped.png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 3));
    }

    #[test]
    fn rejects_out_of_bounds_and_dimension_mismatch() {
        assert!(crop_frozen_png(
            fixture_source(),
            RectDto {
                x: 3.0,
                y: 0.0,
                width: 2.0,
                height: 1.0,
            },
        )
        .is_err());

        let mut source = fixture_source();
        source.declared_width = 9;
        assert!(crop_frozen_png(
            source,
            RectDto {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
        )
        .is_err());
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrRecognitionDto {
    text: String,
    saved: bool,
    asset: Option<AssetDto>,
}

fn import_result(
    app: &AppHandle,
    png: &[u8],
    text: String,
    source: Option<String>,
    identity: Option<(uuid::Uuid, uuid::Uuid)>,
) -> OcrRecognitionDto {
    let asset = if text.trim().is_empty() {
        None
    } else {
        let save = || -> Result<AssetDto, String> {
            let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(png))
                .map_err(|_| "The OCR image could not be read.".to_string())?;
            let (width, height) = image::ImageDecoder::dimensions(&decoder);
            let state = app.state::<AppState>();
            let mut context = state.library.lock().unwrap();
            if identity.is_some_and(|expected| {
                expected
                    != (
                        context.expected_library_id(),
                        context.expected_library_generation(),
                    )
            }) {
                return Err("The library changed during text recognition.".into());
            }
            let library = context.library_mut().map_err(|e| e.to_string())?;
            library
                .import_ocr(png, width as i64, height as i64, text.clone(), source)
                .map(|asset| asset_dto(&asset))
                .map_err(|e| e.to_string())
        };
        match save() {
            Ok(asset) => {
                emit_library_changed(app);
                Some(asset)
            }
            Err(error) => {
                log::warn!("OCR history could not be saved: {error}");
                None
            }
        }
    };
    OcrRecognitionDto {
        saved: asset.is_some(),
        text,
        asset,
    }
}

fn save_overlay_result(
    app: &AppHandle,
    owner: &OcrRequestOwner,
    lease: &crate::ocr_controller::OcrRequestLease,
    text: String,
) -> Result<OcrRecognitionDto, String> {
    // Capture teardown and library moves cannot interleave this final check and save.
    let state = app.state::<AppState>();
    let capture = state.capture.lock().unwrap();
    let session = capture
        .session
        .as_ref()
        .filter(|session| {
            session.capture_id == owner.capture_id && session.overlay_labels.contains(&owner.label)
        })
        .ok_or("The OCR request was canceled.")?;
    if lease.cancellation.is_cancelled() {
        return Err("The OCR request was canceled.".into());
    }
    Ok(import_result(
        app,
        &lease.png,
        text,
        session.source_application.clone(),
        None,
    ))
}

#[tauri::command]
pub async fn list_ocr_records(
    window: WebviewWindow,
    app: AppHandle,
    query: String,
) -> Result<Vec<AssetDto>, String> {
    require_library_window(&window)?;
    // Metadata on a custom/external library can block; keep it off the UI thread.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|e| e.to_string())?;
        Ok(library
            .search(&query, false)
            .iter()
            .filter(|a| a.ocr_text.is_some())
            .map(asset_dto)
            .collect())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn update_ocr_history_text(
    window: WebviewWindow,
    app: AppHandle,
    id: String,
    expected_text: String,
    replacement: Option<String>,
    expected_revision: Option<uuid::Uuid>,
) -> Result<AssetDto, String> {
    require_library_window(&window)?;
    let id = uuid::Uuid::parse_str(&id).map_err(|_| "Invalid text history record.".to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let asset = context
        .library_mut()
        .map_err(|error| error.to_string())?
        .update_ocr_text(&id, &expected_text, expected_revision, replacement)
        .map_err(|error| error.to_string())?;
    drop(context);
    emit_library_changed(&app);
    emit_asset_content_changed(&app, &id);
    Ok(asset_dto(&asset))
}

#[tauri::command]
pub async fn recognize_asset_local(
    window: WebviewWindow,
    app: AppHandle,
    id: String,
) -> Result<OcrRecognitionDto, String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|_| "Invalid image.".to_string())?;
    if window.label() != "library"
        && window.label() != format!("viewer-{id}")
        && window.label() != format!("editor-{id}")
    {
        return Err("Text recognition is unavailable from this window.".into());
    }
    let permit = HistoryOcrPermit::acquire()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        let (png, source, identity) = {
            let state = app.state::<AppState>();
            let mut context = state.library.lock().unwrap();
            let identity = (
                context.expected_library_id(),
                context.expected_library_generation(),
            );
            let library = context.library().map_err(|e| e.to_string())?;
            let asset = library.asset_by_id(&parsed).ok_or("Image not found.")?;
            if asset.kind != CaptureKind::Image || asset.trashed_at.is_some() {
                return Err("Choose a screenshot from the library.".into());
            }
            let path = library
                .readable_asset_url(asset)
                .map_err(|e| e.to_string())?;
            let png = read_saved_ocr_png(&path)?.bytes;
            (png, asset.source_application.clone(), identity)
        };
        let text = crate::ocr::recognize_text(&png, app.path().resource_dir().ok().as_deref())
            .map_err(|_| "Local OCR failed.".to_string())?;
        // This result owns a snapshot: editing the source does not change its pixels.
        Ok(import_result(&app, &png, text, source, Some(identity)))
    })
    .await
    .map_err(|_| "Local OCR failed.".to_string())?
}

#[tauri::command]
pub async fn prepare_ocr_history_request(
    window: WebviewWindow,
    app: AppHandle,
    id: uuid::Uuid,
    expected_revision: Option<uuid::Uuid>,
) -> Result<PreparedOcrRequestDto, String> {
    require_library_window(&window)?;
    let permit = HistoryOcrPermit::acquire()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        let state = app.state::<AppState>();
        let history_generation = state.ocr_requests.history_generation();
        let (version, path) = {
            let mut context = state.library.lock().unwrap();
            let version = OcrImageVersion::new(&context, id, expected_revision);
            let library = context.library().map_err(|_| HISTORY_OCR_FAILED)?;
            let asset = library
                .ocr_history_record(&id, expected_revision)
                .map_err(|_| SOURCE_CHANGED)?;
            (version, library.asset_url(asset))
        };
        let (source, png, width, height) = SavedOcrSource::read(version, path)?;
        let engine = state.ocr_providers.prepared_engine().map_err(|_| HISTORY_OCR_FAILED)?;
        if !window.is_visible().unwrap_or(false) {
            return Err("The OCR request was canceled.".into());
        }
        state
            .ocr_requests
            .prepare_history(
                png,
                (width, height),
                engine,
                Some(source),
                history_generation,
            )
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| HISTORY_OCR_FAILED.to_string())?
}

#[tauri::command]
pub fn cancel_ocr_history_request(
    window: WebviewWindow,
    app: AppHandle,
    request_id: String,
) -> Result<(), String> {
    require_library_window(&window)?;
    app.state::<AppState>()
        .ocr_requests
        .cancel(&OcrRequestOwner::history(), &request_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn recognize_ocr_history_request(
    window: WebviewWindow,
    app: AppHandle,
    request_id: String,
    send_remote: bool,
    replace_correction: bool,
) -> Result<Option<AssetDto>, String> {
    require_library_window(&window)?;
    let _permit = HistoryOcrPermit::acquire()?;
    let requests = app.state::<AppState>().ocr_requests.clone();
    let lease = requests
        .begin(&OcrRequestOwner::history(), &request_id)
        .map_err(|error| error.to_string())?;
    let result = rerecognize_history(&app, &lease, send_remote, replace_correction).await;
    // Each Send uses a fresh prepared image. Errors never resend automatically.
    requests.complete(&lease);
    result
}

async fn rerecognize_history(
    app: &AppHandle,
    lease: &OcrRequestLease,
    send_remote: bool,
    replace_correction: bool,
) -> Result<Option<AssetDto>, String> {
    let source = lease.history_source.clone().ok_or(HISTORY_OCR_FAILED)?;
    let state = app.state::<AppState>();
    let manager = state.ocr_providers.clone();
    let check_app = app.clone();
    let check_source = source.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = check_app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        checked_history_library(&mut context, &check_source, replace_correction)?;
        Ok::<_, String>(())
    })
    .await
    .map_err(|_| HISTORY_OCR_FAILED.to_string())??;
    if lease.cancellation.is_cancelled() {
        return Err("The OCR request was canceled.".into());
    }

    let text = match &lease.engine {
        PreparedEngine::Local if !send_remote => {
            let png = lease.png.clone();
            let resources = app.path().resource_dir().ok();
            tauri::async_runtime::spawn_blocking(move || {
                if !matches!(manager.prepared_engine(), Ok(PreparedEngine::Local)) {
                    return Err("The OCR engine changed. Try again.".to_string());
                }
                crate::ocr::recognize_text(&png, resources.as_deref())
                    .map_err(|_| "Local OCR failed.".to_string())
            })
            .await
            .map_err(|_| HISTORY_OCR_FAILED.to_string())??
        }
        PreparedEngine::Profile { profile, .. } if send_remote => {
            let (id, revision) = (profile.id.clone(), profile.revision);
            let resolved = tauri::async_runtime::spawn_blocking(move || {
                manager.resolve_remote(&id, revision, true)
            })
            .await
            .map_err(|_| HISTORY_OCR_FAILED.to_string())?
            .map_err(|error| error.to_string())?;
            let client = state.remote_ocr().ok_or("Remote OCR is unavailable.")?;
            let endpoint = resolved.profile.endpoint().map_err(|_| "Remote OCR endpoint is invalid.")?;
            tokio::select! {
                biased;
                _ = lease.cancellation.cancelled() => return Err("The OCR request was canceled.".into()),
                result = client.recognize(&endpoint, &resolved.profile.model, &resolved.api_key, &lease.png) => {
                    result.map_err(|error| error.to_string())?
                }
            }
        }
        _ => return Err(HISTORY_OCR_FAILED.into()),
    };

    let app = app.clone();
    let canceled = lease.cancellation.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let library = checked_history_library(&mut context, &source, replace_correction)?;
        if canceled.is_cancelled() {
            return Err("The OCR request was canceled.".into());
        }
        let updated = library
            .replace_ocr_recognition(&source.version.id, source.version.revision, replace_correction, text)
            .map_err(|_| HISTORY_OCR_FAILED)?;
        drop(context);
        if let Some(asset) = updated {
            emit_library_changed(&app);
            emit_asset_content_changed(&app, &asset.id);
            return Ok(Some(asset_dto(&asset)));
        }
        Ok(None)
    })
    .await
    .map_err(|_| HISTORY_OCR_FAILED.to_string())?
}

fn checked_history_library<'a>(
    context: &'a mut crate::core::library_location::LibraryContext,
    source: &SavedOcrSource,
    replace_correction: bool,
) -> Result<&'a mut crate::core::library::AssetLibrary, String> {
    if !source.version.matches_library(context) {
        return Err(SOURCE_CHANGED.into());
    }
    let library = context.library_mut().map_err(|_| HISTORY_OCR_FAILED)?;
    let asset = library
        .ocr_history_record(&source.version.id, source.version.revision)
        .map_err(|_| SOURCE_CHANGED)?;
    if !source.matches(library, asset) || (asset.ocr_original_text.is_some() && !replace_correction) {
        return Err(SOURCE_CHANGED.into());
    }
    Ok(library)
}

#[tauri::command]
pub fn copy_history_text(window: WebviewWindow, text: String) -> Result<(), String> {
    if window.label() != "library"
        && !window.label().starts_with("viewer-")
        && !window.label().starts_with("editor-")
    {
        return Err("This command is unavailable from this window.".into());
    }
    if text.len() > 1024 * 1024 {
        return Err("Text exceeds the size limit.".into());
    }
    crate::platform::write_text_to_clipboard(&text).map_err(|_| "Couldn't copy text.".into())
}
