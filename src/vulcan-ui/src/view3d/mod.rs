// SPDX-License-Identifier: AGPL-3.0-only
//! The 3D view: its panel, its window commands and where a world point is on the screen.

mod attach;
mod bars;
mod body;
mod colours;
mod cube;
mod cut;
mod drag;
mod facts;
mod holes;
mod issues;
mod lay;
mod look;
mod measure;
mod menu;
mod paint;
mod picture;
mod play;
mod save;
pub(crate) use save::Shot;
mod scene;
mod section;
mod slider;
mod supports;
#[cfg(test)]
pub(super) mod tests;
mod view;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eframe::egui::{self, Pos2, Rect};

pub(crate) use self::bars::View3dText;
pub(crate) use self::holes::{HoleRef, keep_picked_hole, pick_hole, picked_hole};
pub(crate) use self::supports::spot_value;
use crate::shortcuts::escape_claimed;
use crate::{PanelContext, TextKey};
use glam::{DVec2, DVec3};
use vulcan_cmd::slice::SliceInfo;
use vulcan_cmd::{
    CommandDef, DockSide, Key, KeyChord, MessageDef, Mod, Modifiers, PanelDef, PanelId, Registrar,
    RegistryError, Session, Value,
};
use vulcan_geom::Box3;
use vulcan_geom::view::ViewCamera;
use vulcan_graph::project::{Section, SectionAxis};
use vulcan_graph::{
    ChoiceOption, ObjectId, ParamDef, ParamGroup, ParamSchema, ParamType, ParamValues,
    QualifiedName,
};
use vulcan_render::{Camera, CutPlane};
use vulcan_support::Shape;

use crate::sections::{VIEW_CAMERA, VIEW_MORE, VIEW_NAVIGATION};
use crate::shell_mod::command_id;
use crate::{UiMod, UiRegistrar, UiRegistryError, Workspace};
use vulcan_graph::built_in_name as name;

/// The namespace of the panel and the window commands.
const NAMESPACE: &str = "view";

/// The id of the panel.
const PANEL: &str = "view.view3d";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a left drag on a handle does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tool {
    /// No handles.
    #[default]
    Select,
    /// Move handles.
    Move,
    /// Turn handles.
    Turn,
    /// Scale handles.
    Scale,
    /// The flat areas of the selected model, one of which a click lays it on.
    LayOnFace,
    /// A plane that cuts the selected model.
    Cut,
    /// Attaching a part of one model to another.
    Attach,
    /// Holes that let the resin out of a hollow model.
    DrainHole,
    /// Painting areas of a model.
    Paint,
    /// Measuring between two places on the surface.
    Measure,
}

impl Tool {
    /// Every tool with its choice id, name and hover text.
    const ALL: [(Tool, &str, View3dText, View3dText); 10] = [
        (
            Tool::Select,
            "select",
            View3dText::Select,
            View3dText::SelectHelp,
        ),
        (Tool::Move, "move", View3dText::Move, View3dText::MoveHelp),
        (Tool::Turn, "turn", View3dText::Turn, View3dText::TurnHelp),
        (
            Tool::Scale,
            "scale",
            View3dText::Scale,
            View3dText::ScaleHelp,
        ),
        (
            Tool::LayOnFace,
            "lay_on_face",
            View3dText::LayOnFace,
            View3dText::LayOnFaceHelp,
        ),
        (Tool::Cut, "cut", View3dText::Cut, View3dText::CutHelp),
        (
            Tool::Attach,
            "attach",
            View3dText::Attach,
            View3dText::AttachHelp,
        ),
        (
            Tool::DrainHole,
            "drain_hole",
            View3dText::DrainHole,
            View3dText::DrainHoleHelp,
        ),
        (
            Tool::Paint,
            "paint",
            View3dText::Paint,
            View3dText::PaintHelp,
        ),
        (
            Tool::Measure,
            "measure",
            View3dText::Measure,
            View3dText::MeasureHelp,
        ),
    ];

    /// The choice id of this tool.
    fn id(self) -> &'static str {
        Tool::ALL
            .iter()
            .find(|(tool, ..)| *tool == self)
            .map_or("", |(_, id, ..)| id)
    }
}

/// What the pointer does to supports, in the Support workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SupportTool {
    /// Chooses supports and drags their tips and feet.
    #[default]
    Select,
    /// Puts a support where the pointer is.
    Add,
    /// Braces the two supports that are clicked.
    Brace,
}

impl SupportTool {
    /// Every tool with its choice id, name, hover text and key.
    const ALL: [(SupportTool, &str, View3dText, View3dText, Option<&str>); 3] = [
        (
            SupportTool::Select,
            "select",
            View3dText::Select,
            View3dText::PickSupportHelp,
            Some("V"),
        ),
        (
            SupportTool::Add,
            "add",
            View3dText::AddSupport,
            View3dText::AddSupportHelp,
            Some("S"),
        ),
        (
            SupportTool::Brace,
            "brace",
            View3dText::Brace,
            View3dText::BraceHelp,
            None,
        ),
    ];

    /// The choice id of this tool.
    fn id(self) -> &'static str {
        SupportTool::ALL
            .iter()
            .find(|(tool, ..)| *tool == self)
            .map_or("", |(_, id, ..)| id)
    }
}

/// What the next click on another model does with the selected one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Combine {
    Join,
    Subtract,
    Intersect,
}

impl Combine {
    /// Every way with its choice id, its command, its name and what the bar says.
    const ALL: [(Combine, &str, &str, &str, View3dText); 3] = [
        (
            Combine::Join,
            "join",
            "shape.join",
            "Join",
            View3dText::ClickToJoin,
        ),
        (
            Combine::Subtract,
            "subtract",
            "shape.subtract",
            "Subtract",
            View3dText::ClickToCut,
        ),
        (
            Combine::Intersect,
            "intersect",
            "shape.intersect",
            "Intersect",
            View3dText::ClickToIntersect,
        ),
    ];

    /// The command that does it and what the bar says while the click is waited for.
    fn parts(self) -> Option<(&'static str, View3dText)> {
        Combine::ALL
            .into_iter()
            .find(|(known, ..)| *known == self)
            .map(|(_, _, command, _, hint)| (command, hint))
    }
}

/// Every camera with its name.
const SIDES: [(ViewCamera, View3dText); 7] = [
    (ViewCamera::Free, View3dText::Free),
    (ViewCamera::Top, View3dText::Top),
    (ViewCamera::Bottom, View3dText::Bottom),
    (ViewCamera::Front, View3dText::Front),
    (ViewCamera::Back, View3dText::Back),
    (ViewCamera::Left, View3dText::Left),
    (ViewCamera::Right, View3dText::Right),
];

/// A change to the camera that a window command asks for.
#[derive(Clone, Copy, Debug)]
enum Request {
    /// Fit the selection, or everything.
    Frame,
    /// Fit everything.
    FrameAll,
    /// Look through one of the cameras.
    Side(ViewCamera),
    /// Change how the free camera projects.
    Projection { perspective: bool },
    /// Look from this direction, of length 1, with the free camera.
    From(DVec3),
    /// Play the layers or stop, or the other of the two, at a new speed if one is given.
    Play(Option<bool>, Option<u32>),
    /// Turn the turntable or stop it, or the other of the two.
    Turntable(Option<bool>),
}

/// What the window commands set and the view reads.
#[derive(Debug)]
struct Shared {
    tool: Tool,
    /// What the brush was last told to paint; none until it is chosen.
    paint_target: Option<paint::PaintTarget>,
    /// Where `paint_target` was chosen; none until the view has seen the choice.
    paint_for: Option<paint::ChosenFor>,
    /// Whether a turned or scaled model that stood on the plate is to stand on it again.
    keep_on_plate: bool,
    /// The workspace the tool was started in; `None` until one is shown with it on.
    tool_in: Option<Workspace>,
    /// What the view drawn last has to say in the status bar.
    told: ViewTold,
    /// The model the wait for another one was started for with the revision of the project then,
    /// and the way the next click on another model combines the two.
    other: Option<((ObjectId, u64), Combine)>,
    support_tool: SupportTool,
    /// The type and the shape of the supports the Add tool puts.
    add_type: String,
    add_shape: Shape,
    /// Whether the view waits for the second end of a fin that is being drawn.
    drawing_fin: bool,
    requests: Vec<Request>,
    /// What the Measure tool measures.
    measure: measure::Measure,
    /// Where a picture of the view is to go.
    save: Option<save::PictureTo>,
    /// The picture that `view.write_picture` is to write.
    picture: Option<egui::ColorImage>,
    /// The camera, area and cut of the view drawn last.
    drawn: Option<(Camera, Rect, Option<CutPlane>)>,
    /// Whether the Preview workspace shows the view.
    preview: bool,
    /// Whether the Support workspace shows the view.
    support: bool,
    /// The section of the Preview workspace; Prepare's is in the view state of the project.
    preview_section: Option<Section>,
    /// The looks of Prepare, Support and Preview, for as long as the program runs.
    choices: [look::Choices; 3],
    /// The box around what the view drew last, where a section without a position stands.
    around: Box3,
    /// The bar is to ask how many copies to make.
    copy_asked: bool,
    /// The distance and the turn switch last set in the bar.
    arrange: bars::ArrangeBar,
    /// The models the view drew last see-through.
    #[cfg(test)]
    faint: Vec<vulcan_graph::ObjectId>,
    /// The colours of the picture the view drew last.
    #[cfg(test)]
    worn: Option<picture::Worn>,
    /// How many findings and lines of the chosen issue's box the view drew last.
    #[cfg(test)]
    issues_drawn: [usize; 2],
}

impl Default for Shared {
    fn default() -> Shared {
        Shared {
            tool: Tool::default(),
            paint_target: None,
            paint_for: None,
            keep_on_plate: true,
            tool_in: None,
            told: ViewTold::default(),
            other: None,
            support_tool: SupportTool::default(),
            add_type: "Medium".to_owned(),
            add_shape: Shape::Tree,
            drawing_fin: false,
            requests: Vec::new(),
            measure: measure::Measure::default(),
            save: None,
            picture: None,
            drawn: None,
            preview: false,
            support: false,
            // The Preview workspace starts with a cut along the layers.
            preview_section: Some(Section {
                axis: SectionAxis::Layers,
                at_mm: 0.0,
            }),
            // Issues start off in Prepare, where the model itself is worked on.
            choices: [false, true, true].map(look::Choices::new),
            around: Box3 {
                min: DVec3::ZERO,
                max: DVec3::ZERO,
            },
            copy_asked: false,
            arrange: bars::ArrangeBar::default(),
            #[cfg(test)]
            faint: Vec::new(),
            #[cfg(test)]
            worn: None,
            #[cfg(test)]
            issues_drawn: [0; 2],
        }
    }
}

/// What of the view's state the status bar words its hint by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ViewTold {
    /// Escape has a step to take back.
    pub(crate) back: bool,
    /// The tool works on a chosen model and none is chosen.
    pub(crate) unchosen: bool,
    /// The Cut tool has a plane.
    pub(crate) plane: bool,
}

/// The 3D view as a mod of the engine, which holds its panel and window commands, and of the
/// window, which holds its view. Clones share the active tool and the view drawn last.
#[derive(Clone, Debug, Default)]
pub struct View3dUiMod {
    shared: Arc<Mutex<Shared>>,
}

impl View3dUiMod {
    /// Tells the view whether the Preview workspace shows it. There the cross-section starts on,
    /// along the layers, and the layer slider stands beside the picture.
    pub fn set_in_preview(&self, preview: bool) {
        lock(&self.shared).preview = preview;
    }

    /// Tells the view whether the Support workspace shows it. There its tools place and change
    /// supports.
    pub fn set_in_support(&self, support: bool) {
        lock(&self.shared).support = support;
    }

    /// Why the view cannot take the choice `option` of its command `command` now, for the slice
    /// `slice` of the plate; `None` while it can.
    pub(crate) fn refused(
        &self,
        slice: &SliceInfo,
        command: &str,
        option: &str,
    ) -> Option<View3dText> {
        look::refusal(&lock(&self.shared), slice, command, option)
    }

    /// Ends the tool when `shown` is not the workspace it was started in. A tool just turned on
    /// belongs to the workspace shown next, since what turns it on may show that workspace first.
    pub(crate) fn keep_tool(&self, shown: Workspace) {
        let mut shared = lock(&self.shared);
        if shared.tool != Tool::Select && *shared.tool_in.get_or_insert(shown) != shown {
            shared.tool = Tool::Select;
        }
    }

    /// What the view drawn last says in the status bar.
    pub(crate) fn told(&self) -> ViewTold {
        lock(&self.shared).told
    }

    /// The settings Arrange runs with: those last set in the bar of the view.
    pub(crate) fn arrange_settings(&self) -> ParamValues {
        lock(&self.shared).arrange.settings()
    }

    /// The choice id of the tool that is on.
    pub(crate) fn tool(&self) -> &'static str {
        lock(&self.shared).tool.id()
    }

    /// Whether the next click in the view chooses the other model of a combination.
    pub(crate) fn picking(&self) -> bool {
        lock(&self.shared).other.is_some()
    }

    /// Whether the brush takes the place of the support tools in the Support workspace.
    pub(crate) fn paints_supports(&self, session: &Session) -> bool {
        paints_supports(&self.shared, session)
    }

    /// The choice id of the support tool that is on in the Support workspace.
    pub fn support_tool(&self) -> &'static str {
        lock(&self.shared).support_tool.id()
    }

    /// What the next click in the Support workspace does to a fin; `None` when it does nothing to
    /// one.
    pub(crate) fn fin_hint(&self, ctx: &egui::Context) -> Option<View3dText> {
        let shared = lock(&self.shared);
        let draws = shared.support_tool == SupportTool::Add && shared.add_shape == Shape::Fin;
        supports::fin_click(ctx, draws, shared.drawing_fin)
    }

    /// Where the point `world`, in millimetres, is on the screen in the 3D view drawn last, in
    /// egui points; `None` before a view is drawn and for a point behind the camera or outside
    /// the view.
    pub(crate) fn screen_point(&self, world: DVec3) -> Option<Pos2> {
        let (camera, rect, _) = lock(&self.shared).drawn?;
        let size = DVec2::new(rect.width().into(), rect.height().into());
        let at = camera.project(world, size)?;
        let at = rect.min + egui::vec2(at.x as f32, at.y as f32);
        rect.contains(at).then_some(at)
    }
}

/// The key of the message that says why a model cannot be combined while it is the only one.
pub(crate) const NO_OTHER_MODEL: &str = "view.no_other_model";

/// Whether the Paint tool is on and the selected step is one of supports: what lets the brush work
/// in the Support workspace.
fn paints_supports(shared: &Mutex<Shared>, session: &Session) -> bool {
    let selected = session.selected_step();
    let step = selected.and_then(|step| session.editor().document().object(step));
    lock(shared).tool == Tool::Paint
        && step.is_some_and(|step| step.kind().to_string() == vulcan_graph::scene::SUPPORTS)
}

/// Whether an Escape press is free for the view: no field, menu or dialog takes it.
fn escape_free(ctx: &eframe::egui::Context, cx: &PanelContext<'_>) -> bool {
    !cx.keys_blocked()
        && !ctx.text_edit_focused()
        && !escape_claimed(ctx)
        && !eframe::egui::Popup::is_any_open(ctx)
}

fn panel_id() -> PanelId {
    PanelId::parse(PANEL).expect("the panel id is valid")
}

/// A schema of one required choice.
fn choice(
    id: &str,
    label: &str,
    options: impl IntoIterator<Item = (&'static str, &'static str)>,
) -> ParamSchema {
    let options = options
        .into_iter()
        .map(|(id, label)| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect();
    ParamSchema::new(vec![ParamDef {
        name: name(id),
        label: label.to_owned(),
        help: String::new(),
        ty: ParamType::Choice { options },
        default: None,
    }])
    .and_then(|schema| {
        schema.with_groups(vec![ParamGroup {
            id: QualifiedName::parse(&format!("view.{id}")).expect("the group id is qualified"),
            label: label.to_owned(),
            params: vec![name(id)],
        }])
    })
    .expect("one parameter in one group")
}

/// Registers `view.keep_on_plate`, the switch beside the numbers of Rotate and Scale.
fn register_keep_on_plate(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let held = Arc::clone(shared);
    let id = command_id("view.keep_on_plate");
    let label = View3dText::KeepOnPlate.english();
    let keep = CommandDef::new(id, label, move |_, params| {
        lock(&held).keep_on_plate = params.get(&name("on")) == Some(&Value::Bool(true));
        Ok(())
    });
    let on = section::param("on", "On", ParamType::Bool, Value::Bool(true));
    registrar.command(keep.with_params(section::schema(vec![on])).internal())
}

/// The key of the message that tells a distance measured by `view.measure_between`.
const MEASURED: &str = "view.measured";

/// Registers `view.measure`, which switches the Measure tool, and `view.measure_between`, which
/// measures between two places and tells the result.
fn register_measure(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let key = QualifiedName::parse(MEASURED).expect("a built-in message key is valid");
    let template = View3dText::Measured.english();
    registrar.message(MessageDef::new(key.clone(), template))?;

    let held = Arc::clone(shared);
    let label = View3dText::Measure.english();
    let id = command_id("view.measure");
    registrar.command(CommandDef::new(id, label, move |_, _| {
        let mut shared = lock(&held);
        shared.tool = if shared.tool == Tool::Measure {
            Tool::Select
        } else {
            Tool::Measure
        };
        shared.tool_in = None;
        shared.other = None;
        Ok(())
    }))?;

    let held = Arc::clone(shared);
    let id = command_id("view.measure_between");
    let between = CommandDef::new(id, "Measure between", move |context, params| {
        let place = |id| match params.get(&name(id)) {
            Some(&Value::Point3(at)) => Some(at),
            _ => None,
        };
        let (Some(from), Some(to)) = (place("from"), place("to")) else {
            return Ok(());
        };
        let mut shared = lock(&held);
        shared.tool = Tool::Measure;
        shared.other = None;
        shared.measure = measure::Measure::between(context.session().project(), from, to);
        let mut told = vulcan_graph::Message::new(key.clone());
        for (id, value) in measure::told(from, to) {
            told = told.with_arg(name(id), Value::Text(value));
        }
        context.say(told);
        Ok(())
    });
    let place = |id: &str, label: &str| ParamDef {
        name: name(id),
        label: label.to_owned(),
        help: "A place in the world, millimetres.".to_owned(),
        ty: ParamType::Point3,
        default: None,
    };
    let places = section::schema(vec![place("from", "From"), place("to", "To")]);
    registrar.command(between.with_params(places).internal())
}

fn chosen<'a>(params: &'a vulcan_cmd::ParamValues, id: &str) -> &'a str {
    match params.get(&name(id)) {
        Some(Value::Choice(choice)) => choice,
        _ => "",
    }
}

impl Mod for View3dUiMod {
    fn namespace(&self) -> &str {
        NAMESPACE
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let key = QualifiedName::parse(NO_OTHER_MODEL).expect("a built-in message key is valid");
        registrar.message(MessageDef::new(key, "Add another model first."))?;
        let shared = Arc::clone(&self.shared);
        let mut tool = CommandDef::new(command_id("view.tool"), "Tool", move |_, params| {
            let id = chosen(params, "tool");
            if let Some((tool, ..)) = Tool::ALL.into_iter().find(|(_, known, ..)| *known == id) {
                let mut shared = lock(&shared);
                shared.tool = tool;
                shared.tool_in = None;
                shared.other = None;
            }
            Ok(())
        })
        .with_params(choice(
            "tool",
            "Tool",
            Tool::ALL.map(|(_, id, label, _)| (id, label.english())),
        ));
        for (option, key) in [
            ("select", "V"),
            ("move", "W"),
            ("turn", "E"),
            ("scale", "R"),
            ("lay_on_face", "F"),
        ] {
            let chord = KeyChord::parse(key).expect("a built-in shortcut is valid");
            tool = tool.with_choice_shortcut(option, chord);
        }
        registrar.command(tool)?;
        let shared = Arc::clone(&self.shared);
        let id = command_id("view.pick_other");
        let other = CommandDef::new(id, "Pick another model", move |context, params| {
            let id = chosen(params, "do");
            let model = context.session().selection().primary();
            if let Some((other, ..)) = Combine::ALL.into_iter().find(|(_, known, ..)| *known == id)
            {
                let mut shared = lock(&shared);
                let revision = context.session().editor().document().revision();
                shared.other = model.map(|model| ((model, revision), other));
                // The click that is waited for is no dab of the brush.
                if shared.other.is_some() && shared.tool == Tool::Paint {
                    shared.tool = Tool::Select;
                }
            }
            Ok(())
        });
        registrar.command(other.with_params(choice(
            "do",
            "Do",
            Combine::ALL.map(|(_, id, _, label, _)| (id, label)),
        )))?;
        let shared = Arc::clone(&self.shared);
        let id = command_id("view.support_tool");
        let mut tool = CommandDef::new(id, "Support tool", move |_, params| {
            let id = chosen(params, "tool");
            let known = SupportTool::ALL.into_iter();
            if let Some((tool, ..)) = known.into_iter().find(|(_, known, ..)| *known == id) {
                let mut shared = lock(&shared);
                shared.support_tool = tool;
                // In the Support workspace the brush gives way to a support tool.
                if shared.tool == Tool::Paint {
                    shared.tool = Tool::Select;
                }
            }
            Ok(())
        })
        .with_params(choice(
            "tool",
            "Tool",
            SupportTool::ALL.map(|(_, id, label, ..)| (id, label.english())),
        ))
        .with_shortcut_workspace("support");
        for (_, option, _, _, key) in SupportTool::ALL {
            if let Some(key) = key {
                let chord = KeyChord::parse(key).expect("a built-in shortcut is valid");
                tool = tool.with_choice_shortcut(option, chord);
            }
        }
        registrar.command(tool)?;
        section::register(registrar, &self.shared)?;
        look::register(registrar, &self.shared)?;
        register_measure(registrar, &self.shared)?;
        register_keep_on_plate(registrar, &self.shared)?;
        paint::register(registrar, &self.shared)?;
        play::register(registrar, &self.shared)?;
        cube::register(registrar, &self.shared)?;
        save::register(registrar, &self.shared)?;

        let shared = Arc::clone(&self.shared);
        let id = command_id("view.copy");
        let label = View3dText::Duplicate.english();
        let copy = CommandDef::new(id, label, move |_, _| {
            lock(&shared).copy_asked = true;
            Ok(())
        });
        registrar.command(copy.internal())?;

        let shared = Arc::clone(&self.shared);
        let frame = CommandDef::new(command_id("view.frame"), "Frame", move |_, _| {
            lock(&shared).requests.push(Request::Frame);
            Ok(())
        });
        registrar.command(frame.with_shortcut(KeyChord {
            key: Key::Home,
            modifiers: Modifiers::default(),
        }))?;

        let shared = Arc::clone(&self.shared);
        let id = command_id("view.frame_all");
        let label = View3dText::FrameAll.english();
        registrar.command(CommandDef::new(id, label, move |_, _| {
            lock(&shared).requests.push(Request::FrameAll);
            Ok(())
        }))?;

        let shared = Arc::clone(&self.shared);
        let side = CommandDef::new(command_id("view.side"), "Look from", move |_, params| {
            if let Some(camera) = ViewCamera::from_id(chosen(params, "side")) {
                lock(&shared).requests.push(Request::Side(camera));
            }
            Ok(())
        });
        registrar.command(side.with_params(choice(
            "side",
            "Side",
            SIDES.map(|(camera, label)| (camera.id(), label.english())),
        )))?;

        let shared = Arc::clone(&self.shared);
        let projection = CommandDef::new(
            command_id("view.projection"),
            "Projection",
            move |_, params| {
                let perspective = chosen(params, "projection") == "perspective";
                lock(&shared)
                    .requests
                    .push(Request::Projection { perspective });
                Ok(())
            },
        );
        registrar.command(projection.with_params(choice(
            "projection",
            "Projection",
            [
                ("perspective", "Perspective"),
                ("orthographic", "Orthographic"),
            ],
        )))?;

        registrar.panel(PanelDef {
            id: panel_id(),
            label: "3D View".to_owned(),
            default_dock: DockSide::Center,
        })
    }
}

impl UiMod for View3dUiMod {
    fn namespace(&self) -> &str {
        NAMESPACE
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        let shared = Arc::clone(&self.shared);
        registrar.panel_view(
            &panel_id(),
            Arc::new(move || Box::new(view::View3dView::new(Arc::clone(&shared))) as _),
        )?;
        registrar.menu_item(VIEW_NAVIGATION, &command_id("view.frame"))?;
        registrar.menu_item(VIEW_NAVIGATION, &command_id("view.frame_all"))?;
        registrar.menu_item(VIEW_CAMERA, &command_id("view.side"))?;
        registrar.menu_item(VIEW_CAMERA, &command_id("view.projection"))?;
        registrar.menu_item(VIEW_MORE, &command_id("view.tool"))?;
        registrar.menu_item(VIEW_MORE, &command_id("view.support_tool"))?;
        registrar.menu_item(VIEW_MORE, &command_id("view.section"))?;
        for command in [
            "view.look",
            "view.body",
            "view.xray",
            "view.colours",
            "view.light",
            "view.measure",
            "view.play",
            "view.turntable",
            "view.save_picture",
            "view.copy_picture",
        ] {
            registrar.menu_item(VIEW_MORE, &command_id(command))?;
        }
        Ok(())
    }
}
