// SPDX-License-Identifier: GPL-3.0-only
//! The JSON form of the control layer: the function list a remote program reads, the reading of a
//! call's arguments into a `ControlRequest` and the writing of an answer.
//!
//! An enum with data is an object whose one key is the case in snake case; an enum without data is
//! the case's name as a string. Values are the one-key objects of `value_to_json`, such as
//! `{"mm": 25}`.

use std::path::PathBuf;

use glam::DVec3;
use serde_json::{Map, Value as Json, json};

use vulcan_geom::anchor::AnchorState;
use vulcan_graph::history_list::{HistoryRow, RowPlace};
use vulcan_graph::project::{value_from_json, value_to_json};
use vulcan_graph::scene::MODEL;
use vulcan_graph::step::PlaceFound;
use vulcan_graph::{
    Item, ItemKind, KindId, Message, Object, ObjectId, ParamDef, ParamName, ParamSchema, ParamType,
    ParamValues, Value,
};
use vulcan_profile::Profile;

use super::{
    CommandInfo, ControlAnswer, ControlError, ControlInfo, ControlRequest, FindPlace, FoundState,
    KeysAction, MouseAction, MouseButton, ObjectChanges, ObjectFilter, Place, ProjectState,
    ResultInfo, StepKindInfo, Texts, ToolInfo, WaitUntil,
};
use crate::checks::CheckState;
use crate::issues::{Issue, IssueKind, IssueList, IssueSize};
use crate::slice::{LayerTime, Measured, Refusal, SliceInfo, SliceState, TimesWay};
use crate::supports::read::{FinInfo, SupportsInfo, TipInfo};
use crate::{
    Balance, CommandId, Fix, FixAct, JobInfo, JobState, KeyChord, Modifiers, PanelId, Problem,
};
use crate::{IssueView, LayerOutline, LayerView, ListRow, PeelValue};
use vulcan_resin::checks::{LayerFigure, changes};
use vulcan_support::{EditResult, EditState, LostWhy, Maker, NoStand, Shape};

/// The wait limit used when a call gives none, in seconds.
const DEFAULT_LIMIT_S: f64 = 30.0;

/// The longest wait limit a call may give, in seconds.
const MAX_LIMIT_S: f64 = 600.0;

/// The longer side of a layer picture when a call gives none, in dots.
const DEFAULT_PICTURE_SIDE: u32 = 1024;

/// The longest side a layer picture may have, in dots.
const MAX_PICTURE_SIDE: u32 = 4096;

/// One function a remote program can call.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDef {
    /// The function's name, as `request_from_json` reads it.
    pub name: &'static str,
    /// What the function does, for a reader of the function list.
    pub description: &'static str,
    /// The JSON Schema of the function's arguments object.
    pub input_schema: Json,
}

/// The JSON Schema of a place: a window position or a named control.
fn place_schema() -> Json {
    json!({
        "type": "object",
        "description": "Either {\"at\": [x, y]} in egui points from the content's top left, or {\"control\": name}.",
        "properties": { "at": point2_schema(), "control": { "type": "string" } },
    })
}

/// The JSON Schema of a window position: two numbers.
fn point2_schema() -> Json {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 })
}

/// The JSON Schema of an object id list.
fn ids_schema() -> Json {
    json!({ "type": "array", "items": { "type": "integer", "minimum": 1 } })
}

/// The JSON Schema of a chord: text such as `Mod+Shift+Z`.
fn chord_schema() -> Json {
    json!({ "type": "string", "description": "A key chord such as Mod+Shift+Z." })
}

/// The JSON Schema of an object of parameter values.
fn params_schema() -> Json {
    json!({
        "type": "object",
        "description": "Parameter name to value, each value a one-key object such as {\"mm\": 25}.",
        "additionalProperties": { "type": "object" },
    })
}

/// Every function a remote program can call, in a fixed order.
pub fn functions() -> Vec<FunctionDef> {
    let nothing = || json!({ "type": "object", "properties": {} });
    let button = json!({ "type": "string", "enum": ["primary", "middle", "secondary"], "default": "primary" });
    let modifiers = json!({
        "type": "array",
        "items": { "type": "string", "enum": ["Mod", "Ctrl", "Alt", "Shift"] },
        "default": [],
    });
    vec![
        FunctionDef {
            name: "list_commands",
            description: "Lists every command with its label, parameters, shortcut, whether it can run now and whether it is a job.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "list_step_kinds",
            description: "Lists the kinds of steps with their settings. The command step.add adds a step of a kind that can be added, and step.set changes a setting. A setting of type ref is wired with graph.connect.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "run_command",
            description: "Runs a command. The answer names the undo step and the objects added, changed and removed. A command that is a job goes on after the answer, which gives its number as job: wait for it with wait {\"until\": {\"job_done\": number}} and read how it ended with list_jobs.",
            input_schema: json!({
                "type": "object",
                "properties": { "command": { "type": "string" }, "params": params_schema() },
                "required": ["command"],
            }),
        },
        FunctionDef {
            name: "list_tools",
            description: "Lists the tool modes with their options and whether each is on.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "set_tool",
            description: "Turns a tool mode on or off. A mode of which one is always on cannot be turned off: the call is refused; turn another one on instead.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "tool": { "type": "string" },
                    "on": { "type": "boolean" },
                    "options": params_schema(),
                },
                "required": ["tool", "on"],
            }),
        },
        FunctionDef {
            name: "read_project",
            description: "Reads the project, its objects, the selection, the tool or 3D view mode that is on, the open dialog, the shown steps, the template steps, the crashed runs and the problems.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "objects": {
                        "description": "\"all\", {\"kind\": id} or {\"ids\": [...]}; default \"all\".",
                        "default": "all",
                    },
                },
            }),
        },
        FunctionDef {
            name: "select",
            description: "Replaces the selection.",
            input_schema: json!({
                "type": "object",
                "properties": { "objects": ids_schema() },
                "required": ["objects"],
            }),
        },
        FunctionDef {
            name: "list_controls",
            description: "Lists the named controls the interface shows now, with their rectangles.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "mouse",
            description: "Simulates mouse input through the interface: one of move, press, release, click, double_click, drag or wheel.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "move": place_schema(),
                    "press": place_schema(),
                    "release": place_schema(),
                    "click": place_schema(),
                    "double_click": place_schema(),
                    "drag": {
                        "type": "object",
                        "properties": {
                            "points": { "type": "array", "items": point2_schema(), "minItems": 2 },
                        },
                        "required": ["points"],
                    },
                    "wheel": {
                        "description": "A place plus \"by\": [horizontal, vertical] in egui points.",
                        "type": "object",
                        "properties": {
                            "at": point2_schema(),
                            "control": { "type": "string" },
                            "by": point2_schema(),
                        },
                        "required": ["by"],
                    },
                    "button": button,
                    "modifiers": modifiers,
                },
            }),
        },
        FunctionDef {
            name: "keys",
            description: "Simulates keyboard input: press, down or up a chord, or type text.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "press": chord_schema(),
                    "down": chord_schema(),
                    "up": chord_schema(),
                    "type": { "type": "string" },
                },
            }),
        },
        FunctionDef {
            name: "find_point",
            description: "Finds where a point of the world or a graph node shows in the window.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "world": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "node": { "type": "integer", "minimum": 1 },
                },
            }),
        },
        FunctionDef {
            name: "picture",
            description: "Takes a picture of the window, or of one panel.",
            input_schema: json!({ "type": "object", "properties": { "panel": { "type": "string" } } }),
        },
        FunctionDef {
            name: "wait",
            description: "Waits until input is drawn, the steps are ready, a job is done, or some seconds have passed, up to a limit.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "until": {
                        "description": "\"input_drawn\", \"steps_ready\", {\"job_done\": n} or {\"seconds\": n}.",
                    },
                    "limit_s": { "type": "number", "exclusiveMinimum": 0, "maximum": MAX_LIMIT_S, "default": DEFAULT_LIMIT_S },
                },
                "required": ["until"],
            }),
        },
        FunctionDef {
            name: "list_jobs",
            description: "Lists the running jobs and the last ended ones, with their progress and parts.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "cancel_job",
            description: "Cancels a running job.",
            input_schema: json!({
                "type": "object",
                "properties": { "job": { "type": "integer", "minimum": 1 } },
                "required": ["job"],
            }),
        },
        FunctionDef {
            name: "read_history",
            description: "Reads the history list with every branch open.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "read_result",
            description: "Reads the size in mm, triangle count, facts, time in ms, warnings and error of a model's result, and whether it is up to date.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "model": { "type": "integer", "minimum": 1 },
                    "step": { "type": "integer", "minimum": 1 },
                },
                "required": ["model"],
            }),
        },
        FunctionDef {
            name: "read_profiles",
            description: "Reads the saved and built-in profiles of machines and resins, each as its profile file.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "read_themes",
            description: "Reads the chosen theme and every theme of the window: its name, whether it is a stock theme, its base, the colour of every role as #rrggbb, and the roles that differ from the base. The theme.* commands change them.",
            input_schema: nothing(),
        },
        FunctionDef {
            name: "read_slice",
            description: "Reads where the slice of a plate stands, how many layers it has, print time in seconds (with at_least when the printer's own moves are not in it), resin in ml, weight in g, price (null unless the resin has a price per litre), peel (the layer that pulls hardest, its force_n, the layers over the limit and limit_n, both null or empty where the printer states none), the ending of the machine's print files, left_out (the resin settings they write with another value, or add to another one), not_used (the resin settings they have no place for, which the window does not show; they can still be set), tried (whether files for this printer have been compared with those of another program; false means they are untested), why it cannot be sliced or saved, and repaired: the specks removed, gaps closed and empty layers left out by the layer fixes of the last slice, with the first layer they changed. view says how the layer picture shows a layer: compare, compare_layers, outlines, filter, turned, flipped, rulers, map and measuring. With figures, each layer of that slice, from the lowest, has its area_mm2, its pull_n, its area_percent and shift_mm against the layer below, its risk, and its time_s and exposure_s (null for a layer left out of the file; empty while a resin value is missing), and growth lists the layers that grow suddenly. pictures lists the width and height of each picture the print file of the last slice carries. times, which goes with the slice when there is one, has way (how the printer's files give parts of a layer different times: one, again, second or grey), exposures (the exposures of a normal layer in the order they are lit, each with its seconds, whether it lights supports and the models it lights; the seconds of the first are how long it lasts; with again or second those of a later one are what it adds to the ones before it, so a part it lights is lit for their sum; with grey a layer is lit once, the first entry is that exposure and each after it a whole shorter time with the parts drawn darker to get it) and lost (the models whose own time the printer cannot give them: they get the resin's, or one that comes out the same as another part's). lost is about the plate as it is now, also when the rest of times is about an older slice. Where the supports' own time comes out the same as another's, the settings the files cannot hold name support_exposure. figures also has added_s, per layer the seconds each later exposure adds, left out when no layer has one.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "plate": { "type": "integer", "minimum": 1 },
                    "figures": { "type": "boolean", "default": false },
                },
            }),
        },
        FunctionDef {
            name: "read_layer",
            description: "Draws one layer of a plate as a grey PNG picture, from the slice when there is one. Layers are counted from 0; a layer above the top gives the top one.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "plate": { "type": "integer", "minimum": 1 },
                    "layer": { "type": "integer", "minimum": 0 },
                    "longest_side": { "type": "integer", "minimum": 1, "maximum": MAX_PICTURE_SIDE, "default": DEFAULT_PICTURE_SIDE },
                    "exposure": { "type": "integer", "minimum": 0, "description": "One exposure of the layer, 0 for the first. Leave out for all together." },
                },
                "required": ["layer"],
            }),
        },
        FunctionDef {
            name: "measure_layer",
            description: "Measures on a layer of a plate, from the slice when there is one: with to, the distance in mm between from and to (distance_mm); without it, the width in mm of the wall at from (wall_mm, null where nothing cures). Places are [x, y] in mm on the plate as it is seen from above, from its front left corner. Layers are counted from 0; a layer above the top gives the top one.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "plate": { "type": "integer", "minimum": 1 },
                    "layer": { "type": "integer", "minimum": 0 },
                    "from": point2_schema(),
                    "to": point2_schema(),
                },
                "required": ["layer", "from"],
            }),
        },
        FunctionDef {
            name: "read_print_picture",
            description: "Takes one of the pictures of the plate that the print file of the last slice carries, as a PNG. read_slice lists their sizes; picture counts from 0.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "plate": { "type": "integer", "minimum": 1 },
                    "picture": { "type": "integer", "minimum": 0, "default": 0 },
                },
            }),
        },
        FunctionDef {
            name: "read_all_layers",
            description: "Takes the picture of all layers of the last slice as a grey PNG of the plate from above: brighter is cured in more layers.",
            input_schema: json!({
                "type": "object",
                "properties": { "plate": { "type": "integer", "minimum": 1 } },
            }),
        },
        FunctionDef {
            name: "read_issues",
            description: "Reads all that can spoil the print of a plate: islands, overhangs, resin traps, suction cups, models against the edge of the screen or above the printer's height, and empty layers. issues holds every issue, the hidden ones too. Each issue has a key for issue.go_to and issue.hide, its kind, its model, its first and last layer counted from 0 (null for a model against the edge, and for one above the printer's height without a resin), a place in mm, its size, whether it is hidden or strong, and what mends it as commands to run. rows is the list of what is wrong as it is shown, from the top: {problem} for something wrong with the project, a model or a step, with its text and what mends it; {issue: key} for one issue; and last {small: [keys]}, the one row of the overhangs under 1 mm2. issue.next and issue.previous go through the issue rows of the first plate in this order. An issue that a problem of its model tells of and mends has no row. kind and order say which issues have rows and in what order, the strong ones always first; issue.show_kind and issue.sort set them, and rows holds the problems whatever kind is chosen. show_small says whether the small overhangs are opened, each in a row of its own; issue.show_small sets it, and the kind overhang opens them too. The state says whether the checks are done: ready, checking, failed, no_printer or no_resin. unchecked lists the models left out because a step of theirs failed. balance says where the weight falls of the model on the plate that is nearest to tipping or furthest past it, each model judged with those attached to it: model, middle in mm, contact as two corners of the box round what touches the plate, and stable; null until the models are weighed, or where none reaches the plate. Without a resin the layers of a model without supports are not checked.",
            input_schema: json!({
                "type": "object",
                "properties": { "plate": { "type": "integer", "minimum": 1 } },
            }),
        },
        FunctionDef {
            name: "find_spot",
            description: "Finds the spot that a ray in world millimetres meets first on a model, as the value a support command takes, or null where it meets none.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "model": { "type": "integer", "minimum": 1 },
                    "from": point3_schema(),
                    "direction": point3_schema(),
                },
                "required": ["model", "from", "direction"],
            }),
        },
        FunctionDef {
            name: "read_supports",
            description: "Reads the supports of a model after a step, or after its last step: their number, trees, volume in ml and types, the number of fins, what each rule of a Supports step did, how each hand edit of an Edit supports step fared and, with with_tips, every tip and every fin.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "model": { "type": "integer", "minimum": 1 },
                    "step": { "type": "integer", "minimum": 1 },
                    "with_tips": { "type": "boolean", "default": false },
                },
                "required": ["model"],
            }),
        },
    ]
}

/// The JSON Schema of a point or a direction in space: three numbers.
fn point3_schema() -> Json {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 })
}

/// The arguments object of one call, read member by member.
struct Args<'a> {
    /// The function's name, for error text.
    function: &'a str,
    /// The members not yet read.
    members: Map<String, Json>,
}

impl<'a> Args<'a> {
    /// The arguments of `function`; `json` must be an object.
    fn new(function: &'a str, json: &Json) -> Result<Args<'a>, ControlError> {
        let members = json
            .as_object()
            .ok_or_else(|| bad(function, "arguments", "must be an object"))?
            .clone();
        Ok(Args { function, members })
    }

    /// Removes and returns the member `key`.
    fn take(&mut self, key: &str) -> Option<Json> {
        self.members.remove(key)
    }

    /// Removes and returns the one member among `keys` that is present. Zero or several present
    /// is a bad request naming the choices.
    fn take_one_of(&mut self, keys: &[&'static str]) -> Result<(&'static str, Json), ControlError> {
        let present: Vec<&'static str> = keys
            .iter()
            .copied()
            .filter(|key| self.members.contains_key(*key))
            .collect();
        match present.as_slice() {
            [key] => Ok((*key, self.members.remove(*key).unwrap_or(Json::Null))),
            _ => Err(bad(
                self.function,
                &keys.join(" or "),
                "needs exactly one of these",
            )),
        }
    }

    /// A bad request about `field` of this function.
    fn bad(&self, field: &str, why: &str) -> ControlError {
        bad(self.function, field, why)
    }

    /// Succeeds when every member was read; otherwise names the first one left over.
    fn finish(self) -> Result<(), ControlError> {
        match self.members.keys().next() {
            None => Ok(()),
            Some(key) => Err(bad(self.function, key, "is not a field of this function")),
        }
    }
}

/// A bad request about the field of the function.
fn bad(function: &str, field: &str, why: &str) -> ControlError {
    ControlError::BadRequest(format!("{function}: '{field}' {why}"))
}

/// Reads a list of three numbers.
fn point3(function: &str, field: &str, json: &Json) -> Result<[f64; 3], ControlError> {
    match json.as_array().map(Vec::as_slice) {
        Some([x, y, z]) => match (x.as_f64(), y.as_f64(), z.as_f64()) {
            (Some(x), Some(y), Some(z)) => Ok([x, y, z]),
            _ => Err(bad(function, field, "must hold numbers")),
        },
        _ => Err(bad(function, field, "must be a list of three numbers")),
    }
}

/// Reads a list of two numbers.
fn point2(function: &str, field: &str, json: &Json) -> Result<[f64; 2], ControlError> {
    match json.as_array().map(Vec::as_slice) {
        Some([x, y]) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => Ok([x, y]),
            _ => Err(bad(function, field, "must hold numbers")),
        },
        _ => Err(bad(function, field, "must be a list of two numbers")),
    }
}

/// Reads an object id.
fn object_id(function: &str, field: &str, json: &Json) -> Result<ObjectId, ControlError> {
    json.as_u64()
        .and_then(ObjectId::from_raw)
        .ok_or_else(|| bad(function, field, "must be a whole number above zero"))
}

/// Reads a list of object ids.
fn object_ids(function: &str, field: &str, json: &Json) -> Result<Vec<ObjectId>, ControlError> {
    json.as_array()
        .ok_or_else(|| bad(function, field, "must be a list of object ids"))?
        .iter()
        .map(|id| object_id(function, field, id))
        .collect()
}

/// Reads text.
fn text(function: &str, field: &str, json: &Json) -> Result<String, ControlError> {
    json.as_str()
        .map(str::to_owned)
        .ok_or_else(|| bad(function, field, "must be text"))
}

/// Reads an object of parameter values.
fn param_values(function: &str, field: &str, json: &Json) -> Result<ParamValues, ControlError> {
    let members = json
        .as_object()
        .ok_or_else(|| bad(function, field, "must be an object"))?;
    let mut values = ParamValues::new();
    for (name, value) in members {
        let at = format!("{field}.{name}");
        let key = ParamName::new(name).map_err(|error| bad(function, &at, &error.to_string()))?;
        let value = value_from_json(value).ok_or_else(|| bad(function, &at, VALUE_FORM))?;
        values.insert(key, value);
    }
    Ok(values)
}

/// What a parameter value that cannot be read is told: values name their type.
const VALUE_FORM: &str = "must be a one-key object naming its type, such as {\"mm\": 25}, \
                          or {\"list\": [{\"path\": \"part.stl\"}]} for a list of files";

/// Reads a place from the members, which hold either "at" or "control" and `extra` other members.
fn place(
    function: &str,
    field: &str,
    members: &Map<String, Json>,
    extra: usize,
) -> Result<Place, ControlError> {
    match (
        members.get("at"),
        members.get("control"),
        members.len() == 1 + extra,
    ) {
        (Some(at), None, true) => Ok(Place::At(point2(function, field, at)?)),
        (None, Some(name), true) => Ok(Place::Control(text(function, field, name)?)),
        _ => Err(bad(function, field, "needs exactly one of at and control")),
    }
}

/// Reads a mouse button name.
fn button(function: &str, json: &Json) -> Result<MouseButton, ControlError> {
    match json.as_str() {
        Some("primary") => Ok(MouseButton::Primary),
        Some("middle") => Ok(MouseButton::Middle),
        Some("secondary") => Ok(MouseButton::Secondary),
        _ => Err(bad(
            function,
            "button",
            "must be primary, middle or secondary",
        )),
    }
}

/// Reads a list of modifier names.
fn modifiers(function: &str, json: &Json) -> Result<Modifiers, ControlError> {
    let names = json
        .as_array()
        .ok_or_else(|| bad(function, "modifiers", "must be a list of names"))?;
    let mut held = Modifiers::default();
    for name in names {
        let name = name.as_str().map(str::to_ascii_lowercase);
        match name.as_deref() {
            Some("mod") => held.command = true,
            Some("ctrl") => held.control = true,
            Some("alt") => held.alt = true,
            Some("shift") => held.shift = true,
            _ => {
                return Err(bad(
                    function,
                    "modifiers",
                    "may hold Mod, Ctrl, Alt and Shift",
                ));
            }
        }
    }
    Ok(held)
}

/// Reads a key chord from its text.
fn chord(function: &str, field: &str, json: &Json) -> Result<KeyChord, ControlError> {
    KeyChord::parse(&text(function, field, json)?)
        .map_err(|error| bad(function, field, &error.to_string()))
}

/// Reads the mouse function.
fn mouse(mut args: Args<'_>) -> Result<ControlRequest, ControlError> {
    let button = match args.take("button") {
        None => MouseButton::Primary,
        Some(json) => button(args.function, &json)?,
    };
    let held = match args.take("modifiers") {
        None => Modifiers::default(),
        Some(json) => modifiers(args.function, &json)?,
    };
    let actions = [
        "move",
        "press",
        "release",
        "click",
        "double_click",
        "drag",
        "wheel",
    ];
    let (name, payload) = args.take_one_of(&actions)?;
    let members = payload
        .as_object()
        .ok_or_else(|| args.bad(name, "must be an object"))?;
    let function = args.function;
    let action = match name {
        "move" => MouseAction::Move(place(function, name, members, 0)?),
        "press" => MouseAction::Press(place(function, name, members, 0)?, button),
        "release" => MouseAction::Release(place(function, name, members, 0)?, button),
        "click" => MouseAction::Click(place(function, name, members, 0)?, button),
        "double_click" => MouseAction::DoubleClick(place(function, name, members, 0)?, button),
        "drag" => {
            let points = members
                .get("points")
                .and_then(Json::as_array)
                .filter(|points| members.len() == 1 && points.len() >= 2)
                .ok_or_else(|| args.bad(name, "needs points, a list of at least two positions"))?;
            let points = points
                .iter()
                .map(|point| point2(function, "drag.points", point))
                .collect::<Result<_, _>>()?;
            MouseAction::Drag { points, button }
        }
        _ => {
            let by = members
                .get("by")
                .ok_or_else(|| args.bad(name, "needs by"))?;
            MouseAction::Wheel {
                at: place(function, name, members, 1)?,
                by: point2(function, "wheel.by", by)?,
            }
        }
    };
    args.finish()?;
    Ok(ControlRequest::Mouse {
        action,
        modifiers: held,
    })
}

/// Reads the keys function.
fn keys(mut args: Args<'_>) -> Result<ControlRequest, ControlError> {
    let (name, payload) = args.take_one_of(&["press", "down", "up", "type"])?;
    let function = args.function;
    let action = match name {
        "press" => KeysAction::Press(chord(function, name, &payload)?),
        "down" => KeysAction::Down(chord(function, name, &payload)?),
        "up" => KeysAction::Up(chord(function, name, &payload)?),
        _ => KeysAction::Type(text(function, name, &payload)?),
    };
    args.finish()?;
    Ok(ControlRequest::Keys(action))
}

/// Reads the find_point function.
fn find_point(mut args: Args<'_>) -> Result<ControlRequest, ControlError> {
    let (name, payload) = args.take_one_of(&["world", "node"])?;
    let function = args.function;
    let place = match name {
        "world" => FindPlace::World(point3(function, name, &payload)?),
        _ => FindPlace::Node(object_id(function, name, &payload)?),
    };
    args.finish()?;
    Ok(ControlRequest::FindPoint(place))
}

/// Reads the wait function.
fn wait(mut args: Args<'_>) -> Result<ControlRequest, ControlError> {
    let until = args
        .take("until")
        .ok_or_else(|| args.bad("until", "is required"))?;
    let until = match &until {
        Json::String(name) if name == "input_drawn" => WaitUntil::InputDrawn,
        Json::String(name) if name == "steps_ready" => WaitUntil::StepsReady,
        Json::Object(members) if members.len() == 1 && members.contains_key("job_done") => {
            match members.get("job_done").and_then(Json::as_u64) {
                Some(job) => WaitUntil::JobDone(job),
                None => return Err(args.bad("until", "needs job_done, a whole number")),
            }
        }
        Json::Object(members) if members.len() == 1 => {
            match members.get("seconds").and_then(Json::as_f64) {
                Some(seconds) if (0.0..=MAX_LIMIT_S).contains(&seconds) => {
                    WaitUntil::Seconds(seconds)
                }
                _ => return Err(args.bad("until", "needs seconds, from 0 to 600")),
            }
        }
        _ => {
            return Err(args.bad(
                "until",
                "must be input_drawn, steps_ready, {\"job_done\": n} or {\"seconds\": n}",
            ));
        }
    };
    let limit_s = match args.take("limit_s") {
        None => DEFAULT_LIMIT_S,
        Some(json) => match json.as_f64() {
            Some(limit) if limit > 0.0 && limit <= MAX_LIMIT_S => limit,
            _ => return Err(args.bad("limit_s", "must be above 0 and at most 600")),
        },
    };
    args.finish()?;
    Ok(ControlRequest::Wait { until, limit_s })
}

/// Reads the arguments of the call to the function into a request.
pub fn request_from_json(function: &str, arguments: &Json) -> Result<ControlRequest, ControlError> {
    let mut args = Args::new(function, arguments)?;
    let request = match function {
        "list_commands" => ControlRequest::ListCommands,
        "list_step_kinds" => ControlRequest::ListStepKinds,
        "list_tools" => ControlRequest::ListTools,
        "list_controls" => ControlRequest::ListControls,
        "list_jobs" => ControlRequest::ListJobs,
        "read_profiles" => ControlRequest::ReadProfiles,
        "read_themes" => ControlRequest::ReadThemes,
        "read_slice" => ControlRequest::ReadSlice {
            plate: plate(&mut args)?,
            figures: match args.take("figures") {
                None => false,
                Some(json) => json
                    .as_bool()
                    .ok_or_else(|| args.bad("figures", "must be true or false"))?,
            },
        },
        "read_layer" => {
            let layer = args
                .take("layer")
                .and_then(|json| json.as_u64())
                .and_then(|layer| u32::try_from(layer).ok())
                .ok_or_else(|| args.bad("layer", "needs a whole number"))?;
            let longest_side = match args.take("longest_side") {
                None => DEFAULT_PICTURE_SIDE,
                Some(json) => json
                    .as_u64()
                    .and_then(|side| u32::try_from(side).ok())
                    .filter(|side| (1..=MAX_PICTURE_SIDE).contains(side))
                    .ok_or_else(|| args.bad("longest_side", "must be from 1 to 4096"))?,
            };
            let exposure = match args.take("exposure") {
                None => None,
                Some(json) => Some(
                    json.as_u64()
                        .and_then(|exposure| u32::try_from(exposure).ok())
                        .ok_or_else(|| args.bad("exposure", "needs a whole number"))?,
                ),
            };
            ControlRequest::ReadLayer {
                plate: plate(&mut args)?,
                layer,
                longest_side,
                exposure,
            }
        }
        "read_history" => ControlRequest::ReadHistory,
        "cancel_job" => ControlRequest::CancelJob {
            job: args
                .take("job")
                .and_then(|json| json.as_u64())
                .ok_or_else(|| args.bad("job", "needs a whole number"))?,
        },
        "read_result" => {
            let model = args
                .take("model")
                .ok_or_else(|| args.bad("model", "is required"))?;
            let step = match args.take("step") {
                None => None,
                Some(json) => Some(object_id(function, "step", &json)?),
            };
            ControlRequest::ReadResult {
                model: object_id(function, "model", &model)?,
                step,
            }
        }
        "measure_layer" => {
            let layer = args
                .take("layer")
                .and_then(|json| json.as_u64())
                .and_then(|layer| u32::try_from(layer).ok())
                .ok_or_else(|| args.bad("layer", "needs a whole number"))?;
            let from = args
                .take("from")
                .ok_or_else(|| args.bad("from", "is required"))?;
            let to = args
                .take("to")
                .map(|json| point2(function, "to", &json))
                .transpose()?;
            ControlRequest::MeasureLayer {
                plate: plate(&mut args)?,
                layer,
                from: point2(function, "from", &from)?,
                to,
            }
        }
        "read_print_picture" => {
            let picture = match args.take("picture") {
                None => 0,
                Some(json) => json
                    .as_u64()
                    .and_then(|picture| u32::try_from(picture).ok())
                    .ok_or_else(|| args.bad("picture", "needs a whole number"))?,
            };
            ControlRequest::ReadPrintPicture {
                plate: plate(&mut args)?,
                picture,
            }
        }
        "read_all_layers" => ControlRequest::ReadAllLayers {
            plate: plate(&mut args)?,
        },
        "read_issues" => {
            let plate = match args.take("plate") {
                None => None,
                Some(json) => Some(object_id(function, "plate", &json)?),
            };
            ControlRequest::ReadIssues { plate }
        }
        "find_spot" => {
            let model = args
                .take("model")
                .ok_or_else(|| args.bad("model", "is required"))?;
            let mut ray = |field| {
                let json = args
                    .take(field)
                    .ok_or_else(|| args.bad(field, "is required"))?;
                point3(function, field, &json)
            };
            let (from, direction) = (ray("from")?, ray("direction")?);
            ControlRequest::FindSpot {
                model: object_id(function, "model", &model)?,
                from: DVec3::from_array(from),
                direction: DVec3::from_array(direction),
            }
        }
        "read_supports" => {
            let model = args
                .take("model")
                .ok_or_else(|| args.bad("model", "is required"))?;
            let step = match args.take("step") {
                None => None,
                Some(json) => Some(object_id(function, "step", &json)?),
            };
            let with_tips = match args.take("with_tips") {
                None => false,
                Some(json) => json
                    .as_bool()
                    .ok_or_else(|| args.bad("with_tips", "must be true or false"))?,
            };
            ControlRequest::ReadSupports {
                model: object_id(function, "model", &model)?,
                step,
                with_tips,
            }
        }
        "run_command" => {
            let command = args
                .take("command")
                .ok_or_else(|| args.bad("command", "is required"))?;
            let command = CommandId::parse(&text(function, "command", &command)?)
                .map_err(|error| args.bad("command", &error.to_string()))?;
            let params = match args.take("params") {
                None => ParamValues::new(),
                Some(json) => param_values(function, "params", &json)?,
            };
            ControlRequest::RunCommand { command, params }
        }
        "set_tool" => {
            let tool = args
                .take("tool")
                .ok_or_else(|| args.bad("tool", "is required"))?;
            let on = args
                .take("on")
                .ok_or_else(|| args.bad("on", "is required"))?;
            let options = match args.take("options") {
                None => ParamValues::new(),
                Some(json) => param_values(function, "options", &json)?,
            };
            ControlRequest::SetTool {
                tool: text(function, "tool", &tool)?,
                on: on
                    .as_bool()
                    .ok_or_else(|| args.bad("on", "must be true or false"))?,
                options,
            }
        }
        "read_project" => ControlRequest::ReadProject {
            objects: match args.take("objects") {
                None => ObjectFilter::All,
                Some(json) => object_filter(function, &json)?,
            },
        },
        "select" => {
            let objects = args
                .take("objects")
                .ok_or_else(|| args.bad("objects", "is required"))?;
            ControlRequest::Select {
                objects: object_ids(function, "objects", &objects)?,
            }
        }
        "mouse" => return mouse(args),
        "keys" => return keys(args),
        "find_point" => return find_point(args),
        "picture" => ControlRequest::Picture {
            panel: match args.take("panel") {
                None => None,
                Some(json) => Some(
                    PanelId::parse(&text(function, "panel", &json)?)
                        .map_err(|error| args.bad("panel", &error.to_string()))?,
                ),
            },
        },
        "wait" => return wait(args),
        _ => return Err(ControlError::UnknownFunction(function.to_owned())),
    };
    args.finish()?;
    Ok(request)
}

/// Reads the plate a call names, if it names one.
fn plate(args: &mut Args<'_>) -> Result<Option<ObjectId>, ControlError> {
    args.take("plate")
        .map(|json| object_id(args.function, "plate", &json))
        .transpose()
}

/// Reads an object filter: "all", {"kind": id} or {"ids": [...]}.
fn object_filter(function: &str, json: &Json) -> Result<ObjectFilter, ControlError> {
    let wrong = || {
        bad(
            function,
            "objects",
            "must be all, {\"kind\": id} or {\"ids\": [...]}",
        )
    };
    match json {
        Json::String(name) if name == "all" => Ok(ObjectFilter::All),
        Json::Object(members) if members.len() == 1 => match members.iter().next() {
            Some((key, value)) if key == "kind" => {
                let kind = KindId::parse(&text(function, "objects.kind", value)?)
                    .map_err(|error| bad(function, "objects.kind", &error.to_string()))?;
                Ok(ObjectFilter::Kind(kind))
            }
            Some((key, value)) if key == "ids" => Ok(ObjectFilter::Ids(object_ids(
                function,
                "objects.ids",
                value,
            )?)),
            _ => Err(wrong()),
        },
        _ => Err(wrong()),
    }
}

/// The type tag of a parameter type: the `Value::type_name` token of its values, or "any" for the
/// type that takes every form.
fn type_tag(ty: &ParamType) -> &'static str {
    ty.value_type_name().unwrap_or("any")
}

/// A value of this type with zero, empty or the first choice as its content, whose JSON form shows
/// a caller how to write one. A mesh is named by its content and the any-type takes every form, so
/// neither has a sample.
fn sample_value(ty: &ParamType) -> Option<Value> {
    Some(match ty {
        ParamType::Bool => Value::Bool(false),
        ParamType::Int { .. } => Value::Int(0),
        ParamType::Number { unit, .. } => Value::Number {
            value: 0.0,
            unit: *unit,
        },
        ParamType::Text { .. } => Value::Text(String::new()),
        ParamType::Choice { options } => Value::Choice(options.first()?.id.clone()),
        ParamType::Point3 => Value::Point3(DVec3::ZERO),
        ParamType::Rotation => Value::Rotation(DVec3::ZERO),
        ParamType::Ref { .. } => Value::Ref(ObjectId::from_raw(1)),
        ParamType::RefList { .. } => Value::RefList(ObjectId::from_raw(1).into_iter().collect()),
        ParamType::FilePath { .. } => Value::Path(PathBuf::new()),
        ParamType::List { item, .. } => Value::List(vec![sample_value(item)?]),
        ParamType::Items { kinds, .. } => Value::Items(vec![sample_item(kinds.first()?)?]),
        ParamType::Spot => Value::Spot {
            at: DVec3::ZERO,
            facing: DVec3::NEG_Z,
            origin: 0,
        },
        ParamType::Mesh | ParamType::Any => return None,
    })
}

/// An item of `kind`, numbered 1 and switched on, with a sample value for every setting.
fn sample_item(kind: &ItemKind) -> Option<Item> {
    let values = kind
        .params
        .defs()
        .iter()
        .map(|def| Some((def.name.clone(), sample_value(&def.ty)?)))
        .collect::<Option<_>>()?;
    Some(Item {
        number: 1,
        kind: kind.id.clone(),
        on: true,
        values,
    })
}

/// A parameter as JSON: its name, help text, type tag, unit symbol (left out for a plain number),
/// range, default, choices, the kinds of object a ref names (empty for any), whether a ref may be
/// empty, the kinds of item a list of items holds with the settings of each, and the `write` form
/// a value of it is written in.
fn param_json(def: &ParamDef) -> Json {
    let mut out = Map::new();
    out.insert("name".into(), json!(def.name.as_str()));
    out.insert("help".into(), json!(def.help));
    out.insert("type".into(), json!(type_tag(&def.ty)));
    match &def.ty {
        ParamType::Int { min, max } => {
            out.insert("min".into(), json!(min));
            out.insert("max".into(), json!(max));
        }
        ParamType::Number { unit, min, max } => {
            if !unit.symbol().is_empty() {
                out.insert("unit".into(), json!(unit.symbol()));
            }
            out.insert("min".into(), json!(min));
            out.insert("max".into(), json!(max));
        }
        ParamType::Text { max_chars, .. } => {
            out.insert("max_chars".into(), json!(max_chars));
        }
        ParamType::Choice { options } => {
            let choices: Vec<Json> = options
                .iter()
                .map(|option| json!({ "id": option.id, "label": option.label }))
                .collect();
            out.insert("choices".into(), Json::Array(choices));
        }
        ParamType::List {
            item,
            min_len,
            max_len,
        } => {
            out.insert("item".into(), json!(type_tag(item)));
            out.insert("min_len".into(), json!(min_len));
            out.insert("max_len".into(), json!(max_len));
        }
        ParamType::Items { kinds, max_len } => {
            let kinds: Vec<Json> = kinds
                .iter()
                .map(|kind| {
                    json!({
                        "id": kind.id.as_str(),
                        "label": kind.label,
                        "settings": params_json(&kind.params),
                    })
                })
                .collect();
            out.insert("kinds".into(), Json::Array(kinds));
            out.insert("max_len".into(), json!(max_len));
        }
        ParamType::Ref { kinds, optional } => {
            out.insert("kinds".into(), kinds_json(kinds));
            out.insert("optional".into(), json!(optional));
        }
        ParamType::RefList { kinds } => {
            out.insert("kinds".into(), kinds_json(kinds));
        }
        _ => {}
    }
    if let Some(sample) = sample_value(&def.ty) {
        out.insert("write".into(), value_to_json(&sample));
    }
    out.insert(
        "default".into(),
        def.default.as_ref().map_or(Json::Null, value_to_json),
    );
    Json::Object(out)
}

/// The kinds a ref may name as JSON.
fn kinds_json(kinds: &[KindId]) -> Json {
    Json::Array(kinds.iter().map(|kind| json!(kind.to_string())).collect())
}

/// A kind of step as JSON.
fn step_kind_json(kind: &StepKindInfo) -> Json {
    json!({
        "id": kind.id,
        "label": kind.label,
        "can_add": kind.can_add,
        "settings": kind.settings.iter().map(param_json).collect::<Vec<_>>(),
    })
}

/// The parameters of a schema as JSON.
fn params_json(params: &ParamSchema) -> Json {
    Json::Array(params.defs().iter().map(param_json).collect())
}

/// A list of object ids as JSON.
fn ids_json(ids: &[ObjectId]) -> Json {
    Json::Array(ids.iter().map(|id| json!(id.raw())).collect())
}

/// Object changes as JSON.
fn changes_json(changes: &ObjectChanges) -> Json {
    json!({
        "added": ids_json(&changes.added),
        "changed": ids_json(&changes.changed),
        "removed": ids_json(&changes.removed),
    })
}

/// An object as JSON: its id, kind and values.
fn object_json(object: &Object) -> Json {
    let values: Map<String, Json> = object
        .values()
        .iter()
        .map(|(name, value)| (name.to_string(), value_to_json(value)))
        .collect();
    json!({ "id": object.id().raw(), "kind": object.kind().to_string(), "values": values })
}

/// A command as JSON.
fn command_json(command: &CommandInfo) -> Json {
    json!({
        "id": command.id,
        "label": command.label,
        "params": params_json(&command.params),
        "shortcut": command.shortcut,
        "can_run": command.can_run,
        "reason": command.reason,
        "job": command.job,
    })
}

/// A tool mode as JSON.
fn tool_json(tool: &ToolInfo) -> Json {
    json!({
        "id": tool.id,
        "label": tool.label,
        "options": params_json(&tool.options),
        "on": tool.on,
    })
}

/// A control as JSON.
fn control_json(control: &ControlInfo) -> Json {
    json!({
        "name": control.name,
        "kind": control.kind,
        "rect": control.rect,
        "enabled": control.enabled,
        "checked": control.checked,
    })
}

/// A project state as JSON.
fn state_json(state: &ProjectState) -> Json {
    let project = &state.project;
    json!({
        "project": {
            "name": project.name,
            "path": project.path.as_ref().map(|path| path.to_string_lossy()),
            "modified": project.modified,
        },
        "objects": state
            .objects
            .iter()
            .map(|object| {
                let mut json = object_json(object);
                if object.kind().to_string() == MODEL {
                    let id = object.id();
                    json["tool"] = state.tools.contains(&id).into();
                    json["attached_to"] = state.attached.get(&id).map(|to| to.raw()).into();
                }
                json
            })
            .collect::<Vec<_>>(),
        "selection": ids_json(&state.selection),
        "status": state.status,
        "shown": state
            .shown
            .iter()
            .map(|(model, step)| json!({ "model": model.raw(), "step": step.raw() }))
            .collect::<Vec<_>>(),
        "templates": state.templates.iter().map(|step| step.raw()).collect::<Vec<_>>(),
        "crashed": state
            .crashed
            .iter()
            .map(|run| json!({ "id": run.id, "project": run.project, "time_ms": run.time_ms }))
            .collect::<Vec<_>>(),
        "problems": state
            .problems
            .iter()
            .map(|problem| problem_json(problem, &state.texts))
            .collect::<Vec<_>>(),
    })
}

/// A message as JSON: its key and arguments, and its sentence when `texts` has one.
fn message_json(message: &Message, texts: &Texts) -> Json {
    let args: Map<String, Json> = message
        .args()
        .iter()
        .map(|(name, value)| (name.to_string(), value_to_json(value)))
        .collect();
    let mut out = json!({ "key": message.key().to_string(), "args": args });
    if let Some(text) = texts.get(message) {
        out["text"] = json!(text);
    }
    out
}

/// A problem as JSON.
fn problem_json(problem: &Problem, texts: &Texts) -> Json {
    json!({
        "text": message_json(&problem.text, texts),
        "model": problem.model.map(ObjectId::raw),
        "step": problem.step.map(ObjectId::raw),
        "fixes": problem.fixes.iter().map(|fix| fix_json(fix, texts)).collect::<Vec<_>>(),
    })
}

/// A fix as JSON: its button's words and what pressing it does.
fn fix_json(fix: &Fix, texts: &Texts) -> Json {
    let mut out = match &fix.act {
        FixAct::Run { command, params } => {
            let params: Map<String, Json> = params
                .iter()
                .map(|(name, value)| (name.to_string(), value_to_json(value)))
                .collect();
            json!({ "run": { "command": command.to_string(), "params": params } })
        }
        FixAct::Select { model, step } => {
            json!({ "select": { "model": model.raw(), "step": step.map(ObjectId::raw) } })
        }
        FixAct::FillIn { setting } => json!({ "fill_in": setting.as_str() }),
        FixAct::ShowLayer(layer) => json!({ "show_layer": layer }),
        FixAct::Replace { model, step, tool } => json!({
            "replace": { "model": model.raw(), "step": step.map(ObjectId::raw), "tool": tool }
        }),
    };
    out["label"] = message_json(&fix.label, texts);
    out
}

/// The slice of a plate as JSON. Layers are counted from 0, and a range ends past its last one.
fn slice_json(slice: &SliceInfo, texts: &Texts, view: LayerView, peel: PeelValue) -> Json {
    let state = match &slice.state {
        SliceState::Nothing => json!("nothing"),
        SliceState::Running => json!("running"),
        SliceState::Stopped { why } => {
            json!({ "stopped": why.as_ref().map(|why| message_json(why, texts)) })
        }
        SliceState::Ready => json!("ready"),
        SliceState::OutOfDate { why } => json!({ "out_of_date": message_json(why, texts) }),
    };
    let refusal = |refusal: &Refusal| {
        json!({
            "why": message_json(&refusal.why, texts),
            "fix": refusal.fix.as_ref().map(|fix| fix_json(fix, texts)),
        })
    };
    let mut out = json!({
        "state": state,
        "layers": slice.layers,
        "layer_mm": slice.layer_mm,
        "done": slice.done.iter().map(|done| [done.start, done.end]).collect::<Vec<_>>(),
        "job": slice.job.map(|job| job.raw()),
        "beside": slice.beside,
        "cannot_slice": slice.cannot_slice.as_ref().map(refusal),
        "cannot_save": slice.cannot_save.as_ref().map(refusal),
        "numbers": slice.numbers.as_ref().map(|numbers| json!({
            "time_s": numbers.time_s,
            "at_least": numbers.at_least,
            "resin_ml": numbers.resin_ml,
            "weight_g": numbers.weight_g,
            "price": numbers.price,
            "peel": numbers.peel.as_ref().map(|peel| json!({
                "layer": peel.layer,
                "force_n": peel.force_n,
                "over": peel.over.iter().map(|layers| [layers.start, layers.end]).collect::<Vec<_>>(),
                "limit_n": peel.limit_n,
            })),
        })),
        "ending": slice.ending,
        "tried": slice.tried,
        "left_out": slice.left_out.iter().map(|name| name.as_str()).collect::<Vec<_>>(),
        "not_used": slice.not_used.iter().map(|name| name.as_str()).collect::<Vec<_>>(),
        "gaps": slice
            .gaps
            .iter()
            .map(|gaps| json!({
                "model": gaps.model.raw(),
                "count": gaps.count,
                "layers": [gaps.layers.start, gaps.layers.end],
            }))
            .collect::<Vec<_>>(),
        "repaired": {
            "specks": slice.repaired.specks,
            "joins": slice.repaired.joins,
            "skipped": slice.repaired.skipped,
            "first": slice.repaired.first,
        },
        "view": view_json(view, peel),
        "pictures": slice.pictures.iter().map(|picture| picture.size).collect::<Vec<_>>(),
        "times": times_json(slice),
    });
    if !slice.figures.is_empty() {
        out["figures"] = figures_json(&slice.figures, &slice.times);
    }
    out
}

/// The exposures of a normal layer and the models that cannot have their own time, as JSON.
fn times_json(slice: &SliceInfo) -> Json {
    let way = match slice.slice_way {
        TimesWay::One => "one",
        TimesWay::Again => "again",
        TimesWay::Second => "second",
        TimesWay::Grey => "grey",
    };
    let exposures = slice.slice_exposures.iter().map(|exposure| {
        json!({
            "seconds": exposure.seconds,
            "supports": exposure.supports,
            "models": exposure.models.iter().map(|model| model.raw()).collect::<Vec<_>>(),
        })
    });
    json!({
        "way": way,
        "exposures": exposures.collect::<Vec<_>>(),
        "lost": slice
            .lost_times
            .iter()
            .chain(&slice.same_times)
            .map(|model| model.raw())
            .collect::<Vec<_>>(),
    })
}

/// How the layer picture shows a layer and which value of the layers is shown, as JSON.
fn view_json(view: LayerView, peel: PeelValue) -> Json {
    let outlines = LayerOutline::ALL.into_iter();
    let outlines = outlines.filter(|&outline| view.shows(outline));
    json!({
        "compare": view.compare.choice_id(),
        "compare_layers": view.compare_layers,
        "outlines": outlines.map(LayerOutline::choice_id).collect::<Vec<_>>(),
        "filter": view.filter.choice_id(),
        "turned": view.turned,
        "flipped": view.flipped,
        "rulers": view.rulers,
        "map": view.map,
        "measuring": view.measuring,
        "peel": peel.choice_id(),
    })
}

/// What each layer cures, from the lowest up, how it differs from the one below and how long it
/// takes, as JSON. A layer that is left out of the print file has no times.
fn figures_json(figures: &[LayerFigure], times: &[Option<LayerTime>]) -> Json {
    let changes = changes(figures);
    let of = |value: fn(&LayerFigure) -> f64| figures.iter().map(value).collect::<Vec<_>>();
    let mut out = json!({
        "area_mm2": of(|figure| figure.area_mm2),
        "pull_n": of(|figure| figure.pull_n),
        "area_percent": changes.area_percent,
        "shift_mm": changes.shift_mm,
        "risk": changes.risk,
        "growth": changes.growth,
        "time_s": times.iter().map(|of| of.as_ref().map(|of| of.time_s)).collect::<Vec<_>>(),
        "exposure_s": times.iter().map(|of| of.as_ref().map(|of| of.exposure_s)).collect::<Vec<_>>(),
    });
    if times.iter().flatten().any(|of| !of.added_s.is_empty()) {
        let added = times.iter().map(|of| of.as_ref().map(|of| &of.added_s));
        out["added_s"] = json!(added.collect::<Vec<_>>());
    }
    out
}

/// A profile as JSON, in the form of its file.
fn profile_json(profile: &Profile) -> Json {
    serde_json::from_str(&profile.to_text()).expect("a profile's text is JSON")
}

/// A job as JSON.
fn job_json(job: &JobInfo, texts: &Texts) -> Json {
    let state = match &job.state {
        JobState::Running => json!("running"),
        JobState::Done => json!("done"),
        JobState::Cancelled => json!("cancelled"),
        JobState::Failed(reason) => json!({ "failed": message_json(reason, texts) }),
    };
    let parts: Vec<Json> = job
        .parts
        .iter()
        .map(|part| {
            json!({
                "name": part.name,
                "progress": part.progress,
                "error": part.error.as_ref().map(|error| message_json(error, texts)),
            })
        })
        .collect();
    let said: Vec<Json> = job
        .said
        .iter()
        .map(|text| message_json(text, texts))
        .collect();
    json!({
        "job": job.id.raw(),
        "command": job.command.to_string(),
        "label": message_json(&job.label, texts),
        "progress": job.progress,
        "parts": parts,
        "state": state,
        "said": said,
    })
}

/// A history row as JSON.
fn history_row_json(row: &HistoryRow, texts: &Texts) -> Json {
    match row {
        HistoryRow::Entry {
            id,
            label,
            time_ms,
            place,
        } => {
            let place = match place {
                RowPlace::Past => "past",
                RowPlace::Current => "current",
                RowPlace::Future => "future",
                RowPlace::Side => "side",
            };
            json!({ "entry": {
                "id": id.map(|id| id.raw()),
                "label": message_json(label, texts),
                "time_ms": time_ms,
                "place": place,
            }})
        }
        HistoryRow::SideBranch { first, count, open } => {
            json!({ "side_branch": { "first": first.raw(), "count": count, "open": open } })
        }
    }
}

/// A result as JSON.
fn result_json(result: &ResultInfo) -> Json {
    json!({
        "size_mm": result.size_mm,
        "triangles": result.triangles,
        "facts": result.facts,
        "time_ms": result.time_ms,
        "warnings": result
            .warnings
            .iter()
            .map(|warning| message_json(warning, &result.texts))
            .collect::<Vec<_>>(),
        "error": result.error.as_ref().map(|error| message_json(error, &result.texts)),
        "up_to_date": result.up_to_date,
        "places": result.places.iter().map(place_json).collect::<Vec<_>>(),
    })
}

/// How one place a step's settings name on the surface fared, as JSON.
fn place_json(place: &PlaceFound) -> Json {
    let state = match place.state {
        AnchorState::Held => json!("held"),
        AnchorState::Moved { by_mm } => json!({ "moved": { "by_mm": by_mm } }),
        AnchorState::Lost => json!("lost"),
        AnchorState::Partly => json!("partly_lost"),
    };
    let to = place
        .to
        .map(|to| json!({ "at": to.at.to_array(), "facing": to.facing.to_array() }));
    json!({ "item": place.item, "state": state, "to": to })
}

/// The value a command takes for `spot`.
fn spot_json(spot: vulcan_geom::Spot) -> Json {
    value_to_json(&Value::Spot {
        at: spot.at,
        facing: spot.facing,
        origin: spot.origin,
    })
}

/// The supports of a model as JSON.
fn supports_json(info: &SupportsInfo) -> Json {
    let why_not = |why| match why {
        NoStand::NoSurface => "no_surface",
        NoStand::NoRoom => "no_room",
        NoStand::NothingBelow => "nothing_below",
    };
    let rules = info.rules.iter().map(|rule| {
        let unreached = rule
            .unreached
            .iter()
            .map(|spot| json!({ "spot": spot_json(spot.spot), "why": why_not(spot.why) }));
        json!({
            "rule": rule.rule,
            "tips": rule.tips,
            "fins": rule.fins,
            "fin_layer_mm2": rule.fin_layer_mm2,
            "unreached": unreached.collect::<Vec<_>>(),
        })
    });
    let fared = |result: &EditResult| match result.state {
        EditState::Held => json!({ "edit": result.edit, "state": "held" }),
        EditState::Moved { by_mm } => {
            json!({ "edit": result.edit, "state": "moved", "by_mm": by_mm })
        }
        EditState::Lost { lost, of, why } => {
            let why = match why {
                LostWhy::NoSurface => "no_surface",
                LostWhy::NoSupport => "no_support",
                LostWhy::NoRoom => "no_room",
            };
            json!({ "edit": result.edit, "state": "lost", "lost": lost, "of": of, "why": why })
        }
    };
    let edits = info.edits.iter().map(|result| {
        let mut edit = fared(result);
        edit["missing_mm"] = result.missing_mm.into();
        edit
    });
    let mut out = json!({
        "supports": info.supports,
        "trees": info.trees,
        "millilitres": info.millilitres,
        "types": info.types,
        "fins": info.fins,
        "rules": rules.collect::<Vec<_>>(),
        "edits": edits.collect::<Vec<_>>(),
    });
    if let Some(tips) = &info.tips {
        out["tips"] = tips.iter().map(tip_json).collect();
    }
    if let Some(fins) = &info.fin_list {
        out["fin_list"] = fins.iter().map(fin_json).collect();
    }
    out
}

/// What made a tip or a fin, as JSON.
fn maker_json(maker: Maker) -> Json {
    match maker {
        Maker::Rule { pass, rule } => json!({ "rule": rule, "pass": pass }),
        Maker::Hand { pass, edit } => json!({ "edit": edit, "pass": pass }),
    }
}

/// One fin as JSON.
fn fin_json(fin: &FinInfo) -> Json {
    json!({
        "ends": fin.ends.map(spot_json),
        "at_mm": fin.at.map(|at| at.to_array()),
        "type": fin.type_name,
        "made_by": maker_json(fin.maker),
        "tines": fin.tines,
        "missing_mm": fin.missing_mm,
    })
}

/// One tip as JSON.
fn tip_json(tip: &TipInfo) -> Json {
    let shape = match tip.shape {
        Shape::Vertical => "vertical",
        Shape::Angled => "angled",
        Shape::Tree => "tree",
        Shape::Fin => "fin",
    };
    json!({
        "spot": spot_json(tip.spot),
        "at_mm": tip.at.to_array(),
        "type": tip.type_name,
        "shape": shape,
        "made_by": maker_json(tip.maker),
        "foot_mm": tip.foot.to_array(),
        "on_model": tip.on_model,
    })
}

/// The issues of a plate as JSON. Layers are counted from 0.
fn issues_json(
    list: &IssueList,
    texts: &Texts,
    view: IssueView,
    balance: Option<&Balance>,
    rows: &[ListRow],
) -> Json {
    let state = match list.state {
        CheckState::Checking { progress } => json!({ "checking": { "progress": progress } }),
        CheckState::Ready => json!("ready"),
        CheckState::Failed => json!("failed"),
        CheckState::NoPrinter => json!("no_printer"),
        CheckState::NoResin => json!("no_resin"),
    };
    let issues = list.issues.iter().map(|issue| issue_json(issue, texts));
    json!({
        "state": state,
        "issues": issues.collect::<Vec<_>>(),
        "unchecked": ids_json(&list.unchecked),
        "kind": view.kind.map_or("all", IssueKind::word),
        "order": view.sort.choice_id(),
        "rows": rows.iter().map(|row| row_json(row, texts)).collect::<Vec<_>>(),
        "show_small": view.show_small,
        "balance": balance.map(|balance| json!({
            "model": balance.model.raw(),
            "middle": balance.middle.to_array(),
            "contact": balance.contact.map(|corner| corner.to_array()),
            "stable": balance.stable,
        })),
    })
}

/// One row of the list of what is wrong as JSON, its issues named by their keys.
fn row_json(row: &ListRow, texts: &Texts) -> Json {
    match row {
        ListRow::Problem(problem) => json!({ "problem": problem_json(problem, texts) }),
        ListRow::Issue(issue) => json!({ "issue": issue.key }),
        ListRow::Small(issues) => {
            let keys = issues.iter().map(|issue| &issue.key);
            json!({ "small": keys.collect::<Vec<_>>() })
        }
    }
}

/// One issue as JSON.
fn issue_json(issue: &Issue, texts: &Texts) -> Json {
    let size = match issue.size {
        IssueSize::AreaMm2(area) => json!({ "area_mm2": area }),
        IssueSize::VolumeMm3(volume) => json!({ "volume_mm3": volume }),
        IssueSize::ForceN(force) => json!({ "force_n": force }),
        IssueSize::LengthMm(length) => json!({ "length_mm": length }),
        IssueSize::Layers(layers) => json!({ "layers": layers }),
    };
    let layers = issue
        .layers
        .as_ref()
        .map(|layers| [layers.start, layers.end - 1]);
    let fixes = issue.fixes.iter().map(|fix| fix_json(fix, texts));
    json!({
        "key": issue.key,
        "kind": issue.kind.word(),
        "model": issue.model.map(ObjectId::raw),
        "layers": layers,
        "at": issue.at.to_array(),
        "size": size,
        "strong": issue.strong,
        "hidden": issue.hidden,
        "fixes": fixes.collect::<Vec<_>>(),
    })
}

impl ControlAnswer {
    /// The answer as JSON. A picture shows only its width and height; its bytes travel apart.
    pub fn to_json(&self) -> Json {
        match self {
            ControlAnswer::Done => json!({ "done": true }),
            ControlAnswer::Commands(commands) => {
                json!({ "commands": commands.iter().map(command_json).collect::<Vec<_>>() })
            }
            ControlAnswer::StepKinds(kinds) => {
                json!({ "step_kinds": kinds.iter().map(step_kind_json).collect::<Vec<_>>() })
            }
            ControlAnswer::Ran(ran) => json!({
                "undo": ran.undo,
                "changes": changes_json(&ran.changes),
                "status": ran.status,
                "job": ran.job,
            }),
            ControlAnswer::Tools(tools) => {
                json!({ "tools": tools.iter().map(tool_json).collect::<Vec<_>>() })
            }
            ControlAnswer::Project(state) => state_json(state),
            ControlAnswer::Controls(controls) => {
                json!({ "controls": controls.iter().map(control_json).collect::<Vec<_>>() })
            }
            ControlAnswer::Found(found) => {
                let state = match found.state {
                    FoundState::Visible => "visible",
                    FoundState::Hidden => "hidden",
                    FoundState::Covered => "covered",
                    FoundState::Outside => "outside",
                };
                json!({ "at": found.at, "state": state })
            }
            ControlAnswer::Picture(picture) => {
                json!({ "width": picture.width, "height": picture.height })
            }
            ControlAnswer::Waited { reached } => json!({ "reached": reached }),
            ControlAnswer::Jobs(jobs, texts) => {
                let jobs = jobs.iter().map(|job| job_json(job, texts));
                json!({ "jobs": jobs.collect::<Vec<_>>() })
            }
            ControlAnswer::History(rows, texts) => {
                let rows = rows.iter().map(|row| history_row_json(row, texts));
                json!({ "rows": rows.collect::<Vec<_>>() })
            }
            ControlAnswer::Result(result) => result_json(result),
            ControlAnswer::Profiles { machines, resins } => json!({
                "machines": machines.iter().map(profile_json).collect::<Vec<_>>(),
                "resins": resins.iter().map(profile_json).collect::<Vec<_>>(),
            }),
            ControlAnswer::Themes(info) => json!({
                "chosen": info.chosen,
                "themes": info.themes.iter().map(|theme| json!({
                    "name": theme.name,
                    "stock": theme.stock,
                    "base": theme.base,
                    "colours": theme.colours,
                    "changed": theme.changed,
                })).collect::<Vec<_>>(),
            }),
            ControlAnswer::Slice(slice, texts, view, peel) => {
                slice_json(slice, texts, *view, *peel)
            }
            ControlAnswer::Issues(list, texts, view, balance, rows) => {
                issues_json(list, texts, *view, balance.as_deref(), rows)
            }
            ControlAnswer::Measured(measured) => match measured {
                Measured::Distance(distance) => json!({ "distance_mm": distance }),
                Measured::Wall(wall) => json!({ "wall_mm": wall }),
            },
            ControlAnswer::Spot(spot) => json!({ "spot": spot.map(spot_json) }),
            ControlAnswer::Supports(info) => supports_json(info),
        }
    }
}
