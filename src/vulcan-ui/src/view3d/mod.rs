// SPDX-License-Identifier: AGPL-3.0-only
//! The 3D view: its panel, its window commands and where a world point is on the screen.

mod bars;
mod drag;
mod lay;
mod menu;
mod picture;
mod scene;
mod section;
mod slider;
mod supports;
#[cfg(test)]
mod tests;
mod view;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eframe::egui::{Pos2, Rect};

use self::bars::View3dText;
use crate::TextKey;
use glam::{DVec2, DVec3};
use vulcan_cmd::{
    CommandDef, DockSide, Key, KeyChord, Mod, Modifiers, PanelDef, PanelId, Registrar,
    RegistryError, Value,
};
use vulcan_geom::Box3;
use vulcan_geom::view::ViewCamera;
use vulcan_graph::project::{Section, SectionAxis};
use vulcan_graph::{
    ChoiceOption, ParamDef, ParamGroup, ParamSchema, ParamType, ParamValues, QualifiedName,
};
use vulcan_render::{Camera, CutPlane};
use vulcan_support::Shape;

use crate::sections::{VIEW_CAMERA, VIEW_MORE, VIEW_NAVIGATION};
use crate::shell_mod::command_id;
use crate::{UiMod, UiRegistrar, UiRegistryError};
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
}

impl Tool {
    /// Every tool with its choice id and name.
    const ALL: [(Tool, &str, View3dText); 5] = [
        (Tool::Select, "select", View3dText::Select),
        (Tool::Move, "move", View3dText::Move),
        (Tool::Turn, "turn", View3dText::Turn),
        (Tool::Scale, "scale", View3dText::Scale),
        (Tool::LayOnFace, "lay_on_face", View3dText::LayOnFace),
    ];

    /// The choice id of this tool.
    fn id(self) -> &'static str {
        Tool::ALL
            .iter()
            .find(|(tool, ..)| *tool == self)
            .map_or("", |(_, id, _)| id)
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
    /// Every tool with its choice id, name and key.
    const ALL: [(SupportTool, &str, View3dText, Option<&str>); 3] = [
        (SupportTool::Select, "select", View3dText::Select, Some("V")),
        (SupportTool::Add, "add", View3dText::AddSupport, Some("S")),
        (SupportTool::Brace, "brace", View3dText::Brace, None),
    ];

    /// The choice id of this tool.
    fn id(self) -> &'static str {
        SupportTool::ALL
            .iter()
            .find(|(tool, ..)| *tool == self)
            .map_or("", |(_, id, ..)| id)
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
}

/// What the window commands set and the view reads.
#[derive(Debug)]
struct Shared {
    tool: Tool,
    support_tool: SupportTool,
    /// The type and the shape of the supports the Add tool puts.
    add_type: String,
    add_shape: Shape,
    requests: Vec<Request>,
    /// The camera, area and cut of the view drawn last.
    drawn: Option<(Camera, Rect, Option<CutPlane>)>,
    /// Whether the Preview workspace shows the view.
    preview: bool,
    /// Whether the Support workspace shows the view.
    support: bool,
    /// The section of the Preview workspace; Prepare's is in the view state of the project.
    preview_section: Option<Section>,
    /// The number of the project whose layer shown is chosen: the top layer once, then what
    /// `view.layer` says.
    topped: Option<u64>,
    /// The box around what the view drew last, where a section without a position stands.
    around: Box3,
    /// The bar is to ask how many copies to make.
    copy_asked: bool,
    /// The distance and the turn switch last set in the bar.
    arrange: bars::ArrangeBar,
}

impl Default for Shared {
    fn default() -> Shared {
        Shared {
            tool: Tool::default(),
            support_tool: SupportTool::default(),
            add_type: "Medium".to_owned(),
            add_shape: Shape::Tree,
            requests: Vec::new(),
            drawn: None,
            preview: false,
            support: false,
            // The Preview workspace starts with a cut along the layers.
            preview_section: Some(Section {
                axis: SectionAxis::Layers,
                at_mm: 0.0,
            }),
            topped: None,
            around: Box3 {
                min: DVec3::ZERO,
                max: DVec3::ZERO,
            },
            copy_asked: false,
            arrange: bars::ArrangeBar::default(),
        }
    }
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

    /// The settings Arrange runs with: those last set in the bar of the view.
    pub(crate) fn arrange_settings(&self) -> ParamValues {
        lock(&self.shared).arrange.settings()
    }

    /// The choice id of the tool that is on.
    pub(crate) fn tool(&self) -> &'static str {
        lock(&self.shared).tool.id()
    }

    /// The choice id of the support tool that is on in the Support workspace.
    pub fn support_tool(&self) -> &'static str {
        lock(&self.shared).support_tool.id()
    }

    /// Where the point `world`, in millimetres, is on the screen in the 3D view drawn last, in
    /// egui points; `None` before a view is drawn and for a point behind the camera or outside
    /// the view.
    pub(crate) fn screen_point(&self, world: DVec3) -> Option<Pos2> {
        let (camera, rect, _) = lock(&self.shared).drawn?;
        let size = DVec2::new(rect.width().into(), rect.height().into());
        let at = camera.project(world, size)?;
        let at = rect.min + eframe::egui::vec2(at.x as f32, at.y as f32);
        rect.contains(at).then_some(at)
    }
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
        let shared = Arc::clone(&self.shared);
        let mut tool = CommandDef::new(command_id("view.tool"), "Tool", move |_, params| {
            let id = chosen(params, "tool");
            if let Some((tool, ..)) = Tool::ALL.into_iter().find(|(_, known, _)| *known == id) {
                lock(&shared).tool = tool;
            }
            Ok(())
        })
        .with_params(choice(
            "tool",
            "Tool",
            Tool::ALL.map(|(_, id, label)| (id, label.english())),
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
        let id = command_id("view.support_tool");
        let mut tool = CommandDef::new(id, "Support tool", move |_, params| {
            let id = chosen(params, "tool");
            let known = SupportTool::ALL.into_iter();
            if let Some((tool, ..)) = known.into_iter().find(|(_, known, ..)| *known == id) {
                lock(&shared).support_tool = tool;
            }
            Ok(())
        })
        .with_params(choice(
            "tool",
            "Tool",
            SupportTool::ALL.map(|(_, id, label, _)| (id, label.english())),
        ))
        .with_shortcut_workspace("support");
        for (_, option, _, key) in SupportTool::ALL {
            if let Some(key) = key {
                let chord = KeyChord::parse(key).expect("a built-in shortcut is valid");
                tool = tool.with_choice_shortcut(option, chord);
            }
        }
        registrar.command(tool)?;
        section::register(registrar, &self.shared)?;

        let shared = Arc::clone(&self.shared);
        let id = command_id("view.copy");
        let label = View3dText::Copy.english();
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
        registrar.menu_item(VIEW_MORE, &command_id("view.section"))
    }
}
