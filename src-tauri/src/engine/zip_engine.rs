//! ZIP 引擎（读写，设计方案 5.1 的 ZipEngine）。
//!
//! 写入支持 WinZip AES-256 加密（`zip` crate 的 `AesMode::Aes256`）；
//! 读取支持 AES-128/192/256 与传统 ZipCrypto 的密码解密。
//! 条目名解码保留 UTF-8 优先 + GBK 回退，兼容中文 Windows 工具生成的 zip。

use std::borrow::Cow;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use encoding_rs::GBK;
use zip::result::ZipError;
use zip::write::{FileOptions, ZipWriter};
use zip::{AesMode, CompressionMethod, ZipArchive};

/// 解码 ZIP 条目名的原始字节。
///
/// zip 对未设置 UTF-8 标志位（GPBF bit 11）的名称一律用 CP437 解码，
/// 但中文 Windows 工具（WinRAR/360/系统压缩）用 GBK 编码且不设该标志位，
/// 且本库写端 `start_file` 写入 UTF-8 字节时同样不设标志位——两种情况都会被
/// 误解码成 CP437 乱码。这里按原始字节重新判定：
/// 1. 严格 UTF-8 成功 → 直接用（标准 zip 与本应用自打包的中文名）；
/// 2. 否则按 GBK/GB18030 解码（中文 Windows 工具生成的 zip）；
/// 3. 都不行时回退到 zip 库已解码的字符串（CP437，覆盖纯西文老式 zip）。
///
/// `fallback` 为 `ZipFile::name()` 的结果，`raw` 为 `ZipFile::name_raw()`。
pub(crate) fn decode_zip_name<'a>(raw: &'a [u8], fallback: &'a str) -> Cow<'a, str> {
    if let Ok(utf8) = std::str::from_utf8(raw) {
        return Cow::Borrowed(utf8);
    }
    let (gbk, _, had_errors) = GBK.decode(raw);
    if !had_errors {
        return gbk;
    }
    Cow::Borrowed(fallback)
}

use crate::config::bundle::BundleSource;
use std::collections::HashSet;

use crate::engine::{
    check_cancel, plan_sources, resolve_extract_path, safe_join, ArchiveEngine, ArchiveEntry,
    EngineError, OverwritePolicy, PlannedEntry, ProgressCallback,
};

pub struct ZipEngine;

impl ZipEngine {
    /// 列出 ZIP 条目。`password` 仅用于校验加密条目：
    /// - 无加密条目 → 密码被忽略；
    /// - 有加密条目但无密码 → 仍列出中央目录元数据供预览（条目标记 `encrypted`），
    ///   解压时才返回 [`EngineError::PasswordRequired`]；
    /// - 密码错误 → [`EngineError::InvalidPassword`]（AES 校验值 / ZipCrypto 头部字节）。
    ///
    /// 条目元数据一律走 `by_index_raw`（不解密），加密归档无需密码也能列出
    /// 名称与大小；只有非目录的加密条目才做即时密码校验（AES 与 ZipCrypto
    /// 都在构造解密读取器时立即校验）。目录条目无数据流，跳过校验——
    /// `AesReader` 对 `compressed_size == 0` 的目录会下溢。
    fn list_entries(
        archive: &Path,
        password: Option<&str>,
    ) -> Result<Vec<ArchiveEntry>, EngineError> {
        let file = File::open(archive)?;
        let mut reader = ZipArchive::new(file)?;
        let mut entries = Vec::with_capacity(reader.len());
        for index in 0..reader.len() {
            let (name, encrypted, size, compressed_size, is_dir, modified) = {
                let raw = reader
                    .by_index_raw(index)
                    .map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
                (
                    decode_zip_name(raw.name_raw(), raw.name()).into_owned(),
                    raw.encrypted(),
                    raw.size(),
                    raw.compressed_size(),
                    raw.is_dir(),
                    raw.last_modified().and_then(|time| {
                        let date = chrono::NaiveDate::from_ymd_opt(
                            time.year() as i32,
                            time.month() as u32,
                            time.day() as u32,
                        )?;
                        let naive = date.and_hms_opt(
                            time.hour() as u32,
                            time.minute() as u32,
                            time.second() as u32,
                        )?;
                        Some(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(
                            naive,
                            chrono::Utc,
                        ))
                    }),
                )
            };
            if encrypted && !is_dir {
                if let Some(password) = password {
                    // 提供密码时校验其正确性；无密码时仅列出中央目录中的元数据供预览。
                    let _ = reader
                        .by_index_decrypt(index, password.as_bytes())
                        .map_err(map_zip_error)?;
                }
            }
            entries.push(ArchiveEntry {
                name,
                size,
                compressed_size,
                is_dir,
                modified,
                encrypted,
            });
        }
        Ok(entries)
    }
}

impl ArchiveEngine for ZipEngine {
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError> {
        Self::list_entries(archive, None)
    }

    fn list_with_password(
        &self,
        archive: &Path,
        password: &str,
    ) -> Result<Vec<ArchiveEntry>, EngineError> {
        Self::list_entries(archive, Some(password))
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
        level: u32,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        self.bundle_with_password(sources, output, level, None, progress, cancel)
    }

    fn bundle_with_password(
        &self,
        sources: &[BundleSource],
        output: &Path,
        level: u32,
        password: Option<&str>,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let entries = plan_sources(sources)?;
        write_zip(&entries, output, level, password, &progress, cancel)
    }

    fn decompress(
        &self,
        archive: &Path,
        dest: &Path,
        policy: OverwritePolicy,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        self.decompress_with_password(archive, dest, policy, None, progress, cancel)
    }

    fn decompress_with_password(
        &self,
        archive: &Path,
        dest: &Path,
        policy: OverwritePolicy,
        password: Option<&str>,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        extract_zip_filtered(archive, dest, policy, password, &progress, cancel, &|_| true)
    }

    fn test(
        &self,
        archive: &Path,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        self.test_with_password(archive, None, progress, cancel)
    }

    fn test_with_password(
        &self,
        archive: &Path,
        password: Option<&str>,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let dest = std::env::temp_dir().join(format!("sayhi_zip_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        fs::create_dir_all(&dest)?;
        let result = extract_zip_filtered(
            archive,
            &dest,
            OverwritePolicy::Overwrite,
            password,
            &progress,
            cancel,
            &|_| true,
        );
        let _ = fs::remove_dir_all(&dest);
        result
    }
}

/// 探测 ZIP 归档中是否含有加密条目（无需密码，失败返回 false）。
/// 用于 UI 决定是否显示「解压密码」输入框。
pub fn is_zip_encrypted(archive: &Path) -> bool {
    let Ok(file) = File::open(archive) else {
        return false;
    };
    let Ok(mut reader) = ZipArchive::new(file) else {
        return false;
    };
    (0..reader.len()).any(|index| {
        reader
            .by_index_raw(index)
            .map(|entry| entry.encrypted())
            .unwrap_or(false)
    })
}

pub(crate) fn zip_options<'a>(level: u32, password: Option<&'a str>) -> FileOptions<'a, ()> {
    let options = FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(level.clamp(0, 9) as i64));
    match password {
        Some(password) if !password.is_empty() => {
            options.with_aes_encryption(AesMode::Aes256, password)
        }
        _ => options,
    }
}

fn ensure_parent(output: &Path) -> Result<(), EngineError> {
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

fn write_zip(
    entries: &[PlannedEntry],
    output: &Path,
    level: u32,
    password: Option<&str>,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    ensure_parent(output)?;
    let total = PlannedEntry::total_size(entries);
    let file = File::create(output)?;
    let mut writer = ZipWriter::new(file);
    let mut processed = 0u64;

    for (index, entry) in entries.iter().enumerate() {
        check_cancel(cancel)?;
        let options = zip_options(level, password);
        if entry.is_dir {
            writer.add_directory(entry.name.clone(), options)?;
        } else {
            let mut source = File::open(&entry.source)?;
            writer.start_file(entry.name.clone(), options)?;
            io::copy(&mut source, &mut writer)?;
            processed += entry.size;
        }
        if index % 16 == 0 || index + 1 == entries.len() {
            progress(&entry.name, processed, total);
        }
    }

    writer.finish()?;
    progress("完成", total, total);
    Ok(())
}

/// 按 `select` 过滤条目解压（`select` 收到归档内路径，返回 true 才写出）。
#[allow(dead_code)]
pub fn extract_zip_selected(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    password: Option<&str>,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    select: &dyn Fn(&str) -> bool,
) -> Result<(), EngineError> {
    extract_zip_filtered(archive, dest, policy, password, progress, cancel, select)
}

fn extract_zip_filtered(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    password: Option<&str>,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
    select: &dyn Fn(&str) -> bool,
) -> Result<(), EngineError> {
    let file = File::open(archive)?;
    let mut reader = ZipArchive::new(file)?;
    let total: u64 = (0..reader.len())
        .filter_map(|index| {
            let entry = reader.by_index_raw(index).ok()?;
            let name = decode_zip_name(entry.name_raw(), entry.name());
            (select(&name) && !entry.is_dir()).then(|| entry.size())
        })
        .sum();
    let mut processed = 0u64;
    let mut used: HashSet<PathBuf> = HashSet::new();

    for index in 0..reader.len() {
        check_cancel(cancel)?;
        // 先读原始元数据（不解密），以便准确判断条目名、目录、是否加密；
        // 作用域结束即释放对 reader 的可变借用，随后再按索引打开解密读取器。
        let (name, encrypted, size, is_dir) = {
            let raw = reader
                .by_index_raw(index)
                .map_err(|error| EngineError::ArchiveCorrupt(error.to_string()))?;
            (
                decode_zip_name(raw.name_raw(), raw.name()).into_owned(),
                raw.encrypted(),
                raw.size(),
                raw.is_dir(),
            )
        };
        if !select(&name) {
            continue;
        }
        let safe = safe_join(dest, &name)
            .ok_or_else(|| EngineError::Other(format!("不安全的归档路径: {name}")))?;
        if is_dir {
            // 目录始终创建，不参与覆盖策略；否则子条目无处写入。
            fs::create_dir_all(&safe)?;
            progress(&name, processed, total);
            continue;
        }
        if encrypted && password.is_none() {
            return Err(EngineError::PasswordRequired);
        }
        let Some(target) = resolve_extract_path(dest, &name, policy, &mut used) else {
            progress(&name, processed, total);
            continue;
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut entry = if encrypted {
            reader
                .by_index_decrypt(index, password.unwrap_or("").as_bytes())
                .map_err(map_zip_error)?
        } else {
            reader.by_index(index).map_err(map_zip_error)?
        };
        let mut output = File::create(&target)?;
        io::copy(&mut entry, &mut output).map_err(map_copy_error)?;
        processed += size;
        progress(&name, processed, total);
    }
    progress("完成", total, total);
    Ok(())
}

pub(crate) fn map_zip_error(error: ZipError) -> EngineError {
    match error {
        ZipError::InvalidPassword => EngineError::InvalidPassword,
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => EngineError::PasswordRequired,
        other => EngineError::ArchiveCorrupt(other.to_string()),
    }
}

/// AES 校验失败在 zip 2.x 中封装为 io::Error（HMAC 不匹配）；
/// 识别后返回明确的密码错误，而不是含糊的「IO 错误」。
pub(crate) fn map_copy_error(error: io::Error) -> EngineError {
    let text = error.to_string().to_lowercase();
    if text.contains("invalid password") || text.contains("authentication code") {
        EngineError::InvalidPassword
    } else {
        EngineError::Io(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use zip::write::SimpleFileOptions;

    /// GBK 编码的 "中文文档.txt"（中文 Windows 工具生成的 zip 条目名）。
    const GBK_NAME: &[u8] = &[
        0xd6, 0xd0, 0xce, 0xc4, 0xce, 0xc4, 0xb5, 0xb5, 0x2e, 0x74, 0x78, 0x74,
    ];

    #[test]
    fn decode_zip_name_prefers_utf8_bytes() {
        // 标准 zip（UTF-8 + 标志位）与本应用自打包（UTF-8 无标志）都走 UTF-8 分支。
        let utf8 = "中文文档.txt".as_bytes();
        assert_eq!(decode_zip_name(utf8, "乱码"), "中文文档.txt");
    }

    #[test]
    fn decode_zip_name_falls_back_to_gbk() {
        // GBK 字节不是合法 UTF-8 → 按 GBK 解码为中文。
        assert_eq!(decode_zip_name(GBK_NAME, "乱码"), "中文文档.txt");
    }

    #[test]
    fn decode_zip_name_ascii_unchanged() {
        assert_eq!(decode_zip_name(b"readme.txt", "readme.txt"), "readme.txt");
    }

    #[test]
    fn decode_zip_name_invalid_bytes_use_fallback() {
        // 0x81 单独出现：UTF-8 非法，GBK 也无法完整解码 → 回退到 zip 库结果。
        let invalid = [0x81, 0x20, 0x82];
        assert_eq!(decode_zip_name(&invalid, "fallback"), "fallback");
    }

    #[test]
    fn list_decodes_chinese_name_written_by_this_app() {
        // 本应用写端写入 UTF-8 字节但不设 UTF-8 标志位；list 应能正确解回中文名。
        let temp = tempfile::tempdir().expect("临时目录");
        let path = temp.path().join("test.zip");
        {
            let file = File::create(&path).expect("创建 zip");
            let mut writer = ZipWriter::new(file);
            writer
                .start_file("中文文档.txt", SimpleFileOptions::default())
                .expect("写入条目");
            writer.finish().expect("完成写入");
        }
        let entries = ZipEngine.list(&path).expect("列出条目");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "中文文档.txt");
    }

    #[test]
    fn aes_encrypt_decrypt_roundtrip_and_wrong_password() {
        let temp = tempfile::tempdir().expect("临时目录");
        let src = temp.path().join("secret.txt");
        let zip_path = temp.path().join("encrypted.zip");
        let dest = temp.path().join("out");
        std::fs::write(&src, "机密的中文内容").expect("写入源文件");

        let progress: ProgressCallback = Arc::new(|_, _, _| {});
        let cancel = AtomicBool::new(false);
        ZipEngine
            .bundle_with_password(
                &[BundleSource {
                    path: src.clone(),
                    archive_prefix: None,
                    include: None,
                    exclude: None,
                }],
                &zip_path,
                6,
                Some("s3cr3t"),
                progress.clone(),
                &cancel,
            )
            .expect("AES 加密压缩应成功");

        assert!(is_zip_encrypted(&zip_path), "生成的 ZIP 应标记为加密");

        // 无密码列表 → 仍可列出中央目录元数据供预览，条目标记为加密（解压才需要密码）
        let entries = ZipEngine.list(&zip_path).expect("无密码应能列出加密条目元数据");
        assert_eq!(entries.len(), 1);
        assert!(entries[0].encrypted, "加密条目应标记 encrypted");

        // 错误密码列表 → 明确提示密码错误（AES 在构造解密读取器时即校验）
        let err = ZipEngine
            .list_with_password(&zip_path, "wrong")
            .expect_err("错误密码应失败");
        assert!(
            matches!(err, EngineError::InvalidPassword | EngineError::ArchiveCorrupt(_)),
            "应返回密码错误: {err:?}"
        );

        // 正确密码列表 → 条目可见
        let entries = ZipEngine
            .list_with_password(&zip_path, "s3cr3t")
            .expect("正确密码应能列出条目");
        assert_eq!(entries.len(), 1);

        // 无密码解压 → 明确要求输入密码
        let err = ZipEngine
            .decompress(&zip_path, &dest, OverwritePolicy::Overwrite, progress.clone(), &cancel)
            .expect_err("无密码应失败");
        assert!(matches!(err, EngineError::PasswordRequired), "应返回需密码错误: {err:?}");

        // 错误密码解压 → 明确提示密码错误
        let err = ZipEngine
            .decompress_with_password(
                &zip_path,
                &dest,
                OverwritePolicy::Overwrite,
                Some("wrong"),
                progress.clone(),
                &cancel,
            )
            .expect_err("错误密码应失败");
        assert!(matches!(err, EngineError::InvalidPassword | EngineError::ArchiveCorrupt(_)), "应返回密码错误: {err:?}");

        // 正确密码解压 → 内容完整
        ZipEngine
            .decompress_with_password(
                &zip_path,
                &dest,
                OverwritePolicy::Overwrite,
                Some("s3cr3t"),
                progress.clone(),
                &cancel,
            )
            .expect("正确密码应解压成功");
        assert_eq!(
            std::fs::read_to_string(dest.join("secret.txt")).expect("读取解压结果"),
            "机密的中文内容"
        );

        // 带密码的完整性测试
        ZipEngine
            .test_with_password(&zip_path, Some("s3cr3t"), progress, &cancel)
            .expect("带密码测试应通过");
    }
}
