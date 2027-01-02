// SPDX-License-Identifier: AGPL-3.0-only
//! The saved machines and resins in the window: the bar that picks them for the plate, and the
//! Profiles window that changes them.

mod bar;
mod machines;
mod rows;
mod window;

pub(crate) use bar::{BarAsk, ask_printer, ask_resin, plate_bar, setting_names};
pub(crate) use rows::off_without_tines;
pub(crate) use window::ProfilesWindow;

use egui::{Label, Response, RichText, Ui};
use vulcan_cmd::plate::{missing, times_way, to_check};
use vulcan_cmd::slice::{SAME_TIME_S, TimesWay};
use vulcan_graph::{
    Message, ObjectId, ParamDef, ParamName, ParamValues, QualifiedName, Value, built_in_name,
};
use vulcan_profile::{Kind, Library, Profile, start_values};

use crate::PanelContext;
use crate::Strings;
use crate::graph::name_of;
use crate::properties::default_text;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::units;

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
        Save => "profiles.save" = "Save print",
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
            "Files of Anycubic, .goo, .ctb, .cxdlp, .cxdlpv4 and .sl1 printers are supported. Encrypted files are not.",
        /// Placeholders: `count`, `ending`.
        LeftOut => "profiles.left_out" = "{count} settings change in .{ending} files",
        /// Placeholder: `ending`.
        LeftOutOne => "profiles.left_out_one" = "1 setting changes in .{ending} files",
        /// Placeholder: `setting`.
        NormalOf => "profiles.normal_of" = "Normal {setting}",
        OwnMoves => "profiles.own_moves" =
            "This printer moves by its own settings, not the file's. Only the first layer is lit for the full bottom time; the next ones get a little less each.",
        NotInFile => "profiles.not_in_file" = "not in file",
        Raised => "profiles.raised" = "raised",
        /// Placeholder: `value`.
        RaisedHint => "profiles.raised_hint" = "Files for this printer cannot hold edge grey fainter than {value}, so that is used.",
        /// Placeholder: `ending`.
        NotOnItsOwn => "profiles.not_on_its_own"
            = ".{ending} files have no place for this. It changes another setting in the file.",
        InPause => "profiles.in_pause" = "in the pause",
        /// Placeholder: `ending`.
        InPauseHint => "profiles.in_pause_hint"
            = ".{ending} files add this to the pause of every light, also a second one.",
        ChangedInFile => "profiles.changed_in_file" = "changed in file",
        /// Placeholders: `ending`, `value`.
        FileHolds => "profiles.file_holds" = "The .{ending} file holds {value}.",
        /// Placeholder: `ending`.
        ChangedInEnding => "profiles.changed_in_ending" = "Changed in .{ending} files",
        Untried => "profiles.untried" = "Files for this printer have not been tried on a real one.",
        FinUntried => "profiles.fin_untried" = "Sizes not yet tried in resin",
        TinesOff => "profiles.tines_off" = "Switch Tines on to use this.",
        SameAsModel => "profiles.same_as_model" = "Same as the model",
        SameAsResin => "profiles.same_as_resin" = "Same as the resin",
        /// Placeholder: `seconds`.
        MoreThanExposure => "profiles.more_than_exposure" = "{seconds} s more than Exposure",
        /// Placeholder: `seconds`.
        LessThanExposure => "profiles.less_than_exposure" = "{seconds} s less than Exposure",
        /// Placeholder: `seconds`.
        MoreThanResin => "profiles.more_than_resin" = "{seconds} s more than the resin",
        /// Placeholder: `seconds`.
        LessThanResin => "profiles.less_than_resin" = "{seconds} s less than the resin",
        UsesResinTime => "profiles.uses_resin_time" = "Uses the resin's time",
        NotUsedWhereHelp => "profiles.not_used_where_help"
            = "This printer gives every part the same time. See Times per layer in the printer settings.",
        TimeUnused => "profiles.time_unused" = "1 time unused",
        /// Placeholder: `count`.
        TimesUnused => "profiles.times_unused" = "{count} times unused",
        /// Placeholders: `model`, `reason`.
        OfModel => "profiles.of_model" = "{model}: {reason}",
        ComesOutAsModel => "profiles.comes_out_as_model"
            = "Comes out the same as the model on this printer.",
        ComesOutAsPart => "profiles.comes_out_as_part"
            = "Comes out the same as another part on this printer.",
        /// The resin's value of a setting beside that in use. Placeholder: `value`.
        OfResin => "profiles.of_resin" = "Resin: {value}",
        CannotHold => "profiles.cannot_hold" = "Files of this type cannot hold this.",
        GooAgain => "profiles.goo_again"
            = "Some of these printers froze this way, or began the print too far above the plate.",
        GreyUntried => "profiles.grey_untried"
            = "Not tried on a printer. Grey does not cure evenly.",
        /// Placeholder: `value`.
        Was => "profiles.was" = "was {value}",
        /// Placeholder: `name`.
        Reset => "profiles.reset" = "Reset {name} to the saved value",
        Needed => "profiles.needed" = "! needed to save",
        Check => "profiles.check" = "Check",
        /// The hover text of Check.
        CheckHelp => "profiles.check_help"
            = "This value was not tried on your printer. Make sure it is right before you print.",
        Ok => "profiles.ok" = "OK",
        /// The hover text of OK.
        OkHelp => "profiles.ok_help" = "Says you have checked this value, and takes the mark away.",
        ConfirmAll => "profiles.confirm_all" = "Confirm all",
        /// Placeholder: `settings`.
        Lacks => "profiles.lacks" = "Lacks {settings}",
        StartValues => "profiles.start_values" = "Start values",
        StartValuesHint => "profiles.start_values_hint" =
            "From open profiles for other printers. Not tested on yours.",
        FromResin => "profiles.from_resin" = "A resin",
        FromPrint => "profiles.from_print" = "A print file",
        FromPrintHint => "profiles.from_print_hint" = "Create asks for the file.",
        ResinToCopy => "profiles.resin_to_copy" = "Resin to copy",
        NeedName => "profiles.need_name" = "Type a name.",
        EndingHint => "profiles.ending_hint" = "The kind of print file.",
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

/// The mark of a setting that the file with the ending `ending` does not state as it is set, and
/// the line that says what the file does with it. `second_light` is whether a second light of a
/// layer rests by the setting, `no_place` is whether the file has no place for
/// the setting, and `written` the value it holds.
pub(crate) fn file_mark(
    strings: &Strings,
    ending: &str,
    def: &ParamDef,
    no_place: bool,
    second_light: bool,
    written: Option<&Value>,
) -> (ProfileText, String) {
    let ending = ("ending", ending);
    if second_light {
        let hint = strings.format(ProfileText::InPauseHint, &[ending]);
        return (ProfileText::InPause, hint);
    }
    if no_place {
        let hint = strings.format(ProfileText::NotOnItsOwn, &[ending]);
        return (ProfileText::NotInFile, hint);
    }
    let hint = match written {
        Some(value) => {
            let value = default_text(def, value, strings);
            strings.format(ProfileText::FileHolds, &[ending, ("value", &value)])
        }
        None => strings.format(ProfileText::ChangedInEnding, &[ending]),
    };
    (ProfileText::ChangedInFile, hint)
}

/// Why the printer `machine` gives every part one time; none when it does not.
pub(crate) fn one_time_help(machine: &Profile) -> Option<ProfileText> {
    (times_way(machine) == TimesWay::One).then_some(ProfileText::NotUsedWhereHelp)
}

/// The printer that `resin` belongs to, among those of `library`; `plate`, the plate's, for a resin
/// that names none of them.
pub(crate) fn printer_of(
    library: &Library,
    resin: &Profile,
    plate: Option<&Profile>,
) -> Option<Profile> {
    let own = match resin.values.get(&built_in_name("machine")) {
        Some(Value::Text(own)) => library.get(Kind::Machine, own),
        _ => None,
    };
    // The plate holds its printer as it is used, which the saved one may differ from.
    let used = |own: &&Profile| plate.is_some_and(|plate| plate.name == own.name);
    own.filter(|own| !used(own)).or(plate).cloned()
}

/// That the printer can use two times in a layer and `model` keeps the resin's.
pub(crate) fn keeps_resin_time(cx: &PanelContext<'_>, model: ObjectId) -> String {
    let key =
        QualifiedName::parse("slice.keeps_resin_time").expect("a built-in message key is valid");
    let model = Value::Text(name_of(cx.session(), model));
    let message = Message::new(key).with_arg(built_in_name("model"), model);
    cx.strings().message(&message)
}

/// What a time of its own is compared with.
#[derive(Clone, Copy)]
pub(crate) enum Than {
    /// The resin's Exposure, which Support exposure stands beside.
    Exposure,
    /// The time of the resin.
    Resin,
}

/// How much longer or shorter `seconds` is than `than_s`; none when they are equal or either is not
/// set, which 0 s stands for.
pub(crate) fn time_difference(
    strings: &Strings,
    seconds: f64,
    than_s: f64,
    than: Than,
) -> Option<String> {
    let difference = seconds - than_s;
    if seconds == 0.0 || than_s == 0.0 || difference.abs() <= SAME_TIME_S {
        return None;
    }
    let text = match (than, difference > 0.0) {
        (Than::Exposure, true) => ProfileText::MoreThanExposure,
        (Than::Exposure, false) => ProfileText::LessThanExposure,
        (Than::Resin, true) => ProfileText::MoreThanResin,
        (Than::Resin, false) => ProfileText::LessThanResin,
    };
    let number = units::number(difference.abs());
    let number = number.trim_end_matches('0').trim_end_matches('.');
    Some(strings.format(text, &[("seconds", number)]))
}

/// The words that say `resin` holds start values that no print has tested; none once they are
/// changed or confirmed. `machine` is the resin's printer.
fn untested(resin: &Profile, machine: Option<&Profile>) -> Option<String> {
    let from = built_in_name("values_from");
    let mut start = start_values(&Profile::new(Kind::Machine, ""));
    match start.values.remove(&from) {
        Some(Value::Text(text))
            if !to_check(machine, resin).is_empty()
                && resin.values.get(&from) == Some(&Value::Text(text.clone())) =>
        {
            Some(text)
        }
        _ => None,
    }
}

/// The warning mark beside a resin, which says `hint` under the pointer.
fn warning_mark(ui: &mut Ui, hint: Option<&str>) {
    let warning = ui.visuals().warn_fg_color;
    let mark = ui.label(RichText::new("!").color(warning).strong());
    if let Some(hint) = hint {
        mark.on_hover_text(hint);
    }
}

/// A resin as a list shows it: its name, a warning mark while its start values are untested or
/// it lacks what `machine`, its printer, needs, and the line that names all it lacks.
fn resin_entry(
    ui: &mut Ui,
    strings: &Strings,
    resin: &Profile,
    machine: Option<&Profile>,
    selected: bool,
) -> Response {
    let untested = untested(resin, machine);
    let marked = to_check(machine, resin).len();
    let lacks: Vec<ParamName> = missing(machine, resin)
        .iter()
        .map(|field| field.def.name.clone())
        .collect();
    // The mark says what a count would.
    let text = if marked == 0 || untested.is_some() {
        resin.name.clone()
    } else {
        let count = marked.to_string();
        let args = [("name", resin.name.as_str()), ("count", count.as_str())];
        strings.format(ProfileText::ListToCheck, &args)
    };
    let warning = ui.visuals().warn_fg_color;
    let response = ui
        .horizontal(|ui| {
            let response = ui.selectable_label(selected, text);
            if untested.is_some() || !lacks.is_empty() {
                warning_mark(ui, untested.as_deref());
            }
            response
        })
        .inner;
    if !lacks.is_empty() {
        let settings = bar::setting_names(strings, &lacks);
        let line = strings.format(ProfileText::Lacks, &[("settings", &settings)]);
        ui.add(Label::new(RichText::new(line).color(warning)).wrap());
    }
    response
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
