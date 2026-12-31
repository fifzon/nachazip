//! Tauri 命令层：把 engine/service 核心逻辑包装为前端可调用的命令。
//!
//! 每个命令通过 `#[tauri::command]` 标记，前端通过 `invoke` 调用。
//! 长任务在 Tauri 异步运行时执行，通过 `AppHandle::emit` 推送进度事件
//! （`task-progress` / `task-finished`）。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::app::{LaunchAction, ProgressEvent, TauriState};
use crate::config::settings::{self, Settings, ThemeSetting};
use crate::engine::{ArchiveEntry, ArchiveFormat, EngineError, OverwritePolicy, ProgressCallback};
use crate::service::{
    compress as svc_compress,
    decompress as svc_decompress,
    delete as svc_delete,
    repair as svc_repair,
};
use crate::utils::{file_assoc, path_utils, shell_menu, sysicon, updater};

// ============================================================================
// 响应类型
// ============================================================================

#[derive(Debug, Serialize)]
pub struct CommandResult<T> {
    pub ok: bool,
    pub data: Option<T>,
    pub error: Option<String>,
}

impl<T> CommandResult<T> {
    pub fn ok(data: T) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(message.into()),
        }
    }
}

// ============================================================================
// 请求/响应 DTO
// ============================================================================

#[derive(Debug, Serialize, Clone)]
pub struct ArchiveEntryDto {
    pub name: String,
    pub size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
    pub modified: Option<String>,
    pub ratio: Option<f64>,
    pub encrypted: bool,
}

#[derive(Debug, Serialize)]
pub struct ArchiveInfoDto {
    pub archive: String,
    pub format: String,
    pub format_display: String,
    pub supports_write: bool,
    pub is_encrypted: bool,
    pub is_split: bool,
    pub entries: Vec<ArchiveEntryDto>,
}

#[derive(Debug, Serialize, Clone)]
pub struct BrowseItemDto {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct RootDto {
    pub label: String,
    pub path: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct AssocStateDto {
    pub ext: String,
    pub associated: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct SettingsDto {
    pub theme: String,
    pub language: String,
    pub default_format: String,
    pub default_level: u32,
    pub default_folder: Option<String>,
    pub resolved_default_folder: String,
    pub file_associations: Vec<String>,
    pub shell_menu: bool,
    pub associations: Vec<AssocStateDto>,
    pub shell_menu_installed: bool,
    pub assoc_supported: bool,
    pub shell_menu_supported: bool,
    pub config_path: String,
    pub app_version: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsInput {
    pub theme: String,
    #[serde(default)]
    pub language: Option<String>,
    pub default_format: String,
    pub default_level: u32,
    pub default_folder: Option<String>,
    #[serde(default)]
    pub file_associations: Vec<String>,
    #[serde(default)]
    pub shell_menu: bool,
}

// ============================================================================
// 内部工具
// ============================================================================

static TASK_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_task_id(prefix: &str) -> String {
    let seq = TASK_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{seq}")
}

fn progress_callback(app: AppHandle, task_id: String, kind: &'static str) -> ProgressCallback {
    Arc::new(move |file, processed, total| {
        let _ = app.emit(
            "task-progress",
            ProgressEvent {
                task_id: task_id.clone(),
                kind: kind.to_string(),
                file: file.to_string(),
                processed,
                total,
            },
        );
    })
}

fn finish_task(
    app: &AppHandle,
    task_id: String,
    kind: &'static str,
    result: Result<String, EngineError>,
) -> CommandResult<String> {
    match result {
        Ok(message) => {
            let _ = app.emit(
                "task-finished",
                crate::app::FinishedEvent {
                    task_id,
                    kind: kind.to_string(),
                    success: true,
                    message: message.clone(),
                },
            );
            CommandResult::ok(message)
        }
        Err(error) => {
            let cancelled = matches!(error, EngineError::Canceled);
            let message = if cancelled {
                "任务已取消".to_string()
            } else {
                error.to_string()
            };
            let _ = app.emit(
                "task-finished",
                crate::app::FinishedEvent {
                    task_id,
                    kind: kind.to_string(),
                    success: false,
                    message: message.clone(),
                },
            );
            CommandResult::err(message)
        }
    }
}

fn parse_overwrite_policy(value: Option<&str>) -> OverwritePolicy {
    match value.unwrap_or("overwrite").to_lowercase().as_str() {
        "skip" => OverwritePolicy::Skip,
        "rename" => OverwritePolicy::Rename,
        _ => OverwritePolicy::Overwrite,
    }
}

fn theme_to_string(theme: ThemeSetting) -> String {
    match theme {
        ThemeSetting::System => "system",
        ThemeSetting::Light => "light",
        ThemeSetting::Dark => "dark",
        ThemeSetting::LightBlue => "light_blue",
        ThemeSetting::LightGreen => "light_green",
        ThemeSetting::LightRed => "light_red",
        ThemeSetting::LightCyan => "light_cyan",
        ThemeSetting::LightOrange => "light_orange",
    }
    .to_string()
}

fn parse_theme(value: &str) -> Result<ThemeSetting, String> {
    match value.trim().to_lowercase().as_str() {
        "system" => Ok(ThemeSetting::System),
        "light" => Ok(ThemeSetting::Light),
        "dark" => Ok(ThemeSetting::Dark),
        "light_blue" => Ok(ThemeSetting::LightBlue),
        "light_green" => Ok(ThemeSetting::LightGreen),
        "light_red" => Ok(ThemeSetting::LightRed),
        "light_cyan" => Ok(ThemeSetting::LightCyan),
        "light_orange" => Ok(ThemeSetting::LightOrange),
        other => Err(format!("未知主题: {other}")),
    }
}

fn build_bundle_sources(sources: &[String]) -> Vec<crate::config::bundle::BundleSource> {
    sources
        .iter()
        .map(|s| crate::config::bundle::BundleSource {
            path: PathBuf::from(s),
            archive_prefix: None,
            include: None,
            exclude: None,
        })
        .collect()
}

fn build_settings_dto() -> SettingsDto {
    let loaded = settings::load_settings();
    let associations = file_assoc::ASSOC_EXTS
        .iter()
        .map(|ext| AssocStateDto {
            ext: (*ext).to_string(),
            associated: file_assoc::AssocBackend::Registry.probe(ext),
        })
        .collect();
    SettingsDto {
        theme: theme_to_string(loaded.theme),
        language: loaded.language.as_str().to_string(),
        default_format: loaded.default_format.clone(),
        default_level: loaded.default_level,
        default_folder: loaded.default_folder.as_ref().map(|p| p.to_string_lossy().to_string()),
        resolved_default_folder: loaded
            .resolved_default_folder()
            .to_string_lossy()
            .to_string(),
        file_associations: loaded.file_associations.clone(),
        shell_menu: loaded.shell_menu,
        associations,
        shell_menu_installed: shell_menu::is_installed(),
        assoc_supported: file_assoc::supported(),
        shell_menu_supported: shell_menu::supported(),
        config_path: settings::config_path().to_string_lossy().to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

fn is_excluded_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name.eq_ignore_ascii_case("$Recycle.Bin")
}

// ============================================================================
// 归档命令
// ============================================================================

/// 列出归档内所有条目及格式信息。
#[tauri::command]
pub fn list_archive(archive: String, password: Option<String>) -> CommandResult<ArchiveInfoDto> {
    let archive_path = PathBuf::from(&archive);
    let Some(format) = svc_decompress::detect(&archive_path) else {
        return CommandResult::err(format!("不支持的归档格式: {archive}"));
    };
    let entries = match svc_decompress::list(&archive_path, password.as_deref()) {
        Ok(entries) => entries,
        Err(error) => return CommandResult::err(error.to_string()),
    };
    let dtos = entry_dtos(&entries);
    let is_split = is_split_archive(&archive_path);
    let is_encrypted = svc_decompress::is_encrypted(&archive_path);
    CommandResult::ok(ArchiveInfoDto {
        archive,
        format: format.extension().to_string(),
        format_display: format.display_name().to_string(),
        supports_write: format.supports_write(),
        is_encrypted,
        is_split,
        entries: dtos,
    })
}

/// 引擎条目 → 前端 DTO。
fn entry_dtos(entries: &[ArchiveEntry]) -> Vec<ArchiveEntryDto> {
    entries
        .iter()
        .map(|entry| ArchiveEntryDto {
            name: entry.name.clone(),
            size: entry.size,
            compressed_size: entry.compressed_size,
            is_dir: entry.is_dir,
            modified: entry.modified.map(|m| m.to_rfc3339()),
            ratio: entry.ratio(),
            encrypted: entry.encrypted,
        })
        .collect()
}

/// 清理一天前遗留的嵌套归档临时目录（尽力而为，每次嵌套列表时调用）。
fn cleanup_stale_nested_temp_dirs() {
    let Ok(dirs) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return;
    };
    let cutoff = now.as_secs().saturating_sub(86_400);
    for item in dirs.flatten() {
        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name.starts_with("sayhi-nested-") {
            continue;
        }
        let stale = item
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() < cutoff)
            .unwrap_or(false);
        if stale {
            let _ = std::fs::remove_dir_all(item.path());
        }
    }
}

/// 为嵌套归档提取生成唯一的临时目录路径。
fn nested_temp_dir(entry_name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let stem = Path::new(entry_name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive");
    let safe: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!("sayhi-nested-{safe}-{nanos}-{seq}"))
}

/// 列出归档中的嵌套归档：把指定文件条目解压到临时目录后列出其内容（只读预览）。
///
/// `password` 是外层归档密码；`nested_password` 是嵌套归档自身密码。
/// 嵌套归档为加密 ZIP / 7Z 时可无密码列出元数据预览；RAR 文件头加密等
/// 无法打开的情况返回 `PasswordRequired` 错误，前端据此弹出嵌套密码输入框并重试。
/// 临时目录在返回前清理。
#[tauri::command]
pub fn list_nested_archive(
    archive: String,
    entry: String,
    password: Option<String>,
    nested_password: Option<String>,
) -> CommandResult<ArchiveInfoDto> {
    let archive_path = PathBuf::from(&archive);

    // 1. 列出外层归档，确认目标条目存在且为文件。
    let outer = match svc_decompress::list(&archive_path, password.as_deref()) {
        Ok(entries) => entries,
        Err(error) => return CommandResult::err(error.to_string()),
    };
    let Some(target) = outer.iter().find(|e| e.name == entry) else {
        return CommandResult::err(format!("条目不存在: {entry}"));
    };
    if target.is_dir {
        return CommandResult::err("只有归档内的文件条目可以作为嵌套归档打开".to_string());
    }

    // 2. 把条目解压到临时目录（全新目录，覆盖策略无意义，用 Overwrite 兜底）。
    cleanup_stale_nested_temp_dirs();
    let temp_dir = nested_temp_dir(&entry);
    if let Err(error) = std::fs::create_dir_all(&temp_dir) {
        return CommandResult::err(format!("创建临时目录失败: {error}"));
    }
    let wanted = entry.clone();
    let select = move |name: &str| -> bool { name == wanted };
    let noop: ProgressCallback = Arc::new(|_, _, _| {});
    let cancel = AtomicBool::new(false);
    let result = svc_decompress::decompress_selected(
        &archive_path,
        &temp_dir,
        OverwritePolicy::Overwrite,
        password.as_deref(),
        &select,
        noop,
        &cancel,
    )
    .and_then(|_| {
        // 3. 列出嵌套归档。
        let nested_path = temp_dir.join(&entry);
        let Some(format) = svc_decompress::detect(&nested_path) else {
            return Err(EngineError::Other(format!("不是支持的归档格式: {entry}")));
        };
        let entries = svc_decompress::list(&nested_path, nested_password.as_deref())?;
        Ok(ArchiveInfoDto {
            archive: entry.clone(),
            format: format.extension().to_string(),
            format_display: format.display_name().to_string(),
            supports_write: format.supports_write(),
            is_encrypted: svc_decompress::is_encrypted(&nested_path),
            is_split: false,
            entries: entry_dtos(&entries),
        })
    });

    // 4. 无论成败都清理临时目录（预览只读，无需保留）。
    let _ = std::fs::remove_dir_all(&temp_dir);
    match result {
        Ok(dto) => CommandResult::ok(dto),
        Err(error) => CommandResult::err(error.to_string()),
    }
}

/// 解压归档（可只解压选中条目，支持覆盖策略与密码）。
#[tauri::command]
pub async fn extract_archive(
    archive: String,
    dest: String,
    password: Option<String>,
    policy: Option<String>,
    selected: Option<Vec<String>>,
    app: AppHandle,
) -> CommandResult<String> {
    let cancel = app.state::<TauriState>().cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let task_id = next_task_id("extract");
    let progress = progress_callback(app.clone(), task_id.clone(), "extract");

    let archive_path = PathBuf::from(&archive);
    let dest_path = PathBuf::from(&dest);
    let overwrite = parse_overwrite_policy(policy.as_deref());

    let result = match selected {
        Some(list) if !list.is_empty() => {
            let set: HashSet<String> = list.into_iter().collect();
            let select = move |name: &str| -> bool {
                if set.contains(name) {
                    return true;
                }
                set.iter().any(|target| {
                    let prefix = format!("{}/", target.trim_end_matches('/'));
                    name.starts_with(&prefix)
                })
            };
            svc_decompress::decompress_selected(
                &archive_path,
                &dest_path,
                overwrite,
                password.as_deref(),
                &select,
                progress,
                &cancel,
            )
            .map(|_| "解压完成".to_string())
        }
        _ => svc_decompress::decompress(
            &archive_path,
            &dest_path,
            overwrite,
            password.as_deref(),
            progress,
            &cancel,
        )
        .map(|_| "解压完成".to_string()),
    };

    finish_task(&app, task_id, "extract", result)
}

/// 压缩文件/目录（支持密码、分卷、压缩等级）。
#[tauri::command]
pub async fn compress_archive(
    sources: Vec<String>,
    output: String,
    format: Option<String>,
    level: Option<u32>,
    password: Option<String>,
    split_size_mb: Option<f64>,
    app: AppHandle,
) -> CommandResult<String> {
    if sources.is_empty() {
        return CommandResult::err("没有要压缩的文件或文件夹");
    }
    if output.trim().is_empty() {
        return CommandResult::err("请填写输出归档路径");
    }
    let output_path = PathBuf::from(&output);
    let fmt = match format.as_deref() {
        Some(name) if !name.trim().is_empty() => match ArchiveFormat::parse_str(name) {
            Some(f) => Some(f),
            None => return CommandResult::err(format!("不支持的格式: {name}")),
        },
        _ => None,
    };
    if let Some(f) = fmt {
        if !f.supports_write() {
            return CommandResult::err("RAR 格式仅支持读取，无法压缩");
        }
    }
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                return CommandResult::err(format!("无法创建输出目录: {e}"));
            }
        }
    }
    if let Some(size) = split_size_mb {
        if size <= 0.0 {
            return CommandResult::err("分卷大小必须大于 0");
        }
    }

    let cancel = app.state::<TauriState>().cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let task_id = next_task_id("compress");
    let progress = progress_callback(app.clone(), task_id.clone(), "compress");

    let src_sources = build_bundle_sources(&sources);
    let level = level.unwrap_or(6).min(9);
    let result = svc_compress::compress(
        &src_sources,
        &output_path,
        fmt,
        level,
        split_size_mb,
        password.as_deref(),
        progress,
        &cancel,
    )
    .map(|_| {
        if split_size_mb.is_some() {
            "分卷压缩完成".to_string()
        } else {
            "压缩完成".to_string()
        }
    });

    finish_task(&app, task_id, "compress", result)
}

/// 删除归档内选中条目。
#[tauri::command]
pub async fn delete_entries(
    archive: String,
    to_delete: Vec<String>,
    app: AppHandle,
) -> CommandResult<String> {
    if to_delete.is_empty() {
        return CommandResult::err("请先选择要删除的条目");
    }
    let archive_path = PathBuf::from(&archive);
    if is_split_archive(&archive_path) {
        return CommandResult::err("暂不支持分卷压缩包内删除");
    }

    // 展开目录：删除目录条目时同时删除其下所有子条目。
    let entries = svc_decompress::list(&archive_path, None).unwrap_or_default();
    let mut delete_set: HashSet<String> = HashSet::new();
    for target in &to_delete {
        delete_set.insert(target.clone());
        let prefix = format!("{}/", target.trim_end_matches('/'));
        for entry in &entries {
            if entry.name == *target || entry.name.starts_with(&prefix) {
                delete_set.insert(entry.name.clone());
            }
        }
    }

    let cancel = app.state::<TauriState>().cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let task_id = next_task_id("delete");
    let progress = progress_callback(app.clone(), task_id.clone(), "delete");

    let result = svc_delete::delete(&archive_path, &delete_set, progress, &cancel);
    finish_task(&app, task_id, "delete", result)
}

/// 完整性测试。
#[tauri::command]
pub async fn test_archive(
    archive: String,
    password: Option<String>,
    app: AppHandle,
) -> CommandResult<String> {
    let cancel = app.state::<TauriState>().cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let task_id = next_task_id("test");
    let progress = progress_callback(app.clone(), task_id.clone(), "test");

    let archive_path = PathBuf::from(&archive);
    let result = svc_decompress::test(&archive_path, password.as_deref(), progress, &cancel)
        .map(|_| "测试通过：归档完整".to_string());

    finish_task(&app, task_id, "test", result)
}

/// 修复 ZIP 归档（输出到同目录 `.repaired.zip`，原包不变）。
#[tauri::command]
pub async fn repair_archive(
    archive: String,
    password: Option<String>,
    app: AppHandle,
) -> CommandResult<String> {
    let cancel = app.state::<TauriState>().cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let task_id = next_task_id("repair");
    let progress = progress_callback(app.clone(), task_id.clone(), "repair");

    let archive_path = PathBuf::from(&archive);
    let result = svc_repair::repair(&archive_path, password.as_deref(), progress, &cancel).map(
        |report| {
            format!(
                "修复完成：恢复 {} 项，跳过 {} 项，输出：{}",
                report.recovered,
                report.skipped,
                report.output.display()
            )
        },
    );

    finish_task(&app, task_id, "repair", result)
}

/// 集中打包（Bundle）：直接给出源列表。
#[tauri::command]
pub async fn bundle_archive(
    sources: Vec<String>,
    output: String,
    format: String,
    level: Option<u32>,
    app: AppHandle,
) -> CommandResult<String> {
    if sources.is_empty() {
        return CommandResult::err("没有要打包的文件或文件夹");
    }
    let output_path = PathBuf::from(&output);
    let cancel = app.state::<TauriState>().cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let task_id = next_task_id("bundle");
    let progress = progress_callback(app.clone(), task_id.clone(), "bundle");

    let src_sources = build_bundle_sources(&sources);
    let result = crate::service::bundle::bundle_sources(
        &src_sources,
        &output_path,
        ArchiveFormat::parse_str(&format),
        level,
        progress,
        &cancel,
    )
    .map(|_| "打包完成".to_string());

    finish_task(&app, task_id, "bundle", result)
}

/// 从 YAML 打包配置执行集中打包。
#[tauri::command]
pub async fn bundle_from_yaml(
    config_path: String,
    app: AppHandle,
) -> CommandResult<String> {
    let cancel = app.state::<TauriState>().cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let task_id = next_task_id("bundle");
    let progress = progress_callback(app.clone(), task_id.clone(), "bundle");

    let result = crate::service::bundle::bundle_from_config(
        &PathBuf::from(&config_path),
        progress,
        &cancel,
    )
    .map(|_| "打包完成".to_string());

    finish_task(&app, task_id, "bundle", result)
}

/// 自动识别归档格式。
#[tauri::command]
pub fn detect_format(path: String) -> CommandResult<String> {
    let path_buf = PathBuf::from(&path);
    match svc_decompress::detect(&path_buf) {
        Some(format) => CommandResult::ok(format.display_name().to_string()),
        None => CommandResult::err(format!("无法识别格式: {path}")),
    }
}

/// 检测分卷压缩包。
#[tauri::command]
pub fn is_split_volume(path: String) -> CommandResult<bool> {
    CommandResult::ok(is_split_archive(&PathBuf::from(&path)))
}

/// 轻量探测归档是否含有加密条目（仅读元数据，不解压；ZIP / 7Z 支持）。
/// 前端解压对话框据此决定是否显示密码输入框。
#[tauri::command]
pub fn archive_is_encrypted(archive: String) -> CommandResult<bool> {
    CommandResult::ok(svc_decompress::is_encrypted(&PathBuf::from(&archive)))
}

/// 兼容两种传参：基准路径（`backup.zip`，检测 `backup.zip.001` 是否存在）
/// 或分卷路径（`backup.zip.001`，解析其分卷集合）。
fn is_split_archive(path: &Path) -> bool {
    !crate::engine::split::detect_split_volumes(path).is_empty()
        || crate::engine::split::resolve_split_volumes(path).is_some()
}

/// 统计解压时与目标目录同名冲突的文件数（用于弹出覆盖策略对话框）。
#[tauri::command]
pub fn check_extract_conflicts(
    archive: String,
    dest: String,
    selected: Option<Vec<String>>,
) -> CommandResult<usize> {
    let archive_path = PathBuf::from(&archive);
    let dest_path = PathBuf::from(&dest);
    if !dest_path.exists() {
        return CommandResult::ok(0);
    }
    let entries = match svc_decompress::list(&archive_path, None) {
        Ok(entries) => entries,
        Err(_) => return CommandResult::ok(0),
    };
    let filter = selected.filter(|list| !list.is_empty());
    let conflicts = entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .filter(|entry| match &filter {
            Some(list) => list.iter().any(|target| {
                let trimmed = target.trim_end_matches('/');
                entry.name == *target || entry.name.starts_with(&format!("{trimmed}/"))
            }),
            None => true,
        })
        .filter(|entry| {
            crate::engine::safe_join(&dest_path, &entry.name)
                .map(|p| p.exists())
                .unwrap_or(false)
        })
        .count();
    CommandResult::ok(conflicts)
}

/// 路径是否存在（前端覆盖确认用）。
#[tauri::command]
pub fn path_exists(path: String) -> CommandResult<bool> {
    CommandResult::ok(Path::new(&path).exists())
}

/// 压缩源统计结果（文件数 + 总字节数）。
#[derive(Debug, Serialize)]
pub struct SourceStatsDto {
    pub file_count: u64,
    pub total_bytes: u64,
}

/// 递归统计路径下的文件数与总字节数；子项中的符号链接一律跳过，避免环形遍历。
fn walk_source_stats(path: &Path, count: &mut u64, bytes: &mut u64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.is_dir() {
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                walk_source_stats(&entry.path(), count, bytes);
            }
        }
    } else if meta.is_file() {
        *count += 1;
        *bytes += meta.len();
    }
}

/// 统计压缩源（文件/文件夹列表）的文件数量与总大小，供压缩对话框信息栏展示。
#[tauri::command]
pub fn source_stats(paths: Vec<String>) -> CommandResult<SourceStatsDto> {
    let mut count = 0u64;
    let mut bytes = 0u64;
    for p in &paths {
        walk_source_stats(Path::new(p), &mut count, &mut bytes);
    }
    CommandResult::ok(SourceStatsDto {
        file_count: count,
        total_bytes: bytes,
    })
}

/// 批量获取系统文件/文件夹小图标（PNG data URL，键为前端缓存键）。
#[tauri::command]
pub fn get_system_icons(
    requests: Vec<sysicon::SystemIconRequest>,
) -> CommandResult<HashMap<String, String>> {
    CommandResult::ok(sysicon::get_system_icons(&requests))
}

/// 取消当前任务。
#[tauri::command]
pub fn cancel_task(state: State<'_, TauriState>) -> CommandResult<bool> {
    state.cancel.store(true, Ordering::SeqCst);
    CommandResult::ok(true)
}

// ============================================================================
// 文件系统 / 文件对话框
// ============================================================================

/// 读取目录子项（文件浏览器）。
#[tauri::command]
pub fn read_dir(path: String) -> CommandResult<Vec<BrowseItemDto>> {
    let dir_path = PathBuf::from(&path);
    let read = match std::fs::read_dir(&dir_path) {
        Ok(read) => read,
        Err(error) => return CommandResult::err(format!("无法读取目录 {path}: {error}")),
    };
    let mut items: Vec<BrowseItemDto> = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if is_excluded_dir(&path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let is_dir = meta.is_dir();
        let modified = meta
            .modified()
            .ok()
            .map(|m| chrono::DateTime::<chrono::Utc>::from(m).to_rfc3339());
        items.push(BrowseItemDto {
            name: entry.file_name().to_string_lossy().to_string(),
            path: path.to_string_lossy().to_string(),
            is_dir,
            size: if is_dir { 0 } else { meta.len() },
            modified,
        });
    }
    items.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    CommandResult::ok(items)
}

/// 列出快捷位置（主目录 / 桌面 / 文档 / 下载 / 磁盘）。
#[tauri::command]
pub fn list_roots() -> CommandResult<Vec<RootDto>> {
    let mut roots: Vec<RootDto> = Vec::new();
    let mut push = |label: &str, path: Option<PathBuf>| {
        if let Some(path) = path {
            let text = path.to_string_lossy().to_string();
            if !roots.iter().any(|r| r.path == text) {
                roots.push(RootDto {
                    label: label.to_string(),
                    path: text,
                });
            }
        }
    };
    push("主目录", path_utils::home_dir());
    push("桌面", path_utils::desktop_dir());
    push("文档", path_utils::documents_dir());
    push("下载", path_utils::downloads_dir());
    #[cfg(windows)]
    {
        for letter in b'A'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", letter as char));
            if root.exists() {
                push(&format!("{}:", letter as char), Some(root));
            }
        }
    }
    #[cfg(not(windows))]
    {
        push("根目录", Some(PathBuf::from("/")));
    }
    CommandResult::ok(roots)
}

/// 打开文件选择对话框（rfd 原生对话框，仅桌面端）。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tauri::command]
pub async fn open_file_dialog(
    title: Option<String>,
    filters: Option<Vec<String>>,
    multiple: Option<bool>,
    start_dir: Option<String>,
) -> CommandResult<Vec<String>> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = title.as_deref() {
        dialog = dialog.set_title(title);
    }
    if let Some(dir) = start_dir.as_deref() {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            dialog = dialog.set_directory(p);
        }
    }
    if let Some(exts) = filters.as_deref() {
        let cleaned: Vec<&str> = exts
            .iter()
            .map(|e| e.trim_start_matches('*').trim_start_matches('.'))
            .filter(|e| !e.is_empty() && *e != "*")
            .collect();
        if !cleaned.is_empty() {
            dialog = dialog.add_filter("支持的文件", &cleaned);
        }
    }
    dialog = dialog.add_filter("所有文件", &["*"]);
    let files: Vec<PathBuf> = if multiple.unwrap_or(false) {
        dialog.pick_files().unwrap_or_default()
    } else {
        dialog.pick_file().into_iter().collect()
    };
    CommandResult::ok(
        files
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
    )
}

/// 打开文件夹选择对话框（仅桌面端）。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tauri::command]
pub async fn open_folder_dialog(
    title: Option<String>,
    default_path: Option<String>,
) -> CommandResult<Option<String>> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = title.as_deref() {
        dialog = dialog.set_title(title);
    }
    if let Some(dir) = default_path.as_deref() {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            dialog = dialog.set_directory(p);
        } else if let Some(parent) = p.parent() {
            if parent.is_dir() {
                dialog = dialog.set_directory(parent);
            }
        }
    }
    let picked = dialog.pick_folder();
    CommandResult::ok(picked.map(|p| p.to_string_lossy().to_string()))
}

/// 打开保存文件对话框（仅桌面端）。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tauri::command]
pub async fn save_file_dialog(
    title: Option<String>,
    default_name: Option<String>,
    filters: Option<Vec<String>>,
    default_dir: Option<String>,
) -> CommandResult<Option<String>> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = title.as_deref() {
        dialog = dialog.set_title(title);
    }
    if let Some(name) = default_name.as_deref() {
        dialog = dialog.set_file_name(name);
    }
    if let Some(dir) = default_dir.as_deref() {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            dialog = dialog.set_directory(p);
        }
    }
    if let Some(exts) = filters.as_deref() {
        let cleaned: Vec<&str> = exts
            .iter()
            .map(|e| e.trim_start_matches('*').trim_start_matches('.'))
            .filter(|e| !e.is_empty() && *e != "*")
            .collect();
        if !cleaned.is_empty() {
            dialog = dialog.add_filter("支持的文件", &cleaned);
        }
    }
    let picked = dialog.save_file();
    CommandResult::ok(picked.map(|p| p.to_string_lossy().to_string()))
}

/// 移动端（Android/iOS）走 tauri-plugin-dialog（系统 SAF / 原生选择器）。
/// 注意：移动端 SAF 不支持文件类型过滤与起始目录，相关参数被忽略。
#[cfg(any(target_os = "android", target_os = "ios"))]
#[tauri::command]
pub async fn open_file_dialog(
    app: tauri::AppHandle,
    title: Option<String>,
    _filters: Option<Vec<String>>,
    multiple: Option<bool>,
    _start_dir: Option<String>,
) -> CommandResult<Vec<String>> {
    use tauri_plugin_dialog::DialogExt;
    let mut builder = app.dialog().file();
    if let Some(title) = title.as_deref() {
        builder = builder.set_title(title);
    }
    let picked: Vec<PathBuf> = if multiple.unwrap_or(false) {
        builder
            .blocking_pick_files()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .collect()
    } else {
        builder
            .blocking_pick_file()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .collect()
    };
    CommandResult::ok(
        picked
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
    )
}

/// 移动端文件夹选择：tauri-plugin-dialog 的 Android 实现只支持文件选择/保存（SAF），
/// 没有文件夹选择器，因此保留友好错误提示，前端可提示手动输入路径。
#[cfg(any(target_os = "android", target_os = "ios"))]
#[tauri::command]
pub async fn open_folder_dialog(
    _title: Option<String>,
    _default_path: Option<String>,
) -> CommandResult<Option<String>> {
    CommandResult::err("移动端暂不支持文件夹选择对话框，请手动输入路径")
}

/// 移动端保存文件对话框（tauri-plugin-dialog；Android 上为 SAF 创建文档）。
#[cfg(any(target_os = "android", target_os = "ios"))]
#[tauri::command]
pub async fn save_file_dialog(
    app: tauri::AppHandle,
    title: Option<String>,
    default_name: Option<String>,
    _filters: Option<Vec<String>>,
    _default_dir: Option<String>,
) -> CommandResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let mut builder = app.dialog().file();
    if let Some(title) = title.as_deref() {
        builder = builder.set_title(title);
    }
    if let Some(name) = default_name.as_deref() {
        builder = builder.set_file_name(name);
    }
    let picked = builder
        .blocking_save_file()
        .and_then(|p| p.into_path().ok());
    CommandResult::ok(picked.map(|p| p.to_string_lossy().to_string()))
}

/// 以 UTF-8 写入文本文件（用于导出 YAML 打包配置等）。
#[tauri::command]
pub fn write_text_file(path: String, content: String) -> CommandResult<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return CommandResult::err("文件路径不能为空");
    }
    let target = PathBuf::from(trimmed);
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            return CommandResult::err(format!("目录不存在: {}", parent.display()));
        }
    }
    match std::fs::write(&target, content.as_bytes()) {
        Ok(()) => CommandResult::ok(target.to_string_lossy().to_string()),
        Err(error) => CommandResult::err(format!("写入文件失败: {error}")),
    }
}

/// 在系统文件管理器中打开文件夹。
#[tauri::command]
pub fn open_in_explorer(path: String) -> CommandResult<()> {
    match path_utils::open_folder_in_explorer(Path::new(&path)) {
        Ok(()) => CommandResult::ok(()),
        Err(error) => CommandResult::err(error),
    }
}

// ============================================================================
// 设置 / 系统集成
// ============================================================================

/// 读取设置 + 系统集成实际状态。
#[tauri::command]
pub fn read_settings() -> CommandResult<SettingsDto> {
    CommandResult::ok(build_settings_dto())
}

/// 写入设置并应用文件关联 / 右键菜单。
#[tauri::command]
pub fn write_settings(input: SettingsInput) -> CommandResult<String> {
    let theme = match parse_theme(&input.theme) {
        Ok(theme) => theme,
        Err(error) => return CommandResult::err(error),
    };
    let language = settings::LanguageSetting::parse(input.language.as_deref().unwrap_or("zh"));
    let default_format = if input.default_format.trim().is_empty() {
        ArchiveFormat::Zip.extension().to_string()
    } else {
        match ArchiveFormat::parse_str(&input.default_format) {
            Some(f) if f.supports_write() => f.extension().to_string(),
            Some(_) => return CommandResult::err("RAR 格式不支持写入，不能设为默认压缩格式"),
            None => return CommandResult::err(format!("不支持的格式: {}", input.default_format)),
        }
    };
    let default_folder = input
        .default_folder
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let mut warnings: Vec<String> = Vec::new();

    // 文件关联：以“注册表实际状态 vs 目标选择”为准同步，保存幂等且免管理员。
    // 先把所有勾选写成有效扩展名集合，避免大小写/顺序差异导致误判。
    let selected: HashSet<String> = input
        .file_associations
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .collect();
    if file_assoc::supported() {
        let backend = file_assoc::AssocBackend::Registry;
        for ext in file_assoc::ASSOC_EXTS {
            let desired = selected.contains(*ext);
            if backend.probe(ext) != desired {
                if let Err(error) = backend.apply(ext, desired) {
                    warnings.push(format!("文件关联 .{ext} 失败: {error}"));
                }
            }
        }
    } else if !selected.is_empty() {
        warnings.push("当前平台不支持文件关联".to_string());
    }

    // 右键菜单：启用时每次保存都幂等刷新（exe 路径变化后自动修正），
    // 关闭时安全清理仅指向本程序的动词；操作失败则中止保存并返回原因。
    if shell_menu::supported() {
        let result = if input.shell_menu {
            shell_menu::install()
        } else {
            shell_menu::uninstall()
        };
        if let Err(error) = result {
            let action = if input.shell_menu {
                "启用右键菜单失败"
            } else {
                "清理右键菜单失败"
            };
            return CommandResult::err(format!("{action}: {error}"));
        }
    } else if input.shell_menu {
        warnings.push("当前平台不支持右键菜单".to_string());
    }

    // 关联结果（实际已关联格式）与所有设置统一落盘。
    let associated: Vec<String> = if file_assoc::supported() {
        let backend = file_assoc::AssocBackend::Registry;
        file_assoc::ASSOC_EXTS
            .iter()
            .filter(|ext| backend.probe(ext))
            .map(|ext| (*ext).to_string())
            .collect()
    } else {
        input.file_associations.clone()
    };
    let new_settings = Settings {
        theme,
        language,
        default_format,
        default_level: input.default_level.min(9),
        default_folder,
        file_associations: associated,
        shell_menu: input.shell_menu,
    };
    if let Err(error) = settings::save_settings_to(&settings::config_path(), &new_settings) {
        return CommandResult::err(format!("保存配置失败: {error}"));
    }

    if warnings.is_empty() {
        CommandResult::ok("设置已保存".to_string())
    } else {
        CommandResult::ok(format!("设置已保存（{}）", warnings.join("；")))
    }
}

// ============================================================================
// 启动动作 / 应用控制
// ============================================================================

/// 取走启动时命令行携带的动作（每次启动仅返回一次）。
#[tauri::command]
pub fn take_launch_action(state: State<'_, TauriState>) -> Option<LaunchAction> {
    state
        .pending_launch
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
}

/// 退出应用。
#[tauri::command]
pub fn quit_app(app: AppHandle) -> CommandResult<bool> {
    app.exit(0);
    CommandResult::ok(true)
}

/// 取主窗口句柄（label = "main"，兜底取第一个窗口）。
fn main_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    app.get_webview_window("main")
        .or_else(|| app.webview_windows().into_values().next())
        .ok_or_else(|| "未找到主窗口".to_string())
}

/// 最小化主窗口（自定义菜单栏按钮，仅桌面端）。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tauri::command]
pub fn window_minimize(app: AppHandle) -> CommandResult<bool> {
    match main_window(&app).and_then(|w| w.minimize().map_err(|e| e.to_string())) {
        Ok(()) => CommandResult::ok(true),
        Err(error) => CommandResult::err(error),
    }
}

/// 切换主窗口最大化 / 还原，返回切换后的最大化状态（仅桌面端）。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tauri::command]
pub fn window_toggle_maximize(app: AppHandle) -> CommandResult<bool> {
    match main_window(&app) {
        Ok(window) => match window.is_maximized().map_err(|e| e.to_string()) {
            Ok(was_maximized) => {
                let result = if was_maximized {
                    window.unmaximize()
                } else {
                    window.maximize()
                };
                match result.map_err(|e| e.to_string()) {
                    Ok(()) => CommandResult::ok(!was_maximized),
                    Err(error) => CommandResult::err(error),
                }
            }
            Err(error) => CommandResult::err(error),
        },
        Err(error) => CommandResult::err(error),
    }
}

/// 移动端（Android/iOS）无桌面窗口概念：窗口控制命令返回友好错误。
#[cfg(any(target_os = "android", target_os = "ios"))]
#[tauri::command]
pub fn window_minimize(_app: AppHandle) -> CommandResult<bool> {
    CommandResult::err("移动端不支持最小化窗口")
}

/// 移动端窗口最大化切换桩实现。
#[cfg(any(target_os = "android", target_os = "ios"))]
#[tauri::command]
pub fn window_toggle_maximize(_app: AppHandle) -> CommandResult<bool> {
    CommandResult::err("移动端不支持最大化窗口")
}

/// 查询主窗口是否处于最大化状态（用于同步菜单栏还原图标）。
#[tauri::command]
pub fn window_is_maximized(app: AppHandle) -> CommandResult<bool> {
    match main_window(&app) {
        Ok(window) => CommandResult::ok(window.is_maximized().unwrap_or(false)),
        Err(error) => CommandResult::err(error),
    }
}

/// 关闭主窗口。
#[tauri::command]
pub fn window_close(app: AppHandle) -> CommandResult<bool> {
    match main_window(&app).and_then(|w| w.close().map_err(|e| e.to_string())) {
        Ok(()) => CommandResult::ok(true),
        Err(error) => CommandResult::err(error),
    }
}

// ============================================================================
// GitHub Releases 软件更新
// ============================================================================

/// 查询 GitHub Releases 最新稳定版，与当前编译版本比较。
#[tauri::command]
pub fn check_update() -> CommandResult<updater::UpdateInfo> {
    match updater::check_update() {
        Ok(info) => CommandResult::ok(info),
        Err(error) => CommandResult::err(error),
    }
}

/// 流式下载选中的发行资产，通过 `update-progress` 事件推送进度。
#[tauri::command]
pub async fn download_update(
    app: AppHandle,
    state: State<'_, TauriState>,
    asset_url: String,
    expected_size: Option<u64>,
    version: String,
) -> Result<CommandResult<updater::DownloadedUpdate>, String> {
    state.update_cancel.store(false, Ordering::SeqCst);
    let cancel = state.update_cancel.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        updater::download_update(&asset_url, expected_size, &version, &app, &cancel)
    })
    .await;
    match result {
        Ok(Ok(downloaded)) => Ok(CommandResult::ok(downloaded)),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(format!("下载任务异常：{error}")),
    }
}

/// 取消正在进行的更新下载。
#[tauri::command]
pub fn cancel_update(state: State<'_, TauriState>) -> CommandResult<bool> {
    state.update_cancel.store(true, Ordering::SeqCst);
    CommandResult::ok(true)
}

/// 启动安装程序，或打开便携包所在目录。
#[tauri::command]
pub fn install_update(file_path: String) -> CommandResult<String> {
    match updater::install_update(&file_path) {
        Ok(message) => CommandResult::ok(message),
        Err(error) => CommandResult::err(error),
    }
}

/// 在系统浏览器中打开 GitHub 发布页。
#[tauri::command]
pub fn open_release_page(url: String) -> CommandResult<bool> {
    match updater::open_release_page(&url) {
        Ok(()) => CommandResult::ok(true),
        Err(error) => CommandResult::err(error),
    }
}
