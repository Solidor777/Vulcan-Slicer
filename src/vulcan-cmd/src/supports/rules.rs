// SPDX-License-Identifier: AGPL-3.0-only
//! Giving models supports, and moving rule lists and support types between a Supports step and the
//! saved profiles. A step holds its own copy of both, so that a changed profile changes no project.

use vulcan_graph::built_in_name as name;
use vulcan_graph::copies;
use vulcan_graph::scene::{self, MODEL, PLATE, SUPPORTS};
use vulcan_graph::{
    Document, Item, KindId, Message, ObjectId, ParamType, ParamValues, QualifiedName, Value,
};
use vulcan_profile::support::STARTING_RULES;
use vulcan_profile::{Kind, Profile, ProfileError};

use crate::plate::slice_step;
use crate::profiles::{SharedLibrary, found, lock, refusal, text};
use crate::{CommandContext, CommandError};

/// The layer the rules look at when the plate has no layer height, millimetres.
const LAYER_MM: f64 = 0.05;

/// The least and the most the `layer` setting of a Supports step takes, millimetres.
const LAYER_LIMITS_MM: [f64; 2] = [0.01, 0.2];

pub(super) fn is_kind(document: &Document, id: ObjectId, kind: &str) -> bool {
    document
        .object(id)
        .is_some_and(|object| object.kind().name().to_string() == kind)
}

/// The list of items that `id` holds as `setting`, empty when it has none.
pub(super) fn items<'a>(document: &'a Document, id: ObjectId, setting: &str) -> &'a [Item] {
    let object = document.object(id);
    match object.and_then(|object| object.value(&name(setting))) {
        Some(Value::Items(items)) => items,
        _ => &[],
    }
}

/// The text an item holds as `setting`.
pub(super) fn item_text<'a>(item: &'a Item, setting: &str) -> &'a str {
    text(&item.values, setting)
}

/// The layer height of the plate of `model`, or of the first plate, within what a Supports step
/// takes.
pub(super) fn layer_mm(document: &Document, model: ObjectId) -> f64 {
    let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
    let linked = document
        .object(model)
        .and_then(|model| match model.value(&name("plate")) {
            Some(&Value::Ref(plate)) => plate,
            _ => None,
        });
    let plate = linked.or_else(|| {
        document
            .objects_of_kind(&kind)
            .next()
            .map(|plate| plate.id())
    });
    let held = plate
        .and_then(|plate| slice_step(document, plate))
        .and_then(|step| step.value(&name("layer_height")));
    let [least, most] = LAYER_LIMITS_MM;
    match held {
        Some(&Value::Number { value, .. }) if value > 0.0 => value.clamp(least, most),
        _ => LAYER_MM,
    }
}

/// Gives each chosen model that has no Supports step one with the starting rules.
pub(super) fn add(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let session = context.session();
    let document = session.editor().document();
    let ids = match params.get(&name("models")) {
        Some(Value::RefList(given)) if !given.is_empty() => given.as_slice(),
        _ => session.selection().ids(),
    };
    let supported = |document: &Document, model| {
        scene::steps_of(document, model)
            .into_iter()
            .any(|step| is_kind(document, step, SUPPORTS))
    };
    let mut models: Vec<ObjectId> = ids
        .iter()
        .copied()
        .filter(|&id| is_kind(document, id, MODEL))
        .collect();
    if models.is_empty() {
        let key = QualifiedName::parse("step.no_model").expect("a built-in message key is valid");
        return Err(CommandError::Failed(Message::new(key)));
    }
    models.retain(|&model| !supported(document, model));
    if models.is_empty() {
        return Ok(());
    }
    let list = found(&lock(library), Kind::SupportRules, STARTING_RULES)?;
    context.edit(|edit| {
        for model in models {
            // Copies share their steps, so one of them may have given this one its step.
            if supported(edit.document(), model) {
                continue;
            }
            let mut settings = list_settings(&list);
            let layer = layer_mm(edit.document(), model);
            settings.insert(name("layer"), Value::mm(layer));
            copies::add_supports(edit, model, settings)?;
        }
        Ok(())
    })
}

/// The settings a Supports step takes from the rule list `list`.
fn list_settings(list: &Profile) -> ParamValues {
    let mut settings: ParamValues = ["rules", "types"]
        .into_iter()
        .filter_map(|setting| {
            let value = list.values.get(&name(setting))?;
            Some((name(setting), value.clone()))
        })
        .collect();
    settings.insert(name("rule_list"), Value::Text(list.name.clone()));
    settings
}

/// A Supports step as a command reads it.
struct Step {
    id: ObjectId,
    /// The list the step's rules came from, empty for none.
    rule_list: String,
    rules: Vec<Item>,
    /// The step's own types.
    types: Vec<Item>,
    /// The types its rules can name: those of the Supports and Edit supports steps before it in
    /// its model, then its own, the first of each name.
    known: Vec<Item>,
}

impl Step {
    /// The step the setting `step` names, else the selected one.
    fn of(context: &CommandContext<'_>, params: &ParamValues) -> Result<Step, CommandError> {
        let session = context.session();
        let document = session.editor().document();
        let id = match params.get(&name("step")) {
            Some(&Value::Ref(Some(step))) => Some(step),
            _ => session.selected_step(),
        }
        .filter(|&id| is_kind(document, id, SUPPORTS))
        .ok_or_else(|| refusal("Choose a Supports step.".to_owned()))?;
        Ok(Step::at(document, id))
    }

    /// The Supports step `id`.
    fn at(document: &Document, id: ObjectId) -> Step {
        let model = KindId::parse(MODEL).expect("a built-in kind id is valid");
        let mut chain = document
            .objects_of_kind(&model)
            .map(|model| scene::steps_of(document, model.id()))
            .find(|chain| chain.contains(&id))
            .unwrap_or_else(|| vec![id]);
        chain.truncate(
            chain
                .iter()
                .position(|&step| step == id)
                .map_or(0, |at| at + 1),
        );
        let known = known_types(document, &chain);
        let rule_list = match document
            .object(id)
            .and_then(|step| step.value(&name("rule_list")))
        {
            Some(Value::Text(list)) => list.clone(),
            _ => String::new(),
        };
        Step {
            id,
            rule_list,
            rules: items(document, id, "rules").to_vec(),
            types: items(document, id, "types").to_vec(),
            known,
        }
    }
}

/// The types the steps of `chain` hold, the first of each name.
pub(super) fn known_types(document: &Document, chain: &[ObjectId]) -> Vec<Item> {
    let mut known: Vec<Item> = Vec::new();
    for &step in chain {
        for item in items(document, step, "types") {
            if named(&known, item_text(item, "name")).is_none() {
                known.push(item.clone());
            }
        }
    }
    known
}

/// The type called `wanted` among `types`.
pub(super) fn named<'a>(types: &'a [Item], wanted: &str) -> Option<&'a Item> {
    types.iter().find(|item| item_text(item, "name") == wanted)
}

/// The type of the `types` setting of the step `id`, which knows the kind of item it holds.
fn types_setting(context: &CommandContext<'_>, id: ObjectId) -> ParamType {
    let editor = context.session().editor();
    editor
        .document()
        .object(id)
        .and_then(|object| editor.catalog().kind(object.kind()))
        .and_then(|kind| kind.params.get(&name("types")))
        .expect("a Supports step has types")
        .ty
        .clone()
}

/// Adds to `types`, a list of the setting type `ty`, a type called `wanted` with the settings of
/// `values`.
pub(super) fn push_type(
    types: &mut Vec<Item>,
    ty: &ParamType,
    wanted: &str,
    values: &ParamValues,
) -> Result<(), CommandError> {
    let mut values = values.clone();
    values.insert(name("name"), Value::Text(wanted.to_owned()));
    let kind = name("type");
    let item = ty
        .new_item(&kind, &values, types)
        .map_err(CommandError::Params)?;
    types.push(item);
    Ok(())
}

/// The name the run gives for a profile to be.
fn profile_name(params: &ParamValues) -> Result<&str, CommandError> {
    match text(params, "name") {
        "" => Err(refusal("A profile needs a name.".to_owned())),
        given => Ok(given),
    }
}

fn failure(error: ProfileError) -> CommandError {
    refusal(error.to_string())
}

/// Gives the step the rules and types of a list in place of its own.
pub(super) fn use_rules(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let step = Step::of(context, params)?;
    let list = found(&lock(library), Kind::SupportRules, text(params, "name"))?;
    let settings = list_settings(&list);
    context.edit(|edit| {
        for (setting, value) in settings {
            edit.set(step.id, &setting, value)?;
        }
        Ok(())
    })
}

/// Saves the rules of the step, and the types they name, as a list, which the step then names. Of
/// the saved lists, only the one the step names already is replaced.
pub(super) fn save_rules(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let step = Step::of(context, params)?;
    let wanted = profile_name(params)?;
    let types = step
        .known
        .into_iter()
        .filter(|item| {
            let called = item_text(item, "name");
            step.rules
                .iter()
                .any(|rule| item_text(rule, "type") == called)
        })
        // The types come from more than one step, whose numbers can be the same.
        .zip(1..)
        .map(|(item, number)| Item { number, ..item })
        .collect();
    let mut list = Profile::new(Kind::SupportRules, wanted);
    for (setting, value) in [("rules", step.rules), ("types", types)] {
        list.set(&name(setting), Value::Items(value))
            .map_err(failure)?;
    }
    let mut saved = lock(library);
    if wanted != step.rule_list && saved.get(Kind::SupportRules, wanted).is_some() {
        let name = wanted.to_owned();
        return Err(failure(ProfileError::NameTaken { name }));
    }
    saved.save(list).map_err(failure)?;
    drop(saved);
    if wanted == step.rule_list {
        return Ok(());
    }
    context.edit(|edit| {
        edit.set(step.id, &name("rule_list"), Value::Text(wanted.to_owned()))?;
        Ok(())
    })
}

/// The types of `step` with one called `wanted` added, copied from a step before it, else from the
/// saved types; `None` when the step holds one.
fn with_type(
    context: &CommandContext<'_>,
    library: &SharedLibrary,
    step: &Step,
    wanted: &str,
) -> Result<Option<Vec<Item>>, CommandError> {
    if named(&step.types, wanted).is_some() {
        return Ok(None);
    }
    let values = match named(&step.known, wanted) {
        Some(item) => item.values.clone(),
        None => found(&lock(library), Kind::SupportType, wanted)?.values,
    };
    let mut types = step.types.clone();
    let ty = types_setting(context, step.id);
    push_type(&mut types, &ty, wanted, &values)?;
    Ok(Some(types))
}

/// The types the step `id` has to hold from now on to take `rule`: `None` when it is not a
/// Supports step or holds the rule's type.
pub(crate) fn types_for_rule(
    context: &CommandContext<'_>,
    library: &SharedLibrary,
    id: ObjectId,
    rule: &Item,
) -> Result<Option<Vec<Item>>, CommandError> {
    let document = context.session().editor().document();
    if !is_kind(document, id, SUPPORTS) {
        return Ok(None);
    }
    let step = Step::at(document, id);
    with_type(context, library, &step, item_text(rule, "type"))
}

/// Gives a rule of the step a type, which the step gets a copy of when it does not hold it.
pub(super) fn use_type(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let mut step = Step::of(context, params)?;
    let number = match params.get(&name("item")) {
        Some(&Value::Int(number)) => number,
        _ => 0,
    };
    let rule = step
        .rules
        .iter_mut()
        .find(|rule| i64::from(rule.number) == number)
        .ok_or_else(|| refusal(format!("This list has no item {number}.")))?;
    let wanted = text(params, "name");
    rule.values
        .insert(name("type"), Value::Text(wanted.to_owned()));
    let types = with_type(context, library, &step, wanted)?;
    context.edit(|edit| {
        if let Some(types) = types {
            edit.set(step.id, &name("types"), Value::Items(types))?;
        }
        edit.set(step.id, &name("rules"), Value::Items(step.rules))?;
        Ok(())
    })
}

/// Saves a type of the step as a profile of a new name, and gives it to the rules that used the
/// type. The step keeps the old type, which a later step may name.
pub(super) fn save_type(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let mut step = Step::of(context, params)?;
    let (old, new) = (text(params, "type"), profile_name(params)?);
    let values = named(&step.known, old)
        .ok_or_else(|| refusal(format!("This step has no support type called {old}.")))?
        .values
        .clone();
    let mut profile = Profile::new(Kind::SupportType, new);
    for (setting, value) in &values {
        if *setting != name("name") {
            profile.set(setting, value.clone()).map_err(failure)?;
        }
    }
    let mut saved = lock(library);
    if saved.get(Kind::SupportType, new).is_some() {
        let name = new.to_owned();
        return Err(failure(ProfileError::NameTaken { name }));
    }
    saved.save(profile).map_err(failure)?;
    drop(saved);
    // A type of the new name that the step came with is not the one saved.
    step.types.retain(|item| item_text(item, "name") != new);
    let ty = types_setting(context, step.id);
    push_type(&mut step.types, &ty, new, &values)?;
    for rule in &mut step.rules {
        if item_text(rule, "type") == old {
            rule.values
                .insert(name("type"), Value::Text(new.to_owned()));
        }
    }
    context.edit(|edit| {
        edit.set(step.id, &name("types"), Value::Items(step.types))?;
        edit.set(step.id, &name("rules"), Value::Items(step.rules))?;
        Ok(())
    })
}
