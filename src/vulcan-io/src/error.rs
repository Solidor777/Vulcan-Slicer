// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Why a mesh could not be read or written.

use std::io;
use std::path::Path;

use vulcan_geom::MeshHash;

/// Why a mesh could not be read or written. The text is one plain sentence for a person.
#[derive(Debug, thiserror::Error)]
pub enum MeshIoError {
    /// The file stops before its content does.
    #[error("{file} ends too early. It may be a broken download.")]
    TooShort {
        /// The file's name.
        file: String,
    },
    /// The file holds no triangle.
    #[error("{file} has no triangles.")]
    NoTriangles {
        /// The file's name.
        file: String,
    },
    /// The file's content is not STL.
    #[error("{file} is not an STL file.")]
    NotStl {
        /// The file's name.
        file: String,
    },
    /// The file's ending names no format that can be read or written here.
    #[error("{file} is in a format that cannot be used.")]
    UnknownFormat {
        /// The file's name.
        file: String,
    },
    /// The file is encrypted.
    #[error("{file} is protected and cannot be read.")]
    Protected {
        /// The file's name.
        file: String,
    },
    /// The file's content does not follow its format.
    #[error("{file} could not be read as {format}: {reason}.")]
    Malformed {
        /// The file's name.
        file: String,
        /// The format the file was read as.
        format: &'static str,
        /// What is wrong.
        reason: String,
    },
    /// The mesh store has no mesh of this hash.
    #[error("A mesh of this project is missing.")]
    Missing {
        /// The hash that was asked for.
        hash: MeshHash,
    },
    /// The stored mesh does not read back as the mesh of its hash.
    #[error("A mesh of this project is damaged.")]
    Damaged {
        /// The hash that was asked for.
        hash: MeshHash,
    },
    /// The disk has no room for what was to be written.
    #[error("Could not save: the disk is full.")]
    DiskFull,
    /// Reading or writing failed.
    #[error("{file} could not be used: {reason}.")]
    Io {
        /// The name of the file or folder.
        file: String,
        /// What went wrong.
        reason: String,
    },
    /// The caller asked to stop.
    #[error("Stopped.")]
    Stopped,
}

impl MeshIoError {
    /// The error for a failure on `path`: `DiskFull` when there is no room, else `Io`.
    pub(crate) fn io(path: &Path, error: &io::Error) -> MeshIoError {
        match io_failure(path, error) {
            Some((file, reason)) => MeshIoError::Io { file, reason },
            None => MeshIoError::DiskFull,
        }
    }
}

/// What a person is told about a failed file operation on `path`: the file's name and the
/// reason, or `None` when the disk has no room.
pub fn io_failure(path: &Path, error: &io::Error) -> Option<(String, String)> {
    (error.kind() != io::ErrorKind::StorageFull).then(|| (file_name(path), error.to_string()))
}

/// The last part of `path`, as a person knows the file.
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
