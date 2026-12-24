// SPDX-License-Identifier: AGPL-3.0-only
//! A folder of mesh files named by their hash.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use vulcan_geom::{Mesh, MeshHash};

use crate::mesh_file::{read_mesh, write_mesh};
use crate::{MeshIoError, write_beside};

#[cfg(test)]
mod tests;

/// A folder of `<hash>.mesh` files, each written once. All methods may be called from any thread.
pub struct MeshStore {
    folder: PathBuf,
    held: Mutex<Held>,
    /// Lets one thread at a time write, so that no mesh is written twice.
    writing: Mutex<()>,
}

#[derive(Default)]
struct Held {
    /// Added and not yet written.
    waiting: HashMap<MeshHash, Arc<Mesh>>,
    /// Every mesh handed in or out, for as long as somebody uses it.
    shared: HashMap<MeshHash, Weak<Mesh>>,
}

impl MeshStore {
    /// A store in `folder`, which is created at the first write.
    pub fn new(folder: PathBuf) -> MeshStore {
        MeshStore {
            folder,
            held: Mutex::default(),
            writing: Mutex::default(),
        }
    }

    /// Takes in `mesh`, whose hash is `hash`. It stays in memory until
    /// [`write_waiting`](MeshStore::write_waiting) has written it.
    pub fn add(&self, hash: MeshHash, mesh: Arc<Mesh>) {
        let mut held = self.held();
        held.shared.insert(hash, Arc::downgrade(&mesh));
        held.waiting.insert(hash, mesh);
    }

    /// Writes the files of all meshes added so far. Slow: call it on a worker. A mesh that could
    /// not be written stays in memory for the next call.
    pub fn write_waiting(&self) -> Result<(), MeshIoError> {
        let _one_writer = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let waiting: Vec<_> = self
            .held()
            .waiting
            .iter()
            .map(|(hash, mesh)| (*hash, Arc::clone(mesh)))
            .collect();
        if waiting.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(&self.folder).map_err(|error| MeshIoError::io(&self.folder, &error))?;
        for (hash, mesh) in waiting {
            let path = self.file(hash);
            if !path.exists() {
                let failed = |error| MeshIoError::io(&path, &error);
                write_beside(&path, failed, |out| write_mesh(out, &mesh).map_err(failed))?;
            }
            self.held().waiting.remove(&hash);
        }
        Ok(())
    }

    /// The mesh of `hash`: the one already in memory, or else read from its file and checked
    /// against the hash.
    pub fn get(&self, hash: MeshHash) -> Result<Arc<Mesh>, MeshIoError> {
        if let Some(mesh) = self.held().shared.get(&hash).and_then(Weak::upgrade) {
            return Ok(mesh);
        }
        let path = self.file(hash);
        let bytes = fs::read(&path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => MeshIoError::Missing { hash },
            _ => MeshIoError::io(&path, &error),
        })?;
        let mesh = read_mesh(&mut bytes.as_slice())
            .ok()
            .filter(|mesh| mesh.hash() == hash)
            .ok_or(MeshIoError::Damaged { hash })?;
        let mut held = self.held();
        // Another thread may have read the same file meanwhile.
        if let Some(mesh) = held.shared.get(&hash).and_then(Weak::upgrade) {
            return Ok(mesh);
        }
        let mesh = Arc::new(mesh);
        held.shared.insert(hash, Arc::downgrade(&mesh));
        Ok(mesh)
    }

    /// Whether the store has the mesh of `hash`, in memory or as a file.
    pub fn has(&self, hash: MeshHash) -> bool {
        self.held().waiting.contains_key(&hash) || self.file(hash).exists()
    }

    /// The path of the file of `hash`, whether or not it is written.
    pub fn file(&self, hash: MeshHash) -> PathBuf {
        self.folder.join(format!("{}.mesh", hash.to_hex()))
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
