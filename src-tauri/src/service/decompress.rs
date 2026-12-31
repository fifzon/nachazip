//! 解压/列表/测试服务（设计方案 8.2）。

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::engine::{
    safe_join, ArchiveEntry, ArchiveFormat, EngineError, EngineFactory, OverwritePolicy,
    ProgressCallback,
};
use crate::engine::split::{concat_split_volumes_to_temp, resolve_split_volumes};

/// 若 `archive` 是分卷压缩包（文件名以 `.NNN` 结尾），将所有分卷合并到临时文件，
/// 返回 (有效路径, 可选临时文件路径)。调用者在使用后应删除临时文件。
/// 否则返回 (archive, None)。
fn resolve_effective_archive(
    archive: &Path,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(PathBuf, Option<PathBuf>), EngineError> {
    let Some((_base, volumes)) = resolve_split_volumes(archive) else {
        return Ok((archive.to_path_buf(), None));
    };
    let temp = concat_split_volumes_to_temp(&volumes, progress, cancel)?;
    Ok((temp.clone(), Some(temp)))
}

/// 在 `f` 执行前，若 `archive` 是分卷压缩包则先合并分卷到临时文件；
/// `f` 完成后删除临时文件。
fn with_split_volume<F, R>(
    archive: &Path,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    f: F,
) -> Result<R, EngineError>
where
    F: FnOnce(&Path) -> Result<R, EngineError>,
{
    let (effective, temp) = resolve_effective_archive(archive, progress, cancel)?;
    let result = f(&effective);
    if let Some(t) = temp {
        let _ = fs::remove_file(&t);
    }
    result
}

/// 归档是否含有加密条目（ZIP / 7Z 支持无需密码探测；失败返回 false）。
/// UI 据此在浏览页展示「已加密」徽标。
pub fn is_encrypted(archive: &Path) -> bool {
    let noop: ProgressCallback = Arc::new(|_, _, _| {});
    with_split_volume(archive, &noop, &AtomicBool::new(false), |effective| {
        Ok(match detect(effective) {
            Some(ArchiveFormat::Zip) => crate::engine::zip_engine::is_zip_encrypted(effective),
            Some(ArchiveFormat::Sevenz) => crate::engine::sevenz_engine::is_sevenz_encrypted(effective),
            _ => false,
        })
    })
    .unwrap_or(false)
}

/// 自动识别格式并解压，按 `policy` 处理同名文件。
/// `password` 对 ZIP / 7Z 生效（AES-256 解密），其他格式忽略。
pub fn decompress(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    password: Option<&str>,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    // tar 系解压要求目标目录已存在（内部 canonicalize 校验），
    // 统一在服务层创建，避免各引擎重复处理。
    fs::create_dir_all(dest)?;
    let progress_clone = progress.clone();
    with_split_volume(archive, &progress_clone, cancel, |effective| {
        let engine = EngineFactory::auto_detect_read(effective)?;
        engine.decompress_with_password(effective, dest, policy, password, progress, cancel)
    })
}

/// 按选中条目解压：`select` 收到归档内路径（`/` 分隔），返回 true 才写出。
/// 支持 ZIP / TAR 系 / RAR / 7Z / ISO（只读）；`password` 对 ZIP / 7Z 生效。
#[allow(dead_code)]
pub fn decompress_selected(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    password: Option<&str>,
    select: &dyn Fn(&str) -> bool,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    fs::create_dir_all(dest)?;
    with_split_volume(archive, &progress, cancel, |effective| {
        let Some(format) = detect(effective) else {
            return Err(EngineError::UnsupportedFormat);
        };
        match format {
            ArchiveFormat::Zip => crate::engine::zip_engine::extract_zip_selected(
                effective, dest, policy, password, &progress, cancel, select,
            ),
            ArchiveFormat::Tar => crate::engine::tar_engine::extract_tar_selected(
                move || File::open(effective),
                dest,
                policy,
                &progress,
                cancel,
                select,
            ),
            ArchiveFormat::TarGz => crate::engine::tar_engine::extract_tar_selected(
                move || {
                    let file = File::open(effective)?;
                    Ok(flate2::read::GzDecoder::new(file))
                },
                dest,
                policy,
                &progress,
                cancel,
                select,
            ),
            ArchiveFormat::TarBz2 => crate::engine::tar_engine::extract_tar_selected(
                move || {
                    let file = File::open(effective)?;
                    Ok(bzip2::read::BzDecoder::new(file))
                },
                dest,
                policy,
                &progress,
                cancel,
                select,
            ),
            ArchiveFormat::TarXz => crate::engine::tar_engine::extract_tar_selected(
                move || {
                    let file = File::open(effective)?;
                    Ok(xz2::read::XzDecoder::new(file))
                },
                dest,
                policy,
                &progress,
                cancel,
                select,
            ),
            ArchiveFormat::Rar => crate::engine::rar_engine::extract_rar_selected(
                effective, dest, policy, &progress, cancel, select,
            ),
            ArchiveFormat::Sevenz => crate::engine::sevenz_engine::extract_7z_selected(
                effective, dest, policy, password, select, &progress, cancel,
            ),
            ArchiveFormat::Iso => crate::engine::iso_engine::extract_iso_selected(
                effective, dest, policy, &progress, cancel, select,
            ),
        }
    })
}

/// 检测归档解压到 `dest` 时是否存在同名文件冲突（跳过目录条目）。
/// 用于在解压前提示用户选择覆盖策略；读取失败时返回 false（交给解压阶段报错）。
#[allow(dead_code)]
pub fn has_conflicts(archive: &Path, dest: &Path) -> bool {
    let Ok(entries) = list(archive, None) else {
        return false;
    };
    entries.iter().any(|entry| {
        if entry.is_dir {
            return false;
        }
        safe_join(dest, &entry.name)
            .map(|target| target.exists())
            .unwrap_or(false)
    })
}

/// 按解压范围检测同名冲突：`select` 收到归档内路径（`/` 分隔），返回 true 才参与检测。
/// 语义与 `has_conflicts` 一致（跳过目录条目、读取失败返回 false），仅作用范围限定在选中条目。
#[allow(dead_code)]
pub fn has_conflicts_selected(
    archive: &Path,
    dest: &Path,
    select: &dyn Fn(&str) -> bool,
) -> bool {
    let Ok(entries) = list(archive, None) else {
        return false;
    };
    entries.iter().any(|entry| {
        if entry.is_dir || !select(&entry.name) {
            return false;
        }
        safe_join(dest, &entry.name)
            .map(|target| target.exists())
            .unwrap_or(false)
    })
}

/// 自动识别格式并列出条目；`password` 用于校验加密归档条目（错误密码返回 `InvalidPassword`）。
/// ZIP / 7Z 未提供密码时仍可列出条目元数据供预览（加密条目标记 `encrypted`），
/// 解压时才要求密码；RAR 文件头加密无法列出。
pub fn list(archive: &Path, password: Option<&str>) -> Result<Vec<ArchiveEntry>, EngineError> {
    let noop: ProgressCallback = Arc::new(|_, _, _| {});
    with_split_volume(archive, &noop, &AtomicBool::new(false), |effective| {
        let engine = EngineFactory::auto_detect_read(effective)?;
        match password {
            Some(password) => engine.list_with_password(effective, password),
            None => engine.list(effective),
        }
    })
}

/// 自动识别格式并完整性测试（默认解压到临时目录）；`password` 对 ZIP / 7Z 生效。
pub fn test(
    archive: &Path,
    password: Option<&str>,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    let progress_clone = progress.clone();
    with_split_volume(archive, &progress_clone, cancel, |effective| {
        let engine = EngineFactory::auto_detect_read(effective)?;
        engine.test_with_password(effective, password, progress, cancel)
    })
}

/// 按显式格式解压（CLI 指定 `--format` 时使用）；`password` 对 ZIP / 7Z 生效。
pub fn decompress_as(
    archive: &Path,
    dest: &Path,
    format: ArchiveFormat,
    policy: OverwritePolicy,
    password: Option<&str>,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    fs::create_dir_all(dest)?;
    let progress_clone = progress.clone();
    with_split_volume(archive, &progress_clone, cancel, |effective| {
        let engine = EngineFactory::create(format)?;
        engine.decompress_with_password(effective, dest, policy, password, progress, cancel)
    })
}

/// 格式信息（CLI 辅助）。
#[allow(dead_code)]
pub fn detect(archive: &Path) -> Option<ArchiveFormat> {
    ArchiveFormat::from_extension(archive)
        .or_else(|| crate::format::detector::detect_magic(archive).ok().flatten())
}