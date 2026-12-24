//! Local asset-library persistence and recoverable Trash operations.
//! Storage layout and JSON schema stay compatible with the Swift app, so an
//! existing library at ~/Library/Application Support/kiri keeps working.

#[cfg(test)]
use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::core::annotation::AnnotationDocument;
use crate::core::asset::{CaptureAsset, CaptureKind};
use crate::core::video_project::{self, VideoProject, VideoProjectError, VideoProjectSnapshot};

#[derive(Debug, Error)]
pub enum AssetLibraryError {
    #[error("asset not found")]
    AssetNotFound,
    #[error("tag not found")]
    TagNotFound,
    #[error("OCR text is empty or exceeds the size limit")]
    InvalidOcrText,
    #[error("this asset is not an active OCR history record")]
    UnsupportedOcrRecord,
    #[error("the OCR text changed since it was opened")]
    OcrTextChanged,
    #[error("replacing a correction requires confirmation")]
    OcrCorrectionNeedsConfirmation,
    #[error("invalid filename")]
    InvalidFilename,
    #[error("a file with that name already exists")]
    FilenameInUse,
    #[error("tag name is empty")]
    InvalidTagName,
    #[error("tag already exists")]
    TagAlreadyExists,
    #[error("the tag changed since editing started")]
    TagChanged,
    #[error("rename was committed, but directory synchronization failed")]
    CommittedRenameSyncFailed,
    #[error("library index contains duplicate asset ids or filenames")]
    DuplicateIndexEntry,
    #[error("the asset file is missing")]
    AssetFileMissing,
    #[error("the asset file is still present")]
    AssetFileStillPresent,
    #[error("the selected replacement does not match the asset type")]
    InvalidReplacementFile,
    #[error("image dimensions must be positive")]
    InvalidImageDimensions,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("library index is corrupted: {0}")]
    CorruptIndex(#[source] serde_json::Error),
    #[error("library index was updated, but {failed_files} file(s) could not be removed")]
    CleanupFailed { failed_files: usize },
    #[error("annotation projects are available only for image assets")]
    UnsupportedAnnotationAsset,
    #[error("annotation project already exists")]
    AnnotationProjectAlreadyExists,
    #[error("annotation project files are incomplete")]
    IncompleteAnnotationProject,
    #[error("annotation project is corrupted: {0}")]
    CorruptAnnotationProject(String),
    #[error("annotation project no longer matches the stored image")]
    StaleAnnotationProject,
    #[error("annotation editor snapshot changed before it could be saved")]
    AnnotationRevisionMismatch,
    #[error("The screenshot is in Trash. Restore it before saving.")]
    AnnotationAssetTrashed,
}

pub type Result<T> = std::result::Result<T, AssetLibraryError>;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AssetTagEdit {
    Add { tag: String },
    Remove { tag: String },
    Rename { from: String, to: String },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetTagAction {
    Add,
    AddExisting,
    Remove,
}

const ANNOTATION_PROJECT_VERSION: u32 = 1;
const MAX_OCR_HISTORY_TEXT_BYTES: usize = 1024 * 1024;
const MAX_INDEXED_OCR_TEXT_BYTES: usize = 32 * 1024;

/// Test-only view of a validated annotation project.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
struct LoadedAnnotationProject {
    document: serde_json::Value,
    document_url: PathBuf,
    source_url: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EditorAnnotationState {
    None,
    Valid,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetAvailability {
    Ready,
    Missing,
    Unreadable,
}

/// One content-addressed editor baseline. `source` is the exact image the
/// editor must display: the immutable clean source for a valid project, or the
/// current flattened image when no usable project exists.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedEditorSnapshot {
    pub revision_sha256: String,
    pub state: EditorAnnotationState,
    pub document: Option<serde_json::Value>,
    pub source: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredAnnotationProject {
    project_version: u32,
    source_sha256: String,
    rendered_sha256: String,
    document: serde_json::Value,
}

struct EditorSnapshotFiles {
    asset: CaptureAsset,
    rendered: Vec<u8>,
    encoded: Option<Vec<u8>>,
    source: Option<Vec<u8>>,
    document_url: PathBuf,
    source_url: PathBuf,
    revision_sha256: String,
    state: EditorAnnotationState,
    valid_project: Option<StoredAnnotationProject>,
}

pub struct AssetLibrary {
    assets_url: PathBuf,
    thumbnails_url: PathBuf,
    annotations_url: PathBuf,
    video_projects_url: PathBuf,
    index_url: PathBuf,
    index: Vec<CaptureAsset>,
    #[cfg(test)]
    persist_count: Cell<usize>,
    #[cfg(test)]
    persist_fail: Cell<bool>,
    #[cfg(test)]
    annotation_replace_fail_at_write: Cell<Option<usize>>,
}

impl AssetLibrary {
    pub fn open(root_url: PathBuf) -> Result<Self> {
        Self::open_with_creation(root_url, true)
    }

    pub fn open_existing(root_url: PathBuf) -> Result<Self> {
        Self::open_with_creation(root_url, false)
    }

    fn open_with_creation(root_url: PathBuf, allow_creation: bool) -> Result<Self> {
        let assets_url = root_url.join("Assets");
        let thumbnails_url = root_url.join("Thumbnails");
        let annotations_url = root_url.join("Annotations");
        let video_projects_url = root_url.join("VideoProjects");
        let index_url = root_url.join("library.json");

        if allow_creation {
            std::fs::create_dir_all(&root_url)?;
            ensure_directory(&root_url)?;
            ensure_or_create_directory(&assets_url)?;
            ensure_or_create_directory(&thumbnails_url)?;
            ensure_or_create_directory(&annotations_url)?;
        } else {
            ensure_directory(&root_url)?;
            ensure_directory(&assets_url)?;
            ensure_directory(&thumbnails_url)?;
            ensure_directory(&annotations_url)?;
        }
        // Older managed libraries predate video drafts. Missing is valid;
        // symlinks and non-directories never are. Create only on first save.
        ensure_optional_directory(&video_projects_url)?;

        let index = match std::fs::symlink_metadata(&index_url) {
            Ok(_) => {
                ensure_regular_file(&index_url)?;
                let data = std::fs::read(&index_url)?;
                serde_json::from_slice::<Vec<CaptureAsset>>(&data)
                    .map_err(AssetLibraryError::CorruptIndex)?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && allow_creation => {
                atomic_write(&index_url, b"[]")?;
                Vec::new()
            }
            Err(error) => return Err(AssetLibraryError::Io(error)),
        };
        validate_index(&index)?;

        Ok(Self {
            assets_url,
            thumbnails_url,
            annotations_url,
            video_projects_url,
            index_url,
            index,
            #[cfg(test)]
            persist_count: Cell::new(0),
            #[cfg(test)]
            persist_fail: Cell::new(false),
            #[cfg(test)]
            annotation_replace_fail_at_write: Cell::new(None),
        })
    }

    /// Mirrors `AssetLibrary.defaultRootURL()`: `~/Library/Application
    /// Support/kiri` on macOS, `%APPDATA%/kiri` on Windows.
    pub fn default_root_url() -> Option<PathBuf> {
        dirs::data_dir().map(|dir| dir.join("kiri"))
    }

    /// Revalidates the on-disk library boundary after startup. Custom-library
    /// volumes can disappear or be replaced while Kiri is running, so callers
    /// must not rely only on the checks performed by `open_existing`.
    pub fn validate_storage_layout(&self) -> Result<()> {
        let root_url = self
            .index_url
            .parent()
            .ok_or(AssetLibraryError::InvalidFilename)?;
        ensure_directory(root_url)?;
        ensure_directory(&self.assets_url)?;
        ensure_directory(&self.thumbnails_url)?;
        ensure_directory(&self.annotations_url)?;
        ensure_optional_directory(&self.video_projects_url)?;
        ensure_regular_file(&self.index_url)?;
        Ok(())
    }

    pub fn asset_url(&self, asset: &CaptureAsset) -> PathBuf {
        self.assets_url.join(&asset.filename)
    }

    /// Current shareable file bytes, excluding thumbnails and edit projects.
    /// Missing files, directories, and symlinks have no displayable size.
    pub fn asset_file_size(&self, asset: &CaptureAsset) -> Option<u64> {
        std::fs::symlink_metadata(self.asset_url(asset))
            .ok()
            .filter(|metadata| metadata.is_file())
            .map(|metadata| metadata.len())
    }

    pub fn load_video_project(
        &self,
        id: &uuid::Uuid,
        library_id: uuid::Uuid,
        generation: uuid::Uuid,
    ) -> std::result::Result<VideoProjectSnapshot, VideoProjectError> {
        let asset = self.video_project_asset(id)?;
        video_project::load_project(
            asset,
            &self.asset_url(asset),
            &self.video_project_url(asset),
            library_id,
            generation,
        )
    }

    /// Caller holds the managed-library mutex through the compare-and-swap.
    pub fn save_video_project(
        &self,
        id: &uuid::Uuid,
        library_id: uuid::Uuid,
        generation: uuid::Uuid,
        revision: &str,
        project: VideoProject,
    ) -> std::result::Result<VideoProjectSnapshot, VideoProjectError> {
        let asset = self.video_project_asset(id)?;
        ensure_or_create_directory(&self.video_projects_url)
            .map_err(|_| VideoProjectError::Unavailable)?;
        if let Some(root) = self.video_projects_url.parent() {
            sync_directory(root).map_err(|_| VideoProjectError::Unavailable)?;
        }
        video_project::save_project(
            asset,
            &self.asset_url(asset),
            &self.video_project_url(asset),
            library_id,
            generation,
            revision,
            project,
        )
    }

    fn video_project_asset(
        &self,
        id: &uuid::Uuid,
    ) -> std::result::Result<&CaptureAsset, VideoProjectError> {
        self.validate_storage_layout()
            .map_err(|_| VideoProjectError::Unavailable)?;
        self.asset_by_id(id)
            .filter(|asset| asset.kind == CaptureKind::Video)
            .ok_or(VideoProjectError::Unavailable)
    }

    fn video_project_url(&self, asset: &CaptureAsset) -> PathBuf {
        self.video_projects_url.join(format!("{}.json", asset.id))
    }

    pub fn asset_availability(&self, id: &uuid::Uuid) -> Result<AssetAvailability> {
        self.validate_storage_layout()?;
        let asset = self
            .asset_by_id(id)
            .ok_or(AssetLibraryError::AssetNotFound)?;
        Ok(asset_file_availability(&self.asset_url(asset)))
    }

    pub fn readable_asset_url(&self, asset: &CaptureAsset) -> Result<PathBuf> {
        self.validate_storage_layout()?;
        let path = self.asset_url(asset);
        match asset_file_availability(&path) {
            AssetAvailability::Ready => Ok(path),
            AssetAvailability::Missing => Err(AssetLibraryError::AssetFileMissing),
            AssetAvailability::Unreadable => Err(AssetLibraryError::Io(std::io::Error::other(
                "asset is not a readable regular file",
            ))),
        }
    }

    pub fn restore_missing_asset(
        &mut self,
        id: &uuid::Uuid,
        source: &Path,
        proof: &ReplacementFileProof,
    ) -> Result<CaptureAsset> {
        let asset = self
            .asset_by_id(id)
            .cloned()
            .ok_or(AssetLibraryError::AssetNotFound)?;
        if self.asset_availability(id)? != AssetAvailability::Missing {
            return Err(AssetLibraryError::AssetFileStillPresent);
        }
        if proof.kind != asset.kind || proof.extension != replacement_file_extension(&asset)? {
            return Err(AssetLibraryError::InvalidReplacementFile);
        }
        let destination = self.asset_url(&asset);
        atomic_copy_missing(source, &destination, Some(proof))?;
        if asset.kind == CaptureKind::Image {
            if let Err(error) = self.update(id, invalidate_image_ocr) {
                let _ = std::fs::remove_file(&destination);
                return Err(error);
            }
        }
        Ok(self.asset_by_id(id).expect("restored asset remains present").clone())
    }

    pub fn remove_missing_asset(&mut self, id: &uuid::Uuid) -> Result<()> {
        if self.asset_availability(id)? != AssetAvailability::Missing {
            return Err(AssetLibraryError::AssetFileStillPresent);
        }
        self.permanently_delete(id)
    }

    /// Mirrors `AssetLibrary.allAssets(includeTrashed:)`.
    pub fn all_assets(&self, include_trashed: bool) -> Vec<CaptureAsset> {
        let mut assets: Vec<CaptureAsset> = self
            .index
            .iter()
            .filter(|asset| {
                if include_trashed {
                    // Trash view: only deleted captures.
                    asset.trashed_at.is_some()
                } else {
                    // Library view: only active captures.
                    asset.trashed_at.is_none()
                }
            })
            .cloned()
            .collect();
        // createdAt descending.
        assets.sort_by(|a, b| b.created_at.total_cmp(&a.created_at));
        assets
    }

    /// Mirrors `AssetLibrary.search(_:includeTrashed:)`.
    pub fn search(&self, query: &str, include_trashed: bool) -> Vec<CaptureAsset> {
        let normalized = query.trim().to_lowercase();
        let mut assets: Vec<_> = self
            .index
            .iter()
            .filter(|asset| {
                asset.trashed_at.is_some() == include_trashed
                    && (normalized.is_empty() || asset.searchable_text().contains(&normalized))
            })
            .cloned()
            .collect();
        assets.sort_by(|a, b| b.created_at.total_cmp(&a.created_at));
        assets
    }

    pub fn asset_by_id(&self, id: &uuid::Uuid) -> Option<&CaptureAsset> {
        self.index.iter().find(|asset| &asset.id == id)
    }

    /// Mirrors `AssetLibrary.importData(...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn import_data(
        &mut self,
        data: &[u8],
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
        created_at: Option<f64>,
    ) -> Result<CaptureAsset> {
        self.import_data_inner(
            data,
            kind,
            file_extension,
            pixel_width,
            pixel_height,
            duration,
            source_application,
            created_at,
            None,
            None,
            None,
        )
    }

    /// One index commit owns both text and source; failure removes the new PNG.
    pub fn import_ocr(
        &mut self,
        png: &[u8],
        width: i64,
        height: i64,
        text: String,
        source_application: Option<String>,
    ) -> Result<CaptureAsset> {
        validate_history_text(&text)?;
        self.import_data_inner(
            png,
            CaptureKind::Image,
            "png",
            width,
            height,
            None,
            source_application,
            None,
            None,
            Some(text),
            None,
        )
    }

    /// Store a QR crop and searchable payload in one atomic index commit.
    /// Matching active records are reused rather than duplicated.
    pub fn import_qr(
        &mut self,
        png: &[u8],
        width: i64,
        height: i64,
        text: String,
    ) -> Result<CaptureAsset> {
        if text.is_empty() || text.len() > 16 * 1024 {
            return Err(AssetLibraryError::InvalidOcrText);
        }
        if let Some(existing) = self.index.iter().find(|a| {
            a.trashed_at.is_none() && a.qr_text.as_deref() == Some(&text)
        }).cloned() {
            self.set_favorite(true, &existing.id)?;
            return Ok(self.asset_by_id(&existing.id).unwrap().clone());
        }
        self.import_data_inner(
            png, CaptureKind::Image, "png", width, height,
            None, None, None, None, None, Some(text),
        )
    }

    pub(crate) fn ocr_history_record(
        &self,
        id: &uuid::Uuid,
        revision: Option<uuid::Uuid>,
    ) -> Result<&CaptureAsset> {
        let asset = self.asset_by_id(id).ok_or(AssetLibraryError::AssetNotFound)?;
        if asset.kind != CaptureKind::Image || asset.trashed_at.is_some() || asset.ocr_text.is_none() {
            return Err(AssetLibraryError::UnsupportedOcrRecord);
        }
        if asset.ocr_revision != revision {
            return Err(AssetLibraryError::OcrTextChanged);
        }
        Ok(asset)
    }

    /// The first correction saves the machine result, which remains available
    /// for restore until a fresh recognition is explicitly accepted.
    pub fn update_ocr_text(
        &mut self,
        id: &uuid::Uuid,
        expected_text: &str,
        expected_revision: Option<uuid::Uuid>,
        replacement: Option<String>,
    ) -> Result<CaptureAsset> {
        let current = self.ocr_history_record(id, expected_revision)?;
        if current.ocr_text.as_deref() != Some(expected_text) {
            return Err(AssetLibraryError::OcrTextChanged);
        }
        let (next_text, original) = match replacement {
            Some(text) => {
                validate_history_text(&text)?;
                (text, current.ocr_original_text.clone().or_else(|| current.ocr_text.clone()))
            }
            None => (current.ocr_original_text.clone().ok_or(AssetLibraryError::UnsupportedOcrRecord)?, None),
        };
        self.commit_ocr_text(id, next_text, original)
    }

    pub(crate) fn replace_ocr_recognition(
        &mut self,
        id: &uuid::Uuid,
        expected_revision: Option<uuid::Uuid>,
        replace_correction: bool,
        text: String,
    ) -> Result<Option<CaptureAsset>> {
        let current = self.ocr_history_record(id, expected_revision)?;
        if text.trim().is_empty() {
            return Ok(None);
        }
        if current.ocr_original_text.is_some() && !replace_correction {
            return Err(AssetLibraryError::OcrCorrectionNeedsConfirmation);
        }
        validate_history_text(&text)?;
        self.commit_ocr_text(id, text, None).map(Some)
    }

    fn commit_ocr_text(
        &mut self,
        id: &uuid::Uuid,
        text: String,
        original: Option<String>,
    ) -> Result<CaptureAsset> {
        self.update(id, |asset| {
            asset.ocr_text = Some(text);
            asset.ocr_original_text = original;
            asset.ocr_revision = Some(uuid::Uuid::new_v4());
        })?;
        Ok(self.asset_by_id(id).expect("updated OCR asset remains present").clone())
    }

    pub(crate) fn index_screenshot_text(
        &mut self,
        id: &uuid::Uuid,
        expected_revision: Option<uuid::Uuid>,
        mut text: String,
    ) -> Result<bool> {
        let Some(asset) = self.asset_by_id(id) else {
            return Ok(false);
        };
        if asset.kind != CaptureKind::Image
            || asset.trashed_at.is_some()
            || asset.ocr_text.is_some()
            || asset.qr_text.is_some()
            || asset.ocr_revision != expected_revision
            || asset.indexed_ocr_text.is_some()
            || text.trim().is_empty()
        {
            return Ok(false);
        }
        let mut limit = text.len().min(MAX_INDEXED_OCR_TEXT_BYTES);
        while !text.is_char_boundary(limit) {
            limit -= 1;
        }
        text.truncate(limit);
        self.update(id, |asset| asset.indexed_ocr_text = Some(text))?;
        Ok(true)
    }

    /// Imports a flattened image together with its immutable clean source and
    /// frontend-owned annotation document. The Swift-compatible index remains
    /// unchanged; the project lives entirely under `Annotations/`.
    #[allow(clippy::too_many_arguments)]
    pub fn import_data_with_annotation_project(
        &mut self,
        rendered_data: &[u8],
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
        created_at: Option<f64>,
        clean_source: &[u8],
        document: &serde_json::Value,
    ) -> Result<CaptureAsset> {
        self.import_data_inner(
            rendered_data,
            kind,
            file_extension,
            pixel_width,
            pixel_height,
            duration,
            source_application,
            created_at,
            Some((clean_source, document)),
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn import_data_inner(
        &mut self,
        data: &[u8],
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
        created_at: Option<f64>,
        annotation_project: Option<(&[u8], &serde_json::Value)>,
        ocr_text: Option<String>,
        qr_text: Option<String>,
    ) -> Result<CaptureAsset> {
        self.validate_storage_layout()?;
        if annotation_project.is_some() && kind != CaptureKind::Image {
            return Err(AssetLibraryError::UnsupportedAnnotationAsset);
        }
        let safe_extension = Self::validated_extension(file_extension)?;
        let persisted_created_at = Self::normalized_date(created_at.unwrap_or_else(now_ms));
        let mut asset = Self::make_asset(
            kind,
            &safe_extension,
            pixel_width,
            pixel_height,
            duration,
            source_application,
            persisted_created_at,
        );
        asset.ocr_text = ocr_text;
        asset.is_favorite = qr_text.is_some();
        asset.qr_text = qr_text;
        let file_url = self.asset_url(&asset);
        atomic_write(&file_url, data)?;

        if let Some((clean_source, document)) = annotation_project {
            if let Err(error) =
                self.write_new_annotation_project_files(&asset, clean_source, data, document)
            {
                let _ = std::fs::remove_file(&file_url);
                return Err(error);
            }
        }

        self.index.push(asset.clone());
        if let Err(error) = self.persist() {
            self.index.retain(|entry| entry.id != asset.id);
            let _ = self.cleanup_asset_files(&asset);
            return Err(error);
        }
        Ok(asset)
    }

    /// Mirrors `AssetLibrary.importFile(at:...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn import_file(
        &mut self,
        source_url: &Path,
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
    ) -> Result<CaptureAsset> {
        self.import_file_with_title(source_url, kind, file_extension, pixel_width, pixel_height,
            duration, source_application, None)
    }

    /// Publish the imported file and its display name in the same index write.
    #[allow(clippy::too_many_arguments)]
    pub fn import_file_with_title(
        &mut self,
        source_url: &Path,
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
        title: Option<String>,
    ) -> Result<CaptureAsset> {
        let safe_extension = Self::validated_extension(file_extension)?;
        let mut asset = Self::make_asset_with_id(
            uuid::Uuid::new_v4(),
            kind,
            &safe_extension,
            pixel_width,
            pixel_height,
            duration,
            source_application,
            Self::normalized_date(now_ms()),
        );
        asset.title = title;
        self.import_prepared_file(source_url, asset)
    }

    /// Imports a finalized recording with a stable id. Repeating the same
    /// operation after a crash returns the already-indexed asset instead of
    /// creating a duplicate.
    #[allow(clippy::too_many_arguments)]
    pub fn import_file_with_stable_id(
        &mut self,
        source_url: &Path,
        id: uuid::Uuid,
        created_at: f64,
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
    ) -> Result<CaptureAsset> {
        if id.is_nil() || !created_at.is_finite() {
            return Err(AssetLibraryError::InvalidFilename);
        }
        let safe_extension = Self::validated_extension(file_extension)?;
        let asset = match self.asset_by_id(&id).cloned() {
            Some(existing)
                if existing.kind == kind
                    && Path::new(&existing.filename)
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| {
                            extension.eq_ignore_ascii_case(&safe_extension)
                        }) =>
            {
                // Existing Swift and early Rust indexes keep their original
                // timestamp-based names. Stable retries reuse that name.
                existing
            }
            Some(_) => return Err(AssetLibraryError::DuplicateIndexEntry),
            None => Self::make_stable_asset_with_id(
                id,
                kind,
                &safe_extension,
                pixel_width,
                pixel_height,
                duration,
                source_application,
                Self::normalized_date(created_at),
            ),
        };
        self.import_prepared_file(source_url, asset)
    }

    fn import_prepared_file(
        &mut self,
        source_url: &Path,
        asset: CaptureAsset,
    ) -> Result<CaptureAsset> {
        self.validate_storage_layout()?;
        ensure_regular_file(source_url)?;
        if let Some(existing) = self.asset_by_id(&asset.id).cloned() {
            if existing.kind != asset.kind || existing.filename != asset.filename {
                return Err(AssetLibraryError::DuplicateIndexEntry);
            }
            match self.asset_availability(&existing.id)? {
                AssetAvailability::Ready => {
                    if !files_equal(source_url, &self.asset_url(&existing))? {
                        return Err(AssetLibraryError::AssetFileStillPresent);
                    }
                    return Ok(existing);
                }
                AssetAvailability::Missing => {
                    atomic_copy_missing(source_url, &self.asset_url(&existing), None)?;
                    return Ok(existing);
                }
                AssetAvailability::Unreadable => {
                    return Err(AssetLibraryError::Io(std::io::Error::other(
                        "the existing asset file is unreadable",
                    )))
                }
            }
        }
        if self
            .index
            .iter()
            .any(|entry| entry.filename.eq_ignore_ascii_case(&asset.filename))
        {
            return Err(AssetLibraryError::DuplicateIndexEntry);
        }

        let file_url = self.asset_url(&asset);
        let created_file = match std::fs::symlink_metadata(&file_url) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink()
                    || !metadata.is_file()
                    || !files_equal(source_url, &file_url)?
                {
                    return Err(AssetLibraryError::AssetFileStillPresent);
                }
                false
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                copy_new_file(source_url, &file_url)?;
                true
            }
            Err(error) => return Err(AssetLibraryError::Io(error)),
        };

        self.index.push(asset.clone());
        if let Err(error) = self.persist() {
            self.index.retain(|entry| entry.id != asset.id);
            if created_file {
                let _ = std::fs::remove_file(&file_url);
                let _ = sync_directory(&self.assets_url);
            }
            return Err(error);
        }
        Ok(asset)
    }

    #[cfg(test)]
    fn replace_data(&mut self, data: &[u8], id: &uuid::Uuid) -> Result<CaptureAsset> {
        let asset = self
            .index
            .iter()
            .find(|asset| &asset.id == id)
            .ok_or(AssetLibraryError::AssetNotFound)?
            .clone();
        atomic_write(&self.asset_url(&asset), data)?;
        Ok(asset)
    }

    #[cfg(test)]
    fn save_annotation_project(
        &self,
        id: &uuid::Uuid,
        rendered: &[u8],
        document: &serde_json::Value,
    ) -> Result<CaptureAsset> {
        let asset = self.annotation_asset(id)?;
        let asset_url = self.readable_asset_url(&asset)?;
        let previous_rendered = std::fs::read(&asset_url)?;
        let existing = self.read_existing_annotation_project(&asset, &previous_rendered)?;

        match existing {
            Some(existing) => {
                let (document_url, _) = self.annotation_project_urls(&asset);
                let previous_encoded = std::fs::read(&document_url)?;
                let next = StoredAnnotationProject {
                    project_version: ANNOTATION_PROJECT_VERSION,
                    source_sha256: existing.source_sha256,
                    rendered_sha256: sha256_hex(rendered),
                    document: document.clone(),
                };
                let encoded = encode_annotation_project(&next)?;
                atomic_write(&document_url, &encoded)?;
                if let Err(error) = atomic_write(&asset_url, rendered) {
                    best_effort_restore(&document_url, Some(&previous_encoded));
                    best_effort_restore(&asset_url, Some(&previous_rendered));
                    return Err(error);
                }
            }
            None => {
                self.write_new_annotation_project_files(
                    &asset,
                    &previous_rendered,
                    rendered,
                    document,
                )?;
                if let Err(error) = atomic_write(&asset_url, rendered) {
                    let _ = self.cleanup_annotation_project_files(&asset);
                    best_effort_restore(&asset_url, Some(&previous_rendered));
                    return Err(error);
                }
            }
        }

        Ok(asset)
    }

    #[cfg(test)]
    fn load_annotation_project(&self, id: &uuid::Uuid) -> Result<Option<LoadedAnnotationProject>> {
        let asset = self.annotation_asset(id)?;
        let rendered = std::fs::read(self.readable_asset_url(&asset)?)?;
        let (document_url, source_url) = self.annotation_project_urls(&asset);
        Ok(self
            .read_existing_annotation_project(&asset, &rendered)?
            .map(|stored| LoadedAnnotationProject {
                document: stored.document,
                document_url,
                source_url,
            }))
    }

    /// Loads the exact content-addressed baseline used by the screenshot
    /// editor. Invalid projects fail open only to the current flattened image;
    /// their untrusted documents and sources are never applied.
    pub fn load_editor_snapshot(&self, id: &uuid::Uuid) -> Result<LoadedEditorSnapshot> {
        // OCR records retain their screenshot for read-only viewing and QR
        // recognition. They never gain an editable annotation project.
        if let Some(asset) = self.asset_by_id(id).filter(|asset| {
            asset.kind == CaptureKind::Image && asset.ocr_text.is_some()
        }) {
            let source = std::fs::read(self.readable_asset_url(asset)?)?;
            return Ok(LoadedEditorSnapshot {
                revision_sha256: editor_revision_sha256(
                    EditorAnnotationState::None,
                    (asset.pixel_width, asset.pixel_height),
                    &source,
                    None,
                    None,
                ),
                state: EditorAnnotationState::None,
                document: None,
                source,
            });
        }
        let EditorSnapshotFiles {
            rendered,
            source,
            revision_sha256,
            state,
            valid_project,
            ..
        } = self.read_editor_snapshot_files(id)?;
        let document = valid_project.map(|project| project.document);
        let source = match state {
            EditorAnnotationState::Valid => {
                source.ok_or(AssetLibraryError::IncompleteAnnotationProject)?
            }
            EditorAnnotationState::None | EditorAnnotationState::Invalid => rendered,
        };
        Ok(LoadedEditorSnapshot {
            revision_sha256,
            state,
            document,
            source,
        })
    }

    /// Copy retries must use the committed, flattened image, never the editable
    /// source. Read and validate one snapshot to avoid re-opening a changed path.
    pub(crate) fn editor_rendered_at_revision(
        &self,
        id: &uuid::Uuid,
        expected_revision: &str,
    ) -> Result<Vec<u8>> {
        let snapshot = self.read_editor_snapshot_files(id)?;
        if snapshot.asset.trashed_at.is_some() {
            return Err(AssetLibraryError::AnnotationAssetTrashed);
        }
        if snapshot.revision_sha256 != expected_revision {
            return Err(AssetLibraryError::AnnotationRevisionMismatch);
        }
        Ok(snapshot.rendered)
    }

    /// Compare-and-save for editor output. `Some(document)` persists an
    /// editable project; `None` updates the flattened image and removes project
    /// files. The expected revision must be the one returned at editor open.
    pub fn save_editor_snapshot(
        &mut self,
        id: &uuid::Uuid,
        expected_revision_sha256: &str,
        rendered: &[u8],
        document: Option<&serde_json::Value>,
    ) -> Result<CaptureAsset> {
        self.save_editor_snapshot_inner(
            id,
            expected_revision_sha256,
            rendered,
            document,
            None,
            None,
        )
    }

    /// Replaces the editor's clean source and rendered image after a crop,
    /// then commits the new pixel dimensions to the library index.
    pub fn save_editor_cropped_snapshot(
        &mut self,
        id: &uuid::Uuid,
        expected_revision_sha256: &str,
        rendered: &[u8],
        replacement_source: &[u8],
        output_size: (i64, i64),
        document: Option<&serde_json::Value>,
    ) -> Result<CaptureAsset> {
        self.save_editor_snapshot_inner(
            id,
            expected_revision_sha256,
            rendered,
            document,
            Some(replacement_source),
            Some(output_size),
        )
    }

    fn save_editor_snapshot_inner(
        &mut self,
        id: &uuid::Uuid,
        expected_revision_sha256: &str,
        rendered: &[u8],
        document: Option<&serde_json::Value>,
        replacement_source: Option<&[u8]>,
        output_size: Option<(i64, i64)>,
    ) -> Result<CaptureAsset> {
        let snapshot = self.read_editor_snapshot_files(id)?;
        if snapshot.asset.trashed_at.is_some() {
            return Err(AssetLibraryError::AnnotationAssetTrashed);
        }
        if !is_sha256_hex(expected_revision_sha256)
            || snapshot.revision_sha256 != expected_revision_sha256
        {
            return Err(AssetLibraryError::AnnotationRevisionMismatch);
        }
        if output_size.is_some_and(|(width, height)| width <= 0 || height <= 0) {
            return Err(AssetLibraryError::InvalidImageDimensions);
        }
        match document {
            Some(document) => self.write_editor_project_snapshot(
                &snapshot,
                rendered,
                document,
                replacement_source,
            )?,
            None => self.write_editor_flat_snapshot(&snapshot, rendered)?,
        }

        let pixels_changed = snapshot.rendered != rendered;
        if !pixels_changed && output_size.is_none() {
            return Ok(snapshot.asset);
        }
        if let Err(error) = self.update(id, |asset| {
            if let Some((width, height)) = output_size {
                asset.pixel_width = width;
                asset.pixel_height = height;
            }
            if pixels_changed || output_size.is_some() {
                invalidate_image_ocr(asset);
            }
        }) {
            restore_editor_snapshot(&snapshot, &self.asset_url(&snapshot.asset));
            return Err(error);
        }
        Ok(self.asset_by_id(id).expect("saved image remains present").clone())
    }

    #[cfg(test)]
    fn clear_annotation_project(&self, id: &uuid::Uuid) -> Result<()> {
        let asset = self.annotation_asset(id)?;
        let failed_files = self.cleanup_annotation_project_files(&asset);
        if failed_files > 0 {
            return Err(AssetLibraryError::CleanupFailed { failed_files });
        }
        Ok(())
    }

    pub fn set_favorite(&mut self, favorite: bool, id: &uuid::Uuid) -> Result<()> {
        self.update(id, |asset| asset.is_favorite = favorite)
    }

    /// Publish a new file path before changing the index, so a failed index
    /// write or interrupted operation cannot lose the previously indexed file.
    /// Sidecars and thumbnails are keyed by the unchanged asset ID.
    pub fn rename_file(&mut self, title: Option<String>, id: &uuid::Uuid) -> Result<()> {
        self.validate_storage_layout()?;
        let position = self.index.iter().position(|asset| &asset.id == id)
            .ok_or(AssetLibraryError::AssetNotFound)?;
        let previous = self.index[position].clone();
        let filename = renamed_asset_filename(&previous, title.as_deref())?;
        let mut next_index = self.index.clone();
        next_index[position].title = title;
        next_index[position].filename = filename.clone();
        if filename == previous.filename {
            self.persist_index(&next_index)?;
            self.index = next_index;
            return Ok(());
        }
        let original = self.readable_asset_url(&previous)?;
        // Check both managed and unindexed files, case-insensitively on every
        // platform, so the renamed library remains portable to Windows/macOS.
        if self.index.iter().any(|asset| asset.id != *id && asset.filename.to_lowercase() == filename.to_lowercase()) {
            return Err(AssetLibraryError::FilenameInUse);
        }
        for entry in std::fs::read_dir(&self.assets_url)? {
            let name = entry?.file_name();
            if name != std::ffi::OsStr::new(&previous.filename)
                && name.to_string_lossy().to_lowercase() == filename.to_lowercase() {
                return Err(AssetLibraryError::FilenameInUse);
            }
        }
        let destination = self.assets_url.join(&filename);
        let case_only_alias = previous.filename.to_lowercase() == filename.to_lowercase()
            && std::fs::symlink_metadata(&destination).is_ok();
        if case_only_alias {
            // On a case-insensitive volume both paths still resolve to the
            // original file throughout this case-only spelling adjustment.
            std::fs::rename(&original, &destination)?;
            if let Err(error) = self.persist_index(&next_index) {
                if let Err(rollback) = std::fs::rename(&destination, &original) {
                    log::warn!("Could not restore file-name casing after a failed index write: {rollback}");
                }
                return Err(error);
            }
            self.index = next_index;
            return Ok(());
        }
        publish_renamed_file(&original, &destination)?;
        if let Err(error) = self.persist_index(&next_index) {
            if let Err(cleanup) = std::fs::remove_file(&destination) {
                log::warn!("Could not remove an uncommitted renamed file: {cleanup}");
            }
            return Err(error);
        }
        self.index = next_index;
        if std::fs::remove_file(&original).is_err() {
            return Err(AssetLibraryError::CleanupFailed { failed_files: 1 });
        }
        sync_directory(&self.assets_url).map_err(|_| AssetLibraryError::CommittedRenameSyncFailed)?;
        Ok(())
    }

    pub fn edit_asset_tag(&mut self, id: &uuid::Uuid, edit: AssetTagEdit) -> Result<Vec<String>> {
        let mut tags = self
            .asset_by_id(id)
            .ok_or(AssetLibraryError::AssetNotFound)?
            .tags
            .clone();
        match edit {
            AssetTagEdit::Add { tag } => tags.push(tag),
            AssetTagEdit::Remove { tag } => tags.retain(|current| current != &tag),
            AssetTagEdit::Rename { from, to } => {
                let to = to.trim();
                if to.is_empty() {
                    return Err(AssetLibraryError::InvalidTagName);
                }
                let position = tags
                    .iter()
                    .position(|tag| tag == &from)
                    .ok_or(AssetLibraryError::TagChanged)?;
                if tags
                    .iter()
                    .enumerate()
                    .any(|(index, tag)| index != position && tag.trim().eq_ignore_ascii_case(to))
                {
                    return Err(AssetLibraryError::TagAlreadyExists);
                }
                tags[position] = to.to_owned();
            }
        }
        self.set_tags(tags, id)
    }

    fn set_tags(&mut self, tags: Vec<String>, id: &uuid::Uuid) -> Result<Vec<String>> {
        let mut deduped: Vec<String> = Vec::new();
        for tag in tags {
            let trimmed = tag.trim();
            if !trimmed.is_empty() && !deduped.iter().any(|t| t.eq_ignore_ascii_case(trimmed)) {
                deduped.push(trimmed.to_owned());
            }
        }
        let current = self
            .asset_by_id(id)
            .ok_or(AssetLibraryError::AssetNotFound)?;
        if current.tags != deduped {
            self.update(id, |asset| asset.tags.clone_from(&deduped))?;
        }
        Ok(deduped)
    }

    pub fn edit_asset_tags(
        &mut self,
        ids: &[uuid::Uuid],
        tag: &str,
        action: AssetTagAction,
        showing_trash: bool,
    ) -> Result<Vec<(uuid::Uuid, Vec<String>)>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(AssetLibraryError::InvalidTagName);
        }
        let in_scope = |asset: &CaptureAsset| {
            asset.trashed_at.is_some() == showing_trash
                && (showing_trash || (asset.ocr_text.is_none() && asset.qr_text.is_none()))
        };
        let matches = |existing: &str| existing.trim().eq_ignore_ascii_case(tag);
        let spelling = match action {
            AssetTagAction::AddExisting => self
                .index
                .iter()
                .filter(|asset| in_scope(asset))
                .flat_map(|asset| &asset.tags)
                .find(|existing| matches(existing))
                .ok_or(AssetLibraryError::TagNotFound)?
                .trim()
                .to_owned(),
            _ => tag.to_owned(),
        };

        let mut updated = Vec::new();
        self.batch_update(ids, |asset| {
            if !in_scope(asset) {
                return Err(AssetLibraryError::AssetNotFound);
            }
            match action {
                AssetTagAction::Add | AssetTagAction::AddExisting => {
                    if !asset.tags.iter().any(|existing| matches(existing)) {
                        asset.tags.push(spelling.clone());
                    }
                }
                AssetTagAction::Remove => asset.tags.retain(|existing| !matches(existing)),
            }
            updated.push((asset.id, asset.tags.clone()));
            Ok(())
        })?;
        Ok(updated)
    }

    pub fn move_to_trash(&mut self, id: &uuid::Uuid) -> Result<()> {
        let trashed_at = now_ms();
        self.update(id, |asset| mark_trashed(asset, trashed_at))
    }

    pub fn restore(&mut self, id: &uuid::Uuid) -> Result<()> {
        self.update(id, |asset| asset.trashed_at = None)
    }

    pub fn batch_set_favorite(&mut self, favorite: bool, ids: &[uuid::Uuid]) -> Result<()> {
        self.batch_update(ids, |asset| {
            asset.is_favorite = favorite;
            Ok(())
        })
    }

    pub fn batch_move_to_trash(&mut self, ids: &[uuid::Uuid]) -> Result<()> {
        let trashed_at = now_ms();
        self.batch_update(ids, |asset| {
            mark_trashed(asset, trashed_at);
            Ok(())
        })
    }

    pub fn batch_restore(&mut self, ids: &[uuid::Uuid]) -> Result<()> {
        self.batch_update(ids, |asset| {
            asset.trashed_at = None;
            Ok(())
        })
    }

    /// Atomically removes every requested asset from the persisted index, then
    /// cleans up its files. A cleanup error is reported only after the index is
    /// committed; callers must treat `CleanupFailed` as a committed mutation.
    pub fn batch_permanently_delete(&mut self, ids: &[uuid::Uuid]) -> Result<()> {
        let requested = self.validated_batch_ids(ids)?;
        if requested.is_empty() {
            return Ok(());
        }

        let mut removed = Vec::with_capacity(requested.len());
        let mut next_index = Vec::with_capacity(self.index.len().saturating_sub(requested.len()));
        for asset in &self.index {
            if requested.contains(&asset.id) {
                removed.push(asset.clone());
            } else {
                next_index.push(asset.clone());
            }
        }

        self.persist_index(&next_index)?;
        self.index = next_index;

        let failed_files = removed
            .iter()
            .map(|asset| self.cleanup_asset_files(asset))
            .sum();
        if failed_files > 0 {
            return Err(AssetLibraryError::CleanupFailed { failed_files });
        }
        Ok(())
    }

    pub fn permanently_delete(&mut self, id: &uuid::Uuid) -> Result<()> {
        let position = self
            .index
            .iter()
            .position(|asset| &asset.id == id)
            .ok_or(AssetLibraryError::AssetNotFound)?;
        let asset = self.index[position].clone();
        let mut next_index = self.index.clone();
        next_index.remove(position);
        self.persist_index(&next_index)?;
        self.index = next_index;
        let failed_files = self.cleanup_asset_files(&asset);
        if failed_files > 0 {
            return Err(AssetLibraryError::CleanupFailed { failed_files });
        }
        Ok(())
    }

    pub fn empty_trash(&mut self) -> Result<()> {
        let trashed: Vec<CaptureAsset> = self
            .index
            .iter()
            .filter(|asset| asset.trashed_at.is_some())
            .cloned()
            .collect();
        if trashed.is_empty() {
            return Ok(());
        }
        let next_index = self
            .index
            .iter()
            .filter(|asset| asset.trashed_at.is_none())
            .cloned()
            .collect::<Vec<_>>();
        self.persist_index(&next_index)?;
        self.index = next_index;
        let failed_files = trashed
            .iter()
            .map(|asset| self.cleanup_asset_files(asset))
            .sum();
        if failed_files > 0 {
            return Err(AssetLibraryError::CleanupFailed { failed_files });
        }
        Ok(())
    }

    fn update(&mut self, id: &uuid::Uuid, mutation: impl FnOnce(&mut CaptureAsset)) -> Result<()> {
        let position = self
            .index
            .iter()
            .position(|asset| &asset.id == id)
            .ok_or(AssetLibraryError::AssetNotFound)?;
        let previous = self.index[position].clone();
        mutation(&mut self.index[position]);
        if let Err(error) = self.persist() {
            self.index[position] = previous;
            return Err(error);
        }
        Ok(())
    }

    fn batch_update(
        &mut self,
        ids: &[uuid::Uuid],
        mut mutation: impl FnMut(&mut CaptureAsset) -> Result<()>,
    ) -> Result<()> {
        let requested = self.validated_batch_ids(ids)?;
        if requested.is_empty() {
            return Ok(());
        }

        let mut next_index = self.index.clone();
        for asset in &mut next_index {
            if requested.contains(&asset.id) {
                mutation(asset)?;
            }
        }
        if next_index == self.index {
            return Ok(());
        }
        self.persist_index(&next_index)?;
        self.index = next_index;
        Ok(())
    }

    fn validated_batch_ids(&self, ids: &[uuid::Uuid]) -> Result<HashSet<uuid::Uuid>> {
        let requested = ids.iter().copied().collect::<HashSet<_>>();
        // The index has unique IDs. Count matches in one pass rather than
        // scanning the whole library once for every selected asset.
        let found = self
            .index
            .iter()
            .filter(|asset| requested.contains(&asset.id))
            .take(requested.len())
            .count();
        if found != requested.len() {
            return Err(AssetLibraryError::AssetNotFound);
        }
        Ok(requested)
    }

    fn annotation_asset(&self, id: &uuid::Uuid) -> Result<CaptureAsset> {
        let asset = self
            .asset_by_id(id)
            .cloned()
            .ok_or(AssetLibraryError::AssetNotFound)?;
        if asset.kind != CaptureKind::Image || asset.ocr_text.is_some() {
            return Err(AssetLibraryError::UnsupportedAnnotationAsset);
        }
        Ok(asset)
    }

    fn annotation_project_urls(&self, asset: &CaptureAsset) -> (PathBuf, PathBuf) {
        let id = asset.id.to_string().to_lowercase();
        (
            self.annotations_url.join(format!("{id}.json")),
            self.annotations_url.join(format!("{id}.source.png")),
        )
    }

    #[cfg(test)]
    fn read_existing_annotation_project(
        &self,
        asset: &CaptureAsset,
        rendered: &[u8],
    ) -> Result<Option<StoredAnnotationProject>> {
        let (document_url, source_url) = self.annotation_project_urls(asset);
        let encoded = read_optional_file(&document_url)?;
        let source = read_optional_file(&source_url)?;
        validate_annotation_project_snapshot(encoded.as_deref(), source.as_deref(), rendered, None)
    }

    fn read_editor_snapshot_files(&self, id: &uuid::Uuid) -> Result<EditorSnapshotFiles> {
        let asset = self.annotation_asset(id)?;
        let rendered = std::fs::read(self.readable_asset_url(&asset)?)?;
        let (document_url, source_url) = self.annotation_project_urls(&asset);
        let encoded = read_optional_file(&document_url)?;
        let source = read_optional_file(&source_url)?;
        let validation = validate_annotation_project_snapshot(
            encoded.as_deref(),
            source.as_deref(),
            &rendered,
            Some((asset.pixel_width, asset.pixel_height)),
        );
        let (state, valid_project) = match validation {
            Ok(Some(stored)) => (EditorAnnotationState::Valid, Some(stored)),
            Ok(None) => (EditorAnnotationState::None, None),
            Err(
                AssetLibraryError::IncompleteAnnotationProject
                | AssetLibraryError::CorruptAnnotationProject(_)
                | AssetLibraryError::StaleAnnotationProject,
            ) => (EditorAnnotationState::Invalid, None),
            Err(error) => return Err(error),
        };
        let revision_sha256 = editor_revision_sha256(
            state,
            (asset.pixel_width, asset.pixel_height),
            &rendered,
            encoded.as_deref(),
            source.as_deref(),
        );
        Ok(EditorSnapshotFiles {
            asset,
            rendered,
            encoded,
            source,
            document_url,
            source_url,
            revision_sha256,
            state,
            valid_project,
        })
    }

    fn write_editor_project_snapshot(
        &self,
        snapshot: &EditorSnapshotFiles,
        rendered: &[u8],
        document: &serde_json::Value,
        replacement_source: Option<&[u8]>,
    ) -> Result<()> {
        let clean_source = match replacement_source {
            Some(source) => source,
            None => match snapshot.state {
                EditorAnnotationState::Valid => snapshot
                    .source
                    .as_deref()
                    .ok_or(AssetLibraryError::IncompleteAnnotationProject)?,
                EditorAnnotationState::None | EditorAnnotationState::Invalid => &snapshot.rendered,
            },
        };
        let stored = StoredAnnotationProject {
            project_version: ANNOTATION_PROJECT_VERSION,
            source_sha256: sha256_hex(clean_source),
            rendered_sha256: sha256_hex(rendered),
            document: document.clone(),
        };
        let encoded = encode_annotation_project(&stored)?;
        let asset_url = self.asset_url(&snapshot.asset);
        let writes = match (replacement_source.is_some(), snapshot.state) {
            (true, _) => vec![
                (snapshot.source_url.as_path(), clean_source),
                (snapshot.document_url.as_path(), encoded.as_slice()),
                (asset_url.as_path(), rendered),
            ],
            (false, EditorAnnotationState::Valid) => vec![
                (snapshot.document_url.as_path(), encoded.as_slice()),
                (asset_url.as_path(), rendered),
            ],
            (false, EditorAnnotationState::None | EditorAnnotationState::Invalid) => vec![
                (snapshot.source_url.as_path(), clean_source),
                (snapshot.document_url.as_path(), encoded.as_slice()),
                (asset_url.as_path(), rendered),
            ],
        };
        for (index, (path, bytes)) in writes.into_iter().enumerate() {
            if let Err(error) = self.write_annotation_replacement(index + 1, path, bytes) {
                restore_editor_snapshot(snapshot, &asset_url);
                return Err(error);
            }
        }
        Ok(())
    }

    fn write_editor_flat_snapshot(
        &self,
        snapshot: &EditorSnapshotFiles,
        rendered: &[u8],
    ) -> Result<()> {
        let asset_url = self.asset_url(&snapshot.asset);
        if let Err(error) = self.write_annotation_replacement(1, &asset_url, rendered) {
            restore_editor_snapshot(snapshot, &asset_url);
            return Err(error);
        }
        for path in [&snapshot.document_url, &snapshot.source_url] {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    restore_editor_snapshot(snapshot, &asset_url);
                    return Err(AssetLibraryError::Io(error));
                }
            }
        }
        Ok(())
    }

    fn write_annotation_replacement(
        &self,
        write_index: usize,
        path: &Path,
        data: &[u8],
    ) -> Result<()> {
        #[cfg(test)]
        if self.annotation_replace_fail_at_write.get() == Some(write_index) {
            return Err(AssetLibraryError::Io(std::io::Error::other(
                "injected annotation replacement failure",
            )));
        }
        #[cfg(not(test))]
        let _ = write_index;
        atomic_write(path, data)
    }

    fn write_new_annotation_project_files(
        &self,
        asset: &CaptureAsset,
        clean_source: &[u8],
        rendered: &[u8],
        document: &serde_json::Value,
    ) -> Result<()> {
        let (document_url, source_url) = self.annotation_project_urls(asset);
        if document_url.exists() || source_url.exists() {
            return Err(AssetLibraryError::AnnotationProjectAlreadyExists);
        }

        atomic_write(&source_url, clean_source)?;
        let stored = StoredAnnotationProject {
            project_version: ANNOTATION_PROJECT_VERSION,
            source_sha256: sha256_hex(clean_source),
            rendered_sha256: sha256_hex(rendered),
            document: document.clone(),
        };
        let encoded = match encode_annotation_project(&stored) {
            Ok(encoded) => encoded,
            Err(error) => {
                let _ = std::fs::remove_file(&source_url);
                return Err(error);
            }
        };
        if let Err(error) = atomic_write(&document_url, &encoded) {
            let _ = std::fs::remove_file(&source_url);
            return Err(error);
        }
        Ok(())
    }

    #[cfg(test)]
    fn cleanup_annotation_project_files(&self, asset: &CaptureAsset) -> usize {
        let (document_url, source_url) = self.annotation_project_urls(asset);
        remove_files([document_url, source_url])
    }

    fn cleanup_asset_files(&self, asset: &CaptureAsset) -> usize {
        let (annotation_document, annotation_source) = self.annotation_project_urls(asset);
        remove_files([
            self.asset_url(asset),
            self.thumbnails_url
                .join(format!("{}.jpg", asset.id.to_string().to_lowercase())),
            annotation_document,
            annotation_source,
            self.video_project_url(asset),
        ])
    }

    fn persist(&self) -> Result<()> {
        self.persist_index(&self.index)
    }

    fn persist_index(&self, index: &[CaptureAsset]) -> Result<()> {
        #[cfg(test)]
        self.persist_count.set(self.persist_count.get() + 1);
        #[cfg(test)]
        if self.persist_fail.get() {
            return Err(AssetLibraryError::Io(std::io::Error::other(
                "injected index persistence failure",
            )));
        }
        self.validate_storage_layout()?;
        let data = serde_json::to_vec_pretty(index).map_err(AssetLibraryError::CorruptIndex)?;
        atomic_write(&self.index_url, &data)
    }

    fn validated_extension(file_extension: &str) -> Result<String> {
        let safe: String = file_extension
            .trim_matches('.')
            .to_lowercase()
            .chars()
            .collect();
        if safe.is_empty() || !safe.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(AssetLibraryError::InvalidFilename);
        }
        Ok(safe)
    }

    /// Mirrors the Swift millisecond normalization used by AssetLibrary.
    fn normalized_date(value: f64) -> f64 {
        (value * 1000.0).round() / 1000.0
    }

    fn make_asset(
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
        created_at: f64,
    ) -> CaptureAsset {
        Self::make_asset_with_id(
            uuid::Uuid::new_v4(),
            kind,
            file_extension,
            pixel_width,
            pixel_height,
            duration,
            source_application,
            created_at,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn make_asset_with_id(
        id: uuid::Uuid,
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
        created_at: f64,
    ) -> CaptureAsset {
        // DateFormatter with en_US_POSIX locale and local timezone.
        let filename = capture_filename(id, created_at, file_extension);
        CaptureAsset {
            id,
            kind,
            created_at,
            filename,
            title: None,
            ocr_text: None,
            ocr_original_text: None,
            ocr_revision: None,
            indexed_ocr_text: None,
            qr_text: None,
            tags: Vec::new(),
            pixel_width,
            pixel_height,
            duration,
            source_application,
            is_favorite: false,
            trashed_at: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_stable_asset_with_id(
        id: uuid::Uuid,
        kind: CaptureKind,
        file_extension: &str,
        pixel_width: i64,
        pixel_height: i64,
        duration: Option<f64>,
        source_application: Option<String>,
        created_at: f64,
    ) -> CaptureAsset {
        CaptureAsset {
            id,
            kind,
            created_at,
            filename: format!("{}.{file_extension}", id.simple()),
            title: None,
            ocr_text: None,
            ocr_original_text: None,
            ocr_revision: None,
            indexed_ocr_text: None,
            qr_text: None,
            tags: Vec::new(),
            pixel_width,
            pixel_height,
            duration,
            source_application,
            is_favorite: false,
            trashed_at: None,
        }
    }
}

fn mark_trashed(asset: &mut CaptureAsset, trashed_at: f64) {
    asset.trashed_at = Some(trashed_at);
    if asset.kind == CaptureKind::Image {
        asset.ocr_revision = Some(uuid::Uuid::new_v4());
    }
}

fn invalidate_image_ocr(asset: &mut CaptureAsset) {
    asset.indexed_ocr_text = None;
    asset.ocr_revision = Some(uuid::Uuid::new_v4());
}

fn validate_history_text(text: &str) -> Result<()> {
    if text.trim().is_empty() || text.len() > MAX_OCR_HISTORY_TEXT_BYTES {
        return Err(AssetLibraryError::InvalidOcrText);
    }
    Ok(())
}

fn ensure_or_create_directory(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => ensure_directory(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(path)?;
            ensure_directory(path)
        }
        Err(error) => Err(AssetLibraryError::Io(error)),
    }
}

fn ensure_directory(path: &Path) -> Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(AssetLibraryError::Io(std::io::Error::other(
            "library path is not a regular directory",
        )));
    }
    Ok(())
}

fn ensure_optional_directory(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => ensure_directory(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AssetLibraryError::Io(error)),
    }
}

fn ensure_regular_file(path: &Path) -> Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(AssetLibraryError::Io(std::io::Error::other(
            "library path is not a regular file",
        )));
    }
    Ok(())
}

pub(crate) fn is_safe_library_filename(filename: &str) -> bool {
    if filename.is_empty() || filename == "." || filename == ".." {
        return false;
    }
    if filename.contains('/') || filename.contains('\\') || filename.contains('\0') {
        return false;
    }
    let mut components = Path::new(filename).components();
    matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none()
}

fn renamed_asset_filename(asset: &CaptureAsset, title: Option<&str>) -> Result<String> {
    let extension = Path::new(&asset.filename).extension().and_then(|extension| extension.to_str())
        .ok_or(AssetLibraryError::InvalidFilename)?;
    let Some(title) = title else {
        return Ok(if asset.title.is_none() { asset.filename.clone() }
            else { capture_filename(asset.id, asset.created_at, extension) });
    };
    let title = title.trim();
    let suffix = format!(".{extension}");
    let stem = if title.to_lowercase().ends_with(&suffix.to_lowercase()) {
        &title[..title.len() - suffix.len()]
    } else { title };
    // Windows's device names and filename restrictions apply on all platforms
    // to preserve libraries when they are moved to another supported OS.
    let device = stem.split('.').next().unwrap_or_default().to_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| device.strip_prefix(prefix)
            .is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")));
    let filename = format!("{stem}.{extension}");
    if stem.is_empty() || stem.ends_with(['.', ' ']) || reserved
        || stem.chars().any(|character| character.is_control() || "<>:\"/\\|?*".contains(character))
        || !is_safe_library_filename(&filename) || filename.len() > 255 || filename.encode_utf16().count() > 255 {
        return Err(AssetLibraryError::InvalidFilename);
    }
    Ok(filename)
}

fn capture_filename(id: uuid::Uuid, created_at: f64, extension: &str) -> String {
    let stamp = Local.timestamp_millis_opt(created_at as i64).single()
        .map(|time| time.format("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|| "19700101-000000".to_string());
    format!("{stamp}-{}.{extension}", id.to_string().to_lowercase())
}

fn publish_renamed_file(source: &Path, destination: &Path) -> Result<()> {
    match std::fs::hard_link(source, destination) {
        Ok(()) => {
            let result = sync_directory(destination.parent().ok_or(AssetLibraryError::InvalidFilename)?);
            if result.is_err() { let _ = std::fs::remove_file(destination); }
            return result;
        },
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Err(AssetLibraryError::FilenameInUse),
        Err(_) => {}, // FAT/exFAT and some external disks have no hard links.
    }
    copy_renamed_file(source, destination)
}

fn copy_renamed_file(source: &Path, destination: &Path) -> Result<()> {
    let modified = std::fs::metadata(source)?.modified()?;
    let parent = destination.parent().ok_or(AssetLibraryError::InvalidFilename)?;
    let staged = stage_verified_copy(source, parent, "rename", None)?;
    if std::fs::metadata(source)?.modified()? != modified {
        return Err(AssetLibraryError::Io(std::io::Error::other("asset changed while renaming")));
    }
    staged.as_file().set_times(std::fs::FileTimes::new().set_modified(modified))?;
    staged.as_file().sync_all()?;
    install_staged_new_file(staged, destination).map_err(|error| match error {
        AssetLibraryError::AssetFileStillPresent => AssetLibraryError::FilenameInUse,
        AssetLibraryError::Io(ref io) if io.kind() == std::io::ErrorKind::AlreadyExists => AssetLibraryError::FilenameInUse,
        _ => error,
    })?;
    let synced = sync_directory(parent);
    if synced.is_err() { let _ = std::fs::remove_file(destination); }
    synced
}

fn validate_index(index: &[CaptureAsset]) -> Result<()> {
    let mut ids = HashSet::with_capacity(index.len());
    let mut filenames = HashSet::with_capacity(index.len());
    for asset in index {
        if !is_safe_library_filename(&asset.filename) {
            return Err(AssetLibraryError::InvalidFilename);
        }
        if !ids.insert(asset.id) || !filenames.insert(asset.filename.to_lowercase()) {
            return Err(AssetLibraryError::DuplicateIndexEntry);
        }
    }
    Ok(())
}

fn asset_file_availability(path: &Path) -> AssetAvailability {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return AssetAvailability::Missing
        }
        Err(_) => return AssetAvailability::Unreadable,
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return AssetAvailability::Unreadable;
    }
    match std::fs::File::open(path) {
        Ok(_) => AssetAvailability::Ready,
        Err(_) => AssetAvailability::Unreadable,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReplacementFileProof {
    kind: CaptureKind,
    extension: &'static str,
    byte_len: u64,
    sha256: [u8; 32],
}

pub(crate) fn replacement_file_proof(path: &Path, asset: &CaptureAsset) -> Result<ReplacementFileProof> {
    ensure_regular_file(path)?;
    let expected_extension = replacement_file_extension(asset)?;
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(expected_extension))
    {
        return Err(AssetLibraryError::InvalidReplacementFile);
    }
    let mut prefix = [0_u8; 12];
    let mut source = std::fs::File::open(path)?;
    let read = std::io::Read::read(&mut source, &mut prefix)?;
    let matches_kind = match asset.kind {
        CaptureKind::Image => read >= 8 && prefix[..8] == *b"\x89PNG\r\n\x1a\n",
        CaptureKind::Video if expected_extension == "mov" => {
            // Older QuickTime files can begin directly with an atom rather
            // than an ISO file-type box. Native metadata validation still
            // checks that the selected file is a decodable matching video.
            read >= 8
                && matches!(
                    &prefix[4..8],
                    b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip"
                )
        }
        CaptureKind::Video => read >= 8 && prefix[4..8] == *b"ftyp",
        CaptureKind::Gif => read >= 6 && (prefix[..6] == *b"GIF87a" || prefix[..6] == *b"GIF89a"),
    };
    if !matches_kind {
        return Err(AssetLibraryError::InvalidReplacementFile);
    }
    let metadata = std::fs::symlink_metadata(path)?;
    Ok(ReplacementFileProof {
        kind: asset.kind,
        extension: expected_extension,
        byte_len: metadata.len(),
        sha256: sha256_file(path)?,
    })
}

/// Missing-file recovery preserves the indexed container, just like import.
pub(crate) fn replacement_file_extension(asset: &CaptureAsset) -> Result<&'static str> {
    match asset.kind {
        CaptureKind::Image => Ok("png"),
        CaptureKind::Gif => Ok("gif"),
        CaptureKind::Video => match Path::new(&asset.filename)
            .extension()
            .and_then(|extension| extension.to_str())
        {
            Some(extension) if extension.eq_ignore_ascii_case("mp4") => Ok("mp4"),
            Some(extension) if extension.eq_ignore_ascii_case("mov") => Ok("mov"),
            _ => Err(AssetLibraryError::InvalidReplacementFile),
        },
    }
}

fn atomic_copy_missing(
    source: &Path,
    destination: &Path,
    expected: Option<&ReplacementFileProof>,
) -> Result<()> {
    if asset_file_availability(destination) != AssetAvailability::Missing {
        return Err(AssetLibraryError::AssetFileStillPresent);
    }
    let parent = destination
        .parent()
        .ok_or(AssetLibraryError::InvalidFilename)?;
    let staged = stage_verified_copy(source, parent, "restore", expected)?;
    install_staged_new_file(staged, destination)
}

fn copy_new_file(source: &Path, destination: &Path) -> Result<()> {
    let parent = destination
        .parent()
        .ok_or(AssetLibraryError::InvalidFilename)?;
    let staged = stage_verified_copy(source, parent, "import", None)?;
    install_staged_new_file(staged, destination)
}

fn stage_verified_copy(
    source: &Path,
    parent: &Path,
    label: &str,
    expected: Option<&ReplacementFileProof>,
) -> Result<tempfile::NamedTempFile> {
    ensure_regular_file(source)?;
    let source_size = std::fs::symlink_metadata(source)?.len();
    let source_hash = sha256_file(source)?;
    if expected.is_some_and(|proof| proof.byte_len != source_size || proof.sha256 != source_hash) {
        return Err(AssetLibraryError::InvalidReplacementFile);
    }
    let mut staged = tempfile::Builder::new()
        .prefix(&format!(".{label}-"))
        .suffix(".tmp")
        .tempfile_in(parent)?;
    let mut input = std::fs::File::open(source)?;
    let copied = std::io::copy(&mut input, staged.as_file_mut())?;
    std::io::Write::flush(staged.as_file_mut())?;
    staged.as_file().sync_all()?;
    if copied != source_size {
        return Err(AssetLibraryError::Io(std::io::Error::other(
            "source file changed while copying",
        )));
    }
    if std::fs::symlink_metadata(staged.path())?.len() != source_size
        || sha256_file(staged.path())? != source_hash
    {
        return Err(AssetLibraryError::Io(std::io::Error::other(
            "source file changed while copying",
        )));
    }
    Ok(staged)
}

fn install_staged_new_file(staged: tempfile::NamedTempFile, destination: &Path) -> Result<()> {
    let parent = destination
        .parent()
        .ok_or(AssetLibraryError::InvalidFilename)?;
    match staged.persist_noclobber(destination) {
        Ok(_) => {
            sync_directory_after_commit(parent, "asset file install");
            Ok(())
        }
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(AssetLibraryError::AssetFileStillPresent)
        }
        Err(error) => Err(AssetLibraryError::Io(error.error)),
    }
}

fn files_equal(left: &Path, right: &Path) -> Result<bool> {
    let left_metadata = std::fs::symlink_metadata(left)?;
    let right_metadata = std::fs::symlink_metadata(right)?;
    if !left_metadata.is_file()
        || !right_metadata.is_file()
        || left_metadata.len() != right_metadata.len()
    {
        return Ok(false);
    }
    Ok(sha256_file(left)? == sha256_file(right)?)
}

fn sha256_file(path: &Path) -> Result<[u8; 32]> {
    let mut file = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(digest.finalize().into())
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<()> {
    std::fs::File::open(path)?.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> Result<()> {
    Ok(())
}

fn now_ms() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64
}

fn encode_annotation_project(project: &StoredAnnotationProject) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(project)
        .map_err(|error| AssetLibraryError::CorruptAnnotationProject(error.to_string()))
}

fn editor_revision_sha256(
    state: EditorAnnotationState,
    dimensions: (i64, i64),
    rendered: &[u8],
    encoded: Option<&[u8]>,
    source: Option<&[u8]>,
) -> String {
    let mut digest = Sha256::new();
    digest.update(b"kiri-editor-snapshot-v2\0");
    digest.update([match state {
        EditorAnnotationState::None => 0,
        EditorAnnotationState::Valid => 1,
        EditorAnnotationState::Invalid => 2,
    }]);
    update_revision_part(&mut digest, b"rendered", Some(rendered));
    update_revision_part(&mut digest, b"document", encoded);
    update_revision_part(&mut digest, b"source", source);
    digest.update(b"dimensions");
    digest.update(dimensions.0.to_be_bytes());
    digest.update(dimensions.1.to_be_bytes());
    format!("{:x}", digest.finalize())
}

fn update_revision_part(digest: &mut Sha256, label: &[u8], bytes: Option<&[u8]>) {
    digest.update((label.len() as u64).to_be_bytes());
    digest.update(label);
    match bytes {
        Some(bytes) => {
            digest.update([1]);
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(bytes);
        }
        None => digest.update([0]),
    }
}

fn restore_editor_snapshot(snapshot: &EditorSnapshotFiles, asset_url: &Path) {
    best_effort_restore(&snapshot.source_url, snapshot.source.as_deref());
    best_effort_restore(&snapshot.document_url, snapshot.encoded.as_deref());
    best_effort_restore(asset_url, Some(&snapshot.rendered));
}

fn read_optional_file(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            Err(AssetLibraryError::Io(std::io::Error::other(
                "annotation path is not a regular file",
            )))
        }
        Ok(_) => std::fs::read(path).map(Some).map_err(AssetLibraryError::Io),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(AssetLibraryError::Io(error)),
    }
}

fn validate_annotation_project_snapshot(
    encoded: Option<&[u8]>,
    source: Option<&[u8]>,
    rendered: &[u8],
    expected_image_pixels: Option<(i64, i64)>,
) -> Result<Option<StoredAnnotationProject>> {
    let (encoded, source) = match (encoded, source) {
        (None, None) => return Ok(None),
        (Some(encoded), Some(source)) => (encoded, source),
        _ => return Err(AssetLibraryError::IncompleteAnnotationProject),
    };
    let stored: StoredAnnotationProject = serde_json::from_slice(encoded)
        .map_err(|error| AssetLibraryError::CorruptAnnotationProject(error.to_string()))?;
    if stored.project_version != ANNOTATION_PROJECT_VERSION
        || !is_sha256_hex(&stored.source_sha256)
        || !is_sha256_hex(&stored.rendered_sha256)
    {
        return Err(AssetLibraryError::CorruptAnnotationProject(
            "unsupported project wrapper".into(),
        ));
    }
    if sha256_hex(source) != stored.source_sha256 || sha256_hex(rendered) != stored.rendered_sha256
    {
        return Err(AssetLibraryError::StaleAnnotationProject);
    }
    let document_json = serde_json::to_string(&stored.document)
        .map_err(|error| AssetLibraryError::CorruptAnnotationProject(error.to_string()))?;
    let document = AnnotationDocument::from_json(&document_json)
        .map_err(AssetLibraryError::CorruptAnnotationProject)?;
    if let Some((width, height)) = expected_image_pixels {
        document
            .validate_for_image_pixels(width, height)
            .map_err(AssetLibraryError::CorruptAnnotationProject)?;
    }

    Ok(Some(stored))
}

fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn remove_files<const N: usize>(paths: [PathBuf; N]) -> usize {
    paths
        .iter()
        .filter(|path| match std::fs::remove_file(path) {
            Ok(()) => false,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => {
                log::error!("could not remove asset library file: {error}");
                true
            }
        })
        .count()
}

fn best_effort_restore(path: &Path, previous: Option<&[u8]>) {
    let result = match previous {
        Some(bytes) => atomic_write(path, bytes),
        None => match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(AssetLibraryError::Io(error)),
        },
    };
    if let Err(error) = result {
        log::error!("could not roll back asset library write: {error}");
    }
}

/// Write via a fully-synced temporary file and rename it into place. The
/// parent directory is synced after the namespace change where supported.
fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or(AssetLibraryError::InvalidFilename)?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".library-write-")
        .suffix(".tmp")
        .tempfile_in(parent)?;
    std::io::Write::write_all(temporary.as_file_mut(), data)?;
    std::io::Write::flush(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| AssetLibraryError::Io(error.error))?;
    sync_directory_after_commit(parent, "atomic write");
    Ok(())
}

fn sync_directory_after_commit(path: &Path, operation: &str) {
    if let Err(error) = sync_directory(path) {
        log::warn!("{operation} committed but its directory could not be synced: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_edits_use_current_tags_and_persist_case_only_renames() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data(
                b"image",
                CaptureKind::Image,
                "png",
                10,
                10,
                None,
                None,
                None,
            )
            .unwrap();

        for tag in [" Project ", "other", "project", "Ä", "ä"] {
            library
                .edit_asset_tag(&asset.id, AssetTagEdit::Add { tag: tag.into() })
                .unwrap();
        }
        let tags = library
            .edit_asset_tag(
                &asset.id,
                AssetTagEdit::Rename {
                    from: "Project".into(),
                    to: " PROJECT ".into(),
                },
            )
            .unwrap();
        assert_eq!(tags, ["PROJECT", "other", "Ä", "ä"]);

        let tags = library
            .edit_asset_tag(
                &asset.id,
                AssetTagEdit::Remove {
                    tag: "other".into(),
                },
            )
            .unwrap();
        let tags_after_retry = library
            .edit_asset_tag(
                &asset.id,
                AssetTagEdit::Remove {
                    tag: "other".into(),
                },
            )
            .unwrap();
        assert_eq!(tags, ["PROJECT", "Ä", "ä"]);
        assert_eq!(tags, tags_after_retry);
        let reopened = AssetLibrary::open_existing(root).unwrap();
        assert_eq!(reopened.asset_by_id(&asset.id).unwrap().tags, tags);
    }

    #[test]
    fn tag_edits_preserve_the_list_after_duplicate_stale_and_failed_renames() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data(
                b"image",
                CaptureKind::Image,
                "png",
                10,
                10,
                None,
                None,
                None,
            )
            .unwrap();
        library
            .set_tags(vec!["new name".into(), "shared".into()], &asset.id)
            .unwrap();

        assert!(matches!(
            library.edit_asset_tag(
                &asset.id,
                AssetTagEdit::Rename {
                    from: "old name".into(),
                    to: "draft".into()
                }
            ),
            Err(AssetLibraryError::TagChanged)
        ));
        assert!(matches!(
            library.edit_asset_tag(
                &asset.id,
                AssetTagEdit::Rename {
                    from: "new name".into(),
                    to: " SHARED ".into()
                }
            ),
            Err(AssetLibraryError::TagAlreadyExists)
        ));
        assert!(matches!(
            library.edit_asset_tag(
                &asset.id,
                AssetTagEdit::Rename {
                    from: "new name".into(),
                    to: " ".into()
                }
            ),
            Err(AssetLibraryError::InvalidTagName)
        ));

        library.persist_fail.set(true);
        assert!(matches!(
            library.edit_asset_tag(
                &asset.id,
                AssetTagEdit::Rename {
                    from: "new name".into(),
                    to: "draft".into()
                }
            ),
            Err(AssetLibraryError::Io(_))
        ));
        assert_eq!(
            library.asset_by_id(&asset.id).unwrap().tags,
            ["new name", "shared"]
        );
        let reopened = AssetLibrary::open_existing(root).unwrap();
        assert_eq!(
            reopened.asset_by_id(&asset.id).unwrap().tags,
            ["new name", "shared"]
        );
        library.persist_fail.set(false);
        let tags = library
            .edit_asset_tag(
                &asset.id,
                AssetTagEdit::Rename {
                    from: "new name".into(),
                    to: "draft".into(),
                },
            )
            .unwrap();
        assert_eq!(tags, ["draft", "shared"]);
    }

    #[test]
    fn rename_preserves_annotations_thumbnails_and_recoverable_trash() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library.import_data(b"flat image", CaptureKind::Image, "png", 100, 80, None, None, None).unwrap();
        save_test_project(&library, &asset, "editable note");
        let snapshot = library.load_editor_snapshot(&asset.id).unwrap();
        let thumbnail = library.thumbnails_url.join(format!("{}.jpg", asset.id));
        std::fs::write(&thumbnail, b"thumbnail").unwrap();
        library.set_favorite(true, &asset.id).unwrap();
        library.set_tags(vec!["keep".into()], &asset.id).unwrap();
        library.rename_file(Some("素材 test, 129.png".into()), &asset.id).unwrap();
        let renamed = library.asset_by_id(&asset.id).unwrap().clone();
        assert_eq!(renamed.filename, "素材 test, 129.png");
        assert_eq!(renamed.id, asset.id);
        assert!(renamed.is_favorite);
        assert_eq!(renamed.tags, ["keep"]);
        assert!(!library.asset_url(&asset).exists());
        assert_eq!(std::fs::read(library.asset_url(&renamed)).unwrap(), b"flat image");
        assert_eq!(library.load_editor_snapshot(&asset.id).unwrap(), snapshot);
        assert_eq!(std::fs::read(&thumbnail).unwrap(), b"thumbnail");
        let reopened = AssetLibrary::open_existing(root).unwrap();
        assert_eq!(reopened.asset_by_id(&asset.id).unwrap(), &renamed);
        library.move_to_trash(&asset.id).unwrap();
        library.restore(&asset.id).unwrap();
        assert_eq!(library.asset_availability(&asset.id).unwrap(), AssetAvailability::Ready);
        library.move_to_trash(&asset.id).unwrap();
        library.empty_trash().unwrap();
        assert!(!library.asset_url(&renamed).exists());
        assert!(!thumbnail.exists());
        let (document, source) = library.annotation_project_urls(&renamed);
        assert!(!document.exists() && !source.exists());
    }

    #[test]
    fn rename_index_failure_keeps_original_and_allows_retry() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library.import_data(b"original", CaptureKind::Image, "png", 10, 10, None, None, None).unwrap();
        let before = std::fs::read(&library.index_url).unwrap();
        library.persist_fail.set(true);
        assert!(library.rename_file(Some("new name".into()), &asset.id).is_err());
        assert_eq!(std::fs::read(&library.index_url).unwrap(), before);
        assert_eq!(library.asset_by_id(&asset.id).unwrap(), &asset);
        assert_eq!(std::fs::read(library.asset_url(&asset)).unwrap(), b"original");
        assert!(!root.join("Assets/new name.png").exists());
        library.persist_fail.set(false);
        library.rename_file(Some("new name".into()), &asset.id).unwrap();
        library.rename_file(None, &asset.id).unwrap();
        assert_eq!(library.asset_by_id(&asset.id).unwrap().filename, asset.filename);
        assert_eq!(library.asset_by_id(&asset.id).unwrap().title, None);
    }

    #[test]
    fn rename_rejects_invalid_names_and_never_overwrites_unindexed_files() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library.import_data(b"original", CaptureKind::Image, "png", 10, 10, None, None, None).unwrap();
        for title in ["../escape", "CON", "NUL.txt", "COM¹", "name.", "a:b", "a\\b", "a\nb", ".png"] {
            assert!(matches!(library.rename_file(Some(title.into()), &asset.id), Err(AssetLibraryError::InvalidFilename)), "{title:?}");
        }
        let occupied = root.join("Assets/Already Exists.PNG");
        std::fs::write(&occupied, b"not managed, keep").unwrap();
        assert!(matches!(library.rename_file(Some("already exists".into()), &asset.id), Err(AssetLibraryError::FilenameInUse)));
        assert_eq!(std::fs::read(occupied).unwrap(), b"not managed, keep");
        assert_eq!(std::fs::read(library.asset_url(&asset)).unwrap(), b"original");
        assert_eq!(library.asset_by_id(&asset.id).unwrap(), &asset);
    }

    #[test]
    fn rename_preserves_existing_video_drafts_and_open_editor_revision() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library.import_data(b"video fixture", CaptureKind::Video, "mp4", 1920, 1080, Some(20.0), None, None).unwrap();
        let library_id = uuid::Uuid::new_v4();
        let generation = uuid::Uuid::new_v4();
        let initial = library.load_video_project(&asset.id, library_id, generation).unwrap();
        let saved = library.save_video_project(&asset.id, library_id, generation, &initial.revision, video_project::test_project()).unwrap();
        let stored = std::fs::read(library.video_project_url(&asset)).unwrap();
        library.rename_file(Some("renamed video.mp4".into()), &asset.id).unwrap();
        let current = library.load_video_project(&asset.id, library_id, generation).unwrap();
        assert_eq!(current, saved);
        assert_eq!(std::fs::read(library.video_project_url(&asset)).unwrap(), stored);
        // The already-open editor's revision remains accepted without reload.
        library.save_video_project(&asset.id, library_id, generation, &saved.revision, video_project::test_project()).unwrap();
        let renamed = library.asset_by_id(&asset.id).unwrap();
        std::fs::write(library.asset_url(renamed), b"a different video with different bytes").unwrap();
        assert_eq!(library.load_video_project(&asset.id, library_id, generation).unwrap().state, video_project::VideoProjectState::Invalid);
    }

    #[test]
    fn rename_copy_fallback_keeps_bytes_timestamp_and_does_not_overwrite() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.mp4");
        let renamed = directory.path().join("renamed.mp4");
        std::fs::write(&original, b"video bytes").unwrap();
        let modified = std::fs::metadata(&original).unwrap().modified().unwrap();
        copy_renamed_file(&original, &renamed).unwrap();
        assert_eq!(std::fs::read(&renamed).unwrap(), b"video bytes");
        assert_eq!(std::fs::metadata(&renamed).unwrap().modified().unwrap(), modified);
        std::fs::write(&original, b"different bytes").unwrap();
        assert!(matches!(copy_renamed_file(&original, &renamed), Err(AssetLibraryError::FilenameInUse)));
        assert_eq!(std::fs::read(&renamed).unwrap(), b"video bytes");
    }

    #[test]
    fn file_size_tracks_current_media_without_changing_the_index() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library.import_data(b"image", CaptureKind::Image, "png", 20, 20, None, None, None).unwrap();
        let original_index = std::fs::read(&library.index_url).unwrap();
        assert_eq!(library.asset_file_size(&asset), Some(5));
        std::fs::write(library.asset_url(&asset), b"edited image").unwrap();
        assert_eq!(library.asset_file_size(&asset), Some(12));
        std::fs::write(library.asset_url(&asset), b"").unwrap();
        assert_eq!(library.asset_file_size(&asset), Some(0));
        assert_eq!(std::fs::read(&library.index_url).unwrap(), original_index);
        library.move_to_trash(&asset.id).unwrap();
        assert_eq!(library.asset_file_size(&asset), Some(0));
        std::fs::remove_file(library.asset_url(&asset)).unwrap();
        assert_eq!(library.asset_file_size(&asset), None);
        std::fs::create_dir(library.asset_url(&asset)).unwrap();
        assert_eq!(library.asset_file_size(&asset), None);
    }

    #[cfg(unix)]
    #[test]
    fn file_size_does_not_follow_symlinks() {
        let (directory, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library.import_data(b"image", CaptureKind::Image, "png", 20, 20, None, None, None).unwrap();
        let outside = directory.path().join("outside.png");
        std::fs::write(&outside, b"outside image").unwrap();
        std::fs::remove_file(library.asset_url(&asset)).unwrap();
        std::os::unix::fs::symlink(outside, library.asset_url(&asset)).unwrap();
        assert_eq!(library.asset_file_size(&asset), None);
    }

    #[test]
    fn video_project_survives_a_failed_permanent_delete() {
        let (_directory, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library.import_data(b"video fixture", CaptureKind::Video, "mp4", 1920, 1080, Some(20.0), None, None).unwrap();
        let library_id = uuid::Uuid::new_v4();
        let generation = uuid::Uuid::new_v4();
        let initial = library.load_video_project(&asset.id, library_id, generation).unwrap();
        let saved = library.save_video_project(&asset.id, library_id, generation, &initial.revision, video_project::test_project()).unwrap();
        library.move_to_trash(&asset.id).unwrap();
        library.persist_fail.set(true);
        assert!(library.permanently_delete(&asset.id).is_err());
        library.persist_fail.set(false);
        assert!(library.asset_url(&asset).exists());
        assert_eq!(library.load_video_project(&asset.id, library_id, generation).unwrap(), saved);
    }

    #[test]
    fn qr_favorites_persist_deduplicate_search_and_restore_from_trash() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("qr-library");
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let png = include_bytes!("../../tests/fixtures/qr/url.png");
        let source = image::load_from_memory(png).unwrap();
        let record = library.import_qr(png, source.width() as i64, source.height() as i64, "https://example.org/kiri-safe".into()).unwrap();
        assert!(record.is_favorite);
        assert!(record.ocr_text.is_none());
        let same = library.import_qr(b"another fixture", 120, 120, record.qr_text.clone().unwrap()).unwrap();
        assert_eq!(same.id, record.id);
        assert_eq!(library.all_assets(false).len(), 1);
        let mut reopened = AssetLibrary::open_existing(root.clone()).unwrap();
        assert_eq!(std::fs::read(reopened.asset_url(&record)).unwrap(), png);
        assert_eq!(reopened.search("KIRI-SAFE", false)[0].qr_text, record.qr_text);
        reopened.move_to_trash(&record.id).unwrap();
        assert!(reopened.search("KIRI-SAFE", false).is_empty());
        reopened.restore(&record.id).unwrap();
        assert!(reopened.asset_by_id(&record.id).unwrap().is_favorite);
        assert_eq!(AssetLibrary::open_existing(root).unwrap().search("KIRI-SAFE", false).len(), 1);
    }

    #[test]
    fn qr_favorite_import_failure_is_atomic() {
        let directory = tempfile::tempdir().unwrap();
        let mut library = AssetLibrary::open(directory.path().join("qr-library")).unwrap();
        library.persist_fail.set(true);
        assert!(library.import_qr(include_bytes!("../../tests/fixtures/qr/url.png"), 296, 296, "content".into()).is_err());
        assert!(library.all_assets(false).is_empty());
        assert_eq!(std::fs::read_dir(&library.assets_url).unwrap().count(), 0);
    }

    #[test]
    fn ocr_history_round_trip_search_and_recoverable_trash() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let record = library
            .import_ocr(
                b"snapshot",
                120,
                80,
                "第一行\nSecond line".into(),
                Some("TextEdit".into()),
            )
            .unwrap();
        let mut reopened = AssetLibrary::open_existing(root).unwrap();
        assert_eq!(
            reopened.search("SECOND", false)[0].ocr_text.as_deref(),
            Some("第一行\nSecond line")
        );
        assert_eq!(reopened.search("第一行", false)[0].id, record.id);
        reopened.move_to_trash(&record.id).unwrap();
        assert!(reopened.search("SECOND", false).is_empty());
        assert_eq!(reopened.search("SECOND", true)[0].id, record.id);
        reopened.restore(&record.id).unwrap();
        assert_eq!(reopened.search("SECOND", false)[0].id, record.id);
        assert_eq!(
            std::fs::read(reopened.asset_url(&record)).unwrap(),
            b"snapshot"
        );
        reopened.permanently_delete(&record.id).unwrap();
        assert!(!reopened.asset_url(&record).exists());
        assert!(reopened.all_assets(true).is_empty());
    }

    #[test]
    fn ocr_history_import_failure_leaves_no_orphan_image_or_index_entry() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        library.persist_fail.set(true);
        assert!(library
            .import_ocr(b"snapshot", 120, 80, "text".into(), None)
            .is_err());
        assert!(library.index.is_empty());
        assert_eq!(std::fs::read_dir(root.join("Assets")).unwrap().count(), 0);
        assert!(AssetLibrary::open_existing(root).unwrap().index.is_empty());
    }

    #[test]
    fn ocr_history_rejects_empty_and_oversized_text_before_writing() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        for text in [" \n ".into(), "x".repeat(1024 * 1024 + 1)] {
            assert!(matches!(
                library.import_ocr(b"snapshot", 120, 80, text, None),
                Err(AssetLibraryError::InvalidOcrText)
            ));
        }
        assert!(library.index.is_empty());
        assert_eq!(std::fs::read_dir(root.join("Assets")).unwrap().count(), 0);
    }

    #[test]
    fn ocr_corrections_keep_the_source_and_original_until_reset() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let record = library.import_ocr(b"snapshot", 120, 80, "tezt".into(), None).unwrap();
        let corrected = library.update_ocr_text(&record.id, "tezt", record.ocr_revision, Some("text".into())).unwrap();
        assert_eq!(corrected.ocr_original_text.as_deref(), Some("tezt"));
        assert_eq!(library.search("text", false)[0].id, record.id);
        assert!(library.search("tezt", false).is_empty());
        assert!(matches!(library.update_ocr_text(&record.id, "tezt", record.ocr_revision, Some("stale".into())), Err(AssetLibraryError::OcrTextChanged)));
        assert!(matches!(library.update_ocr_text(&record.id, "text", corrected.ocr_revision, Some("  ".into())), Err(AssetLibraryError::InvalidOcrText)));
        let corrected = library.update_ocr_text(&record.id, "text", corrected.ocr_revision, Some("text!".into())).unwrap();
        assert_eq!(corrected.ocr_original_text.as_deref(), Some("tezt"));
        let mut reopened = AssetLibrary::open_existing(root).unwrap();
        assert_eq!(reopened.asset_by_id(&record.id).unwrap().ocr_original_text.as_deref(), Some("tezt"));
        let restored = reopened.update_ocr_text(&record.id, "text!", corrected.ocr_revision, None).unwrap();
        assert_eq!(restored.ocr_text.as_deref(), Some("tezt"));
        assert!(restored.ocr_original_text.is_none());
        assert_eq!(std::fs::read(reopened.asset_url(&record)).unwrap(), b"snapshot");
    }

    #[test]
    fn failed_ocr_correction_keeps_the_persisted_text() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let record = library.import_ocr(b"snapshot", 120, 80, "tezt".into(), None).unwrap();
        library.persist_fail.set(true);
        assert!(library.update_ocr_text(&record.id, "tezt", record.ocr_revision, Some("text".into())).is_err());
        assert_eq!(library.asset_by_id(&record.id).unwrap().ocr_text.as_deref(), Some("tezt"));
        assert_eq!(AssetLibrary::open_existing(root).unwrap().asset_by_id(&record.id).unwrap().ocr_text.as_deref(), Some("tezt"));
    }

    #[test]
    fn rerecognition_requires_confirmation_and_keeps_both_texts_on_empty_or_failed_save() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library.import_ocr(b"snapshot", 120, 80, "tezt".into(), None).unwrap();
        let corrected = library.update_ocr_text(&asset.id, "tezt", asset.ocr_revision, Some("corrected".into())).unwrap();

        assert_eq!(library.replace_ocr_recognition(&asset.id, corrected.ocr_revision, true, " \n ".into()).unwrap(), None);
        assert!(matches!(
            library.replace_ocr_recognition(&asset.id, corrected.ocr_revision, false, "fresh".into()),
            Err(AssetLibraryError::OcrCorrectionNeedsConfirmation),
        ));
        library.persist_fail.set(true);
        assert!(library.replace_ocr_recognition(&asset.id, corrected.ocr_revision, true, "fresh".into()).is_err());
        assert_eq!(library.asset_by_id(&asset.id), Some(&corrected));
        assert_eq!(AssetLibrary::open_existing(root).unwrap().asset_by_id(&asset.id), Some(&corrected));

        library.persist_fail.set(false);
        let updated = library.replace_ocr_recognition(&asset.id, corrected.ocr_revision, true, "fresh".into()).unwrap().unwrap();
        assert_eq!(updated.id, asset.id);
        assert_eq!(updated.ocr_text.as_deref(), Some("fresh"));
        assert!(updated.ocr_original_text.is_none());
        assert_ne!(updated.ocr_revision, corrected.ocr_revision);
        assert_eq!(std::fs::read(library.asset_url(&asset)).unwrap(), b"snapshot");
        assert_eq!(library.search("fresh", false).len(), 1);
        assert!(library.search("corrected", false).is_empty());
    }

    #[test]
    fn stale_rerecognition_cannot_overwrite_an_edit_or_a_restored_record() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library.import_ocr(b"snapshot", 120, 80, "text".into(), None).unwrap();
        // Saving the same visible text is still a new revision.
        let edited = library.update_ocr_text(&asset.id, "text", asset.ocr_revision, Some("text".into())).unwrap();
        assert!(matches!(
            library.replace_ocr_recognition(&asset.id, asset.ocr_revision, true, "stale".into()),
            Err(AssetLibraryError::OcrTextChanged),
        ));
        library.move_to_trash(&asset.id).unwrap();
        assert!(matches!(
            library.replace_ocr_recognition(&asset.id, edited.ocr_revision, true, "stale".into()),
            Err(AssetLibraryError::UnsupportedOcrRecord),
        ));
        library.restore(&asset.id).unwrap();
        assert!(matches!(
            library.replace_ocr_recognition(&asset.id, edited.ocr_revision, true, "stale".into()),
            Err(AssetLibraryError::OcrTextChanged),
        ));
        library.permanently_delete(&asset.id).unwrap();
        assert!(matches!(
            library.replace_ocr_recognition(&asset.id, edited.ocr_revision, true, "stale".into()),
            Err(AssetLibraryError::AssetNotFound),
        ));
    }

    #[test]
    fn screenshot_index_survives_reopen_but_never_creates_history_or_overwrites_an_edit() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = import_test_assets(&mut library, 1).remove(0);
        let history = library.import_ocr(b"snapshot", 120, 80, "manual".into(), None).unwrap();
        assert!(!library.index_screenshot_text(&history.id, history.ocr_revision, "background".into()).unwrap());
        assert!(!library.index_screenshot_text(&asset.id, asset.ocr_revision, "  ".into()).unwrap());
        assert!(library.index_screenshot_text(&asset.id, asset.ocr_revision, "КИРИ example".into()).unwrap());
        assert!(!library.index_screenshot_text(&asset.id, asset.ocr_revision, "duplicate".into()).unwrap());
        drop(library);

        let mut reopened = AssetLibrary::open_existing(root).unwrap();
        let found = reopened.search("  кири ", false);
        assert_eq!(found[0].id, asset.id);
        assert!(found[0].ocr_text.is_none());
        let snapshot = reopened.load_editor_snapshot(&asset.id).unwrap();
        reopened.persist_fail.set(true);
        assert!(reopened.save_editor_snapshot(&asset.id, &snapshot.revision_sha256, b"modified", None).is_err());
        assert_eq!(reopened.load_editor_snapshot(&asset.id).unwrap(), snapshot);
        assert_eq!(reopened.search("кири", false).len(), 1);

        reopened.persist_fail.set(false);
        let edited = reopened.save_editor_snapshot(&asset.id, &snapshot.revision_sha256, b"modified", None).unwrap();
        assert!(reopened.search("кири", false).is_empty());
        assert!(!reopened.index_screenshot_text(&asset.id, asset.ocr_revision, "stale".into()).unwrap());

        reopened.batch_move_to_trash(&[asset.id]).unwrap();
        reopened.restore(&asset.id).unwrap();
        assert!(!reopened.index_screenshot_text(&asset.id, edited.ocr_revision, "stale".into()).unwrap());
        reopened.permanently_delete(&asset.id).unwrap();
        assert!(!reopened.index_screenshot_text(&asset.id, edited.ocr_revision, "stale".into()).unwrap());
    }

    #[test]
    fn ocr_source_snapshot_survives_original_edit_and_delete() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let original = library
            .import_data(
                b"original",
                CaptureKind::Image,
                "png",
                120,
                80,
                None,
                None,
                None,
            )
            .unwrap();
        let record = library
            .import_ocr(b"original", 120, 80, "text".into(), None)
            .unwrap();
        std::fs::write(library.asset_url(&original), b"edited").unwrap();
        library.permanently_delete(&original.id).unwrap();
        assert_eq!(
            std::fs::read(library.asset_url(&record)).unwrap(),
            b"original"
        );
        assert!(matches!(
            library.annotation_asset(&record.id),
            Err(AssetLibraryError::UnsupportedAnnotationAsset)
        ));
    }

    fn temp_root() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        (dir, path)
    }

    fn import_test_assets(library: &mut AssetLibrary, count: usize) -> Vec<CaptureAsset> {
        (0..count)
            .map(|index| {
                library
                    .import_data(
                        format!("asset-{index}").as_bytes(),
                        CaptureKind::Image,
                        "png",
                        1,
                        1,
                        None,
                        None,
                        None,
                    )
                    .unwrap()
            })
            .collect()
    }

    fn annotation_document(label: &str) -> serde_json::Value {
        serde_json::json!({
            "schemaVersion": 1,
            "canvas": { "width": 100, "height": 80 },
            "sourcePixels": { "width": 100, "height": 80 },
            "marks": [{
                "kind": "text",
                "id": 1,
                "text": label,
                "rect": { "x": 1, "y": 1, "width": 40, "height": 20 },
                "color": "white",
                "background": "transparent",
                "fontSize": 14
            }]
        })
    }

    fn save_test_project(library: &AssetLibrary, asset: &CaptureAsset, label: &str) {
        let rendered = std::fs::read(library.asset_url(asset)).unwrap();
        library
            .save_annotation_project(&asset.id, &rendered, &annotation_document(label))
            .unwrap();
    }

    #[test]
    fn named_import_is_persisted_and_searchable_without_changing_the_source() {
        let (dir, root) = temp_root();
        let source = dir.path().join("source.mp4");
        std::fs::write(&source, b"video-fixture").unwrap();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library.import_file_with_title(&source, CaptureKind::Video, "mp4",
            1920, 1080, Some(12.0), None, Some("海边散步".into())).unwrap();
        assert_eq!(asset.title.as_deref(), Some("海边散步"));
        assert_ne!(asset.filename, "source.mp4");
        drop(library);
        let library = AssetLibrary::open(root).unwrap();
        assert_eq!(library.asset_by_id(&asset.id).unwrap().title, asset.title);
        assert_eq!(library.search("海边", false).first().unwrap().id, asset.id);
        assert_eq!(std::fs::read(source).unwrap(), b"video-fixture");
    }

    #[test]
    fn imports_and_lists_assets() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data(
                b"png-bytes",
                CaptureKind::Image,
                "png",
                100,
                200,
                None,
                Some("Safari".into()),
                Some(1_700_000_000_123.0),
            )
            .unwrap();

        assert!(asset.filename.ends_with(".png"));
        assert!(asset.filename.starts_with("2023"));
        assert_eq!(library.all_assets(false).len(), 1);
        assert!(library.asset_url(&asset).exists());
    }

    #[test]
    fn stable_recording_import_is_idempotent_across_retries() {
        let (directory, root) = temp_root();
        let source = directory.path().join("recovered.mp4");
        std::fs::write(&source, b"recovered recording").unwrap();
        let id = uuid::Uuid::new_v4();
        let created_at = 1_700_000_000_123.0;
        let mut library = AssetLibrary::open(root.clone()).unwrap();

        let first = library
            .import_file_with_stable_id(
                &source,
                id,
                created_at,
                CaptureKind::Video,
                "mp4",
                1920,
                1080,
                Some(3.0),
                None,
            )
            .unwrap();
        let second = library
            .import_file_with_stable_id(
                &source,
                id,
                created_at,
                CaptureKind::Video,
                "mp4",
                1920,
                1080,
                Some(3.0),
                None,
            )
            .unwrap();

        assert_eq!(first, second);
        assert_eq!(first.filename, format!("{}.mp4", id.simple()));
        assert_eq!(library.all_assets(false).len(), 1);
        drop(library);

        let mut reopened = AssetLibrary::open(root).unwrap();
        let third = reopened
            .import_file_with_stable_id(
                &source,
                id,
                created_at,
                CaptureKind::Video,
                "mp4",
                1920,
                1080,
                Some(3.0),
                None,
            )
            .unwrap();
        assert_eq!(third.id, id);
        assert_eq!(reopened.all_assets(false).len(), 1);
    }

    #[test]
    fn stable_import_recovers_a_synced_file_left_before_index_persist() {
        let (directory, root) = temp_root();
        let source = directory.path().join("recovered.mp4");
        std::fs::write(&source, b"recovered recording").unwrap();
        let id = uuid::Uuid::new_v4();
        let created_at = 1_700_000_000_123.0;
        let mut library = AssetLibrary::open(root).unwrap();
        let prepared = AssetLibrary::make_stable_asset_with_id(
            id,
            CaptureKind::Video,
            "mp4",
            1920,
            1080,
            Some(3.0),
            None,
            created_at,
        );
        copy_new_file(&source, &library.asset_url(&prepared)).unwrap();

        let imported = library
            .import_file_with_stable_id(
                &source,
                id,
                created_at,
                CaptureKind::Video,
                "mp4",
                1920,
                1080,
                Some(3.0),
                None,
            )
            .unwrap();

        assert_eq!(imported.id, id);
        assert_eq!(library.all_assets(false), vec![imported]);
    }

    #[test]
    fn stable_import_reuses_a_legacy_index_filename() {
        let (directory, root) = temp_root();
        let source = directory.path().join("recovered.mp4");
        std::fs::write(&source, b"recovered recording").unwrap();
        let id = uuid::Uuid::new_v4();
        let created_at = 1_700_000_000_123.0;
        let mut library = AssetLibrary::open(root).unwrap();
        let legacy = AssetLibrary::make_asset_with_id(
            id,
            CaptureKind::Video,
            "mp4",
            1920,
            1080,
            Some(3.0),
            None,
            created_at,
        );
        library
            .import_prepared_file(&source, legacy.clone())
            .unwrap();

        let retried = library
            .import_file_with_stable_id(
                &source,
                id,
                created_at,
                CaptureKind::Video,
                "mp4",
                1920,
                1080,
                Some(3.0),
                None,
            )
            .unwrap();

        assert_eq!(retried, legacy);
        assert_ne!(retried.filename, format!("{}.mp4", id.simple()));
        assert_eq!(library.all_assets(false).len(), 1);
    }

    #[test]
    fn stable_import_rejects_ready_content_that_does_not_match_the_source() {
        let (directory, root) = temp_root();
        let source = directory.path().join("recovered.mp4");
        std::fs::write(&source, b"first recording").unwrap();
        let id = uuid::Uuid::new_v4();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_file_with_stable_id(
                &source,
                id,
                1_700_000_000_123.0,
                CaptureKind::Video,
                "mp4",
                1920,
                1080,
                Some(3.0),
                None,
            )
            .unwrap();
        std::fs::write(&source, b"other recording").unwrap();

        assert!(matches!(
            library.import_file_with_stable_id(
                &source,
                id,
                1_700_000_000_123.0,
                CaptureKind::Video,
                "mp4",
                1920,
                1080,
                Some(3.0),
                None,
            ),
            Err(AssetLibraryError::AssetFileStillPresent)
        ));
        assert_eq!(
            std::fs::read(library.asset_url(&asset)).unwrap(),
            b"first recording"
        );
        assert_eq!(std::fs::read(&source).unwrap(), b"other recording");
    }

    #[test]
    fn exclusive_copies_preserve_an_existing_destination_and_the_source() {
        let (directory, root) = temp_root();
        let source = directory.path().join("source.mp4");
        let destination = root.join("destination.mp4");
        std::fs::write(&source, b"source").unwrap();
        std::fs::write(&destination, b"winner").unwrap();

        assert!(matches!(
            copy_new_file(&source, &destination),
            Err(AssetLibraryError::AssetFileStillPresent)
        ));
        assert!(matches!(
            atomic_copy_missing(&source, &destination, None),
            Err(AssetLibraryError::AssetFileStillPresent)
        ));
        assert_eq!(std::fs::read(&destination).unwrap(), b"winner");
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
    }

    #[test]
    fn rejects_unsafe_and_duplicate_index_entries() {
        let (_dir, root) = temp_root();
        let library = AssetLibrary::open(root.clone()).unwrap();
        let first = AssetLibrary::make_asset(
            CaptureKind::Image,
            "png",
            1,
            1,
            None,
            None,
            1_700_000_000_000.0,
        );

        let mut unsafe_asset = first.clone();
        unsafe_asset.filename = "../outside.png".into();
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&vec![unsafe_asset]).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            AssetLibrary::open(root.clone()),
            Err(AssetLibraryError::InvalidFilename)
        ));

        let mut duplicate = first.clone();
        duplicate.id = uuid::Uuid::new_v4();
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&vec![first, duplicate]).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            AssetLibrary::open(root),
            Err(AssetLibraryError::DuplicateIndexEntry)
        ));
        drop(library);
    }

    #[test]
    fn restores_only_a_still_missing_asset_and_preserves_metadata() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data(
                b"\x89PNG\r\n\x1a\nold",
                CaptureKind::Image,
                "png",
                10,
                20,
                None,
                Some("Safari".into()),
                None,
            )
            .unwrap();
        std::fs::remove_file(library.asset_url(&asset)).unwrap();
        assert_eq!(
            library.asset_availability(&asset.id).unwrap(),
            AssetAvailability::Missing
        );
        let replacement = root.join("replacement.png");
        std::fs::write(&replacement, b"\x89PNG\r\n\x1a\nrestored").unwrap();
        let proof = replacement_file_proof(&replacement, &asset).unwrap();

        let restored = library
            .restore_missing_asset(&asset.id, &replacement, &proof)
            .unwrap();
        assert!(restored.ocr_revision.is_some());
        assert_eq!(CaptureAsset { ocr_revision: asset.ocr_revision, ..restored }, asset);
        assert_eq!(
            std::fs::read(library.asset_url(&asset)).unwrap(),
            b"\x89PNG\r\n\x1a\nrestored"
        );
        assert!(matches!(
            library.restore_missing_asset(&asset.id, &replacement, &proof),
            Err(AssetLibraryError::AssetFileStillPresent)
        ));
        assert!(matches!(
            library.remove_missing_asset(&asset.id),
            Err(AssetLibraryError::AssetFileStillPresent)
        ));
    }

    #[test]
    fn missing_video_recovery_preserves_mp4_and_mov_containers() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        for (extension, bytes) in [
            ("mp4", b"\0\0\0\x14ftypisomvideo".as_slice()),
            ("mov", b"\0\0\0\x14ftypqt  video".as_slice()),
            ("MOV", b"\0\0\0\x08widevideo".as_slice()),
        ] {
            let asset = library
                .import_data(
                    bytes,
                    CaptureKind::Video,
                    extension,
                    10,
                    20,
                    Some(1.0),
                    None,
                    None,
                )
                .unwrap();
            std::fs::remove_file(library.asset_url(&asset)).unwrap();
            let replacement = root.join(format!("replacement.{extension}"));
            std::fs::write(&replacement, bytes).unwrap();
            let proof = replacement_file_proof(&replacement, &asset).unwrap();
            assert_eq!(proof.extension, extension.to_ascii_lowercase());
            assert_eq!(
                library.restore_missing_asset(&asset.id, &replacement, &proof).unwrap(),
                asset
            );
            assert_eq!(std::fs::read(library.asset_url(&asset)).unwrap(), bytes);

            let other_extension = if proof.extension == "mp4" {
                "mov"
            } else {
                "mp4"
            };
            let other = library
                .import_data(
                    bytes,
                    CaptureKind::Video,
                    other_extension,
                    10,
                    20,
                    Some(1.0),
                    None,
                    None,
                )
                .unwrap();
            std::fs::remove_file(library.asset_url(&other)).unwrap();
            assert!(matches!(
                replacement_file_proof(&replacement, &other),
                Err(AssetLibraryError::InvalidReplacementFile)
            ));
            assert!(matches!(
                library.restore_missing_asset(&other.id, &replacement, &proof),
                Err(AssetLibraryError::InvalidReplacementFile)
            ));
            assert!(!library.asset_url(&other).exists());
        }
    }

    #[test]
    fn guarded_remove_succeeds_only_for_a_missing_asset() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = import_test_assets(&mut library, 1).remove(0);
        std::fs::remove_file(library.asset_url(&asset)).unwrap();

        library.remove_missing_asset(&asset.id).unwrap();
        assert!(library.asset_by_id(&asset.id).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_asset_is_unreadable_and_never_followed() {
        use std::os::unix::fs::symlink;

        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = import_test_assets(&mut library, 1).remove(0);
        let asset_path = library.asset_url(&asset);
        std::fs::remove_file(&asset_path).unwrap();
        let outside = root.join("outside.png");
        std::fs::write(&outside, b"outside").unwrap();
        symlink(&outside, &asset_path).unwrap();

        assert_eq!(
            library.asset_availability(&asset.id).unwrap(),
            AssetAvailability::Unreadable
        );
        assert!(library.readable_asset_url(&asset).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn storage_layout_rejects_a_symlinked_managed_directory() {
        use std::os::unix::fs::symlink;

        let (_dir, root) = temp_root();
        let library = AssetLibrary::open(root.clone()).unwrap();
        let assets = root.join("Assets");
        std::fs::remove_dir(&assets).unwrap();
        let outside = root.join("outside-assets");
        std::fs::create_dir(&outside).unwrap();
        symlink(&outside, &assets).unwrap();

        assert!(matches!(
            library.validate_storage_layout(),
            Err(AssetLibraryError::Io(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn annotation_reads_reject_symlinked_optional_files() {
        use std::os::unix::fs::symlink;

        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data_with_annotation_project(
                b"flattened",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"clean-source",
                &annotation_document("capture"),
            )
            .unwrap();
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();
        let outside = root.join("outside.json");
        std::fs::write(&outside, std::fs::read(&project.document_url).unwrap()).unwrap();
        std::fs::remove_file(&project.document_url).unwrap();
        symlink(&outside, &project.document_url).unwrap();

        assert!(matches!(
            library.load_editor_snapshot(&asset.id),
            Err(AssetLibraryError::Io(_))
        ));
    }

    #[test]
    fn atomic_write_replaces_existing_content_without_temporary_leaks() {
        let (_dir, root) = temp_root();
        let path = root.join("library.json");
        std::fs::write(&path, b"old").unwrap();

        atomic_write(&path, b"new").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(std::fs::read_dir(&root).unwrap().all(|entry| {
            let name = entry.unwrap().file_name();
            let name = name.to_string_lossy();
            !name.ends_with(".tmp") && !name.ends_with(".backup")
        }));
    }

    #[test]
    fn atomic_write_cleans_its_temporary_file_when_replacement_fails() {
        let (_dir, root) = temp_root();
        let path = root.join("blocked");
        std::fs::create_dir(&path).unwrap();

        assert!(matches!(
            atomic_write(&path, b"must not replace the directory"),
            Err(AssetLibraryError::Io(_))
        ));
        assert!(path.is_dir());
        assert!(std::fs::read_dir(&root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".blocked.")
        }));
    }

    #[test]
    fn annotated_import_keeps_the_swift_index_shape_and_loads_valid_project() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        assert!(root.join("Annotations").is_dir());
        let document = annotation_document("capture");
        let asset = library
            .import_data_with_annotation_project(
                b"flattened-capture",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                Some("Safari".into()),
                Some(1_700_000_000_123.0),
                b"clean-capture",
                &document,
            )
            .unwrap();

        let loaded = library.load_annotation_project(&asset.id).unwrap().unwrap();
        assert_eq!(loaded.document, document);
        assert_eq!(std::fs::read(&loaded.source_url).unwrap(), b"clean-capture");
        assert_eq!(
            loaded.document_url.file_name().unwrap().to_str().unwrap(),
            format!("{}.json", asset.id.to_string().to_lowercase())
        );
        assert_eq!(
            loaded.source_url.file_name().unwrap().to_str().unwrap(),
            format!("{}.source.png", asset.id.to_string().to_lowercase())
        );
        assert_eq!(
            std::fs::read(library.asset_url(&asset)).unwrap(),
            b"flattened-capture"
        );

        let index: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        let entry = index.as_array().unwrap()[0].as_object().unwrap();
        for forbidden in [
            "annotationProject",
            "sourceSha256",
            "renderedSha256",
            "document",
        ] {
            assert!(entry.get(forbidden).is_none());
        }

        let reopened = AssetLibrary::open(root).unwrap();
        assert_eq!(
            reopened
                .load_annotation_project(&asset.id)
                .unwrap()
                .unwrap()
                .document,
            annotation_document("capture")
        );
    }

    #[test]
    fn ocr_image_snapshots_allow_reading_but_keep_annotation_saves_rejected() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library.import_ocr(b"ocr-source", 100, 80, "text".into(), None).unwrap();
        let snapshot = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(snapshot.state, EditorAnnotationState::None);
        assert_eq!(snapshot.document, None);
        assert_eq!(snapshot.source, b"ocr-source");
        assert!(matches!(
            library.save_editor_snapshot(&asset.id, &snapshot.revision_sha256, b"edited", None),
            Err(AssetLibraryError::UnsupportedAnnotationAsset)
        ));
        assert_eq!(std::fs::read(library.asset_url(&asset)).unwrap(), b"ocr-source");
        std::fs::write(library.asset_url(&asset), b"replaced-ocr-source").unwrap();
        let replaced = library.load_editor_snapshot(&asset.id).unwrap();
        assert_ne!(replaced.revision_sha256, snapshot.revision_sha256);
        assert_eq!(replaced.source, b"replaced-ocr-source");
    }

    #[test]
    fn editor_copy_retry_only_reads_the_committed_flattened_revision() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library.import_data(
            b"private-original", CaptureKind::Image, "png", 100, 80, None, None, None,
        ).unwrap();
        let initial = library.load_editor_snapshot(&asset.id).unwrap();
        library.save_editor_snapshot(
            &asset.id, &initial.revision_sha256, b"masked", Some(&annotation_document("mask")),
        ).unwrap();
        let saved = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(saved.source, b"private-original");
        assert_eq!(library.editor_rendered_at_revision(&asset.id, &saved.revision_sha256).unwrap(), b"masked");
        assert!(matches!(
            library.editor_rendered_at_revision(&asset.id, &initial.revision_sha256),
            Err(AssetLibraryError::AnnotationRevisionMismatch)
        ));
        library.move_to_trash(&asset.id).unwrap();
        assert!(matches!(
            library.editor_rendered_at_revision(&asset.id, &saved.revision_sha256),
            Err(AssetLibraryError::AnnotationAssetTrashed)
        ));
    }

    #[test]
    fn valid_editor_snapshot_returns_the_matching_document_and_clean_source() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data_with_annotation_project(
                b"flattened",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"clean-source",
                &annotation_document("first"),
            )
            .unwrap();
        let snapshot = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(snapshot.state, EditorAnnotationState::Valid);
        assert_eq!(snapshot.document, Some(annotation_document("first")));
        assert_eq!(snapshot.source, b"clean-source");
        assert!(is_sha256_hex(&snapshot.revision_sha256));
    }

    #[test]
    fn semantically_invalid_document_falls_back_to_the_current_flat() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data_with_annotation_project(
                b"flattened",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"clean-source",
                &annotation_document("valid"),
            )
            .unwrap();
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();
        let mut wrapper: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&project.document_url).unwrap()).unwrap();
        wrapper["document"]["sourcePixels"]["width"] = serde_json::json!(0);
        std::fs::write(
            &project.document_url,
            serde_json::to_vec_pretty(&wrapper).unwrap(),
        )
        .unwrap();

        assert!(matches!(
            library.load_annotation_project(&asset.id),
            Err(AssetLibraryError::CorruptAnnotationProject(_))
        ));
        let snapshot = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(snapshot.state, EditorAnnotationState::Invalid);
        assert_eq!(snapshot.document, None);
        assert_eq!(snapshot.source, b"flattened");
    }

    #[test]
    fn schema_valid_but_asset_mismatched_documents_fall_back_to_the_current_flat() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data_with_annotation_project(
                b"flattened",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"clean-source",
                &annotation_document("valid"),
            )
            .unwrap();
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();
        let original: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&project.document_url).unwrap()).unwrap();

        let mut wrong_pixels = original.clone();
        wrong_pixels["document"]["sourcePixels"]["width"] = serde_json::json!(99);
        std::fs::write(
            &project.document_url,
            serde_json::to_vec_pretty(&wrong_pixels).unwrap(),
        )
        .unwrap();
        let pixel_mismatch = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(pixel_mismatch.state, EditorAnnotationState::Invalid);
        assert_eq!(pixel_mismatch.document, None);
        assert_eq!(pixel_mismatch.source, b"flattened");

        let mut wrong_ratio = original;
        wrong_ratio["document"]["canvas"]["width"] = serde_json::json!(120);
        std::fs::write(
            &project.document_url,
            serde_json::to_vec_pretty(&wrong_ratio).unwrap(),
        )
        .unwrap();
        let ratio_mismatch = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(ratio_mismatch.state, EditorAnnotationState::Invalid);
        assert_eq!(ratio_mismatch.document, None);
        assert_eq!(ratio_mismatch.source, b"flattened");
    }

    #[test]
    fn editor_snapshots_use_the_current_flat_for_none_and_invalid_projects() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(
                b"legacy-flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
            )
            .unwrap();

        let none = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(none.state, EditorAnnotationState::None);
        assert_eq!(none.document, None);
        assert_eq!(none.source, b"legacy-flat");

        library
            .save_annotation_project(&asset.id, b"valid-flat", &annotation_document("valid"))
            .unwrap();
        let valid = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(valid.state, EditorAnnotationState::Valid);
        assert_eq!(valid.source, b"legacy-flat");

        library.replace_data(b"external-flat", &asset.id).unwrap();
        let invalid = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(invalid.state, EditorAnnotationState::Invalid);
        assert_eq!(invalid.document, None);
        assert_eq!(invalid.source, b"external-flat");
        assert_ne!(invalid.revision_sha256, valid.revision_sha256);
    }

    #[test]
    fn editor_revision_cas_rejects_changes_to_flat_document_or_source() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data_with_annotation_project(
                b"flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"source",
                &annotation_document("initial"),
            )
            .unwrap();
        let baseline = library.load_editor_snapshot(&asset.id).unwrap();
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();
        let asset_url = library.asset_url(&asset);
        let original_flat = std::fs::read(&asset_url).unwrap();
        let original_document = std::fs::read(&project.document_url).unwrap();
        let original_source = std::fs::read(&project.source_url).unwrap();

        let assert_rejected = |library: &mut AssetLibrary| {
            let changed = library.load_editor_snapshot(&asset.id).unwrap();
            assert_ne!(changed.revision_sha256, baseline.revision_sha256);
            assert!(matches!(
                library.save_editor_snapshot(
                    &asset.id,
                    &baseline.revision_sha256,
                    b"must-not-write",
                    Some(&annotation_document("must-not-write")),
                ),
                Err(AssetLibraryError::AnnotationRevisionMismatch)
            ));
        };

        std::fs::write(&asset_url, b"changed-flat").unwrap();
        assert_rejected(&mut library);
        std::fs::write(&asset_url, &original_flat).unwrap();

        let mut reformatted_document = original_document.clone();
        reformatted_document.push(b'\n');
        std::fs::write(&project.document_url, reformatted_document).unwrap();
        assert_rejected(&mut library);
        std::fs::write(&project.document_url, &original_document).unwrap();

        std::fs::write(&project.source_url, b"changed-source").unwrap();
        assert_rejected(&mut library);
        std::fs::write(&project.source_url, &original_source).unwrap();

        let restored = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(restored.revision_sha256, baseline.revision_sha256);
        assert_eq!(std::fs::read(asset_url).unwrap(), original_flat);
        assert_eq!(
            std::fs::read(project.document_url).unwrap(),
            original_document
        );
        assert_eq!(std::fs::read(project.source_url).unwrap(), original_source);
    }

    #[test]
    fn editor_cas_saves_none_valid_and_invalid_projects() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(
                b"none-flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
            )
            .unwrap();

        let none = library.load_editor_snapshot(&asset.id).unwrap();
        library
            .save_editor_snapshot(
                &asset.id,
                &none.revision_sha256,
                b"first-rendered",
                Some(&annotation_document("first")),
            )
            .unwrap();
        let first = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(first.state, EditorAnnotationState::Valid);
        assert_eq!(first.source, b"none-flat");
        assert_eq!(first.document, Some(annotation_document("first")));

        library
            .save_editor_snapshot(
                &asset.id,
                &first.revision_sha256,
                b"second-rendered",
                Some(&annotation_document("second")),
            )
            .unwrap();
        let second = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(second.state, EditorAnnotationState::Valid);
        assert_eq!(second.source, b"none-flat");
        assert_eq!(second.document, Some(annotation_document("second")));

        library.replace_data(b"external-flat", &asset.id).unwrap();
        let invalid = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(invalid.state, EditorAnnotationState::Invalid);
        library
            .save_editor_snapshot(
                &asset.id,
                &invalid.revision_sha256,
                b"repaired-rendered",
                Some(&annotation_document("repaired")),
            )
            .unwrap();
        let repaired = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(repaired.state, EditorAnnotationState::Valid);
        assert_eq!(repaired.source, b"external-flat");
        assert_eq!(repaired.document, Some(annotation_document("repaired")));
        assert_eq!(
            std::fs::read(library.asset_url(&asset)).unwrap(),
            b"repaired-rendered"
        );
    }

    #[test]
    fn editor_saves_reject_trashed_assets_without_changing_files_or_metadata() {
        for state in [
            EditorAnnotationState::None,
            EditorAnnotationState::Valid,
            EditorAnnotationState::Invalid,
        ] {
            for batch in [false, true] {
                for (cropped, with_marks) in [(false, false), (false, true), (true, false), (true, true)] {
                    let (_dir, root) = temp_root();
                    let mut library = AssetLibrary::open(root.clone()).unwrap();
                    let asset = library
                        .import_data(
                            b"original-flat", CaptureKind::Image, "png", 100, 80, None, None, None,
                        )
                        .unwrap();
                    if state != EditorAnnotationState::None {
                        library
                            .save_annotation_project(
                                &asset.id, b"annotated-flat", &annotation_document("original"),
                            )
                            .unwrap();
                    }
                    if state == EditorAnnotationState::Invalid {
                        library.replace_data(b"external-flat", &asset.id).unwrap();
                    }
                    let opened = library.load_editor_snapshot(&asset.id).unwrap();
                    assert_eq!(opened.state, state);
                    if batch {
                        library.batch_move_to_trash(&[asset.id]).unwrap();
                    } else {
                        library.move_to_trash(&asset.id).unwrap();
                    }
                    // Trash changes lifecycle metadata, not the opened content revision.
                    assert_eq!(library.load_editor_snapshot(&asset.id).unwrap(), opened);
                    let trashed = library.asset_by_id(&asset.id).unwrap().clone();
                    let (document_url, source_url) = library.annotation_project_urls(&asset);
                    let paths = [
                        library.asset_url(&asset), document_url, source_url, library.index_url.clone(),
                    ];
                    let before = paths.each_ref().map(|path| read_optional_file(path).unwrap());
                    let output_size = if cropped { (40, 30) } else { (100, 80) };
                    let mut document = annotation_document("edited");
                    document["canvas"] = serde_json::json!({"width": output_size.0, "height": output_size.1});
                    document["sourcePixels"] = document["canvas"].clone();
                    let save = |library: &mut AssetLibrary| {
                        if cropped {
                            library.save_editor_cropped_snapshot(
                                &asset.id,
                                &opened.revision_sha256,
                                b"edited-flat",
                                b"cropped-source",
                                output_size,
                                with_marks.then_some(&document),
                            )
                        } else {
                            library.save_editor_snapshot(
                                &asset.id,
                                &opened.revision_sha256,
                                b"edited-flat",
                                with_marks.then_some(&document),
                            )
                        }
                    };
                    assert!(matches!(save(&mut library), Err(AssetLibraryError::AnnotationAssetTrashed)));
                    assert_eq!(paths.each_ref().map(|path| read_optional_file(path).unwrap()), before);
                    assert_eq!(library.asset_by_id(&asset.id), Some(&trashed));
                    let reopened = AssetLibrary::open_existing(root).unwrap();
                    assert_eq!(reopened.asset_by_id(&asset.id), Some(&trashed));
                    assert_eq!(reopened.load_editor_snapshot(&asset.id).unwrap(), opened);

                    // The same open editor can retry once the user restores the asset.
                    library.restore(&asset.id).unwrap();
                    let updated = save(&mut library).unwrap();
                    assert!(updated.trashed_at.is_none());
                    assert_eq!((updated.pixel_width, updated.pixel_height), output_size);
                    assert_eq!(std::fs::read(&paths[0]).unwrap(), b"edited-flat");
                    let saved = library.load_editor_snapshot(&asset.id).unwrap();
                    assert_eq!(saved.state, if with_marks {
                        EditorAnnotationState::Valid
                    } else {
                        EditorAnnotationState::None
                    });
                    assert_eq!(saved.document, with_marks.then_some(document));
                    if with_marks {
                        assert_eq!(saved.source, if cropped {
                            b"cropped-source".as_slice()
                        } else {
                            opened.source.as_slice()
                        });
                    } else {
                        assert!(!paths[1].exists());
                        assert!(!paths[2].exists());
                    }
                }
            }
        }
    }

    #[test]
    fn editor_crop_replaces_clean_source_rendered_image_and_index_dimensions() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data_with_annotation_project(
                b"original-rendered",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"original-source",
                &annotation_document("before crop"),
            )
            .unwrap();
        let baseline = library.load_editor_snapshot(&asset.id).unwrap();
        let cropped_document = serde_json::json!({
            "schemaVersion": 1,
            "canvas": { "width": 40, "height": 30 },
            "sourcePixels": { "width": 40, "height": 30 },
            "marks": [{
                "kind": "text",
                "id": 1,
                "text": "after crop",
                "rect": { "x": 1, "y": 1, "width": 20, "height": 10 },
                "color": "white",
                "background": "transparent",
                "fontSize": 14
            }]
        });

        let updated = library
            .save_editor_cropped_snapshot(
                &asset.id,
                &baseline.revision_sha256,
                b"cropped-rendered",
                b"cropped-source",
                (40, 30),
                Some(&cropped_document),
            )
            .unwrap();

        assert_eq!((updated.pixel_width, updated.pixel_height), (40, 30));
        let snapshot = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(snapshot.source, b"cropped-source");
        assert_eq!(snapshot.document, Some(cropped_document));
        assert_ne!(snapshot.revision_sha256, baseline.revision_sha256);
        assert_eq!(
            std::fs::read(library.asset_url(&updated)).unwrap(),
            b"cropped-rendered"
        );
        let reopened = AssetLibrary::open(root).unwrap();
        let reopened_asset = reopened.asset_by_id(&asset.id).unwrap();
        assert_eq!(
            (reopened_asset.pixel_width, reopened_asset.pixel_height),
            (40, 30)
        );
    }

    #[test]
    fn editor_crop_rolls_back_files_and_dimensions_after_each_write_failure() {
        for failed_write in [Some(1), Some(2), Some(3), None] {
            let (_dir, root) = temp_root();
            let mut library = AssetLibrary::open(root.clone()).unwrap();
            let asset = library
                .import_data_with_annotation_project(
                    b"original-rendered",
                    CaptureKind::Image,
                    "png",
                    100,
                    80,
                    None,
                    None,
                    None,
                    b"original-source",
                    &annotation_document("original"),
                )
                .unwrap();
            let baseline = library.load_editor_snapshot(&asset.id).unwrap();
            let (document_url, source_url) = library.annotation_project_urls(&asset);
            let asset_url = library.asset_url(&asset);
            let original_document = std::fs::read(&document_url).unwrap();
            let original_source = std::fs::read(&source_url).unwrap();
            let original_rendered = std::fs::read(&asset_url).unwrap();
            let cropped_document = serde_json::json!({
                "schemaVersion": 1,
                "canvas": { "width": 40, "height": 30 },
                "sourcePixels": { "width": 40, "height": 30 },
                "marks": []
            });
            library.annotation_replace_fail_at_write.set(failed_write);
            library.persist_fail.set(failed_write.is_none());

            assert!(matches!(
                library.save_editor_cropped_snapshot(
                    &asset.id,
                    &baseline.revision_sha256,
                    b"cropped-rendered",
                    b"cropped-source",
                    (40, 30),
                    Some(&cropped_document),
                ),
                Err(AssetLibraryError::Io(_))
            ));

            library.annotation_replace_fail_at_write.set(None);
            library.persist_fail.set(false);
            assert_eq!(std::fs::read(document_url).unwrap(), original_document);
            assert_eq!(std::fs::read(source_url).unwrap(), original_source);
            assert_eq!(std::fs::read(asset_url).unwrap(), original_rendered);
            assert_eq!(
                library
                    .load_editor_snapshot(&asset.id)
                    .unwrap()
                    .revision_sha256,
                baseline.revision_sha256
            );
            let reopened = AssetLibrary::open(root).unwrap();
            let reopened_asset = reopened.asset_by_id(&asset.id).unwrap();
            assert_eq!(
                (reopened_asset.pixel_width, reopened_asset.pixel_height),
                (100, 80)
            );
        }
    }

    #[test]
    fn editor_cas_clear_updates_flat_and_removes_projects_in_all_states() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();

        let none = library
            .import_data(b"none", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        let none_snapshot = library.load_editor_snapshot(&none.id).unwrap();
        library
            .save_editor_snapshot(&none.id, &none_snapshot.revision_sha256, b"none-new", None)
            .unwrap();
        let none_after = library.load_editor_snapshot(&none.id).unwrap();
        assert_eq!(none_after.state, EditorAnnotationState::None);
        assert_eq!(none_after.source, b"none-new");

        let valid = library
            .import_data_with_annotation_project(
                b"valid-flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"valid-source",
                &annotation_document("valid"),
            )
            .unwrap();
        let valid_snapshot = library.load_editor_snapshot(&valid.id).unwrap();
        library
            .save_editor_snapshot(
                &valid.id,
                &valid_snapshot.revision_sha256,
                b"valid-new",
                None,
            )
            .unwrap();
        let valid_after = library.load_editor_snapshot(&valid.id).unwrap();
        assert_eq!(valid_after.state, EditorAnnotationState::None);
        assert_eq!(valid_after.source, b"valid-new");

        let invalid = library
            .import_data_with_annotation_project(
                b"invalid-flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
                b"invalid-source",
                &annotation_document("invalid"),
            )
            .unwrap();
        library
            .replace_data(b"external-invalid", &invalid.id)
            .unwrap();
        let invalid_snapshot = library.load_editor_snapshot(&invalid.id).unwrap();
        assert_eq!(invalid_snapshot.state, EditorAnnotationState::Invalid);
        library
            .save_editor_snapshot(
                &invalid.id,
                &invalid_snapshot.revision_sha256,
                b"invalid-new",
                None,
            )
            .unwrap();
        let invalid_after = library.load_editor_snapshot(&invalid.id).unwrap();
        assert_eq!(invalid_after.state, EditorAnnotationState::None);
        assert_eq!(invalid_after.source, b"invalid-new");
    }

    #[test]
    fn legacy_first_save_snapshots_source_and_later_saves_keep_it_immutable() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(
                b"legacy-flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
            )
            .unwrap();
        assert!(library
            .load_annotation_project(&asset.id)
            .unwrap()
            .is_none());

        library
            .save_annotation_project(&asset.id, b"rendered-one", &annotation_document("one"))
            .unwrap();
        let first = library.load_annotation_project(&asset.id).unwrap().unwrap();
        assert_eq!(std::fs::read(&first.source_url).unwrap(), b"legacy-flat");
        assert_eq!(first.document, annotation_document("one"));

        library
            .save_annotation_project(&asset.id, b"rendered-two", &annotation_document("two"))
            .unwrap();
        let second = library.load_annotation_project(&asset.id).unwrap().unwrap();
        assert_eq!(std::fs::read(&second.source_url).unwrap(), b"legacy-flat");
        assert_eq!(second.document, annotation_document("two"));
        assert_eq!(
            std::fs::read(library.asset_url(&asset)).unwrap(),
            b"rendered-two"
        );
    }

    #[test]
    fn stale_or_incomplete_projects_fail_closed_and_can_be_cleared() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(
                b"flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
            )
            .unwrap();
        save_test_project(&library, &asset, "attached");

        library
            .replace_data(b"external-replacement", &asset.id)
            .unwrap();
        assert!(matches!(
            library.load_annotation_project(&asset.id),
            Err(AssetLibraryError::StaleAnnotationProject)
        ));
        assert!(matches!(
            library.save_annotation_project(
                &asset.id,
                b"new-render",
                &annotation_document("must-not-apply")
            ),
            Err(AssetLibraryError::StaleAnnotationProject)
        ));

        library.clear_annotation_project(&asset.id).unwrap();
        assert!(library
            .load_annotation_project(&asset.id)
            .unwrap()
            .is_none());
        library
            .save_annotation_project(&asset.id, b"new-render", &annotation_document("fresh"))
            .unwrap();
        let fresh = library.load_annotation_project(&asset.id).unwrap().unwrap();
        assert_eq!(
            std::fs::read(&fresh.source_url).unwrap(),
            b"external-replacement"
        );

        std::fs::remove_file(&fresh.source_url).unwrap();
        assert!(matches!(
            library.load_annotation_project(&asset.id),
            Err(AssetLibraryError::IncompleteAnnotationProject)
        ));
    }

    #[test]
    fn corrupt_projects_are_reported_and_explicit_clear_recovers() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(b"flat", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        save_test_project(&library, &asset, "corrupt");
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();
        std::fs::write(&project.document_url, b"{broken").unwrap();

        assert!(matches!(
            library.load_annotation_project(&asset.id),
            Err(AssetLibraryError::CorruptAnnotationProject(_))
        ));
        library.clear_annotation_project(&asset.id).unwrap();
        assert!(library
            .load_annotation_project(&asset.id)
            .unwrap()
            .is_none());
    }

    #[test]
    fn editor_cas_restores_all_files_after_invalid_project_write_failure() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(
                b"flat",
                CaptureKind::Image,
                "png",
                100,
                80,
                None,
                None,
                None,
            )
            .unwrap();
        save_test_project(&library, &asset, "old");
        library.replace_data(b"external-flat", &asset.id).unwrap();

        let (document_url, source_url) = library.annotation_project_urls(&asset);
        let asset_url = library.asset_url(&asset);
        let previous_document = std::fs::read(&document_url).unwrap();
        let previous_source = std::fs::read(&source_url).unwrap();
        let previous_rendered = std::fs::read(&asset_url).unwrap();
        let invalid = library.load_editor_snapshot(&asset.id).unwrap();
        assert_eq!(invalid.state, EditorAnnotationState::Invalid);
        library.annotation_replace_fail_at_write.set(Some(3));

        assert!(matches!(
            library.save_editor_snapshot(
                &asset.id,
                &invalid.revision_sha256,
                b"new-rendered",
                Some(&annotation_document("new"))
            ),
            Err(AssetLibraryError::Io(_))
        ));
        library.annotation_replace_fail_at_write.set(None);
        assert_eq!(std::fs::read(document_url).unwrap(), previous_document);
        assert_eq!(std::fs::read(source_url).unwrap(), previous_source);
        assert_eq!(std::fs::read(asset_url).unwrap(), previous_rendered);
        assert!(matches!(
            library.load_annotation_project(&asset.id),
            Err(AssetLibraryError::StaleAnnotationProject)
        ));
    }

    #[test]
    fn annotation_projects_reject_non_image_assets_before_writing_files() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();

        assert!(matches!(
            library.import_data_with_annotation_project(
                b"video",
                CaptureKind::Video,
                "mp4",
                1,
                1,
                Some(1.0),
                None,
                None,
                b"source",
                &annotation_document("video"),
            ),
            Err(AssetLibraryError::UnsupportedAnnotationAsset)
        ));
        assert!(library.index.is_empty());
        assert_eq!(std::fs::read_dir(root.join("Assets")).unwrap().count(), 0);
        assert_eq!(
            std::fs::read_dir(root.join("Annotations")).unwrap().count(),
            0
        );
    }

    #[test]
    fn annotated_import_rolls_back_all_files_when_index_persistence_fails() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let blocked_index = root.join("blocked-index");
        std::fs::create_dir(&blocked_index).unwrap();
        library.index_url = blocked_index;

        assert!(matches!(
            library.import_data_with_annotation_project(
                b"flat",
                CaptureKind::Image,
                "png",
                1,
                1,
                None,
                None,
                None,
                b"clean",
                &annotation_document("rollback"),
            ),
            Err(AssetLibraryError::Io(_))
        ));
        assert!(library.index.is_empty());
        assert_eq!(std::fs::read_dir(root.join("Assets")).unwrap().count(), 0);
        assert_eq!(
            std::fs::read_dir(root.join("Annotations")).unwrap().count(),
            0
        );
    }

    #[test]
    fn rejects_invalid_extensions() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        assert!(matches!(
            library.import_data(b"x", CaptureKind::Image, "../evil", 1, 1, None, None, None),
            Err(AssetLibraryError::InvalidFilename)
        ));
    }

    #[test]
    fn trash_restore_and_permanent_delete() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(b"x", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        save_test_project(&library, &asset, "trash");
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();

        library.move_to_trash(&asset.id).unwrap();
        assert!(library.all_assets(false).is_empty());
        assert_eq!(library.all_assets(true).len(), 1);
        assert!(project.document_url.exists());
        assert!(project.source_url.exists());

        library.restore(&asset.id).unwrap();
        assert_eq!(library.all_assets(false).len(), 1);
        // Restored captures leave Trash: all_assets(true) must not include
        // them (regression: the filter used `include_trashed || trashed.is_none()`
        // which was always true for the Trash view, so restored captures kept
        // appearing in both Library and Trash).
        assert!(library.all_assets(true).is_empty());
        assert_eq!(
            library
                .load_annotation_project(&asset.id)
                .unwrap()
                .unwrap()
                .document,
            annotation_document("trash")
        );

        library.move_to_trash(&asset.id).unwrap();
        library.permanently_delete(&asset.id).unwrap();
        assert!(library.all_assets(true).is_empty());
        assert!(!library.asset_url(&asset).exists());
        assert!(!project.document_url.exists());
        assert!(!project.source_url.exists());
    }

    #[test]
    fn direct_permanent_deletion_preserves_other_library_and_trash_assets() {
        for batch in [false, true] {
            let (_dir, root) = temp_root();
            let mut library = AssetLibrary::open(root.clone()).unwrap();
            let assets = import_test_assets(&mut library, 4);
            library.move_to_trash(&assets[3].id).unwrap();
            let count = if batch { 2 } else { 1 };
            let selected = &assets[..count];
            for asset in selected {
                save_test_project(&library, asset, "direct-delete");
            }
            let projects: Vec<_> = selected
                .iter()
                .map(|asset| library.load_annotation_project(&asset.id).unwrap().unwrap())
                .collect();
            library.persist_count.set(0);
            if batch {
                let ids: Vec<_> = selected.iter().map(|asset| asset.id).collect();
                library.batch_permanently_delete(&ids).unwrap();
            } else {
                library.permanently_delete(&selected[0].id).unwrap();
            }
            assert_eq!(library.persist_count.get(), 1);
            for asset in selected {
                assert!(library.asset_by_id(&asset.id).is_none());
                assert!(!library.asset_url(asset).exists());
            }
            for project in projects {
                assert!(!project.document_url.exists());
                assert!(!project.source_url.exists());
            }
            let reopened = AssetLibrary::open(root).unwrap();
            assert_eq!(reopened.all_assets(false).len(), 3 - count);
            assert_eq!(reopened.all_assets(true).len(), 1);
            for asset in &assets[count..] {
                assert!(reopened.asset_by_id(&asset.id).is_some());
                assert!(reopened.asset_url(asset).exists());
            }
        }
    }

    #[test]
    fn permanent_delete_keeps_index_and_file_when_persist_fails() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data(b"kept", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        save_test_project(&library, &asset, "kept");
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();
        library.move_to_trash(&asset.id).unwrap();
        let asset_path = library.asset_url(&asset);

        let blocked_index = root.join("blocked-index");
        std::fs::create_dir(&blocked_index).unwrap();
        library.index_url = blocked_index;

        assert!(matches!(
            library.permanently_delete(&asset.id),
            Err(AssetLibraryError::Io(_))
        ));
        assert!(library.asset_by_id(&asset.id).is_some());
        assert!(asset_path.exists());
        assert!(project.document_url.exists());
        assert!(project.source_url.exists());

        let reopened = AssetLibrary::open(root).unwrap();
        assert!(reopened.asset_by_id(&asset.id).is_some());
        assert!(reopened.asset_url(&asset).exists());
    }

    #[test]
    fn asset_tag_batches_merge_with_current_metadata_and_preserve_other_tags() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let assets = import_test_assets(&mut library, 3);
        let [source, first, second] = [assets[0].id, assets[1].id, assets[2].id];
        library.set_tags(vec!["Project".into()], &source).unwrap();
        library
            .set_tags(vec!["Keep".into(), "Ä".into(), "ä".into()], &first)
            .unwrap();
        library.set_tags(vec!["PROJECT".into()], &second).unwrap();
        let files = assets
            .iter()
            .map(|asset| std::fs::read(library.asset_url(asset)).unwrap())
            .collect::<Vec<_>>();

        library.persist_count.set(0);
        let selection = [first, second, first];
        let updated = library
            .edit_asset_tags(&selection, " project ", AssetTagAction::AddExisting, false)
            .unwrap();
        assert_eq!(updated.len(), 2);
        assert_eq!(library.persist_count.get(), 1);
        assert_eq!(
            library.asset_by_id(&first).unwrap().tags,
            ["Keep", "Ä", "ä", "Project"]
        );
        assert_eq!(library.asset_by_id(&second).unwrap().tags, ["PROJECT"]);

        library
            .edit_asset_tags(&selection, "PROJECT", AssetTagAction::AddExisting, false)
            .unwrap();
        assert_eq!(library.persist_count.get(), 1, "duplicate drops do not write");
        // A single-card edit can commit between opening the batch UI and
        // applying its action. Only the named tag is removed from each asset.
        library
            .edit_asset_tags(&[second], " Latest ", AssetTagAction::Add, false)
            .unwrap();
        library
            .edit_asset_tags(&selection, "PROJECT", AssetTagAction::Remove, false)
            .unwrap();
        assert_eq!(library.persist_count.get(), 3);
        library
            .edit_asset_tags(&selection, "PROJECT", AssetTagAction::Remove, false)
            .unwrap();
        assert_eq!(library.persist_count.get(), 3, "removal is retryable");

        let reopened = AssetLibrary::open(root).unwrap();
        assert_eq!(reopened.asset_by_id(&first).unwrap().tags, ["Keep", "Ä", "ä"]);
        assert_eq!(reopened.asset_by_id(&second).unwrap().tags, ["Latest"]);
        assert_eq!(reopened.asset_by_id(&source).unwrap().tags, ["Project"]);
        for (asset, original) in assets.iter().zip(files) {
            assert_eq!(std::fs::read(reopened.asset_url(asset)).unwrap(), original);
        }
    }

    #[test]
    fn asset_tag_batches_reject_stale_targets_and_keep_index_on_failure() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let assets = import_test_assets(&mut library, 3);
        let [first, second, trashed] = [assets[0].id, assets[1].id, assets[2].id];
        library.set_tags(vec!["Shared".into()], &first).unwrap();
        library.set_tags(vec!["Shared".into()], &second).unwrap();
        library.set_tags(vec!["Old".into()], &trashed).unwrap();
        library.move_to_trash(&trashed).unwrap();
        let original = std::fs::read(&library.index_url).unwrap();
        library.persist_count.set(0);
        assert!(matches!(
            library.edit_asset_tags(&[first, second], "Old", AssetTagAction::AddExisting, false),
            Err(AssetLibraryError::TagNotFound)
        ));
        assert!(matches!(
            library.edit_asset_tags(&[first, second], "  ", AssetTagAction::Add, false),
            Err(AssetLibraryError::InvalidTagName)
        ));
        for stale in [trashed, uuid::Uuid::new_v4()] {
            assert!(matches!(
                library.edit_asset_tags(&[first, stale], "Shared", AssetTagAction::Remove, false),
                Err(AssetLibraryError::AssetNotFound)
            ));
        }
        assert_eq!(library.persist_count.get(), 0);

        library.persist_fail.set(true);
        assert!(matches!(
            library.edit_asset_tags(&[first, second], "Shared", AssetTagAction::Remove, false),
            Err(AssetLibraryError::Io(_))
        ));
        assert_eq!(std::fs::read(&library.index_url).unwrap(), original);
        for id in [first, second] {
            assert_eq!(library.asset_by_id(&id).unwrap().tags, ["Shared"]);
        }
        library.persist_fail.set(false);
        library
            .edit_asset_tags(&[trashed], "Old", AssetTagAction::Remove, true)
            .unwrap();
        assert!(library.asset_by_id(&trashed).unwrap().tags.is_empty());
    }

    #[test]
    fn batch_mutations_persist_once_for_multiple_assets() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let assets = import_test_assets(&mut library, 3);
        let ids = assets.iter().map(|asset| asset.id).collect::<Vec<_>>();
        for (index, asset) in assets.iter().enumerate() {
            save_test_project(&library, asset, &format!("batch-{index}"));
        }
        let projects = ids
            .iter()
            .map(|id| library.load_annotation_project(id).unwrap().unwrap())
            .collect::<Vec<_>>();

        library.persist_count.set(0);
        library.batch_move_to_trash(&ids).unwrap();
        assert_eq!(library.persist_count.get(), 1);
        assert!(ids
            .iter()
            .all(|id| library.asset_by_id(id).unwrap().trashed_at.is_some()));
        assert!(projects
            .iter()
            .all(|project| project.document_url.exists() && project.source_url.exists()));

        library.persist_count.set(0);
        library.batch_restore(&ids).unwrap();
        assert_eq!(library.persist_count.get(), 1);
        assert!(ids
            .iter()
            .all(|id| library.asset_by_id(id).unwrap().trashed_at.is_none()));

        library.persist_count.set(0);
        library.batch_set_favorite(true, &ids).unwrap();
        assert_eq!(library.persist_count.get(), 1);
        assert!(ids
            .iter()
            .all(|id| library.asset_by_id(id).unwrap().is_favorite));

        library.persist_count.set(0);
        library.batch_permanently_delete(&ids).unwrap();
        assert_eq!(library.persist_count.get(), 1);
        assert!(ids.iter().all(|id| library.asset_by_id(id).is_none()));
        assert!(assets
            .iter()
            .all(|asset| !library.asset_url(asset).exists()));
        assert!(projects
            .iter()
            .all(|project| !project.document_url.exists() && !project.source_url.exists()));
    }

    #[test]
    fn batch_validation_failure_has_no_partial_mutation_or_persist() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let assets = import_test_assets(&mut library, 2);
        let missing = uuid::Uuid::new_v4();
        let ids = vec![assets[0].id, missing, assets[1].id];

        library.persist_count.set(0);
        assert!(matches!(
            library.batch_move_to_trash(&ids),
            Err(AssetLibraryError::AssetNotFound)
        ));
        assert_eq!(library.persist_count.get(), 0);
        assert!(assets.iter().all(|asset| library
            .asset_by_id(&asset.id)
            .unwrap()
            .trashed_at
            .is_none()));

        assert!(matches!(
            library.batch_set_favorite(true, &ids),
            Err(AssetLibraryError::AssetNotFound)
        ));
        assert_eq!(library.persist_count.get(), 0);
        assert!(assets
            .iter()
            .all(|asset| !library.asset_by_id(&asset.id).unwrap().is_favorite));

        for asset in &assets {
            library.move_to_trash(&asset.id).unwrap();
        }
        library.persist_count.set(0);
        assert!(matches!(
            library.batch_restore(&ids),
            Err(AssetLibraryError::AssetNotFound)
        ));
        assert_eq!(library.persist_count.get(), 0);
        assert!(assets.iter().all(|asset| library
            .asset_by_id(&asset.id)
            .unwrap()
            .trashed_at
            .is_some()));

        assert!(matches!(
            library.batch_permanently_delete(&ids),
            Err(AssetLibraryError::AssetNotFound)
        ));
        assert_eq!(library.persist_count.get(), 0);
        assert!(assets
            .iter()
            .all(|asset| library.asset_by_id(&asset.id).is_some()));
        assert!(assets.iter().all(|asset| library.asset_url(asset).exists()));
    }

    #[test]
    fn batch_validation_deduplicates_ids_and_keeps_empty_batches_unchanged() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let assets = import_test_assets(&mut library, 3);
        let first = assets[0].id;
        let last = assets[2].id;
        let ids = [last, first, last, first];

        library.persist_count.set(0);
        library.batch_set_favorite(true, &ids).unwrap();
        assert_eq!(library.persist_count.get(), 1);
        assert!(library.asset_by_id(&first).unwrap().is_favorite);
        assert!(!library.asset_by_id(&assets[1].id).unwrap().is_favorite);
        assert!(library.asset_by_id(&last).unwrap().is_favorite);
        let before = std::fs::read(root.join("library.json")).unwrap();

        library.persist_count.set(0);
        library.batch_set_favorite(false, &[]).unwrap();
        library.batch_move_to_trash(&[]).unwrap();
        library.batch_restore(&[]).unwrap();
        library.batch_permanently_delete(&[]).unwrap();
        assert_eq!(library.persist_count.get(), 0);
        assert_eq!(std::fs::read(root.join("library.json")).unwrap(), before);

        let missing = uuid::Uuid::new_v4();
        assert!(matches!(
            library.batch_move_to_trash(&[first, first, missing]),
            Err(AssetLibraryError::AssetNotFound)
        ));
        assert_eq!(library.persist_count.get(), 0);
        assert_eq!(std::fs::read(root.join("library.json")).unwrap(), before);
        assert!(library.all_assets(true).is_empty());
    }

    #[test]
    fn batch_persist_failure_keeps_memory_disk_and_files() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let assets = import_test_assets(&mut library, 2);
        let ids = assets.iter().map(|asset| asset.id).collect::<Vec<_>>();

        let blocked_index = root.join("blocked-index");
        std::fs::create_dir(&blocked_index).unwrap();
        library.index_url = blocked_index;

        library.persist_count.set(0);
        assert!(matches!(
            library.batch_move_to_trash(&ids),
            Err(AssetLibraryError::Io(_))
        ));
        assert_eq!(library.persist_count.get(), 1);
        assert!(assets.iter().all(|asset| library
            .asset_by_id(&asset.id)
            .unwrap()
            .trashed_at
            .is_none()));

        library.persist_count.set(0);
        assert!(matches!(
            library.batch_permanently_delete(&ids),
            Err(AssetLibraryError::Io(_))
        ));
        assert_eq!(library.persist_count.get(), 1);
        assert!(assets
            .iter()
            .all(|asset| library.asset_by_id(&asset.id).is_some()));
        assert!(assets.iter().all(|asset| library.asset_url(asset).exists()));

        let reopened = AssetLibrary::open(root).unwrap();
        assert!(assets
            .iter()
            .all(|asset| reopened.asset_by_id(&asset.id).is_some()));
    }

    #[test]
    fn batch_delete_reports_cleanup_failure_after_committing_index() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let assets = import_test_assets(&mut library, 2);
        let ids = assets.iter().map(|asset| asset.id).collect::<Vec<_>>();
        library.batch_move_to_trash(&ids).unwrap();

        let blocked_asset_path = library.asset_url(&assets[0]);
        std::fs::remove_file(&blocked_asset_path).unwrap();
        std::fs::create_dir(&blocked_asset_path).unwrap();

        library.persist_count.set(0);
        assert!(matches!(
            library.batch_permanently_delete(&ids),
            Err(AssetLibraryError::CleanupFailed { failed_files: 1 })
        ));
        assert_eq!(library.persist_count.get(), 1);
        assert!(ids.iter().all(|id| library.asset_by_id(id).is_none()));
        assert!(blocked_asset_path.is_dir());
        assert!(!library.asset_url(&assets[1]).exists());

        let reopened = AssetLibrary::open(root).unwrap();
        assert!(ids.iter().all(|id| reopened.asset_by_id(id).is_none()));
    }

    #[test]
    fn permanent_delete_reports_annotation_cleanup_failure_after_committing_index() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data(b"flat", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        save_test_project(&library, &asset, "single-cleanup");
        let project = library.load_annotation_project(&asset.id).unwrap().unwrap();
        library.move_to_trash(&asset.id).unwrap();
        std::fs::remove_file(&project.source_url).unwrap();
        std::fs::create_dir(&project.source_url).unwrap();

        assert!(matches!(
            library.permanently_delete(&asset.id),
            Err(AssetLibraryError::CleanupFailed { failed_files: 1 })
        ));
        assert!(library.asset_by_id(&asset.id).is_none());
        assert!(!library.asset_url(&asset).exists());
        assert!(!project.document_url.exists());
        assert!(project.source_url.is_dir());

        let reopened = AssetLibrary::open(root).unwrap();
        assert!(reopened.asset_by_id(&asset.id).is_none());
    }

    #[test]
    fn all_assets_splits_trashed_from_active() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let active = library
            .import_data(b"a", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        let trashed = library
            .import_data(b"t", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        library.move_to_trash(&trashed.id).unwrap();

        let active_ids: Vec<_> = library
            .all_assets(false)
            .into_iter()
            .map(|a| a.id)
            .collect();
        let trashed_ids: Vec<_> = library.all_assets(true).into_iter().map(|a| a.id).collect();

        assert_eq!(active_ids, vec![active.id]);
        assert_eq!(trashed_ids, vec![trashed.id]);
        assert!(!trashed_ids.contains(&active.id));
    }

    #[test]
    fn empty_trash_removes_only_trashed() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let kept = library
            .import_data(b"k", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        let gone = library
            .import_data(b"g", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        save_test_project(&library, &gone, "empty-trash");
        let gone_project = library.load_annotation_project(&gone.id).unwrap().unwrap();
        library.move_to_trash(&gone.id).unwrap();

        library.empty_trash().unwrap();
        // Only the active capture remains; the trashed one was purged and
        // must not appear in the Trash view.
        assert!(library.all_assets(true).is_empty());
        assert_eq!(library.all_assets(false).len(), 1);
        assert_eq!(library.all_assets(false)[0].id, kept.id);
        assert!(!gone_project.document_url.exists());
        assert!(!gone_project.source_url.exists());
    }

    #[test]
    fn empty_trash_keeps_index_and_files_when_persist_fails() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let active = library
            .import_data(b"active", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        let trashed = library
            .import_data(
                b"trashed",
                CaptureKind::Image,
                "png",
                1,
                1,
                None,
                None,
                None,
            )
            .unwrap();
        save_test_project(&library, &trashed, "persist-failure");
        let trashed_project = library
            .load_annotation_project(&trashed.id)
            .unwrap()
            .unwrap();
        library.move_to_trash(&trashed.id).unwrap();
        let active_path = library.asset_url(&active);
        let trashed_path = library.asset_url(&trashed);

        let blocked_index = root.join("blocked-index");
        std::fs::create_dir(&blocked_index).unwrap();
        library.index_url = blocked_index;

        assert!(matches!(
            library.empty_trash(),
            Err(AssetLibraryError::Io(_))
        ));
        assert_eq!(library.all_assets(false)[0].id, active.id);
        assert_eq!(library.all_assets(true)[0].id, trashed.id);
        assert!(active_path.exists());
        assert!(trashed_path.exists());
        assert!(trashed_project.document_url.exists());
        assert!(trashed_project.source_url.exists());

        let reopened = AssetLibrary::open(root).unwrap();
        assert!(reopened.asset_by_id(&active.id).is_some());
        assert!(reopened.asset_by_id(&trashed.id).is_some());
        assert!(reopened.asset_url(&active).exists());
        assert!(reopened.asset_url(&trashed).exists());
    }

    #[test]
    fn empty_trash_reports_annotation_cleanup_failure_after_committing_index() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let active = library
            .import_data(b"active", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        let trashed = library
            .import_data(
                b"trashed",
                CaptureKind::Image,
                "png",
                1,
                1,
                None,
                None,
                None,
            )
            .unwrap();
        save_test_project(&library, &trashed, "empty-cleanup");
        let project = library
            .load_annotation_project(&trashed.id)
            .unwrap()
            .unwrap();
        library.move_to_trash(&trashed.id).unwrap();
        std::fs::remove_file(&project.source_url).unwrap();
        std::fs::create_dir(&project.source_url).unwrap();

        assert!(matches!(
            library.empty_trash(),
            Err(AssetLibraryError::CleanupFailed { failed_files: 1 })
        ));
        assert_eq!(library.all_assets(false)[0].id, active.id);
        assert!(library.all_assets(true).is_empty());
        assert!(!library.asset_url(&trashed).exists());
        assert!(!project.document_url.exists());
        assert!(project.source_url.is_dir());

        let reopened = AssetLibrary::open(root).unwrap();
        assert_eq!(reopened.all_assets(false)[0].id, active.id);
        assert!(reopened.all_assets(true).is_empty());
    }

    #[test]
    fn search_matches_swift_fields() {
        let (_dir, root) = temp_root();
        let mut library = AssetLibrary::open(root).unwrap();
        let asset = library
            .import_data(
                b"x",
                CaptureKind::Image,
                "png",
                1,
                1,
                None,
                Some("Safari".into()),
                None,
            )
            .unwrap();
        assert_eq!(library.search("safari", false).len(), 1);
        assert_eq!(library.search("png", false).len(), 1);
        assert!(library.search("nomatch", false).is_empty());
        assert_eq!(library.search("", false).len(), 1);
        assert_eq!(library.search("", false)[0].id, asset.id);
    }

    #[test]
    fn index_round_trips_with_corrupt_fallback() {
        let (_dir, root) = temp_root();
        {
            let mut library = AssetLibrary::open(root.clone()).unwrap();
            library
                .import_data(
                    b"x",
                    CaptureKind::Video,
                    "mp4",
                    1920,
                    1080,
                    Some(3.5),
                    None,
                    None,
                )
                .unwrap();
        }
        let reloaded = AssetLibrary::open(root.clone()).unwrap();
        assert_eq!(reloaded.all_assets(false).len(), 1);
        assert_eq!(reloaded.all_assets(false)[0].duration, Some(3.5));

        std::fs::write(root.join("library.json"), "{broken").unwrap();
        assert!(matches!(
            AssetLibrary::open(root),
            Err(AssetLibraryError::CorruptIndex(_))
        ));
    }

    #[test]
    fn filenames_use_local_timestamp_and_lowercase_uuid() {
        let asset = AssetLibrary::make_asset(
            CaptureKind::Image,
            "png",
            1,
            1,
            None,
            None,
            1_700_000_000_000.0,
        );
        assert_eq!(
            asset.filename.len(),
            "20231114-221320-xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx.png".len()
        );
        assert!(asset.filename.ends_with(".png"));
        let uuid_part = asset
            .filename
            .strip_suffix(".png")
            .unwrap()
            .rsplit('-')
            .take(5)
            .collect::<Vec<_>>()
            .join("-");
        assert!(uuid_part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    }
}
