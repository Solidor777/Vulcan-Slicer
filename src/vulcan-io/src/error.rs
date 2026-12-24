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
    #[error("This 3MF file is protected and cannot be read.")]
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
    /// The `Io` error for a failure on `path`.
    pub(crate) fn io(path: &Path, error: &io::Error) -> MeshIoError {
        MeshIoError::Io {
            file: file_name(path),
            reason: error.to_string(),
        }
    }
}

/// The last part of `path`, as a person knows the file.
pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
