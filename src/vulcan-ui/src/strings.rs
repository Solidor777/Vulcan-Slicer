// SPDX-License-Identifier: GPL-3.0-only
//! The strings the interface shows. A fixed string is a variant of a text list made by
//! `define_texts`, which holds its English. A message is read through the registry that holds its
//! English.

use std::sync::Arc;

use vulcan_cmd::Registry;
use vulcan_graph::Message;

#[cfg(test)]
mod tests;

/// One fixed string of the interface.
pub trait TextKey: Copy + 'static {
    /// The string's name: lower-case words joined by dots.
    fn key(self) -> &'static str;
    /// The string in English, with any `{name}` placeholders.
    fn english(self) -> &'static str;
    /// Every variant, in declaration order.
    #[cfg(test)]
    const ALL: &'static [Self];
}

/// Declares an enum of fixed strings from one list of rows, each a variant, its key and its
/// English, and implements `TextKey` for it. The documentation of a variant ends with its English.
macro_rules! define_texts {
    ($vis:vis enum $name:ident {
        $($(#[doc = $doc:literal])* $variant:ident => $key:literal = $english:literal),* $(,)?
    }) => {
        /// The fixed strings of one part of the interface.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        $vis enum $name {
            $(
                $(#[doc = $doc])*
                #[doc = concat!("English: `", $english, "`.")]
                $variant,
            )*
        }

        impl $crate::TextKey for $name {
            #[cfg(test)]
            const ALL: &'static [Self] = &[$($name::$variant),*];

            fn key(self) -> &'static str {
                match self {
                    $($name::$variant => $key,)*
                }
            }

            fn english(self) -> &'static str {
                match self {
                    $($name::$variant => $english,)*
                }
            }
        }
    };
}
pub(crate) use define_texts;

define_texts! {
    pub enum Text {
        /// The name of the program, shown in the window title.
        AppTitle => "app.title" = "Vulcan Slicer",
        /// The title of a project that has no file.
        DocumentUntitled => "document.untitled" = "Untitled",
        /// The title of a project with unsaved changes. Placeholder: `title`.
        DocumentModified => "document.modified" = "{title} (modified)",
        /// The status line when there is nothing to report.
        StatusReady => "status.ready" = "Ready",
        /// The part of a Place step's fact line for its move. Placeholder: `axes`.
        PlaceMove => "place.move" = "move {axes}",
        /// The part of a Place step's fact line for its turn. Placeholder: `axes`.
        PlaceTurn => "place.turn" = "rotate {axes}",
        /// The part of a Place step's fact line for its scale. Placeholder: `factors`.
        PlaceScale => "place.scale" = "scale {factors}",
        /// The fact line of a Place step that changes nothing.
        PlaceNone => "place.none" = "not moved",
        /// The name of a command that shows or hides a panel. Placeholder: `panel`.
        LabelTogglePanel => "label.toggle_panel" = "Toggle {panel}",
        /// A reference to no object.
        FieldNone => "field.none" = "None",
        /// A list, by how many it holds. Placeholder: `count`.
        FieldItems => "field.items" = "{count} items",
        /// A stored mesh, which has no editor.
        FieldMesh => "field.mesh" = "Mesh",
        /// A field whose value differs between the selected objects.
        FieldMixed => "field.mixed" = "—",
        /// A colour that is not set, so the program picks one.
        FieldAutomatic => "field.automatic" = "Automatic",
        /// The name of the x field of a point. Placeholder: `param`.
        FieldPointX => "field.point_x" = "{param} X",
        /// The name of the y field of a point. Placeholder: `param`.
        FieldPointY => "field.point_y" = "{param} Y",
        /// The name of the z field of a point. Placeholder: `param`.
        FieldPointZ => "field.point_z" = "{param} Z",
        /// The name of the x field of a rotation. Placeholder: `param`.
        FieldAngleX => "field.angle_x" = "{param} X",
        /// The name of the y field of a rotation. Placeholder: `param`.
        FieldAngleY => "field.angle_y" = "{param} Y",
        /// The name of the z field of a rotation. Placeholder: `param`.
        FieldAngleZ => "field.angle_z" = "{param} Z",
        /// The hover text of a list field: how to type the items.
        FieldListHint => "field.list_hint" = "Separate items with semicolons. A point is three numbers: x y z.",
        FieldOn => "field.on" = "On",
        FieldOff => "field.off" = "Off",
        FieldRowUnit => "field.row_unit" = "{name} ({unit})",
        PropertiesNothingSelected => "properties.nothing_selected" = "Nothing selected",
        PropertiesObjects => "properties.objects" = "{count} objects",
        PropertiesSize => "properties.size" = "Size {width} × {depth} × {height} mm",
        PropertiesSizeHelp => "properties.size_help"
            = "Width, depth and height of the model as it stands on the plate.",
        PropertiesReset => "properties.reset" = "Reset {name} to default",
        PropertiesResetHelp => "properties.reset_help" = "Puts the standard value back.",
        MenuFile => "menu.file" = "File",
        MenuEdit => "menu.edit" = "Edit",
        MenuObject => "menu.object" = "Object",
        MenuStep => "menu.step" = "Step",
        MenuView => "menu.view" = "View",
        MenuHelp => "menu.help" = "Help",
        MenuFind => "menu.find" = "Find",
        MenuFindHelp => "menu.find_help" = "Search for a command and run it.",
        PrepareHelp => "menu.prepare_help" = "Place and shape the models.",
        SupportHelp => "menu.support_help"
            = "Add supports, the thin struts that hold a model up while it prints.",
        PreviewHelp => "menu.preview_help" = "Look at the layers before you print.",
        /// Placeholders: `name`.
        MenuWorkspace => "menu.workspace" = "{name} workspace",
        /// An empty group.
        DragModels => "common.drag_models" = "Drag models here",
        /// Placeholders: `step`.
        WaitingForStep => "common.waiting_for_step" = "waiting for step {step}",
        Updating => "common.updating" = "Updating",
        MenuOpenRecent => "menu.open_recent" = "Open Recent",
        MenuNoRecent => "menu.no_recent" = "No recent projects",
        MenuPanels => "menu.panels" = "Panels",
        MenuIssues => "menu.issues" = "Issues",
        MenuCombine => "menu.combine" = "Combine",
        MenuSupports => "menu.supports" = "Supports",
        MenuGrouping => "menu.grouping" = "Grouping",
        MenuUndoNamed => "menu.undo_named" = "Undo {label}",
        MenuRedoNamed => "menu.redo_named" = "Redo {label}",
        MenuRecentEntry => "menu.recent_entry" = "{name} — {folder}",
        PaletteQuery => "palette.query" = "Find a command",
        PaletteRecent => "palette.recent" = "Open {name}",
    }
}

/// Replaces each `{name}` of `template` for which `value` gives a text, reading the template
/// once: a placeholder inside a replacement is not replaced again, and a placeholder `value`
/// has nothing for stays as written.
fn fill(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let (before, from_open) = rest.split_at(open);
        filled.push_str(before);
        let Some(close) = from_open.find('}') else {
            rest = from_open;
            break;
        };
        let (placeholder, after) = from_open.split_at(close + 1);
        match value(&placeholder[1..close]) {
            Some(text) => filled.push_str(&text),
            None => filled.push_str(placeholder),
        }
        rest = after;
    }
    filled.push_str(rest);
    filled
}

/// The interface's strings and messages.
#[derive(Debug, Clone)]
pub struct Strings {
    /// The registry that holds the English of every message.
    registry: Arc<Registry>,
}

impl Strings {
    /// The strings of a program whose messages `registry` holds.
    pub fn new(registry: Arc<Registry>) -> Strings {
        Strings { registry }
    }

    /// The fixed string `key`.
    pub fn text(&self, key: impl TextKey) -> &str {
        key.english()
    }

    /// The fixed string `key` with each `{name}` placeholder replaced by the value `args` pairs
    /// with that name.
    ///
    /// The string is read once, so braces inside a value are kept as they are. A placeholder
    /// with no argument stays as written.
    pub fn format(&self, key: impl TextKey, args: &[(&str, &str)]) -> String {
        fill(self.text(key), |name| {
            let found = args.iter().find(|(arg, _)| *arg == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    /// The text of `message`, with its arguments filled in.
    pub fn message(&self, message: &Message) -> String {
        self.registry.text(message)
    }
}
