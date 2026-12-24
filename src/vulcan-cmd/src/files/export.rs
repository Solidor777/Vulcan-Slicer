// SPDX-License-Identifier: AGPL-3.0-only
//! Writing models to a model file.

use std::path::Path;
use std::sync::Arc;

use vulcan_graph::built_in_name as name;
use vulcan_graph::eval::{MeshSource, visible};
use vulcan_graph::scene::{self, GROUP, MODEL};
use vulcan_graph::{ObjectId, ParamValues, Value};
use vulcan_io::{Format, WriteModel, write_models};
use vulcan_task::Queue;

use super::{failure, kind, path, refusal, watch};
use crate::command::plain;
use crate::{CommandError, JobFinish, JobKind, JobStart, JobWork, Session};

/// The models an export writes: those named, a group standing for its contents; with none named,
/// the selected ones; with none selected, all visible ones.
fn exported(session: &Session, params: &ParamValues) -> Vec<ObjectId> {
    let document = session.editor().document();
    let is = |id: ObjectId, wanted: &str| {
        document
            .object(id)
            .is_some_and(|object| *object.kind() == kind(wanted))
    };
    let mut waiting: Vec<ObjectId> = match params.get(&name("models")) {
        Some(Value::RefList(models)) => models.to_vec(),
        _ => Vec::new(),
    };
    if waiting.is_empty() {
        waiting = session.selection().ids().to_vec();
    }
    if waiting.is_empty() {
        return document
            .objects_of_kind(&kind(MODEL))
            .map(|model| model.id())
            .filter(|&model| visible(document, model))
            .collect();
    }
    let mut models = Vec::new();
    waiting.reverse();
    while let Some(node) = waiting.pop() {
        if is(node, GROUP) {
            waiting.extend(scene::members(document, Some(node)));
        } else if !models.contains(&node) {
            models.push(node);
        }
    }
    models
}

/// What the person is told once `written` is at `path`: that the file's format left out names
/// or colours the models have. `None` when it left out nothing of them.
fn closing_text<P>(path: &Path, written: &[(WriteModel, P)]) -> Option<String> {
    let format = Format::of(path)?;
    let named = written.iter().any(|(model, _)| !model.name.is_empty());
    let coloured = written.iter().any(|(model, _)| model.colour.is_some());
    let lost: Vec<&str> = [("names", named), ("colours", coloured)]
        .into_iter()
        .filter(|&(what, had)| had && format.not_written().contains(what))
        .map(|(what, _)| what)
        .collect();
    if lost.is_empty() {
        return None;
    }
    let file = path.file_name()?.to_string_lossy();
    let kind = format.extensions().first()?.to_uppercase();
    let lost = lost.join(" or ");
    Some(format!("Exported {file}. {kind} keeps no {lost}."))
}

pub(super) fn export(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let step = match params.get(&name("step")) {
        Some(&Value::Ref(step)) => step,
        _ => None,
    };
    let models = exported(start.session, params);
    let document = start.session.editor().document();
    let is_model = |id: ObjectId| {
        document
            .object(id)
            .is_some_and(|object| *object.kind() == kind(MODEL))
    };
    if !models.iter().all(|&model| is_model(model)) {
        return Err(refusal("Only models and groups can be exported."));
    }
    if let Some(step) = step
        && !matches!(&models[..], [only] if scene::steps_of(document, *only).contains(&step))
    {
        return Err(refusal(
            "A step can be exported only with the one model it belongs to.",
        ));
    }
    let mut written = Vec::new();
    for model in models {
        let parts = start
            .shapes
            .parts(model, step)
            .map_err(CommandError::Failed)?;
        if parts.is_empty() {
            continue;
        }
        let text = |setting: &str| match document
            .object(model)
            .and_then(|object| object.value(&name(setting)))
        {
            Some(Value::Text(text)) => text.clone(),
            _ => String::new(),
        };
        // A colour is written as #rrggbb, or is empty.
        let colour = text("colour")
            .strip_prefix('#')
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .map(|number| {
                let [_, red, green, blue] = number.to_be_bytes();
                [red, green, blue]
            });
        let model = WriteModel {
            name: text("name"),
            colour,
            parts: Vec::new(),
        };
        written.push((model, parts));
    }
    if written.is_empty() {
        return Err(refusal("There is nothing to export."));
    }
    let path = path(params);
    let closing = closing_text(&path, &written);
    let meshes = Arc::clone(start.meshes);
    Ok(JobWork {
        kind: JobKind::Export,
        queue: Queue::Background,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            let mut models = Vec::new();
            for (mut model, parts) in written {
                for (source, placement) in parts {
                    let mesh = match source {
                        MeshSource::Held(mesh) => mesh,
                        MeshSource::Stored(hash) => meshes.get(hash).map_err(failure)?,
                    };
                    model.parts.push((mesh, placement));
                }
                models.push(model);
            }
            write_models(&path, &models, &mut watch(task)).map_err(failure)?;
            let finish: JobFinish = Box::new(move |context| {
                if let Some(text) = closing {
                    context.say(plain(text));
                }
                Ok(())
            });
            Ok(finish)
        }),
    })
}
