//! 归档条目删除服务（任务五）。
//!
//! 对已打开归档内的选中条目执行删除，原地修改归档文件。
//! 支持所有可写格式：7z、ZIP、TAR/TGZ/TBZ2/TXZ；RAR 只读不支持。
//! 分卷压缩包拒绝删除（不合并）。
//!
//! 删除分两路：
//! - 7z：zesven `ArchiveEditor`，展开目录子条目后逐个 `delete`，`apply()` 写 `.sayhi_tmp`
//!   临时文件再原子替换原包（复用 `write_7z` 的临时文件模式）。
//! - ZIP/TAR 系列：重打包路径（读取全部条目 → 排除被删条目 → 写临时新包 → 原子替换），
//!   未改动条目原样复制不重压缩，保留 AES 加密状态与原始压缩数据。

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use bzip2::read::BzDecoder;
use bzip2::write::BzEncoder;
use bzip2::Compression as BzCompression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression as GzCompression;
use tar::Builder as TarBuilder;
use xz2::read::XzDecoder;
use xz2::write::XzEncoder;
use zesven::edit::ArchiveEditor;
use zesven::Archive;
use zip::write::ZipWriter;
use zip::ZipArchive;

use crate::engine::{
    check_cancel, split, ArchiveFormat, EngineError, ProgressCallback,
};
use crate::engine::sevenz_engine::map_err as map_zesven_error;
use crate::service::decompress::detect;
use crate::engine::zip_engine::decode_zip_name;

/// 归档内要删除的条目名集合（名称使用 `/` 分隔，目录名可能带尾斜杠，取决于引擎）。
type DeleteSet = HashSet<String>;

/// 删除归档内选中条目，原地替换原文件。
///
/// `to_delete` 应为已由调用方展开目录子条目后的完整条目名集合；
/// 本函数不再做目录级联，只做逐条排除重写。
pub fn delete(
    archive: &Path,
    to_delete: &DeleteSet,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    // 分卷拒绝：不合并分卷，直接提示。
    if !split::detect_split_volumes(archive).is_empty() {
        return Err(EngineError::Other("暂不支持分卷删除".to_string()));
    }

    let Some(format) = detect(archive) else {
        return Err(EngineError::UnsupportedFormat);
    };

    match format {
        ArchiveFormat::Sevenz => delete_7z(archive, to_delete, &progress, cancel),
        ArchiveFormat::Zip => delete_zip(archive, to_delete, &progress, cancel),
        ArchiveFormat::Tar => delete_tar_plain(archive, to_delete, &progress, cancel),
        ArchiveFormat::TarGz => delete_tar_gz(archive, to_delete, &progress, cancel),
        ArchiveFormat::TarBz2 => delete_tar_bz2(archive, to_delete, &progress, cancel),
        ArchiveFormat::TarXz => delete_tar_xz(archive, to_delete, &progress, cancel),
        ArchiveFormat::Rar => Err(EngineError::WriteNotSupported(ArchiveFormat::Rar)),
        ArchiveFormat::Iso => Err(EngineError::WriteNotSupported(ArchiveFormat::Iso)),
    }
}

/// 7z 删除：zesven ArchiveEditor，逐条 delete 后 apply 到临时文件再原子替换。
fn delete_7z(
    archive: &Path,
    to_delete: &DeleteSet,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    let archive_in = Archive::open_path(archive).map_err(map_zesven_error)?;
    let mut editor = ArchiveEditor::new(archive_in);

    let mut names: Vec<String> = to_delete.iter().cloned().collect();
    names.sort();
    names.dedup();

    let mut deleted = 0usize;
    for name in &names {
        check_cancel(cancel)?;
        editor.delete(name).map_err(map_zesven_error)?;
        deleted += 1;
        progress(name, deleted as u64, names.len() as u64);
    }

    let mut tmp = archive.as_os_str().to_os_string();
    tmp.push(".sayhi_tmp");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);

    let mut output = File::create(&tmp).map_err(EngineError::Io)?;
    let _result = editor.apply(&mut output).map_err(map_zesven_error)?;
    drop(output);

    replace_original(archive, &tmp)?;

    progress("完成", names.len() as u64, names.len() as u64);
    Ok(format!("删除完成：{} 个条目", deleted))
}

/// ZIP 删除：`by_index_raw` 免解密取原始条目，`raw_copy_file_rename` 原样复制，
/// 排除被删条目后重打包到临时文件再原子替换，保留 AES 与原压缩数据。
fn delete_zip(
    archive: &Path,
    to_delete: &DeleteSet,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    let file = File::open(archive).map_err(EngineError::Io)?;
    let mut zip_archive = ZipArchive::new(file).map_err(EngineError::from)?;

    let mut tmp = archive.as_os_str().to_os_string();
    tmp.push(".sayhi_tmp");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);

    let tmp_file = File::create(&tmp).map_err(EngineError::Io)?;
    let mut writer = ZipWriter::new(tmp_file);

    let mut deleted = 0usize;
    let total = zip_archive.len();
    for i in 0..total {
        check_cancel(cancel)?;
        let entry = zip_archive.by_index_raw(i).map_err(EngineError::from)?;
        let raw = entry.name_raw();
        let name = decode_zip_name(raw, entry.name()).to_string();
        if to_delete.contains(&name) {
            deleted += 1;
            progress(&name, deleted as u64, total as u64);
            continue;
        }
        writer
            .raw_copy_file_rename(entry, &name)
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        progress(&name, i as u64 + 1, total as u64);
    }

    writer.finish().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    replace_original(archive, &tmp)?;

    progress("完成", total as u64, total as u64);
    Ok(format!("删除完成：{} 个条目", deleted))
}

/// TAR 无压缩删除：原样重建，不套编解码器，`builder.finish()` 直接返回文件。
fn delete_tar_plain(
    archive: &Path,
    to_delete: &DeleteSet,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    let file = File::open(archive).map_err(EngineError::Io)?;
    let mut tar_archive = tar::Archive::new(file);

    let mut tmp = archive.as_os_str().to_os_string();
    tmp.push(".sayhi_tmp");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);

    let out_file = File::create(&tmp).map_err(EngineError::Io)?;
    let mut builder = TarBuilder::new(out_file);

    let mut deleted = 0usize;
    for entry in tar_archive
        .entries()
        .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
    {
        check_cancel(cancel)?;
        let mut entry = entry.map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        let name = entry
            .path()
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        if to_delete.contains(&name) {
            deleted += 1;
            progress(&name, deleted as u64, 0);
            continue;
        }
        let header = entry.header().clone();
        builder
            .append(&header, &mut entry)
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        progress(&name, 0, 0);
    }

    let _out_file = builder.into_inner().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    drop(_out_file);

    replace_original(archive, &tmp)?;

    progress("完成", 0, 0);
    Ok(format!("删除完成：{} 个条目", deleted))
}

/// TAR.GZ 删除：套 flate2 GzDecoder/GzEncoder，原样重建保留条目。
fn delete_tar_gz(
    archive: &Path,
    to_delete: &DeleteSet,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    let file = File::open(archive).map_err(EngineError::Io)?;
    let decoder = GzDecoder::new(file);
    let mut tar_archive = tar::Archive::new(decoder);

    let mut tmp = archive.as_os_str().to_os_string();
    tmp.push(".sayhi_tmp");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);

    let out_file = File::create(&tmp).map_err(EngineError::Io)?;
    let encoder = GzEncoder::new(out_file, GzCompression::new(6));
    let mut builder = TarBuilder::new(encoder);

    let mut deleted = 0usize;
    for entry in tar_archive
        .entries()
        .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
    {
        check_cancel(cancel)?;
        let mut entry = entry.map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        let name = entry
            .path()
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        if to_delete.contains(&name) {
            deleted += 1;
            progress(&name, deleted as u64, 0);
            continue;
        }
        let header = entry.header().clone();
        builder
            .append(&header, &mut entry)
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        progress(&name, 0, 0);
    }

    let encoder = builder.into_inner().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    let _out_file = encoder.finish().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    drop(_out_file);

    replace_original(archive, &tmp)?;

    progress("完成", 0, 0);
    Ok(format!("删除完成：{} 个条目", deleted))
}

/// TAR.BZ2 删除：套 bzip2 BzDecoder/BzEncoder，原样重建保留条目。
fn delete_tar_bz2(
    archive: &Path,
    to_delete: &DeleteSet,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    let file = File::open(archive).map_err(EngineError::Io)?;
    let decoder = BzDecoder::new(file);
    let mut tar_archive = tar::Archive::new(decoder);

    let mut tmp = archive.as_os_str().to_os_string();
    tmp.push(".sayhi_tmp");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);

    let out_file = File::create(&tmp).map_err(EngineError::Io)?;
    let encoder = BzEncoder::new(out_file, BzCompression::new(6));
    let mut builder = TarBuilder::new(encoder);

    let mut deleted = 0usize;
    for entry in tar_archive
        .entries()
        .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
    {
        check_cancel(cancel)?;
        let mut entry = entry.map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        let name = entry
            .path()
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        if to_delete.contains(&name) {
            deleted += 1;
            progress(&name, deleted as u64, 0);
            continue;
        }
        let header = entry.header().clone();
        builder
            .append(&header, &mut entry)
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        progress(&name, 0, 0);
    }

    let encoder = builder.into_inner().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    let _out_file = encoder.finish().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    drop(_out_file);

    replace_original(archive, &tmp)?;

    progress("完成", 0, 0);
    Ok(format!("删除完成：{} 个条目", deleted))
}

/// TAR.XZ 删除：套 xz2 XzDecoder/XzEncoder，原样重建保留条目。
fn delete_tar_xz(
    archive: &Path,
    to_delete: &DeleteSet,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    let file = File::open(archive).map_err(EngineError::Io)?;
    let decoder = XzDecoder::new(file);
    let mut tar_archive = tar::Archive::new(decoder);

    let mut tmp = archive.as_os_str().to_os_string();
    tmp.push(".sayhi_tmp");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);

    let out_file = File::create(&tmp).map_err(EngineError::Io)?;
    let encoder = XzEncoder::new(out_file, 6);
    let mut builder = TarBuilder::new(encoder);

    let mut deleted = 0usize;
    for entry in tar_archive
        .entries()
        .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
    {
        check_cancel(cancel)?;
        let mut entry = entry.map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        let name = entry
            .path()
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        if to_delete.contains(&name) {
            deleted += 1;
            progress(&name, deleted as u64, 0);
            continue;
        }
        let header = entry.header().clone();
        builder
            .append(&header, &mut entry)
            .map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
        progress(&name, 0, 0);
    }

    let encoder = builder.into_inner().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    let _out_file = encoder.finish().map_err(|e| EngineError::ArchiveCorrupt(e.to_string()))?;
    drop(_out_file);

    replace_original(archive, &tmp)?;

    progress("完成", 0, 0);
    Ok(format!("删除完成：{} 个条目", deleted))
}

/// 原子替换：Windows 上 `rename` 不能覆盖已存在目标，先移除旧文件再重命名。
fn replace_original(archive: &Path, tmp: &Path) -> Result<(), EngineError> {
    if archive.exists() {
        fs::remove_file(archive)?;
    }
    fs::rename(tmp, archive).map_err(EngineError::Io)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::HashSet;
    use std::io::Write;
    use std::sync::atomic::AtomicBool;

    use zip::write::ZipWriter;
    use zip::write::SimpleFileOptions;

    #[test]
    fn delete_set_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<DeleteSet>();
    }

    /// 删除 ZIP 内条目：原样重打包后，被删条目不再出现，其余条目保留。
    #[test]
    fn delete_zip_removes_selected_entries() {
        let zip_path = std::env::temp_dir().join(format!(
            "sayhi_delete_test_{}_{}.zip",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        // 清理可能残留的同名文件（同一进程多次运行测试时）。
        let _ = std::fs::remove_file(&zip_path);
        let _ = std::fs::remove_file(format!("{}.001", zip_path.display()));

        // 构建测试 ZIP：a.txt / b.txt
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = ZipWriter::new(file);
            writer
                .start_file("a.txt", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"hello").unwrap();
            writer
                .start_file("b.txt", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"world").unwrap();
            writer.finish().unwrap();
        }

        let noop: ProgressCallback = std::sync::Arc::new(|_, _, _| {});
        let cancel = AtomicBool::new(false);

        let mut to_delete = HashSet::new();
        to_delete.insert("a.txt".to_string());
        let result = super::delete(&zip_path, &to_delete, noop, &cancel);
        assert!(result.is_ok(), "删除应成功: {:?}", result.err());

        // 验证 a.txt 被删，b.txt 保留
        let file = std::fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(!names.contains(&"a.txt".to_string()), "a.txt 应已删除");
        assert!(names.contains(&"b.txt".to_string()), "b.txt 应保留");

        let _ = std::fs::remove_file(&zip_path);
    }

    /// RAR 只读：删除应返回 WriteNotSupported。
    #[test]
    fn delete_rar_is_write_not_supported() {
        let rar_path = std::env::temp_dir().join(format!(
            "sayhi_delete_test_{}_{}.rar",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&rar_path);
        std::fs::write(&rar_path, b"Rar!\x1a\x07\x00").unwrap();

        let noop: ProgressCallback = std::sync::Arc::new(|_, _, _| {});
        let cancel = AtomicBool::new(false);

        let mut to_delete = HashSet::new();
        to_delete.insert("a.txt".to_string());
        let result = super::delete(&rar_path, &to_delete, noop, &cancel);
        assert!(matches!(result, Err(EngineError::WriteNotSupported(ArchiveFormat::Rar))));

        let _ = std::fs::remove_file(&rar_path);
    }

    #[test]
    fn delete_iso_read_only_rejected() {
        let noop: ProgressCallback = std::sync::Arc::new(|_, _, _| {});
        let cancel = AtomicBool::new(false);
        let mut to_delete = HashSet::new();
        to_delete.insert("readme.txt".to_string());
        let result = super::delete(Path::new("sample.iso"), &to_delete, noop, &cancel);
        assert!(matches!(result, Err(EngineError::WriteNotSupported(ArchiveFormat::Iso))));
    }

    /// 分卷拒绝：检测到 .001 分卷时应直接拒绝。
    #[test]
    fn delete_split_volume_rejected() {
        let base = std::env::temp_dir().join(format!(
            "sayhi_delete_test_{}_{}.zip",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let vol1 = format!("{}.001", base.display());
        let _ = std::fs::remove_file(&base);
        let _ = std::fs::remove_file(&vol1);
        // 创建基准文件 + 第 1 卷，触发分卷判定。
        std::fs::write(&base, b"PK\x03\x04").unwrap();
        std::fs::write(&vol1, b"fake volume").unwrap();

        let noop: ProgressCallback = std::sync::Arc::new(|_, _, _| {});
        let cancel = AtomicBool::new(false);

        let mut to_delete = HashSet::new();
        to_delete.insert("a.txt".to_string());
        let result = super::delete(&base, &to_delete, noop, &cancel);
        assert!(
            matches!(result, Err(EngineError::Other(ref msg)) if msg == "暂不支持分卷删除"),
            "分卷应被拒绝，实际: {:?}",
            result
        );

        let _ = std::fs::remove_file(&base);
        let _ = std::fs::remove_file(&vol1);
    }
}
