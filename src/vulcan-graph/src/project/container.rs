// SPDX-License-Identifier: GPL-3.0-only
//! The zip layer of the project file.
//!
//! Every entry is stored uncompressed: mesh files are compressed already, and are streamed from and
//! to disk without being held in memory. Entries are stamped with the zip format's zero time, so
//! the same project always gives the same bytes.

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use vulcan_geom::MeshHash;
use vulcan_io::MeshStore;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use super::{ProjectError, discard, part_of};

/// The bytes copied between two calls of a progress function.
const CHUNK: usize = 1 << 20;

/// The name of the entry that holds the mesh of `hash`.
fn mesh_entry(hash: MeshHash) -> String {
    format!("meshes/{}.mesh", hash.to_hex())
}

/// The bytes copied so far out of a total, reported to a progress function.
struct Progress<'a> {
    done: u64,
    total: u64,
    step: &'a mut dyn FnMut(f32) -> bool,
}

impl Progress<'_> {
    /// Counts `bytes` more as copied and asks whether to go on.
    fn advance(&mut self, bytes: usize) -> Result<(), ProjectError> {
        self.done += bytes as u64;
        let fraction = self.done as f32 / self.total.max(1) as f32;
        if (self.step)(fraction) {
            Ok(())
        } else {
            Err(ProjectError::Stopped)
        }
    }
}

/// Writes into `out` the zip of `entries` followed by the mesh files `meshes`. A failure to write
/// names `target`.
pub(super) fn write(
    out: &mut File,
    target: &Path,
    entries: &[(&str, Vec<u8>)],
    meshes: &[(MeshHash, PathBuf)],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), ProjectError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(DateTime::default());
    let failed = |error: std::io::Error| ProjectError::io(target, error);
    let zip_failed = |error: zip::result::ZipError| ProjectError::io(target, error);

    let mut total = 0;
    for (_, file) in meshes {
        total += fs::metadata(file)
            .map_err(|error| ProjectError::io(file, error))?
            .len();
    }
    let mut progress = Progress {
        done: 0,
        total,
        step,
    };
    progress.advance(0)?;

    let mut writer = ZipWriter::new(BufWriter::new(out));
    for (name, content) in entries {
        writer.start_file(*name, options).map_err(zip_failed)?;
        writer.write_all(content).map_err(failed)?;
    }
    let mut chunk = vec![0; CHUNK];
    for (hash, file) in meshes {
        let read_failed = |error| ProjectError::io(file, error);
        let mut mesh = File::open(file).map_err(read_failed)?;
        writer
            .start_file(mesh_entry(*hash), options)
            .map_err(zip_failed)?;
        loop {
            let read = mesh.read(&mut chunk).map_err(read_failed)?;
            if read == 0 {
                break;
            }
            writer.write_all(&chunk[..read]).map_err(failed)?;
            progress.advance(read)?;
        }
    }
    let mut out = writer.finish().map_err(zip_failed)?;
    out.flush().map_err(failed)
}

/// An opened project file.
pub(super) struct Reader {
    archive: ZipArchive<BufReader<File>>,
}

impl Reader {
    /// Reads the directory of the zip in `file`, which was opened from `path`.
    pub(super) fn new(file: File, path: &Path) -> Result<Reader, ProjectError> {
        let archive =
            ZipArchive::new(BufReader::new(file)).map_err(|_| ProjectError::NotProject {
                file: super::file_name(path),
            })?;
        Ok(Reader { archive })
    }

    /// The bytes of the entry `name`, or `None` when it is absent or damaged.
    pub(super) fn entry(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut content = Vec::new();
        self.archive
            .by_name(name)
            .ok()?
            .read_to_end(&mut content)
            .ok()?;
        Some(content)
    }

    /// Copies the meshes `hashes` into the folder of `store` and returns the ones the file holds
    /// no whole copy of. A mesh the store already has a file of is not copied again.
    pub(super) fn copy_meshes(
        &mut self,
        hashes: &[MeshHash],
        store: &MeshStore,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Vec<MeshHash>, ProjectError> {
        let mut total = 0;
        for &hash in hashes {
            if let Ok(entry) = self.archive.by_name(&mesh_entry(hash)) {
                total += entry.size();
            }
        }
        let mut progress = Progress {
            done: 0,
            total,
            step,
        };
        progress.advance(0)?;
        let mut missing = Vec::new();
        for &hash in hashes {
            if !self.copy_mesh(hash, &store.file(hash), &mut progress)? {
                missing.push(hash);
            }
        }
        Ok(missing)
    }

    /// Copies the mesh of `hash` to `target`. Returns false when the file holds no whole copy of
    /// it, which the zip's checksum shows.
    fn copy_mesh(
        &mut self,
        hash: MeshHash,
        target: &Path,
        progress: &mut Progress<'_>,
    ) -> Result<bool, ProjectError> {
        let Ok(mut entry) = self.archive.by_name(&mesh_entry(hash)) else {
            return Ok(false);
        };
        if target.exists() {
            progress.advance(entry.size() as usize)?;
            return Ok(true);
        }
        let failed = |error: std::io::Error| ProjectError::io(target, error);
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let part = part_of(target);
        let mut out = File::create(&part).map_err(failed)?;
        let mut chunk = vec![0; CHUNK];
        let copied = loop {
            let read = match entry.read(&mut chunk) {
                Ok(0) => break Ok(true),
                Ok(read) => read,
                Err(_) => break Ok(false),
            };
            if let Err(error) = out
                .write_all(&chunk[..read])
                .map_err(failed)
                .and_then(|()| progress.advance(read))
            {
                break Err(error);
            }
        };
        drop(out);
        match copied {
            Ok(true) => fs::rename(&part, target).map_err(failed).map(|()| true),
            other => {
                discard(&part);
                other
            }
        }
    }
}
