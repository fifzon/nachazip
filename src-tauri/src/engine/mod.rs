//! 归档格式、统一引擎 trait 与共享工具。
//!
//! 设计方案第 4/5 节：UI 与服务层只依赖 `ArchiveEngine` trait，
//! 具体格式由 `EngineFactory` 插件化；RAR/7Z 只读，写入时返回错误。

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use zip::result::ZipError;

use crate::config::bundle::BundleSource;

pub mod iso_engine;
pub mod rar_engine;
pub mod sevenz_engine;
pub mod split;
pub mod tar_bz2_engine;
pub mod tar_engine;
pub mod tar_gz_engine;
pub mod tar_xz_engine;
pub mod zip_engine;
pub mod zip_repair;

pub use zip_repair::{repair_zip, RepairReport};

/// 进度回调：当前归档内路径、已处理字节、总字节。
pub type ProgressCallback = Arc<dyn Fn(&str, u64, u64) + Send + Sync>;

/// 支持的归档格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ArchiveFormat {
    #[default]
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    Sevenz,
    Rar,
    Iso,
}

impl ArchiveFormat {
    /// 解析格式别名（CLI/YML 常用写法）。
    pub fn parse_str(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "zip" => Some(Self::Zip),
            "tar" => Some(Self::Tar),
            "tar.gz" | "tgz" => Some(Self::TarGz),
            "tar.bz2" | "tbz2" | "tbz" => Some(Self::TarBz2),
            "tar.xz" | "txz" => Some(Self::TarXz),
            "7z" | "7zip" => Some(Self::Sevenz),
            "rar" => Some(Self::Rar),
            "iso" => Some(Self::Iso),
            _ => None,
        }
    }

    /// 根据文件扩展名推断格式（不区分大小写）。
    pub fn from_extension(path: &Path) -> Option<Self> {
        let name = path.to_string_lossy().to_lowercase();
        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            return Some(Self::TarGz);
        }
        if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") || name.ends_with(".tbz") {
            return Some(Self::TarBz2);
        }
        if name.ends_with(".tar.xz") || name.ends_with(".txz") {
            return Some(Self::TarXz);
        }
        match Path::new(path).extension().map(|ext| ext.to_string_lossy().to_lowercase()) {
            Some(ext) => match ext.as_str() {
                "zip" => Some(Self::Zip),
                "tar" => Some(Self::Tar),
                "7z" => Some(Self::Sevenz),
                "rar" => Some(Self::Rar),
            "iso" => Some(Self::Iso),
                _ => None,
            },
            None => None,
        }
    }

    /// 根据文件魔数推断格式（TAR 无固定魔数，依赖扩展名）。
    pub fn from_magic(bytes: &[u8]) -> Option<Self> {
        if bytes.len() >= 4
            && ((bytes[0] == b'P' && bytes[1] == b'K' && bytes[2] == b'\x03' && bytes[3] == b'\x04')
                || (bytes[0] == b'P' && bytes[1] == b'K' && bytes[2] == b'\x05' && bytes[3] == b'\x06')
                || (bytes[0] == b'P' && bytes[1] == b'K' && bytes[2] == b'\x07' && bytes[3] == b'\x08'))
        {
            return Some(Self::Zip);
        }
        if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
            return Some(Self::TarGz);
        }
        if bytes.len() >= 3 && bytes[0] == b'B' && bytes[1] == b'Z' && bytes[2] == b'h' {
            return Some(Self::TarBz2);
        }
        if bytes.len() >= 6
            && bytes[0] == 0xfd
            && bytes[1] == b'z'
            && bytes[2] == b'X'
            && bytes[3] == b'Z'
            && bytes[4] == 0x00
        {
            return Some(Self::TarXz);
        }
        if bytes.len() >= 6
            && bytes[0] == 0x37
            && bytes[1] == 0x7a
            && bytes[2] == 0xbc
            && bytes[3] == 0xaf
            && bytes[4] == 0x27
            && bytes[5] == 0x1c
        {
            return Some(Self::Sevenz);
        }
        if bytes.len() >= 7
            && bytes[0] == b'R'
            && bytes[1] == b'a'
            && bytes[2] == b'r'
            && bytes[3] == b'!'
            && bytes[4] == 0x1a
            && bytes[5] == 0x07
            && bytes[6] == 0x00
        {
            return Some(Self::Rar);
        }
        if bytes.len() >= 7
            && bytes[0] == b'R'
            && bytes[1] == b'a'
            && bytes[2] == b'r'
            && bytes[3] == b'!'
        {
            return Some(Self::Rar);
        }
        None
    }

    /// 是否支持写入（RAR 只读）。
    pub fn supports_write(self) -> bool {
        matches!(
            self,
            Self::Zip | Self::Tar | Self::TarGz | Self::TarBz2 | Self::TarXz | Self::Sevenz
        )
    }

    /// 是否支持读取（本实现所有格式都可读）。
    /// design.md §5.2 引擎接口面；当前 UI/CLI 直接按格式分派，保留此查询方法。
    #[allow(dead_code)]
    pub fn supports_read(self) -> bool {
        let _ = self;
        true
    }

    /// 标准扩展名。
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarBz2 => "tar.bz2",
            Self::TarXz => "tar.xz",
            Self::Sevenz => "7z",
            Self::Rar => "rar",
            Self::Iso => "iso",
        }
    }

    /// 显示用名称。
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarBz2 => "TAR.BZ2",
            Self::TarXz => "TAR.XZ",
            Self::Sevenz => "7Z",
            Self::Rar => "RAR",
            Self::Iso => "ISO",
        }
    }

    /// 默认压缩等级（0-9）。
    pub fn default_level(self) -> u32 {
        match self {
            Self::Zip | Self::TarGz | Self::TarBz2 | Self::TarXz | Self::Sevenz => 6,
            Self::Tar => 0,
            Self::Rar | Self::Iso => 0,
        }
    }
}

/// 解压时遇到同名文件的覆盖策略（design.md §8.2 步骤 7）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverwritePolicy {
    /// 直接覆盖同名文件（默认，与既有行为一致）。
    #[default]
    Overwrite,
    /// 跳过已存在的同名文件。
    Skip,
    /// 同名文件自动重命名为 `name (1).ext`、`name (2).ext` … 后再写入。
    Rename,
}

/// 归档条目元数据。
#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    /// 归档内路径（使用 `/` 分隔）。
    pub name: String,
    pub size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
    pub modified: Option<DateTime<Utc>>,
    /// 条目内容是否加密（仅列元数据时可以是 true，解压仍需密码）。
    pub encrypted: bool,
}

impl ArchiveEntry {
    /// 压缩率（压缩后/原大小），目录或无压缩大小时返回 None。
    pub fn ratio(&self) -> Option<f64> {
        if self.is_dir || self.compressed_size == 0 || self.size == 0 {
            None
        } else {
            Some(self.compressed_size as f64 / self.size as f64)
        }
    }
}

/// 统一引擎错误。
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("不支持的格式")]
    UnsupportedFormat,
    #[error("该格式不支持写入: {0:?}")]
    WriteNotSupported(ArchiveFormat),
    #[error("存档损坏: {0}")]
    ArchiveCorrupt(String),
    #[error("该压缩包已加密，请输入解压密码")]
    PasswordRequired,
    #[error("解压密码错误，或归档数据已损坏")]
    InvalidPassword,
    #[error("IO 错误: {0}")]
    Io(#[from] io::Error),
    #[error("路径错误: {0}")]
    Path(String),
    #[error("任务已取消")]
    Canceled,
    #[error("{0}")]
    Other(String),
}

impl From<String> for EngineError {
    fn from(value: String) -> Self {
        EngineError::Other(value)
    }
}

impl From<&str> for EngineError {
    fn from(value: &str) -> Self {
        EngineError::Other(value.to_string())
    }
}

impl From<ZipError> for EngineError {
    fn from(value: ZipError) -> Self {
        EngineError::ArchiveCorrupt(value.to_string())
    }
}

/// 待写入条目：本地路径 + 归档内名称 + 是否目录。
#[derive(Debug, Clone)]
pub struct PlannedEntry {
    pub source: PathBuf,
    /// 归档内名称；目录以 `/` 结尾。
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// 预计压缩后大小；当前写入引擎不回填，字段保留供统计展示（design.md §5.2）。
    #[allow(dead_code)]
    pub compressed_size: u64,
}

impl PlannedEntry {
    pub fn total_size(entries: &[PlannedEntry]) -> u64 {
        entries.iter().filter(|entry| !entry.is_dir).map(|entry| entry.size).sum()
    }
}

/// 统一归档引擎 trait。
///
/// 只读引擎（RAR）的 `compress`/`bundle` 返回 `WriteNotSupported`。
pub trait ArchiveEngine: Send + Sync {
    /// 列出归档内所有条目。
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError>;

    /// 带密码列出归档条目：加密归档需正确密码，普通归档忽略密码。
    ///
    /// 默认实现忽略密码直接走 [`ArchiveEngine::list`](Self::list)；
    /// 密码错误的判定由各引擎实现，返回 `InvalidPassword`。
    fn list_with_password(
        &self,
        archive: &Path,
        _password: &str,
    ) -> Result<Vec<ArchiveEntry>, EngineError> {
        self.list(archive)
    }

    /// 压缩单个文件/目录（目录名作为归档根）。
    /// design.md §5.2 trait 接口面；当前服务层统一走 `bundle`，保留此方法供单文件压缩扩展。
    #[allow(dead_code)]
    fn compress(
        &self,
        source: &Path,
        output: &Path,
        level: u32,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError>;

    /// 多源集中打包。
    fn bundle(
        &self,
        sources: &[BundleSource],
        output: &Path,
        level: u32,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError>;

    /// 带密码的多源打包；ZIP 引擎使用 AES-256，7Z 引擎使用 AES-256，其他格式忽略。
    fn bundle_with_password(
        &self,
        sources: &[BundleSource],
        output: &Path,
        level: u32,
        password: Option<&str>,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let _ = password;
        self.bundle(sources, output, level, progress, cancel)
    }

    /// 解压到目标目录。`policy` 决定遇到同名文件时的行为。
    fn decompress(
        &self,
        archive: &Path,
        dest: &Path,
        policy: OverwritePolicy,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError>;

    /// 带密码解压；ZIP 引擎解密 AES/ZipCrypto 条目，7Z 引擎解密 AES-256 条目，其他格式忽略密码。
    fn decompress_with_password(
        &self,
        archive: &Path,
        dest: &Path,
        policy: OverwritePolicy,
        password: Option<&str>,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let _ = password;
        self.decompress(archive, dest, policy, progress, cancel)
    }

    /// 完整性测试（默认解压到临时目录并清理）。
    fn test(
        &self,
        archive: &Path,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let dest = std::env::temp_dir().join(format!("sayhi_zip_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        fs::create_dir_all(&dest)?;
        let result = self.decompress(archive, &dest, OverwritePolicy::Overwrite, progress, cancel);
        let _ = fs::remove_dir_all(&dest);
        result
    }

    /// 带密码的完整性测试（ZIP 加密归档校验）。
    fn test_with_password(
        &self,
        archive: &Path,
        password: Option<&str>,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let _ = password;
        self.test(archive, progress, cancel)
    }
}

pub struct EngineFactory;

impl EngineFactory {
    /// 创建指定格式的引擎（可读；写支持由 `supports_write` 控制）。
    pub fn create(format: ArchiveFormat) -> Result<Box<dyn ArchiveEngine>, EngineError> {
        Ok(match format {
            ArchiveFormat::Zip => Box::new(zip_engine::ZipEngine),
            ArchiveFormat::Tar => Box::new(tar_engine::TarEngine),
            ArchiveFormat::TarGz => Box::new(tar_gz_engine::TarGzEngine),
            ArchiveFormat::TarBz2 => Box::new(tar_bz2_engine::TarBz2Engine),
            ArchiveFormat::TarXz => Box::new(tar_xz_engine::TarXzEngine),
            ArchiveFormat::Sevenz => Box::new(sevenz_engine::SevenzEngine),
            ArchiveFormat::Rar => Box::new(rar_engine::RarEngine),
            ArchiveFormat::Iso => Box::new(iso_engine::IsoEngine),
        })
    }

    /// 根据输出路径创建可写引擎；只读格式会报错。
    pub fn create_write(
        output: &Path,
        format: Option<ArchiveFormat>,
    ) -> Result<Box<dyn ArchiveEngine>, EngineError> {
        let fmt = format
            .or_else(|| ArchiveFormat::from_extension(output))
            .unwrap_or(ArchiveFormat::Zip);
        if !fmt.supports_write() {
            return Err(EngineError::WriteNotSupported(fmt));
        }
        Self::create(fmt)
    }

    /// 根据扩展名/魔数创建可读引擎。
    pub fn auto_detect_read(archive: &Path) -> Result<Box<dyn ArchiveEngine>, EngineError> {
        let fmt = match ArchiveFormat::from_extension(archive) {
            Some(fmt) => fmt,
            None => match crate::format::detector::detect_magic(archive)? {
                Some(fmt) => fmt,
                None => return Err(EngineError::UnsupportedFormat),
            },
        };
        Self::create(fmt)
    }
}

// ---------------------------------------------------------------------------
// 源文件扫描与路径过滤
// ---------------------------------------------------------------------------

/// 解析多个源，生成归档条目计划。
///
/// `archive_prefix` 语义：
/// - `None`：目录源包含自身目录名；文件源使用文件名。
/// - `Some("")`：目录源内容直接放在归档根；文件源使用文件名。
/// - `Some(prefix)`：目录源内容放在 `prefix` 下（不重复目录名）；文件源放在 `prefix/文件名`。
pub fn plan_sources(sources: &[BundleSource]) -> Result<Vec<PlannedEntry>, EngineError> {
    let mut entries = Vec::new();
    for source in sources {
        let meta = fs::metadata(&source.path).map_err(|error| {
            EngineError::Other(format!("无法访问路径 {}: {error}", source.path.display()))
        })?;
        let prefix = source.archive_prefix.as_deref();
        if meta.is_dir() {
            let base = match prefix {
                None => source
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default(),
                Some(prefix) => prefix.trim_end_matches('/').to_string(),
            };
            collect_dir(&source.path, &base, source, &mut entries)?;
        } else if meta.is_file() {
            let name = match prefix {
                None | Some("") => source
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .ok_or_else(|| EngineError::Path(format!("无文件名: {}", source.path.display())))?,
                Some(prefix) => format!(
                    "{}/{}",
                    prefix.trim_end_matches('/'),
                    source
                        .path
                        .file_name()
                        .ok_or_else(|| EngineError::Path(format!("无文件名: {}", source.path.display())))?
                        .to_string_lossy()
                ),
            };
            entries.push(PlannedEntry {
                source: source.path.clone(),
                name,
                is_dir: false,
                size: meta.len(),
                compressed_size: 0,
            });
        } else {
            return Err(EngineError::Other(format!(
                "不是文件或文件夹: {}",
                source.path.display()
            )));
        }
    }

    // 路径冲突检测（设计方案 8.1 步骤 6）。
    let mut seen = HashSet::new();
    for entry in &entries {
        if !seen.insert(entry.name.clone()) {
            return Err(EngineError::Other(format!("归档路径冲突: {}", entry.name)));
        }
    }
    Ok(entries)
}

fn collect_dir(
    root: &Path,
    base: &str,
    source: &BundleSource,
    out: &mut Vec<PlannedEntry>,
) -> Result<(), EngineError> {
    let mut stack: Vec<(PathBuf, String)> = vec![(
        root.to_path_buf(),
        base.trim_end_matches('/').to_string(),
    )];
    while let Some((dir, arc_dir)) = stack.pop() {
        let read_dir = fs::read_dir(&dir)
            .map_err(|error| EngineError::Other(format!("无法读取目录 {}: {error}", dir.display())))?;
        for item in read_dir {
            let item = item.map_err(EngineError::Io)?;
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            let arc = if arc_dir.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", arc_dir, name)
            };
            let meta = item.metadata().map_err(EngineError::Io)?;
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let is_dir = meta.is_dir();
            if is_dir {
                if excluded(&rel, source.exclude.as_deref()) {
                    continue;
                }
                out.push(PlannedEntry {
                    source: path.clone(),
                    name: format!("{}/", arc),
                    is_dir: true,
                    size: 0,
                    compressed_size: 0,
                });
                stack.push((path, arc));
            } else if meta.is_file() {
                if !included(&rel, source.include.as_deref())
                    || excluded(&rel, source.exclude.as_deref())
                {
                    continue;
                }
                out.push(PlannedEntry {
                    source: path.clone(),
                    name: arc,
                    is_dir: false,
                    size: meta.len(),
                    compressed_size: 0,
                });
            }
            // 符号链接：不跟随也不写入，避免循环与越权。
        }
    }
    Ok(())
}

fn included(rel: &str, patterns: Option<&[String]>) -> bool {
    let Some(patterns) = patterns else {
        return true;
    };
    patterns.iter().any(|pattern| pattern_matches(pattern, rel))
}

fn excluded(rel: &str, patterns: Option<&[String]>) -> bool {
    let Some(patterns) = patterns else {
        return false;
    };
    patterns.iter().any(|pattern| pattern_matches(pattern, rel))
}

/// 简单通配符匹配（`*` 任意字符、`?` 单字符），并允许目录前缀匹配。
fn pattern_matches(pattern: &str, rel: &str) -> bool {
    let pattern = pattern.replace('\\', "/");
    let rel = rel.replace('\\', "/");
    if wildcard_match(&pattern, &rel) {
        return true;
    }
    let prefix = pattern.trim_end_matches('/');
    rel == prefix || rel.starts_with(&format!("{}/", prefix))
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    fn go(
        pattern: &[char],
        text: &[char],
        i: usize,
        j: usize,
        memo: &mut Vec<Vec<Option<bool>>>,
    ) -> bool {
        if let Some(value) = memo[i][j] {
            return value;
        }
        let result = if i == pattern.len() {
            j == text.len()
        } else {
            match pattern[i] {
                '*' => {
                    go(pattern, text, i + 1, j, memo)
                        || (j < text.len() && go(pattern, text, i, j + 1, memo))
                }
                '?' => j < text.len() && go(pattern, text, i + 1, j + 1, memo),
                char => j < text.len() && char == text[j] && go(pattern, text, i + 1, j + 1, memo),
            }
        };
        memo[i][j] = Some(result);
        result
    }
    let mut memo = vec![vec![None; text.len() + 1]; pattern.len() + 1];
    go(&pattern, &text, 0, 0, &mut memo)
}

// ---------------------------------------------------------------------------
// 进度与取消工具
// ---------------------------------------------------------------------------

pub fn check_cancel(cancel: &AtomicBool) -> Result<(), EngineError> {
    if cancel.load(Ordering::Relaxed) {
        Err(EngineError::Canceled)
    } else {
        Ok(())
    }
}

/// 安全地将归档内名称拼到目标目录（防止 Zip Slip / 路径穿越）。
pub fn safe_join(dest: &Path, name: &str) -> Option<PathBuf> {
    let normalized = name.replace('\\', "/");
    let mut relative = PathBuf::new();
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if relative.as_os_str().is_empty() {
        None
    } else {
        Some(dest.join(relative))
    }
}

/// 按覆盖策略解析归档条目最终要写入的路径。
///
/// - `Overwrite`：返回 `safe_join` 的结果（可能已存在，由写入方覆盖）。
/// - `Skip`：目标已存在时返回 `None`，调用方跳过该条目。
/// - `Rename`：目标已存在时追加 ` (1)` / ` (2)` … 直到不占用；
///   同名条目在一个归档内的重命名去重由 `used` 集合负责。
///
/// `used` 记录本次解压已写入的绝对路径，确保归档内重复条目也不会互相覆盖。
pub fn resolve_extract_path(
    dest: &Path,
    name: &str,
    policy: OverwritePolicy,
    used: &mut HashSet<PathBuf>,
) -> Option<PathBuf> {
    let base = safe_join(dest, name)?;
    let candidate = match policy {
        OverwritePolicy::Overwrite => base,
        OverwritePolicy::Skip => {
            if base.exists() || used.contains(&base) {
                return None;
            }
            base
        }
        OverwritePolicy::Rename => unique_extract_path(&base, used),
    };
    // 归档内重复条目：Overwrite 之外都避免二次写入同一路径。
    if policy != OverwritePolicy::Overwrite {
        if used.contains(&candidate) {
            return None;
        }
        used.insert(candidate.clone());
    }
    Some(candidate)
}

/// 为已占用的目标路径生成 `name (1).ext` 形式的唯一路径。
fn unique_extract_path(base: &Path, used: &HashSet<PathBuf>) -> PathBuf {
    if !base.exists() && !used.contains(base) {
        return base.to_path_buf();
    }
    let parent = base.parent().unwrap_or_else(|| Path::new(""));
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let ext = base
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_default();
    for index in 1..u32::MAX {
        let filename = if ext.is_empty() {
            format!("{stem} ({index})")
        } else {
            format!("{stem} ({index}).{ext}")
        };
        let candidate = parent.join(filename);
        if !candidate.exists() && !used.contains(&candidate) {
            return candidate;
        }
    }
    // 极端兜底：正常场景不可达。
    base.to_path_buf()
}

/// 打开归档文件并读取前 512 字节用于魔数识别。
pub fn read_magic(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut buffer = Vec::with_capacity(512);
    let _ = file.take(512).read_to_end(&mut buffer)?;
    Ok(buffer)
}

/// 格式化字节数（用于 UI/CLI）。
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sayhi_zip_policy_{}_{}_{}",
            tag,
            std::process::id(),
            timestamp_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn timestamp_nanos() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    #[test]
    fn overwrite_policy_returns_existing_path() {
        let root = temp_dir("overwrite");
        fs::write(root.join("a.txt"), b"old").unwrap();
        let mut used = HashSet::new();
        let path = resolve_extract_path(&root, "a.txt", OverwritePolicy::Overwrite, &mut used)
            .expect("覆盖策略应返回目标路径");
        assert_eq!(path, root.join("a.txt"));
        // Overwrite 不维护 used 去重集合。
        assert!(used.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn skip_policy_ignores_existing_and_tracks_used() {
        let root = temp_dir("skip");
        fs::write(root.join("a.txt"), b"old").unwrap();
        let mut used = HashSet::new();
        // 已存在 → 跳过
        assert_eq!(
            resolve_extract_path(&root, "a.txt", OverwritePolicy::Skip, &mut used),
            None
        );
        // 不存在 → 写入并记入 used
        let path = resolve_extract_path(&root, "b.txt", OverwritePolicy::Skip, &mut used)
            .expect("新文件应写入");
        assert_eq!(path, root.join("b.txt"));
        // 归档内重复条目 → 第二次跳过
        assert_eq!(
            resolve_extract_path(&root, "b.txt", OverwritePolicy::Skip, &mut used),
            None
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rename_policy_generates_numbered_unique_paths() {
        let root = temp_dir("rename");
        fs::write(root.join("a.txt"), b"old").unwrap();
        let mut used = HashSet::new();
        let p1 = resolve_extract_path(&root, "a.txt", OverwritePolicy::Rename, &mut used).unwrap();
        assert_eq!(p1, root.join("a (1).txt"));
        let p2 = resolve_extract_path(&root, "a.txt", OverwritePolicy::Rename, &mut used).unwrap();
        assert_eq!(p2, root.join("a (2).txt"));
        // 无扩展名文件也能正确重命名，且保留子目录。
        let p3 = resolve_extract_path(&root, "sub/README", OverwritePolicy::Rename, &mut used).unwrap();
        assert_eq!(p3, root.join("sub/README"));
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(&p3, b"x").unwrap();
        let p4 = resolve_extract_path(&root, "sub/README", OverwritePolicy::Rename, &mut used).unwrap();
        assert_eq!(p4, root.join("sub/README (1)"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resolve_extract_path_rejects_traversal() {
        let root = temp_dir("traversal");
        let mut used = HashSet::new();
        for policy in [
            OverwritePolicy::Overwrite,
            OverwritePolicy::Skip,
            OverwritePolicy::Rename,
        ] {
            assert_eq!(
                resolve_extract_path(&root, "../escape.txt", policy, &mut used),
                None,
                "所有策略都必须拒绝路径穿越"
            );
        }
        fs::remove_dir_all(root).unwrap();
    }
}