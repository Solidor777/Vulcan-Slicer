// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that change one setting of a step that holds a list of items. An item is named by
//! its number, which it keeps when the list is re-ordered.

use serde_json::{Map, Value as Json};
use vulcan_graph::project::value_from_json;
use vulcan_graph::{Item, Message, ObjectId, ParamDef, ParamName, ParamType, ParamValues, Value};

use super::step::{command, target};
use super::{def, kind_of, link, name, register_messages, schema, text, text_of};
use crate::profiles::{SharedLibrary, refusal};
use crate::shape::Plugs;
use crate::supports::rules::types_for_rule;
use crate::{CommandContext, CommandDef, CommandError, CommandId, Registrar, RegistryError};

#[cfg(test)]
mod tests;

/// The most characters of the settings a new item is given.
const VALUES_CHARS: usize = 1 << 20;

const ADDED: &str = "step.item_added";
const CHANGED: &str = "step.item_changed";
const REKINDED: &str = "step.item_kind_changed";
const COPIED: &str = "step.item_copied";
const MOVED: &str = "step.item_moved";
const SWITCHED: &str = "step.item_switched";
const REMOVED: &str = "step.item_removed";

/// The history labels, each naming the kind of the item.
const TEXTS: [(&str, &str); 7] = [
    (ADDED, "Add {kind}"),
    (CHANGED, "Change {kind}"),
    (REKINDED, "Change kind of {kind}"),
    (COPIED, "Copy {kind}"),
    (MOVED, "Move {kind}"),
    (SWITCHED, "Turn {kind} on or off"),
    (REMOVED, "Remove {kind}"),
];

/// The body of one item command.
type Run = fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>;

/// Registers the commands on items. They are internal: each needs settings no person types. A
/// new support rule may bring its type from the saved profiles of `library`.
pub(crate) fn register(
    registrar: &mut Registrar<'_>,
    library: &SharedLibrary,
) -> Result<(), RegistryError> {
    register_messages(registrar, &TEXTS)?;
    for command in commands(SharedLibrary::clone(library)) {
        registrar.command(command.internal())?;
    }
    Ok(())
}

fn commands(library: SharedLibrary) -> Vec<CommandDef> {
    let params = |own: Vec<ParamDef>| {
        let mut settings = vec![
            link("step", "Step", "The step; empty for the selected one."),
            text(
                "setting",
                "Setting",
                "The name of the setting that holds the items.",
            ),
        ];
        settings.extend(own);
        schema(settings)
    };
    let with = |id: &str, label: &str, run: Run, own: Vec<ParamDef>| {
        command(id, label, run).with_params(params(own))
    };
    let whole = |id: &str, label: &str, min, default, help: &str| {
        let ty = ParamType::Int { min, max: i64::MAX };
        def(id, label, ty, default, help)
    };
    let item = || whole("item", "Item", 1, None, "The number of the item.");
    let kind = || text("kind", "Kind", "The kind of item.");
    let values = ParamType::Text {
        multiline: true,
        max_chars: VALUES_CHARS,
    };
    let values = def(
        "values",
        "Values",
        values,
        None,
        "The settings of the item as a JSON object, each value in the form that names its type, \
         as step.set takes it, such as {\"spacing\": {\"mm\": 3}}. A setting left out takes its default.",
    );
    let add = CommandDef::new(
        CommandId::parse("step.add_item").expect("a built-in command id is valid"),
        "Add item",
        move |context, given| add(context, &library, given),
    );
    vec![
        add.with_params(params(vec![
            kind(),
            values,
            whole(
                "at",
                "Place",
                -1,
                Some(Value::Int(-1)),
                "The place of the new item, counted from 0; -1 for the end.",
            ),
        ])),
        with(
            "step.set_item",
            "Change item",
            set,
            vec![
                item(),
                text("name", "Name", "The name of the item's setting."),
                def("value", "Value", ParamType::Any, None, "Its new value."),
            ],
        ),
        with(
            "step.change_item",
            "Change kind of item",
            change,
            vec![item(), kind()],
        ),
        with("step.copy_item", "Copy item", copy, vec![item()]),
        with(
            "step.move_item",
            "Move item",
            move_to,
            vec![
                item(),
                whole(
                    "to",
                    "To",
                    0,
                    None,
                    "The new place of the item, counted from 0.",
                ),
            ],
        ),
        with(
            "step.switch_item",
            "Turn item on or off",
            switch,
            vec![
                item(),
                def(
                    "on",
                    "On",
                    ParamType::Bool,
                    None,
                    "Whether it is in effect.",
                ),
            ],
        ),
        with("step.remove_item", "Remove item", remove, vec![item()]),
    ]
}

/// The list of items a run changes.
struct List {
    step: ObjectId,
    setting: ParamName,
    /// The type of the setting, which knows the kinds of item.
    ty: ParamType,
    items: Vec<Item>,
    /// The support types the step is given with the change.
    types: Option<Vec<Item>>,
}

impl List {
    /// The list the settings `step` and `setting` name.
    fn of(context: &CommandContext<'_>, params: &ParamValues) -> Result<List, CommandError> {
        let step = target(context, params)?;
        let wanted = text_of(params, "setting");
        let not_a_list = || refusal("That setting is not a list of items.".to_owned());
        let def = kind_of(context, step)
            .and_then(|kind| {
                kind.params
                    .defs()
                    .iter()
                    .find(|def| def.name.as_str() == wanted)
            })
            .ok_or_else(not_a_list)?;
        let document = context.session().editor().document();
        let held = document.object(step).and_then(|step| step.value(&def.name));
        let Some(Value::Items(items)) = held else {
            return Err(not_a_list());
        };
        Ok(List {
            step,
            setting: def.name.clone(),
            ty: def.ty.clone(),
            items: items.clone(),
            types: None,
        })
    }

    /// The place of the item the setting `item` numbers.
    fn place(&self, params: &ParamValues) -> Result<usize, CommandError> {
        let number = whole_of(params, "item");
        self.items
            .iter()
            .position(|item| i64::from(item.number) == number)
            .ok_or_else(|| refusal(format!("This list has no item {number}.")))
    }

    /// A new item of the kind the setting `kind` names, holding `given`.
    fn new_item(&self, params: &ParamValues, given: &ParamValues) -> Result<Item, CommandError> {
        let kind = ParamName::new(text_of(params, "kind"))
            .map_err(|_| refusal("There is no such kind of item.".to_owned()))?;
        self.ty
            .new_item(&kind, given, &self.items)
            .map_err(CommandError::Params)
    }

    /// Records the list as the value of its setting, in a history entry with the label `key`,
    /// which names the kind `kind`.
    fn store(
        self,
        context: &mut CommandContext<'_>,
        key: &str,
        kind: &ParamName,
    ) -> Result<(), CommandError> {
        let kinds = match &self.ty {
            ParamType::Items { kinds, .. } => kinds.as_slice(),
            _ => &[],
        };
        let label = kinds
            .iter()
            .find(|known| &known.id == kind)
            .map(|known| known.label.clone())
            .unwrap_or_default();
        let message = Message::parse(key).expect("a built-in message key is valid");
        context.set_label(message.with_arg(name("kind"), Value::Text(label)));
        let plugs = if self.setting.as_str() == "holes" {
            Plugs::of(context, self.step, &self.items)?
        } else {
            None
        };
        context.edit(|tx| {
            if let Some(types) = self.types {
                tx.set(self.step, &name("types"), Value::Items(types))?;
            }
            tx.set(self.step, &self.setting, Value::Items(self.items))?;
            plugs.map_or(Ok(()), |plugs| plugs.apply(tx))
        })
    }
}

/// The whole number of the setting `id`.
fn whole_of(params: &ParamValues, id: &str) -> i64 {
    match params.get(&name(id)) {
        Some(&Value::Int(number)) => number,
        _ => 0,
    }
}

/// The values the JSON object `text` gives.
fn values_of(text: &str) -> Result<ParamValues, CommandError> {
    let wrong = || refusal("The values are not a JSON object of settings.".to_owned());
    let given: Map<String, Json> = serde_json::from_str(text).map_err(|_| wrong())?;
    given
        .iter()
        .map(|(name, json)| {
            let name = ParamName::new(name).map_err(|_| wrong())?;
            Ok((name, value_from_json(json).ok_or_else(wrong)?))
        })
        .collect()
}

fn add(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let mut list = List::of(context, params)?;
    let item = list.new_item(params, &values_of(text_of(params, "values"))?)?;
    if list.setting.as_str() == "rules" {
        list.types = types_for_rule(context, library, list.step, &item)?;
    }
    // A negative place and one past the end are the end.
    let at = usize::try_from(whole_of(params, "at")).unwrap_or(usize::MAX);
    let kind = item.kind.clone();
    list.items.insert(at.min(list.items.len()), item);
    list.store(context, ADDED, &kind)
}

fn set(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut list = List::of(context, params)?;
    let at = list.place(params)?;
    let setting = text_of(params, "name");
    let setting =
        ParamName::new(setting).map_err(|_| refusal("The item has no such setting.".to_owned()))?;
    let Some(value) = params.get(&name("value")).cloned() else {
        return Ok(());
    };
    list.items[at].values.insert(setting, value);
    let kind = list.items[at].kind.clone();
    list.store(context, CHANGED, &kind)
}

/// Gives the item another kind. It keeps its number, whether it is on and every value that the
/// new kind's setting of the same name takes.
fn change(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut list = List::of(context, params)?;
    let at = list.place(params)?;
    let old = &list.items[at];
    let wanted = text_of(params, "kind");
    let kinds = match &list.ty {
        ParamType::Items { kinds, .. } => kinds.as_slice(),
        _ => &[],
    };
    let given: ParamValues = kinds
        .iter()
        .find(|kind| kind.id.as_str() == wanted)
        .into_iter()
        .flat_map(|kind| kind.params.defs())
        .filter_map(|def| {
            let value = old.values.get(&def.name)?;
            def.check(value).ok()?;
            Some((def.name.clone(), value.clone()))
        })
        .collect();
    let item = Item {
        number: old.number,
        on: old.on,
        ..list.new_item(params, &given)?
    };
    let kind = std::mem::replace(&mut list.items[at], item).kind;
    list.store(context, REKINDED, &kind)
}

fn copy(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut list = List::of(context, params)?;
    let at = list.place(params)?;
    let mut item = list.items[at].clone();
    item.number = list.items.iter().map(|item| item.number).max().unwrap_or(0) + 1;
    let kind = item.kind.clone();
    list.items.insert(at + 1, item);
    list.store(context, COPIED, &kind)
}

/// Moves the item to the place `to`. A place past the end is the end.
fn move_to(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut list = List::of(context, params)?;
    let at = list.place(params)?;
    let item = list.items.remove(at);
    let to = usize::try_from(whole_of(params, "to")).unwrap_or(usize::MAX);
    let kind = item.kind.clone();
    list.items.insert(to.min(list.items.len()), item);
    list.store(context, MOVED, &kind)
}

fn switch(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut list = List::of(context, params)?;
    let at = list.place(params)?;
    list.items[at].on = params.get(&name("on")) == Some(&Value::Bool(true));
    let kind = list.items[at].kind.clone();
    list.store(context, SWITCHED, &kind)
}

fn remove(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut list = List::of(context, params)?;
    let at = list.place(params)?;
    let kind = list.items.remove(at).kind;
    list.store(context, REMOVED, &kind)
}
