//! 压缩服务：编排引擎调用（设计方案 5/8.3）。
//!
//! 支持分卷压缩：当 `split_size_mb` 为 `Some` 时，先按既有引擎压缩到
//! 临时单一文件，再调用 `engine::split` 切分为 `{output}.001`、`.002`… 分卷。

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::config::bundle::BundleSource;
use crate::engine::{
    split, ArchiveFormat, EngineError, EngineFactory, ProgressCallback,
};

/// 压缩/多源打包。`format` 为 None 时按输出扩展名推断（默认 ZIP）。
///
/// `split_size_mb`：分卷大小（MB，允许小数）。`None` = 单文件输出；
/// `Some(size)` = 先压到临时文件，再切分为 `{output}.001`、`.002`…。
/// `password`：ZIP（AES-256）与 7Z（AES-256）生效，其他格式忽略。
pub fn compress(
    sources: &[BundleSource],
    output: &Path,
    format: Option<ArchiveFormat>,
    level: u32,
    split_size_mb: Option<f64>,
    password: Option<&str>,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<(), EngineError> {
    let engine = EngineFactory::create_write(output, format)?;

    if let Some(size_mb) = split_size_mb {
        let chunk_size = (size_mb * 1024.0 * 1024.0) as u64;
        if chunk_size == 0 {
            return Err(EngineError::Other("分卷大小必须大于 0".to_string()));
        }
        // 临时文件放在输出目录同目录，后缀标识为分卷临时文件。
        let temp = output.with_extension("sayhi_zip_split_tmp");
        engine.bundle_with_password(sources, &temp, level, password, progress.clone(), cancel)?;
        let _count =
            split::compress_and_split(&temp, output, chunk_size, &progress, cancel)?;
        // compress_and_split 已在内部删除临时文件。
        Ok(())
    } else {
        engine.bundle_with_password(sources, output, level, password, progress, cancel)
    }
}
