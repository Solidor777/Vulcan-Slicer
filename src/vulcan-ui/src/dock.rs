// SPDX-License-Identifier: GPL-3.0-only
//! The dock: the tree of tabbed, resizable panes that fills the window between the menu bar
//! and the status bar, one layout for each workspace, and the file they are kept in.
//!
//! Each pane shows one panel. A saved tree is used when its panes name only panels of the
//! workspace, each once; a panel it lacks is added at its default side.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[cfg(test)]
use egui_tiles::Container;
use egui_tiles::{
    Behavior, Linear, LinearDir, SimplificationOptions, Tile, TileId, Tiles, Tree, UiResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};
use vulcan_cmd::{CommandId, PanelId};

use crate::panel_context::{PaneFocus, PanelEffect, PanelEnv};
use crate::settings_file::{SettingsError, SettingsFile, SettingsLoad};
use crate::strings::define_texts;
use crate::{PanelContext, PanelView, Strings, UiRegistry};

#[cfg(test)]
mod tests;

define_texts! {
    pub(crate) enum DockText {
        LayoutDefault => "dock.layout_default" = "The saved window layout does not fit this program, so the default layout is shown.",
        SettingsUnusable => "dock.settings_unusable" = "{file} could not be used and is left as it is: {detail}",
        /// Hover texts of the tabs of the panels.
        ViewTab => "dock.tab.view" = "Shows the models on the printer's plate.",
        ObjectsTab => "dock.tab.objects" = "Lists the models on the plate.",
        StepsTab => "dock.tab.steps" = "Lists what is done to the chosen model, in order.",
        HistoryTab => "dock.tab.history" = "Lists your changes, so you can go back.",
        IssuesTab => "dock.tab.issues" = "Lists what may go wrong when printing.",
        TasksTab => "dock.tab.tasks" = "Shows the work the program is doing now.",
        SettingsTab => "dock.tab.settings" = "Shows the settings of what is chosen.",
        LayerTab => "dock.tab.layer" = "Shows one layer, a thin slice of the print that hardens at once.",
        SliceSettingsTab => "dock.tab.slice_settings" = "How the models are cut into layers and lit.",
        SummaryTab => "dock.tab.summary" = "Shows how long the print takes and how much resin it needs.",
        PeelTab => "dock.tab.peel" = "Shows how hard each layer pulls on the print as it comes loose.",
        RulesTab => "dock.tab.rules" = "Says where supports (thin struts that hold the model up) go.",
        EditsTab => "dock.tab.edits" = "Lists the supports you changed by hand.",
        GraphTab => "dock.tab.graph" = "Shows the steps as boxes joined by lines.",
        ProfilerTab => "dock.tab.profiler" = "Shows how long each part of the program takes.",
    }
}

/// The hover text of the tab of the panel `panel`; none for a panel of a mod from outside.
fn tab_help(panel: &str) -> Option<DockText> {
    Some(match panel {
        "view.view3d" => DockText::ViewTab,
        "lists.objects" => DockText::ObjectsTab,
        "lists.steps" => DockText::StepsTab,
        "lists.history" => DockText::HistoryTab,
        "lists.issues" => DockText::IssuesTab,
        "lists.tasks" => DockText::TasksTab,
        "app.properties" => DockText::SettingsTab,
        "preview.layer" => DockText::LayerTab,
        "preview.settings" => DockText::SliceSettingsTab,
        "preview.summary" => DockText::SummaryTab,
        "preview.peel" => DockText::PeelTab,
        "support.rules" => DockText::RulesTab,
        "support.edits" => DockText::EditsTab,
        "graph.view" => DockText::GraphTab,
        "profiler.main" => DockText::ProfilerTab,
        _ => return None,
    })
}

/// The name of the layouts file in the config folder.
pub(crate) const LAYOUTS_FILE: &str = "layouts.json";

/// The version of the layouts file this program reads and writes.
pub(crate) const LAYOUTS_VERSION: u32 = 1;

/// The value of the `format` field of the layouts file.
pub(crate) const LAYOUTS_TAG: &str = "vulcan-layouts";

/// The share of the middle column's height the centre panels take by default.
const CENTRE_SHARE: f32 = 0.75;

/// The share of the middle column's height the bottom panels take by default.
const BOTTOM_SHARE: f32 = 0.25;

/// The panel whose tab counts the issues.
const ISSUES_PANEL: &str = "lists.issues";

/// The command that puts the current workspace's default layout back.
const RESET_LAYOUT: &str = "layout.reset";

/// The most containers a pane of a tree read from a file may sit inside. The docking library
/// walks a tree by recursion, so a deeper tree is refused before it can exhaust the stack.
const MAX_TREE_DEPTH: usize = 32;

/// A workspace: a layout of its own over the one project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workspace {
    /// The view of the plate and the lists.
    Prepare,
    /// The supports of the selected model.
    Support,
    /// The layers of the slice and what printing it takes.
    Preview,
}

impl Workspace {
    /// Every workspace.
    const ALL: [Workspace; 3] = [Workspace::Prepare, Workspace::Support, Workspace::Preview];

    /// The workspace's name in the layouts file and in the id of its tree.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Workspace::Prepare => "prepare",
            Workspace::Support => "support",
            Workspace::Preview => "preview",
        }
    }

    fn index(self) -> usize {
        match self {
            Workspace::Prepare => 0,
            Workspace::Support => 1,
            Workspace::Preview => 2,
        }
    }
}

/// The panels of one workspace, by where each goes in its default layout. Each inner list of
/// `left` and `right` is one tab group, and the groups of a column are stacked top to bottom.
#[derive(Clone, Debug, Default)]
pub(crate) struct Slots {
    /// The panels of the left column.
    pub(crate) left: Vec<Vec<PanelId>>,
    /// The panels of the middle of the window.
    pub(crate) centre: Vec<PanelId>,
    /// The panels under the centre.
    pub(crate) bottom: Vec<PanelId>,
    /// The panels of the right column.
    pub(crate) right: Vec<Vec<PanelId>>,
    /// The shares of the window's width of the left, middle and right columns.
    pub(crate) shares: [f32; 3],
    /// The panels above that are hidden in the default layout.
    pub(crate) closed: Vec<PanelId>,
    /// The panels above that are shown in the default layout and hidden in a saved layout that
    /// lacks them.
    pub(crate) added_closed: Vec<PanelId>,
}

/// A side of the default layout.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Centre,
    Bottom,
    Right,
}

impl Slots {
    /// Every tab group with its side, in layout order.
    fn groups(&self) -> impl Iterator<Item = (Side, &[PanelId])> {
        let left = self.left.iter().map(|group| (Side::Left, group.as_slice()));
        let middle = [
            (Side::Centre, self.centre.as_slice()),
            (Side::Bottom, self.bottom.as_slice()),
        ];
        let right = self
            .right
            .iter()
            .map(|group| (Side::Right, group.as_slice()));
        left.chain(middle).chain(right)
    }

    /// The panels the user can hide: those outside the centre.
    fn hideable(&self) -> BTreeSet<PanelId> {
        let outside = self.groups().filter(|(side, _)| *side != Side::Centre);
        outside
            .flat_map(|(_, group)| group.iter().cloned())
            .collect()
    }
}

/// One pane of the dock: the panel it shows.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct Pane {
    /// The text of the panel's id.
    pub(crate) panel: String,
}

/// One layout as the layouts file holds it.
#[derive(Deserialize)]
struct SavedLayout {
    /// The tree of panes.
    tree: Tree<Pane>,
    /// The id text of each hidden panel.
    hidden: Vec<String>,
}

/// One layout as it is written to the layouts file.
#[derive(Serialize)]
struct LayoutToSave<'a> {
    /// The tree of panes.
    tree: &'a Tree<Pane>,
    /// The id text of each hidden panel, in layout order.
    hidden: Vec<&'a str>,
}

/// The interface id of the tree of `workspace`.
fn tree_id(workspace: Workspace) -> egui::Id {
    egui::Id::unique(("vulcan_dock", workspace.key()))
}

/// A new pane for `panel`.
fn pane(panel: &PanelId) -> Pane {
    Pane {
        panel: panel.to_string(),
    }
}

/// Adds one tab container holding a pane for each of `panels`, and returns its tile. `None`,
/// and no tile, when there are no panels.
fn add_tabs(tiles: &mut Tiles<Pane>, panels: &[PanelId]) -> Option<TileId> {
    if panels.is_empty() {
        return None;
    }
    let panes = panels.iter().map(|panel| tiles.insert_pane(pane(panel)));
    let panes = panes.collect();
    Some(tiles.insert_tab_tile(panes))
}

/// Adds one container that lays the present tiles of `parts` out along `dir`, each with its
/// share of the space, and returns its tile. `None`, and no tile, when no part is present.
fn add_linear(
    tiles: &mut Tiles<Pane>,
    dir: LinearDir,
    parts: &[(Option<TileId>, f32)],
) -> Option<TileId> {
    let present = parts
        .iter()
        .filter_map(|(tile, share)| Some(((*tile)?, *share)));
    let present: Vec<(TileId, f32)> = present.collect();
    if present.is_empty() {
        return None;
    }
    let mut linear = Linear::new(dir, present.iter().map(|(tile, _)| *tile).collect());
    for (tile, share) in present {
        linear.shares.set_share(tile, share);
    }
    Some(tiles.insert_container(linear))
}

/// The default tree: the left column, then the centre panels over the bottom panels, then the
/// right column, side by side. A group with no panel is left out.
fn default_tree(workspace: Workspace, slots: &Slots) -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let column = |tiles: &mut Tiles<Pane>, groups: &[Vec<PanelId>]| {
        let rows: Vec<(Option<TileId>, f32)> = groups
            .iter()
            .map(|group| (add_tabs(tiles, group), 1.0))
            .collect();
        match rows.as_slice() {
            [(only, _)] => *only,
            _ => add_linear(tiles, LinearDir::Vertical, &rows),
        }
    };
    let left = column(&mut tiles, &slots.left);
    let centre = add_tabs(&mut tiles, &slots.centre);
    let bottom = add_tabs(&mut tiles, &slots.bottom);
    let right = column(&mut tiles, &slots.right);
    let rows = [(centre, CENTRE_SHARE), (bottom, BOTTOM_SHARE)];
    let middle = add_linear(&mut tiles, LinearDir::Vertical, &rows);
    let [left_share, middle_share, right_share] = slots.shares;
    let columns = [
        (left, left_share),
        (middle, middle_share),
        (right, right_share),
    ];
    let mut tree = match add_linear(&mut tiles, LinearDir::Horizontal, &columns) {
        Some(root) => Tree::new(tree_id(workspace), root, tiles),
        None => Tree::empty(tree_id(workspace)),
    };
    for panel in &slots.closed {
        if let Some(tile) = tile_of(&tree, &panel.to_string()) {
            tree.tiles.set_visible(tile, false);
        }
    }
    tree
}

/// The panes of `tree` in layout order: left to right and top to bottom, with the tabs of one
/// group in tab order. `None` when the tree is not a tree no deeper than `MAX_TREE_DEPTH`: a
/// tile is reached twice, a container names a tile that does not exist, or a pane sits inside
/// too many containers.
fn panes_in_order(tree: &Tree<Pane>) -> Option<Vec<(TileId, &Pane)>> {
    let mut panes = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pending: Vec<(TileId, usize)> = tree.root.map(|root| (root, 0)).into_iter().collect();
    while let Some((id, depth)) = pending.pop() {
        if !seen.insert(id.0) || depth > MAX_TREE_DEPTH {
            return None;
        }
        match tree.tiles.get(id)? {
            Tile::Pane(pane) => panes.push((id, pane)),
            Tile::Container(container) => {
                let children = container.children_vec().into_iter().rev();
                pending.extend(children.map(|child| (child, depth + 1)));
            }
        }
    }
    Some(panes)
}

/// The tile of the pane that shows the panel with the id text `panel`.
fn tile_of(tree: &Tree<Pane>, panel: &str) -> Option<TileId> {
    let mut panes = panes_in_order(tree).unwrap_or_default().into_iter();
    panes
        .find(|(_, pane)| pane.panel == panel)
        .map(|(tile, _)| tile)
}

/// Adds a pane for `panel` to `tree`, which lacks it: as a tab beside a panel of its own group,
/// else beside a panel of its side, else in a new group at that side of the window.
fn add_panel(tree: &mut Tree<Pane>, slots: &Slots, side: Side, group: &[PanelId], panel: &PanelId) {
    let same_side = slots.groups().filter(|(other, _)| *other == side);
    let neighbours = group.iter().chain(same_side.flat_map(|(_, group)| group));
    let parent = neighbours
        .filter_map(|other| tile_of(tree, &other.to_string()))
        .find_map(|tile| tree.tiles.parent_of(tile));
    let tile = tree.tiles.insert_pane(pane(panel));
    if let Some(Tile::Container(container)) = parent.and_then(|id| tree.tiles.get_mut(id)) {
        container.add_child(tile);
        return;
    }
    let tabs = tree.tiles.insert_tab_tile(vec![tile]);
    let Some(root) = tree.root else {
        tree.root = Some(tabs);
        return;
    };
    let [left, _, right] = slots.shares;
    let (dir, share) = match side {
        Side::Left => (LinearDir::Horizontal, left),
        Side::Right => (LinearDir::Horizontal, right),
        Side::Bottom => (LinearDir::Vertical, BOTTOM_SHARE),
        Side::Centre => (LinearDir::Horizontal, CENTRE_SHARE),
    };
    let added = (Some(tabs), share);
    let kept = (Some(root), 1.0 - share);
    let parts = match side {
        Side::Left => [added, kept],
        _ => [kept, added],
    };
    tree.root = add_linear(&mut tree.tiles, dir, &parts);
}

/// The tree of `layout`, without the panes of panels the workspace does not have, with each panel
/// of `slots` it lacks added and the panels of its hidden list hidden. An added panel that the
/// slots close is hidden too. `None` when the tree is not
/// usable: its panes name a panel of the workspace twice.
///
/// Visibility comes from the hidden list alone, whatever the tree's own record of it says, and
/// only a panel outside the centre is hidden.
fn usable_tree(layout: SavedLayout, slots: &Slots) -> Option<Tree<Pane>> {
    let SavedLayout {
        mut tree,
        mut hidden,
    } = layout;
    let mut expected: BTreeSet<String> = slots
        .groups()
        .flat_map(|(_, group)| group.iter().map(ToString::to_string))
        .collect();
    let known = expected.clone();
    let mut unknown = Vec::new();
    for (tile, pane) in panes_in_order(&tree)? {
        if !known.contains(&pane.panel) {
            unknown.push(tile);
        } else if !expected.remove(&pane.panel) {
            return None;
        }
    }
    for tile in unknown {
        tree.remove_recursively(tile);
    }
    for (side, group) in slots.groups() {
        for panel in group {
            if expected.contains(&panel.to_string()) {
                add_panel(&mut tree, slots, side, group, panel);
                if slots.closed.contains(panel) || slots.added_closed.contains(panel) {
                    hidden.push(panel.to_string());
                }
            }
        }
    }
    let all: Vec<TileId> = tree.tiles.tile_ids().collect();
    for tile in all {
        tree.tiles.set_visible(tile, true);
    }
    for panel in slots.hideable() {
        let text = panel.to_string();
        if hidden.contains(&text)
            && let Some(tile) = tile_of(&tree, &text)
        {
            tree.tiles.set_visible(tile, false);
        }
    }
    Some(tree)
}

/// The dock of one window.
pub(crate) struct Dock {
    /// The layouts file.
    file: SettingsFile,
    /// The message the load gave for a layouts file it could not use, kept to show again when a
    /// save finds nothing can be written. `None` when the file was usable or missing.
    unusable: Option<String>,
    /// The panels of each workspace.
    slots: [Slots; 3],
    /// The layout of each workspace.
    trees: [Tree<Pane>; 3],
    /// The workspace shown.
    workspace: Workspace,
    /// The panel the keyboard chose or the pointer last pressed in.
    focused: Option<PanelId>,
    /// Whether the focused pane has yet to be told that the keyboard chose it.
    focus_requested: bool,
    /// The rectangle each pane was drawn in during the last frame, in screen points.
    rects: Vec<(PanelId, egui::Rect)>,
    /// The view of each panel drawn so far, by the panel's id text. `None` for a panel with no
    /// registered view.
    views: BTreeMap<String, Option<Box<dyn PanelView>>>,
}

impl Dock {
    /// The dock over the panels of `slots`, the Prepare workspace's first, with the layouts of
    /// the file at `path`, and the status messages the load gave.
    ///
    /// A missing file gives the default layouts. A file that cannot be used gives the default
    /// layouts and a message that names it, and is not written in this run. A workspace whose
    /// saved layout is not usable with its panels gets its default layout and a message, and the
    /// file stays writable.
    pub(crate) fn load(path: PathBuf, slots: [Slots; 3], strings: &Strings) -> (Dock, Vec<String>) {
        let trees = Workspace::ALL.map(|w| default_tree(w, &slots[w.index()]));
        let mut dock = Dock {
            file: SettingsFile::new(path, LAYOUTS_TAG, LAYOUTS_VERSION),
            unusable: None,
            slots,
            trees,
            workspace: Workspace::Prepare,
            focused: None,
            focus_requested: false,
            rects: Vec::new(),
            views: BTreeMap::new(),
        };
        let mut messages = Vec::new();
        match dock.file.load(|object| Ok(object.clone())) {
            SettingsLoad::Missing => {}
            SettingsLoad::Loaded(saved) => {
                let mut refused = false;
                for workspace in Workspace::ALL {
                    let Some(layout) = saved.get(workspace.key()) else {
                        continue;
                    };
                    let at = workspace.index();
                    let tree = serde_json::from_value(layout.clone())
                        .ok()
                        .and_then(|layout| usable_tree(layout, &dock.slots[at]));
                    match tree {
                        Some(tree) => dock.trees[at] = tree,
                        None => refused = true,
                    }
                }
                if refused {
                    messages.push(strings.text(DockText::LayoutDefault).to_owned());
                }
            }
            SettingsLoad::Unusable { message } => {
                let file = dock.file.path().display().to_string();
                let args = [("file", file.as_str()), ("detail", message.as_str())];
                let text = strings.format(DockText::SettingsUnusable, &args);
                dock.unusable = Some(text.clone());
                messages.push(text);
            }
        }
        (dock, messages)
    }

    /// The message the load gave for a layouts file it could not use, if it could not.
    pub(crate) fn unusable_message(&self) -> Option<&str> {
        self.unusable.as_deref()
    }

    /// The workspace shown.
    pub(crate) fn workspace(&self) -> Workspace {
        self.workspace
    }

    /// Shows the layout of `workspace`.
    pub(crate) fn show_workspace(&mut self, workspace: Workspace) {
        if self.workspace != workspace {
            self.workspace = workspace;
            self.focused = None;
            self.focus_requested = false;
            self.rects.clear();
        }
    }

    /// Puts the default layout of the current workspace back.
    pub(crate) fn reset(&mut self) {
        let at = self.workspace.index();
        self.trees[at] = default_tree(self.workspace, &self.slots[at]);
    }

    /// The tree of the current workspace.
    fn tree(&self) -> &Tree<Pane> {
        &self.trees[self.workspace.index()]
    }

    /// The panes of the current layout, in layout order.
    fn panes(&self) -> Vec<(TileId, &Pane)> {
        panes_in_order(self.tree()).unwrap_or_default()
    }

    /// The tile of the pane that shows `panel`.
    fn pane_tile(&self, panel: &PanelId) -> Option<TileId> {
        tile_of(self.tree(), &panel.to_string())
    }

    /// Makes `panel` the open tab of its group in the current layout.
    pub(crate) fn show_panel(&mut self, panel: &PanelId) {
        if let Some(tile) = self.pane_tile(panel) {
            self.bring_forward(tile);
        }
    }

    /// Shows `panel` if it is hidden and makes it the open tab of its group.
    pub(crate) fn reveal(&mut self, panel: &PanelId) {
        if let Some(tile) = self.pane_tile(panel) {
            self.trees[self.workspace.index()]
                .tiles
                .set_visible(tile, true);
            self.bring_forward(tile);
        }
    }

    /// Makes the pane `tile` the open tab of each tab group it sits in.
    fn bring_forward(&mut self, tile: TileId) {
        self.trees[self.workspace.index()].make_active(|id, _| id == tile);
    }

    /// Hides `panel` if it is shown and shows it if it is hidden, in place. A panel that
    /// comes back is the open tab of its group. Hiding the focused panel leaves no panel
    /// focused.
    ///
    /// Returns false, and changes nothing, for a centre panel or a panel the layout lacks.
    pub(crate) fn toggle(&mut self, panel: &PanelId) -> bool {
        if !self.slots[self.workspace.index()]
            .hideable()
            .contains(panel)
        {
            return false;
        }
        let Some(tile) = self.pane_tile(panel) else {
            return false;
        };
        let tiles = &mut self.trees[self.workspace.index()].tiles;
        let show = !tiles.is_visible(tile);
        tiles.set_visible(tile, show);
        if show {
            self.bring_forward(tile);
        } else if self.focused.as_ref() == Some(panel) {
            self.focused = None;
            self.focus_requested = false;
        }
        true
    }

    /// Whether `panel` is in the layout and not hidden.
    #[cfg(test)]
    pub(crate) fn is_visible(&self, panel: &PanelId) -> bool {
        let tile = self.pane_tile(panel);
        tile.is_some_and(|tile| self.tree().tiles.is_visible(tile))
    }

    /// The panels that are not hidden, in layout order. A panel behind another tab of its
    /// group is not hidden.
    pub(crate) fn visible_panels(&self) -> Vec<PanelId> {
        let shown = self.panes().into_iter();
        let shown = shown.filter(|(tile, _)| self.tree().tiles.is_visible(*tile));
        shown
            .filter_map(|(_, pane)| PanelId::parse(&pane.panel).ok())
            .collect()
    }

    /// The layout of `workspace` as the layouts file holds a layout.
    fn layout_json(&self, workspace: Workspace) -> Result<Json, serde_json::Error> {
        let tree = &self.trees[workspace.index()];
        let panes = panes_in_order(tree).unwrap_or_default().into_iter();
        let hidden = panes.filter(|(tile, _)| !tree.tiles.is_visible(*tile));
        serde_json::to_value(LayoutToSave {
            tree,
            hidden: hidden.map(|(_, pane)| pane.panel.as_str()).collect(),
        })
    }

    /// Gives the panel focus to the next panel that is not hidden, in layout order, going
    /// round to the first after the last. With no panel focused, the first one gets it.
    ///
    /// The pane becomes the open tab of its group, and is told once that the keyboard chose
    /// it.
    pub(crate) fn focus_next(&mut self) {
        let shown = self.visible_panels();
        let at = self.focused.as_ref();
        let at = at.and_then(|focused| shown.iter().position(|panel| panel == focused));
        let next = at.map_or(0, |at| (at + 1) % shown.len().max(1));
        let Some(panel) = shown.get(next) else {
            return;
        };
        if let Some(tile) = self.pane_tile(panel) {
            self.bring_forward(tile);
        }
        self.focused = Some(panel.clone());
        self.focus_requested = true;
    }

    /// The key panel: the panel whose pane, as drawn in the last frame, holds `pointer`, else the
    /// panel that has the panel focus. A pane is the whole area the dock gives its panel, grid and
    /// top bar included.
    pub(crate) fn key_panel(&self, pointer: Option<egui::Pos2>) -> Option<PanelId> {
        let under = pointer.and_then(|at| {
            let found = self.rects.iter().find(|(_, rect)| rect.contains(at));
            found.map(|(panel, _)| panel.clone())
        });
        under.or_else(|| self.focused.clone())
    }

    /// The panel that has the panel focus.
    #[cfg(test)]
    pub(crate) fn focused(&self) -> Option<&PanelId> {
        self.focused.as_ref()
    }

    /// Whether `a` and `b` are tabs of one group.
    #[cfg(test)]
    pub(crate) fn same_tab_group(&self, a: &PanelId, b: &PanelId) -> bool {
        let group = |panel| {
            let parent = self.tree().tiles.parent_of(self.pane_tile(panel)?)?;
            let container = self.tree().tiles.get_container(parent)?;
            matches!(container, Container::Tabs(_)).then_some(parent)
        };
        group(a).is_some() && group(a) == group(b)
    }

    /// Writes the layouts to the layouts file. Returns `Ok(false)`, and writes nothing, when the
    /// file was found unusable in this run.
    pub(crate) fn save(&self) -> Result<bool, SettingsError> {
        let mut body = Map::new();
        for workspace in Workspace::ALL {
            let layout = self
                .layout_json(workspace)
                .map_err(|error| SettingsError::Io {
                    path: self.file.path().to_path_buf(),
                    message: error.to_string(),
                })?;
            body.insert(workspace.key().to_owned(), layout);
        }
        self.file.save(body)
    }

    /// The rectangle `panel` was drawn in during the last frame, in screen points from the
    /// content's top left, or `None` when the panel was not drawn.
    pub(crate) fn panel_rect(&self, panel: &PanelId) -> Option<egui::Rect> {
        self.rects
            .iter()
            .find(|(drawn, _)| drawn == panel)
            .map(|(_, rect)| *rect)
    }

    /// Draws the current layout into all of `ui`.
    ///
    /// A pane draws the registered view of its panel, made once from the factory in `views`,
    /// or else the panel's content. What a pane asks for is added to `effects`.
    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        env: PanelEnv<'_>,
        views: &UiRegistry,
        effects: &mut Vec<PanelEffect>,
    ) {
        self.rects.clear();
        let at = self.workspace.index();
        let hideable = self.slots[at].hideable();
        let mut behavior = DockBehavior {
            env,
            factories: views,
            views: &mut self.views,
            hideable: &hideable,
            focused: &mut self.focused,
            focus_requested: &mut self.focus_requested,
            rects: &mut self.rects,
            effects,
        };
        self.trees[at].ui(&mut behavior, ui);
    }
}

/// How the dock's tree draws its panes and tabs in one frame.
struct DockBehavior<'a> {
    /// The session and the user's settings.
    env: PanelEnv<'a>,
    /// The view factory of each panel that has one.
    factories: &'a UiRegistry,
    /// The view of each panel drawn so far.
    views: &'a mut BTreeMap<String, Option<Box<dyn PanelView>>>,
    /// The panels the user can hide.
    hideable: &'a BTreeSet<PanelId>,
    /// The panel that has the panel focus.
    focused: &'a mut Option<PanelId>,
    /// Whether the focused pane has yet to be told that the keyboard chose it.
    focus_requested: &'a mut bool,
    /// Where each pane's rectangle is recorded.
    rects: &'a mut Vec<(PanelId, egui::Rect)>,
    /// Where the panes queue what they ask for.
    effects: &'a mut Vec<PanelEffect>,
}

impl DockBehavior<'_> {
    /// Draws the registered view of `panel` into `ui`, made once from its factory.
    fn draw_view(&mut self, ui: &mut egui::Ui, panel: &PanelId, focus: PaneFocus) {
        vulcan_prof::scope!(crate::prof::UI, "panel");
        let factories = self.factories;
        let made = || factories.panel_view(panel).map(|make| make());
        let view = self.views.entry(panel.to_string()).or_insert_with(made);
        let mut context = PanelContext::new(self.env, panel, focus, self.effects);
        if let Some(view) = view {
            view.ui(ui, &mut context);
        }
    }
}

impl Behavior<Pane> for DockBehavior<'_> {
    fn pane_ui(&mut self, ui: &mut egui::Ui, _tile_id: TileId, pane: &mut Pane) -> UiResponse {
        let Ok(panel) = PanelId::parse(&pane.panel) else {
            return UiResponse::None;
        };
        let area = ui.max_rect();
        self.rects.push((panel.clone(), area));
        let registry = self.env.session().registry();
        if let Some(def) = registry.panel(&panel) {
            let id = ui.scope_id().with("control_panel");
            crate::control::name_panel(ui.ctx(), id, area, &def.label);
        }
        let pressed = ui.input(|input| {
            input.pointer.primary_pressed()
                || input.pointer.button_pressed(egui::PointerButton::Secondary)
        });
        if pressed && ui.rect_contains_pointer(area) {
            *self.focused = Some(panel.clone());
        }
        let focused = self.focused.as_ref() == Some(&panel);
        let focus = PaneFocus {
            focused,
            requested: focused && std::mem::take(self.focus_requested),
        };
        self.draw_view(ui, &panel, focus);
        if focused {
            let stroke = ui.visuals().widgets.active.bg_stroke;
            ui.painter()
                .rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
        }
        UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        let panel = PanelId::parse(&pane.panel).ok();
        let def = panel.and_then(|panel| self.env.session().registry().panel(&panel));
        match def {
            Some(def) if pane.panel == ISSUES_PANEL => {
                crate::lists::issues::tab_title(self.env, &def.label).into()
            }
            Some(def) => def.label.as_str().into(),
            None => pane.panel.as_str().into(),
        }
    }

    /// A secondary click on a tab opens a menu: the show-or-hide command of the tab's panel,
    /// for a panel that can be hidden, and the command that resets the layout.
    fn on_tab_button(
        &mut self,
        tiles: &mut Tiles<Pane>,
        tile_id: TileId,
        button_response: egui::Response,
    ) -> egui::Response {
        let pane = tiles.get_pane(&tile_id);
        let Some(panel) = pane.and_then(|pane| PanelId::parse(&pane.panel).ok()) else {
            return button_response;
        };
        let button_response = match pane.and_then(|pane| tab_help(&pane.panel)) {
            Some(help) => button_response.on_hover_text(self.env.strings.text(help)),
            None => button_response,
        };
        button_response.context_menu(|ui| {
            let focus = PaneFocus::default();
            let mut context = PanelContext::new(self.env, &panel, focus, self.effects);
            let toggle = self.env.toggles.iter().find(|(_, of)| **of == panel);
            if self.hideable.contains(&panel)
                && let Some((command, _)) = toggle
            {
                context.command_menu_item(ui, command);
            }
            let reset = CommandId::parse(RESET_LAYOUT).expect("a qualified name");
            context.command_menu_item(ui, &reset);
        });
        button_response
    }

    /// Every pane keeps a tab, so every panel has a title and a tab menu.
    fn simplification_options(&self) -> SimplificationOptions {
        SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..SimplificationOptions::default()
        }
    }

    /// The library's own tab-cycling chords are off, so the dock handles no chord of its own.
    /// Command and tool shortcuts are keymap bindings, where the user can see and change them.
    fn cycle_tabs_with_keyboard(&self) -> bool {
        false
    }
}
