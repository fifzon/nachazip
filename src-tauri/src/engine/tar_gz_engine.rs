//! TAR.GZ 引擎（tar + flate2，读写）。

use std::fs::File;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

use crate::engine::{
    plan_sources, ArchiveEngine, ArchiveEntry, BundleSource, EngineError, OverwritePolicy,
    ProgressCallback,
};
use crate::engine::tar_engine::{build_tar, extract_tar, list_tar};

pub struct TarGzEngine;

impl ArchiveEngine for TarGzEngine {
    fn list(&self, archive: &Path) -> Result<Vec<ArchiveEntry>, EngineError> {
        let file = File::open(archive)?;
        list_tar(GzDecoder::new(file))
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
        let encoder = GzEncoder::new(file, Compression::new(level.clamp(0, 9)));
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
            move || Ok(GzDecoder::new(File::open(archive)?)),
            dest,
            policy,
            &progress,
            cancel,
        )
    }
}