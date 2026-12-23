// SPDX-License-Identifier: AGPL-3.0-only
//! The graph panel: the scene as a graph of models and groups, and the steps of one model as a
//! graph of steps.
//!
//! The view reads the project and queues commands; it changes nothing while it draws.

use std::collections::BTreeSet;

use vulcan_cmd::{CommandId, PanelId};
use vulcan_graph::{GestureId, ObjectId, ParamName, ParamValues, Value};

use crate::strings::define_texts;
use crate::{PanelContext, PanelView, UiMod, UiRegistrar, UiRegistryError};

mod canvas;
mod draw;
mod input;
mod level;

use canvas::Canvas;

define_texts! {
    pub(crate) enum GraphText {
        Scene => "graph_view.scene" = "Scene",
        Separator => "graph_view.separator" = ">",
        Tidy => "graph_view.tidy" = "Tidy",
        Empty => "graph_view.empty" = "Nothing here yet. Import an STL file to start.",
        EmptyGroup => "graph_view.empty_group" = "Drag models here",
        OneStep => "graph_view.one_step" = "1 step",
        Steps => "graph_view.steps" = "{count} steps",
        OneInside => "graph_view.one_inside" = "1 item",
        Inside => "graph_view.inside" = "{count} items",
        OneFolded => "graph_view.one_folded" = "1 step folded",
        FoldedSteps => "graph_view.folded_steps" = "{count} steps folded",
        Updating => "graph_view.updating" = "Updating",
        Waiting => "graph_view.waiting" = "waiting for step {number}",
        WaitingUnnumbered => "graph_view.waiting_unnumbered" = "waiting for an earlier step",
        StepFailed => "graph_view.step_failed" = "step {number}: {reason}",
        Off => "graph_view.off" = "Off",
        Unknown => "graph_view.unknown" = "This version does not know this step.",
        KeptOld => "graph_view.kept_old" = "Frozen; the steps before it have changed.",
        Frozen => "graph_view.frozen" = "Frozen",
        SwitchOn => "graph_view.switch_on" = "On: {name}",
        SwitchVisible => "graph_view.switch_visible" = "Visible: {name}",
        SwitchShown => "graph_view.switch_shown" = "Show: {name}",
        ShowFinal => "graph_view.show_final" = "Show final: {name}",
        ImportAlwaysOn => "graph_view.import_always_on" = "Import is always on.",
        Output => "graph_view.output" = "Output of {name}",
        MenuOpen => "graph_view.menu.open" = "Open",
        MenuShow => "graph_view.menu.show" = "Show this step",
        MenuFinal => "graph_view.menu.final" = "Show final",
        MenuFreeze => "graph_view.menu.freeze" = "Freeze",
        MenuUnfreeze => "graph_view.menu.unfreeze" = "Unfreeze",
        MenuColour => "graph_view.menu.colour" = "Colour",
        MenuFold => "graph_view.menu.fold" = "Fold steps…",
        MenuUnfold => "graph_view.menu.unfold" = "Unfold",
        MenuOpenFold => "graph_view.menu.open_fold" = "Open fold",
        MenuCloseFold => "graph_view.menu.close_fold" = "Close fold",
        MenuFoldGroup => "graph_view.menu.fold_group" = "Fold group",
        MenuUnfoldGroup => "graph_view.menu.unfold_group" = "Unfold group",
        FoldTitle => "graph_view.fold.title" = "Fold steps",
        FoldName => "graph_view.fold.name" = "Name",
        FoldDefault => "graph_view.fold.default" = "Fold",
        FoldOk => "graph_view.fold.ok" = "Fold",
        FoldCancel => "graph_view.fold.cancel" = "Cancel",
        NoColour => "graph_view.colour.none" = "No colour",
        Red => "graph_view.colour.red" = "Red",
        Orange => "graph_view.colour.orange" = "Orange",
        Yellow => "graph_view.colour.yellow" = "Yellow",
        Green => "graph_view.colour.green" = "Green",
        Blue => "graph_view.colour.blue" = "Blue",
        Purple => "graph_view.colour.purple" = "Purple",
    }
}

/// The colours a node can be given, each with its name.
const COLOURS: [(GraphText, &str); 6] = [
    (GraphText::Red, "#d9615c"),
    (GraphText::Orange, "#e8a04c"),
    (GraphText::Yellow, "#f2c94c"),
    (GraphText::Green, "#7ac943"),
    (GraphText::Blue, "#8fc1ff"),
    (GraphText::Purple, "#9b7fe0"),
];

/// Registers the graph panel.
#[derive(Debug, Clone, Copy, Default)]
pub struct GraphUiMod;

impl UiMod for GraphUiMod {
    fn namespace(&self) -> &str {
        "graph"
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        let panel = PanelId::parse("graph.view").expect("a built-in panel id is valid");
        registrar.panel_view(
            &panel,
            std::sync::Arc::new(|| Box::new(GraphView::default())),
        )
    }
}

/// The view of the graph panel.
#[derive(Default)]
pub(crate) struct GraphView {
    /// The model whose steps are drawn; `None` for the scene.
    model: Option<ObjectId>,
    /// The number of the project the state belongs to.
    project: Option<u64>,
    /// The groups drawn as one node.
    closed_groups: BTreeSet<ObjectId>,
    /// The layout, the camera and the drag under way.
    canvas: Canvas,
    /// The steps to fold and the name typed so far, while the name is asked.
    naming: Option<(Vec<ObjectId>, String)>,
}

impl PanelView for GraphView {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let session = cx.session();
        if self.project != Some(session.project()) {
            *self = GraphView {
                project: Some(session.project()),
                ..GraphView::default()
            };
        }
        let document = session.editor().document();
        if self
            .model
            .is_some_and(|model| document.object(model).is_none())
        {
            self.open(None);
        }
        self.path(ui, cx);
        self.go_up_by_key(ui, cx);
        let folds = session.open_folds();
        let level = level::build(cx, self.model, folds, &self.closed_groups);
        canvas::show(self, ui, cx, &level);
        self.ask_fold_name(ui, cx);
    }
}

impl GraphView {
    /// Shows the steps of `model`, or the scene.
    fn open(&mut self, model: Option<ObjectId>) {
        self.model = model;
        self.canvas = Canvas::default();
        self.naming = None;
    }

    /// The row above the graph: the level shown, and Tidy.
    fn path(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let strings = cx.strings();
        let name = self.model.map(|model| level::name_of(cx, model));
        let row = |ui: &mut egui::Ui| {
            ui.horizontal(|ui| {
                let scene = strings.text(GraphText::Scene);
                if ui.selectable_label(name.is_none(), scene).clicked() && name.is_some() {
                    self.open(None);
                }
                if let Some(name) = name {
                    ui.weak(strings.text(GraphText::Separator));
                    let _ = ui.selectable_label(true, name);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(strings.text(GraphText::Tidy)).clicked() {
                        self.tidy(cx);
                    }
                });
            })
        };
        crate::theme::panel(ui, row);
    }

    /// Lets the automatic layout place every node of the level again and brings them into view.
    fn tidy(&mut self, cx: &mut PanelContext<'_>) {
        self.canvas.frame_after_layout();
        run(cx, "graph.tidy", [("model", Value::Ref(self.model))], None);
    }

    /// Backspace goes from the steps of a model up to the scene.
    fn go_up_by_key(&mut self, ui: &egui::Ui, cx: &PanelContext<'_>) {
        let here = cx.has_panel_focus() || ui.rect_contains_pointer(ui.max_rect());
        let typing = ui.ctx().egui_wants_keyboard_input();
        if self.model.is_some()
            && here
            && !typing
            && !cx.keys_blocked()
            && ui.input(|input| input.key_pressed(egui::Key::Backspace))
        {
            self.open(None);
        }
    }

    /// The window that asks what a new fold is called.
    fn ask_fold_name(&mut self, ui: &egui::Ui, cx: &mut PanelContext<'_>) {
        let Some((steps, name)) = &mut self.naming else {
            return;
        };
        let strings = cx.strings();
        let mut chosen = None;
        let modal = egui::Modal::new(egui::Id::unique("graph.fold_name")).show(ui.ctx(), |ui| {
            ui.heading(strings.text(GraphText::FoldTitle));
            let label = ui.label(strings.text(GraphText::FoldName));
            let field = ui.text_edit_singleline(name).labelled_by(label.id);
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ui.button(strings.text(GraphText::FoldOk)).clicked() || entered {
                    chosen = Some(true);
                }
                if ui.button(strings.text(GraphText::FoldCancel)).clicked() {
                    chosen = Some(false);
                }
            });
        });
        if modal.should_close() {
            chosen = chosen.or(Some(false));
        }
        if chosen == Some(true) {
            let settings = [
                ("steps", Value::RefList(steps.clone())),
                ("name", Value::Text(name.clone())),
            ];
            run(cx, "graph.fold", settings, None);
        }
        if chosen.is_some() {
            self.naming = None;
        }
    }
}

/// Queues the command `id` with the given settings.
fn run<const N: usize>(
    cx: &mut PanelContext<'_>,
    id: &str,
    settings: [(&str, Value); N],
    gesture: Option<GestureId>,
) {
    let id = CommandId::parse(id).expect("a built-in command id is valid");
    let settings: ParamValues = settings
        .into_iter()
        .map(|(name, value)| (param(name), value))
        .collect();
    cx.run_command(id, settings, gesture);
}

/// Draws the fold `fold` open or closed.
fn set_fold_open(cx: &mut PanelContext<'_>, fold: ObjectId, open: bool) {
    let settings = [
        ("fold", Value::Ref(Some(fold))),
        ("open", Value::Bool(open)),
    ];
    run(cx, "graph.open_fold", settings, None);
}

/// The setting name `name`.
fn param(name: &str) -> ParamName {
    ParamName::new(name).expect("a built-in name is valid")
}
