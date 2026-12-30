//! 格式识别：扩展名优先，退回魔数（设计方案 8.5）。

use std::path::Path;

use crate::engine::{read_magic, ArchiveFormat, EngineError};

/// 读取文件前 512 字节并识别格式（复用 `engine::read_magic`）。
pub fn detect_magic(path: &Path) -> Result<Option<ArchiveFormat>, EngineError> {
    let buffer = read_magic(path)?;
    Ok(ArchiveFormat::from_magic(&buffer))
}
