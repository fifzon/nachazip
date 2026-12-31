//! 格式识别：扩展名优先，退回魔数（设计方案 8.5）。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::engine::{read_magic, ArchiveFormat, EngineError};

/// 读取文件前 512 字节并识别格式（复用 `engine::read_magic`）。
/// ISO 9660 的主卷描述符在第 16 个扇区，需额外做偏移探测。
pub fn detect_magic(path: &Path) -> Result<Option<ArchiveFormat>, EngineError> {
    let buffer = read_magic(path)?;
    if let Some(format) = ArchiveFormat::from_magic(&buffer) {
        return Ok(Some(format));
    }
    if detect_iso_offset(path)? {
        return Ok(Some(ArchiveFormat::Iso));
    }
    Ok(None)
}

/// 探测 ISO 9660 主卷描述符（PVD）：逻辑扇区 16（偏移 32768）处为
/// `0x01` + `"CD001"`。位于常规 512 字节魔数窗口之外，故单独读取。
pub fn detect_iso_offset(path: &Path) -> Result<bool, EngineError> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(16 * 2048))?;
    let mut header = [0u8; 6];
    match file.read_exact(&mut header) {
        Ok(()) => Ok(header[0] == 0x01 && &header[1..6] == b"CD001"),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error.into()),
    }
}
