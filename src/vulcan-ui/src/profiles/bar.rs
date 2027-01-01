// SPDX-License-Identifier: AGPL-3.0-only
//! The bar under the menus: the plate's machine and resin, and slicing and saving.

use egui::{Button, ComboBox, Id, PopupCloseBehavior, Ui};
use vulcan_cmd::plate::{PlateProfile, changes, machine, picked_resin};
use vulcan_cmd::slice::{Refusal, SliceInfo};
use vulcan_graph::{ObjectId, ParamName, Value, built_in_name};
use vulcan_profile::{Kind, MachineValues, Profile, fields};

use super::machines::{LIST_HEIGHT, first_listed, machine_list, printer_name};
use super::{
    OpenProfiles, ProfileText, invoke, keeps_resin_time, one_time_help, printer_of, resin_entry,
    run, untested, warning_mark,
};
use crate::graph::name_of;
use crate::properties::slice_step;
use crate::{PanelContext, Strings};

/// The width of the drop-downs of machines and resins, points.
const LIST_WIDTH: f32 = 300.0;

/// What the bar leaves to the window.
pub(crate) enum BarAsk {
    /// Open the Profiles window.
    Profiles(OpenProfiles),
    /// Give the plate the resin that the import just asked for brings.
    ImportResin(ObjectId),
    /// Say this in the status bar.
    Say(String),
}

/// Where the window keeps that the list of printers is to open.
const ASK_PRINTER: &str = "profiles.ask_printer";

/// Where the window keeps that the list of resins is to open.
const ASK_RESIN: &str = "profiles.ask_resin";

/// Where the window keeps how wide the bar is apart from its two drop-downs, points.
const BESIDE_LISTS: &str = "profiles.beside_lists";

/// Asks the bar to open its list of printers.
pub(crate) fn ask_printer(ctx: &egui::Context) {
    ask_list(ctx, ASK_PRINTER);
}

/// Asks the bar to open its list of resins.
pub(crate) fn ask_resin(ctx: &egui::Context) {
    ask_list(ctx, ASK_RESIN);
}

fn ask_list(ctx: &egui::Context, asked: &str) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(asked), true));
    ctx.request_repaint();
}

/// Draws the bar and returns what it asks of the window.
pub(crate) fn plate_bar(ui: &mut Ui, cx: &mut PanelContext<'_>) -> Option<BarAsk> {
    let document = cx.session().editor().document();
    let (plate, _) = slice_step(document)?;
    let machine = machine(document, plate);
    // A printer of this format takes no moves from the file.
    let own_moves = machine
        .as_ref()
        .is_some_and(|profile| MachineValues::of(profile).file_type == "sl1");
    let printer = machine;
    let machine = printer.as_ref().map(|profile| profile.name.clone());
    let held_resin = picked_resin(document, plate);
    let start = held_resin.as_ref().and_then(|resin| {
        let own = printer_of(&cx.library(), resin, printer.as_ref());
        untested(resin, own.as_ref())
    });
    let resin = held_resin.map(|profile| profile.name);
    let changed = changes(document, plate).len();
    let info = cx.slice();
    let strings = cx.strings();
    let mut open = None;
    // The two drop-downs share what the rest of the bar leaves, as the last pass measured it,
    // so that the buttons stay in the row; a name too long for its share is cut short.
    let beside = Id::unique(BESIDE_LISTS);
    let taken: f32 = ui.data(|data| data.get_temp(beside)).unwrap_or_default();
    let share = ((ui.available_width() - taken) / 2.0).max(ui.spacing().combo_width);
    ui.horizontal(|ui| {
        let of = printer.as_ref();
        let held = machine.as_deref();
        let (asked, printer_width) = picker(ui, cx, plate, PlateProfile::Machine, held, of, share);
        if asked == Some(Entry::Open) {
            let name = machine.clone().unwrap_or_else(|| first_listed(cx));
            open = Some(BarAsk::Profiles(OpenProfiles::Show(Kind::Machine, name)));
        }
        let held = resin.as_deref();
        let (asked, resin_width) = picker(ui, cx, plate, PlateProfile::Resin, held, of, share);
        if let Some(hint) = &start {
            warning_mark(ui, Some(hint));
        }
        match asked {
            Some(Entry::Import) => {
                invoke(cx, "profile.import");
                open = Some(BarAsk::ImportResin(plate));
            }
            Some(Entry::New) => open = Some(BarAsk::Profiles(OpenProfiles::NewResin)),
            Some(Entry::Open) => {
                open = Some(match &resin {
                    Some(name) if cx.library().get(Kind::Resin, name).is_none() => {
                        let args = [("name", name.as_str())];
                        BarAsk::Say(strings.format(ProfileText::Missing, &args))
                    }
                    Some(name) => BarAsk::Profiles(OpenProfiles::Show(Kind::Resin, name.clone())),
                    None => {
                        let name = first_listed(cx);
                        BarAsk::Profiles(OpenProfiles::Show(Kind::Machine, name))
                    }
                });
            }
            None => {}
        }
        if changed > 0 {
            let count = changed.to_string();
            let args = [("count", count.as_str())];
            ui.label(strings.format(ProfileText::Changes, &args))
                .on_hover_text(strings.format(ProfileText::ChangesHint, &args));
        }
        if let Some(ending) = &info.ending
            && !info.left_out.is_empty()
        {
            let count = info.left_out.len().to_string();
            let args = [("count", count.as_str()), ("ending", ending.as_str())];
            let text = if info.left_out.len() == 1 {
                ProfileText::LeftOutOne
            } else {
                ProfileText::LeftOut
            };
            let mut hint = setting_names(strings, &info.left_out);
            if own_moves {
                hint.push('\n');
                hint.push_str(strings.text(ProfileText::OwnMoves));
            }
            ui.label(strings.format(text, &args)).on_hover_text(hint);
        }
        unused_times(ui, cx, &info, of);
        ui.add_space(ui.spacing().item_spacing.x * 2.0);
        for (text, command, refusal) in [
            (ProfileText::Slice, "slice.run", &info.cannot_slice),
            (ProfileText::Save, "slice.save", &info.cannot_save),
        ] {
            if action(ui, cx, strings.text(text), refusal.as_ref()) {
                invoke(cx, command);
            }
        }
        let now = ui.min_rect().width() - printer_width - resin_width;
        if (now - taken).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(beside, now));
            ui.ctx().request_repaint();
        }
    });
    open
}

/// Counts the models that are not lit for their own time, with why as the hover text.
fn unused_times(ui: &mut Ui, cx: &PanelContext<'_>, info: &SliceInfo, printer: Option<&Profile>) {
    let strings = cx.strings();
    let one_time = printer.and_then(one_time_help);
    let reason = |model: ObjectId, why: ProfileText| {
        let name = name_of(cx.session(), model);
        let args = [("model", name.as_str()), ("reason", strings.text(why))];
        strings.format(ProfileText::OfModel, &args)
    };
    let lost = info.lost_times.iter().map(|&model| match one_time {
        Some(help) => reason(model, help),
        None => keeps_resin_time(cx, model),
    });
    let same = info.same_times.iter();
    let same = same.map(|&model| reason(model, ProfileText::ComesOutAsPart));
    let why: Vec<String> = lost.chain(same).collect();
    if why.is_empty() {
        return;
    }
    let count = why.len().to_string();
    let text = if why.len() == 1 {
        ProfileText::TimeUnused
    } else {
        ProfileText::TimesUnused
    };
    ui.label(strings.format(text, &[("count", &count)]))
        .on_hover_text(why.join("\n"));
}

/// The labels of the resin settings `names`, the normal layers' ones saying so as the bottom
/// layers' ones do.
pub(crate) fn setting_names(strings: &Strings, names: &[ParamName]) -> String {
    let labels = names.iter().filter_map(|name| {
        let fields = fields(Kind::Resin).iter();
        let mut label = fields
            .filter(|field| field.def.name == *name)
            .map(|field| field.def.label.clone())
            .next()?;
        if name.as_str().starts_with("normal_") {
            label[..1].make_ascii_lowercase();
            label = strings.format(ProfileText::NormalOf, &[("setting", &label)]);
        }
        Some(label)
    });
    labels.collect::<Vec<_>>().join(", ")
}

/// A button that is off, with the reason as its hint, while there is a refusal. True when it
/// was clicked.
fn action(ui: &mut Ui, cx: &PanelContext<'_>, text: &str, refusal: Option<&Refusal>) -> bool {
    let response = ui.add_enabled(refusal.is_none(), Button::new(text));
    let clicked = response.clicked();
    if let Some(refusal) = refusal {
        response.on_disabled_hover_text(cx.strings().message(&refusal.why));
    }
    clicked
}

/// An entry of a drop-down that is not a profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Import,
    New,
    Open,
}

/// The drop-down of one kind, at most `share` points wide, and its width. Choosing a profile
/// gives it to the plate; choosing another entry returns it. Resins that name a machine other than
/// `machine` are listed apart from the rest.
fn picker(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    plate: ObjectId,
    held: PlateProfile,
    picked: Option<&str>,
    machine: Option<&Profile>,
    share: f32,
) -> (Option<Entry>, f32) {
    let strings = cx.strings();
    let kind = held.kind();
    let (label, command) = match held {
        PlateProfile::Machine => (ProfileText::Machine, "plate.set_machine"),
        PlateProfile::Resin => (ProfileText::Resin, "plate.set_resin"),
    };
    let (mut names, mut others) = (Vec::new(), Vec::new());
    for profile in cx.library().all(kind) {
        let own = match profile.values.get(&built_in_name("machine")) {
            Some(Value::Text(own)) if kind == Kind::Resin && !own.is_empty() => Some(own),
            _ => None,
        };
        if own.is_some_and(|own| machine.is_some_and(|machine| *own != machine.name)) {
            others.push(profile.clone());
        } else if kind == Kind::Resin {
            names.push(profile.clone());
        }
    }
    let name = strings.text(label);
    let label = ui.label(name);
    let mut chosen = None;
    let mut listed = None;
    let mut entry = None;
    let shown = match (picked, held) {
        (Some(name), PlateProfile::Machine) => printer_name(name),
        (Some(name), PlateProfile::Resin) => name.to_owned(),
        (None, PlateProfile::Machine) => strings.text(ProfileText::ChoosePrinter).to_owned(),
        (None, PlateProfile::Resin) => strings.text(ProfileText::ChooseResin).to_owned(),
    };
    let mut drop_down = ComboBox::from_id_salt(command)
        .selected_text(shown.as_str())
        .truncate();
    if held == PlateProfile::Machine {
        // A click in the search field keeps the list open; choosing closes it. The list scrolls
        // by itself, so the drop-down is high enough never to.
        drop_down = drop_down
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .height(LIST_HEIGHT * 2.0);
    }
    let contents = |ui: &mut Ui| {
        ui.set_width(LIST_WIDTH);
        let mut choice = |ui: &mut Ui, profile: &Profile| {
            let selected = picked == Some(profile.name.as_str());
            // Choosing the resin already named takes its saved values into the project.
            let own = printer_of(&cx.library(), profile, machine);
            if resin_entry(ui, strings, profile, own.as_ref(), selected).clicked() {
                chosen = Some(profile.name.clone());
            }
        };
        match held {
            PlateProfile::Machine => {
                let id = Id::unique("plate_machines");
                if let Some(name) = machine_list(ui, cx, id, picked, true, LIST_HEIGHT) {
                    listed = Some(name).filter(|name| picked != Some(name.as_str()));
                    ui.close();
                }
            }
            PlateProfile::Resin => {
                for profile in &names {
                    choice(ui, profile);
                }
            }
        }
        if !others.is_empty() {
            if !names.is_empty() {
                ui.separator();
            }
            ui.weak(strings.text(ProfileText::ForOtherMachines));
            for profile in &others {
                choice(ui, profile);
            }
        }
        if held == PlateProfile::Machine || !names.is_empty() || !others.is_empty() {
            ui.separator();
        }
        let entries: &[(Entry, ProfileText)] = match held {
            PlateProfile::Machine => &[(Entry::Open, ProfileText::Open)],
            PlateProfile::Resin => &[
                (Entry::Import, ProfileText::ImportResin),
                (Entry::New, ProfileText::NewResin),
                (Entry::Open, ProfileText::Open),
            ],
        };
        for &(wanted, text) in entries {
            if ui.button(strings.text(text)).clicked() {
                entry = Some(wanted);
                ui.close();
            }
        }
    };
    let response = ui
        .scope(|ui| {
            ui.set_max_width(share);
            drop_down.show_ui(ui, contents).response
        })
        .inner
        .labelled_by(label.id)
        .accessible_name(name)
        .on_hover_text(shown);
    let list = match held {
        PlateProfile::Machine => ASK_PRINTER,
        PlateProfile::Resin => ASK_RESIN,
    };
    if ui.data_mut(|data| data.remove_temp::<bool>(Id::unique(list))) == Some(true) {
        // A drop-down keeps its open list under this id.
        egui::Popup::open_id(ui.ctx(), response.id.with("popup"));
    }
    if let Some(profile) = chosen.or(listed) {
        let settings = vec![
            ("plate", Value::Ref(Some(plate))),
            ("name", Value::Text(profile)),
        ];
        run(cx, command, settings);
    }
    (entry, response.rect.width())
}
