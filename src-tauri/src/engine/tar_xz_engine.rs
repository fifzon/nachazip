//! TAR.XZ 引擎（tar + xz2，读写）。

use std::fs::File;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use xz2::read::XzDecoder;
use xz2::write::XzEncoder;

use crate::engine::{
    plan_sources, ArchiveEngine, ArchiveEntry, BundleSource, EngineError, OverwritePolicy,
    ProgressCallback,
};
use crate::engine::tar_engine::{build_tar, extract_tar, list_tar};

pub struct TarXzEngine;

impl ArchiveEngine for TarXzEngine {
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError> {
        let file = File::open(archive)?;
        list_tar(XzDecoder::new(file))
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
        let entries = plan_sources(sources)?;
        let file = File::create(output)?;
        let encoder = XzEncoder::new(file, level.clamp(0, 9));
        let encoder = build_tar(encoder, &entries, &progress, cancel)?;
        encoder.finish()?;
        Ok(())
    }

    fn decompress(
        &self,
        archive: &Path,
        dest: &Path,
        policy: OverwritePolicy,
        progress: ProgressCallback,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        extract_tar(
            move || Ok(XzDecoder::new(File::open(archive)?)),
            dest,
            policy,
            &progress,
            cancel,
        )
    }
}