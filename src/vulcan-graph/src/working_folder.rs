// SPDX-License-Identifier: GPL-3.0-only
//! The working folders: one per run, outliving a crash.
//!
//! Each run of the program owns one slot folder under the root and holds an exclusive lock on a
//! file in it for as long as it runs. A slot whose lock can be taken, whose manifest still says
//! `running` and whose project had changes belongs to a run that crashed. A slot whose lock
//! cannot be taken belongs to a run that is still alive, so it is skipped: that is what tells a
//! crash apart from a second running copy of the program.
//!
//! A slot holds the lock file, the manifest `run.json`, the folders `meshes` and `slices`, the
//! folders `a` and `b` and whatever else the run stores in it. A slot no longer needed goes to the
//! recycle bin, without its slices: those are deleted for good, since they are large and can be made
//! again.
//!
//! A recovery copy is written into whichever of `a` and `b` the manifest does not name. Writing the
//! manifest then takes it on, so the manifest always describes the whole copy it names, whenever
//! the program dies.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value as Json, json};
use vulcan_io::write_beside;

#[cfg(test)]
mod tests;

/// The `format` tag of a slot's manifest.
const FORMAT_TAG: &str = "vulcan-working-folder";
/// The manifest layout version this build reads and writes.
const FORMAT_VERSION: u64 = 1;
/// The name of the file in a slot that the owning run keeps locked.
const LOCK_FILE: &str = "lock";
/// The name of a slot's manifest.
const MANIFEST_FILE: &str = "run.json";
/// The name of a slot's folder of meshes.
const MESH_FOLDER: &str = "meshes";
/// The name of a slot's folder of sliced layers.
const SLICE_FOLDER: &str = "slices";
/// The names of the two folders of a slot that take turns holding the recovery copy.
const COPY_FOLDERS: [&str; 2] = ["a", "b"];
/// What the name of a slot folder starts with; a decimal number follows.
const SLOT_PREFIX: &str = "slot-";

/// Why a working folder operation failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FolderError {
    /// The operating system refused a file operation.
    #[error("file operation on `{}` failed: {message}", .path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// The operating system's own error text.
        message: String,
    },
    /// A folder could not be moved to the recycle bin.
    #[error("`{}` could not be moved to the recycle bin: {message}", .path.display())]
    Recycle {
        /// The folder.
        path: PathBuf,
        /// The recycle bin's own error text.
        message: String,
    },
}

/// An operating system refusal of a file operation on `path`.
fn io_error(path: &Path, error: &io::Error) -> FolderError {
    FolderError::Io {
        path: path.to_owned(),
        message: error.to_string(),
    }
}

/// Moves the folder `path` to the recycle bin.
fn recycle(path: &Path) -> Result<(), FolderError> {
    vulcan_io::recycle(path).map_err(|error| FolderError::Recycle {
        path: path.to_owned(),
        message: error.to_string(),
    })
}

/// What a slot's manifest says about its run.
#[derive(Debug)]
struct Manifest {
    /// Whether the run ended in order, or the user has discarded what it left.
    closed: bool,
    /// The name of the project.
    project: String,
    /// The file the project was saved in, if it was.
    original: Option<PathBuf>,
    /// Whether the project has changes that file does not hold.
    changed: bool,
    /// When the manifest was written, in milliseconds of Unix time.
    time_ms: u64,
    /// The one of `COPY_FOLDERS` that holds the recovery copy.
    copy: &'static str,
}

impl Manifest {
    /// A manifest written now for a run that is running, whose copy is in `copy`.
    fn running(
        project: &str,
        original: Option<&Path>,
        changed: bool,
        copy: &'static str,
    ) -> Manifest {
        Manifest {
            closed: false,
            project: project.to_owned(),
            original: original.map(Path::to_owned),
            changed,
            time_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| {
                    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
                }),
            copy,
        }
    }

    /// The manifest in `bytes`, or `None` when the bytes are not a manifest of the layout and
    /// version this build reads.
    fn parse(bytes: &[u8]) -> Option<Manifest> {
        let json: Json = serde_json::from_slice(bytes).ok()?;
        if json.get("format")?.as_str()? != FORMAT_TAG
            || json.get("version")?.as_u64()? != FORMAT_VERSION
        {
            return None;
        }
        let closed = match json.get("state")?.as_str()? {
            "running" => false,
            "closed" => true,
            _ => return None,
        };
        let original = match json.get("original")? {
            Json::Null => None,
            Json::String(path) => Some(PathBuf::from(path)),
            _ => return None,
        };
        let copy = json.get("copy")?.as_str()?;
        Some(Manifest {
            copy: COPY_FOLDERS.into_iter().find(|&name| name == copy)?,
            closed,
            project: json.get("project")?.as_str()?.to_owned(),
            original,
            changed: json.get("changed")?.as_bool()?,
            time_ms: json.get("time_ms")?.as_u64()?,
        })
    }

    /// The bytes of the manifest.
    fn bytes(&self) -> Vec<u8> {
        let original = self.original.as_deref().and_then(|path| {
            let text = path.to_str();
            if text.is_none() {
                tracing::warn!(
                    path = %path.display(),
                    "a project's file path is not Unicode text; its working folder records no path"
                );
            }
            text
        });
        json!({
            "format": FORMAT_TAG,
            "version": FORMAT_VERSION,
            "state": if self.closed { "closed" } else { "running" },
            "project": self.project,
            "original": original,
            "changed": self.changed,
            "time_ms": self.time_ms,
            "copy": self.copy,
        })
        .to_string()
        .into_bytes()
    }
}

/// A slot folder this process holds the lock of. Dropping it releases the lock.
#[derive(Debug)]
struct Slot {
    /// The slot folder.
    dir: PathBuf,
    /// The open lock file. The lock lasts as long as this handle.
    _lock: File,
}

impl Slot {
    /// Takes the lock of the slot folder `dir`, creating its lock file if needed. `None` when
    /// another holder has the lock.
    fn take(dir: PathBuf) -> io::Result<Option<Slot>> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK_FILE))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Slot { dir, _lock: lock })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Makes and locks a new slot folder under `root`, numbered one above `highest`, or zero
    /// when there is no slot. A number another process takes first is skipped.
    fn create(root: &Path, highest: Option<u64>) -> Result<Slot, FolderError> {
        let mut n = highest.map_or(0, |highest| highest.wrapping_add(1));
        loop {
            let dir = root.join(format!("{SLOT_PREFIX}{n}"));
            n = n.wrapping_add(1);
            match fs::create_dir(&dir) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_error(&dir, &error)),
            }
            let taken = Slot::take(dir.clone()).map_err(|error| io_error(&dir, &error))?;
            if let Some(slot) = taken {
                return Ok(slot);
            }
        }
    }

    /// Releases the lock, deletes the slices and moves the folder to the recycle bin. The lock file
    /// has to be shut before its folder can move.
    fn retire(self) -> Result<(), FolderError> {
        let Slot { dir, _lock: lock } = self;
        drop(lock);
        let slices = dir.join(SLICE_FOLDER);
        if let Err(error) = fs::remove_dir_all(&slices)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %slices.display(), %error, "slices could not be deleted");
        }
        recycle(&dir)
    }

    /// Marks the slot closed, so that no run offers it even if it cannot be moved, then retires
    /// it.
    fn close(self) -> Result<(), FolderError> {
        write_manifest(
            &self.dir,
            &Manifest {
                closed: true,
                ..Manifest::running("", None, false, COPY_FOLDERS[0])
            },
        )?;
        self.retire()
    }
}

/// Writes the manifest of the slot folder `dir` so that a failure leaves it as it was.
fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<(), FolderError> {
    let path = dir.join(MANIFEST_FILE);
    let failed = |error: io::Error| io_error(&path, &error);
    write_beside(&path, failed, |out| {
        out.write_all(&manifest.bytes()).map_err(failed)
    })
}

/// Where the next recovery copy of a slot goes. The manifest keeps naming the copy before it until
/// [`record`](NextCopy::record) is called.
#[derive(Debug)]
pub struct NextCopy {
    /// The slot folder.
    slot: PathBuf,
    /// The one of `COPY_FOLDERS` the manifest does not name.
    copy: &'static str,
}

impl NextCopy {
    /// The folder to write the copy into.
    pub fn folder(&self) -> PathBuf {
        self.slot.join(self.copy)
    }

    /// Records that the folder now holds the copy of the project: its name, the file it was saved
    /// in, and whether it has changes that file does not hold. Writes to the disk and waits.
    pub fn record(
        self,
        name: &str,
        original: Option<&Path>,
        changed: bool,
    ) -> Result<(), FolderError> {
        write_manifest(
            &self.slot,
            &Manifest::running(name, original, changed, self.copy),
        )
    }
}

/// The place of the next recovery copy of the slot folder `slot`, which this process holds.
pub fn next_copy(slot: &Path) -> Result<NextCopy, FolderError> {
    let path = slot.join(MANIFEST_FILE);
    let bytes = fs::read(&path).map_err(|error| io_error(&path, &error))?;
    let named = Manifest::parse(&bytes).map(|manifest| manifest.copy);
    let [first, second] = COPY_FOLDERS;
    Ok(NextCopy {
        slot: slot.to_owned(),
        copy: if named == Some(first) { second } else { first },
    })
}

/// The numbers of the slot folders under `root`, ascending.
fn slot_numbers(root: &Path) -> Result<Vec<u64>, FolderError> {
    let fault = |error: io::Error| io_error(root, &error);
    let mut numbers = Vec::new();
    for entry in fs::read_dir(root).map_err(fault)? {
        let entry = entry.map_err(fault)?;
        let name = entry.file_name();
        let number = name
            .to_str()
            .and_then(|name| name.strip_prefix(SLOT_PREFIX))
            .and_then(|digits| {
                digits
                    .parse::<u64>()
                    .ok()
                    .filter(|n| n.to_string() == digits)
            });
        if let Some(n) = number.filter(|_| entry.path().is_dir()) {
            numbers.push(n);
        }
    }
    numbers.sort_unstable();
    Ok(numbers)
}

/// The folder a crashed run left behind, held so that no other process offers it.
///
/// Dropping the value keeps the folder, and a later run offers it again.
#[derive(Debug)]
pub struct CrashedRun {
    /// The name of the run's folder.
    pub id: String,
    /// The name of the project.
    pub project: String,
    /// The file the project was saved in, or `None` for a project that never was saved.
    pub original: Option<PathBuf>,
    /// When the run last recorded its project, in milliseconds of Unix time.
    pub time_ms: u64,
    /// The one of `COPY_FOLDERS` that holds the recovery copy.
    copy: &'static str,
    /// The run's folder and its lock.
    slot: Slot,
}

impl CrashedRun {
    /// The folder that holds the recovery copy.
    pub fn copy_folder(&self) -> PathBuf {
        self.slot.dir.join(self.copy)
    }

    /// The folder of the run's meshes.
    pub fn meshes(&self) -> PathBuf {
        self.slot.dir.join(MESH_FOLDER)
    }

    /// Moves the folder to the recycle bin. No later run offers it.
    pub fn discard(self) -> Result<(), FolderError> {
        self.slot.close()
    }
}

/// This run's working folder.
///
/// Dropping it without closing it writes nothing, which is what a crash leaves behind.
#[derive(Debug)]
pub struct WorkingFolder {
    /// This run's slot.
    slot: Slot,
}

impl WorkingFolder {
    /// Makes a folder under `root` for this run and returns it with the runs that crashed.
    ///
    /// `root` is created if needed. A folder another process holds is skipped. A folder whose
    /// manifest cannot be read as this build's layout is left as it is. The folder of a run that
    /// closed, or that had no changes, goes to the recycle bin.
    pub fn open(root: &Path) -> Result<(WorkingFolder, Vec<CrashedRun>), FolderError> {
        fs::create_dir_all(root).map_err(|error| io_error(root, &error))?;
        let numbers = slot_numbers(root)?;
        let mut crashed = Vec::new();
        for &n in &numbers {
            let id = format!("{SLOT_PREFIX}{n}");
            let dir = root.join(&id);
            let slot = match Slot::take(dir.clone()) {
                Ok(Some(slot)) => slot,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(
                        path = %dir.display(),
                        %error,
                        "a working folder could not be locked and is left alone"
                    );
                    continue;
                }
            };
            let bytes = fs::read(dir.join(MANIFEST_FILE)).ok();
            match bytes.as_deref().and_then(Manifest::parse) {
                None => tracing::warn!(
                    path = %dir.display(),
                    "a working folder has no manifest this build reads and is left alone"
                ),
                Some(manifest) if !manifest.closed && manifest.changed => {
                    crashed.push(CrashedRun {
                        id,
                        project: manifest.project,
                        original: manifest.original,
                        time_ms: manifest.time_ms,
                        copy: manifest.copy,
                        slot,
                    });
                }
                Some(_) => {
                    if let Err(error) = slot.retire() {
                        tracing::warn!(%error, "a working folder is no longer needed but stays");
                    }
                }
            }
        }
        let slot = Slot::create(root, numbers.last().copied())?;
        write_manifest(
            &slot.dir,
            &Manifest::running("", None, false, COPY_FOLDERS[0]),
        )?;
        let folder = WorkingFolder { slot };
        for name in COPY_FOLDERS.into_iter().chain([MESH_FOLDER]) {
            let dir = folder.slot.dir.join(name);
            fs::create_dir(&dir).map_err(|error| io_error(&dir, &error))?;
        }
        Ok((folder, crashed))
    }

    /// This run's folder.
    pub fn path(&self) -> &Path {
        &self.slot.dir
    }

    /// The folder for this run's meshes.
    pub fn meshes(&self) -> PathBuf {
        self.slot.dir.join(MESH_FOLDER)
    }

    /// The folder for this run's sliced layers, which is made when first needed.
    pub fn slices(&self) -> PathBuf {
        self.slot.dir.join(SLICE_FOLDER)
    }

    /// Ends the run in order, deletes its slices and moves its folder to the recycle bin.
    pub fn close(self) -> Result<(), FolderError> {
        self.slot.close()
    }
}
