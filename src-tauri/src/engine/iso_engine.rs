//! ISO 9660 只读引擎（hadris-iso）：列出、完整/选中解压与完整性测试。
//!
//! ISO 使用 2048 字节逻辑扇区，目录与文件内容均按顺序流式读取，不将整个
//! 镜像加载到内存；符号链接、设备节点与 `.` / `..` 条目跳过；写入一律返回
//! `WriteNotSupported`（与 RAR 相同）。

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use hadris_iso::directory::DirectoryRef;
use hadris_iso::read::{DirEntry, IsoImage};

use super::{
    check_cancel, resolve_extract_path, safe_join, ArchiveEngine, ArchiveEntry, ArchiveFormat,
    EngineError, ProgressCallback,
};

/// 单次读取的块大小（64 KiB），避免大文件占用整块内存。
const CHUNK_SIZE: usize = 64 * 1024;
/// 防止损坏/恶意 ISO 的循环目录引用导致无限递归。
const MAX_DEPTH: usize = 64;

/// 已展开的 ISO 条目：归档内路径 + 原始目录项（供流式读取）。
struct IsoItem {
    name: String,
    entry: DirEntry,
    is_dir: bool,
}

fn iso_err(error: impl std::fmt::Display) -> EngineError {
    EngineError::ArchiveCorrupt(format!("ISO 9660 解析失败: {error}"))
}

/// 清理 ISO 9660 目录项名称：去掉 NUL/控制字符与 `;1` 版本号后缀。
fn clean_name(raw: &str) -> String {
    let mut name: String = raw.chars().filter(|c| !c.is_control()).collect();
    if let Some((base, version)) = name.rsplit_once(';') {
        if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()) {
            name = base.to_string();
        }
    }
    name.trim_end_matches('.').to_string()
}

/// 读取目录项显示名：优先 Rock Ridge NM，其次 Joliet UTF-16BE，最后原始字节。
fn decode_entry_name(entry: &DirEntry, joliet: bool) -> String {
    if let Some(alt) = entry
        .rrip
        .as_ref()
        .and_then(|rrip| rrip.alternate_name.as_deref())
    {
        return clean_name(alt);
    }
    let raw = entry.name();
    if joliet && raw.len().is_multiple_of(2) {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        if let Ok(decoded) = String::from_utf16(&units) {
            let cleaned = clean_name(&decoded);
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }
    clean_name(&String::from_utf8_lossy(raw))
}

/// 递归展开 ISO 目录树。
fn walk_dir<DATA: Read + Seek>(
    image: &IsoImage<DATA>,
    dir_ref: DirectoryRef,
    prefix: &str,
    joliet: bool,
    depth: usize,
    out: &mut Vec<IsoItem>,
) -> Result<(), EngineError> {
    if depth > MAX_DEPTH {
        return Err(EngineError::ArchiveCorrupt("ISO 目录层级过深".into()));
    }
    let dir = image.open_dir(dir_ref);
    for item in dir.entries() {
        let entry = item.map_err(iso_err)?;
        // `.` / `..`、Rock Ridge 符号链接与设备节点不参与列出与解压。
        if entry.is_special()
            || entry
                .rrip
                .as_ref()
                .is_some_and(|r| r.symlink_target.is_some() || r.device_number.is_some())
        {
            continue;
        }
        let name = decode_entry_name(&entry, joliet);
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let arc_name = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let is_dir = entry.is_directory();
        if is_dir {
            out.push(IsoItem {
                name: format!("{arc_name}/"),
                entry: entry.clone(),
                is_dir: true,
            });
            let child_ref = entry.as_dir_ref(image).map_err(iso_err)?;
            walk_dir(image, child_ref, &arc_name, joliet, depth + 1, out)?;
        } else {
            out.push(IsoItem {
                name: arc_name,
                entry,
                is_dir: false,
            });
        }
    }
    Ok(())
}

/// 打开 ISO 镜像并展开全部条目。
fn collect_items(path: &Path) -> Result<(IsoImage<BufReader<File>>, Vec<IsoItem>), EngineError> {
    let file = BufReader::new(File::open(path)?);
    let image = IsoImage::open(file).map_err(iso_err)?;
    // 优先 Joliet（保留 Unicode 与大小写），其次按 hadris 的用途评分选根目录；
    // Level1 + Rock Ridge 时 `best_choice()` 会选带 RRIP 名称的根。
    let root_dirs = image.root_dirs();
    let joliet_root = root_dirs
        .iter()
        .find(|root| matches!(root.entry_type(), hadris_iso::file::EntryType::Joliet { .. }));
    let root = joliet_root
        .map(|root| (root.dir_ref(), root.entry_type()))
        .or_else(|| root_dirs.try_best_choice().map(|root| (root.dir_ref(), root.entry_type())))
        .ok_or_else(|| EngineError::ArchiveCorrupt("ISO 镜像没有可用的根目录".into()))?;
    let joliet = matches!(root.1, hadris_iso::file::EntryType::Joliet { .. });
    let mut items = Vec::new();
    walk_dir(&image, root.0, "", joliet, 0, &mut items)?;
    Ok((image, items))
}

/// 按 `select` 过滤解压 ISO 条目；`select` 收到 `/` 分隔的归档内路径。
pub fn extract_iso_selected(
    archive: &Path,
    dest: &Path,
    policy: super::OverwritePolicy,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    select: &dyn Fn(&str) -> bool,
) -> Result<(), EngineError> {
    let (image, items) = collect_items(archive)?;
    let total: u64 = items
        .iter()
        .filter(|item| !item.is_dir && select(&item.name))
        .map(|item| item.entry.total_size())
        .sum();
    let mut processed = 0u64;
    let mut used: HashSet<PathBuf> = HashSet::new();

    for item in &items {
        check_cancel(cancel)?;
        if !select(&item.name) {
            continue;
        }
        let safe = safe_join(dest, &item.name)
            .ok_or_else(|| EngineError::Other(format!("不安全的归档路径: {}", item.name)))?;
        if item.is_dir {
            fs::create_dir_all(&safe)?;
            progress(&item.name, processed, total);
            continue;
        }
        let Some(target) = resolve_extract_path(dest, &item.name, policy, &mut used) else {
            progress(&item.name, processed, total);
            continue;
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut chunks = image
            .read_file_chunked::<CHUNK_SIZE>(&item.entry)
            .map_err(iso_err)?;
        let mut writer = BufWriter::new(File::create(&target)?);
        while let Some(chunk) = chunks.next_chunk().map_err(iso_err)? {
            check_cancel(cancel)?;
            writer.write_all(&chunk)?;
            processed += chunk.len() as u64;
            progress(&item.name, processed, total);
        }
        writer.flush()?;
    }
    Ok(())
}

/// ISO 9660 只读引擎。
pub struct IsoEngine;

impl ArchiveEngine for IsoEngine {
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError> {
        let (_image, items) = collect_items(archive)?;
        Ok(items
            .into_iter()
            .map(|item| {
                let size = if item.is_dir { 0 } else { item.entry.total_size() };
                ArchiveEntry {
                    name: item.name,
                    size,
                    compressed_size: size,
                    is_dir: item.is_dir,
                    modified: None,
                    encrypted: false,
                }
            })
            .collect())
    }

    fn compress(
        &self,
        _source: &Path,
        _output: &Path,
        _level: u32,
        _progress: ProgressCallback,
        _cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        Err(EngineError::WriteNotSupported(ArchiveFormat::Iso))
    }

    fn bundle(
        &self,
        _sources: &[super::super::config::bundle::BundleSource],
        _output: &Path,
        _level: u32,
        _progress: ProgressCallback,
        _cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        Err(EngineError::WriteNotSupported(ArchiveFormat::Iso))
    }

    fn decompress(
        &self,
        archive: &Path,
        dest: &Path,
        policy: super::OverwritePolicy,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        extract_iso_selected(archive, dest, policy, &progress, cancel, &|_| true)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::Arc;

    use hadris_iso::read::PathSeparator;
    use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
    use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

    use super::*;
    use crate::engine::{EngineFactory, OverwritePolicy};
    use crate::format::detector::detect_magic;
    use crate::service::decompress::{decompress, list, decompress_selected, test as test_archive};

    fn noop_progress() -> ProgressCallback {
        Arc::new(|_, _, _| {})
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sayhi_zip_iso_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 用 hadris 写 API 即时生成 ISO 夹具，不向仓库提交二进制镜像。
    fn build_iso_fixture(features: CreationFeatures) -> Vec<u8> {
        let input = InputFiles {
            path_separator: PathSeparator::ForwardSlash,
            files: vec![
                IsoFile::File {
                    name: Arc::new("readme.txt".to_string()),
                    contents: b"Hello, ISO 9660!".to_vec(),
                },
                IsoFile::Directory {
                    name: Arc::new("docs".to_string()),
                    children: vec![IsoFile::File {
                        name: Arc::new("guide.txt".to_string()),
                        contents: b"NachaZip ISO guide".to_vec(),
                    }],
                },
            ],
        };
        let options = IsoFormatOptions {
            volume_name: "NACHAZIP_TEST".to_string(),
            system_id: None,
            volume_set_id: None,
            publisher_id: None,
            preparer_id: None,
            application_id: None,
            sector_size: 2048,
            path_separator: PathSeparator::ForwardSlash,
            features,
            strict_charset: false,
        };
        let mut buffer = Cursor::new(Vec::new());
        IsoImageWriter::create(&mut buffer, input, options).unwrap();
        buffer.into_inner()
    }

    #[test]
    fn iso_magic_detected_at_pvd_offset() {
        let root = temp_dir("magic");
        let iso = root.join("sample.iso");
        fs::write(&iso, build_iso_fixture(CreationFeatures::default())).unwrap();
        assert_eq!(detect_magic(&iso).unwrap(), Some(ArchiveFormat::Iso));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn iso_list_decompress_and_test() {
        let root = temp_dir("full");
        let iso = root.join("sample.iso");
        fs::write(&iso, build_iso_fixture(CreationFeatures::default())).unwrap();

        let entries = list(&iso, None).unwrap();
        assert!(entries.iter().any(|e| e.name == "README.TXT;1" || e.name == "readme.txt" || e.name.to_ascii_uppercase().starts_with("README.TXT")));
        assert!(entries.iter().any(|e| e.is_dir && e.name.to_ascii_uppercase().starts_with("DOCS")));
        assert!(entries.iter().any(|e| e.name.to_ascii_uppercase().contains("GUIDE.TXT")));
        assert!(entries.iter().all(|e| !e.encrypted));

        let dest = root.join("out");
        decompress(&iso, &dest, OverwritePolicy::Overwrite, None, noop_progress(), &AtomicBool::new(false)).unwrap();
        let readme = entries
            .iter()
            .find(|e| !e.is_dir && e.name.to_ascii_uppercase().starts_with("README.TXT"))
            .unwrap();
        assert_eq!(fs::read(dest.join(&readme.name)).unwrap(), b"Hello, ISO 9660!");
        let guide = entries
            .iter()
            .find(|e| !e.is_dir && e.name.to_ascii_uppercase().contains("GUIDE.TXT"))
            .unwrap();
        assert_eq!(fs::read(dest.join(&guide.name)).unwrap(), b"NachaZip ISO guide");

        test_archive(&iso, None, noop_progress(), &AtomicBool::new(false)).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn iso_selected_extract_and_overwrite_policies() {
        let root = temp_dir("selected");
        let iso = root.join("sample.iso");
        fs::write(&iso, build_iso_fixture(CreationFeatures::joliet(hadris_iso::joliet::JolietLevel::Level3))).unwrap();

        let entries = list(&iso, None).unwrap();
        let readme = entries
            .iter()
            .find(|e| !e.is_dir && e.name == "readme.txt")
            .expect("Joliet 名称应保留小写与扩展名");
        assert_eq!(readme.size, b"Hello, ISO 9660!".len() as u64);
        let guide = entries
            .iter()
            .find(|e| !e.is_dir && e.name == "docs/guide.txt")
            .expect("Joliet 子目录名称应正确解码");

        let dest = root.join("out");
        decompress_selected(
            &iso,
            &dest,
            OverwritePolicy::Overwrite,
            None,
            &|name| name == "readme.txt",
            noop_progress(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(dest.join("readme.txt")).unwrap(), b"Hello, ISO 9660!");
        assert!(!dest.join(&guide.name).exists());

        // Skip 策略保留已有文件
        fs::write(dest.join("readme.txt"), b"existing").unwrap();
        decompress_selected(
            &iso,
            &dest,
            OverwritePolicy::Skip,
            None,
            &|name| name == "readme.txt",
            noop_progress(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(dest.join("readme.txt")).unwrap(), b"existing");

        // Rename 策略生成 readme (1).txt
        decompress_selected(
            &iso,
            &dest,
            OverwritePolicy::Rename,
            None,
            &|name| name == "readme.txt",
            noop_progress(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(dest.join("readme (1).txt")).unwrap(), b"Hello, ISO 9660!");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn iso_is_read_only() {
        let engine = EngineFactory::create(ArchiveFormat::Iso).unwrap();
        assert!(!ArchiveFormat::Iso.supports_write());
        assert!(matches!(
            engine.compress(Path::new("a"), Path::new("b"), 6, noop_progress(), &AtomicBool::new(false)),
            Err(EngineError::WriteNotSupported(ArchiveFormat::Iso))
        ));
        assert!(matches!(
            engine.bundle(&[], Path::new("b.iso"), 6, noop_progress(), &AtomicBool::new(false)),
            Err(EngineError::WriteNotSupported(ArchiveFormat::Iso))
        ));
    }
}
