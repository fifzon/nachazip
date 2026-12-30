//! 7Z 引擎（读写，基于纯 Rust 的 zesven）。
//!
//! 解压用 `ExtractDestination` 承接选中过滤 / 覆盖策略 / 进度 / 取消；
//! 压缩用 `Writer` + `WriteOptions`，复用 `plan_sources()` 生成条目。
//! 上层 `ArchiveEngine` trait、service、UI、CLI 契约不变。

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use zesven::codec::CodecMethod;
use zesven::read::{Entry, ExtractDestination, TestOptions};
use zesven::{Archive, ArchivePath, Error as ZesvenError, Password, WriteOptions, Writer};

use crate::engine::{
    check_cancel, plan_sources, resolve_extract_path, safe_join, ArchiveEngine, ArchiveEntry,
    BundleSource, EngineError, OverwritePolicy, PlannedEntry, ProgressCallback,
};

pub struct SevenzEngine;

impl ArchiveEngine for SevenzEngine {
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError> {
        let archive = Archive::open_path(archive).map_err(map_err)?;
        Ok(archive
            .entries()
            .iter()
            .map(|entry| ArchiveEntry {
                name: entry.path.as_str().to_string(),
                size: entry.size,
                // 7z 的 Entry 无单条目 packed size；整包值见 ArchiveInfo::packed_size。
                compressed_size: 0,
                is_dir: entry.is_directory,
                modified: entry.modified().map(chrono::DateTime::from),
                encrypted: entry.is_encrypted,
            })
            .collect())
    }

    fn list_with_password(
        &self,
        archive: &Path,
        password: &str,
    ) -> Result<Vec<ArchiveEntry>, EngineError> {
        // 文件名加密（header encrypted）的 7z 必须带正确密码才能打开；
        // 未加密归档忽略密码。密码错误 / 缺密码由 map_err 映射为
        // InvalidPassword / PasswordRequired。
        let archive = Archive::open_path_with_password(archive, Password::new(password))
            .map_err(map_err)?;
        Ok(archive
            .entries()
            .iter()
            .map(|entry| ArchiveEntry {
                name: entry.path.as_str().to_string(),
                size: entry.size,
                // 7z 的 Entry 无单条目 packed size；整包值见 ArchiveInfo::packed_size。
                compressed_size: 0,
                is_dir: entry.is_directory,
                modified: entry.modified().map(chrono::DateTime::from),
                encrypted: entry.is_encrypted,
            })
            .collect())
    }

    fn compress(
        &self,
        source: &Path,
        output: &Path,
        level: u32,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        // 单文件压缩包装成 BundleSource，与 ZipEngine 完全同构。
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
        write_7z(&entries, output, level, password, &progress, cancel)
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
        extract_7z_selected(archive, dest, policy, password, &|_| true, &progress, cancel)
    }

    /// 不落盘的完整性测试：只校验 CRC，避免默认实现的「解压到临时目录再删」。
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
        check_cancel(cancel)?;
        let opened = match password.map(str::trim).filter(|p| !p.is_empty()) {
            Some(password) => Archive::open_path_with_password(archive, Password::new(password)),
            None => Archive::open_path(archive),
        }
        .map_err(map_err)?;
        let mut archive = opened;
        let result = archive.test((), &TestOptions::default()).map_err(map_err)?;
        if !result.is_ok() {
            return Err(map_failures(&result.failures));
        }
        let tested = result.entries_tested as u64;
        progress("完成", tested, tested);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 错误映射
// ---------------------------------------------------------------------------

/// 按条目聚合的解压/测试失败：AES 密码错误只在逐条解密阶段暴露，zesven
/// 不会抛 `WrongPassword` 变体，需从聚合消息识别并映射为 InvalidPassword。
fn map_failures(failures: &[(String, String)]) -> EngineError {
    if failures.iter().any(|(_, error)| error.contains("Wrong password")) {
        return EngineError::InvalidPassword;
    }
    EngineError::ArchiveCorrupt(
        failures
            .iter()
            .map(|(name, error)| format!("{name}: {error}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

/// 无需密码探测 7z 是否含加密条目/加密头；头部加密无法打开时按加密处理。
pub(crate) fn is_sevenz_encrypted(archive: &Path) -> bool {
    match Archive::open_path(archive) {
        Ok(opened) => {
            let info = opened.info();
            info.has_encrypted_entries || info.has_encrypted_header
        }
        Err(error) => matches!(error, ZesvenError::PasswordRequired),
    }
}

pub(crate) fn map_err(error: ZesvenError) -> EngineError {
    match error {
        ZesvenError::Io(error) => EngineError::Io(error),
        ZesvenError::Cancelled => EngineError::Canceled,
        damaged @ (ZesvenError::InvalidFormat(_)
        | ZesvenError::CorruptHeader { .. }
        | ZesvenError::CrcMismatch { .. }
        | ZesvenError::VolumeCorrupted { .. }
        | ZesvenError::IncompleteArchive { .. }) => EngineError::ArchiveCorrupt(damaged.to_string()),
        unsafe_path @ (ZesvenError::PathTraversal { .. }
        | ZesvenError::SymlinkRejected { .. }
        | ZesvenError::SymlinkTargetEscape { .. }
        | ZesvenError::InvalidArchivePath(_)) => EngineError::Path(unsafe_path.to_string()),
        // 密码错误 / 需要密码：映射为专用变体，前端据此弹出密码输入框。
        ZesvenError::WrongPassword { .. } => EngineError::InvalidPassword,
        ZesvenError::PasswordRequired => EngineError::PasswordRequired,
        unsupported @ (ZesvenError::UnsupportedMethod { .. }
        | ZesvenError::UnsupportedFeature { .. }) => {
            EngineError::Other(format!("不支持的压缩方法/特性: {unsupported}"))
        }
        other => EngineError::Other(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// 压缩
// ---------------------------------------------------------------------------

fn ensure_parent(output: &Path) -> Result<(), EngineError> {
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

fn write_7z(
    entries: &[PlannedEntry],
    output: &Path,
    level: u32,
    password: Option<&str>,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    ensure_parent(output)?;

    // 原子写入：先写同目录临时文件，finish 成功后再替换目标，避免失败留半成品覆盖用户原包。
    let mut tmp = output.as_os_str().to_os_string();
    tmp.push(".sayhi_tmp");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);

    let mut options = WriteOptions::new()
        .method(CodecMethod::Lzma2)
        .level(level.clamp(0, 9))
        .map_err(map_err)?;
    // 密码非空时启用 AES-256 数据加密（仅加密文件内容，文件名列举仍可见，
    // 与解压侧 open_path_with_password 的校验逻辑一致）。
    if let Some(password) = password.map(str::trim).filter(|p| !p.is_empty()) {
        options = options.password(Password::new(password));
    }

    let write_result = (|| -> Result<(), EngineError> {
        let mut writer = Writer::create_path(&tmp).map_err(map_err)?.options(options);
        let total = PlannedEntry::total_size(entries);
        let mut processed = 0u64;

        for (index, entry) in entries.iter().enumerate() {
            check_cancel(cancel)?;
            if entry.is_dir {
                // PlannedEntry 目录名以 '/' 结尾；ArchivePath 禁止尾部空段，必须去掉。
                let name = entry.name.trim_end_matches('/');
                let path = ArchivePath::new(name).map_err(map_err)?;
                // add_path 内部用 EntryMeta::from_path 保留目录时间元数据。
                writer.add_path(&entry.source, path).map_err(map_err)?;
            } else {
                let path = ArchivePath::new(&entry.name).map_err(map_err)?;
                writer.add_path(&entry.source, path).map_err(map_err)?;
                processed += entry.size;
            }
            if index % 16 == 0 || index + 1 == entries.len() {
                progress(&entry.name, processed, total);
            }
        }
        let result = writer.finish().map_err(map_err)?;
        if result.entries_written == 0 && result.directories_written == 0 && total > 0 {
            return Err(EngineError::Other("7z 写入未产生任何条目".to_string()));
        }
        progress("完成", total, total);
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp);
        return write_result;
    }

    // Windows 上 rename 不能覆盖已存在目标，先移除旧文件。
    if output.exists() {
        fs::remove_file(output)?;
    }
    fs::rename(&tmp, output)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 解压
// ---------------------------------------------------------------------------

/// 自定义解压目标：承接选中过滤、覆盖策略、进度与取消。
///
/// 不持有 `&dyn Fn`（`ExtractDestination` 要求 `Send`），而是在进入解压前把
/// 选中条目名收集进 `HashSet`，这里只做集合查询。
struct SayhiDestination<'a> {
    dest: &'a Path,
    selected: &'a HashSet<String>,
    policy: OverwritePolicy,
    progress: &'a ProgressCallback,
    cancel: &'a AtomicBool,
    used: HashSet<PathBuf>,
    total: u64,
    processed: u64,
}

impl ExtractDestination for SayhiDestination<'_> {
    fn create_writer(&mut self, entry: &Entry) -> zesven::Result<Box<dyn Write + Send>> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ZesvenError::Cancelled);
        }
        let name = entry.path.as_str();
        // 目录由 on_directory 处理，这里只处理文件条目。
        if !self.selected.contains(name) {
            return Ok(Box::new(io::sink()));
        }
        // resolve_extract_path 内部经 safe_join 做路径穿越校验；不安全路径返回 None。
        let Some(target) = resolve_extract_path(self.dest, name, self.policy, &mut self.used)
        else {
            return Ok(Box::new(io::sink()));
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(ZesvenError::Io)?;
        }
        let file = File::create(target).map_err(ZesvenError::Io)?;
        Ok(Box::new(file))
    }

    fn on_directory(&mut self, entry: &Entry) -> zesven::Result<()> {
        let name = entry.path.as_str();
        if !self.selected.contains(name) {
            return Ok(());
        }
        if let Some(dir) = safe_join(self.dest, name) {
            fs::create_dir_all(dir).map_err(ZesvenError::Io)?;
        }
        Ok(())
    }

    fn on_complete(&mut self, entry: &Entry, success: bool) -> zesven::Result<()> {
        let name = entry.path.as_str();
        if !success || !self.selected.contains(name) {
            return Ok(());
        }
        self.processed += entry.size;
        (self.progress)(name, self.processed, self.total);
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ZesvenError::Cancelled);
        }
        Ok(())
    }
}

/// 按选中条目解压 7z 归档：`select` 返回 true 的条目才会被写出。
///
/// `password` 用于加密归档（AES-256 数据加密）；密码错误 / 缺密码经
/// `map_err` 映射为 `InvalidPassword` / `PasswordRequired`。
///
/// 保留该签名供 service 层按选中范围解压调用（service 零改动）。
pub(crate) fn extract_7z_selected(
    archive: &Path,
    dest: &Path,
    policy: OverwritePolicy,
    password: Option<&str>,
    select: &dyn Fn(&str) -> bool,
    progress: &ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    check_cancel(cancel)?;
    let mut opened = match password.map(str::trim).filter(|p| !p.is_empty()) {
        Some(password) => Archive::open_path_with_password(archive, Password::new(password)),
        None => Archive::open_path(archive),
    }
    .map_err(map_err)?;

    // 预先收集选中条目名，避免把 &dyn Fn 塞进要求 Send 的 destination。
    let selected: HashSet<String> = opened
        .entries()
        .iter()
        .filter(|entry| select(entry.path.as_str()))
        .map(|entry| entry.path.as_str().to_string())
        .collect();
    let total: u64 = opened
        .entries()
        .iter()
        .filter(|entry| !entry.is_directory && selected.contains(entry.path.as_str()))
        .map(|entry| entry.size)
        .sum();

    let mut destination = SayhiDestination {
        dest,
        selected: &selected,
        policy,
        progress,
        cancel,
        used: HashSet::new(),
        total,
        processed: 0,
    };

    let result = opened.extract_to_destination(&mut destination).map_err(map_err)?;
    if result.entries_failed > 0 {
        return Err(map_failures(&result.failures));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(EngineError::Canceled);
    }
    progress("完成", total, total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn noop() -> ProgressCallback {
        Arc::new(|_, _, _| {})
    }

    fn make_tree(root: &Path) {
        fs::create_dir_all(root.join("nested/deep")).unwrap();
        fs::create_dir_all(root.join("空目录")).unwrap();
        fs::write(root.join("中文.txt"), "hello 中文 content".as_bytes()).unwrap();
        fs::write(root.join("nested/deep/child.txt"), vec![0x42; 2048]).unwrap();
    }

    fn bundle_dir(source: &Path, output: &Path, level: u32) {
        SevenzEngine
            .bundle(
                &[BundleSource {
                    path: source.to_path_buf(),
                    archive_prefix: None,
                    include: None,
                    exclude: None,
                }],
                output,
                level,
                noop(),
                &AtomicBool::new(false),
            )
            .unwrap();
    }

    #[test]
    fn roundtrip_preserves_chinese_nested_and_empty_dir() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("src");
        make_tree(&source);
        let output = temp.path().join("out.7z");
        bundle_dir(&source, &output, 6);

        let entries = SevenzEngine.list(&output).unwrap();
        let names: HashSet<String> = entries.iter().map(|entry| entry.name.clone()).collect();
        assert!(names.contains("src/中文.txt"), "条目: {names:?}");
        assert!(names.contains("src/nested/deep/child.txt"), "条目: {names:?}");
        assert!(
            names.iter().any(|name| name.trim_end_matches('/') == "src/空目录"),
            "空目录条目: {names:?}"
        );
        assert!(
            entries.iter().any(|entry| entry.is_dir && entry.name.trim_end_matches('/') == "src/空目录"),
            "空目录应标记为目录"
        );

        let dest = temp.path().join("dest");
        SevenzEngine
            .decompress(
                &output,
                &dest,
                OverwritePolicy::Overwrite,
                noop(),
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(
            fs::read(dest.join("src/中文.txt")).unwrap(),
            "hello 中文 content".as_bytes()
        );
        assert_eq!(fs::read(dest.join("src/nested/deep/child.txt")).unwrap(), vec![0x42; 2048]);
        assert!(dest.join("src/空目录").is_dir());
    }

    #[test]
    fn level_is_clamped_without_panic() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("data.bin");
        fs::write(&source, vec![0x11; 1024]).unwrap();
        for level in [0, 6, 9, 12] {
            let output = temp.path().join(format!("out_{level}.7z"));
            SevenzEngine
                .compress(
                    &source,
                    &output,
                    level,
                    noop(),
                    &AtomicBool::new(false),
                )
                .unwrap();
            assert_eq!(SevenzEngine.list(&output).unwrap().len(), 1);
        }
    }

    #[test]
    fn selected_extract_only_writes_selected() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("src");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("a.txt"), b"aaa").unwrap();
        fs::write(source.join("b.txt"), b"bbb").unwrap();
        let output = temp.path().join("out.7z");
        bundle_dir(&source, &output, 6);

        let dest = temp.path().join("dest");
        extract_7z_selected(
            &output,
            &dest,
            OverwritePolicy::Overwrite,
            None,
            &|name| name.ends_with("a.txt"),
            &noop(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(dest.join("src/a.txt")).unwrap(), b"aaa");
        assert!(!dest.join("src/b.txt").exists(), "未选中条目不应写出");
    }

    #[test]
    fn overwrite_policies_are_respected() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("src");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("file.txt"), b"new").unwrap();
        let output = temp.path().join("out.7z");
        bundle_dir(&source, &output, 6);

        let dest = temp.path().join("dest");
        fs::create_dir_all(dest.join("src")).unwrap();
        fs::write(dest.join("src/file.txt"), b"old").unwrap();
        extract_7z_selected(
            &output, &dest, OverwritePolicy::Skip, None, &|_| true, &noop(), &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(dest.join("src/file.txt")).unwrap(), b"old");

        extract_7z_selected(
            &output, &dest, OverwritePolicy::Overwrite, None, &|_| true, &noop(), &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(dest.join("src/file.txt")).unwrap(), b"new");

        extract_7z_selected(
            &output, &dest, OverwritePolicy::Rename, None, &|_| true, &noop(), &AtomicBool::new(false),
        )
        .unwrap();
        assert!(dest.join("src/file (1).txt").exists());
    }

    #[test]
    fn cancel_during_extract_returns_canceled() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("src");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("a.txt"), b"aaa").unwrap();
        let output = temp.path().join("out.7z");
        bundle_dir(&source, &output, 6);

        let cancel = AtomicBool::new(true);
        let result = SevenzEngine.decompress(
            &output,
            &temp.path().join("dest"),
            OverwritePolicy::Overwrite,
            noop(),
            &cancel,
        );
        assert!(matches!(result, Err(EngineError::Canceled)), "实际: {result:?}");
    }

    #[test]
    fn integrity_test_detects_corruption() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("data.bin");
        fs::write(&source, vec![0x33; 4096]).unwrap();
        let output = temp.path().join("out.7z");
        SevenzEngine
            .compress(&source, &output, 6, noop(), &AtomicBool::new(false))
            .unwrap();

        SevenzEngine.test(&output, noop(), &AtomicBool::new(false)).unwrap();

        // 破坏归档尾部，test 应报损坏而非静默通过。
        let bytes = fs::read(&output).unwrap();
        let mut damaged = bytes.clone();
        let tail = damaged.len() - 1;
        damaged[tail] ^= 0xFF;
        fs::write(&output, &damaged).unwrap();
        let result = SevenzEngine.test(&output, noop(), &AtomicBool::new(false));
        assert!(result.is_err(), "损坏归档的完整性测试应失败");
    }

    #[test]
    fn password_roundtrip_encrypts_and_decrypts() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("src");
        make_tree(&source);
        let output = temp.path().join("locked.7z");
        SevenzEngine
            .bundle_with_password(
                &[BundleSource {
                    path: source.to_path_buf(),
                    archive_prefix: None,
                    include: None,
                    exclude: None,
                }],
                &output,
                6,
                Some("secret-密码-123"),
                noop(),
                &AtomicBool::new(false),
            )
            .unwrap();

        // 带正确密码可列出 / 测试 / 解压。
        let entries = SevenzEngine
            .list_with_password(&output, "secret-密码-123")
            .unwrap();
        assert!(!entries.is_empty());
        SevenzEngine
            .test_with_password(&output, Some("secret-密码-123"), noop(), &AtomicBool::new(false))
            .unwrap();

        let dest = temp.path().join("dest");
        SevenzEngine
            .decompress_with_password(
                &output,
                &dest,
                OverwritePolicy::Overwrite,
                Some("secret-密码-123"),
                noop(),
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(
            fs::read(dest.join("src/中文.txt")).unwrap(),
            "hello 中文 content".as_bytes()
        );

        // 错误密码应返回 InvalidPassword 而非静默成功。
        let dest2 = temp.path().join("dest2");
        let result = SevenzEngine.decompress_with_password(
            &output,
            &dest2,
            OverwritePolicy::Overwrite,
            Some("wrong-password"),
            noop(),
            &AtomicBool::new(false),
        );
        assert!(
            matches!(result, Err(EngineError::InvalidPassword)),
            "错误密码应返回 InvalidPassword，实际: {result:?}"
        );
    }
}
