//! RAR 引擎（只读解压/列表，设计方案 5.1 的 RarEngine）。
//!
//! RAR 是专有格式，Rust 端只支持读取；`compress`/`bundle` 返回
//! `WriteNotSupported`。使用纯 Rust 的 `rar-reader` 解析 RAR 1.5–5.x。

use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use rar_reader::{Archive, EntryKind, Error as RarError, Limits, Unsupported};

use crate::engine::{
    check_cancel, resolve_extract_path, safe_join, ArchiveEngine, ArchiveEntry, ArchiveFormat,
    BundleSource, EngineError, OverwritePolicy, ProgressCallback,
};

pub struct RarEngine;

/// 映射 rar-reader 错误：加密归档（文件头/数据加密）报「需要密码」，
/// 其余损坏类错误报 `ArchiveCorrupt`。
///
/// 注意：rar-reader 0.1 没有密码 API，加密条目可以列出（名称可见），
/// 但无法解密；此处把「打开即失败」的加密归档（RAR4 文件头加密）映射为
/// [`EngineError::PasswordRequired`]，让 UI 给出加密提示而非「存档损坏」。
fn map_rar_error(error: RarError) -> EngineError {
    match error {
        RarError::Unsupported(what) => match what {
            Unsupported::EncryptedHeaders | Unsupported::EncryptedData => {
                EngineError::PasswordRequired
            }
            other => EngineError::ArchiveCorrupt(format!("unsupported: {other}")),
        },
        other => EngineError::ArchiveCorrupt(other.to_string()),
    }
}

impl ArchiveEngine for RarEngine {
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError> {
        let archive =
            Archive::open_path(archive, Limits::default()).map_err(map_rar_error)?;
        Ok(archive
            .entries()
            .iter()
            .map(|entry| ArchiveEntry {
                name: entry.name.clone(),
                size: entry.size,
                compressed_size: entry.packed_size,
                is_dir: matches!(entry.kind, EntryKind::Directory),
                modified: entry.modified.as_ref().map(|time| {
                    chrono::DateTime::from_timestamp(time.unix_seconds(), 0).unwrap_or_default()
                }),
                encrypted: entry.encrypted,
            })
            .collect())
    }

    /// RAR 只读引擎：rar-reader 无密码 API，密码参数被忽略；
    /// 加密归档若文件头加密则打开失败（映射为 `PasswordRequired`），
    /// 否则正常列出条目（加密条目标记由 `Entry.encrypted` 携带，解压时拒绝）。
    fn list_with_password(
        &self,
        archive: &Path,
        _password: &str,
    ) -> Result<Vec<ArchiveEntry>, EngineError> {
        self.list(archive)
    }

    fn compress(
        &self,
        _source: &Path,
        _output: &Path,
        _level: u32,
        _progress: ProgressCallback,
        _cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        Err(EngineError::WriteNotSupported(ArchiveFormat::Rar))
    }

    fn bundle(
        &self,
        _sources: &[BundleSource],
        _output: &Path,
        _level: u32,
        _progress: ProgressCallback,
        _cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        Err(EngineError::WriteNotSupported(ArchiveFormat::Rar))
    }

    fn decompress(
        &self,
        archive: &Path,
        dest: &Path,
        policy: OverwritePolicy,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        extract_rar(archive, dest, policy, &progress, cancel)
    }
}

fn extract_rar(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    extract_rar_filtered(archive, dest, policy, progress, cancel, &|_| true)
}

/// 按 `select` 过滤条目解压（`select` 收到归档内路径，返回 true 才写出）。
pub fn extract_rar_selected(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    select: &dyn Fn(&str) -> bool,
) -> Result<(), EngineError> {
    extract_rar_filtered(archive, dest, policy, progress, cancel, select)
}

fn extract_rar_filtered(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    select: &dyn Fn(&str) -> bool,
) -> Result<(), EngineError> {
    let mut archive = Archive::open_path(archive, Limits::default()).map_err(map_rar_error)?;

    let entries: Vec<_> = archive.entries().to_vec();
    let total: u64 = entries
        .iter()
        .filter(|entry| {
            !matches!(entry.kind, EntryKind::Directory) && select(&entry.name)
        })
        .map(|entry| entry.size)
        .sum();

    if entries.iter().any(|entry| entry.encrypted) {
        return Err(EngineError::Other(
            "RAR 归档包含加密条目，本应用当前不支持密码解密".to_string(),
        ));
    }

    let mut processed = 0u64;
    let mut used: HashSet<PathBuf> = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        check_cancel(cancel)?;
        if matches!(entry.kind, EntryKind::Directory) || !select(&entry.name) {
            continue;
        }
        // 先做路径穿越校验（resolve_extract_path 内部基于同一 safe_join，
        // 此处显式报错以保留“不安全的 RAR 路径”这一更明确的错误信息）。
        safe_join(dest, &entry.name)
            .ok_or_else(|| EngineError::Other(format!("不安全的 RAR 路径: {}", entry.name)))?;
        let Some(target) = resolve_extract_path(dest, &entry.name, policy, &mut used) else {
            progress(&entry.name, processed, total);
            continue;
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut output = File::create(&target)?;
        archive.extract(index, &mut output).map_err(|error| {
            EngineError::ArchiveCorrupt(format!("提取 {} 失败: {error}", entry.name))
        })?;
        processed += entry.size;
        progress(&entry.name, processed, total);
    }
    progress("完成", total, total);
    Ok(())
}