//! ZIP 归档修复：只读原包，抢救有效条目并重建新的有效 ZIP。
//!
//! 与「测试」的区别：测试仅做只读完整性校验，不产生任何输出；
//! 修复会跳过损坏条目，把可恢复的条目写入独立的新归档（原包保持不变）。
//!
//! 两级恢复策略：
//! 1. 中央目录可读：逐条目解压校验 CRC/AES，跳过坏条目后重新打包；
//! 2. 中央目录损坏：扫描本地文件头 `PK\x03\x04`，按 CRC32 校验恢复明文后重新打包。

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use flate2::read::DeflateDecoder;
use zip::write::ZipWriter;
use zip::ZipArchive;

use super::zip_engine::{decode_zip_name, map_copy_error, map_zip_error, zip_options};
use super::{check_cancel, EngineError, ProgressCallback};

/// 修复结果报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairReport {
    /// 成功写入新归档的条目数。
    pub recovered: usize,
    /// 因损坏、加密无密码或不支持的方法而跳过的条目数。
    pub skipped: usize,
    /// 是否使用了本地文件头扫描兜底（中央目录已损坏）。
    pub scanned: bool,
    /// 修复后的归档路径。
    pub output: PathBuf,
}

/// 修复 `archive`，输出到 `output`（调用方保证与原包不同）。
pub fn repair_zip(
    archive: &Path,
    output: &Path,
    password: Option<&str>,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<RepairReport, EngineError> {
    check_cancel(cancel)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = temp_output(output);
    let _ = fs::remove_file(&tmp);

    let result = (|| -> Result<RepairReport, EngineError> {
        if let Ok(file) = File::open(archive) {
            if let Ok(mut reader) = ZipArchive::new(file) {
                return repair_with_central_directory(
                    &mut reader,
                    &tmp,
                    output,
                    password,
                    progress,
                    cancel,
                );
            }
        }
        repair_by_scanning(archive, &tmp, output, password, progress, cancel)
    })();

    match result {
        Ok(report) => {
            if output.exists() {
                fs::remove_file(output)?;
            }
            fs::rename(&tmp, output)?;
            Ok(report)
        }
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(error)
        }
    }
}

fn temp_output(output: &Path) -> PathBuf {
    let mut name = output.as_os_str().to_os_string();
    name.push(".sayhi_repair_tmp");
    PathBuf::from(name)
}

/// 路径 A：中央目录完好，逐条目解压校验后重新压缩写入。
fn repair_with_central_directory<R: Read + Seek>(
    reader: &mut ZipArchive<R>,
    tmp: &Path,
    output: &Path,
    password: Option<&str>,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<RepairReport, EngineError> {
    let total: u64 = (0..reader.len())
        .filter_map(|index| {
            let entry = reader.by_index_raw(index).ok()?;
            (!entry.is_dir()).then(|| entry.size())
        })
        .sum();
    let mut writer = ZipWriter::new(File::create(tmp)?);
    let mut processed = 0u64;
    let mut recovered = 0usize;
    let mut skipped = 0usize;

    for index in 0..reader.len() {
        check_cancel(cancel)?;
        let (name, encrypted, is_dir, size) = {
            let raw = reader
                .by_index_raw(index)
                .map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
            (
                decode_zip_name(raw.name_raw(), raw.name()).into_owned(),
                raw.encrypted(),
                raw.is_dir(),
                raw.size(),
            )
        };

        if is_dir {
            writer.add_directory(name.clone(), zip_options(6, None))?;
            recovered += 1;
            progress(&name, processed, total);
            continue;
        }

        // 加密条目缺密码时跳过，不把错误密码产生的乱码写进修复包。
        if encrypted && password.is_none() {
            skipped += 1;
            progress(&name, processed, total);
            continue;
        }

        // 先解压到临时文件以完成 CRC / AES HMAC 校验，验证通过才写入新归档。
        let entry_tmp = std::env::temp_dir().join(format!(
            "sayhi_zip_repair_entry_{}_{index}.tmp",
            std::process::id()
        ));
        let verified = (|| -> Result<(), EngineError> {
            let mut entry = if encrypted {
                reader
                    .by_index_decrypt(index, password.unwrap_or("").as_bytes())
                    .map_err(map_zip_error)?
            } else {
                reader.by_index(index).map_err(map_zip_error)?
            };
            let mut out = File::create(&entry_tmp)?;
            io::copy(&mut entry, &mut out).map_err(map_copy_error)?;
            Ok(())
        })();

        match verified {
            Ok(()) => {
                let options = zip_options(6, if encrypted { password } else { None });
                writer.start_file(name.clone(), options)?;
                io::copy(&mut File::open(&entry_tmp)?, &mut writer)?;
                recovered += 1;
            }
            Err(_) => skipped += 1,
        }
        let _ = fs::remove_file(&entry_tmp);
        processed += size;
        progress(&name, processed, total);
    }

    writer.finish()?;
    if recovered == 0 {
        return Err(EngineError::ArchiveCorrupt(
            "未能从归档中恢复任何有效条目".to_string(),
        ));
    }
    Ok(RepairReport {
        recovered,
        skipped,
        scanned: false,
        output: output.to_path_buf(),
    })
}

/// 路径 B：中央目录损坏，扫描本地文件头恢复。
fn repair_by_scanning(
    archive: &Path,
    tmp: &Path,
    output: &Path,
    password: Option<&str>,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<RepairReport, EngineError> {
    const LOCAL_SIG: &[u8; 4] = b"PK\x03\x04";
    const CENTRAL_SIG: &[u8; 4] = b"PK\x01\x02";
    const END_SIG: &[u8; 4] = b"PK\x05\x06";

    let file = File::open(archive)?;
    let len = file.metadata()?.len();
    let mut reader = BufReader::new(file);
    let mut writer = ZipWriter::new(File::create(tmp)?);
    let mut pos = 0u64;
    let mut recovered = 0usize;
    let mut skipped = 0usize;

    while let Some(offset) = find_signature(&mut reader, pos, len, LOCAL_SIG)? {
        check_cancel(cancel)?;
        reader.seek(SeekFrom::Start(offset + 4))?;
        let mut header = [0u8; 26];
        if reader.read_exact(&mut header).is_err() {
            pos = offset + 4;
            continue;
        }
        let le16 = |at: usize| u16::from_le_bytes(header[at..at + 2].try_into().unwrap());
        let le32 = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let flags = le16(2);
        let method = le16(4);
        let crc = le32(10);
        let comp_size = le32(14) as u64;
        let name_len = le16(22) as u64;
        let extra_len = le16(24) as u64;
        let data_start = offset + 30 + name_len + extra_len;
        if data_start > len {
            pos = offset + 4;
            continue;
        }
        let mut name_bytes = vec![0u8; name_len as usize];
        if reader.read_exact(&mut name_bytes).is_err() {
            pos = offset + 4;
            continue;
        }
        let name = decode_zip_name(&name_bytes, "").into_owned();

        // 判断压缩数据终点：局部头给出明确大小时直接用；否则找下一个头签名并
        // 尝试扣除 0/12/16 字节的 data descriptor。
        let mut candidates: Vec<u64> = Vec::new();
        if flags & 0x08 == 0 && comp_size > 0 {
            let end = data_start + comp_size;
            if end <= len {
                candidates.push(end);
            }
        }
        if candidates.is_empty() {
            if let Some(boundary) = find_boundary(&mut reader, data_start, len, LOCAL_SIG, CENTRAL_SIG, END_SIG)? {
                for trim in [0u64, 12, 16] {
                    let end = boundary.saturating_sub(trim).max(data_start);
                    if !candidates.contains(&end) {
                        candidates.push(end);
                    }
                }
            }
        }

        let valid_name = !name.is_empty()
            && !name.starts_with('/')
            && !name.contains('\\')
            && !name.contains(':')
            && !name.split('/').any(|part| part == "..");
        // ZipCrypto/AES 的加密数据在局部头扫描阶段无法可靠还原，直接跳过。
        let decryptable = flags & 0x01 == 0;
        let supported_method = method == 0 || method == 8;

        let mut restored: Option<Vec<u8>> = None;
        if valid_name && decryptable && supported_method {
            reader.seek(SeekFrom::Start(data_start))?;
            let max_end = candidates.iter().copied().max().unwrap_or(data_start);
            let mut compressed = vec![0u8; (max_end - data_start) as usize];
            if reader.read_exact(&mut compressed).is_ok() {
                for &end in &candidates {
                    let size = (end - data_start) as usize;
                    if size > compressed.len() {
                        continue;
                    }
                    if let Some(plain) = inflate_or_copy(&compressed[..size], method) {
                        if crc == 0 || crc32(&plain) == crc {
                            restored = Some(plain);
                            break;
                        }
                    }
                }
            }
        }

        match restored {
            Some(plain) => {
                let options = zip_options(6, password);
                if name.ends_with('/') {
                    writer.add_directory(name.clone(), options)?;
                } else {
                    writer.start_file(name.clone(), options)?;
                    writer.write_all(&plain)?;
                }
                recovered += 1;
                progress(&name, recovered as u64, recovered as u64 + skipped as u64);
            }
            None => {
                skipped += 1;
                progress(&name, recovered as u64, recovered as u64 + skipped as u64);
            }
        }

        pos = candidates.first().copied().unwrap_or(offset + 4);
    }

    writer.finish()?;
    if recovered == 0 {
        return Err(EngineError::ArchiveCorrupt(
            "中央目录已损坏，且未能从本地文件头恢复任何有效条目".to_string(),
        ));
    }
    Ok(RepairReport {
        recovered,
        skipped,
        scanned: true,
        output: output.to_path_buf(),
    })
}

fn inflate_or_copy(data: &[u8], method: u16) -> Option<Vec<u8>> {
    match method {
        0 => Some(data.to_vec()),
        8 => {
            let mut decoder = DeflateDecoder::new(data);
            let mut out = Vec::new();
            decoder.read_to_end(&mut out).ok()?;
            Some(out)
        }
        _ => None,
    }
}

/// 从 `from` 开始按块查找 4 字节签名，返回绝对偏移。
fn find_signature(
    reader: &mut BufReader<File>,
    from: u64,
    len: u64,
    sig: &[u8; 4],
) -> io::Result<Option<u64>> {
    const CHUNK: usize = 64 * 1024;
    let mut pos = from;
    let mut buf = vec![0u8; CHUNK + 3];
    while pos + 4 <= len {
        let want = ((CHUNK as u64).min(len - pos)) as usize;
        reader.seek(SeekFrom::Start(pos))?;
        let mut filled = 0usize;
        while filled < want {
            let read = reader.read(&mut buf[filled..want])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        if filled < 4 {
            return Ok(None);
        }
        for i in 0..=filled - 4 {
            if &buf[i..i + 4] == sig {
                return Ok(Some(pos + i as u64));
            }
        }
        if filled < want {
            return Ok(None);
        }
        // 保留末尾 3 字节，避免跨块签名漏检。
        pos += (filled - 3) as u64;
    }
    Ok(None)
}

fn find_boundary(
    reader: &mut BufReader<File>,
    from: u64,
    len: u64,
    a: &[u8; 4],
    b: &[u8; 4],
    c: &[u8; 4],
) -> io::Result<Option<u64>> {
    const CHUNK: usize = 64 * 1024;
    let mut pos = from;
    let mut buf = vec![0u8; CHUNK + 3];
    while pos + 4 <= len {
        let want = ((CHUNK as u64).min(len - pos)) as usize;
        reader.seek(SeekFrom::Start(pos))?;
        let mut filled = 0usize;
        while filled < want {
            let read = reader.read(&mut buf[filled..want])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        if filled < 4 {
            return Ok(None);
        }
        for i in 0..=filled - 4 {
            let window = &buf[i..i + 4];
            if window == a || window == b || window == c {
                return Ok(Some(pos + i as u64));
            }
        }
        if filled < want {
            return Ok(None);
        }
        pos += (filled - 3) as u64;
    }
    Ok(Some(len))
}

/// 标准 IEEE CRC32（校验从本地文件头恢复的明文）。
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::zip_engine::ZipEngine;
    use crate::engine::{ArchiveEngine, BundleSource, OverwritePolicy};
    use std::sync::Arc;

    fn noop() -> ProgressCallback {
        Arc::new(|_, _, _| {})
    }

    fn make_zip(name: &str, files: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("src");
        fs::create_dir_all(&src).unwrap();
        for (rel, data) in files {
            let path = src.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, data).unwrap();
        }
        let archive = temp.path().join(name);
        ZipEngine
            .bundle(
                &[BundleSource {
                    path: src,
                    archive_prefix: None,
                    include: None,
                    exclude: None,
                }],
                &archive,
                6,
                noop(),
                &AtomicBool::new(false),
            )
            .unwrap();
        (temp, archive)
    }

    #[test]
    fn repair_skips_corrupted_entry_and_keeps_others() {
        // 伪随机数据确保压缩流足够长，便于精确定位并破坏单个条目的压缩数据。
        let mut noisy = vec![0u8; 4096];
        let mut seed = 0x1234_5678u32;
        for byte in &mut noisy {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *byte = (seed >> 24) as u8;
        }
        let (temp, archive) = make_zip("broken.zip", &[("good.txt", b"hello"), ("bad.txt", &noisy)]);
        let bytes = fs::read(&archive).unwrap();
        // 按局部头签名定位 `src/bad.txt` 的压缩数据区（条目顺序由打包器决定）。
        let mut data_pos = None;
        let mut search = 0usize;
        while let Some(rel) = bytes[search..].windows(4).position(|w| w == b"PK\x03\x04") {
            let i = search + rel;
            if i + 30 > bytes.len() {
                break;
            }
            let name_len = u16::from_le_bytes(bytes[i + 26..i + 28].try_into().unwrap()) as usize;
            let extra_len = u16::from_le_bytes(bytes[i + 28..i + 30].try_into().unwrap()) as usize;
            let name = &bytes[i + 30..i + 30 + name_len];
            if name == b"src/bad.txt" {
                data_pos = Some(i + 30 + name_len + extra_len);
                break;
            }
            search = i + 4;
        }
        let data_pos = data_pos.expect("应找到 bad.txt 的局部头");
        let mut damaged = bytes.clone();
        for byte in &mut damaged[data_pos + 8..data_pos + 40] {
            *byte ^= 0xFF;
        }
        fs::write(&archive, &damaged).unwrap();

        // 测试应报损坏（只读校验）。
        assert!(
            ZipEngine.test(&archive, noop(), &AtomicBool::new(false)).is_err(),
            "损坏归档的测试应失败"
        );

        // 修复应抢救完好条目并生成新归档。
        let output = temp.path().join("fixed.zip");
        let report = repair_zip(&archive, &output, None, &noop(), &AtomicBool::new(false)).unwrap();
        assert_eq!(report.recovered, 1, "完好文件应恢复: {report:?}");
        assert_eq!(report.skipped, 1, "损坏文件应跳过: {report:?}");
        assert!(!report.scanned, "中央目录完好时不应走扫描兜底");

        let dest = temp.path().join("out");
        ZipEngine
            .decompress(&output, &dest, OverwritePolicy::Overwrite, noop(), &AtomicBool::new(false))
            .unwrap();
        assert_eq!(fs::read(dest.join("src/good.txt")).unwrap(), b"hello");
        assert!(!dest.join("src/bad.txt").exists(), "损坏条目不应出现在修复包中");
    }

    #[test]
    fn repair_recovers_when_central_directory_is_destroyed() {
        let (temp, archive) = make_zip("nocentral.zip", &[("a.txt", b"alpha"), ("b.txt", b"beta")]);
        let bytes = fs::read(&archive).unwrap();
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        fs::write(&archive, &bytes[..central]).unwrap();

        // 中央目录丢失 → 测试与 list 均失败。
        assert!(ZipEngine.list(&archive).is_err(), "中央目录丢失时列条目应失败");
        assert!(
            ZipEngine.test(&archive, noop(), &AtomicBool::new(false)).is_err(),
            "中央目录丢失时测试应失败"
        );

        let output = temp.path().join("fixed.zip");
        let report = repair_zip(&archive, &output, None, &noop(), &AtomicBool::new(false)).unwrap();
        assert!(report.scanned, "应走本地文件头扫描兜底: {report:?}");
        assert_eq!(report.recovered, 2, "两个文件应全部恢复: {report:?}");

        let dest = temp.path().join("out");
        ZipEngine
            .decompress(&output, &dest, OverwritePolicy::Overwrite, noop(), &AtomicBool::new(false))
            .unwrap();
        assert_eq!(fs::read(dest.join("src/a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(dest.join("src/b.txt")).unwrap(), b"beta");
    }

    #[test]
    fn crc32_matches_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
