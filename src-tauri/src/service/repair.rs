//! 归档修复服务：只读原包，把可恢复条目写入独立的新归档。
//!
//! 与 `service::decompress::test`（只读完整性校验、无任何输出）严格区分。

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::engine::{repair_zip, ArchiveFormat, EngineError, ProgressCallback, RepairReport};
use crate::service::decompress::detect;

/// 修复归档，返回恢复报告（含新归档路径）；原文件保持不变。
pub fn repair(
    archive: &Path,
    password: Option<&str>,
    progress: ProgressCallback,
    cancel: &AtomicBool,
) -> Result<RepairReport, EngineError> {
    let format = detect(archive).ok_or(EngineError::UnsupportedFormat)?;
    if format != ArchiveFormat::Zip {
        return Err(EngineError::Other(
            "当前仅支持修复 ZIP 归档；其他格式请先测试完整性，再重新解压/压缩".to_string(),
        ));
    }
    let output = next_output_path(archive);
    repair_zip(archive, &output, password, &progress, cancel)
}

/// 在原包同目录生成不覆盖已有文件的 `.repaired.zip` 路径。
fn next_output_path(archive: &Path) -> PathBuf {
    let stem = archive.file_stem().unwrap_or_default().to_string_lossy();
    let parent = archive.parent().unwrap_or_else(|| Path::new(""));
    for index in 0..100 {
        let name = if index == 0 {
            format!("{stem}.repaired.zip")
        } else {
            format!("{stem}.repaired ({index}).zip")
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}.repaired.{}.zip", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::zip_engine::ZipEngine;
    use crate::engine::ArchiveEngine;
    use std::fs;
    use std::sync::Arc;

    #[test]
    fn repair_never_overwrites_existing_output() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("data.txt");
        fs::write(&source, "hello").unwrap();
        let archive = temp.path().join("demo.zip");
        ZipEngine
            .compress(
                &source,
                &archive,
                6,
                Arc::new(|_, _, _| {}),
                &AtomicBool::new(false),
            )
            .unwrap();

        let existing = temp.path().join("demo.repaired.zip");
        fs::write(&existing, "keep").unwrap();
        let report = repair(
            &archive,
            None,
            Arc::new(|_, _, _| {}),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(report.output, temp.path().join("demo.repaired (1).zip"));
        assert_eq!(fs::read_to_string(&existing).unwrap(), "keep");
        assert_eq!(report.recovered, 1);
        let progress: ProgressCallback = Arc::new(|_, _, _| {});
        ZipEngine
            .test(&report.output, progress.clone(), &AtomicBool::new(false))
            .expect("修复包应通过完整性测试");
        let dest = temp.path().join("out");
        ZipEngine
            .decompress(
                &report.output,
                &dest,
                crate::engine::OverwritePolicy::Overwrite,
                progress,
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(fs::read_to_string(dest.join("data.txt")).unwrap(), "hello");
    }
}
