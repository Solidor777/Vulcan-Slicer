// SPDX-License-Identifier: AGPL-3.0-only
//! Saving the slice of a plate as a print file.

use std::sync::{Arc, PoisonError};

use glam::DVec3;
use vulcan_graph::{ParamValues, Value, built_in_name as name};
use vulcan_io::{MeshIoError, MeshStore};
use vulcan_resin::print::{FileKind, Picture, PrintError, picture_sizes, write_print};
use vulcan_task::Queue;

use super::input::{Body, mesh_of};
use super::{
    LOST_EDIT, LOST_EDITS, NO_SLICE, PlatePictures, SharedSlices, WRONG_ENDING, Written, lock,
    plate_in,
};
use crate::command::plain;
use crate::problems::message;
use crate::{CommandError, JobFinish, JobKind, JobWork};

/// The background of the 3D view, as red, green, blue and opacity.
const BACKGROUND: [u8; 4] = [41, 43, 48, 255];

/// The pictures that a print file of the kind `file` carries of `bodies` on the plate of
/// `plate_mm` millimetres, drawn by `pictures`. Slow: on a worker.
pub(super) fn preview_pictures(
    pictures: Option<&dyn PlatePictures>,
    bodies: &[Body],
    plate_mm: DVec3,
    file: &FileKind,
    meshes: &MeshStore,
) -> Result<Vec<Picture>, CommandError> {
    let bodies = bodies
        .iter()
        .map(|body| {
            let mesh = mesh_of(&body.mesh, meshes)?;
            Ok((mesh, body.placement, body.colour))
        })
        .collect::<Result<Vec<_>, MeshIoError>>()
        .map_err(|error| CommandError::Failed(plain(format!("Could not save: {error}."))))?;
    let pictures = picture_sizes(file).iter().map(|&size| {
        let rgba = pictures
            .and_then(|pictures| pictures.draw(&bodies, plate_mm, size))
            .unwrap_or_else(|| BACKGROUND.repeat((size[0] * size[1]) as usize));
        Picture { size, rgba }
    });
    Ok(pictures.collect())
}

/// The job that writes the slice of the plate the run names.
pub(super) fn start(slices: &SharedSlices, params: &ParamValues) -> Result<JobWork, CommandError> {
    let held = lock(slices);
    let none = || CommandError::Failed(message(NO_SLICE));
    let plate = plate_in(&held, params).ok_or_else(none)?;
    let plate_slice = held.plates.get(&plate).ok_or_else(none)?;
    if let Some(refusal) = plate_slice.cannot_save(plate) {
        return Err(CommandError::Failed(refusal.why));
    }
    let lost = plate_slice.lost.len() as i64;
    if lost > 0 && params.get(&name("lost_edits")) != Some(&Value::Int(lost)) {
        let why = if lost == 1 {
            message(LOST_EDIT)
        } else {
            message(LOST_EDITS).with_arg(name("count"), Value::Int(lost))
        };
        return Err(CommandError::Failed(why));
    }
    let made = Arc::clone(plate_slice.current().ok_or_else(none)?);
    let settings = plate_slice.now.print.clone().ok_or_else(none)?;
    let written = Written::of(&settings, &plate_slice.now);
    let path = match params.get(&name("path")) {
        // A full path stays the same file whatever the current folder is when the job runs.
        Some(Value::Path(path)) => std::path::absolute(path).unwrap_or_else(|_| path.clone()),
        _ => Default::default(),
    };
    let ending = &settings.file.ending;
    if !path
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case(ending))
    {
        let why = message(WRONG_ENDING).with_arg(name("ending"), Value::Text(ending.clone()));
        return Err(CommandError::Failed(why));
    }
    let bodies = plate_slice.now.bodies.clone();
    let plate_mm = plate_slice.now.plate_mm;
    let pictures = held.pictures.clone();
    let meshes = Arc::clone(&held.meshes);
    Ok(JobWork {
        kind: JobKind::Export,
        queue: Queue::Background,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "slice.save");
            let previews = preview_pictures(
                pictures.as_deref(),
                &bodies,
                plate_mm,
                &settings.file,
                &meshes,
            )?;
            let mut step = |share| {
                task.set_progress(share);
                task.check().is_ok()
            };
            write_print(&path, &settings, &made.layers, &previews, &mut step)
                .map_err(|error: PrintError| CommandError::Failed(plain(error.to_string())))?;
            let finish: JobFinish = Box::new(move |_| {
                *made.written.lock().unwrap_or_else(PoisonError::into_inner) = written;
                Ok(())
            });
            Ok(finish)
        }),
    })
}
