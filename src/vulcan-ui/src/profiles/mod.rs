// SPDX-License-Identifier: AGPL-3.0-only
//! The saved machines and resins in the window: the bar that picks them for the plate, and the
//! Profiles window that changes them.

mod bar;
mod machines;
mod rows;
mod window;

pub(crate) use bar::{BarAsk, ask_printer, plate_bar};
pub(crate) use rows::off_without_tines;
pub(crate) use window::ProfilesWindow;

use vulcan_graph::{ParamValues, Value};
use vulcan_profile::Kind;

use crate::PanelContext;
use crate::shell_mod::command_id;
use crate::strings::define_texts;

#[cfg(test)]
mod tests;

/// Where the Profiles window is asked to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OpenProfiles {
    /// At the profile of this kind and name.
    Show(Kind, String),
    /// At the name of a resin to be made.
    NewResin,
}

define_texts! {
    pub(crate) enum ProfileText {
        Title => "profiles.title" = "Profiles",
        Machine => "profiles.machine" = "Printer",
        Resin => "profiles.resin" = "Resin",
        Machines => "profiles.machines" = "Printers",
        Resins => "profiles.resins" = "Resins",
        ForOtherMachines => "profiles.for_other_machines" = "For other printers",
        ImportResin => "profiles.import_resin" = "Import a resin…",
        NewResin => "profiles.new_resin" = "New resin",
        NewMachine => "profiles.new_machine" = "New printer",
        NewSupportType => "profiles.new_support_type" = "New support type",
        SupportTypes => "profiles.support_types" = "Support types",
        RuleLists => "profiles.rule_lists" = "Rule lists",
        Copy => "profiles.copy" = "Copy",
        /// Placeholders: `number`, `sentence`.
        ListRule => "profiles.list_rule" = "{number}. {sentence}",
        /// Placeholders: `number`, `sentence`.
        ListRuleOff => "profiles.list_rule_off" = "{number}. {sentence} (off)",
        Open => "profiles.open" = "Profiles…",
        /// Placeholder: `count`.
        Changes => "profiles.changes" = "*{count}",
        /// Placeholder: `count`.
        ChangesHint => "profiles.changes_hint" = "Settings changed from the resin in this project: {count}.",
        Slice => "profiles.slice" = "Slice",
        Save => "profiles.save" = "Save",
        New => "profiles.new" = "New",
        Import => "profiles.import" = "Import…",
        Export => "profiles.export" = "Export…",
        Rename => "profiles.rename" = "Rename",
        CopyToMachine => "profiles.copy_to_machine" = "Copy to printer",
        Delete => "profiles.delete" = "Delete",
        /// Placeholder: `machine`.
        ForMachine => "profiles.for_machine" = "for {machine}",
        /// Placeholder: `name`.
        CopiedFrom => "profiles.copied_from" = "Copied from {name}.",
        /// Placeholder: `count`.
        ToCheck => "profiles.to_check" = "Values to check: {count}.",
        /// Placeholders: `name`, `count`.
        ListToCheck => "profiles.list_to_check" = "{name} !{count}",
        Find => "profiles.find" = "Find a setting",
        /// Placeholder: `count`.
        ChangedOnly => "profiles.changed_only" = "Changed only ({count})",
        Exposure => "profiles.exposure" = "Exposure",
        Movement => "profiles.movement" = "Movement",
        AntiAliasing => "profiles.anti_aliasing" = "Anti-aliasing",
        ResinGroup => "profiles.resin_group" = "Resin",
        Size => "profiles.size" = "Size",
        More => "profiles.more" = "More",
        Limits => "profiles.limits" = "Limits",
        Fin => "profiles.fin" = "Fin",
        PrintFile => "profiles.print_file" = "Print file",
        ChooseResin => "profiles.choose_resin" = "Choose a resin",
        ChoosePrinter => "profiles.choose_printer" = "Choose a printer",
        StartFrom => "profiles.start_from" = "Start from",
        EmptyMachine => "profiles.empty_machine" = "Empty",
        /// Placeholder: `name`.
        Missing => "profiles.missing" = "The resin {name} is not among the saved resins.",
        Yours => "profiles.yours" = "Yours",
        FindMachine => "profiles.find_machine" = "Find a printer",
        NoMachine => "profiles.no_machine" = "Not here? Make it with New.",
        NoMachineKinds => "profiles.no_machine_kinds" =
            "Files of Anycubic, .goo, .ctb and .sl1 printers are supported. Encrypted files are not.",
        /// Placeholders: `count`, `ending`.
        LeftOut => "profiles.left_out" = "{count} resin settings are not in .{ending} files",
        /// Placeholder: `ending`.
        LeftOutOne => "profiles.left_out_one" = "1 resin setting is not in .{ending} files",
        /// Placeholder: `setting`.
        NormalOf => "profiles.normal_of" = "Normal {setting}",
        OwnMoves => "profiles.own_moves" =
            "The printer moves by its own settings. Only the first layer gets the full bottom exposure; the next ones fade.",
        NotInFile => "profiles.not_in_file" = "not in file",
        Raised => "profiles.raised" = "raised",
        /// Placeholder: `value`.
        RaisedHint => "profiles.raised_hint" = "Files for this printer hold no grey under {value}.",
        /// Placeholder: `ending`.
        NotInEnding => "profiles.not_in_ending" = "Not in .{ending} files",
        Untried => "profiles.untried" = "Files for this printer have not been tried on a real one.",
        FinUntried => "profiles.fin_untried" = "Sizes not yet tried in resin",
        TinesOff => "profiles.tines_off" = "Switch Tines on to use this.",
        /// Placeholder: `value`.
        Was => "profiles.was" = "was {value}",
        /// Placeholder: `name`.
        Reset => "profiles.reset" = "Reset {name} to the saved value",
        Needed => "profiles.needed" = "! needed to save",
        Check => "profiles.check" = "check",
        Ok => "profiles.ok" = "ok",
        /// Placeholder: `name`.
        Confirm => "profiles.confirm" = "Confirm {name}",
        SaveAsNew => "profiles.save_as_new" = "Save as new",
        Undo => "profiles.undo" = "Revert",
        SaveProfile => "profiles.save_profile" = "Save",
        Name => "profiles.name" = "Name",
        Create => "profiles.create" = "Create",
        Cancel => "profiles.cancel" = "Cancel",
        /// Placeholder: `name`.
        Unsaved => "profiles.unsaved" = "Unsaved changes to {name}",
        /// Placeholder: `name`.
        SaveTo => "profiles.save_to" = "Save to {name}",
        Throw => "profiles.throw" = "Discard",
        Keep => "profiles.keep" = "Keep editing",
    }
}

/// Queues the profile or plate command `id` with `settings`.
fn run(cx: &mut PanelContext<'_>, id: &str, settings: Vec<(&str, Value)>) {
    let settings: ParamValues = settings
        .into_iter()
        .map(|(name, value)| (vulcan_graph::built_in_name(name), value))
        .collect();
    cx.run_command(command_id(id), settings, None);
}

/// The choice that names `kind` to a profile command.
fn kind_value(kind: Kind) -> Value {
    let id = match kind {
        Kind::Machine => "machine",
        Kind::Resin => "resin",
        Kind::SupportType => "support_type",
        Kind::SupportRules => "support_rules",
    };
    Value::Choice(id.to_owned())
}

/// Queues the command of a menu entry that needs no settings from here.
fn invoke(cx: &mut PanelContext<'_>, id: &str) {
    cx.invoke(command_id(id));
}
