// SPDX-License-Identifier: AGPL-3.0-only
//! Writing models to a model file.

use std::sync::Arc;

use vulcan_graph::built_in_name as name;
use vulcan_graph::eval::visible;
use vulcan_graph::scene::{self, GROUP, MODEL};
use vulcan_graph::{ObjectId, ParamValues, Value};
use vulcan_io::{WriteModel, write_models};
use vulcan_task::Queue;

use super::{failure, kind, path, refusal, watch};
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
        let made = start
            .shapes
            .bodies(model, step)
            .map_err(CommandError::Failed)?;
        if made.bodies.is_empty() {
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
        written.push(WriteModel {
            name: text("name"),
            colour,
            parts: made
                .bodies
                .iter()
                .map(|body| (Arc::clone(&body.mesh), body.placement))
                .collect(),
        });
    }
    if written.is_empty() {
        return Err(refusal("There is nothing to export."));
    }
    let path = path(params);
    Ok(JobWork {
        kind: JobKind::Export,
        queue: Queue::Background,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            write_models(&path, &written, &mut watch(task)).map_err(failure)?;
            let finish: JobFinish = Box::new(|_| Ok(()));
            Ok(finish)
        }),
    })
}
