// SPDX-License-Identifier: AGPL-3.0-only
//! The graph panel: the scene as a graph of models and groups, and the steps of one model as a
//! graph of steps.
//!
//! The view reads the project and queues commands; it changes nothing while it draws.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use vulcan_cmd::{CommandId, PanelId, Session};
use vulcan_graph::built_in_name as param;
use vulcan_graph::{GestureId, ObjectId, ParamValues, Value};

use crate::strings::define_texts;
use crate::{PanelContext, PanelView, UiMod, UiRegistrar, UiRegistryError};

mod canvas;
mod draw;
mod input;
mod level;
#[cfg(test)]
mod tests;

/// The command that takes folds apart, which acts on the marked steps.
const CMD_UNFOLD: &str = "graph.unfold";

use canvas::Canvas;
pub(crate) use level::name_of;

define_texts! {
    pub(crate) enum GraphText {
        Scene => "graph_view.scene" = "Scene",
        Separator => "graph_view.separator" = ">",
        Tidy => "graph_view.tidy" = "Tidy",
        Empty => "graph_view.empty" = "Nothing here yet. Import a model to start.",
        OneStep => "graph_view.one_step" = "1 step",
        Steps => "graph_view.steps" = "{count} steps",
        OneInside => "graph_view.one_inside" = "1 item",
        Inside => "graph_view.inside" = "{count} items",
        OneFolded => "graph_view.one_folded" = "1 step folded",
        FoldedSteps => "graph_view.folded_steps" = "{count} steps folded",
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
        SwitchTemplate => "graph_view.switch_template" = "Template: {name}",
        HintOn => "graph_view.hint.on" = "On\nRuns this step.",
        HintVisible => "graph_view.hint.visible" = "Visible\nShows or hides it in the view.",
        HintShown => "graph_view.hint.shown" = "Shown\nShows the model as it is after this step.",
        HintFinal => "graph_view.hint.final" = "Shown\nShows the finished model again.",
        HintTemplate => "graph_view.hint.template"
            = "Template\nShows this step's result faintly beside the one you work on.",
        ImportAlwaysOn => "graph_view.import_always_on" = "On\nImport is always on.",
        Output => "graph_view.output" = "Output of {name}",
        /// Hover text of an output.
        OutputHelp => "graph_view.output_help" = "Drag from here to use this result in another step.",
        /// Hover text of the word that shows all models.
        SceneHelp => "graph_view.scene_help" = "Shows all the models.",
        /// Hover text of Tidy.
        TidyHelp => "graph_view.tidy_help" = "Lines the boxes up neatly.",
        MenuOpen => "graph_view.menu.open" = "Open",
        MenuShow => "graph_view.menu.show" = "Show this step",
        MenuFinal => "graph_view.menu.final" = "Show final",
        MenuFreeze => "graph_view.menu.freeze" = "Freeze",
        MenuUnfreeze => "graph_view.menu.unfreeze" = "Unfreeze",
        MenuTemplate => "graph_view.menu.template" = "Template",
        MenuColour => "graph_view.menu.colour" = "Colour",
        MenuFold => "graph_view.menu.fold" = "Fold steps…",
        MenuUnfold => "graph_view.menu.unfold" = "Unfold",
        MenuOpenFold => "graph_view.menu.open_fold" = "Open fold",
        MenuCloseFold => "graph_view.menu.close_fold" = "Close fold",
        MenuFoldGroup => "graph_view.menu.fold_group" = "Fold group",
        MenuUnfoldGroup => "graph_view.menu.unfold_group" = "Unfold group",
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

/// What the graph view shows, which commands run from outside the panel act on.
#[derive(Debug, Default)]
struct Shared {
    /// The model whose steps are drawn; `None` for the scene.
    level: Option<ObjectId>,
    /// The steps selected along with the selected one.
    marked: BTreeSet<ObjectId>,
    /// Set while the panel has been drawn in the window's frame.
    drawn: bool,
    /// Set when the graph has been tidied from outside and is to be brought into view.
    frame: bool,
}

/// Registers the graph panel. Clones share what the view shows.
#[derive(Debug, Clone, Default)]
pub struct GraphUiMod {
    shared: Arc<Mutex<Shared>>,
}

impl GraphUiMod {
    /// The steps a command on several steps acts on: the marked ones while `selected` is among
    /// them, else `selected`.
    pub(crate) fn marked_steps(&self, selected: Option<ObjectId>) -> Vec<ObjectId> {
        let shared = lock(&self.shared);
        match selected {
            Some(step) if shared.marked.contains(&step) => shared.marked.iter().copied().collect(),
            selected => selected.into_iter().collect(),
        }
    }

    /// The settings the window sends with the command `command` that decide whether it can run.
    pub(crate) fn offered(&self, command: &CommandId, session: &Session) -> ParamValues {
        let marked = [CMD_UNFOLD, "graph.fold", "clipboard.copy", "clipboard.cut"];
        if !marked.contains(&command.to_string().as_str()) {
            return ParamValues::new();
        }
        let steps = self.marked_steps(session.selected_step());
        ParamValues::from([(param("steps"), Value::RefList(steps))])
    }

    /// Forgets the marks when the graph was not drawn since the last call: no list on the screen
    /// shows them as selected then.
    pub(crate) fn drop_hidden_marks(&self) {
        let mut shared = lock(&self.shared);
        if !std::mem::take(&mut shared.drawn) {
            shared.marked.clear();
        }
    }

    /// The level to tidy, which the view then brings into view.
    pub(crate) fn tidied_level(&self) -> Option<ObjectId> {
        let mut shared = lock(&self.shared);
        shared.frame = true;
        shared.level
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // Every change is a single assignment, so a panic elsewhere leaves it whole.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl UiMod for GraphUiMod {
    fn namespace(&self) -> &str {
        "graph"
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        let panel = PanelId::parse("graph.view").expect("a built-in panel id is valid");
        let shared = Arc::clone(&self.shared);
        let view = move || -> Box<dyn PanelView> {
            Box::new(GraphView {
                shared: Arc::clone(&shared),
                ..GraphView::default()
            })
        };
        registrar.panel_view(&panel, Arc::new(view))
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
    shared: Arc<Mutex<Shared>>,
}

impl PanelView for GraphView {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let session = cx.session();
        if self.project != Some(session.project()) {
            *self = GraphView {
                project: Some(session.project()),
                shared: Arc::clone(&self.shared),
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
        if std::mem::take(&mut lock(&self.shared).frame) {
            self.canvas.frame_after_layout();
        }
        let folds = session.open_folds();
        let level = level::build(cx, self.model, folds, &self.closed_groups);
        if self.model.is_some() {
            let session = cx.session();
            self.canvas
                .mark_pasted(&level, session.pasted_steps(), session.selected_step());
        }
        canvas::show(self, ui, cx, &level);
        let mut shared = lock(&self.shared);
        shared.drawn = true;
        shared.level = self.model;
        shared.marked.clone_from(&self.canvas.marked);
    }
}

impl GraphView {
    /// Shows the steps of `model`, or the scene.
    fn open(&mut self, model: Option<ObjectId>) {
        self.model = model;
        self.canvas = Canvas::default();
    }

    /// The row above the graph: the level shown, and Tidy.
    fn path(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let strings = cx.strings();
        let name = self.model.map(|model| name_of(cx.session(), model));
        let row = |ui: &mut egui::Ui| {
            ui.horizontal(|ui| {
                let scene = strings.text(GraphText::Scene);
                let scene = ui
                    .selectable_label(name.is_none(), scene)
                    .on_hover_text(strings.text(GraphText::SceneHelp));
                if scene.clicked() && name.is_some() {
                    self.open(None);
                }
                if let Some(name) = name {
                    ui.weak(strings.text(GraphText::Separator));
                    let _ = ui.selectable_label(true, name);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let tidy = ui
                        .button(strings.text(GraphText::Tidy))
                        .on_hover_text(strings.text(GraphText::TidyHelp));
                    if tidy.clicked() {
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
