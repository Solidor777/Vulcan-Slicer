// SPDX-License-Identifier: AGPL-3.0-only
//! Autodesk FBX. A file states its units and axes; reading turns both into millimetres with Z up.
//!
//! Autodesk publishes no specification. Reading is `ufbx`, which knows the versions and
//! exporters; writing is binary 7.4 through `fbxcel`.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use glam::{DAffine3, DVec3};

use crate::error::file_name;
use crate::models::Body;
use crate::stl::Watched;
use crate::{MeshIoError, NotRead, ReadFile};

mod write;

pub(crate) use write::write;

/// Reads each mesh of an FBX file as a model that stands at every node the mesh is on.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn read(
    path: &Path,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<ReadFile, MeshIoError> {
    let failed = |error| MeshIoError::io(path, &error);
    let file = File::open(path).map_err(failed)?;
    let len = file.metadata().map_err(failed)?.len();
    let mut watched = Watched::new(file, len, step);
    let mut bytes = Vec::new();
    let taken = watched.read_to_end(&mut bytes);
    if watched.stopped {
        return Err(MeshIoError::Stopped);
    }
    taken.map_err(failed)?;

    let mut stopped = false;
    let mut progress = |_: &ufbx::Progress| {
        stopped = !step(1.0);
        if stopped {
            ufbx::ProgressResult::Cancel
        } else {
            ufbx::ProgressResult::Continue
        }
    };
    let options = ufbx::LoadOpts {
        file_format: ufbx::FileFormat::Fbx,
        target_axes: ufbx::CoordinateAxes::right_handed_z_up(),
        target_unit_meters: 0.001,
        ignore_embedded: true,
        progress_cb: ufbx::ProgressCb::Mut(&mut progress),
        ..ufbx::LoadOpts::default()
    };
    let scene = ufbx::load_memory(&bytes, options);
    if stopped {
        return Err(MeshIoError::Stopped);
    }
    let scene = scene.map_err(|error| malformed(path, error.description.to_string()))?;
    build(&scene).map_err(|reason| malformed(path, reason))
}

fn malformed(path: &Path, reason: String) -> MeshIoError {
    MeshIoError::Malformed {
        file: file_name(path),
        format: "FBX",
        reason,
    }
}

fn build(scene: &ufbx::Scene) -> Result<ReadFile, String> {
    let held = [
        (!scene.textures.is_empty(), NotRead::Textures),
        (!scene.anim_curves.is_empty(), NotRead::Animation),
        (
            !scene.bones.is_empty() || !scene.skin_deformers.is_empty(),
            NotRead::Bones,
        ),
        (!scene.cameras.is_empty(), NotRead::Cameras),
        (!scene.lights.is_empty(), NotRead::Lights),
    ];
    let mut read = ReadFile {
        models: Vec::new(),
        not_read: held
            .into_iter()
            .filter_map(|(held, kind)| held.then_some(kind))
            .collect(),
    };
    for mesh in &scene.meshes {
        // A mesh on no node is nowhere in the scene.
        let Some(node) = mesh.element.instances.iter().next() else {
            continue;
        };
        if mesh.vertex_color.exists {
            read.not_read.push(NotRead::VertexColours);
        }
        let vertices: Vec<DVec3> = mesh
            .vertices
            .iter()
            .map(|v| DVec3::new(v.x, v.y, v.z))
            .collect();
        if !vertices.iter().all(|v| v.is_finite()) {
            return Err("a vertex is not finite".to_owned());
        }
        let mut faces = Vec::with_capacity(mesh.num_triangles);
        let mut corners = vec![0; mesh.max_face_triangles * 3];
        for &face in &mesh.faces {
            let triangles = ufbx::triangulate_face(&mut corners, mesh, face) as usize;
            faces.extend(
                corners[..triangles * 3]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|triangle| triangle.map(|i| mesh.vertex_indices[i as usize])),
            );
        }
        Body {
            name: node.element.name.to_string(),
            colour: colour(mesh, node, &mut read.not_read),
            vertices,
            faces,
            places: mesh
                .element
                .instances
                .iter()
                .map(|node| affine(&node.geometry_to_world))
                .collect(),
        }
        .place(&mut read.models);
    }
    Ok(read)
}

/// The diffuse colour of the materials that the faces of `mesh` on `node` use.
fn colour(mesh: &ufbx::Mesh, node: &ufbx::Node, not_read: &mut Vec<NotRead>) -> Option<[u8; 3]> {
    let materials = if node.materials.is_empty() {
        &mesh.materials
    } else {
        &node.materials
    };
    let mut used = vec![mesh.face_material.is_empty(); materials.len()];
    for &index in &mesh.face_material {
        if let Some(used) = used.get_mut(index as usize) {
            *used = true;
        }
    }
    let mut first = None;
    for (material, _) in materials.iter().zip(used).filter(|&(_, used)| used) {
        let map = &material.fbx.diffuse_color;
        if !map.has_value {
            continue;
        }
        let value = map.value_vec4;
        let colour = [value.x, value.y, value.z].map(|channel| (channel * 255.0).round() as u8);
        if *first.get_or_insert(colour) != colour {
            not_read.push(NotRead::MixedMaterials);
        }
    }
    first
}

fn affine(m: &ufbx::Matrix) -> DAffine3 {
    DAffine3::from_cols(
        DVec3::new(m.m00, m.m10, m.m20),
        DVec3::new(m.m01, m.m11, m.m21),
        DVec3::new(m.m02, m.m12, m.m22),
        DVec3::new(m.m03, m.m13, m.m23),
    )
}
