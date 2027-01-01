// SPDX-License-Identifier: AGPL-3.0-only
//! The roles of a theme: every thing that has a colour of its own, with the name a theme file
//! writes, the name a person reads, what it colours and the group it is listed in.

use vulcan_cmd::IssueKind;

use crate::strings::define_texts;

/// The stock theme a theme starts from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Base {
    /// Light text on dark surfaces.
    #[default]
    Dark,
    /// Dark text on light surfaces.
    Light,
}

/// The groups the roles are listed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoleGroup {
    /// Panels, windows and their controls.
    Window,
    /// The graph panel.
    Graph,
    /// The 3D view.
    View,
    /// Marks on models, layers and lists.
    Marks,
    /// Colours that stand for a value on a scale.
    Scales,
}

/// Declares the roles from one list of rows, each a variant, its group, its id, the key of its
/// name and its name in English, then the key of its hover text and that text in English.
macro_rules! define_roles {
    ($($variant:ident: $group:ident, $id:literal, $key:literal = $name:literal,
        $help_key:literal = $help:literal;)*) => {
        /// A thing a theme gives a colour.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub(crate) enum Role {
            $(#[doc = $name] $variant,)*
        }

        define_texts! {
            pub(crate) enum RoleText {
                $($variant => $key = $name,)*
            }
        }

        define_texts! {
            pub(crate) enum RoleHelp {
                $($variant => $help_key = $help,)*
            }
        }

        impl Role {
            /// Every role, in the order a list shows them.
            pub(crate) const ALL: &'static [Role] = &[$(Role::$variant),*];

            /// The role's name in a theme file.
            pub(crate) fn id(self) -> &'static str {
                match self {
                    $(Role::$variant => $id,)*
                }
            }

            /// The group the role is listed in.
            pub(crate) fn group(self) -> RoleGroup {
                match self {
                    $(Role::$variant => RoleGroup::$group,)*
                }
            }

            /// The role's name as a person reads it.
            pub(crate) fn name(self) -> RoleText {
                match self {
                    $(Role::$variant => RoleText::$variant,)*
                }
            }

            /// What the role colours, in one sentence.
            pub(crate) fn help(self) -> RoleHelp {
                match self {
                    $(Role::$variant => RoleHelp::$variant,)*
                }
            }
        }
    };
}

define_roles! {
    Panel: Window, "panel", "theme.role.panel" = "Panel",
        "theme.role_help.panel" = "The background of panels and windows.";
    Field: Window, "field", "theme.role.field" = "Field",
        "theme.role_help.field" = "The background of text fields and check boxes.";
    Button: Window, "button", "theme.role.button" = "Button",
        "theme.role_help.button" = "The face of buttons.";
    Chosen: Window, "chosen", "theme.role.chosen" = "Chosen",
        "theme.role_help.chosen" = "The background of the chosen row, option or text.";
    Text: Window, "text", "theme.role.text" = "Text",
        "theme.role_help.text" = "Words and icons in the window.";
    WeakText: Window, "weak_text", "theme.role.weak_text" = "Weak text",
        "theme.role_help.weak_text" = "Hints and greyed text; in a light theme also the lines round fields.";
    Focus: Window, "focus", "theme.role.focus" = "Focus",
        "theme.role_help.focus" = "The outline of the button or box that has the keyboard. Text fields use Text.";
    Warning: Window, "warning", "theme.role.warning" = "Warning",
        "theme.role_help.warning" = "Words and marks that warn.";
    Error: Window, "error", "theme.role.error" = "Error",
        "theme.role_help.error" = "Words that say something went wrong.";
    StepBar: Window, "step_bar", "theme.role.step_bar" = "Step bar",
        "theme.role_help.step_bar" = "The bar over the 3D view while it shows a step's result.";
    Canvas: Graph, "canvas", "theme.role.canvas" = "Canvas",
        "theme.role_help.canvas" = "The background of the graph.";
    Node: Graph, "node", "theme.role.node" = "Node",
        "theme.role_help.node" = "The body of a node that has no colour of its own.";
    NodeText: Graph, "node_text", "theme.role.node_text" = "Node text",
        "theme.role_help.node_text" = "The words and icons on a node.";
    On: Graph, "on", "theme.role.on" = "On",
        "theme.role_help.on" = "The lit switch of a node that is on.";
    Shown: Graph, "shown", "theme.role.shown" = "Shown",
        "theme.role_help.shown" = "The ring and lit switch of the node whose result is shown.";
    Template: Graph, "template", "theme.role.template" = "Template",
        "theme.role_help.template" = "The lit Template switch of a node.";
    Allowed: Graph, "allowed", "theme.role.allowed" = "Allowed wire",
        "theme.role_help.allowed" = "Where a dragged wire can be dropped.";
    Port: Graph, "port", "theme.role.port" = "Port",
        "theme.role_help.port" = "The points wires join, and switches that are off.";
    Background: View, "background", "theme.role.background" = "Background",
        "theme.role_help.background" = "The space behind the plate in the 3D view.";
    Grid: View, "grid", "theme.role.grid" = "Grid",
        "theme.role_help.grid" = "The lines of the build plate and of the rulers.";
    Model: View, "model", "theme.role.model" = "Model",
        "theme.role_help.model" = "Models that are not selected.";
    Selected: View, "selected", "theme.role.selected" = "Selected",
        "theme.role_help.selected" = "Selected models.";
    Support: View, "support", "theme.role.support" = "Supports",
        "theme.role_help.support" = "Supports.";
    CutFace: View, "cut_face", "theme.role.cut_face" = "Cut face",
        "theme.role_help.cut_face" = "The face a cut or a section opens.";
    Handle: View, "handle", "theme.role.handle" = "Pointer handle",
        "theme.role_help.handle" = "What the pointer is over and can grab.";
    AxisX: View, "axis_x", "theme.role.axis_x" = "X",
        "theme.role_help.axis_x" = "The X axis and its handles.";
    AxisY: View, "axis_y", "theme.role.axis_y" = "Y",
        "theme.role_help.axis_y" = "The Y axis and its handles.";
    AxisZ: View, "axis_z", "theme.role.axis_z" = "Z",
        "theme.role_help.axis_z" = "The Z axis and its handles.";
    Measure: View, "measure", "theme.role.measure" = "Measuring",
        "theme.role_help.measure" = "The lines and numbers of a measurement.";
    Island: Marks, "island", "theme.role.island" = "Island",
        "theme.role_help.island" = "Marks parts of a layer that rest on nothing.";
    Overhang: Marks, "overhang", "theme.role.overhang" = "Overhang",
        "theme.role_help.overhang" = "Marks places that hang out without enough below them.";
    Trap: Marks, "trap", "theme.role.trap" = "Resin trap",
        "theme.role_help.trap" = "Marks hollows that keep resin in.";
    Cup: Marks, "cup", "theme.role.cup" = "Suction cup",
        "theme.role_help.cup" = "Marks hollows that pull on the film like a cup.";
    Outside: Marks, "outside", "theme.role.outside" = "Out of room",
        "theme.role_help.outside" = "Marks what does not fit the printer.";
    Empty: Marks, "empty", "theme.role.empty" = "Empty layers",
        "theme.role_help.empty" = "Marks layers with nothing to print.";
    New: Marks, "new", "theme.role.new" = "New",
        "theme.role_help.new" = "Supports, holes and attached models about to be added.";
    ChosenMark: Marks, "chosen_mark", "theme.role.chosen_mark" = "Chosen mark",
        "theme.role_help.chosen_mark" = "The box or outline round what is chosen in a list or view.";
    Lost: Marks, "lost", "theme.role.lost" = "Lost",
        "theme.role_help.lost" = "Places where a hand edit no longer finds the model.";
    Paint: Marks, "paint", "theme.role.paint" = "Paint",
        "theme.role_help.paint" = "Areas you paint.";
    Erase: Marks, "erase", "theme.role.erase" = "Erase",
        "theme.role_help.erase" = "The brush while it erases.";
    Face: Marks, "face", "theme.role.face" = "Flat face",
        "theme.role_help.face" = "The flat faces a model can lie on.";
    Stable: Marks, "stable", "theme.role.stable" = "Stable",
        "theme.role_help.stable" = "The centre of weight of a model that stands firm.";
    Unstable: Marks, "unstable", "theme.role.unstable" = "Unstable",
        "theme.role_help.unstable" = "The centre of weight of a model that may tip.";
    Failed: Marks, "failed", "theme.role.failed" = "Failed step",
        "theme.role_help.failed" = "Marks a step that failed, and the place it failed.";
    PeelLow: Scales, "peel_low", "theme.role.peel_low" = "Peel low",
        "theme.role_help.peel_low" = "Layers that pull little on the film.";
    PeelMiddle: Scales, "peel_middle", "theme.role.peel_middle" = "Peel middle",
        "theme.role_help.peel_middle" = "Layers that pull moderately on the film.";
    PeelHigh: Scales, "peel_high", "theme.role.peel_high" = "Peel high",
        "theme.role_help.peel_high" = "Layers that pull hard on the film.";
    PeelTop: Scales, "peel_top", "theme.role.peel_top" = "Peel top",
        "theme.role_help.peel_top" = "Layers that pull hardest on the film.";
    PeelGrowth: Scales, "peel_growth", "theme.role.peel_growth" = "Peel growth",
        "theme.role_help.peel_growth" = "Layers much larger than the one below.";
    Mild: Scales, "mild", "theme.role.mild" = "Mild overhang",
        "theme.role_help.mild" = "Surfaces that hang out a little.";
    Steep: Scales, "steep", "theme.role.steep" = "Steep overhang",
        "theme.role_help.steep" = "Surfaces that hang out far.";
    Bottom: Scales, "bottom", "theme.role.bottom" = "Bottom layers",
        "theme.role_help.bottom" = "The bottom layers of a print.";
    Transition: Scales, "transition", "theme.role.transition" = "Transition layers",
        "theme.role_help.transition" = "The layers between the bottom ones and the rest.";
    Contact: Scales, "contact", "theme.role.contact" = "Plate contact",
        "theme.role_help.contact" = "Where a model touches the plate.";
    LowUnderside: Scales, "low_underside", "theme.role.low_underside" = "Low underside",
        "theme.role_help.low_underside" = "Faces just above the plate that nothing holds.";
    Below: Scales, "below", "theme.role.below" = "Layer below",
        "theme.role_help.below" = "What only a layer below hardens, in a comparison.";
    Above: Scales, "above", "theme.role.above" = "Layer above",
        "theme.role_help.above" = "What only a layer above hardens, in a comparison.";
    Shared: Scales, "shared", "theme.role.shared" = "Shared pixels",
        "theme.role_help.shared" = "What all the compared layers harden.";
    Removed: Scales, "removed", "theme.role.removed" = "Removed pixels",
        "theme.role_help.removed" = "Pixels a fix takes out of a layer.";
    Added: Scales, "added", "theme.role.added" = "Added pixels",
        "theme.role_help.added" = "Pixels a fix puts into a layer.";
    Longer: Scales, "longer", "theme.role.longer" = "Lit longer",
        "theme.role_help.longer" = "Tints the pixels of a layer that are lit more than once.";
}

/// The role that marks problems of the kind `kind`.
pub(crate) fn issue_role(kind: IssueKind) -> Role {
    match kind {
        IssueKind::Island => Role::Island,
        IssueKind::Overhang => Role::Overhang,
        IssueKind::Trap => Role::Trap,
        IssueKind::Cup => Role::Cup,
        IssueKind::Bounds | IssueKind::Height => Role::Outside,
        IssueKind::Empty => Role::Empty,
    }
}
