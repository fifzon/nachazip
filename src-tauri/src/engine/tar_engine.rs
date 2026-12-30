//! TAR 引擎（未压缩，读写）。TAR.GZ/BZ2/XZ 复用这里的读写助手。

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use chrono::{DateTime, Utc};

use crate::engine::{
    check_cancel, plan_sources, resolve_extract_path, safe_join, ArchiveEngine, ArchiveEntry,
    BundleSource, EngineError, OverwritePolicy, PlannedEntry, ProgressCallback,
};

pub struct TarEngine;

impl ArchiveEngine for TarEngine {
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError> {
        let file = File::open(archive)?;
        list_tar(file)
    }

    fn compress(
        &self,
        source: &Path,
        output: &Path,
        level: u32,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let sources = vec![BundleSource {
            path: source.to_path_buf(),
            archive_prefix: None,
            include: None,
            exclude: None,
        }];
        self.bundle(&sources, output, level, progress, cancel)
    }

    fn bundle(
        &self,
        sources: &[BundleSource],
        output: &Path,
        _level: u32,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let entries = plan_sources(sources)?;
        let file = File::create(output)?;
        let _writer = build_tar(file, &entries, &progress, cancel)?;
        Ok(())
    }

    fn decompress(
        &self,
        archive: &Path,
        dest: &Path,
        policy: OverwritePolicy,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        extract_tar(move || File::open(archive), dest, policy, &progress, cancel)
    }
}

/// 读取 TAR 流并列出条目。
pub fn list_tar<R: Read>(reader: R) -> Result<Vec<ArchiveEntry>, EngineError> {
    let mut archive = tar::Archive::new(reader);
    let mut entries: Vec<ArchiveEntry> = Vec::new();
    let entry_iter = archive
        .entries()
        .map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
    for entry in entry_iter {
        let entry = entry.map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
        let name = entry
            .path()?
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        if name.is_empty() {
            continue;
        }
        let modified: Option<DateTime<Utc>> = entry
            .header()
            .mtime()
            .ok()
            .and_then(|seconds| DateTime::from_timestamp(seconds as i64, 0));
        entries.push(ArchiveEntry {
            name,
            size: entry.size(),
            compressed_size: 0,
            is_dir: entry.header().entry_type().is_dir(),
            modified,
            encrypted: false,
        });
    }
    Ok(entries)
}

/// 写入 TAR 流（不关闭外层 writer；调用方负责 finish 压缩层）。
pub fn build_tar<W: Write>(
    mut writer: W,
    entries: &[PlannedEntry],
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<W, EngineError> {
    let total = PlannedEntry::total_size(entries);
    let mut processed = 0u64;
    {
        let mut builder = tar::Builder::new(&mut writer);
        for (index, entry) in entries.iter().enumerate() {
            check_cancel(cancel)?;
            if entry.is_dir {
                builder.append_dir(entry.name.trim_end_matches('/'), &entry.source)?;
            } else {
                builder.append_path_with_name(&entry.source, &entry.name)?;
                processed += entry.size;
            }
            if index % 16 == 0 || index + 1 == entries.len() {
                progress(&entry.name, processed, total);
            }
        }
        builder.finish()?;
    }
    progress("完成", total, total);
    Ok(writer)
}

/// 解压 TAR 流。`open` 每次返回一个新的读取器（压缩层会重新解压）。
pub fn extract_tar<R: Read>(
    open: impl FnMut() -> io::Result<R>,
    dest: &Path,
    policy: OverwritePolicy,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    extract_tar_filtered(open, dest, policy, progress, cancel, &|_| true)
}

/// 按 `select` 过滤条目解压（`select` 收到归档内路径，返回 true 才写出）。
pub fn extract_tar_selected<R: Read>(
    open: impl FnMut() -> io::Result<R>,
    dest: &Path,
    policy: OverwritePolicy,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    select: &dyn Fn(&str) -> bool,
) -> Result<(), EngineError> {
    extract_tar_filtered(open, dest, policy, progress, cancel, select)
}

fn extract_tar_filtered<R: Read>(
    mut open: impl FnMut() -> io::Result<R>,
    dest: &Path,
    policy: OverwritePolicy,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    select: &dyn Fn(&str) -> bool,
) -> Result<(), EngineError> {
    let total = {
        let reader = open().map_err(EngineError::Io)?;
        let mut archive = tar::Archive::new(reader);
        let mut total = 0u64;
        let entries = archive
            .entries()
            .map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
        for entry in entries {
            let entry = entry.map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
            let name = entry
                .path()?
                .to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_string();
            if select(&name) && !entry.header().entry_type().is_dir() {
                total += entry.size();
            }
        }
        total
    };

    let mut processed = 0u64;
    let mut used: HashSet<PathBuf> = HashSet::new();
    let reader = open().map_err(EngineError::Io)?;
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
    for entry in entries {
        check_cancel(cancel)?;
        let mut entry = entry.map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
        let name = entry
            .path()?
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        if !select(&name) {
            continue;
        }
        let size = entry.size();
        let is_dir = entry.header().entry_type().is_dir();
        let safe = safe_join(dest, &name)
            .ok_or_else(|| EngineError::Other(format!("不安全的归档路径: {name}")))?;
        if is_dir {
            // 目录始终创建，不参与覆盖策略。
            std::fs::create_dir_all(&safe)?;
            progress(&name, processed, total);
            continue;
        }
        let Some(target) = resolve_extract_path(dest, &name, policy, &mut used) else {
            progress(&name, processed, total);
            continue;
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        entry
            .unpack(&target)
            .map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
        processed += size;
        progress(&name, processed, total);
    }
    progress("完成", total, total);
    Ok(())
}