//! 分卷压缩支持：将已压缩的单一文件切分为固定大小的分卷。
//!
//! 命名规则：输出 `backup.zip` 且分卷启用后，分卷文件为
//! `backup.zip.001`、`backup.zip.002`…（后缀为 3 位数字序列）。
//!
//! 实现策略：先按既有引擎压缩到临时单一文件，再将临时文件按指定大小
//! 切分为各分卷，最后删除临时文件。这样无需修改 7 个格式引擎的写入逻辑，
//! 且 RAR/7Z 只读约束不受影响（分卷仅在可写格式启用）。
//!
//! 解压时：检测同目录下是否存在 `{base}.001`，若存在则按序号顺序串联读取
//! 各分片（或先合并回临时文件再解压）。

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::engine::{check_cancel, EngineError, ProgressCallback};

/// 生成第 `seq` 个分卷的路径：`{output_base}.{seq:03}`。
///
/// 例如 `backup.zip` 第 1 卷 → `backup.zip.001`，第 2 卷 → `backup.zip.002`。
pub fn split_volume_name(output_base: &Path, seq: u32) -> PathBuf {
    let mut name = output_base.to_string_lossy().to_string();
    name.push_str(&format!(".{seq:03}"));
    PathBuf::from(name)
}

/// 探测给定基准路径已存在的分卷（按序号升序、连续至第一个缺失）。
///
/// 用于解压入口：若 `backup.zip.001` 存在，则判定为分卷压缩包。
#[allow(dead_code)]
pub fn detect_split_volumes(output_base: &Path) -> Vec<PathBuf> {
    let parent = output_base.parent().unwrap_or_else(|| Path::new("."));
    let base_name = output_base
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut volumes = Vec::new();
    for seq in 1u32..u32::MAX {
        let candidate = parent.join(format!("{base_name}.{seq:03}"));
        if candidate.exists() {
            volumes.push(candidate);
        } else {
            break;
        }
    }
    volumes
}

/// 判断文件名是否以分卷后缀 `.NNN` 结尾（NNN 为 3 位数字）。
///
/// 例如 `backup.zip.001` → true，`backup.zip` → false，`file.001` → true。
fn is_split_volume_suffix(file_name: &str) -> bool {
    let bytes = file_name.as_bytes();
    // 最少需要 X.001（5 字节）
    if bytes.len() < 5 {
        return false;
    }
    // 倒数第 4 个字节必须是 '.'
    if bytes[bytes.len() - 4] != b'.' {
        return false;
    }
    // 最后 3 个字节必须全为数字
    bytes[bytes.len() - 3..].iter().all(|b| b.is_ascii_digit())
}

/// 解析分卷压缩包：给定任意一卷的路径（如 `backup.zip.001` 或 `backup.zip.005`），
/// 返回 (基准路径, 所有已存在的分卷路径升序，从 `.001` 开始)。
///
/// 基准路径 = 去掉 `.NNN` 后的路径，例如 `backup.zip.001` → `backup.zip`。
/// 若路径不是分卷后缀，或同目录下不存在 `.001`，则返回 None。
pub fn resolve_split_volumes(archive: &Path) -> Option<(PathBuf, Vec<PathBuf>)> {
    let file_name = archive.file_name()?.to_string_lossy().to_string();
    if !is_split_volume_suffix(&file_name) {
        return None;
    }
    // 去掉末尾的 `.NNN`（4 字节），得到基准文件名
    let base_name = &file_name[..file_name.len() - 4];
    let parent = archive.parent()?;
    let base = parent.join(base_name);
    // 以 `.001` 是否存在作为“是否为分卷集”的判定，避免误判普通文件
    let vol1 = split_volume_name(&base, 1);
    if !vol1.exists() {
        return None;
    }
    // 收集所有连续存在的分卷：.001、.002、… 直到第一个缺失
    let mut volumes = Vec::new();
    for seq in 1u32..u32::MAX {
        let candidate = split_volume_name(&base, seq);
        if candidate.exists() {
            volumes.push(candidate);
        } else {
            break;
        }
    }
    Some((base, volumes))
}

/// 将所有分卷按序号顺序串联写入临时文件，返回临时文件路径。
///
/// 临时文件放在系统临时目录，文件名为 `sayhi_zip_split_concat_<pid>`。
/// 调用者负责在使用后删除临时文件。
pub fn concat_split_volumes_to_temp(
    volumes: &[PathBuf],
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<PathBuf, EngineError> {
    let temp = std::env::temp_dir().join(format!(
        "sayhi_zip_split_concat_{}",
        std::process::id()
    ));
    let mut out = File::create(&temp).map_err(EngineError::Io)?;
    let mut written: u64 = 0;
    let total: u64 = volumes
        .iter()
        .filter_map(|v| v.metadata().ok().map(|m| m.len()))
        .sum();
    for (index, vol) in volumes.iter().enumerate() {
        check_cancel(cancel)?;
        let mut in_file = File::open(vol).map_err(EngineError::Io)?;
        std::io::copy(&mut in_file, &mut out).map_err(EngineError::Io)?;
        written = total.min(written + vol.metadata().map(|m| m.len()).unwrap_or(0));
        progress(
            &format!("合并分卷 {}", index + 1),
            written,
            total.max(1),
        );
    }
    out.flush().map_err(EngineError::Io)?;
    progress("合并完成", total, total);
    Ok(temp)
}

/// 将 `source` 文件切分为固定大小的分卷，输出到 `{output_base}.001`、`.002`…。
///
/// 返回实际生成的分卷数量。空文件不生成分卷。
pub fn split_file(
    source: &Path,
    output_base: &Path,
    chunk_size: u64,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<usize, EngineError> {
    if chunk_size == 0 {
        return Err(EngineError::Other("分卷大小必须大于 0".to_string()));
    }
    let mut file = File::open(source).map_err(EngineError::Io)?;
    let total = file.metadata().map_err(EngineError::Io)?.len();
    if total == 0 {
        progress("分卷完成", 0, 0);
        return Ok(0);
    }
    let mut seq: u32 = 1;
    let mut written_in_chunk: u64 = 0;
    let mut out: Option<File> = None;
    let mut copied: u64 = 0;

    let mut buf = [0u8; 64 * 1024];
    loop {
        check_cancel(cancel)?;
        let n = file.read(&mut buf).map_err(EngineError::Io)?;
        if n == 0 {
            break;
        }
        // 将读入的缓冲区按 chunk_size 跨分卷写入。
        let mut offset = 0;
        while offset < n {
            check_cancel(cancel)?;
            // 当前没有打开的分卷，或当前分卷已满 → 新建分卷
            if out.is_none() || written_in_chunk >= chunk_size {
                if let Some(mut f) = out.take() {
                    f.flush().map_err(EngineError::Io)?;
                }
                let volume = split_volume_name(output_base, seq);
                let f = File::create(&volume).map_err(EngineError::Io)?;
                written_in_chunk = 0;
                seq += 1;
                out = Some(f);
            }
            let remaining_in_chunk = chunk_size.saturating_sub(written_in_chunk);
            let available = n - offset;
            let to_write = remaining_in_chunk.min(available as u64) as usize;
            let mut f = out.take().expect("分卷文件句柄");
            f.write_all(&buf[offset..offset + to_write]).map_err(EngineError::Io)?;
            written_in_chunk += to_write as u64;
            copied += to_write as u64;
            offset += to_write;
            out = Some(f);
            progress(&format!("分卷 {}", seq - 1), copied, total);
        }
    }
    if let Some(mut f) = out.take() {
        f.flush().map_err(EngineError::Io)?;
    }
    progress("分卷完成", copied, total);
    Ok((seq - 1) as usize)
}

/// 将已压缩的临时文件切分为分卷，并删除临时文件。
///
/// `chunk_size` 单位为字节。
pub fn compress_and_split(
    temp: &Path,
    output_base: &Path,
    chunk_size: u64,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<usize, EngineError> {
    let count = split_file(temp, output_base, chunk_size, progress, cancel)?;
    // 删除临时文件，忽略删除失败（进程崩溃时残留可由用户手动清理）。
    let _ = fs::remove_file(temp);
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    fn write_temp_file(tag: &str, content: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("创建临时目录");
        let path = dir.path().join(format!("{tag}.bin"));
        std::fs::write(&path, content).expect("写入临时文件");
        (dir, path)
    }

    #[test]
    fn split_volume_name_generates_zero_padded_suffix() {
        let base = PathBuf::from("/tmp/backup.zip");
        assert_eq!(
            split_volume_name(&base, 1),
            PathBuf::from("/tmp/backup.zip.001")
        );
        assert_eq!(
            split_volume_name(&base, 12),
            PathBuf::from("/tmp/backup.zip.012")
        );
        assert_eq!(
            split_volume_name(&base, 123),
            PathBuf::from("/tmp/backup.zip.123")
        );
        // 多重扩展名保留：backup.tar.gz → backup.tar.gz.001
        let base2 = PathBuf::from("/tmp/backup.tar.gz");
        assert_eq!(
            split_volume_name(&base2, 1),
            PathBuf::from("/tmp/backup.tar.gz.001")
        );
    }

    #[test]
    fn split_file_splits_into_fixed_size_chunks() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_dir, source) = write_temp_file("split_source", &[0xAAu8; 1024]);
        let base = source.with_extension("out");
        let progress: ProgressCallback = Arc::new(|_, _, _| {});

        let count = split_file(&source, &base, 300, &progress, &cancel).expect("切分成功");
        assert_eq!(count, 4, "1024 字节按 300 字节切分应得 4 卷（300+300+300+124）");

        let v1 = std::fs::read(split_volume_name(&base, 1)).expect("读取卷 1");
        let v2 = std::fs::read(split_volume_name(&base, 2)).expect("读取卷 2");
        let v3 = std::fs::read(split_volume_name(&base, 3)).expect("读取卷 3");
        let v4 = std::fs::read(split_volume_name(&base, 4)).expect("读取卷 4");
        assert_eq!(v1.len(), 300);
        assert_eq!(v2.len(), 300);
        assert_eq!(v3.len(), 300);
        assert_eq!(v4.len(), 124);
        // 串联后与原文件一致
        let mut concat = Vec::new();
        concat.extend_from_slice(&v1);
        concat.extend_from_slice(&v2);
        concat.extend_from_slice(&v3);
        concat.extend_from_slice(&v4);
        assert_eq!(concat, vec![0xAAu8; 1024]);
        // 第 5 卷不应存在
        assert!(!split_volume_name(&base, 5).exists());
    }

    #[test]
    fn split_file_exact_multiple_no_trailing_empty() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_dir, source) = write_temp_file("split_exact", &[0x42u8; 600]);
        let base = source.with_extension("out");
        let progress: ProgressCallback = Arc::new(|_, _, _| {});

        let count = split_file(&source, &base, 200, &progress, &cancel).expect("切分成功");
        assert_eq!(count, 3, "600 字节按 200 字节切分应得恰好 3 卷，无空尾卷");
        assert!(!split_volume_name(&base, 4).exists(), "不应产生空尾卷");
    }

    #[test]
    fn split_file_empty_source_no_volumes() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_dir, source) = write_temp_file("split_empty", &[]);
        let base = source.with_extension("out");
        let progress: ProgressCallback = Arc::new(|_, _, _| {});

        let count = split_file(&source, &base, 100, &progress, &cancel).expect("切分成功");
        assert_eq!(count, 0, "空文件不应生成分卷");
    }

    #[test]
    fn split_file_zero_chunk_size_errors() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_dir, source) = write_temp_file("split_zero", &[1u8; 10]);
        let base = source.with_extension("out");
        let progress: ProgressCallback = Arc::new(|_, _, _| {});

        let err = split_file(&source, &base, 0, &progress, &cancel)
            .unwrap_err();
        assert!(
            matches!(err, EngineError::Other(_)),
            "分卷大小为 0 应返回错误：{err:?}"
        );
    }

    #[test]
    fn detect_split_volumes_returns_consecutive() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_dir, source) = write_temp_file("split_detect", &[1u8; 100]);
        let base = source.with_extension("out");
        let progress: ProgressCallback = Arc::new(|_, _, _| {});
        split_file(&source, &base, 40, &progress, &cancel).unwrap();
        // base.out 不存在（只生成 .001-.003），detect 以 base 为基准查找 base.001…
        let volumes = detect_split_volumes(&base);
        assert_eq!(volumes.len(), 3);
        assert_eq!(volumes[0], split_volume_name(&base, 1));
        assert_eq!(volumes[1], split_volume_name(&base, 2));
        assert_eq!(volumes[2], split_volume_name(&base, 3));
    }

    #[test]
    fn resolve_split_volumes_from_any_volume() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_dir, source) = write_temp_file("split_resolve", &[9u8; 500]);
        let base = source.with_extension("out");
        let progress: ProgressCallback = Arc::new(|_, _, _| {});
        split_file(&source, &base, 150, &progress, &cancel).unwrap();
        // 生成 base.out.001、.002、.003、.004（500/150=3.33→4卷）

        // 从第 1 卷解析
        let (base_path, volumes) = resolve_split_volumes(&split_volume_name(&base, 1))
            .expect("第 1 卷应解析为分卷集");
        assert_eq!(base_path, base, "基准路径应为去掉后缀后的路径");
        assert_eq!(volumes.len(), 4, "应找到 4 个分卷");
        assert_eq!(volumes[0], split_volume_name(&base, 1));
        assert_eq!(volumes[1], split_volume_name(&base, 2));
        assert_eq!(volumes[2], split_volume_name(&base, 3));
        assert_eq!(volumes[3], split_volume_name(&base, 4));

        // 从第 3 卷解析（用户可能打开任意一卷）
        let (base_path2, volumes2) = resolve_split_volumes(&split_volume_name(&base, 3))
            .expect("第 3 卷也应解析为同一分卷集");
        assert_eq!(base_path2, base);
        assert_eq!(volumes2.len(), 4);
    }

    #[test]
    fn resolve_split_volumes_returns_none_for_regular_file() {
        let (_dir, source) = write_temp_file("split_regular", &[1u8; 10]);
        // 普通文件（无 .NNN 后缀）不是分卷
        assert!(
            resolve_split_volumes(&source).is_none(),
            "普通文件不应被识别为分卷"
        );
        // 只有一个 .001 文件但无其他卷：仍视为分卷（只要 .001 存在）
        // 但普通文件名以 .001 结尾且无 .001 本身……这里测试文件名不以 .NNN 结尾的情况
    }

    #[test]
    fn resolve_split_volumes_returns_none_for_missing_vol1() {
        let (_dir, source) = write_temp_file("split_novol1", &[1u8; 10]);
        let base = source.with_extension("out");
        // 只有 .002 没有 .001，不应被识别为分卷集
        let vol2 = split_volume_name(&base, 2);
        std::fs::write(&vol2, &[1u8; 10]).unwrap();
        assert!(
            resolve_split_volumes(&vol2).is_none(),
            "缺少 .001 时不应识别为分卷集"
        );
        let _ = std::fs::remove_file(&vol2);
    }

    #[test]
    fn concat_split_volumes_to_temp_reconstructs_original() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_dir, source) = write_temp_file("split_concat", &[0xAB; 1000]);
        let base = source.with_extension("out");
        let progress: ProgressCallback = Arc::new(|_, _, _| {});
        split_file(&source, &base, 250, &progress, &cancel).unwrap();
        // 生成 .001-.004（250*4=1000）

        let (base_path, volumes) = resolve_split_volumes(&split_volume_name(&base, 1))
            .expect("应解析为分卷集");
        assert_eq!(volumes.len(), 4);

        let temp = concat_split_volumes_to_temp(&volumes, &progress, &cancel)
            .expect("合并分卷应成功");
        let merged = std::fs::read(&temp).expect("读取合并后的临时文件");
        assert_eq!(merged, vec![0xAB; 1000], "合并后内容应与原文件一致");
        // 清理临时文件
        let _ = std::fs::remove_file(&temp);
        // 确保临时文件不在输出目录（base 同目录）
        assert!(!temp.starts_with(&base_path));
    }

    /// 集成测试：创建真实 ZIP，切分为分卷，再通过 service::decompress::list
    /// 从首分卷 `.001` 列出条目，验证解压端能透明读取分卷。
    #[test]
    fn decompress_list_from_split_volume() {
        use crate::service::decompress;
        use std::fs::File;
        use zip::write::{SimpleFileOptions, ZipWriter};

        let cancel = Arc::new(AtomicBool::new(false));
        let progress: ProgressCallback = Arc::new(|_, _, _| {});

        // 1. 创建真实 ZIP，包含两个文本条目
        let temp_dir = tempfile::tempdir().expect("临时目录");
        let zip_path = temp_dir.path().join("testdata.zip");
        {
            let file = File::create(&zip_path).expect("创建 zip");
            let mut writer = ZipWriter::new(file);
            writer
                .start_file("hello.txt", SimpleFileOptions::default())
                .expect("写入 hello.txt");
            writer.write_all(b"hello world").expect("写入内容");
            writer
                .start_file("foo/bar.txt", SimpleFileOptions::default())
                .expect("写入 foo/bar.txt");
            writer.write_all(b"nested content").expect("写入内容");
            writer.finish().expect("完成写入");
        }

        // 2. 将 ZIP 切分为分卷（每卷 200 字节）
        let base = zip_path.clone();
        split_file(&zip_path, &base, 200, &progress, &cancel).expect("切分 ZIP");
        // 验证分卷存在
        assert!(
            split_volume_name(&base, 1).exists(),
            "分卷 .001 应存在"
        );
        assert!(
            split_volume_name(&base, 2).exists(),
            "分卷 .002 应存在"
        );

        // 3. 从首分卷 .001 列出条目（应透明合并分卷后读取）
        let first_vol = split_volume_name(&base, 1);
        let entries = decompress::list(&first_vol, None).expect("从分卷列出条目应成功");
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(
            names.contains(&"hello.txt"),
            "应列出 hello.txt，实际={:?}",
            names
        );
        assert!(
            names.contains(&"foo/bar.txt"),
            "应列出 foo/bar.txt，实际={:?}",
            names
        );

        // 4. 清理分卷文件
        for seq in 1u32.. {
            let vol = split_volume_name(&base, seq);
            if vol.exists() {
                let _ = std::fs::remove_file(&vol);
            } else {
                break;
            }
        }
    }
}
