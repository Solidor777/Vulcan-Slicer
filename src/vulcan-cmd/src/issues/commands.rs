// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that go through the issues of the plate and hide them.

use std::collections::BTreeSet;
use std::sync::Arc;

use vulcan_graph::{
    ChoiceOption, Message, ObjectId, ParamType, ParamValues, QualifiedName, Value,
    built_in_name as name,
};

use super::rows::folded;
use super::{Issue, IssueKind, IssueList, IssueSize, hidden_keys};
use crate::checks::CheckState;
use crate::command::{command_id, schema, setting};
use crate::engine::Engine;
use crate::steps::register_messages;
use crate::{
    CommandContext, CommandDef, CommandError, CommandId, IssueSort, IssueView, KeyChord, Registrar,
    RegistryError, camera, plate, slice,
};

/// The choice of a kind that shows every kind.
const ALL_KINDS: &str = "all";

const NONE: &str = "issue.none";
const ONLY_SMALL: &str = "issue.only_small";
const TOLD: &str = "issue.only_problems";
const NONE_OPEN: &str = "issue.none_open";
const GONE: &str = "issue.gone";
const NOT_CHECKED: &str = "issue.not_checked";
const CHECK_FAILED: &str = "issue.check_failed";

const TEXTS: [(&str, &str); 7] = [
    (TOLD, "See the problems in the list."),
    (NONE_OPEN, "No issue is open."),
    (NONE, "No issues."),
    (ONLY_SMALL, "Only small overhangs are left."),
    (GONE, "That issue is gone."),
    (NOT_CHECKED, "The layers are not checked yet."),
    (CHECK_FAILED, "The layers could not be checked."),
];

/// Registers the commands and their messages.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    register_messages(registrar, &TEXTS)?;
    let chord = |text| KeyChord::parse(text).expect("a built-in shortcut is valid");
    for (id, label, key, forward) in [
        ("issue.next", "Next issue", "N", true),
        ("issue.previous", "Previous issue", "Shift+N", false),
    ] {
        let command = CommandDef::new(command_id(id), label, move |context, _| {
            step(context, forward)
        });
        registrar.command(command.with_shortcut(chord(key)))?;
    }
    let key = || {
        let ty = ParamType::Text {
            multiline: false,
            max_chars: 100,
        };
        schema(vec![setting("key", "Issue", ty, None, "The issue's key.")])
    };
    let go_to = CommandDef::new(command_id("issue.go_to"), "Go to issue", go_to);
    registrar.command(go_to.with_params(key()).internal())?;
    let hide = CommandDef::new(command_id("issue.hide"), "Hide issue", hide);
    registrar.command(hide.with_params(key()).internal())?;
    let show_all = CommandDef::new(command_id("issue.show_all"), "Show all issues", show_all);
    registrar.command(show_all)?;
    let close = CommandDef::new(command_id("issue.close"), "Close issue", close);
    let none_open = QualifiedName::parse(NONE_OPEN).expect("a built-in message key is valid");
    registrar
        .command(close.with_enabled_because(|session, _| session.issue().is_some(), none_open))?;
    let on = setting("on", "On", ParamType::Bool, None, "Whether each has a row.");
    let show_small = CommandDef::new(
        command_id("issue.show_small"),
        "Show small overhangs",
        show_small,
    );
    registrar.command(show_small.with_params(schema(vec![on])).internal())?;
    let option = |id: &str, label: &str| ChoiceOption {
        id: id.to_owned(),
        label: label.to_owned(),
    };
    let kinds = std::iter::once(option(ALL_KINDS, "All"))
        .chain(IssueKind::ALL.map(|kind| option(kind.word(), kind.label())));
    let kinds = ParamType::Choice {
        options: kinds.collect(),
    };
    let kinds = setting("kind", "Kind", kinds, None, "The one kind of issue shown.");
    let show_kind = CommandDef::new(command_id("issue.show_kind"), "Show issue kind", show_kind);
    registrar.command(show_kind.with_params(schema(vec![kinds])).internal())?;
    let orders = ParamType::Choice {
        options: IssueSort::ALL
            .map(|sort| option(sort.choice_id(), sort.label()))
            .to_vec(),
    };
    let order = setting("order", "Order", orders, None, "The order of the issues.");
    let sort = CommandDef::new(command_id("issue.sort"), "Sort issues", sort);
    registrar.command(sort.with_params(schema(vec![order])).internal())
}

impl IssueKind {
    /// Every kind, in the order a list of them offers.
    pub const ALL: [IssueKind; 7] = [
        IssueKind::Island,
        IssueKind::Overhang,
        IssueKind::Trap,
        IssueKind::Cup,
        IssueKind::Bounds,
        IssueKind::Height,
        IssueKind::Empty,
    ];

    /// The kind's choice in `issue.show_kind`.
    pub fn choice_id(self) -> &'static str {
        self.word()
    }

    /// The English name of the kind, as a setting of a command offers it.
    fn label(self) -> &'static str {
        match self {
            IssueKind::Island => "Island",
            IssueKind::Overhang => "Overhang",
            IssueKind::Trap => "Resin trap",
            IssueKind::Cup => "Suction cup",
            IssueKind::Bounds => "Bounds",
            IssueKind::Height => "Height",
            IssueKind::Empty => "Empty layers",
        }
    }
}

impl IssueSort {
    /// The English name of the order, as a setting of a command offers it.
    fn label(self) -> &'static str {
        match self {
            IssueSort::Layer => "Layer",
            IssueSort::Size => "Size",
            IssueSort::Kind => "Kind",
        }
    }
}

/// A number that orders sizes: those of one unit together, the larger first.
fn size_order(size: &IssueSize) -> (u8, f64) {
    match *size {
        IssueSize::AreaMm2(value) => (0, -value),
        IssueSize::VolumeMm3(value) => (1, -value),
        IssueSize::ForceN(value) => (2, -value),
        IssueSize::LengthMm(value) => (3, -value),
        IssueSize::Layers(value) => (4, -f64::from(value)),
    }
}

impl IssueList {
    /// The issues that are not hidden and are of the kind `view` shows, in its order: what a list
    /// of them shows and what "next" and "previous" go through.
    pub fn rows(&self, view: IssueView) -> Vec<&Issue> {
        let mut rows: Vec<&Issue> = self
            .issues
            .iter()
            .filter(|issue| !issue.hidden && view.kind.is_none_or(|kind| issue.kind == kind))
            .collect();
        match view.sort {
            IssueSort::Layer => {}
            IssueSort::Size => rows.sort_by(|a, b| {
                let (a, b) = (size_order(&a.size), size_order(&b.size));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            }),
            IssueSort::Kind => rows.sort_by_key(|issue| issue.kind),
        }
        rows
    }
}

/// The choice the setting `id` of the run holds.
fn choice<'a>(params: &'a ParamValues, id: &str) -> &'a str {
    match params.get(&name(id)) {
        Some(Value::Choice(choice)) => choice,
        _ => "",
    }
}

fn show_kind(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let wanted = choice(params, "kind");
    let session = context.session();
    let kind = IssueKind::ALL
        .into_iter()
        .find(|kind| kind.word() == wanted);
    session.choose_issue_view(IssueView {
        kind,
        ..session.issue_view()
    });
    Ok(())
}

fn sort(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let wanted = choice(params, "order");
    let session = context.session();
    if let Some(sort) = IssueSort::ALL
        .into_iter()
        .find(|sort| sort.choice_id() == wanted)
    {
        session.choose_issue_view(IssueView {
            sort,
            ..session.issue_view()
        });
    }
    Ok(())
}

fn show_small(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let show_small = params.get(&name("on")) == Some(&Value::Bool(true));
    let session = context.session();
    session.choose_issue_view(IssueView {
        show_small,
        ..session.issue_view()
    });
    Ok(())
}

fn close(context: &mut CommandContext<'_>, _: &ParamValues) -> Result<(), CommandError> {
    context.session().close_issue();
    Ok(())
}

fn refused(key: &str) -> CommandError {
    CommandError::Failed(Message::parse(key).expect("a built-in message key is valid"))
}

/// Why `list`, shown as `view` says, has no issue to go to.
fn why_none(
    list: &IssueList,
    view: IssueView,
    told: &BTreeSet<(ObjectId, IssueKind)>,
) -> CommandError {
    let is_told = |issue: &Issue| {
        let model = issue.model;
        model.is_some_and(|model| told.contains(&(model, issue.kind)))
    };
    refused(match list.state {
        CheckState::Checking { .. } => NOT_CHECKED,
        CheckState::Failed => CHECK_FAILED,
        CheckState::NoPrinter => slice::NO_MACHINE,
        CheckState::NoResin => slice::NO_RESIN,
        CheckState::Ready if !list.unchecked.is_empty() => CHECK_FAILED,
        CheckState::Ready if list.rows(view).into_iter().any(is_told) => TOLD,
        CheckState::Ready if list.rows(view).into_iter().any(|issue| folded(issue, view)) => {
            ONLY_SMALL
        }
        CheckState::Ready => NONE,
    })
}

/// The place in `list` of the issue with the key the run names.
fn named(list: &IssueList, params: &ParamValues) -> Result<usize, CommandError> {
    let Some(Value::Text(key)) = params.get(&name("key")) else {
        return Err(refused(GONE));
    };
    let found = list.issues.iter().position(|issue| issue.key == *key);
    found.ok_or_else(|| refused(GONE))
}

/// Chooses `issue` and looks at it: the camera turns to it and the layer view shows the layer that
/// shows it best.
fn look_at(context: &mut CommandContext<'_>, issue: &Issue) {
    let session = context.session();
    let rows = session
        .found_issues()
        .stepped(session.issue_view(), session.found_told());
    let place = rows.iter().position(|row| row.key == issue.key);
    session.choose_issue((issue.key.clone(), place.unwrap_or(0)));
    let mut view = session.view_state().clone();
    camera::aim(&mut view, issue.at);
    if let Some(layer) = issue.layer {
        view.layer = session.layer_heights().shown(layer);
        view.layer_chosen = true;
    }
    context.set_view_state(view);
}

fn go_to(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let list = Arc::clone(context.session().found_issues());
    let index = named(&list, params)?;
    look_at(context, &list.issues[index]);
    Ok(())
}

/// Goes to the row after, or before, the chosen one of the list as it is shown, round the ends.
fn step(context: &mut CommandContext<'_>, forward: bool) -> Result<(), CommandError> {
    let session = context.session();
    let list = Arc::clone(session.found_issues());
    let rows = list.stepped(session.issue_view(), session.found_told());
    let count = rows.len();
    if count == 0 {
        return Err(why_none(&list, session.issue_view(), session.found_told()));
    }
    // The rows that "next" and "previous" count from.
    let (after, before) = match session.chosen_issue() {
        Some((key, place)) => match rows.iter().position(|issue| issue.key == *key) {
            Some(at) => (at, at),
            // An issue that is mended has left its row to the one after it.
            None => ((place + count - 1) % count, place % count),
        },
        None => (count - 1, 0),
    };
    let next = if forward {
        after + 1
    } else {
        before + count - 1
    };
    look_at(context, rows[next % count]);
    Ok(())
}

fn hide(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let list = context.session().found_issues();
    let key = list.issues[named(list, params)?].key.clone();
    let document = context.session().editor().document();
    let plate = plate::first_plate(document);
    if hidden_keys(document, plate).contains(key.as_str()) {
        return Ok(());
    }
    let held = document
        .object(plate)
        .and_then(|plate| plate.value(&name("hidden")));
    let mut keys = match held {
        Some(Value::List(keys)) => keys.clone(),
        _ => Vec::new(),
    };
    keys.push(Value::Text(key));
    context.edit(|edit| Ok(edit.set(plate, &name("hidden"), Value::List(keys))?))
}

fn show_all(context: &mut CommandContext<'_>, _: &ParamValues) -> Result<(), CommandError> {
    let plate = plate::first_plate(context.session().editor().document());
    if hidden_keys(context.session().editor().document(), plate).is_empty() {
        return Ok(());
    }
    context.edit(|edit| Ok(edit.set(plate, &name("hidden"), Value::List(Vec::new()))?))
}

impl Engine {
    /// Forgets the chosen issue when it is gone and no other has taken its place in the list.
    /// True when it did.
    pub(crate) fn forget_gone_issue(&mut self) -> bool {
        let Some((key, place)) = self.session().chosen_issue() else {
            return false;
        };
        let plate = plate::first_plate(self.session().editor().document());
        let list = self.issues(plate);
        // While the models are checked anew, the list may lack what it will hold.
        let gone = !matches!(list.state, CheckState::Checking { .. })
            && !list.issues.iter().any(|issue| issue.key == *key)
            && {
                let told = self.told(plate, &list);
                let view = self.session().issue_view();
                *place >= list.stepped(view, &told).len()
            };
        if gone {
            self.session.forget_issue();
        }
        gone
    }

    /// Gives the session the issues that the command `command` is about.
    pub(crate) fn hand_over_issues(&mut self, command: &CommandId) {
        if !command.to_string().starts_with("issue.") {
            return;
        }
        let plate = plate::first_plate(self.session().editor().document());
        let issues = self.issues(plate);
        let heights = self.layer_heights(plate);
        let told = self.told(plate, &issues);
        self.session.set_found_issues(issues, heights, told);
    }
}
