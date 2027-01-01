// SPDX-License-Identifier: AGPL-3.0-only
//! The commands of the steps of a model.

use std::collections::BTreeSet;

use vulcan_graph::scene::{
    self, BOOLEAN, EDIT_SUPPORTS, IMPORT, MODEL, OTHER_PIECE, PLACE, SLICE, SUPPORTS,
};
use vulcan_graph::step::StepTypes;
use vulcan_graph::{
    Catalog, Document, KindId, KindSchema, ObjectId, ParamType, ParamValues, QualifiedName,
    Transaction, Value,
};

use super::{
    def, is_step_kind, kind_of, link, model_of_params, model_of_step, name, reference, references,
    refused, register_kind, register_messages, schema, text, text_of,
};
use crate::control::StepKindInfo;
use crate::objects::{
    FACTORS, PlaceTarget, Removal, before_supports, check_colour, edit_keeping, place_target,
};
use crate::session::Request;
use crate::shape::Plugs;
use crate::{
    CommandContext, CommandDef, CommandError, CommandId, KeyChord, Mod, Registrar, RegistryError,
    Session,
};

/// The settings all steps share, which `step.set` leaves to the commands made for them.
const SHARED: [&str; 15] = [
    "label",
    "colour",
    "on",
    "fold",
    "node",
    "version",
    "frozen",
    "kept_meshes",
    "kept_frames",
    "kept_key",
    "kept_roles",
    "kept_skins",
    "kept_spare",
    "kept_facts",
    "kept_time",
];

const TEXTS: [(&str, &str); 12] = [
    ("step.no_model", "Select a model first."),
    ("step.no_step", "Select a step first."),
    (
        "step.nothing_to_freeze",
        "Select a step that is not frozen.",
    ),
    ("step.nothing_to_unfreeze", "Select a frozen step first."),
    ("step.not_in_model", "That step is not part of this model."),
    ("step.not_a_step", "That is not a step."),
    ("step.kind", "That kind of step cannot be added."),
    (
        "step.import_stays",
        "Import cannot be removed. Delete the model instead.",
    ),
    (
        "step.import_on",
        "Import cannot be off. Hide the model instead.",
    ),
    ("step.own_command", "This setting has its own command."),
    (
        "step.set_before_supports",
        "Set this in Tilt and size, before the supports.",
    ),
    (
        "step.place_with_tools",
        "Use the move, rotate or scale tool.",
    ),
];

/// Registers the step kinds and the commands that work on steps.
#[derive(Debug, Clone, Copy, Default)]
pub struct StepMod;

impl Mod for StepMod {
    fn namespace(&self) -> &str {
        "step"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let mut types = StepTypes::new();
        vulcan_ops::register(&mut types);
        let mut catalog = Catalog::default();
        types
            .add_kinds(&mut catalog)
            .map_err(RegistryError::Catalog)?;
        for step in types.iter() {
            if let Some(kind) = catalog.kind(&step.schema().id) {
                register_kind(registrar, kind)?;
            }
        }
        register_messages(registrar, &TEXTS)?;
        for command in commands() {
            registrar.command(command)?;
        }
        Ok(())
    }
}

pub(super) fn command(
    id: &str,
    label: &str,
    run: fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>,
) -> CommandDef {
    let id = CommandId::parse(id).expect("a built-in command id is valid");
    CommandDef::new(id, label, run)
}

/// A command a key runs on the selected step.
fn key_command(
    id: &str,
    label: &str,
    chord: &str,
    run: fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>,
) -> CommandDef {
    command(id, label, run)
        .with_shortcut(KeyChord::parse(chord).expect("a built-in chord is valid"))
        .with_enabled_because(
            |session, _| session.selected_step().is_some(),
            key("step.no_step"),
        )
}

fn key(text: &str) -> QualifiedName {
    QualifiedName::parse(text).expect("a built-in message key is valid")
}

/// The step a run with the settings `given` acts on: the one they name, else the selected one.
fn acted_on(session: &Session, given: &ParamValues) -> Option<ObjectId> {
    reference(given, "step").or_else(|| session.selected_step())
}

fn has_model(session: &Session) -> bool {
    let mut objects = session.editor().document().objects();
    objects.any(|object| object.kind().name().to_string() == MODEL)
}

fn is_frozen(session: &Session, step: ObjectId) -> bool {
    let object = session.editor().document().object(step);
    object.is_some_and(|object| object.value(&name("frozen")) == Some(&Value::Bool(true)))
}

/// `command`, which can run while there is a step for it to act on.
fn on_step(command: CommandDef) -> CommandDef {
    command.with_enabled_because(
        |session, given| acted_on(session, given).is_some(),
        key("step.no_step"),
    )
}

fn commands() -> Vec<CommandDef> {
    let step = || link("step", "Step", "The step; empty for the selected one.");
    let model = || link("model", "Model", "The model; empty for the selected one.");
    let to = ParamType::Int {
        min: 1,
        max: i64::MAX,
    };
    vec![
        command("step.add", "Add step", add)
            .with_params(schema(vec![
                model(),
                text("kind", "Kind", "The kind of step to add."),
                link(
                    "after",
                    "After",
                    "The step it follows; empty for the shown step, else the end.",
                ),
            ]))
            .with_enabled_because(|session, _| has_model(session), key("step.no_model")),
        command("step.remove", "Remove step", remove)
            .with_params(schema(vec![
                step(),
                def(
                    "steps",
                    "Steps",
                    ParamType::RefList { kinds: Vec::new() },
                    Some(Value::RefList(Vec::new())),
                    "Several steps to remove at once; empty for the one step.",
                ),
            ]))
            .with_enabled_because(
                |session, given| {
                    !references(given, "steps").is_empty() || acted_on(session, given).is_some()
                },
                key("step.no_step"),
            ),
        command("step.move", "Move step", move_to)
            .with_params(schema(vec![
                step(),
                def("to", "To", to, None, "The new number of the step."),
            ]))
            .internal(),
        key_command("step.up", "Move step up", "Alt+Up", up),
        key_command("step.down", "Move step down", "Alt+Down", down),
        command("step.set", "Change step setting", set)
            .with_params(schema(vec![
                step(),
                text("name", "Setting", "The name of the setting."),
                def("value", "Value", ParamType::Any, None, "Its new value."),
            ]))
            .internal(),
        command("step.set_on", "Switch step", set_on)
            .with_params(schema(vec![
                step(),
                def("on", "On", ParamType::Bool, None, "Whether it runs."),
            ]))
            .internal(),
        command("step.template", "Template step", template)
            .with_params(schema(vec![
                step(),
                def(
                    "on",
                    "On",
                    ParamType::Bool,
                    None,
                    "Whether it is a template.",
                ),
            ]))
            .internal(),
        key_command("step.toggle", "Toggle step", "B", toggle),
        command("step.freeze", "Freeze step", freeze)
            .with_params(schema(vec![step()]))
            .with_enabled_because(
                |session, given| {
                    acted_on(session, given).is_some_and(|step| !is_frozen(session, step))
                },
                key("step.nothing_to_freeze"),
            ),
        command("step.unfreeze", "Unfreeze step", unfreeze)
            .with_params(schema(vec![step()]))
            .with_enabled_because(
                |session, given| {
                    acted_on(session, given).is_some_and(|step| is_frozen(session, step))
                },
                key("step.nothing_to_unfreeze"),
            ),
        command("step.show", "Show step", show)
            .with_params(schema(vec![
                model(),
                link(
                    "step",
                    "Step",
                    "The step to show; empty for the final result.",
                ),
            ]))
            .internal(),
        key_command("step.toggle_shown", "Toggle final", "P", toggle_shown),
        // Internal: each is a button beside the result it acts on.
        on_step(command("step.update", "Update step", update))
            .with_params(schema(vec![step()]))
            .internal(),
        on_step(command("step.stop", "Stop step", stop))
            .with_params(schema(vec![step()]))
            .internal(),
        on_step(command("step.run_again", "Update step", run_again))
            .with_params(schema(vec![step()]))
            .internal(),
        on_step(command("step.rename", "Rename step", rename))
            .with_params(schema(vec![step(), text("name", "Name", "Its new name.")])),
        on_step(command("step.set_colour", "Colour step", set_colour)).with_params(schema(vec![
            step(),
            text("colour", "Colour", "As #rrggbb; empty for none."),
        ])),
    ]
}

/// Every kind of step, with whether `step.add` adds it and the settings that are its own: those
/// the other `step` commands do not set.
pub(crate) fn step_kinds(catalog: &Catalog) -> Vec<StepKindInfo> {
    let mut kinds: Vec<StepKindInfo> = catalog
        .kinds()
        .filter(|kind| is_step_kind(kind))
        .map(|kind| StepKindInfo {
            id: kind.id.to_string(),
            label: kind.label.clone(),
            can_add: is_addable(kind),
            settings: kind
                .params
                .defs()
                .iter()
                .filter(|def| !SHARED.contains(&def.name.as_str()))
                .cloned()
                .collect(),
        })
        .collect();
    kinds.sort_by(|a, b| a.id.cmp(&b.id));
    kinds
}

/// Whether `step.add` adds a step of this kind: one that takes the step before it. The Slice step
/// stands on its plate and is in no chain, and Boolean and Other piece need another model, so the
/// commands that name one add them.
fn is_addable(kind: &KindSchema) -> bool {
    ![SLICE, BOOLEAN, OTHER_PIECE].contains(&kind.id.to_string().as_str())
        && kind.params.get(&name("input")).is_some()
}

/// The step the setting `step` names, else the selected one.
pub(super) fn target(
    context: &CommandContext<'_>,
    params: &ParamValues,
) -> Result<ObjectId, CommandError> {
    let step = reference(params, "step")
        .or_else(|| context.session().selected_step())
        .ok_or_else(|| refused("step.no_step"))?;
    if !kind_of(context, step).is_some_and(is_step_kind) {
        return Err(refused("step.not_a_step"));
    }
    Ok(step)
}

fn is_import(context: &CommandContext<'_>, step: ObjectId) -> bool {
    kind_of(context, step).is_some_and(|kind| kind.id.to_string() == IMPORT)
}

/// The models that have one of `steps`.
fn holders(context: &CommandContext<'_>, steps: &[ObjectId]) -> BTreeSet<ObjectId> {
    let document = context.session().editor().document();
    document
        .objects()
        .filter(|object| object.kind().to_string() == MODEL)
        .map(|object| object.id())
        .filter(|&model| {
            let chain = scene::steps_of(document, model);
            steps.iter().any(|step| chain.contains(step))
        })
        .collect()
}

/// Stores one setting of `step`.
fn store(
    context: &mut CommandContext<'_>,
    step: ObjectId,
    setting: &str,
    value: Value,
) -> Result<(), CommandError> {
    context.edit(|tx| Ok(tx.set(step, &name(setting), value)?))
}

fn add(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let session = context.session();
    let model = model_of_params(session, params)?;
    let catalog = session.editor().catalog();
    let kind = vulcan_graph::KindId::parse(text_of(params, "kind"))
        .ok()
        .and_then(|id| catalog.kind(&id))
        .filter(|kind| is_step_kind(kind) && is_addable(kind))
        .ok_or_else(|| refused("step.kind"))?;
    let id = kind.id.clone();

    let mut values = ParamValues::new();
    if let Some(centre) = import_middle(session.editor().document(), model)
        && kind.params.get(&name("pivot")).is_some()
    {
        values.insert(name("pivot"), centre);
    }

    let after = reference(params, "after");
    add_step(context, model, &id, values, after, |_, _| Ok(()))
}

/// Where the pivot of a new step of `model` starts: at the model's centre, which the reference
/// point of its first step, the Import, holds as the middle of the imported mesh's box.
pub(crate) fn import_middle(document: &Document, model: ObjectId) -> Option<Value> {
    let import = *scene::steps_of(document, model).first()?;
    let import = document.object(import)?;
    import.value(&name("reference_point")).cloned()
}

/// The step that new steps of the kinds `kinds` follow in the chain of `model` when none is
/// named: the shown step `shown`, else the end. A step goes before the supports, so that they are
/// worked out on its result, unless it is itself one of the two support steps.
pub(crate) fn default_after<'a>(
    document: &Document,
    model: ObjectId,
    kinds: impl IntoIterator<Item = &'a KindId>,
    shown: Option<ObjectId>,
) -> Option<ObjectId> {
    let is_support = |kind: &KindId| [SUPPORTS, EDIT_SUPPORTS].contains(&kind.to_string().as_str());
    let others: Vec<&KindId> = kinds.into_iter().filter(|kind| !is_support(kind)).collect();
    let wanted = shown.or_else(|| {
        let before = before_supports(document, model).filter(|_| !others.is_empty());
        let chain = before.unwrap_or_else(|| scene::steps_of(document, model));
        chain.last().copied()
    });
    // A step that changes the shape cannot stand behind a support step, on or off.
    let refused = |kind: &&KindId| scene::check_add_step(document, kind, wanted).is_err();
    if others.iter().any(refused) {
        scene::shape_end(document, model)
    } else {
        wanted
    }
}

/// Puts a new step of the kind `kind` with the settings `values` into the chain of `model`, after
/// `after`, else after the shown step, else at the end, and selects it. A step goes before the
/// supports, so that they are worked out on its result, unless it is itself one of the two support
/// steps. `then` runs on the new step as part of the same edit.
pub(crate) fn add_step(
    context: &mut CommandContext<'_>,
    model: ObjectId,
    kind: &KindId,
    values: ParamValues,
    after: Option<ObjectId>,
    then: impl FnOnce(&mut Transaction<'_>, ObjectId) -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    let session = context.session();
    let document = session.editor().document();
    let chain = scene::steps_of(document, model);
    let shown = session.shown().get(&model).copied();
    let after = after.or_else(|| default_after(document, model, [kind], shown));
    if after.is_some_and(|after| !chain.contains(&after)) {
        return Err(refused("step.not_in_model"));
    }
    scene::check_add_step(document, kind, after).map_err(CommandError::Failed)?;
    let step = context.edit(|tx| {
        let step = tx.insert(kind, values)?;
        scene::insert_step(tx, model, step, after)?;
        scene::fit_fold(tx, model, step)?;
        then(tx, step)?;
        Ok(step)
    })?;
    if shown.is_some() && shown == after {
        context.show_step(model, Some(step));
    }
    context.select_step(Some(step));
    Ok(())
}

pub(crate) fn remove(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let mut steps = references(params, "steps").to_vec();
    if steps.is_empty() {
        steps.push(target(context, params)?);
    }
    for &step in &steps {
        if !kind_of(context, step).is_some_and(is_step_kind) {
            return Err(refused("step.not_a_step"));
        }
        if is_import(context, step) {
            return Err(refused("step.import_stays"));
        }
        let document = context.session().editor().document();
        scene::check_remove_step(document, step).map_err(CommandError::Failed)?;
    }
    // The other half of a cut and the plugs of holes are nothing without their step.
    let document = context.session().editor().document();
    let others = steps
        .iter()
        .flat_map(|&step| scene::other_models(document, step))
        .collect();
    let others = Removal::of(context, others);
    let meant = holders(context, &steps);
    edit_keeping(context, &meant, |tx| {
        others.apply(tx)?;
        for step in steps {
            // One that only a removed model had went with it.
            if tx.document().object(step).is_some() {
                scene::remove_step(tx, step)?;
            }
        }
        Ok(scene::remove_empty_folds(tx)?)
    })
}

/// Moves `step` to the place `to` gives for its present one, both counted from 0. A place past the
/// end is the end.
fn reorder(
    context: &mut CommandContext<'_>,
    step: ObjectId,
    to: impl FnOnce(usize) -> usize,
) -> Result<(), CommandError> {
    let model = model_of_step(context.session(), step)?;
    let editor = context.session().editor();
    let mut chain = scene::steps_of(editor.document(), model);
    let Some(from) = chain.iter().position(|&id| id == step) else {
        return Err(refused("step.not_in_model"));
    };
    chain.remove(from);
    let to = to(from).min(chain.len());
    if to == from {
        return Ok(());
    }
    let after = to.checked_sub(1).map(|index| chain[index]);
    scene::check_move_step(editor.document(), editor.catalog(), step, after)
        .map_err(CommandError::Failed)?;
    let meant = holders(context, &[step]);
    edit_keeping(context, &meant, |tx| {
        scene::insert_step(tx, model, step, after)?;
        scene::fit_fold(tx, model, step)?;
        Ok(scene::remove_empty_folds(tx)?)
    })
}

fn move_to(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let number = match params.get(&name("to")) {
        Some(Value::Int(number)) => usize::try_from(*number).unwrap_or(usize::MAX),
        _ => 1,
    };
    reorder(context, step, |_| number - 1)
}

fn up(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    reorder(context, step, |from| from.saturating_sub(1))
}

fn down(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    reorder(context, step, |from| from + 1)
}

fn set(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let setting = text_of(params, "name");
    let link = kind_of(context, step)
        .and_then(|kind| {
            kind.params
                .defs()
                .iter()
                .find(|def| def.name.as_str() == setting)
        })
        .is_some_and(|def| matches!(def.ty, ParamType::Ref { .. }));
    if link || SHARED.contains(&setting) {
        return Err(refused("step.own_command"));
    }
    let setting = vulcan_graph::ParamName::new(setting).map_err(|_| refused("step.own_command"))?;
    let Some(value) = params.get(&name("value")).cloned() else {
        return Ok(());
    };
    check_under_supports(context.session(), step, setting.as_str(), &value)?;
    let others = linked_factors(context, step, setting.as_str(), &value);
    let plugs = match &value {
        Value::Items(items) if setting.as_str() == "holes" => Plugs::of(context, step, items)?,
        _ => None,
    };
    let meant = holders(context, &[step]);
    edit_keeping(context, &meant, |tx| {
        tx.set(step, &setting, value)?;
        for (other, value) in others {
            tx.set(step, &name(other), value)?;
        }
        plugs.map_or(Ok(()), |plugs| plugs.apply(tx))
    })
}

/// Refuses a tilt, a scale or a height for a Place that comes after supports, which would lean,
/// size or raise the supports with the model.
fn check_under_supports(
    session: &Session,
    step: ObjectId,
    setting: &str,
    value: &Value,
) -> Result<(), CommandError> {
    let document = session.editor().document();
    let Some(object) = document
        .object(step)
        .filter(|object| object.kind().to_string() == PLACE)
    else {
        return Ok(());
    };
    let old = object.value(&name(setting));
    let changes = match (setting, old, value) {
        ("turn", Some(Value::Rotation(old)), Value::Rotation(new)) => {
            old.truncate() != new.truncate()
        }
        ("move", Some(Value::Point3(old)), Value::Point3(new)) => old.z != new.z,
        _ => FACTORS.contains(&setting) && old != Some(value),
    };
    if !changes {
        return Ok(());
    }
    let Ok(model) = model_of_step(session, step) else {
        return Ok(());
    };
    if !scene::follows_supports(document, model, step) {
        return Ok(());
    }
    Err(refused(match place_target(session, model) {
        PlaceTarget::Edit(_) => "step.set_before_supports",
        PlaceTarget::NewAfter(_) => "step.place_with_tools",
    }))
}

/// The other two factors of a Place with linked scale, scaled as `value` scales the factor
/// `setting`. Empty for any other setting.
fn linked_factors(
    context: &CommandContext<'_>,
    step: ObjectId,
    setting: &str,
    value: &Value,
) -> Vec<(&'static str, Value)> {
    let document = context.session().editor().document();
    let Some(object) = document.object(step) else {
        return Vec::new();
    };
    let number = |factor: &str| match object.value(&name(factor)) {
        Some(Value::Number { value, .. }) => Some(*value),
        _ => None,
    };
    let linked = object.value(&name("scale_linked")) == Some(&Value::Bool(true));
    let (true, true, Some(old), Value::Number { value: new, .. }) =
        (linked, FACTORS.contains(&setting), number(setting), value)
    else {
        return Vec::new();
    };
    FACTORS
        .into_iter()
        .filter(|&factor| factor != setting)
        .filter_map(|factor| Some((factor, Value::number(number(factor)? * new / old))))
        .collect()
}

fn switch(context: &mut CommandContext<'_>, step: ObjectId, on: bool) -> Result<(), CommandError> {
    if is_import(context, step) {
        return Err(refused("step.import_on"));
    }
    let meant = holders(context, &[step]);
    edit_keeping(context, &meant, |tx| {
        Ok(tx.set(step, &name("on"), Value::Bool(on))?)
    })
}

fn set_on(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let on = params.get(&name("on")) == Some(&Value::Bool(true));
    switch(context, step, on)
}

fn template(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let mut view = context.session().view_state().clone();
    if params.get(&name("on")) == Some(&Value::Bool(true)) {
        view.templates.insert(step);
    } else {
        view.templates.remove(&step);
    }
    context.set_view_state(view);
    Ok(())
}

fn toggle(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let document = context.session().editor().document();
    let off = document
        .object(step)
        .is_some_and(|object| object.value(&name("on")) == Some(&Value::Bool(false)));
    switch(context, step, off)
}

fn freeze(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let model = model_of_step(context.session(), step)?;
    let kept = context
        .shapes()
        .kept(model, step)
        .map_err(CommandError::Failed)?;
    context.edit(|tx| {
        for (setting, value) in kept {
            tx.set(step, &setting, value)?;
        }
        Ok(tx.set(step, &name("frozen"), Value::Bool(true))?)
    })
}

fn unfreeze(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    store(context, step, "frozen", Value::Bool(false))
}

/// Has the records of the step and of the steps before it name the versions of their types that
/// the program has, so that its result is those versions'.
fn update(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let editor = context.session().editor();
    let versions = scene::current_versions(editor.document(), editor.catalog(), step);
    if versions.is_empty() {
        return Err(refused("step.not_a_step"));
    }
    context.edit(|tx| {
        for (step, version) in versions {
            tx.set(step, &name("version"), version)?;
        }
        Ok(())
    })
}

fn stop(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let model = model_of_step(context.session(), step)?;
    context.session().request(Request::Stop(model, step));
    Ok(())
}

fn run_again(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let model = model_of_step(context.session(), step)?;
    context.session().request(Request::RunAgain(model, step));
    Ok(())
}

fn show(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of_params(context.session(), params)?;
    let step = reference(params, "step");
    let document = context.session().editor().document();
    if step.is_some_and(|step| !scene::steps_of(document, model).contains(&step)) {
        return Err(refused("step.not_in_model"));
    }
    context.show_step(model, step);
    Ok(())
}

fn toggle_shown(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let model = model_of_step(context.session(), step)?;
    let shown = context.session().shown().get(&model) == Some(&step);
    context.show_step(model, (!shown).then_some(step));
    Ok(())
}

pub(crate) fn rename(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let label = text_of(params, "name").to_owned();
    store(context, step, "label", Value::Text(label))
}

fn set_colour(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = target(context, params)?;
    let colour = Value::Text(text_of(params, "colour").to_owned());
    check_colour(&colour)?;
    store(context, step, "colour", colour)
}
