// SPDX-License-Identifier: AGPL-3.0-only
//! The cross-section and the layers shown: the commands that write them into the view state, the
//! plane that cuts the picture and the handle that drags it.

use std::sync::{Arc, Mutex};

use eframe::egui::{Id, Painter, Pos2, Rect, Stroke, Ui};
use glam::{DVec2, DVec3};
use vulcan_cmd::slice::SliceInfo;
use vulcan_cmd::{Action, CommandDef, KeyChord, ParamValues, Registrar, RegistryError, Value};
use vulcan_geom::Box3;
use vulcan_graph::project::{Section, SectionAxis};
use vulcan_graph::{ChoiceOption, ParamDef, ParamSchema, ParamType, Unit};
use vulcan_render::{Camera, CutPlane};

use super::bars::{View3dText, hint};
use super::{Shared, chosen, command_id, lock, name};
use crate::editors::{show_field, taken_back};
use crate::theme::{self, Role};
use crate::{EditorEnv, FieldValue, PanelContext, ParamEdit};

/// The choice that leaves a setting as it is.
const KEEP: &str = "keep";

/// The number of a layer setting that names no layer, so that the layer shown stays.
const NO_LAYER: i64 = -1;

/// Every axis with its choice id.
pub(super) const AXES: [(SectionAxis, &str); 3] = [
    (SectionAxis::Layers, "layers"),
    (SectionAxis::X, "x"),
    (SectionAxis::Y, "y"),
];

/// The radius of the round grip of the handle, and how near the pointer must be, in points.
const GRIP: f32 = 7.0;
const REACH: f32 = 12.0;

/// Half the length of the line through the grip, which shows where it can go, in points.
const STEM: f32 = 22.0;

/// How far beside the models the handle stands, millimetres.
const BESIDE_MM: f64 = 5.0;

pub(super) fn param(id: &str, label: &str, ty: ParamType, default: Value) -> ParamDef {
    ParamDef {
        name: name(id),
        label: label.to_owned(),
        help: String::new(),
        ty,
        default: Some(default),
    }
}

pub(super) fn options(ids: &[(&str, &str)]) -> ParamType {
    let options = ids
        .iter()
        .map(|&(id, label)| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect();
    ParamType::Choice { options }
}

fn choice(id: &str) -> Value {
    Value::Choice(id.to_owned())
}

pub(super) fn schema(defs: Vec<ParamDef>) -> ParamSchema {
    ParamSchema::new(defs)
        .expect("the view settings are valid")
        .grouped_as_options()
}

/// The layer that `step` leads to from `layer`; `number` when it asks for no step. Layers count
/// from 0, the lowest, and the view keeps them below the number of layers.
fn stepped(layer: u32, step: &str, number: u32) -> u32 {
    match step {
        "up" => layer.saturating_add(1),
        "down" => layer.saturating_sub(1),
        "up_ten" => layer.saturating_add(10),
        "down_ten" => layer.saturating_sub(10),
        "first" => 0,
        // The view brings it down to the top layer.
        "last" => u32::MAX,
        _ => number,
    }
}

/// The lower end `from` of the layers shown up to `to`: never above `to`, and none at the lowest
/// layer, where the layers are shown from the plate.
fn lower_end(from: Option<u32>, to: u32) -> Option<u32> {
    from.map(|from| from.min(to)).filter(|&from| from > 0)
}

/// The layer that a setting names, when it names one.
fn named_layer(value: Option<&Value>) -> Option<u32> {
    match value {
        Some(&Value::Int(number)) => u32::try_from(number).ok(),
        _ => None,
    }
}

/// The number of the setting `id`, a list of at most one length in millimetres.
fn millimetres(params: &ParamValues, id: &str) -> Option<f64> {
    match params.get(&name(id)) {
        Some(Value::List(numbers)) => match numbers.first() {
            Some(&Value::Number { value, .. }) => Some(value),
            _ => None,
        },
        _ => None,
    }
}

/// The thickness of the slab the settings give, millimetres.
fn thickness(params: &ParamValues) -> Option<f64> {
    millimetres(params, "thickness").filter(|&thickness| thickness > 0.0)
}

/// Turns `held` on or off as `choice` says.
fn switch(held: &mut bool, choice: &str) {
    match choice {
        "on" => *held = true,
        "off" => *held = false,
        _ => {}
    }
}

/// The section that the settings of `view.section` make of `held`. With nothing given it turns
/// the section on or off. A section that gets no position stands through `middle`.
fn changed(held: Option<Section>, params: &ParamValues, middle: DVec3) -> Option<Section> {
    let on = chosen(params, "on");
    let axis = AXES
        .into_iter()
        .find(|(_, id)| *id == chosen(params, "axis"))
        .map(|(axis, _)| axis);
    let position = millimetres(params, "position");
    let bare = on == KEEP && axis.is_none() && position.is_none();
    // A change of the side or the thickness alone leaves the section as it is.
    let sides = [chosen(params, "flip"), chosen(params, "slab")];
    if bare && (sides.iter().any(|side| *side != KEEP) || thickness(params).is_some()) {
        return held;
    }
    if on == "off" || (bare && held.is_some()) {
        return None;
    }
    let axis = axis
        .or(held.map(|held| held.axis))
        .unwrap_or(SectionAxis::Layers);
    let at_mm = position
        .or(held.filter(|held| held.axis == axis).map(|held| held.at_mm))
        .unwrap_or(match axis {
            SectionAxis::Layers => middle.z,
            SectionAxis::X => middle.x,
            SectionAxis::Y => middle.y,
        });
    Some(Section { axis, at_mm })
}

/// Registers `view.layer`, `view.layer_range` and `view.section`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let chord = |text| KeyChord::parse(text).expect("a built-in shortcut is valid");
    let steps = options(&[
        ("none", "None"),
        ("up", "Next"),
        ("down", "Previous"),
        ("up_ten", "10 up"),
        ("down_ten", "10 down"),
        ("first", "First"),
        ("last", "Last"),
    ]);
    let number = ParamType::Int {
        min: 0,
        max: u32::MAX.into(),
    };
    let shown = ParamType::Int {
        min: NO_LAYER,
        max: u32::MAX.into(),
    };
    let mut layer = CommandDef::new(command_id("view.layer"), "Layer", |context, params| {
        let mut view = context.session().view_state().clone();
        let step = chosen(params, "step");
        let number = named_layer(params.get(&name("layer")));
        view.layer_chosen |= step != "none" || number.is_some();
        view.layer = stepped(view.layer, step, number.unwrap_or(view.layer));
        view.layer_from = lower_end(view.layer_from, view.layer);
        context.set_view_state(view);
        Ok(())
    })
    .with_params(schema(vec![
        param("step", "Step", steps, choice("none")),
        param("layer", "Layer", shown.clone(), Value::Int(NO_LAYER)),
    ]));
    for (option, key) in [
        ("up", "PageUp"),
        ("down", "PageDown"),
        ("up_ten", "Shift+PageUp"),
        ("down_ten", "Shift+PageDown"),
        ("first", "Mod+PageDown"),
        ("last", "Mod+PageUp"),
    ] {
        layer = layer.with_choice_shortcut(option, chord(key));
    }
    registrar.command(layer)?;

    let id = command_id("view.layer_range");
    let range = CommandDef::new(id, "Layer range", |context, params| {
        let from = match params.get(&name("from")) {
            Some(Value::List(numbers)) => named_layer(numbers.first()),
            _ => None,
        };
        let to = named_layer(params.get(&name("to")));
        let mut view = context.session().view_state().clone();
        view.layer_chosen |= from.is_some() || to.is_some();
        // A lower end above the layer shown takes it up with it.
        view.layer = to.unwrap_or_else(|| view.layer.max(from.unwrap_or(0)));
        view.layer_from = lower_end(from, view.layer);
        context.set_view_state(view);
        Ok(())
    });
    let ends = ParamType::List {
        item: Box::new(number),
        min_len: 0,
        max_len: 1,
    };
    let range = range.with_params(schema(vec![
        param("from", "From", ends, Value::List(Vec::new())),
        param("to", "To", shown, Value::Int(NO_LAYER)),
    ]));
    // A range is a list of settings that a person sets on the slider.
    registrar.command(range.internal())?;

    let shared = Arc::clone(shared);
    let on = options(&[(KEEP, "Keep"), ("on", "On"), ("off", "Off")]);
    let axis = options(&[(KEEP, "Keep"), ("layers", "Layers"), ("x", "X"), ("y", "Y")]);
    let flip = on.clone();
    let slab = on.clone();
    let millimetres = ParamType::Number {
        unit: Unit::Millimetre,
        min: f64::MIN,
        max: f64::MAX,
    };
    let position = ParamType::List {
        item: Box::new(millimetres),
        min_len: 0,
        max_len: 1,
    };
    let thicknesses = position.clone();
    let id = command_id("view.section");
    let section = CommandDef::new(id, "Cross-section", move |context, params| {
        let mut shared = lock(&shared);
        let middle = shared.around.centre();
        let choices = shared.choices_mut();
        switch(&mut choices.flip, chosen(params, "flip"));
        switch(&mut choices.slab, chosen(params, "slab"));
        if let Some(thickness) = thickness(params) {
            choices.slab_mm = thickness;
        }
        if shared.preview {
            shared.preview_section = changed(shared.preview_section, params, middle);
        } else {
            let mut view = context.session().view_state().clone();
            view.section = changed(view.section, params, middle);
            context.set_view_state(view);
        }
        Ok(())
    })
    .with_params(schema(vec![
        param("on", "On", on, choice(KEEP)),
        param("axis", "Along", axis, choice(KEEP)),
        param("position", "Position", position, Value::List(Vec::new())),
        param("flip", "Flip", flip, choice(KEEP)),
        param("slab", "Slab", slab, choice(KEEP)),
        param(
            "thickness",
            "Thickness",
            thicknesses,
            Value::List(Vec::new()),
        ),
    ]));
    registrar.command(section.with_shortcut(chord("X")))
}

/// Writes `section` into the view state through `view.section`.
pub(super) fn set(cx: &mut PanelContext<'_>, section: Option<Section>) {
    let mut values = ParamValues::new();
    if let Some(section) = section {
        let axis = AXES.into_iter().find(|(axis, _)| *axis == section.axis);
        let position = Value::Number {
            value: section.at_mm,
            unit: Unit::Millimetre,
        };
        values.insert(name("on"), choice("on"));
        values.insert(name("axis"), choice(axis.map_or(KEEP, |(_, id)| id)));
        values.insert(name("position"), Value::List(vec![position]));
    } else {
        values.insert(name("on"), choice("off"));
    }
    cx.run_command(command_id("view.section"), values, None);
}

/// Shows layer `layer` through `view.layer`.
pub(super) fn show_layer(cx: &mut PanelContext<'_>, layer: u32) {
    let values = ParamValues::from([(name("layer"), Value::Int(layer.into()))]);
    cx.run_command(command_id("view.layer"), values, None);
}

/// Shows the layers from `from`, or from the plate, up to `to` through `view.layer_range`.
pub(super) fn show_range(cx: &mut PanelContext<'_>, from: Option<u32>, to: u32) {
    let from = from.map(|from| Value::Int(from.into()));
    let values = ParamValues::from([
        (name("from"), Value::List(from.into_iter().collect())),
        (name("to"), Value::Int(to.into())),
    ]);
    cx.run_command(command_id("view.layer_range"), values, None);
}

/// The section of the workspace that shows the view. Prepare's is part of the project; Preview's
/// stays in the window, so that what Preview cuts never reaches Prepare or a saved project.
pub(super) fn shown(cx: &PanelContext<'_>, shared: &Shared) -> Option<Section> {
    if shared.preview {
        shared.preview_section
    } else {
        cx.session().view_state().section
    }
}

/// The switch of the cross-section.
pub(super) fn section_switch(ui: &mut Ui, cx: &mut PanelContext<'_>, held: Option<Section>) {
    let label = cx.strings().text(View3dText::Section);
    let help = cx.strings().text(View3dText::SectionHelp);
    let help = hint(cx, &Action::Command(command_id("view.section")), help);
    let switch = ui.selectable_label(held.is_some(), label);
    if switch.on_hover_text(help).clicked() {
        cx.run_command(command_id("view.section"), ParamValues::new(), None);
    }
}

/// While there is a cross-section, the buttons that choose which way it cuts, which side it keeps
/// and how much.
pub(super) fn axis_choice(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    held: Option<Section>,
    shared: &Mutex<Shared>,
) {
    let Some(held) = held else {
        return;
    };
    for (axis, id) in AXES {
        let (label, help) = match axis {
            SectionAxis::Layers => (View3dText::Layers, View3dText::LayersHelp),
            SectionAxis::X => (View3dText::AxisX, View3dText::AxisXHelp),
            SectionAxis::Y => (View3dText::AxisY, View3dText::AxisYHelp),
        };
        let label = cx.strings().text(label);
        let help = cx.strings().text(help);
        let button = ui.selectable_label(held.axis == axis, label);
        if button.on_hover_text(help).clicked() {
            let values = ParamValues::from([(name("axis"), choice(id))]);
            cx.run_command(command_id("view.section"), values, None);
        }
    }
    let choices = *lock(shared).choices();
    for (on, id, label, help) in [
        (choices.flip, "flip", View3dText::Flip, View3dText::FlipHelp),
        (choices.slab, "slab", View3dText::Slab, View3dText::SlabHelp),
    ] {
        let label = cx.strings().text(label);
        let help = cx.strings().text(help);
        if ui.selectable_label(on, label).on_hover_text(help).clicked() {
            let side = choice(if on { "off" } else { "on" });
            let values = ParamValues::from([(name(id), side)]);
            cx.run_command(command_id("view.section"), values, None);
        }
    }
    if choices.slab {
        thickness_field(ui, cx, choices.slab_mm);
    }
}

/// The field of the thickness of the slab.
fn thickness_field(ui: &mut Ui, cx: &mut PanelContext<'_>, held: f64) {
    let unit = Unit::Millimetre;
    let ty = ParamType::Number {
        unit,
        min: 0.01,
        max: f64::MAX,
    };
    let label = cx.strings().text(View3dText::Thickness);
    let def = param("thickness", label, ty, Value::mm(1.0));
    let value = FieldValue::Single(Value::mm(held));
    let env = EditorEnv {
        strings: cx.strings(),
        enabled: true,
    };
    let (typed, field) = show_field(ui, &def, &value, &env);
    field.on_hover_text(cx.strings().text(View3dText::ThicknessHelp));
    let gesture = typed.as_ref().and_then(|typed| typed.gesture);
    if let Some(before) = taken_back(ui.ctx(), Id::unique("slab_thickness"), held, gesture) {
        let value = Value::List(vec![Value::mm(before)]);
        let values = ParamValues::from([(name("thickness"), value)]);
        cx.run_command(command_id("view.section"), values, None);
    } else if let Some(typed) = typed
        && let ParamEdit::Set(value @ Value::Number { .. }) = typed.edit
    {
        let values = ParamValues::from([(name("thickness"), Value::List(vec![value]))]);
        cx.run_command(command_id("view.section"), values, typed.gesture);
    }
}

/// The height of the middle of layer `layer`, millimetres.
fn middle_of(layer: u32, layer_mm: f64) -> f64 {
    (f64::from(layer) + 0.5) * layer_mm
}

/// Where the section cuts now. In Preview a cut along the layers is at the layer shown.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cut {
    pub(super) section: Section,
    /// The height of one layer, millimetres, while the section follows the layer shown.
    follows: Option<f64>,
    /// The lowest layer shown, while the section follows the layer shown and does not show all
    /// down to the plate.
    from: Option<u32>,
    /// The number of layers.
    layers: u32,
}

impl Cut {
    /// The cut of `section`; `None` in Preview along the layers while they have no height, where
    /// there is no layer to cut at.
    pub(super) fn new(
        section: Section,
        layer: u32,
        from: Option<u32>,
        preview: bool,
        slice: &SliceInfo,
    ) -> Option<Cut> {
        let layered = preview && section.axis == SectionAxis::Layers;
        if layered && slice.layer_mm <= 0.0 {
            return None;
        }
        let follows = layered.then_some(slice.layer_mm);
        let at_mm = follows.map_or(section.at_mm, |layer_mm| middle_of(layer, layer_mm));
        Some(Cut {
            section: Section { at_mm, ..section },
            follows,
            from: follows.and(from),
            layers: slice.layers,
        })
    }

    /// The plane that cuts the picture. What lies above the layers, beyond the position along X
    /// and before it along Y is cut away, which faces the cut to the front.
    pub(super) fn plane(&self) -> CutPlane {
        let at = self.section.at_mm;
        let (normal, at) = match self.section.axis {
            SectionAxis::Layers => (DVec3::Z, DVec3::Z * at),
            SectionAxis::X => (DVec3::X, DVec3::X * at),
            SectionAxis::Y => (DVec3::NEG_Y, DVec3::Y * at),
        };
        CutPlane {
            normal,
            at,
            slab_mm: None,
            ghost: false,
            of: None,
        }
    }

    /// `plane` as the layers shown ask: with a lower end it keeps the slab from the bottom of that
    /// layer to the top of the layer shown, whatever side and thickness are chosen.
    pub(super) fn ranged(&self, plane: CutPlane) -> CutPlane {
        let (Some(layer_mm), Some(from)) = (self.follows, self.from) else {
            return plane;
        };
        let top = self.section.at_mm + layer_mm / 2.0;
        CutPlane {
            normal: DVec3::Z,
            at: DVec3::Z * top,
            slab_mm: Some(top - f64::from(from) * layer_mm),
            ..plane
        }
    }

    fn along(&self) -> DVec3 {
        match self.section.axis {
            SectionAxis::Layers => DVec3::Z,
            SectionAxis::X => DVec3::X,
            SectionAxis::Y => DVec3::Y,
        }
    }

    /// Where the handle stands: beside the box `around` the models, at the cut.
    fn handle(&self, around: &Box3) -> DVec3 {
        let (centre, at) = (around.centre(), self.section.at_mm);
        let above = around.max.z + BESIDE_MM;
        match self.section.axis {
            SectionAxis::Layers => DVec3::new(around.max.x + BESIDE_MM, centre.y, at),
            SectionAxis::X => DVec3::new(at, centre.y, above),
            SectionAxis::Y => DVec3::new(centre.x, at, above),
        }
    }
}

/// A drag of the handle.
pub(super) struct SectionDrag {
    cut: Cut,
    from: Pos2,
    /// How far the handle moves on the screen for a millimetre of the cut, in points.
    per_mm: DVec2,
}

/// The handle of a cut on the screen.
pub(super) struct Handle {
    cut: Cut,
    at: Pos2,
    per_mm: DVec2,
}

impl Handle {
    pub(super) fn new(cut: Cut, around: &Box3, camera: &Camera, rect: Rect) -> Option<Handle> {
        let viewport = DVec2::new(rect.width().into(), rect.height().into());
        let point = cut.handle(around);
        let at = camera.project(point, viewport)?;
        let per_mm = camera.project(point + cut.along(), viewport)? - at;
        let at = rect.min + eframe::egui::vec2(at.x as f32, at.y as f32);
        Some(Handle { cut, at, per_mm })
    }

    /// The drag a press at `pos` starts, when it is on the grip.
    pub(super) fn press(&self, pos: Pos2) -> Option<SectionDrag> {
        (self.at.distance(pos) <= REACH).then_some(SectionDrag {
            cut: self.cut,
            from: pos,
            per_mm: self.per_mm,
        })
    }

    pub(super) fn paint(&self, painter: &Painter) {
        let along = self.per_mm.normalize_or_zero();
        let stem = eframe::egui::vec2(along.x as f32, along.y as f32) * STEM;
        let ctx = painter.ctx();
        let line = Stroke::new(2.0, theme::colour(ctx, Role::Text));
        painter.line_segment([self.at - stem, self.at + stem], line);
        painter.circle(self.at, GRIP, theme::colour(ctx, Role::CutFace), line);
    }
}

impl SectionDrag {
    /// Moves the cut to where the pointer at `to` has dragged it.
    pub(super) fn step(&self, to: Pos2, cx: &mut PanelContext<'_>) {
        let length = self.per_mm.length_squared();
        // Seen end on, the axis has no direction on the screen.
        if length < 1e-6 {
            return;
        }
        let moved = to - self.from;
        let moved = DVec2::new(moved.x.into(), moved.y.into());
        let at_mm = self.cut.section.at_mm + moved.dot(self.per_mm) / length;
        match self.cut.follows {
            Some(layer_mm) => {
                let top = f64::from(self.cut.layers.saturating_sub(1));
                let layer = (at_mm / layer_mm - 0.5).round().clamp(0.0, top);
                show_layer(cx, layer as u32);
            }
            None => set(
                cx,
                Some(Section {
                    at_mm,
                    ..self.cut.section
                }),
            ),
        }
    }

    /// Puts the cut back where the drag found it.
    pub(super) fn cancel(self, cx: &mut PanelContext<'_>) {
        match self.cut.follows {
            Some(layer_mm) => {
                let layer = (self.cut.section.at_mm / layer_mm - 0.5).round();
                show_range(cx, self.cut.from, layer.max(0.0) as u32);
            }
            None => set(cx, Some(self.cut.section)),
        }
    }
}
