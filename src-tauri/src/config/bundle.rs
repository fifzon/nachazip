//! YML 多目录集中打包配置（设计方案 6）。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::{ArchiveFormat, EngineError};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleConfig {
    /// 输出归档文件路径。
    pub output: PathBuf,
    /// 输出格式；省略时根据输出扩展名推断。
    #[serde(default, deserialize_with = "de_opt_format")]
    pub format: Option<ArchiveFormat>,
    /// 压缩等级 0-9。
    #[serde(default)]
    pub compression_level: Option<u32>,
    /// 源目录/文件列表。
    pub sources: Vec<BundleSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleSource {
    pub path: PathBuf,
    /// 归档内前缀；空字符串表示目录内容直接放在根。
    #[serde(default)]
    pub archive_prefix: Option<String>,
    /// glob 包含模式（仅用于文件筛选）。
    #[serde(default)]
    pub include: Option<Vec<String>>,
    /// glob 排除模式（优先级更高）。
    #[serde(default)]
    pub exclude: Option<Vec<String>>,
}

fn de_opt_format<'de, D>(deserializer: D) -> Result<Option<ArchiveFormat>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    Ok(value.and_then(|value| ArchiveFormat::parse_str(&value)))
}

impl BundleConfig {
    pub fn from_file(path: &Path) -> Result<Self, EngineError> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| EngineError::Other(format!("读取配置文件 {}: {error}", path.display())))?;
        serde_yaml::from_str(&text)
            .map_err(|error| EngineError::Other(format!("配置文件格式错误: {error}")))
    }

    /// 实际使用的输出格式（未指定时按输出扩展名推断，默认 ZIP）。
    pub fn resolved_format(&self) -> ArchiveFormat {
        self.format
            .or_else(|| ArchiveFormat::from_extension(&self.output))
            .unwrap_or(ArchiveFormat::Zip)
    }

    pub fn resolved_level(&self, format: ArchiveFormat) -> u32 {
        self.compression_level.unwrap_or_else(|| format.default_level())
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.sources.is_empty() {
            return Err(EngineError::Other("配置中没有 sources".to_string()));
        }
        let format = self.resolved_format();
        if !format.supports_write() {
            return Err(EngineError::WriteNotSupported(format));
        }
        if let Some(level) = self.compression_level {
            if level > 9 {
                return Err(EngineError::Other(
                    "compression_level 必须在 0-9 之间".to_string(),
                ));
            }
        }
        for source in &self.sources {
            if !source.path.exists() {
                return Err(EngineError::Other(format!(
                    "源路径不存在: {}",
                    source.path.display()
                )));
            }
        }
        Ok(())
    }
}