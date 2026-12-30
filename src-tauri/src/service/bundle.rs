//! 多目录集中打包服务（YML 配置 / CLI 参数；设计方案 8.1）。

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::config::bundle::{BundleConfig, BundleSource};
use crate::engine::{ArchiveFormat, EngineError, EngineFactory, ProgressCallback};

/// 读取 YML 配置并执行打包。
pub fn bundle_from_config(
    config_path: &Path,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    let config = BundleConfig::from_file(config_path)?;
    config.validate()?;
    let format = config.resolved_format();
    let level = config.resolved_level(format);
    let engine = EngineFactory::create_write(&config.output, Some(format))?;
    engine.bundle(&config.sources, &config.output, level, progress, cancel)
}

/// 用 CLI 参数构造源列表并打包。
pub fn bundle_sources(
    sources: &[BundleSource],
    output: &Path,
    format: Option<ArchiveFormat>,
    level: Option<u32>,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    let format = format
        .or_else(|| ArchiveFormat::from_extension(output))
        .unwrap_or(ArchiveFormat::Zip);
    if !format.supports_write() {
        return Err(EngineError::WriteNotSupported(format));
    }
    let level = level.unwrap_or(format.default_level());
    let engine = EngineFactory::create_write(output, Some(format))?;
    engine.bundle(sources, output, level, progress, cancel)
}