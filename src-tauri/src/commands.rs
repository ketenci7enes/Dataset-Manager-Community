use crate::{
    converter, formats, mixer, organizer, splitter, workspace,
};
use crate::formats::unified::UnifiedDataset;
use crate::types::*;
use base64::{engine::general_purpose, Engine as _};
use image::{DynamicImage, ImageOutputFormat};
use parking_lot::Mutex;
use rayon::prelude::*;
use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use tauri::{command, Emitter, Manager};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct QualityCacheKey {
    cleaned_path: String,
    file_size: u64,
    mtime_secs: u64,
    bbox_signature: u64,
}

#[derive(Debug, Clone)]
struct CachedImageQuality {
    signature: crate::quality::VisualSignature,
    sharpness: f64,
}

const MAX_QUALITY_CACHE_ENTRIES: usize = 100_000;

#[derive(Default)]
struct DatasetCache {
    data: Option<UnifiedDataset>,
    revision: u64,
}

impl DatasetCache {
    fn begin_scan(&mut self) -> u64 {
        self.revision += 1;
        self.data = None;
        self.revision
    }

    fn publish(&mut self, revision: u64, dataset: &UnifiedDataset) -> Result<(), String> {
        if revision != self.revision {
            return Err(crate::errors::coded("cancelled", "Active dataset changed"));
        }
        self.data = Some(dataset.clone());
        self.revision += 1;
        Ok(())
    }

    fn edit<T>(&mut self, update: impl FnOnce(&mut UnifiedDataset) -> Result<T, String>) -> Result<T, String> {
        let dataset = self.data.as_mut().ok_or_else(|| "No active dataset loaded in memory".to_string())?;
        let result = update(dataset)?;
        self.revision += 1;
        Ok(result)
    }
}

lazy_static::lazy_static! {
    static ref OPERATION_HISTORY: Arc<Mutex<Vec<OperationLog>>> = Arc::new(Mutex::new(Vec::new()));
    static ref LAST_DATASET: Mutex<DatasetCache> = Mutex::new(DatasetCache::default());
    static ref QUALITY_CACHE: Mutex<HashMap<QualityCacheKey, CachedImageQuality>> =
        Mutex::new(HashMap::new());
    static ref QUALITY_POOL: Option<rayon::ThreadPool> = {
        let workers = (std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            / 2)
        .clamp(2, 4);
        rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .thread_name(|idx| format!("quality-worker-{idx}"))
            .build()
            .ok()
    };
}

fn add_to_history(log: OperationLog) {
    OPERATION_HISTORY.lock().push(log);
}

fn resolve_dataset(provided: Option<UnifiedDataset>) -> Result<UnifiedDataset, String> {
    provided
        .or_else(|| LAST_DATASET.lock().data.clone())
        .ok_or_else(|| "No active dataset loaded in memory".to_string())
}

#[command]
pub async fn pick_workspace() -> Result<WorkspaceInfo, String> {
    Err("Use frontend dialog to pick folder".to_string())
}

#[command]
pub async fn detect_workspace_format(path: String) -> Result<DetectedFormat, String> {
    workspace::detector::detect_format(&std::path::PathBuf::from(path))
        .map_err(|e| e.to_string())
}

fn map_anyhow_error(err: anyhow::Error, ctx: &str, default_code: &str) -> String {
    match err.downcast::<std::io::Error>() {
        Ok(io_err) => crate::errors::from_io(io_err, ctx),
        Err(other) => {
            let msg = other.to_string();
            let lower = msg.to_ascii_lowercase();
            let code = if lower.contains("not found") || lower.contains("does not exist") {
                "path_not_found"
            } else if lower.contains("permission denied") || lower.contains("access is denied") {
                "permission_denied"
            } else if lower.contains("cancelled") {
                "cancelled"
            } else if lower.contains("unknown dataset format") {
                "unknown_format"
            } else {
                default_code
            };
            crate::errors::coded(code, msg)
        }
    }
}

#[command]
pub async fn prepare_workspace(path: String) -> Result<PrepareWorkspaceResult, String> {
    let input = PathBuf::from(path);
    let (resolved, detected_format, extracted_from_archive, display_name) =
        tokio::task::spawn_blocking(move || workspace::detector::prepare_workspace_path(&input))
            .await
            .map_err(|e| crate::errors::coded("io_error", e))?
            .map_err(|e| map_anyhow_error(e, "prepare_workspace", "workspace_error"))?;
    Ok(PrepareWorkspaceResult {
        resolved_path: resolved.to_string_lossy().to_string(),
        detected_format,
        extracted_from_archive,
        display_name,
    })
}

#[command]
pub async fn scan_workspace(window: tauri::Window, path: String, options: Option<ScanOptions>) -> Result<UnifiedDataset, String> {
    let opts = options.clone().unwrap_or_default();
    let emit_progress = opts.emit_progress.unwrap_or(false);
    let cache_full = opts.offset.is_none() && opts.limit.is_none();
    let revision = cache_full.then(|| LAST_DATASET.lock().begin_scan());

    if emit_progress {
        let _ = window.emit("scan-progress", serde_json::json!({
            "current": 0,
            "total": 100,
            "stage": "detecting",
        }));
    }

    let path_buf = PathBuf::from(path);
    let result = tokio::task::spawn_blocking(move || {
        workspace::scanner::scan_workspace(&path_buf, options)
    })
    .await
    .map_err(|e| crate::errors::coded("io_error", e))?
    .map_err(|e| map_anyhow_error(e, "scan_workspace", "scan_failed"))?;

    if let Some(revision) = revision {
        LAST_DATASET.lock().publish(revision, &result)?;
    }

    if emit_progress {
        let _ = window.emit("scan-progress", serde_json::json!({
            "current": 100,
            "total": 100,
            "stage": "complete",
        }));
        let _ = window.emit("scan-complete", serde_json::json!({
            "total_images": result.images.len(),
            "total_annotations": result.info.total_annotations,
            "total_classes": result.categories.len(),
        }));
    }

    Ok(result)
}

#[command]
pub async fn convert_format(
    app: tauri::AppHandle,
    source: Option<UnifiedDataset>,
    target_format: DetectedFormat,
    options: ConvertOptions,
) -> Result<OperationResult, String> {
    let source = resolve_dataset(source)?;
    let output_dir = match options.output_dir.as_ref().filter(|s| !s.trim().is_empty()) {
        Some(dir) => dir.clone(),
        None => std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join("exports")
            .to_string_lossy()
            .to_string(),
    };

    let source_root = source.info.path.clone();
    let dir_existed = Path::new(&output_dir).exists();
    let result = tokio::task::spawn_blocking(move || {
        let _job_guard = crate::jobs::start_job();
        let emitter = crate::jobs::make_throttled_emitter(app, "convert");
        converter::pipeline::convert_dataset_with_progress(
            source,
            target_format,
            output_dir,
            options,
            Some(&emitter),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    add_to_history(OperationLog {
        id: uuid::Uuid::new_v4().to_string(),
        operation_type: "convert_format".to_string(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        description: format!("Converted dataset to {:?}", result.format),
        reversible: !dir_existed || Path::new(&result.output_path).is_file(),
        data: serde_json::json!({ "output_path": result.output_path, "source_path": source_root }),
    });

    Ok(OperationResult {
        success: true,
        message: "Conversion completed successfully".to_string(),
        output_path: Some(result.output_path),
        affected_files: Some(result.affected_files),
        split_info: None,
    })
}

#[command]
pub async fn export_label_studio(
    dataset: Option<UnifiedDataset>,
    config: LSExportConfig,
) -> Result<String, String> {
    let dataset = resolve_dataset(dataset)?;
    let source_root = dataset.info.path.clone();
    let output_path = tokio::task::spawn_blocking(move || {
        formats::label_studio::export_label_studio(dataset, config)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    add_to_history(OperationLog {
        id: uuid::Uuid::new_v4().to_string(),
        operation_type: "export_label_studio".to_string(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        description: "Exported dataset to Label Studio format".to_string(),
        reversible: true,
        data: serde_json::json!({ "output_path": output_path, "source_path": source_root }),
    });

    Ok(output_path)
}

#[command]
pub async fn organize_files(
    app: tauri::AppHandle,
    dataset: Option<UnifiedDataset>,
    config: OrganizeConfig,
) -> Result<OperationResult, String> {
    let dataset = resolve_dataset(dataset)?;
    let config_dry_run = config.dry_run;
    let source_root = dataset.info.path.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _job_guard = crate::jobs::start_job();
        let emitter = crate::jobs::make_throttled_emitter(app, "organize");
        organizer::renamer::organize_dataset_with_progress(dataset, config, Some(&emitter))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    if !config_dry_run {
        add_to_history(OperationLog {
            id: uuid::Uuid::new_v4().to_string(),
            operation_type: "organize_files".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            description: "Organized dataset files".to_string(),
            reversible: true,
            data: serde_json::json!({
                "output_path": result.output_path,
                "source_path": source_root,
                "mappings": result.mappings
            }),
        });
    }

    let message = if config_dry_run {
        format!("Dry run completed. {} files would be processed.", result.affected_files)
    } else if result.skipped_files > 0 {
        format!(
            "Organized {} files ({} skipped).",
            result.affected_files, result.skipped_files
        )
    } else {
        format!("Organized {} files successfully.", result.affected_files)
    };

    Ok(OperationResult {
        success: true,
        message,
        output_path: Some(result.output_path),
        affected_files: Some(result.affected_files),
        split_info: None,
    })
}

#[command]
pub async fn mix_datasets(
    app: tauri::AppHandle,
    sources: Vec<MixSource>,
    config: MixConfig,
) -> Result<OperationResult, String> {
    let first_source = sources.first().map(|s| s.path.clone()).unwrap_or_default();
    let result = tokio::task::spawn_blocking(move || {
        let _job_guard = crate::jobs::start_job();
        let emitter = crate::jobs::make_throttled_emitter(app, "mix");
        mixer::mixer::mix_datasets_with_progress(sources, config, Some(&emitter))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    add_to_history(OperationLog {
        id: uuid::Uuid::new_v4().to_string(),
        operation_type: "mix_datasets".to_string(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        description: "Mixed multiple datasets".to_string(),
        reversible: true,
        data: serde_json::json!({ "output_path": result.output_path, "source_path": first_source }),
    });

    Ok(OperationResult {
        success: true,
        message: "Datasets mixed successfully".to_string(),
        output_path: Some(result.output_path),
        affected_files: Some(result.affected_files),
        split_info: None,
    })
}

#[command]
pub async fn preview_augmentation(
    image_path: String,
    pipeline: AugmentPipeline,
) -> Result<Vec<String>, String> {
    crate::augment::pipeline::preview_augmentation(&image_path, pipeline)
        .map_err(|e| e.to_string())
}

#[command]
pub async fn run_augmentation(
    app: tauri::AppHandle,
    dataset: Option<UnifiedDataset>,
    pipeline: AugmentPipeline,
    output_dir: String,
) -> Result<OperationResult, String> {
    let dataset = resolve_dataset(dataset)?;
    let source_root = dataset.info.path.clone();
    let dir_existed = Path::new(&output_dir).exists();
    let result = tokio::task::spawn_blocking(move || {
        let _job_guard = crate::jobs::start_job();
        let emitter = crate::jobs::make_throttled_emitter(app, "augment");
        crate::augment::pipeline::run_augmentation_with_progress(
            dataset,
            pipeline,
            output_dir,
            Some(&emitter),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    add_to_history(OperationLog {
        id: uuid::Uuid::new_v4().to_string(),
        operation_type: "run_augmentation".to_string(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        description: "Applied augmentation pipeline".to_string(),
        reversible: !dir_existed,
        data: serde_json::json!({ "output_path": result.output_path, "source_path": source_root }),
    });

    Ok(OperationResult {
        success: true,
        message: "Augmentation completed".to_string(),
        output_path: Some(result.output_path),
        affected_files: Some(result.affected_files),
        split_info: None,
    })
}

#[command]
pub async fn split_dataset(
    app: tauri::AppHandle,
    dataset: Option<UnifiedDataset>,
    config: SplitConfig,
) -> Result<OperationResult, String> {
    let dataset = resolve_dataset(dataset)?;
    let source_root = dataset.info.path.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _job_guard = crate::jobs::start_job();
        let emitter = crate::jobs::make_throttled_emitter(app, "split");
        splitter::splitter::split_dataset_with_progress(dataset, config, Some(&emitter))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    add_to_history(OperationLog {
        id: uuid::Uuid::new_v4().to_string(),
        operation_type: "split_dataset".to_string(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        description: "Split dataset into train/val/test".to_string(),
        reversible: true,
        data: serde_json::json!({ "output_path": result.output_path, "source_path": source_root }),
    });

    Ok(OperationResult {
        success: true,
        message: "Dataset split completed".to_string(),
        output_path: Some(result.output_path),
        affected_files: Some(result.affected_files),
        split_info: Some(result.split_info),
    })
}

#[command]
pub async fn get_operation_history() -> Result<Vec<OperationLog>, String> {
    Ok(OPERATION_HISTORY.lock().clone())
}

#[command]
pub async fn undo_last_operation() -> Result<OperationResult, String> {
    let candidate = {
        let mut history = OPERATION_HISTORY.lock();
        let Some(last) = history.last() else {
            return Err("No operations to undo".to_string());
        };
        if !last.reversible {
            return Err("Operation is not reversible".to_string());
        }
        history.pop().unwrap()
    };

    let output_str = candidate
        .data
        .get("output_path")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing output_path in operation log".to_string())?;
    let source_str = candidate
        .data
        .get("source_path")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let target_path = Path::new(output_str);
    if !target_path.exists() {
        return Ok(OperationResult {
            success: true,
            message: format!("Output already removed: {}", output_str),
            output_path: Some(output_str.to_string()),
            affected_files: Some(0),
            split_info: None,
        });
    }

    if !source_str.is_empty() {
        if let (Ok(canon_out), Ok(canon_src)) = (target_path.canonicalize(), Path::new(source_str).canonicalize()) {
            if canon_out == canon_src {
                return Err("Refusing to remove source dataset directory".to_string());
            }
        }
    }

    if target_path.is_file() {
        std::fs::remove_file(target_path).map_err(|e| e.to_string())?;
    } else if target_path.is_dir() {
        std::fs::remove_dir_all(target_path).map_err(|e| e.to_string())?;
    }

    Ok(OperationResult {
        success: true,
        message: format!("Reverted {} ({})", candidate.operation_type, output_str),
        output_path: Some(output_str.to_string()),
        affected_files: None,
        split_info: None,
    })
}

fn build_cached_thumbnail(path_str: &str, size: u32, cache_dir: &Path) -> Result<String, String> {
    let clean = path_str.strip_prefix("file://").unwrap_or(path_str);
    let path = Path::new(clean);
    if !path.exists() {
        return Err("Image file not found".to_string());
    }

    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let file_len = meta.len();
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut hasher = DefaultHasher::new();
    path_str.hash(&mut hasher);
    file_len.hash(&mut hasher);
    mtime_secs.hash(&mut hasher);
    size.hash(&mut hasher);
    let cache_key = format!("{:016x}.jpg", hasher.finish());
    let cache_path = cache_dir.join(cache_key);

    if let Ok(bytes) = std::fs::read(&cache_path) {
        if !bytes.is_empty() {
            return Ok(format!(
                "data:image/jpeg;base64,{}",
                general_purpose::STANDARD.encode(&bytes)
            ));
        }
    }

    let img = image::io::Reader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let thumbnail = img.thumbnail(size, size);

    let mut buffer = Vec::new();
    DynamicImage::ImageRgb8(thumbnail.into_rgb8())
        .write_to(&mut Cursor::new(&mut buffer), ImageOutputFormat::Jpeg(80))
        .map_err(|e| e.to_string())?;

    let tmp_path = cache_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    if std::fs::write(&tmp_path, &buffer).is_ok() {
        let _ = std::fs::rename(&tmp_path, &cache_path);
        let _ = std::fs::remove_file(&tmp_path);
    }

    Ok(format!(
        "data:image/jpeg;base64,{}",
        general_purpose::STANDARD.encode(&buffer)
    ))
}

/// Largest thumbnail edge we render; bigger requests would upscale and can exhaust memory.
const MAX_THUMBNAIL_SIZE: u32 = 1024;

fn clamp_thumbnail_size(max_size: Option<u32>) -> u32 {
    max_size.unwrap_or(256).clamp(1, MAX_THUMBNAIL_SIZE)
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailCacheStats {
    pub bytes: u64,
    pub file_count: usize,
}

fn thumbnail_cache_dir(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .app_cache_dir()
        .map(|d| d.join("thumbs"))
        .unwrap_or_else(|_| std::env::temp_dir().join("dataset-manager-thumbs"))
}

fn thumbnail_cache_stats_in_dir(cache_dir: &Path) -> ThumbnailCacheStats {
    if !cache_dir.exists() {
        return ThumbnailCacheStats {
            bytes: 0,
            file_count: 0,
        };
    }
    let mut bytes = 0u64;
    let mut file_count = 0usize;
    for entry in walkdir::WalkDir::new(cache_dir)
        .into_iter()
        .filter_map(Result::ok)
    {
        if entry.file_type().is_file() {
            bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
            file_count += 1;
        }
    }
    ThumbnailCacheStats { bytes, file_count }
}

fn clear_thumbnail_cache_in_dir(cache_dir: &Path) -> Result<u64, String> {
    if !cache_dir.exists() {
        return Ok(0);
    }
    let mut freed = 0u64;
    for entry in walkdir::WalkDir::new(cache_dir)
        .into_iter()
        .filter_map(Result::ok)
    {
        if entry.file_type().is_file() {
            let file_len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(entry.path()).is_ok() {
                freed += file_len;
            }
        }
    }
    Ok(freed)
}

#[command]
pub async fn generate_thumbnail(
    app: tauri::AppHandle,
    image_path: String,
    max_size: Option<u32>,
) -> Result<String, String> {
    let size = clamp_thumbnail_size(max_size);
    let cache_dir = thumbnail_cache_dir(&app);
    tokio::task::spawn_blocking(move || {
        let _ = std::fs::create_dir_all(&cache_dir);
        build_cached_thumbnail(&image_path, size, &cache_dir)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[command]
pub async fn generate_thumbnails_batch(
    app: tauri::AppHandle,
    image_paths: Vec<String>,
    max_size: Option<u32>,
) -> Result<Vec<String>, String> {
    let size = clamp_thumbnail_size(max_size);
    let cache_dir = thumbnail_cache_dir(&app);
    tokio::task::spawn_blocking(move || {
        let _ = std::fs::create_dir_all(&cache_dir);
        image_paths
            .par_iter()
            .map(|path_str| build_cached_thumbnail(path_str, size, &cache_dir).unwrap_or_default())
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[command]
pub async fn get_thumbnail_cache_stats(
    app: tauri::AppHandle,
) -> Result<ThumbnailCacheStats, String> {
    let cache_dir = thumbnail_cache_dir(&app);
    tokio::task::spawn_blocking(move || Ok(thumbnail_cache_stats_in_dir(&cache_dir)))
        .await
        .map_err(|e| e.to_string())?
}

#[command]
pub async fn clear_thumbnail_cache(app: tauri::AppHandle) -> Result<u64, String> {
    let cache_dir = thumbnail_cache_dir(&app);
    tokio::task::spawn_blocking(move || clear_thumbnail_cache_in_dir(&cache_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[command]
pub async fn cancel_scan() -> Result<String, String> {
    crate::workspace::scanner::set_scan_cancelled(true);
    Ok("Scan cancellation requested".to_string())
}

#[command]
pub fn cancel_active_job() -> Result<(), String> {
    crate::jobs::cancel_job();
    crate::workspace::scanner::set_scan_cancelled(true);
    Ok(())
}

#[command]
pub fn reveal_in_folder(path: String) -> Result<(), String> {
    let target = Path::new(&path);
    if !target.exists() {
        return Err(crate::errors::coded(
            "path_not_found",
            format!("Path does not exist: {}", path),
        ));
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("explorer");
        if target.is_file() {
            cmd.arg(format!("/select,{}", path));
        } else {
            cmd.arg(&path);
        }
        cmd.spawn()
            .map_err(|e| crate::errors::from_io(e, "Failed to open folder"))?;
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if target.is_file() {
            cmd.arg("-R").arg(&path);
        } else {
            cmd.arg(&path);
        }
        cmd.spawn()
            .map_err(|e| crate::errors::from_io(e, "Failed to open folder"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = if target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| crate::errors::from_io(e, "Failed to open folder"))?;
    }
    Ok(())
}

struct ImageHealthInspection {
    image_id: u64,
    label: String,
    missing: bool,
    empty: bool,
    out_of_bounds_bboxes: usize,
    degenerate_bboxes: usize,
    file_hash: Option<u64>,
}

fn compute_file_fingerprint(path: &Path, width: u32, height: u32) -> Option<u64> {
    let mut file = std::fs::File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    let mut buf = [0u8; 4096];
    let mut total_read = 0usize;
    while total_read < buf.len() {
        match file.read(&mut buf[total_read..]) {
            Ok(0) => break,
            Ok(n) => total_read += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    let mut hasher = DefaultHasher::new();
    file_len.hash(&mut hasher);
    width.hash(&mut hasher);
    height.hash(&mut hasher);
    buf[..total_read].hash(&mut hasher);
    Some(hasher.finish())
}

fn push_sample_issue(sample_issues: &mut Vec<String>, issue: String) {
    if sample_issues.len() < 8 {
        sample_issues.push(issue);
    }
}

fn compute_dataset_health(dataset: &UnifiedDataset) -> DatasetHealthReport {
    let total_images = dataset.images.len();
    let total_annotations: usize = dataset.images.iter().map(|img| img.annotations.len()).sum();

    let inspections: Vec<ImageHealthInspection> = dataset
        .images
        .par_iter()
        .map(|img| {
            let clean = img.source_path.strip_prefix("file://").unwrap_or(&img.source_path);
            let path = Path::new(clean);
            let missing = !path.exists();
            let empty = img.annotations.is_empty();

            let mut out_of_bounds_bboxes = 0usize;
            let mut degenerate_bboxes = 0usize;
            for ann in &img.annotations {
                let bbox = &ann.bbox;
                if bbox.width <= 1.0 || bbox.height <= 1.0 {
                    degenerate_bboxes += 1;
                }
                if bbox.x < -0.5
                    || bbox.y < -0.5
                    || bbox.x + bbox.width > img.width as f32 + 0.5
                    || bbox.y + bbox.height > img.height as f32 + 0.5
                {
                    out_of_bounds_bboxes += 1;
                }
            }

            let file_hash = if missing {
                None
            } else {
                compute_file_fingerprint(path, img.width, img.height)
            };

            let label = if img.file_name.is_empty() {
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(clean)
                    .to_string()
            } else {
                img.file_name.clone()
            };

            ImageHealthInspection {
                image_id: img.id,
                label,
                missing,
                empty,
                out_of_bounds_bboxes,
                degenerate_bboxes,
                file_hash,
            }
        })
        .collect();

    let mut missing_files = 0usize;
    let mut empty_images = 0usize;
    let mut out_of_bounds_bboxes = 0usize;
    let mut degenerate_bboxes = 0usize;
    let mut duplicate_files = 0usize;
    let mut hash_counts: HashMap<u64, usize> = HashMap::new();
    let mut sample_issues = Vec::new();
    let mut missing_items = Vec::new();
    let mut empty_items = Vec::new();
    let mut out_of_bounds_items = Vec::new();
    let mut degenerate_items = Vec::new();
    let mut duplicate_items = Vec::new();

    for item in inspections {
        if item.missing {
            missing_files += 1;
            missing_items.push(HealthIssueImage {
                image_id: item.image_id,
                file_name: item.label.clone(),
                count: 1,
            });
            push_sample_issue(&mut sample_issues, format!("Missing: {}", item.label));
        }
        if item.empty {
            empty_images += 1;
            empty_items.push(HealthIssueImage {
                image_id: item.image_id,
                file_name: item.label.clone(),
                count: 1,
            });
            if !item.missing {
                push_sample_issue(&mut sample_issues, format!("Empty annotations: {}", item.label));
            }
        }
        if item.degenerate_bboxes > 0 {
            degenerate_bboxes += item.degenerate_bboxes;
            degenerate_items.push(HealthIssueImage {
                image_id: item.image_id,
                file_name: item.label.clone(),
                count: item.degenerate_bboxes,
            });
            push_sample_issue(&mut sample_issues, format!("Degenerate bbox: {}", item.label));
        }
        if item.out_of_bounds_bboxes > 0 {
            out_of_bounds_bboxes += item.out_of_bounds_bboxes;
            out_of_bounds_items.push(HealthIssueImage {
                image_id: item.image_id,
                file_name: item.label.clone(),
                count: item.out_of_bounds_bboxes,
            });
            push_sample_issue(&mut sample_issues, format!("Out-of-bounds bbox: {}", item.label));
        }
        if let Some(h) = item.file_hash {
            let count = hash_counts.entry(h).or_insert(0);
            *count += 1;
            if *count > 1 {
                duplicate_files += 1;
                duplicate_items.push(HealthIssueImage {
                    image_id: item.image_id,
                    file_name: item.label.clone(),
                    count: 1,
                });
                push_sample_issue(&mut sample_issues, format!("Duplicate file: {}", item.label));
            }
        }
    }

    let mut class_counts: HashMap<u64, usize> = HashMap::new();
    for img in &dataset.images {
        for ann in &img.annotations {
            *class_counts.entry(ann.category_id).or_insert(0) += 1;
        }
    }
    let nonzero_counts: Vec<usize> = class_counts.values().copied().filter(|&c| c > 0).collect();
    let imbalance_ratio = if nonzero_counts.len() <= 1 {
        1.0
    } else {
        let max_count = *nonzero_counts.iter().max().unwrap_or(&1);
        let min_count = *nonzero_counts.iter().min().unwrap_or(&1);
        max_count as f32 / min_count as f32
    };

    let mut score: i32 = 100;
    if total_images > 0 {
        let img_denom = total_images as f32;
        let ann_denom = total_annotations.max(1) as f32;
        score -= ((missing_files as f32 / img_denom) * 40.0).ceil() as i32;
        score -= ((empty_images as f32 / img_denom) * 15.0).ceil() as i32;
        score -= ((duplicate_files as f32 / img_denom) * 15.0).ceil() as i32;
        score -= ((out_of_bounds_bboxes as f32 / ann_denom) * 25.0).ceil() as i32;
        score -= ((degenerate_bboxes as f32 / ann_denom) * 25.0).ceil() as i32;
        if imbalance_ratio > 2.0 {
            score -= (imbalance_ratio - 2.0).min(10.0).ceil() as i32;
        }
    }
    let health_score = score.clamp(0, 100) as u8;

    DatasetHealthReport {
        total_images,
        total_annotations,
        missing_files,
        empty_images,
        out_of_bounds_bboxes,
        degenerate_bboxes,
        duplicate_files,
        imbalance_ratio,
        health_score,
        sample_issues,
        missing_items,
        empty_items,
        out_of_bounds_items,
        degenerate_items,
        duplicate_items,
    }
}

/// Removes an image and its sidecar label from disk.
///
/// `source_path` is derived from untrusted annotation files (COCO `file_name`, Label Studio
/// URLs, ...), so only files that really are images and live inside the dataset root are
/// deleted, and sidecar labels are only removed for formats that use them and only inside
/// the same root. This keeps a crafted dataset from turning "delete image" into "delete
/// any file the user owns".
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TrashEntry {
    original_rel: String,
    trashed_name: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TrashManifest {
    batch_id: String,
    entries: Vec<TrashEntry>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteImagesResponse {
    pub removed_ids: Vec<u64>,
    pub trash_batch_id: Option<String>,
    pub trashed_count: usize,
}

fn new_trash_batch_id() -> String {
    let ts = chrono::Utc::now().format("%Y%m%d_%H%M%S");
    let uid = uuid::Uuid::new_v4().simple().to_string();
    format!("{}_{}", ts, uid)
}

fn is_valid_batch_id(batch_id: &str) -> bool {
    !batch_id.is_empty()
        && batch_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn has_trash_path_component(path: &Path) -> bool {
    path.components().any(|c| {
        c.as_os_str()
            .to_str()
            .map(|s| s.eq_ignore_ascii_case(".dm-trash"))
            .unwrap_or(false)
    })
}

fn move_file_safe(src: &Path, dst: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dst) {
        Ok(_) => return Err(crate::errors::coded("already_exists", dst.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(crate::errors::from_io(e, "Cannot check destination")),
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    match std::fs::rename(src, dst) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
        Err(e) => return Err(crate::errors::from_io(e, "Failed to move file")),
    }

    let mut input = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let mut output = std::fs::File::create_new(dst).map_err(|e| e.to_string())?;
    let copied = std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    drop(input);
    copied.and_then(|_| std::fs::remove_file(src)).map_err(|e| {
        let _ = std::fs::remove_file(dst);
        crate::errors::from_io(e, "Failed to move file across volumes")
    })
}

fn move_batch<T>(
    moves: &[(PathBuf, PathBuf)],
    finish: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let mut completed = 0;
    let result = moves.iter().try_for_each(|(src, dst)| {
        move_file_safe(src, dst)?;
        completed += 1;
        Ok::<_, String>(())
    }).and_then(|_| finish());

    result.map_err(|mut error| {
        for (src, dst) in moves[..completed].iter().rev() {
            if let Err(reason) = move_file_safe(dst, src) {
                error.push_str(&format!(" | Could not roll back {}: {}", dst.display(), reason));
            }
        }
        error
    })
}

fn relative_path_within(root: &Path, target: &Path) -> Result<String, String> {
    let canon_root = root.canonicalize().map_err(|e| e.to_string())?;
    let parent = target
        .parent()
        .ok_or_else(|| format!("Path has no parent: {}", target.display()))?;
    let file_name = target
        .file_name()
        .ok_or_else(|| format!("Path has no file name: {}", target.display()))?;
    let canon_parent = parent.canonicalize().map_err(|e| e.to_string())?;
    let resolved = canon_parent.join(file_name);
    let rel = resolved.strip_prefix(&canon_root).map_err(|_| {
        format!(
            "Path {} is outside dataset root {}",
            target.display(),
            root.display()
        )
    })?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(s) => {
                parts.push(s.to_string_lossy().to_string());
            }
            _ => {
                return Err(format!(
                    "Invalid relative path component in {}",
                    rel.display()
                ))
            }
        }
    }
    if parts.is_empty() {
        return Err("Target path equals dataset root".to_string());
    }
    Ok(parts.join("/"))
}

fn plan_trash_file(
    root: &Path,
    target: &Path,
    seen: &mut std::collections::HashSet<String>,
    entries: &mut Vec<TrashEntry>,
) -> Result<(), String> {
    if !crate::workspace::safe_path::is_within(root, target) {
        return Ok(());
    }
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(crate::errors::from_io(e, "Cannot inspect file")),
    }
    let original_rel = relative_path_within(root, target)?;
    if has_trash_path_component(Path::new(&original_rel)) || !seen.insert(original_rel.clone()) {
        return Ok(());
    }
    let raw_name = target.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let safe_name = crate::workspace::safe_path::sanitize_file_name(raw_name, "file");
    entries.push(TrashEntry {
        original_rel,
        trashed_name: format!("{}_{}", entries.len(), safe_name),
    });
    Ok(())
}

fn write_trash_manifest(
    batch_dir: &Path,
    batch_id: &str,
    entries: &[TrashEntry],
) -> Result<(), String> {
    let manifest = TrashManifest {
        batch_id: batch_id.to_string(),
        entries: entries.to_vec(),
    };
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(batch_dir.join("manifest.json"), json).map_err(|e| e.to_string())
}

fn plan_image_trash(
    root: &Path,
    item: &crate::formats::unified::UnifiedImage,
    seen: &mut std::collections::HashSet<String>,
    entries: &mut Vec<TrashEntry>,
) -> Result<(), String> {
    use crate::workspace::safe_path::{has_image_extension, is_within};

    let clean = item.source_path.strip_prefix("file://").unwrap_or(&item.source_path);
    let img_path = Path::new(clean);
    if !has_image_extension(img_path) || !is_within(root, img_path) {
        return Ok(());
    }
    plan_trash_file(root, img_path, seen, entries)?;
    match &item.source_format {
        DetectedFormat::YOLO { .. } => {
            let label = resolve_yolo_label_path(&item.source_path)?;
            if !formats::yolo::is_meta_label_file(&label) {
                plan_trash_file(root, &label, seen, entries)?;
            }
        }
        DetectedFormat::VOC { annotations_dir } => {
            if let Some(stem) = img_path.file_stem() {
                let mut name = stem.to_os_string();
                name.push(".xml");
                plan_trash_file(root, &Path::new(annotations_dir).join(name), seen, entries)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn clean_trash_batch(batch_dir: &Path) {
    let _ = std::fs::remove_file(batch_dir.join("manifest.json"));
    let _ = std::fs::remove_dir(batch_dir);
    if let Some(parent) = batch_dir.parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

fn delete_dataset_images_inner(
    dataset: &mut UnifiedDataset,
    image_ids: &[u64],
    delete_files: bool,
) -> Result<(Vec<u64>, Option<String>, usize), String> {
    if image_ids.is_empty() {
        return Err(crate::errors::coded("invalid_parameter", "No images specified"));
    }
    let id_set: std::collections::HashSet<u64> = image_ids.iter().copied().collect();
    let root = Path::new(dataset.info.path.trim());
    let mut removed_ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut entries = Vec::new();
    for img in dataset.images.iter().filter(|img| id_set.contains(&img.id)) {
        removed_ids.push(img.id);
        if delete_files {
            plan_image_trash(root, img, &mut seen, &mut entries)?;
        }
    }
    if removed_ids.is_empty() {
        return Err(crate::errors::coded("path_not_found", "Image not found in dataset"));
    }

    let trashed_count = entries.len();
    let mut trash_batch_id = None;
    if !entries.is_empty() {
        let batch_id = new_trash_batch_id();
        let trash = root.join(".dm-trash");
        if !crate::workspace::safe_path::is_within(root, &trash) {
            return Err(crate::errors::coded("permission_denied", "Invalid trash directory"));
        }
        std::fs::create_dir_all(&trash).map_err(|e| crate::errors::from_io(e, "Cannot create trash"))?;
        let batch_dir = trash.join(&batch_id);
        std::fs::create_dir(&batch_dir).map_err(|e| crate::errors::from_io(e, "Cannot create batch"))?;
        let moves: Vec<_> = entries.iter().map(|e| {
            (root.join(&e.original_rel), batch_dir.join(&e.trashed_name))
        }).collect();
        let result = write_trash_manifest(&batch_dir, &batch_id, &entries)
            .and_then(|_| move_batch(&moves, || Ok(())));
        if let Err(error) = result {
            if moves.iter().all(|(_, dst)| matches!(dst.try_exists(), Ok(false))) {
                clean_trash_batch(&batch_dir);
            }
            return Err(error);
        }
        trash_batch_id = Some(batch_id);
    }

    dataset.images.retain(|img| !id_set.contains(&img.id));
    recalculate_dataset_stats(dataset);
    Ok((removed_ids, trash_batch_id, trashed_count))
}

#[command]
pub async fn delete_dataset_image(image_id: u64, delete_files: bool) -> Result<UnifiedDataset, String> {
    delete_dataset_images(vec![image_id], delete_files).await
}

#[command]
pub async fn delete_dataset_images(image_ids: Vec<u64>, delete_files: bool) -> Result<UnifiedDataset, String> {
    tokio::task::spawn_blocking(move || {
        LAST_DATASET.lock().edit(|ds| {
            delete_dataset_images_inner(ds, &image_ids, delete_files)?;
            Ok(ds.clone())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[command]
pub async fn delete_dataset_images_recoverable(
    image_ids: Vec<u64>,
    delete_files: bool,
) -> Result<DeleteImagesResponse, String> {
    tokio::task::spawn_blocking(move || {
        LAST_DATASET.lock().edit(|ds| {
            let (removed_ids, trash_batch_id, trashed_count) =
                delete_dataset_images_inner(ds, &image_ids, delete_files)?;
            Ok(DeleteImagesResponse {
                removed_ids,
                trash_batch_id,
                trashed_count,
            })
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn restore_deleted_images_inner(root: &Path, batch_id: &str) -> Result<UnifiedDataset, String> {
    use crate::workspace::safe_path::is_within;

    if !is_valid_batch_id(batch_id) {
        return Err(crate::errors::coded("invalid_parameter", "Invalid trash batch id"));
    }
    if root.as_os_str().is_empty() || !root.is_dir() {
        return Err(crate::errors::coded("path_not_found", "Dataset root directory does not exist"));
    }

    let trash_dir = root.join(".dm-trash");
    let batch_dir = trash_dir.join(batch_id);
    if !is_within(root, &batch_dir) || !batch_dir.is_dir() {
        return Err(crate::errors::coded(
            "path_not_found",
            format!("Trash batch not found: {}", batch_id),
        ));
    }

    let manifest_path = batch_dir.join("manifest.json");
    let manifest_raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| crate::errors::from_io(e, "Failed to read trash manifest"))?;
    let manifest: TrashManifest = serde_json::from_str(&manifest_raw)
        .map_err(|e| crate::errors::coded("invalid_parameter", format!("Invalid trash manifest: {}", e)))?;
    if manifest.batch_id != batch_id {
        return Err(crate::errors::coded("invalid_parameter", "Trash manifest batch id mismatch"));
    }

    let mut moves = Vec::with_capacity(manifest.entries.len());
    for entry in &manifest.entries {
        let trashed_rel = Path::new(&entry.trashed_name);
        let mut comps = trashed_rel.components();
        let single_normal = matches!(comps.next(), Some(std::path::Component::Normal(_)))
            && comps.next().is_none()
            && !entry.trashed_name.contains(['/', '\\']);
        if !single_normal {
            return Err(crate::errors::coded(
                "invalid_parameter",
                format!("Invalid trashed file name: {}", entry.trashed_name),
            ));
        }

        let src = batch_dir.join(trashed_rel);
        if !is_within(&batch_dir, &src)
            || entry.trashed_name.eq_ignore_ascii_case("manifest.json")
            || !std::fs::symlink_metadata(&src).is_ok_and(|meta| meta.is_file())
        {
            return Err(crate::errors::coded(
                "permission_denied",
                format!("Unsafe trashed path: {}", entry.trashed_name),
            ));
        }

        let rel_path = Path::new(&entry.original_rel);
        if entry.original_rel.is_empty()
            || has_trash_path_component(rel_path)
            || !rel_path.components().all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err(crate::errors::coded(
                "invalid_parameter",
                format!("Invalid restore destination: {}", entry.original_rel),
            ));
        }
        let dest = root.join(rel_path);
        if !is_within(root, &dest) {
            return Err(crate::errors::coded(
                "permission_denied",
                format!("Restore destination escapes dataset root: {}", entry.original_rel),
            ));
        }

        if std::fs::symlink_metadata(&dest).is_ok() {
            return Err(crate::errors::coded(
                "already_exists",
                format!("Restore destination already exists: {}", dest.display()),
            ));
        }

        moves.push((src, dest));
    }

    let restored = move_batch(&moves, || {
        workspace::scanner::scan_workspace(root, None)
            .map_err(|e| map_anyhow_error(e, "scan_workspace", "scan_failed"))
    })?;
    clean_trash_batch(&batch_dir);
    Ok(restored)
}

#[command]
pub async fn restore_deleted_images(batch_id: String) -> Result<UnifiedDataset, String> {
    tokio::task::spawn_blocking(move || {
        LAST_DATASET.lock().edit(|ds| {
            let updated = restore_deleted_images_inner(Path::new(ds.info.path.trim()), &batch_id)?;
            *ds = updated.clone();
            Ok(updated)
        })
    })
    .await
    .map_err(|e| crate::errors::coded("io_error", e))?
}

pub(crate) fn recalculate_dataset_stats(dataset: &mut UnifiedDataset) {
    dataset.info.total_images = dataset.images.len();
    dataset.info.total_annotations = dataset.images.iter().map(|i| i.annotations.len()).sum();

    let cat_names: HashMap<u64, &str> = dataset
        .categories
        .iter()
        .map(|c| (c.id, c.name.as_str()))
        .collect();
    let mut class_distribution: HashMap<String, usize> = HashMap::new();
    for img in &dataset.images {
        for ann in &img.annotations {
            if let Some(&name) = cat_names.get(&ann.category_id) {
                *class_distribution.entry(name.to_string()).or_insert(0) += 1;
            }
        }
    }
    dataset.info.class_distribution = class_distribution;
    dataset.info.task_type = crate::formats::unified::infer_task_type(&dataset.images);
    dataset.info.kpt_shape = dataset
        .info
        .kpt_shape
        .or_else(|| crate::formats::unified::infer_kpt_shape(&dataset.images));
}

/// YOLO label file that mirrors an image under the nearest `images` ancestor:
/// `root/images/train/a.jpg` -> `root/labels/train/a.txt` and
/// `root/train/images/a.jpg` -> `root/train/labels/a.txt`.
fn mirrored_yolo_label_path(img_path: &Path) -> Option<PathBuf> {
    let stem = img_path.file_stem()?.to_str()?;
    let parent = img_path.parent()?;
    for ancestor in parent.ancestors().take(4) {
        let is_images = ancestor
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("images"))
            .unwrap_or(false);
        if is_images {
            let rel = parent.strip_prefix(ancestor).ok()?;
            return Some(ancestor.parent()?.join("labels").join(rel).join(format!("{}.txt", stem)));
        }
    }
    None
}

fn resolve_yolo_label_path(source_path: &str) -> Result<PathBuf, String> {
    let clean = source_path.strip_prefix("file://").unwrap_or(source_path);
    let img_path = Path::new(clean);
    let stem = img_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Invalid image path (missing file stem): {}", source_path))?;
    let parent = img_path
        .parent()
        .ok_or_else(|| format!("Invalid image path (missing parent directory): {}", source_path))?;

    // Ultralytics split layout `images/train/a.jpg` keeps its label in
    // `labels/train/a.txt`. Saving next to the image instead (the old
    // behaviour for that layout) left the real label untouched, so edits
    // vanished when the dataset was reopened.
    let mirrored = mirrored_yolo_label_path(img_path);
    if let Some(m) = mirrored.as_ref().filter(|m| m.is_file()) {
        return Ok(m.clone());
    }

    let same_dir_txt = parent.join(format!("{}.txt", stem));
    if same_dir_txt.exists() {
        return Ok(same_dir_txt);
    }

    if let Some(m) = mirrored {
        return Ok(m);
    }

    if let Some(sibling_labels) = parent.parent().map(|p| p.join("labels")).filter(|p| p.exists()) {
        return Ok(sibling_labels.join(format!("{}.txt", stem)));
    }

    Ok(same_dir_txt)
}

pub(crate) fn sync_yolo_image_to_disk(
    img: &crate::formats::unified::UnifiedImage,
    categories: &[crate::formats::unified::Category],
) -> Result<(), String> {
    if matches!(img.source_format, DetectedFormat::YOLO { .. }) {
        let label_path = resolve_yolo_label_path(&img.source_path)?;
        let lines: Vec<String> = img
            .annotations
            .iter()
            .map(|ann| {
                let class_idx = categories
                    .iter()
                    .position(|c| c.id == ann.category_id)
                    .unwrap_or(ann.category_id as usize);
                crate::formats::unified::format_yolo_annotation_line(
                    ann,
                    class_idx,
                    img.width,
                    img.height,
                )
            })
            .collect();
        let content = if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        };
        if formats::yolo::is_meta_label_file(&label_path) {
            return Err(crate::errors::coded("invalid_parameter", "Reserved YOLO metadata file name"));
        }
        let dir = label_path.parent().ok_or_else(|| "Missing label directory".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let temp = dir.join(format!(".dm-{}.tmp", uuid::Uuid::new_v4()));
        let mut file = std::fs::File::create_new(&temp).map_err(|e| e.to_string())?;
        let written = std::io::Write::write_all(&mut file, content.as_bytes())
            .and_then(|_| file.sync_all());
        drop(file);
        written.and_then(|_| std::fs::rename(&temp, &label_path)).map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            crate::errors::from_io(e, "Cannot save YOLO label")
        })?;
    }
    Ok(())
}

fn update_image_annotations_inner(
    dataset: &mut UnifiedDataset,
    image_id: u64,
    mut annotations: Vec<crate::formats::unified::UnifiedAnnotation>,
    save_to_disk: bool,
) -> Result<(), String> {
    let idx = dataset
        .images
        .iter()
        .position(|img| img.id == image_id)
        .ok_or_else(|| "Image not found in dataset".to_string())?;

    for ann in &mut annotations {
        ann.image_id = image_id;
        ann.bbox.width = ann.bbox.width.max(0.0);
        ann.bbox.height = ann.bbox.height.max(0.0);
        ann.area = if let Some(polys) = ann.segmentation.as_ref().filter(|p| !p.is_empty()) {
            polys
                .iter()
                .map(|p| crate::formats::unified::polygon_area(p))
                .sum()
        } else {
            (ann.bbox.width * ann.bbox.height).max(0.0)
        };
    }

    let previous = std::mem::replace(&mut dataset.images[idx].annotations, annotations);
    if save_to_disk {
        if let Err(error) = sync_yolo_image_to_disk(&dataset.images[idx], &dataset.categories) {
            dataset.images[idx].annotations = previous;
            return Err(error);
        }
    }
    recalculate_dataset_stats(dataset);

    Ok(())
}

fn approve_image_drafts_inner(
    dataset: &mut UnifiedDataset,
    image_id: u64,
    save_to_disk: bool,
) -> Result<(), String> {
    let idx = dataset
        .images
        .iter()
        .position(|img| img.id == image_id)
        .ok_or_else(|| "Image not found in dataset".to_string())?;

    if save_to_disk {
        sync_yolo_image_to_disk(&dataset.images[idx], &dataset.categories)?;
    }
    for ann in &mut dataset.images[idx].annotations {
        ann.is_draft = false;
    }

    Ok(())
}

fn apply_class_names(ds: &mut UnifiedDataset, path: &str, names: Vec<String>) -> Result<(), String> {
    if ds.info.path != path || names.len() != ds.categories.len() {
        return Err(crate::errors::coded("cancelled", "Active dataset changed"));
    }
    if names.iter().any(|name| name.trim().is_empty() || name.chars().any(char::is_control)) {
        return Err(crate::errors::coded("invalid_parameter", "Invalid class name"));
    }
    for (category, name) in ds.categories.iter_mut().zip(names) {
        category.name = name;
    }
    recalculate_dataset_stats(ds);
    Ok(())
}

#[command]
pub async fn update_class_names(path: String, names: Vec<String>) -> Result<UnifiedDataset, String> {
    tokio::task::spawn_blocking(move || {
        LAST_DATASET.lock().edit(|ds| {
            apply_class_names(ds, &path, names)?;
            Ok(ds.clone())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[command]
pub async fn update_image_annotations(
    image_id: u64,
    annotations: Vec<crate::formats::unified::UnifiedAnnotation>,
    save_to_disk: bool,
) -> Result<UnifiedDataset, String> {
    tokio::task::spawn_blocking(move || {
        LAST_DATASET.lock().edit(|ds| {
            update_image_annotations_inner(ds, image_id, annotations, save_to_disk)?;
            Ok(ds.clone())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[command]
pub async fn approve_image_drafts(
    image_id: u64,
    save_to_disk: bool,
) -> Result<UnifiedDataset, String> {
    tokio::task::spawn_blocking(move || {
        LAST_DATASET.lock().edit(|ds| {
            approve_image_drafts_inner(ds, image_id, save_to_disk)?;
            Ok(ds.clone())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[command]
pub async fn check_dataset_health(dataset: Option<UnifiedDataset>) -> Result<DatasetHealthReport, String> {
    let dataset = resolve_dataset(dataset)?;
    tokio::task::spawn_blocking(move || compute_dataset_health(&dataset))
        .await
        .map_err(|e| e.to_string())
}

enum ImageQualityEval {
    Hit(CachedImageQuality),
    Miss(CachedImageQuality),
    Failed,
}

fn compute_bbox_signature(annotations: &[crate::formats::unified::UnifiedAnnotation]) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut count = 0usize;
    let norm_bits = |v: f32| -> u32 {
        if v == 0.0 {
            0.0_f32.to_bits()
        } else {
            v.to_bits()
        }
    };
    for ann in annotations {
        let b = ann.bbox;
        if crate::quality::is_valid_sharpness_bbox(&b) {
            count += 1;
            norm_bits(b.x).hash(&mut hasher);
            norm_bits(b.y).hash(&mut hasher);
            norm_bits(b.width).hash(&mut hasher);
            norm_bits(b.height).hash(&mut hasher);
        }
    }
    count.hash(&mut hasher);
    hasher.finish()
}

fn evaluate_image_quality_cached(img: &crate::formats::unified::UnifiedImage) -> ImageQualityEval {
    let cleaned_path = crate::quality::clean_source_path(&img.source_path);
    let meta = match std::fs::metadata(&cleaned_path) {
        Ok(m) => m,
        Err(_) => return ImageQualityEval::Failed,
    };
    let file_size = meta.len();
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let bbox_signature = compute_bbox_signature(&img.annotations);
    let key = QualityCacheKey {
        cleaned_path: cleaned_path.to_string_lossy().into_owned(),
        file_size,
        mtime_secs,
        bbox_signature,
    };

    if let Some(cached) = QUALITY_CACHE.lock().get(&key).cloned() {
        return ImageQualityEval::Hit(cached);
    }

    let bboxes: Vec<crate::formats::unified::BBox> = img
        .annotations
        .iter()
        .map(|a| a.bbox)
        .filter(crate::quality::is_valid_sharpness_bbox)
        .collect();
    let Ok((signature, sharpness)) =
        crate::quality::analyze_image_quality(&cleaned_path, &bboxes)
    else {
        return ImageQualityEval::Failed;
    };

    let entry = CachedImageQuality {
        signature,
        sharpness,
    };
    let mut cache = QUALITY_CACHE.lock();
    if cache.len() >= MAX_QUALITY_CACHE_ENTRIES {
        cache.clear();
    }
    cache.insert(key, entry.clone());
    ImageQualityEval::Miss(entry)
}

fn analyze_dataset_quality_with_stats(
    dataset: &UnifiedDataset,
    cfg: &QualityAnalysisConfig,
) -> (QualityAnalysisReport, usize, usize) {
    let start = std::time::Instant::now();

    let evals: Vec<ImageQualityEval> = match QUALITY_POOL.as_ref() {
        Some(pool) => pool.install(|| {
            dataset
                .images
                .par_iter()
                .map(evaluate_image_quality_cached)
                .collect()
        }),
        None => dataset
            .images
            .iter()
            .map(evaluate_image_quality_cached)
            .collect(),
    };

    let mut cache_hits = 0usize;
    let mut cache_misses = 0usize;
    let mut analyzed_images = 0usize;
    let mut sharpnesses: Vec<Option<f64>> = Vec::with_capacity(evals.len());
    let mut sigs: Vec<crate::quality::VisualSignature> = Vec::with_capacity(evals.len());

    for ev in evals {
        match ev {
            ImageQualityEval::Hit(v) => {
                cache_hits += 1;
                analyzed_images += 1;
                sharpnesses.push(Some(v.sharpness));
                sigs.push(v.signature);
            }
            ImageQualityEval::Miss(v) => {
                cache_misses += 1;
                analyzed_images += 1;
                sharpnesses.push(Some(v.sharpness));
                sigs.push(v.signature);
            }
            ImageQualityEval::Failed => {
                sharpnesses.push(None);
                sigs.push(crate::quality::VisualSignature::default());
            }
        }
    }

    let clusters =
        crate::quality::cluster_near_duplicates_verified(&sigs, cfg.hamming_threshold, 50);

    let mut near_duplicate_clusters = Vec::new();
    for (cluster_idx, (members, avg_similarity_pct)) in clusters.into_iter().enumerate() {
        if members.len() < 2 {
            continue;
        }
        let keep_idx = *members
            .iter()
            .max_by(|&&a, &&b| {
                let ann_cmp = dataset.images[a]
                    .annotations
                    .len()
                    .cmp(&dataset.images[b].annotations.len());
                if ann_cmp != std::cmp::Ordering::Equal {
                    return ann_cmp;
                }
                let sa = sharpnesses[a].unwrap_or(0.0);
                let sb = sharpnesses[b].unwrap_or(0.0);
                sa.total_cmp(&sb).then_with(|| b.cmp(&a))
            })
            .expect("cluster has at least 2 members");

        let mut duplicate_image_ids = Vec::with_capacity(members.len() - 1);
        let mut duplicate_file_names = Vec::with_capacity(members.len() - 1);

        for &idx in &members {
            if idx == keep_idx {
                continue;
            }
            duplicate_image_ids.push(dataset.images[idx].id);
            duplicate_file_names.push(dataset.images[idx].file_name.clone());
        }

        near_duplicate_clusters.push(NearDuplicateCluster {
            cluster_id: cluster_idx + 1,
            keep_image_id: dataset.images[keep_idx].id,
            keep_file_name: dataset.images[keep_idx].file_name.clone(),
            duplicate_image_ids,
            duplicate_file_names,
            avg_similarity_pct,
        });
    }

    let near_duplicate_count = near_duplicate_clusters
        .iter()
        .map(|c| c.duplicate_image_ids.len())
        .sum();

    let mut blurry_items: Vec<BlurryImageItem> = dataset
        .images
        .iter()
        .zip(sharpnesses.iter())
        .filter_map(|(img, sharpness)| match sharpness {
            Some(s) if *s < cfg.blur_threshold => Some(BlurryImageItem {
                image_id: img.id,
                file_name: img.file_name.clone(),
                sharpness_score: *s,
            }),
            _ => None,
        })
        .collect();
    blurry_items.sort_by(|a, b| {
        a.sharpness_score
            .total_cmp(&b.sharpness_score)
            .then_with(|| a.image_id.cmp(&b.image_id))
    });

    let report = QualityAnalysisReport {
        analyzed_images,
        near_duplicate_clusters,
        near_duplicate_count,
        blurry_items,
        elapsed_ms: start.elapsed().as_millis() as u64,
    };
    (report, cache_hits, cache_misses)
}

pub(crate) fn analyze_dataset_quality_inner(
    dataset: &UnifiedDataset,
    cfg: &QualityAnalysisConfig,
) -> QualityAnalysisReport {
    analyze_dataset_quality_with_stats(dataset, cfg).0
}

#[command]
pub async fn analyze_dataset_quality(
    config: Option<QualityAnalysisConfig>,
) -> Result<QualityAnalysisReport, String> {
    let cfg = config.unwrap_or_default();
    let dataset = resolve_dataset(None)?;
    tokio::task::spawn_blocking(move || analyze_dataset_quality_inner(&dataset, &cfg))
        .await
        .map_err(|e| e.to_string())
}

struct SampleBox {
    class_id: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    color: [u8; 3],
}

fn fill_rect(img: &mut image::RgbImage, x: u32, y: u32, w: u32, h: u32, color: [u8; 3]) {
    let (iw, ih) = img.dimensions();
    let x1 = x.saturating_add(w).min(iw);
    let y1 = y.saturating_add(h).min(ih);
    for py in y.min(ih)..y1 {
        for px in x.min(iw)..x1 {
            img.put_pixel(px, py, image::Rgb(color));
        }
    }
}

fn draw_sample_scene(
    w: u32,
    h: u32,
    sky: [u8; 3],
    ground: [u8; 3],
    horizon: u32,
    blocks: &[(u32, u32, u32, u32, [u8; 3])],
    boxes: &[SampleBox],
    brightness_offset: i16,
) -> image::RgbImage {
    let mut img = image::RgbImage::new(w, h);
    fill_rect(&mut img, 0, 0, w, horizon, sky);
    fill_rect(&mut img, 0, horizon, w, h.saturating_sub(horizon), ground);
    for &(bx, by, bw, bh, bc) in blocks {
        fill_rect(&mut img, bx, by, bw, bh, bc);
    }
    for stripe in (0..w).step_by(36) {
        fill_rect(&mut img, stripe, horizon.saturating_add(28), 18, 6, [235, 235, 220]);
    }
    for b in boxes {
        fill_rect(&mut img, b.x, b.y, b.w, b.h, b.color);
        if b.w > 12 && b.h > 12 {
            let accent = match b.class_id {
                0 => [215, 235, 250],
                1 => [40, 45, 55],
                _ => [255, 210, 40],
            };
            fill_rect(&mut img, b.x + 4, b.y + 4, b.w - 8, (b.h / 3).max(4), accent);
        }
    }
    if brightness_offset != 0 {
        for p in img.pixels_mut() {
            for c in &mut p.0 {
                *c = (*c as i16 + brightness_offset).clamp(0, 255) as u8;
            }
        }
    }
    img
}

fn format_sample_yolo_labels(boxes: &[SampleBox], img_w: u32, img_h: u32) -> String {
    let fw = img_w as f64;
    let fh = img_h as f64;
    let mut out = String::new();
    for b in boxes {
        let cx = (b.x as f64 + b.w as f64 / 2.0) / fw;
        let cy = (b.y as f64 + b.h as f64 / 2.0) / fh;
        let nw = b.w as f64 / fw;
        let nh = b.h as f64 / fh;
        out.push_str(&format!("{} {:.6} {:.6} {:.6} {:.6}\n", b.class_id, cx, cy, nw, nh));
    }
    out
}

fn generate_sample_yolo_dataset(root: &Path) -> Result<(), String> {
    const W: u32 = 320;
    const H: u32 = 240;

    for sub in ["images", "labels", ".dm-trash"] {
        let p = root.join(sub);
        if p.exists() {
            std::fs::remove_dir_all(&p)
                .map_err(|e| crate::errors::from_io(e, "Failed to reset sample dataset directory"))?;
        }
    }
    for sub in ["images/train", "images/val", "labels/train", "labels/val"] {
        std::fs::create_dir_all(root.join(sub))
            .map_err(|e| crate::errors::from_io(e, "Failed to create sample dataset directory"))?;
    }

    std::fs::write(root.join("classes.txt"), "car\nperson\ntraffic_light\n")
        .map_err(|e| crate::errors::from_io(e, "Failed to write classes.txt"))?;
    std::fs::write(
        root.join("data.yaml"),
        "train: images/train\nval: images/val\nnc: 3\nnames:\n  0: car\n  1: person\n  2: traffic_light\n",
    )
    .map_err(|e| crate::errors::from_io(e, "Failed to write data.yaml"))?;

    let base_train_01_boxes = vec![
        SampleBox { class_id: 0, x: 30, y: 142, w: 96, h: 48, color: [220, 48, 48] },
        SampleBox { class_id: 1, x: 168, y: 118, w: 28, h: 72, color: [48, 130, 230] },
        SampleBox { class_id: 2, x: 256, y: 40, w: 24, h: 66, color: [35, 35, 40] },
    ];
    let base_train_01_blocks = [
        (0u32, 48u32, 62u32, 82u32, [35u8, 48u8, 72u8]),
        (78, 30, 56, 100, [215, 222, 232]),
        (196, 56, 94, 74, [52, 64, 86]),
    ];

    let train_scenes: Vec<(&str, image::RgbImage, String)> = vec![
        (
            "train_01",
            draw_sample_scene(
                W,
                H,
                [122, 186, 240],
                [68, 72, 78],
                130,
                &base_train_01_blocks,
                &base_train_01_boxes,
                0,
            ),
            format_sample_yolo_labels(&base_train_01_boxes, W, H),
        ),
        {
            let boxes = vec![
                SampleBox { class_id: 0, x: 18, y: 148, w: 88, h: 44, color: [240, 150, 32] },
                SampleBox { class_id: 0, x: 188, y: 138, w: 102, h: 50, color: [42, 185, 118] },
            ];
            let blocks = [
                (140u32, 24u32, 110u32, 92u32, [40u8, 30u8, 60u8]),
                (14, 72, 80, 44, [242, 214, 178]),
            ];
            (
                "train_02",
                draw_sample_scene(W, H, [248, 172, 128], [58, 54, 62], 116, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        {
            let boxes = vec![
                SampleBox { class_id: 1, x: 96, y: 122, w: 30, h: 74, color: [240, 210, 62] },
                SampleBox { class_id: 2, x: 24, y: 34, w: 26, h: 68, color: [28, 28, 34] },
            ];
            let blocks = [
                (180u32, 40u32, 140u32, 102u32, [225u8, 228u8, 238u8]),
                (64, 58, 44, 84, [26, 32, 54]),
            ];
            (
                "train_03",
                draw_sample_scene(W, H, [42, 52, 96], [84, 86, 94], 142, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        {
            let boxes = vec![
                SampleBox { class_id: 1, x: 46, y: 102, w: 28, h: 68, color: [204, 74, 148] },
                SampleBox { class_id: 1, x: 112, y: 106, w: 26, h: 64, color: [72, 198, 212] },
                SampleBox { class_id: 0, x: 196, y: 132, w: 96, h: 46, color: [240, 240, 244] },
            ];
            let blocks = [
                (0u32, 0u32, 150u32, 108u32, [48u8, 128u8, 66u8]),
                (210, 42, 110, 66, [34, 42, 48]),
            ];
            (
                "train_04",
                draw_sample_scene(W, H, [176, 188, 198], [92, 102, 84], 108, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        {
            let boxes = vec![
                SampleBox { class_id: 0, x: 120, y: 150, w: 110, h: 48, color: [230, 88, 36] },
                SampleBox { class_id: 2, x: 274, y: 46, w: 24, h: 64, color: [55, 58, 66] },
            ];
            let blocks = [
                (0u32, 18u32, 104u32, 122u32, [242u8, 224u8, 132u8]),
                (144, 62, 74, 78, [22, 24, 34]),
            ];
            (
                "train_05",
                draw_sample_scene(W, H, [18, 26, 52], [44, 42, 48], 140, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        {
            let boxes = vec![
                SampleBox { class_id: 0, x: 54, y: 138, w: 88, h: 44, color: [36, 98, 214] },
                SampleBox { class_id: 1, x: 224, y: 114, w: 26, h: 68, color: [235, 62, 92] },
            ];
            let blocks = [
                (0u32, 54u32, 320u32, 32u32, [244u8, 246u8, 248u8]),
                (86, 20, 42, 102, [26, 62, 98]),
                (238, 18, 52, 104, [26, 62, 98]),
            ];
            (
                "train_06",
                draw_sample_scene(W, H, [82, 204, 228], [108, 114, 122], 122, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        {
            let boxes = vec![
                SampleBox { class_id: 2, x: 64, y: 26, w: 22, h: 62, color: [38, 42, 48] },
                SampleBox { class_id: 2, x: 214, y: 30, w: 22, h: 62, color: [38, 42, 48] },
                SampleBox { class_id: 0, x: 96, y: 152, w: 120, h: 52, color: [152, 68, 212] },
            ];
            let blocks = [
                (0u32, 16u32, 54u32, 120u32, [34u8, 28u8, 24u8]),
                (252, 12, 68, 124, [34, 28, 24]),
                (112, 44, 86, 92, [252, 240, 200]),
            ];
            (
                "train_07",
                draw_sample_scene(W, H, [246, 198, 92], [58, 52, 48], 136, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        (
            "train_08",
            draw_sample_scene(
                W,
                H,
                [122, 186, 240],
                [68, 72, 78],
                130,
                &base_train_01_blocks,
                &base_train_01_boxes,
                2,
            ),
            format_sample_yolo_labels(&base_train_01_boxes, W, H),
        ),
        {
            let mut blurry = image::RgbImage::new(W, H);
            for y in 0..H {
                for x in 0..W {
                    let v = 126u8.saturating_add(((x + y) / 96) as u8);
                    blurry.put_pixel(x, y, image::Rgb([v, v.saturating_add(1), v.saturating_add(2)]));
                }
            }
            let boxes = vec![SampleBox {
                class_id: 0,
                x: 80,
                y: 90,
                w: 110,
                h: 60,
                color: [128, 129, 130],
            }];
            (
                "train_09",
                blurry,
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
    ];

    let val_scenes: Vec<(&str, image::RgbImage, String)> = vec![
        {
            let boxes = vec![
                SampleBox { class_id: 0, x: 40, y: 146, w: 94, h: 46, color: [24, 168, 148] },
                SampleBox { class_id: 1, x: 204, y: 120, w: 28, h: 72, color: [238, 102, 54] },
            ];
            let blocks = [
                (0u32, 0u32, 120u32, 128u32, [240u8, 248u8, 246u8]),
                (176, 34, 144, 94, [24, 62, 68]),
            ];
            (
                "val_01",
                draw_sample_scene(W, H, [98, 212, 206], [76, 82, 86], 128, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        {
            let boxes = vec![
                SampleBox { class_id: 0, x: 158, y: 142, w: 108, h: 52, color: [248, 224, 58] },
                SampleBox { class_id: 2, x: 42, y: 38, w: 24, h: 66, color: [30, 26, 34] },
            ];
            let blocks = [
                (94u32, 52u32, 72u32, 74u32, [42u8, 24u8, 52u8]),
                (238, 26, 82, 100, [248, 210, 232]),
            ];
            (
                "val_02",
                draw_sample_scene(W, H, [156, 88, 162], [48, 46, 54], 126, &blocks, &boxes, 0),
                format_sample_yolo_labels(&boxes, W, H),
            )
        },
        {
            let blocks = [
                (0u32, 16u32, 96u32, 108u32, [42u8, 146u8, 72u8]),
                (128, 36, 92, 88, [238, 232, 212]),
                (242, 12, 78, 112, [34, 56, 98]),
            ];
            (
                "val_03",
                draw_sample_scene(W, H, [136, 198, 244], [86, 102, 76], 124, &blocks, &[], 0),
                String::new(),
            )
        },
    ];

    for (name, img, labels) in train_scenes {
        img.save_with_format(
            root.join("images/train").join(format!("{}.jpg", name)),
            image::ImageFormat::Jpeg,
        )
        .map_err(|e| crate::errors::coded("io_error", format!("Failed to save {}.jpg: {}", name, e)))?;
        std::fs::write(root.join("labels/train").join(format!("{}.txt", name)), labels)
            .map_err(|e| crate::errors::from_io(e, "Failed to write sample label"))?;
    }

    for (name, img, labels) in val_scenes {
        img.save_with_format(
            root.join("images/val").join(format!("{}.jpg", name)),
            image::ImageFormat::Jpeg,
        )
        .map_err(|e| crate::errors::coded("io_error", format!("Failed to save {}.jpg: {}", name, e)))?;
        std::fs::write(root.join("labels/val").join(format!("{}.txt", name)), labels)
            .map_err(|e| crate::errors::from_io(e, "Failed to write sample label"))?;
    }

    Ok(())
}

#[command]
pub async fn create_sample_dataset(app: tauri::AppHandle) -> Result<String, String> {
    let target = app
        .path()
        .app_cache_dir()
        .map(|d| d.join("sample-yolo-dataset"))
        .unwrap_or_else(|_| std::env::temp_dir().join("dataset-manager-sample-yolo"));
    let target_clone = target.clone();
    tokio::task::spawn_blocking(move || generate_sample_yolo_dataset(&target_clone))
        .await
        .map_err(|e| crate::errors::coded("io_error", e))??;
    Ok(target.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::unified::{BBox, Category, DatasetInfo, UnifiedAnnotation, UnifiedImage};

    fn make_ann(id: u64, image_id: u64, category_id: u64, bbox: BBox) -> UnifiedAnnotation {
        UnifiedAnnotation {
            id,
            image_id,
            category_id,
            bbox,
            segmentation: None,
            obb: None,
            keypoints: None,
            area: bbox.width * bbox.height,
            iscrowd: false,
            is_draft: false,
            confidence: None,
        }
    }

    #[test]
    fn compute_dataset_health_detects_issues_and_missing_files() {
        let temp_dir = std::env::temp_dir().join(format!("dm_health_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let file_a = temp_dir.join("a.jpg");
        let file_dup = temp_dir.join("dup.jpg");
        let file_missing = temp_dir.join("missing.jpg");
        std::fs::write(&file_a, b"identical-image-payload").unwrap();
        std::fs::write(&file_dup, b"identical-image-payload").unwrap();

        let dataset = UnifiedDataset {
            info: DatasetInfo {
                name: "test".to_string(),
                path: temp_dir.to_string_lossy().to_string(),
                total_images: 3,
                total_annotations: 5,
                class_distribution: HashMap::new(),                task_type: Default::default(),
                kpt_shape: None,
            },
            images: vec![
                UnifiedImage {
                    id: 0,
                    file_name: "a.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![
                        make_ann(0, 0, 0, BBox::new(10.0, 10.0, 20.0, 20.0)),
                        make_ann(1, 0, 0, BBox::new(10.0, 10.0, 1.0, 15.0)),
                        make_ann(2, 0, 1, BBox::new(90.0, 10.0, 20.0, 20.0)),
                        make_ann(3, 0, 1, BBox::new(-2.0, 5.0, 10.0, 10.0)),
                    ],
                    source_format: DetectedFormat::Unknown,
                    source_path: file_a.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 1,
                    file_name: "missing.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: file_missing.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 2,
                    file_name: "dup.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![
                        make_ann(4, 2, 0, BBox::new(5.0, 5.0, 15.0, 15.0)),
                    ],
                    source_format: DetectedFormat::Unknown,
                    source_path: file_dup.to_string_lossy().to_string(),
                },
            ],
            categories: vec![
                Category {
                    id: 0,
                    name: "cat".to_string(),
                    supercategory: None,
                    color: "#ff0000".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
                Category {
                    id: 1,
                    name: "dog".to_string(),
                    supercategory: None,
                    color: "#00ff00".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
            ],
        };

        let report = compute_dataset_health(&dataset);
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert_eq!(report.total_images, 3);
        assert_eq!(report.total_annotations, 5);
        assert_eq!(report.missing_files, 1);
        assert_eq!(report.empty_images, 1);
        assert_eq!(report.degenerate_bboxes, 1);
        assert_eq!(report.out_of_bounds_bboxes, 2);
        assert_eq!(report.duplicate_files, 1);
        assert!((report.imbalance_ratio - 1.5).abs() < 1e-4);
        assert!(report.health_score < 100);
        assert!(!report.sample_issues.is_empty());
        assert!(report.sample_issues.len() <= 8);
        assert!(report.sample_issues.iter().any(|s| s.contains("Missing: missing.jpg")));
        assert!(report.sample_issues.iter().any(|s| s.contains("Degenerate bbox: a.jpg")));
        assert!(report.sample_issues.iter().any(|s| s.contains("Out-of-bounds bbox: a.jpg")));
        assert_eq!(report.missing_items.len(), 1);
        assert_eq!(report.missing_items[0].image_id, 1);
        assert_eq!(report.missing_items[0].file_name, "missing.jpg");
        assert_eq!(report.missing_items[0].count, 1);
        assert_eq!(report.empty_items.len(), 1);
        assert_eq!(report.empty_items[0].image_id, 1);
        assert_eq!(report.empty_items[0].file_name, "missing.jpg");
        assert_eq!(report.empty_items[0].count, 1);
        assert_eq!(report.degenerate_items.len(), 1);
        assert_eq!(report.degenerate_items[0].image_id, 0);
        assert_eq!(report.degenerate_items[0].file_name, "a.jpg");
        assert_eq!(report.degenerate_items[0].count, 1);
        assert_eq!(report.out_of_bounds_items.len(), 1);
        assert_eq!(report.out_of_bounds_items[0].image_id, 0);
        assert_eq!(report.out_of_bounds_items[0].file_name, "a.jpg");
        assert_eq!(report.out_of_bounds_items[0].count, 2);
        assert_eq!(report.duplicate_items.len(), 1);
        assert_eq!(report.duplicate_items[0].image_id, 2);
        assert_eq!(report.duplicate_items[0].file_name, "dup.jpg");
        assert_eq!(report.duplicate_items[0].count, 1);
    }

    #[test]
    fn compute_dataset_health_clean_dataset_scores_100() {
        let temp_dir = std::env::temp_dir().join(format!("dm_health_clean_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let file_a = temp_dir.join("a.jpg");
        let file_b = temp_dir.join("b.jpg");
        std::fs::write(&file_a, b"unique-payload-a").unwrap();
        std::fs::write(&file_b, b"unique-payload-b").unwrap();

        let dataset = UnifiedDataset {
            info: DatasetInfo::default(),
            images: vec![
                UnifiedImage {
                    id: 0,
                    file_name: "a.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![make_ann(0, 0, 0, BBox::new(0.0, 0.0, 50.0, 50.0))],
                    source_format: DetectedFormat::Unknown,
                    source_path: file_a.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 1,
                    file_name: "b.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![make_ann(1, 1, 1, BBox::new(10.0, 10.0, 40.0, 40.0))],
                    source_format: DetectedFormat::Unknown,
                    source_path: file_b.to_string_lossy().to_string(),
                },
            ],
            categories: vec![
                Category {
                    id: 0,
                    name: "cat".to_string(),
                    supercategory: None,
                    color: "#ff0000".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
                Category {
                    id: 1,
                    name: "dog".to_string(),
                    supercategory: None,
                    color: "#00ff00".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
            ],
        };

        let report = compute_dataset_health(&dataset);
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert_eq!(report.missing_files, 0);
        assert_eq!(report.empty_images, 0);
        assert_eq!(report.out_of_bounds_bboxes, 0);
        assert_eq!(report.degenerate_bboxes, 0);
        assert_eq!(report.duplicate_files, 0);
        assert!((report.imbalance_ratio - 1.0).abs() < 1e-4);
        assert_eq!(report.health_score, 100);
        assert!(report.sample_issues.is_empty());
        assert!(report.missing_items.is_empty());
        assert!(report.empty_items.is_empty());
        assert!(report.out_of_bounds_items.is_empty());
        assert!(report.degenerate_items.is_empty());
        assert!(report.duplicate_items.is_empty());
    }

    #[test]
    fn delete_dataset_image_removes_files_and_updates_stats() {
        let temp_dir = std::env::temp_dir().join(format!("dm_delete_img_{}", uuid::Uuid::new_v4()));
        let images_dir = temp_dir.join("images");
        let labels_dir = temp_dir.join("labels");
        std::fs::create_dir_all(&images_dir).unwrap();
        std::fs::create_dir_all(&labels_dir).unwrap();

        let img_a = images_dir.join("a.jpg");
        let lbl_a = labels_dir.join("a.txt");
        let img_b = images_dir.join("b.jpg");
        let lbl_b = labels_dir.join("b.txt");
        std::fs::write(&img_a, b"img-a").unwrap();
        std::fs::write(&lbl_a, b"0 0.5 0.5 0.2 0.2").unwrap();
        std::fs::write(&img_b, b"img-b").unwrap();
        std::fs::write(&lbl_b, b"1 0.5 0.5 0.2 0.2").unwrap();

        let mut initial_dist = HashMap::new();
        initial_dist.insert("cat".to_string(), 2);
        initial_dist.insert("dog".to_string(), 1);

        let mut dataset = UnifiedDataset {
            info: DatasetInfo {
                name: "test".to_string(),
                path: temp_dir.to_string_lossy().to_string(),
                total_images: 2,
                total_annotations: 3,
                class_distribution: initial_dist,
            task_type: Default::default(),
            kpt_shape: None,
            },
            images: vec![
                UnifiedImage {
                    id: 10,
                    file_name: "a.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![
                        make_ann(0, 10, 0, BBox::new(10.0, 10.0, 20.0, 20.0)),
                        make_ann(1, 10, 0, BBox::new(30.0, 30.0, 20.0, 20.0)),
                    ],
                    source_format: DetectedFormat::YOLO { classes_file: None },
                    source_path: format!("file://{}", img_a.to_string_lossy()),
                },
                UnifiedImage {
                    id: 20,
                    file_name: "b.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![make_ann(2, 20, 1, BBox::new(15.0, 15.0, 25.0, 25.0))],
                    source_format: DetectedFormat::YOLO { classes_file: None },
                    source_path: img_b.to_string_lossy().to_string(),
                },
            ],
            categories: vec![
                Category {
                    id: 0,
                    name: "cat".to_string(),
                    supercategory: None,
                    color: "#ff0000".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
                Category {
                    id: 1,
                    name: "dog".to_string(),
                    supercategory: None,
                    color: "#00ff00".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
            ],
        };

        delete_dataset_images_inner(&mut dataset, &[10], true).unwrap();

        let img_a_exists = img_a.exists();
        let lbl_a_exists = lbl_a.exists();
        let img_b_exists = img_b.exists();
        let lbl_b_exists = lbl_b.exists();
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert!(!img_a_exists);
        assert!(!lbl_a_exists);
        assert!(img_b_exists);
        assert!(lbl_b_exists);
        assert_eq!(dataset.images.len(), 1);
        assert_eq!(dataset.images[0].id, 20);
        assert_eq!(dataset.info.total_images, 1);
        assert_eq!(dataset.info.total_annotations, 1);
        assert_eq!(dataset.info.class_distribution.get("cat"), None);
        assert_eq!(dataset.info.class_distribution.get("dog"), Some(&1));
    }

    #[test]
    fn delete_files_never_touches_non_images_or_files_outside_dataset() {
        let base = std::env::temp_dir().join(format!("dm_delete_guard_{}", uuid::Uuid::new_v4()));
        let root = base.join("dataset");
        let images_dir = root.join("images");
        std::fs::create_dir_all(&images_dir).unwrap();
        // Victim files a malicious annotation file points at.
        let secret = base.join("secret.txt");
        std::fs::write(&secret, b"secret").unwrap();
        let outside_dir = base.join("other");
        std::fs::create_dir_all(outside_dir.join("labels")).unwrap();
        std::fs::create_dir_all(outside_dir.join("imgs")).unwrap();
        let outside_img = outside_dir.join("imgs").join("notes.jpg");
        let outside_lbl = outside_dir.join("labels").join("notes.txt");
        std::fs::write(&outside_img, b"img").unwrap();
        std::fs::write(&outside_lbl, b"user notes").unwrap();
        // COCO image whose stem collides with an unrelated user text file.
        let coco_img = images_dir.join("readme.jpg");
        let unrelated = images_dir.join("readme.txt");
        std::fs::write(&coco_img, b"img").unwrap();
        std::fs::write(&unrelated, b"keep me").unwrap();

        let mk = |id: u64, path: &Path, fmt: DetectedFormat| UnifiedImage {
            id,
            file_name: "x.jpg".to_string(),
            width: 10,
            height: 10,
            annotations: vec![],
            source_format: fmt,
            source_path: path.to_string_lossy().to_string(),
        };
        let coco = || DetectedFormat::COCO { annotation_file: String::new() };
        let mut dataset = UnifiedDataset {
            info: DatasetInfo {
                path: root.to_string_lossy().to_string(),
                ..DatasetInfo::default()
            },
            images: vec![
                mk(1, &secret, coco()),
                mk(2, &outside_img, DetectedFormat::YOLO { classes_file: None }),
                mk(3, &coco_img, coco()),
            ],
            categories: vec![],
        };

        delete_dataset_images_inner(&mut dataset, &[1, 2, 3], true).unwrap();

        let secret_exists = secret.exists();
        let outside_lbl_exists = outside_lbl.exists();
        let outside_img_exists = outside_img.exists();
        let unrelated_exists = unrelated.exists();
        let coco_img_exists = coco_img.exists();
        let _ = std::fs::remove_dir_all(&base);

        assert!(secret_exists, "non-image file must never be deleted");
        assert!(outside_lbl_exists, "labels outside the dataset root must not be deleted");
        assert!(outside_img_exists, "images outside the dataset root must not be deleted");
        assert!(unrelated_exists, "COCO datasets have no per-image .txt sidecars");
        assert!(!coco_img_exists);
        assert!(dataset.images.is_empty());
    }

    #[test]
    fn security_config_stays_locked_down() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let sec = &conf["app"]["security"];
        let csp = sec["csp"].as_str().unwrap();
        let script_src = csp
            .split(';')
            .map(str::trim)
            .find(|d| d.starts_with("script-src"))
            .expect("CSP must define script-src");
        assert!(!script_src.contains("unsafe-inline") && !script_src.contains("unsafe-eval"));
        assert!(csp.contains("object-src 'none'"));

        // The asset protocol must not expose the whole disk to the webview: only images.
        let allow = sec["assetProtocol"]["scope"]["allow"].as_array().expect("scope.allow list");
        assert!(!allow.is_empty());
        for pattern in allow {
            let pattern = pattern.as_str().unwrap();
            assert!(pattern.starts_with("**/*.") && pattern.len() > "**/*.".len(), "{pattern}");
        }

        // An updater without a signing key must not be reachable from the webview.
        let caps: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let perms: Vec<&str> = caps["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p.as_str())
            .collect();
        let pubkey = conf["plugins"]["updater"]["pubkey"].as_str().unwrap_or("");
        if pubkey.trim().is_empty() {
            assert!(!perms.iter().any(|p| p.starts_with("updater:")));
        }
    }

    #[test]
    fn thumbnail_size_is_clamped() {
        assert_eq!(clamp_thumbnail_size(None), 256);
        assert_eq!(clamp_thumbnail_size(Some(0)), 1);
        assert_eq!(clamp_thumbnail_size(Some(u32::MAX)), MAX_THUMBNAIL_SIZE);
    }

    #[test]
    fn thumbnail_cache_stats_and_clear_work_on_temp_dir() {
        let cache_dir =
            std::env::temp_dir().join(format!("dm_thumb_cache_test_{}", uuid::Uuid::new_v4()));
        let missing_stats = thumbnail_cache_stats_in_dir(&cache_dir);
        assert_eq!(missing_stats.bytes, 0);
        assert_eq!(missing_stats.file_count, 0);
        assert_eq!(clear_thumbnail_cache_in_dir(&cache_dir).unwrap(), 0);
        assert!(!cache_dir.exists());

        let nested = cache_dir.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let file_a = cache_dir.join("a.jpg");
        let file_b = nested.join("b.jpg");
        std::fs::write(&file_a, b"abc").unwrap();
        std::fs::write(&file_b, b"12345").unwrap();

        let before = thumbnail_cache_stats_in_dir(&cache_dir);
        let freed = clear_thumbnail_cache_in_dir(&cache_dir).unwrap();
        let after = thumbnail_cache_stats_in_dir(&cache_dir);
        let a_exists = file_a.exists();
        let b_exists = file_b.exists();
        let _ = std::fs::remove_dir_all(&cache_dir);

        assert_eq!(before.bytes, 8);
        assert_eq!(before.file_count, 2);
        assert_eq!(freed, 8);
        assert_eq!(after.bytes, 0);
        assert_eq!(after.file_count, 0);
        assert!(!a_exists);
        assert!(!b_exists);
    }

    #[test]
    fn delete_dataset_images_removes_multiple_and_updates_stats() {
        let mut dataset = UnifiedDataset {
            info: DatasetInfo::default(),
            images: vec![
                UnifiedImage {
                    id: 1,
                    file_name: "a.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![make_ann(0, 1, 0, BBox::new(5.0, 5.0, 10.0, 10.0))],
                    source_format: DetectedFormat::Unknown,
                    source_path: "nonexistent_a.jpg".to_string(),
                },
                UnifiedImage {
                    id: 2,
                    file_name: "b.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![make_ann(1, 2, 0, BBox::new(5.0, 5.0, 10.0, 10.0))],
                    source_format: DetectedFormat::Unknown,
                    source_path: "nonexistent_b.jpg".to_string(),
                },
                UnifiedImage {
                    id: 3,
                    file_name: "c.jpg".to_string(),
                    width: 100,
                    height: 100,
                    annotations: vec![make_ann(2, 3, 1, BBox::new(5.0, 5.0, 10.0, 10.0))],
                    source_format: DetectedFormat::Unknown,
                    source_path: "nonexistent_c.jpg".to_string(),
                },
            ],
            categories: vec![
                Category {
                    id: 0,
                    name: "cat".to_string(),
                    supercategory: None,
                    color: "#ff0000".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
                Category {
                    id: 1,
                    name: "dog".to_string(),
                    supercategory: None,
                    color: "#00ff00".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
            ],
        };

        delete_dataset_images_inner(&mut dataset, &[1, 2], false).unwrap();
        assert_eq!(dataset.images.len(), 1);
        assert_eq!(dataset.images[0].id, 3);
        assert_eq!(dataset.info.total_images, 1);
        assert_eq!(dataset.info.total_annotations, 1);
        assert_eq!(dataset.info.class_distribution.get("cat"), None);
        assert_eq!(dataset.info.class_distribution.get("dog"), Some(&1));
    }

    #[test]
    fn update_image_annotations_updates_memory_stats_and_yolo_txt() {
        let temp_dir = std::env::temp_dir().join(format!("dm_update_ann_{}", uuid::Uuid::new_v4()));
        let images_dir = temp_dir.join("images");
        let labels_dir = temp_dir.join("labels");
        std::fs::create_dir_all(&images_dir).unwrap();
        std::fs::create_dir_all(&labels_dir).unwrap();

        let img_a = images_dir.join("a.jpg");
        let lbl_a = labels_dir.join("a.txt");
        std::fs::write(&img_a, b"img-a").unwrap();
        std::fs::write(&lbl_a, b"0 0.2 0.2 0.2 0.2\n0 0.7 0.7 0.2 0.2\n").unwrap();

        let mut initial_dist = HashMap::new();
        initial_dist.insert("cat".to_string(), 2);

        let mut dataset = UnifiedDataset {
            info: DatasetInfo {
                name: "test".to_string(),
                path: temp_dir.to_string_lossy().to_string(),
                total_images: 1,
                total_annotations: 2,
                class_distribution: initial_dist,
                task_type: Default::default(),
                kpt_shape: None,
            },
            images: vec![UnifiedImage {
                id: 10,
                file_name: "a.jpg".to_string(),
                width: 100,
                height: 100,
                annotations: vec![
                    make_ann(0, 10, 0, BBox::new(10.0, 10.0, 20.0, 20.0)),
                    make_ann(1, 10, 0, BBox::new(60.0, 60.0, 20.0, 20.0)),
                ],
                source_format: DetectedFormat::YOLO { classes_file: None },
                source_path: format!("file://{}", img_a.to_string_lossy()),
            }],
            categories: vec![
                Category {
                    id: 0,
                    name: "cat".to_string(),
                    supercategory: None,
                    color: "#ff0000".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
                Category {
                    id: 5,
                    name: "dog".to_string(),
                    supercategory: None,
                    color: "#00ff00".to_string(),
                    keypoint_names: None,
                    skeleton: None,
                },
            ],
        };

        let mut updated_ann = make_ann(0, 999, 5, BBox::new(10.0, 20.0, 40.0, 60.0));
        updated_ann.area = 0.0;

        update_image_annotations_inner(&mut dataset, 10, vec![updated_ann], true).unwrap();
        let disk_after_update = std::fs::read_to_string(&lbl_a).unwrap();
        let updated_len = dataset.images[0].annotations.len();
        let updated_image_id = dataset.images[0].annotations[0].image_id;
        let updated_area = dataset.images[0].annotations[0].area;
        let total_after_update = dataset.info.total_annotations;
        let cat_count_after_update = dataset.info.class_distribution.get("cat").copied();
        let dog_count_after_update = dataset.info.class_distribution.get("dog").copied();
        let task_type_after_update = dataset.info.task_type;

        update_image_annotations_inner(&mut dataset, 10, vec![], true).unwrap();
        let disk_after_clear = std::fs::read_to_string(&lbl_a).unwrap();

        let missing_res = update_image_annotations_inner(&mut dataset, 9999, vec![], false);
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert_eq!(updated_len, 1);
        assert_eq!(updated_image_id, 10);
        assert!((updated_area - 2400.0).abs() < 1e-4);
        assert_eq!(total_after_update, 1);
        assert_eq!(cat_count_after_update, None);
        assert_eq!(dog_count_after_update, Some(1));
        assert_eq!(task_type_after_update, crate::formats::unified::TaskType::Detection);
        assert_eq!(disk_after_update, "1 0.300000 0.500000 0.400000 0.600000\n");
        assert_eq!(disk_after_clear, "");
        assert_eq!(dataset.info.total_annotations, 0);
        assert!(missing_res.is_err());
    }

    #[test]
    fn yolo_split_layout_labels_are_saved_and_deleted_in_labels_split_dir() {
        let root = std::env::temp_dir().join(format!("dm_split_layout_{}", uuid::Uuid::new_v4()));
        let img = root.join("images").join("val").join("a.jpg");
        let lbl = root.join("labels").join("val").join("a.txt");
        std::fs::create_dir_all(img.parent().unwrap()).unwrap();
        std::fs::create_dir_all(lbl.parent().unwrap()).unwrap();
        std::fs::write(&img, b"img").unwrap();
        std::fs::write(&lbl, "0 0.5 0.5 0.1 0.1\n").unwrap();

        let resolved = resolve_yolo_label_path(&img.to_string_lossy()).unwrap();
        assert_eq!(resolved, lbl);

        // A label that does not exist yet goes to labels/<split>/, not next to the image.
        let img_b = root.join("images").join("val").join("b.jpg");
        std::fs::write(&img_b, b"img").unwrap();
        let resolved_b = resolve_yolo_label_path(&img_b.to_string_lossy()).unwrap();
        assert_eq!(resolved_b, root.join("labels").join("val").join("b.txt"));

        // Flat layout keeps working.
        assert_eq!(
            mirrored_yolo_label_path(&root.join("images").join("c.jpg")),
            Some(root.join("labels").join("c.txt"))
        );

        let item = UnifiedImage {
            id: 0,
            file_name: "a.jpg".to_string(),
            width: 10,
            height: 10,
            annotations: vec![],
            source_format: DetectedFormat::YOLO { classes_file: None },
            source_path: img.to_string_lossy().to_string(),
        };
        let mut dataset = UnifiedDataset {
            info: DatasetInfo { path: root.to_string_lossy().to_string(), ..Default::default() },
            images: vec![item],
            categories: vec![],
        };
        delete_dataset_images_inner(&mut dataset, &[0], true).unwrap();
        let img_gone = !img.exists();
        let lbl_gone = !lbl.exists();
        let _ = std::fs::remove_dir_all(&root);
        assert!(img_gone, "image must be deleted");
        assert!(lbl_gone, "label in labels/<split>/ must be deleted with its image");
    }

    #[test]
    fn approve_image_drafts_clears_draft_flag() {
        let temp_dir = std::env::temp_dir().join(format!("dm_approve_draft_{}", uuid::Uuid::new_v4()));
        let images_dir = temp_dir.join("images");
        let labels_dir = temp_dir.join("labels");
        std::fs::create_dir_all(&images_dir).unwrap();
        std::fs::create_dir_all(&labels_dir).unwrap();

        let img_a = images_dir.join("a.jpg");
        let lbl_a = labels_dir.join("a.txt");
        std::fs::write(&img_a, b"img-a").unwrap();

        let mut draft_ann = make_ann(0, 10, 0, BBox::new(10.0, 20.0, 40.0, 60.0));
        draft_ann.is_draft = true;
        draft_ann.confidence = Some(0.85);

        let mut dataset = UnifiedDataset {
            info: DatasetInfo::default(),
            images: vec![UnifiedImage {
                id: 10,
                file_name: "a.jpg".to_string(),
                width: 100,
                height: 100,
                annotations: vec![draft_ann],
                source_format: DetectedFormat::YOLO { classes_file: None },
                source_path: format!("file://{}", img_a.to_string_lossy()),
            }],
            categories: vec![Category {
                id: 0,
                name: "cat".to_string(),
                supercategory: None,
                color: "#ff0000".to_string(),
                keypoint_names: None,
                skeleton: None,
            }],
        };

        approve_image_drafts_inner(&mut dataset, 10, true).unwrap();
        let disk_content = std::fs::read_to_string(&lbl_a).unwrap();
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert!(!dataset.images[0].annotations[0].is_draft);
        assert_eq!(dataset.images[0].annotations[0].confidence, Some(0.85));
        assert_eq!(disk_content, "0 0.300000 0.500000 0.400000 0.600000\n");
    }

    #[test]
    fn analyze_dataset_quality_selects_best_representative_and_detects_blur() {
        let temp_dir =
            std::env::temp_dir().join(format!("dm_quality_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let write_luma_png = |name: &str, f: &dyn Fn(u32, u32) -> u8| -> PathBuf {
            let mut img = image::GrayImage::new(64, 64);
            for y in 0..64u32 {
                for x in 0..64u32 {
                    img.put_pixel(x, y, image::Luma([f(x, y)]));
                }
            }
            let p = temp_dir.join(name);
            DynamicImage::ImageLuma8(img).save(&p).unwrap();
            p
        };

        // Cluster 1: two identical sharp images; id=2 has more annotations so it must be kept.
        let p1 = write_luma_png("dup_fewer.png", &|x, y| {
            let base = ((x / 8) * 25 + (y / 8) * 6).min(190) as i32;
            let detail = if ((x / 3) + (y / 3)) % 2 == 0 { 45 } else { -45 };
            (base + detail).clamp(0, 255) as u8
        });
        let p2 = write_luma_png("dup_more.png", &|x, y| {
            let base = ((x / 8) * 25 + (y / 8) * 6).min(190) as i32;
            let detail = if ((x / 3) + (y / 3)) % 2 == 0 { 45 } else { -45 };
            (base + detail).clamp(0, 255) as u8
        });

        // Cluster 2: two near-duplicate images with 0 annotations; id=4 is sharper than id=3.
        let p3 = write_luma_png("pair_softer.png", &|x, y| {
            let base = (((63 - x) / 8) * 25 + (y / 8) * 6).min(190) as i32;
            let detail = if ((x / 3) + (y / 3)) % 2 == 0 { 22 } else { -22 };
            (base + detail).clamp(0, 255) as u8
        });
        let p4 = write_luma_png("pair_sharper.png", &|x, y| {
            let base = (((63 - x) / 8) * 25 + (y / 8) * 6).min(190) as i32;
            let detail = if ((x / 3) + (y / 3)) % 2 == 0 { 50 } else { -50 };
            (base + detail).clamp(0, 255) as u8
        });

        // Blurry images: smooth gradients with low Laplacian variance, distinct from sharp ones.
        let p5 = write_luma_png("blurry_mid.png", &|x, _y| {
            (128.0 + 40.0 * (x as f64 * std::f64::consts::PI / 16.0).sin()).round() as u8
        });
        let p6 = write_luma_png("blurry_flat.png", &|x, _y| (120 + (x / 32)) as u8);

        let dataset = UnifiedDataset {
            info: DatasetInfo::default(),
            images: vec![
                UnifiedImage {
                    id: 1,
                    file_name: "dup_fewer.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![make_ann(1, 1, 0, BBox::new(4.0, 4.0, 40.0, 40.0))],
                    source_format: DetectedFormat::Unknown,
                    source_path: p1.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 2,
                    file_name: "dup_more.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![
                        make_ann(2, 2, 0, BBox::new(4.0, 4.0, 30.0, 30.0)),
                        make_ann(3, 2, 0, BBox::new(20.0, 20.0, 30.0, 30.0)),
                    ],
                    source_format: DetectedFormat::Unknown,
                    source_path: p2.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 3,
                    file_name: "pair_softer.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: p3.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 4,
                    file_name: "pair_sharper.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: p4.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 5,
                    file_name: "blurry_mid.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: p5.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 6,
                    file_name: "blurry_flat.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: p6.to_string_lossy().to_string(),
                },
            ],
            categories: vec![Category {
                id: 0,
                name: "cat".to_string(),
                supercategory: None,
                color: "#ff0000".to_string(),
                keypoint_names: None,
                skeleton: None,
            }],
        };

        let cfg = QualityAnalysisConfig {
            hamming_threshold: 6,
            blur_threshold: 60.0,
        };
        let report = analyze_dataset_quality_inner(&dataset, &cfg);
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert_eq!(report.analyzed_images, 6);
        assert_eq!(report.near_duplicate_clusters.len(), 2);
        assert_eq!(report.near_duplicate_count, 2);

        let ann_cluster = report
            .near_duplicate_clusters
            .iter()
            .find(|c| c.keep_image_id == 2 || c.duplicate_image_ids.contains(&2))
            .expect("cluster with images 1 and 2");
        assert_eq!(ann_cluster.keep_image_id, 2);
        assert_eq!(ann_cluster.duplicate_image_ids, vec![1]);
        assert!((ann_cluster.avg_similarity_pct - 100.0).abs() < 1e-4);

        let sharp_cluster = report
            .near_duplicate_clusters
            .iter()
            .find(|c| c.keep_image_id == 4 || c.duplicate_image_ids.contains(&4))
            .expect("cluster with images 3 and 4");
        assert_eq!(sharp_cluster.keep_image_id, 4);
        assert_eq!(sharp_cluster.duplicate_image_ids, vec![3]);

        let blurry_ids: Vec<u64> = report.blurry_items.iter().map(|b| b.image_id).collect();
        assert_eq!(blurry_ids, vec![6, 5]);
        assert!(report.blurry_items[0].sharpness_score <= report.blurry_items[1].sharpness_score);
        assert!(report.blurry_items.iter().all(|b| b.sharpness_score < cfg.blur_threshold));
    }

    #[test]
    fn analyze_dataset_quality_uses_cache_across_threshold_and_bbox_updates() {
        let temp_dir =
            std::env::temp_dir().join(format!("dm_quality_cache_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let write_luma_png = |name: &str, f: &dyn Fn(u32, u32) -> u8| -> PathBuf {
            let mut img = image::GrayImage::new(64, 64);
            for y in 0..64u32 {
                for x in 0..64u32 {
                    img.put_pixel(x, y, image::Luma([f(x, y)]));
                }
            }
            let p = temp_dir.join(name);
            DynamicImage::ImageLuma8(img).save(&p).unwrap();
            p
        };

        let p_dup_a = write_luma_png("dup_a.png", &|x, y| {
            let base = ((x / 8) * 25 + (y / 8) * 6).min(190) as i32;
            let detail = if ((x / 3) + (y / 3)) % 2 == 0 { 45 } else { -45 };
            (base + detail).clamp(0, 255) as u8
        });
        let p_dup_b = write_luma_png("dup_b.png", &|x, y| {
            let mut base = ((x / 8) * 25 + (y / 8) * 6).min(190) as i32;
            if y < 8 && x < 16 {
                base += 80;
            }
            let detail = if ((x / 3) + (y / 3)) % 2 == 0 { 30 } else { -30 };
            (base + detail).clamp(0, 255) as u8
        });
        let p_bokeh = write_luma_png("bokeh_subject.png", &|x, y| {
            if (16..48).contains(&x) && (16..48).contains(&y) {
                if ((x / 4) + (y / 4)) % 2 == 0 {
                    235
                } else {
                    20
                }
            } else {
                120
            }
        });
        let p_soft = write_luma_png("mid_soft.png", &|x, _y| {
            (128.0 + 40.0 * (x as f64 * std::f64::consts::PI / 8.0).sin()).round() as u8
        });

        let mut dataset = UnifiedDataset {
            info: DatasetInfo::default(),
            images: vec![
                UnifiedImage {
                    id: 10,
                    file_name: "dup_a.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: p_dup_a.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 11,
                    file_name: "dup_b.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: p_dup_b.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 12,
                    file_name: "bokeh_subject.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![make_ann(1, 12, 0, BBox::new(16.0, 16.0, 32.0, 32.0))],
                    source_format: DetectedFormat::Unknown,
                    source_path: p_bokeh.to_string_lossy().to_string(),
                },
                UnifiedImage {
                    id: 13,
                    file_name: "mid_soft.png".to_string(),
                    width: 64,
                    height: 64,
                    annotations: vec![],
                    source_format: DetectedFormat::Unknown,
                    source_path: p_soft.to_string_lossy().to_string(),
                },
            ],
            categories: vec![Category {
                id: 0,
                name: "cat".to_string(),
                supercategory: None,
                color: "#ff0000".to_string(),
                keypoint_names: None,
                skeleton: None,
            }],
        };

        // Pass 1: cold cache with strict thresholds.
        let cfg_strict = QualityAnalysisConfig {
            hamming_threshold: 0,
            blur_threshold: 5.0,
        };
        let (report_1, hits_1, misses_1) = analyze_dataset_quality_with_stats(&dataset, &cfg_strict);
        assert_eq!(hits_1, 0);
        assert_eq!(misses_1, 4);
        assert_eq!(report_1.analyzed_images, 4);
        assert_eq!(report_1.near_duplicate_count, 0);
        assert!(report_1.blurry_items.is_empty());

        // Pass 2: repeat scan with adjusted thresholds must hit cache for all 4 images.
        let cfg_relaxed = QualityAnalysisConfig {
            hamming_threshold: 10,
            blur_threshold: 60.0,
        };
        let report_inner = analyze_dataset_quality_inner(&dataset, &cfg_relaxed);
        let (report_2, hits_2, misses_2) =
            analyze_dataset_quality_with_stats(&dataset, &cfg_relaxed);
        assert_eq!(hits_2, 4);
        assert_eq!(misses_2, 0);
        assert_eq!(report_2.analyzed_images, 4);
        assert_eq!(report_inner.near_duplicate_count, 1);
        assert_eq!(report_2.near_duplicate_clusters.len(), 1);
        assert_eq!(report_2.near_duplicate_clusters[0].keep_image_id, 10);
        assert_eq!(
            report_2.near_duplicate_clusters[0].duplicate_image_ids,
            vec![11]
        );
        let blurry_2: Vec<u64> = report_2.blurry_items.iter().map(|b| b.image_id).collect();
        assert_eq!(blurry_2, vec![13]);
        assert_eq!(
            report_inner
                .blurry_items
                .iter()
                .map(|b| b.image_id)
                .collect::<Vec<_>>(),
            blurry_2
        );

        // Pass 3: changing a bbox invalidates only that image's cache entry and recomputes sharpness.
        dataset.images[2].annotations =
            vec![make_ann(1, 12, 0, BBox::new(0.0, 0.0, 12.0, 12.0))];
        let (report_3, hits_3, misses_3) =
            analyze_dataset_quality_with_stats(&dataset, &cfg_relaxed);
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert_eq!(hits_3, 3);
        assert_eq!(misses_3, 1);
        let blurry_3: Vec<u64> = report_3.blurry_items.iter().map(|b| b.image_id).collect();
        assert_eq!(blurry_3, vec![12, 13]);
    }

    fn sample_for_edits() -> (PathBuf, UnifiedDataset) {
        let root = std::env::temp_dir().join(format!("dm_edits_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("images")).unwrap();
        std::fs::create_dir_all(root.join("labels")).unwrap();
        image::RgbImage::new(32, 32).save(root.join("images/a.jpg")).unwrap();
        std::fs::write(root.join("labels/a.txt"), "0 0.5 0.5 0.2 0.2\n").unwrap();
        let dataset = workspace::scanner::scan_workspace(&root, None).unwrap();
        (root, dataset)
    }

    #[test]
    fn stale_scan_and_edit_results_cannot_replace_newer_data() {
        let mut cache = DatasetCache::default();
        let old = cache.begin_scan();
        let current = cache.begin_scan();
        let mut ds = UnifiedDataset::default();
        ds.info.path = "current".to_string();
        cache.publish(current, &ds).unwrap();
        assert!(cache.publish(old, &UnifiedDataset::default()).is_err());
        let revision = cache.revision;
        cache.edit(|active| {
            active.info.name = "edited".to_string();
            Ok(())
        }).unwrap();
        assert!(cache.publish(revision, &ds).is_err());
        let active = cache.data.unwrap();
        assert_eq!(active.info.path, "current");
        assert_eq!(active.info.name, "edited");
    }

    #[test]
    fn loaded_class_names_reach_exports_without_modifying_source_files() {
        let (root, mut ds) = sample_for_edits();
        let path = ds.info.path.clone();
        assert!(apply_class_names(&mut ds, "other", vec!["car".into()]).is_err());
        assert!(apply_class_names(&mut ds, &path, vec![]).is_err());
        apply_class_names(&mut ds, &path, vec!["cat".into()]).unwrap();
        assert_eq!(ds.info.class_distribution.get("cat"), Some(&1));
        let out = root.join("exports");
        formats::yolo::write_yolo_dataset(&ds, &out, ConvertOptions {
            class_mapping: None,
            normalize_coordinates: None,
            output_dir: None,
            export_zip: None,
        }).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("classes.txt")).unwrap().trim(), "cat");
        assert!(!root.join("classes.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_batch_rolls_back_completed_moves() {
        let (root, _) = sample_for_edits();
        let image = root.join("images/a.jpg");
        let temp = root.join("moved.jpg");
        let label = root.join("labels/a.txt");
        let moves = vec![(image.clone(), temp.clone()), (label.clone(), temp.clone())];
        assert!(move_batch(&moves, || Ok(())).is_err());
        assert!(image.is_file() && label.is_file() && !temp.exists());
        let result = move_batch(&moves[..1], || Err::<(), _>("rescan failed".to_string()));
        assert!(result.is_err());
        assert!(image.is_file() && !temp.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_trash_move_preserves_dataset_and_statistics() {
        let (root, mut ds) = sample_for_edits();
        let id = ds.images[0].id;
        std::fs::write(root.join(".dm-trash"), b"occupied").unwrap();
        assert!(delete_dataset_images_inner(&mut ds, &[id], true).is_err());
        assert!(root.join("images/a.jpg").exists());
        assert_eq!(ds.images.len(), 1);
        assert_eq!(ds.info.total_annotations, 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_conflict_can_be_retried_without_partial_changes() {
        let (root, mut ds) = sample_for_edits();
        let id = ds.images[0].id;
        let (_, batch, _) = delete_dataset_images_inner(&mut ds, &[id], true).unwrap();
        let batch = batch.unwrap();
        let label = root.join("labels/a.txt");
        std::fs::write(&label, "new").unwrap();
        assert!(restore_deleted_images_inner(&root, &batch).is_err());
        assert!(!root.join("images/a.jpg").exists());
        assert_eq!(std::fs::read_to_string(&label).unwrap(), "new");
        std::fs::remove_file(&label).unwrap();
        let extra = root.join(".dm-trash").join(&batch).join("keep.txt");
        std::fs::write(&extra, "keep").unwrap();
        let restored = restore_deleted_images_inner(&root, &batch).unwrap();
        assert_eq!(restored.info.total_annotations, 1);
        assert_eq!(std::fs::read_to_string(extra).unwrap(), "keep");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_label_write_preserves_annotations_and_draft_state() {
        let (root, mut ds) = sample_for_edits();
        let id = ds.images[0].id;
        ds.images[0].annotations[0].is_draft = true;
        std::fs::remove_file(root.join("labels/a.txt")).unwrap();
        std::fs::create_dir(root.join("labels/a.txt")).unwrap();
        assert!(approve_image_drafts_inner(&mut ds, id, true).is_err());
        assert!(ds.images[0].annotations[0].is_draft);
        assert!(update_image_annotations_inner(&mut ds, id, vec![], true).is_err());
        assert_eq!(ds.images[0].annotations.len(), 1);
        assert_eq!(ds.info.total_annotations, 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleting_yolo_image_preserves_unrelated_same_name_text() {
        let (root, mut ds) = sample_for_edits();
        let id = ds.images[0].id;
        let notes = root.join("images/a.txt");
        std::fs::write(&notes, "notes").unwrap();
        delete_dataset_images_inner(&mut ds, &[id], true).unwrap();
        assert_eq!(std::fs::read_to_string(notes).unwrap(), "notes");
        assert!(!root.join("labels/a.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recoverable_delete_moves_to_dm_trash_and_restores_yolo_image_and_label() {
        let temp_dir =
            std::env::temp_dir().join(format!("dm_trash_restore_{}", uuid::Uuid::new_v4()));
        let images_dir = temp_dir.join("images");
        let labels_dir = temp_dir.join("labels");
        std::fs::create_dir_all(&images_dir).unwrap();
        std::fs::create_dir_all(&labels_dir).unwrap();

        let img_a = images_dir.join("a.jpg");
        let lbl_a = labels_dir.join("a.txt");
        let img_b = images_dir.join("b.jpg");
        let lbl_b = labels_dir.join("b.txt");
        image::RgbImage::from_pixel(32, 32, image::Rgb([120, 140, 160]))
            .save(&img_a)
            .unwrap();
        image::RgbImage::from_pixel(32, 32, image::Rgb([60, 80, 100]))
            .save(&img_b)
            .unwrap();
        let lbl_a_content = "0 0.5 0.5 0.2 0.2\n";
        std::fs::write(&lbl_a, lbl_a_content).unwrap();
        std::fs::write(&lbl_b, "1 0.5 0.5 0.3 0.3\n").unwrap();
        std::fs::write(temp_dir.join("data.yaml"), "names: [cat, dog]\n").unwrap();

        let scanned = workspace::scanner::scan_workspace(&temp_dir, None).unwrap();
        assert_eq!(scanned.images.len(), 2);
        let id_a = scanned
            .images
            .iter()
            .find(|i| i.file_name == "a.jpg")
            .unwrap()
            .id;

        LAST_DATASET.lock().data = Some(scanned);

        let rt = tokio::runtime::Runtime::new().unwrap();
        let del_resp = rt
            .block_on(delete_dataset_images_recoverable(vec![id_a], true))
            .unwrap();

        let batch_id = del_resp.trash_batch_id.expect("expected trash_batch_id");
        assert_eq!(del_resp.trashed_count, 2);
        assert_eq!(del_resp.removed_ids, vec![id_a]);
        {
            let guard = LAST_DATASET.lock();
            let ds = guard.data.as_ref().unwrap();
            assert_eq!(ds.images.len(), 1);
            assert_eq!(ds.images[0].file_name, "b.jpg");
        }
        assert!(!img_a.exists());
        assert!(!lbl_a.exists());
        assert!(img_b.exists());
        assert!(lbl_b.exists());

        let batch_dir = temp_dir.join(".dm-trash").join(&batch_id);
        let manifest_path = batch_dir.join("manifest.json");
        assert!(manifest_path.is_file());
        let manifest: TrashManifest =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(manifest.batch_id, batch_id);
        assert_eq!(manifest.entries.len(), 2);
        for entry in &manifest.entries {
            assert!(batch_dir.join(&entry.trashed_name).is_file());
        }

        let rescanned_while_trashed = workspace::scanner::scan_workspace(&temp_dir, None).unwrap();
        assert_eq!(rescanned_while_trashed.images.len(), 1);
        assert_eq!(rescanned_while_trashed.images[0].file_name, "b.jpg");

        assert!(rt.block_on(restore_deleted_images(String::new())).is_err());
        assert!(rt.block_on(restore_deleted_images("../evil".to_string())).is_err());

        let restored = rt.block_on(restore_deleted_images(batch_id.clone())).unwrap();
        let restored_in_memory = LAST_DATASET.lock().data.clone();
        LAST_DATASET.lock().data = None;

        let img_a_restored = img_a.is_file();
        let lbl_a_restored = lbl_a.is_file();
        let lbl_a_read = std::fs::read_to_string(&lbl_a).ok();
        let batch_exists = batch_dir.exists();
        let trash_exists = temp_dir.join(".dm-trash").exists();
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert!(img_a_restored);
        assert!(lbl_a_restored);
        assert_eq!(lbl_a_read.as_deref(), Some(lbl_a_content));
        assert!(!batch_exists);
        assert!(!trash_exists);
        assert_eq!(restored.images.len(), 2);
        assert_eq!(restored.info.total_images, 2);
        assert_eq!(restored.info.total_annotations, 2);
        assert!(restored
            .images
            .iter()
            .any(|img| img.file_name == "a.jpg" && img.annotations.len() == 1));
        assert_eq!(restored_in_memory.map(|d| d.images.len()), Some(2));
    }

    #[test]
    fn generate_sample_yolo_dataset_creates_valid_yolo_structure() {
        let temp_dir =
            std::env::temp_dir().join(format!("dm_sample_yolo_{}", uuid::Uuid::new_v4()));
        generate_sample_yolo_dataset(&temp_dir).unwrap();

        let scanned = workspace::scanner::scan_workspace(&temp_dir, None).unwrap();
        let classes_txt = std::fs::read_to_string(temp_dir.join("classes.txt")).unwrap();
        let data_yaml = std::fs::read_to_string(temp_dir.join("data.yaml")).unwrap();
        let val_03_lbl = std::fs::read_to_string(temp_dir.join("labels/val/val_03.txt")).unwrap();
        let health = compute_dataset_health(&scanned);
        let quality = analyze_dataset_quality_inner(
            &scanned,
            &QualityAnalysisConfig {
                hamming_threshold: 6,
                blur_threshold: 60.0,
            },
        );
        let _ = std::fs::remove_dir_all(&temp_dir);

        assert_eq!(scanned.images.len(), 12);
        assert_eq!(scanned.categories.len(), 3);
        let names: Vec<&str> = scanned.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["car", "person", "traffic_light"]);
        assert!(classes_txt.contains("car") && classes_txt.contains("traffic_light"));
        assert!(data_yaml.contains("train: images/train") && data_yaml.contains("val: images/val"));
        assert!(val_03_lbl.is_empty());
        assert_eq!(health.empty_images, 1);
        let train_01_id = scanned
            .images
            .iter()
            .find(|i| i.file_name == "train_01.jpg")
            .unwrap()
            .id;
        let train_08_id = scanned
            .images
            .iter()
            .find(|i| i.file_name == "train_08.jpg")
            .unwrap()
            .id;
        assert!(quality.near_duplicate_clusters.iter().any(|c| {
            let mut ids = c.duplicate_image_ids.clone();
            ids.push(c.keep_image_id);
            ids.contains(&train_01_id) && ids.contains(&train_08_id)
        }));
        assert!(quality.blurry_items.iter().any(|b| b.file_name == "train_09.jpg"));
    }
}