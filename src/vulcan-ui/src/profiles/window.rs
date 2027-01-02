// SPDX-License-Identifier: AGPL-3.0-only
//! The Profiles window. Changes to a profile stay in it until the person saves them.

use egui::{Button, ComboBox, Modifiers, PopupCloseBehavior, TextEdit, Ui};
use serde_json::{Map, Value as Json};
use vulcan_cmd::plate::{
    left_out_of, machine, picked_resin, raised_grey, supports_come_out_same, to_check, tried,
    written_of,
};
use vulcan_graph::{ObjectId, ParamType, ParamValues, Value, built_in_name};
use vulcan_profile::{Kind, MachineValues, Profile, ProfileError, fields};

use super::machines::{LIST_HEIGHT, first_listed, machine_list, printer_name};
use super::rows::{Edits, Filter, Marks, Printer, rows};
use super::{
    OpenProfiles, ProfileText, invoke, kind_value, one_time_help, printer_of, resin_entry, run,
};
use crate::PanelContext;
use crate::properties::slice_step;
use crate::recovery_ui::{DialogAnswer, show_dialog};
use crate::shell_mod::command_id;
use crate::support::cards::sentence;

/// The width of the list of profiles, in logical pixels.
const LIST_WIDTH: f32 = 260.0;

/// The width and height the window starts with, in logical pixels.
const SIZE: [f32; 2] = [760.0, 520.0];

/// A profile by its kind and name.
type Key = (Kind, String);

/// What a name is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameFor {
    Machine,
    Resin,
    SupportType,
    /// A copy of the profile shown, with its changes.
    Copy,
    /// The profile shown, under another name.
    Rename,
}

/// What a new resin starts from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Start {
    /// The start values of the plate's printer.
    #[default]
    Values,
    Resin,
    PrintFile,
}

/// The rows that ask for the name of a profile to be made.
#[derive(Debug)]
struct Naming {
    what: NameFor,
    name: String,
    /// The profile that a new machine or resin is a copy of; empty for none.
    from: String,
    start: Start,
    /// Whether the name field still has to take the keyboard focus.
    focus: bool,
}

/// What turns away from the profile shown, and so waits while it has unsaved changes.
#[derive(Debug)]
enum Leave {
    Close,
    Open(OpenProfiles),
    Name(NameFor),
    CopyTo(String),
    /// The program closes.
    Quit,
}

/// The window over the saved profiles.
#[derive(Debug, Default)]
pub(crate) struct ProfilesWindow {
    open: bool,
    /// The profile shown; none for the first machine.
    shown: Option<Key>,
    /// The profile to show once a queued command has made it.
    wanted: Option<Key>,
    /// The plate that gets the resin of the import asked for in the frame drawn last.
    import_for: Option<ObjectId>,
    edits: Edits,
    find: String,
    changed_only: bool,
    naming: Option<Naming>,
    /// What waits for the person to say what happens to the unsaved changes.
    leaving: Option<Leave>,
    /// Whether a text field had the keys after the frame drawn last.
    typing: bool,
    /// The program waits to close until the changes just asked to be saved are saved.
    quitting: bool,
}

impl ProfilesWindow {
    /// Opens the window `at` a profile. With unsaved changes to another one it asks first.
    pub(crate) fn open(&mut self, at: OpenProfiles) {
        let same = matches!(
            (&at, &self.shown),
            (OpenProfiles::Show(kind, name), Some(shown)) if (*kind, name) == (shown.0, &shown.1)
        );
        if self.open && !same && !self.edits.changed().is_empty() {
            self.leaving = Some(Leave::Open(at));
            return;
        }
        if !(self.open && same) {
            self.edits = Edits::default();
        }
        self.turn_to(at);
    }

    /// Opens the window at the printer in use. A window that is open stays as it is.
    pub(crate) fn reveal(&mut self) {
        if !self.open {
            self.shown = None;
            self.wanted = None;
            self.open = true;
        }
    }

    /// Whether the window is on the screen.
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the program has to wait because the window holds unsaved changes; the window then
    /// asks what happens to them, and closes the program once it knows.
    pub(crate) fn holds_close(&mut self) -> bool {
        let unsaved = self.open && !self.edits.changed().is_empty();
        if unsaved {
            self.leaving = Some(Leave::Quit);
        }
        unsaved
    }

    fn turn_to(&mut self, at: OpenProfiles) {
        self.open = true;
        self.wanted = None;
        self.naming = None;
        match at {
            OpenProfiles::Show(kind, name) => self.shown = Some((kind, name)),
            OpenProfiles::NewResin => self.name(NameFor::Resin),
        }
    }

    fn name(&mut self, what: NameFor) {
        self.naming = Some(Naming {
            what,
            name: String::new(),
            from: String::new(),
            start: Start::default(),
            focus: what == NameFor::Resin,
        });
    }

    /// Draws the window while it is open, and queues what the person asks for. Escape closes it
    /// when `escape_closes` is true and it belongs to no field, menu or drag of the window.
    /// Returns the plate that is to get the resin of an import asked for here.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        escape_closes: bool,
    ) -> Option<ObjectId> {
        if !self.open {
            return None;
        }
        let saved = self.saved(cx);
        self.edits.settle(&saved);
        if std::mem::take(&mut self.quitting) && self.edits.changed().is_empty() {
            self.open = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return None;
        }
        // A field, a menu and a drag each keep their own Escape.
        let escape = escape_closes
            && self.leaving.is_none()
            && !self.typing
            && !egui::Popup::is_any_open(ctx)
            && !ctx.input(|input| input.pointer.any_down())
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, egui::Key::Escape));
        let mut leave = None;
        let mut open = true;
        egui::Window::new(cx.strings().text(ProfileText::Title))
            .id(egui::Id::unique("profiles_window"))
            .open(&mut open)
            .collapsible(false)
            .default_size(SIZE)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(LIST_WIDTH);
                        self.list(ui, cx, &saved, &mut leave);
                    });
                    ui.separator();
                    ui.vertical(|ui| self.profile(ui, cx, &saved));
                });
            });
        self.typing = ctx.text_edit_focused();
        if !open || escape {
            leave = Some(Leave::Close);
        }
        if let Some(leave) = leave {
            if self.edits.changed().is_empty() {
                self.leave(cx, &saved, leave);
            } else {
                self.leaving = Some(leave);
            }
        }
        self.ask(ctx, cx, &saved);
        self.import_for.take()
    }

    /// The profile shown, as it is saved; at first the printer in use.
    fn saved(&mut self, cx: &PanelContext<'_>) -> Profile {
        if let Some((kind, name)) = &self.wanted
            && cx.library().get(*kind, name).is_some()
        {
            self.shown = self.wanted.take();
            self.edits = Edits::default();
        }
        let shown = self.shown.as_ref();
        let found = shown.and_then(|(kind, name)| cx.library().get(*kind, name).cloned());
        let profile = found.unwrap_or_else(|| {
            let used = plate_printer(cx)
                .and_then(|printer| cx.library().get(Kind::Machine, &printer.name).cloned());
            used.unwrap_or_else(|| {
                let name = first_listed(cx);
                let library = cx.library();
                let first = library.get(Kind::Machine, &name);
                first.expect("a listed machine is in the library").clone()
            })
        });
        self.shown = Some((profile.kind, profile.name.clone()));
        profile
    }

    /// The machines and resins, and what can be done with them.
    fn list(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        saved: &Profile,
        leave: &mut Option<Leave>,
    ) {
        let buttons = ui.spacing().interact_size.y * 4.0;
        let height = (ui.available_height() - buttons).max(buttons);
        // The machines leave half of the column to what is listed under them.
        let machines = LIST_HEIGHT.min(height / 2.0);
        // A name being asked for keeps the keyboard.
        let search = saved.kind == Kind::Machine && self.naming.is_none();
        egui::ScrollArea::vertical()
            .id_salt("profile_list")
            .max_height(height)
            .show(ui, |ui| {
                Self::names(ui, cx, saved, (search, machines), leave);
            });
        ui.separator();
        self.list_buttons(ui, cx, saved, leave);
    }

    /// The names of the profiles of every kind.
    fn names(
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        saved: &Profile,
        (search, machines_height): (bool, f32),
        leave: &mut Option<Leave>,
    ) {
        let strings = cx.strings();
        let printer = plate_printer(cx);
        let document = cx.session().editor().document();
        let resin = slice_step(document).and_then(|(plate, _)| picked_resin(document, plate));
        for (kind, heading) in [
            (Kind::Machine, ProfileText::Machines),
            (Kind::Resin, ProfileText::Resins),
            (Kind::SupportType, ProfileText::SupportTypes),
            (Kind::SupportRules, ProfileText::RuleLists),
        ] {
            ui.weak(strings.text(heading));
            if kind == Kind::Machine {
                let shown = (saved.kind == kind).then_some(saved.name.as_str());
                // The printer in use stays marked while a profile of another kind is shown.
                let marked = shown.or(printer.as_ref().map(|printer| printer.name.as_str()));
                let id = egui::Id::unique("profile_machines");
                let chosen = machine_list(ui, cx, id, marked, search, machines_height);
                if let Some(name) = chosen.filter(|name| shown != Some(name.as_str())) {
                    *leave = Some(Leave::Open(OpenProfiles::Show(kind, name)));
                }
                continue;
            }
            let profiles = cx.library().all(kind).to_vec();
            for profile in &profiles {
                let shown = profile.kind == saved.kind && profile.name == saved.name;
                let response = if kind == Kind::Resin {
                    let used = saved.kind != kind
                        && resin.as_ref().is_some_and(|used| used.name == profile.name);
                    let own = printer_of(&cx.library(), profile, printer.as_ref());
                    resin_entry(ui, strings, profile, own.as_ref(), shown || used)
                } else if profile.to_check.is_empty() {
                    ui.selectable_label(shown, &profile.name)
                } else {
                    let count = profile.to_check.len().to_string();
                    let args = [("name", profile.name.as_str()), ("count", count.as_str())];
                    ui.selectable_label(shown, strings.format(ProfileText::ListToCheck, &args))
                };
                if response.clicked() && !shown {
                    let at = OpenProfiles::Show(kind, profile.name.clone());
                    *leave = Some(Leave::Open(at));
                }
            }
        }
    }

    /// What can be done with the profile shown, beside changing its settings.
    fn list_buttons(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        saved: &Profile,
        leave: &mut Option<Leave>,
    ) {
        let strings = cx.strings();
        let built_in = cx.library().is_built_in(saved.kind, &saved.name);
        ui.horizontal_wrapped(|ui| {
            ui.menu_button(strings.text(ProfileText::New), |ui| {
                for (text, what) in [
                    (ProfileText::NewMachine, NameFor::Machine),
                    (ProfileText::NewResin, NameFor::Resin),
                    (ProfileText::NewSupportType, NameFor::SupportType),
                ] {
                    if ui.button(strings.text(text)).clicked() {
                        *leave = Some(Leave::Name(what));
                    }
                }
            });
            if ui.button(strings.text(ProfileText::Import)).clicked() {
                invoke(cx, "profile.import");
            }
            if ui.button(strings.text(ProfileText::Export)).clicked() {
                export(cx, saved);
            }
            let rename = Button::new(strings.text(ProfileText::Rename));
            if ui.add_enabled(!built_in, rename).clicked() {
                *leave = Some(Leave::Name(NameFor::Rename));
            }
            let resin = saved.kind == Kind::Resin;
            // The menu takes a row of its own: in what is left of this one its name would break
            // apart.
            ui.end_row();
            ui.add_enabled_ui(resin, |ui| {
                ui.menu_button(strings.text(ProfileText::CopyToMachine), |ui| {
                    let own = saved.values.get(&vulcan_graph::built_in_name("machine"));
                    egui::ScrollArea::vertical()
                        .max_height(LIST_HEIGHT)
                        .show(ui, |ui| {
                            for machine in cx.library().all(Kind::Machine) {
                                let other = own != Some(&Value::Text(machine.name.clone()));
                                if other && ui.button(printer_name(&machine.name)).clicked() {
                                    *leave = Some(Leave::CopyTo(machine.name.clone()));
                                }
                            }
                        });
                });
            });
            let delete = Button::new(strings.text(ProfileText::Delete));
            if ui.add_enabled(!built_in, delete).clicked() {
                let settings = vec![
                    ("kind", kind_value(saved.kind)),
                    ("name", Value::Text(saved.name.clone())),
                ];
                run(cx, "profile.delete", settings);
                self.edits = Edits::default();
                self.shown = None;
            }
        });
    }

    /// The profile shown: its heading, its settings and the buttons that keep the changes.
    fn profile(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, saved: &Profile) {
        let strings = cx.strings();
        self.naming_row(ui, cx, saved);
        ui.horizontal_wrapped(|ui| {
            if saved.kind == Kind::Machine {
                ui.heading(printer_name(&saved.name));
            } else {
                ui.heading(&saved.name);
            }
            let machine = saved.values.get(&vulcan_graph::built_in_name("machine"));
            if let Some(Value::Text(machine)) = machine
                && !machine.is_empty()
            {
                let machine = printer_name(machine);
                ui.label(strings.format(ProfileText::ForMachine, &[("machine", &machine)]));
            }
        });
        let draft = self.edits.draft(saved);
        let document = cx.session().editor().document();
        let held = slice_step(document).and_then(|(plate, _)| machine(document, plate));
        // A resin's rows are those of the printer it belongs to.
        let printer = (saved.kind == Kind::Resin)
            .then(|| printer_of(&cx.library(), &draft, held.as_ref()))
            .flatten();
        let unchecked = to_check(printer.as_ref(), &draft);
        ui.horizontal_wrapped(|ui| {
            if let Some(source) = &saved.copied_from {
                ui.label(strings.format(ProfileText::CopiedFrom, &[("name", source)]));
            }
            if !unchecked.is_empty() {
                let count = unchecked.len().to_string();
                ui.label(strings.format(ProfileText::ToCheck, &[("count", &count)]));
                if ui.button(strings.text(ProfileText::ConfirmAll)).clicked() {
                    self.edits.confirmed.extend(unchecked.iter().cloned());
                }
            }
        });
        // A rule list is read here and changed on a model's cards, so it is only copied.
        if saved.kind == Kind::SupportRules {
            ui.separator();
            rule_sentences(ui, cx, saved);
            ui.separator();
            if ui.button(strings.text(ProfileText::Copy)).clicked() {
                self.name(NameFor::Copy);
            }
            return;
        }
        ui.horizontal(|ui| {
            let find = strings.text(ProfileText::Find);
            let field = TextEdit::singleline(&mut self.find)
                .hint_text(find)
                .desired_width(180.0);
            ui.add(field).accessible_name(find);
            let count = self.edits.values.len().to_string();
            let text = strings.format(ProfileText::ChangedOnly, &[("count", &count)]);
            ui.checkbox(&mut self.changed_only, text);
        });
        ui.separator();
        // The slice tells of a second time where its printer counts as tried with one.
        let second_time = saved.kind == Kind::Machine
            && tried(&draft)
            && held.as_ref().is_some_and(tried)
            && !cx.slice().tried;
        // A resin's rows say what the files of its printer leave out.
        let marks = printer.as_ref().map(|machine| Marks {
            one_time: one_time_help(machine),
            ending: MachineValues::of(machine).file_ending,
            settings: left_out_of(machine, &draft),
            written: written_of(machine, &draft),
            raised: raised_grey(machine, &draft),
            supports_same: supports_come_out_same(machine, &draft),
        });
        let height = ui.available_height() - ui.spacing().interact_size.y * 2.0;
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.push_id((saved.kind == Kind::Machine, &saved.name), |ui| {
                    let filter = Filter {
                        find: &self.find,
                        changed_only: self.changed_only,
                    };
                    let of_printer = Printer {
                        marks: marks.as_ref(),
                        machine: printer.as_ref(),
                        second_time,
                    };
                    rows(ui, strings, saved, &mut self.edits, &filter, &of_printer);
                });
            });
        ui.separator();
        let changed = !self.edits.changed().is_empty();
        ui.horizontal(|ui| {
            if ui.button(strings.text(ProfileText::SaveAsNew)).clicked() {
                self.name(NameFor::Copy);
            }
            let undo = Button::new(strings.text(ProfileText::Undo));
            if ui.add_enabled(changed, undo).clicked() {
                self.edits = Edits::default();
            }
            let save = Button::new(strings.text(ProfileText::SaveProfile));
            if ui.add_enabled(changed, save).clicked() {
                self.save(cx, saved);
            }
        });
    }

    /// Asks for the name of the profile to be made, while one is.
    fn naming_row(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, saved: &Profile) {
        let Some(naming) = &mut self.naming else {
            return;
        };
        let strings = cx.strings();
        let kind = match naming.what {
            NameFor::Machine => Kind::Machine,
            NameFor::Resin => Kind::Resin,
            NameFor::SupportType => Kind::SupportType,
            NameFor::Copy | NameFor::Rename => saved.kind,
        };
        let own = naming.what == NameFor::Rename && naming.name == saved.name;
        let taken = !own && cx.library().get(kind, &naming.name).is_some();
        let free = !naming.name.is_empty() && !taken && !own;
        // A machine and a resin are asked what they start from, which stands above the buttons.
        let starts = matches!(naming.what, NameFor::Machine | NameFor::Resin);
        let text = match naming.what {
            NameFor::Rename => ProfileText::Rename,
            _ => ProfileText::Create,
        };
        let (mut create, mut cancel, mut entered) = (false, false, false);
        ui.horizontal(|ui| {
            let label = ui.label(strings.text(ProfileText::Name));
            let field = ui
                .add(TextEdit::singleline(&mut naming.name).char_limit(255))
                .labelled_by(label.id);
            field
                .clone()
                .accessible_name(strings.text(ProfileText::Name));
            if naming.focus && !ui.is_sizing_pass() {
                field.request_focus();
                naming.focus = false;
            }
            entered = naming.what == NameFor::Resin
                && field.lost_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if !starts {
                create = ui
                    .add_enabled(free, Button::new(strings.text(text)))
                    .clicked();
                cancel = ui.button(strings.text(ProfileText::Cancel)).clicked();
            }
        });
        if starts {
            // Why the profile cannot be made yet.
            let mut lacking = if naming.name.is_empty() {
                Some(strings.text(ProfileText::NeedName).to_owned())
            } else {
                taken.then(|| {
                    let name = naming.name.clone();
                    ProfileError::NameTaken { name }.to_string()
                })
            };
            if naming.what == NameFor::Machine {
                start_from(ui, cx, &mut naming.from);
            } else {
                resin_start(ui, cx, &mut naming.start, &mut naming.from);
                let needs = match naming.start {
                    Start::Values => plate_printer(cx)
                        .is_none()
                        .then_some(ProfileText::ChoosePrinter),
                    Start::Resin => cx
                        .library()
                        .get(Kind::Resin, &naming.from)
                        .is_none()
                        .then_some(ProfileText::ChooseResin),
                    Start::PrintFile => None,
                };
                lacking = lacking.or_else(|| needs.map(|text| strings.text(text).to_owned()));
            }
            ui.horizontal(|ui| {
                let button = Button::new(strings.text(text));
                let mut response = ui.add_enabled(lacking.is_none(), button);
                if let Some(why) = &lacking {
                    response = response.on_disabled_hover_text(why);
                }
                create = response.clicked();
                cancel = ui.button(strings.text(ProfileText::Cancel)).clicked();
            });
            create |= entered && lacking.is_none();
        }
        if taken {
            let name = naming.name.clone();
            let message = ProfileError::NameTaken { name }.to_string();
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        if (create || cancel)
            && let Some(naming) = self.naming.take()
            && create
        {
            self.make(cx, saved, naming, kind);
        }
    }

    /// Queues making the resin asked for and giving it to the plate.
    fn make_resin(&mut self, cx: &mut PanelContext<'_>, naming: Naming) {
        let Naming {
            name, from, start, ..
        } = naming;
        let printer = plate_printer(cx).map(|printer| printer.name);
        let given = ("name", Value::Text(name.clone()));
        let resin = ("kind", kind_value(Kind::Resin));
        match start {
            // The command gives the resin to the plate itself.
            Start::Values => run(cx, "profile.new_from_start", vec![given]),
            Start::Resin => {
                let source = cx.library().get(Kind::Resin, &from).cloned();
                let of =
                    source.and_then(
                        |source| match source.values.get(&built_in_name("machine")) {
                            Some(Value::Text(of)) if !of.is_empty() => Some(of.clone()),
                            _ => None,
                        },
                    );
                let document = cx.session().editor().document();
                let plate = slice_step(document).map(|(plate, _)| plate);
                if let (Some(of), Some(printer), Some(plate)) = (&of, &printer, plate)
                    && of != printer
                {
                    // A resin of another printer comes with its values marked to be checked.
                    let settings = vec![
                        resin,
                        ("name", Value::Text(from)),
                        ("to", Value::Text(name.clone())),
                        ("machine", Value::Text(printer.clone())),
                        ("plate", Value::Ref(Some(plate))),
                    ];
                    run(cx, "profile.copy_to", settings);
                } else {
                    let source = ("from", Value::Text(from));
                    run(cx, "profile.new", vec![resin, given, source]);
                    if let (None, Some(printer)) = (of, printer) {
                        let values =
                            Map::from_iter([("machine".to_owned(), Json::String(printer))]);
                        set(cx, Kind::Resin, &name, values);
                    }
                    give_plate(cx, &name);
                }
            }
            Start::PrintFile => {
                let settings = ParamValues::from([
                    (built_in_name(resin.0), resin.1),
                    (built_in_name(given.0), given.1),
                ]);
                cx.invoke_with(command_id("profile.import"), settings);
                let document = cx.session().editor().document();
                self.import_for = slice_step(document).map(|(plate, _)| plate);
                // A profile file brings its own name, so no name is waited for.
                return;
            }
        }
        self.wanted = Some((Kind::Resin, name));
    }

    /// Queues making the profile of `kind` that `naming` asks for.
    fn make(&mut self, cx: &mut PanelContext<'_>, saved: &Profile, naming: Naming, kind: Kind) {
        if naming.what == NameFor::Resin {
            self.make_resin(cx, naming);
            return;
        }
        let Naming {
            what, name, from, ..
        } = naming;
        if what == NameFor::Rename {
            let settings = vec![
                ("kind", kind_value(kind)),
                ("name", Value::Text(saved.name.clone())),
                ("to", Value::Text(name.clone())),
            ];
            run(cx, "profile.rename", settings);
            self.wanted = Some((kind, name));
            return;
        }
        let text = Value::Text(name.clone());
        let mut settings = vec![("kind", kind_value(kind)), ("name", text)];
        if what == NameFor::Machine {
            settings.push(("from", Value::Text(from)));
        }
        run(cx, "profile.new", settings);
        if what == NameFor::Copy {
            set(cx, kind, &name, file_values(&self.edits.draft(saved)));
        }
        self.wanted = Some((kind, name));
    }

    /// The name that saving the changes to `saved` writes to: its own, or that of a copy for
    /// the built-in machine, which stays as it is.
    fn target(cx: &PanelContext<'_>, saved: &Profile) -> String {
        let library = cx.library();
        if library.is_built_in(saved.kind, &saved.name) {
            library.free_name(saved.kind, &format!("My {}", saved.name))
        } else {
            saved.name.clone()
        }
    }

    /// Queues saving the changes and the confirmed values.
    fn save(&mut self, cx: &mut PanelContext<'_>, saved: &Profile) {
        let target = ProfilesWindow::target(cx, saved);
        let mut all = file_values(&self.edits.draft(saved));
        let values = fields(saved.kind)
            .iter()
            .filter(|field| self.edits.changed().contains(&field.def.name))
            .map(|field| {
                let name = field.def.name.as_str();
                // A profile's text leaves out what is not filled in: an empty text or choice, a
                // point of zeros or a 0.
                let value = all.remove(name).unwrap_or_else(|| match field.def.ty {
                    ParamType::Text { .. } | ParamType::Choice { .. } => {
                        Json::String(String::new())
                    }
                    ParamType::Point3 => Json::from(vec![0; 3]),
                    _ => Json::from(0),
                });
                (name.to_owned(), value)
            })
            .collect();
        set(cx, saved.kind, &saved.name, values);
        if target != saved.name {
            self.wanted = Some((saved.kind, target));
        }
    }

    /// Asks what happens to the unsaved changes, while something waits for that.
    fn ask(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>, saved: &Profile) {
        if self.leaving.is_none() {
            return;
        }
        let strings = cx.strings();
        let target = ProfilesWindow::target(cx, saved);
        let title = strings.format(ProfileText::Unsaved, &[("name", &saved.name)]);
        let save = strings.format(ProfileText::SaveTo, &[("name", &target)]);
        let buttons = [
            save.as_str(),
            strings.text(ProfileText::Throw),
            strings.text(ProfileText::Keep),
        ];
        match show_dialog(ctx, "profiles.unsaved", &title, &[], &buttons, Some(2)) {
            DialogAnswer::Open => return,
            DialogAnswer::Button(0) => {
                self.save(cx, saved);
                if matches!(self.leaving, Some(Leave::Quit)) {
                    // The program closes only once the save has worked, which the next frame
                    // shows.
                    self.leaving = None;
                    self.quitting = true;
                    ctx.request_repaint();
                    return;
                }
            }
            DialogAnswer::Button(1) => {}
            DialogAnswer::Button(_) => {
                self.leaving = None;
                return;
            }
        }
        if let Some(leave) = self.leaving.take() {
            if matches!(leave, Leave::Quit) {
                // The close is asked for again, now with nothing here to hold it.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            self.leave(cx, saved, leave);
        }
    }

    /// Turns away from the profile shown, dropping what is held of it.
    fn leave(&mut self, cx: &mut PanelContext<'_>, saved: &Profile, leave: Leave) {
        self.edits = Edits::default();
        self.naming = None;
        match leave {
            Leave::Close | Leave::Quit => self.open = false,
            Leave::Open(at) => self.turn_to(at),
            Leave::Name(what) => {
                self.name(what);
                if let Some(naming) = &mut self.naming
                    && what == NameFor::Rename
                {
                    naming.name.clone_from(&saved.name);
                }
            }
            Leave::CopyTo(machine) => {
                let wanted = format!("{} on {machine}", saved.name);
                let name = cx.library().free_name(Kind::Resin, &wanted);
                let settings = vec![
                    ("kind", kind_value(Kind::Resin)),
                    ("name", Value::Text(saved.name.clone())),
                    ("to", Value::Text(name.clone())),
                    ("machine", Value::Text(machine)),
                ];
                run(cx, "profile.copy_to", settings);
                self.wanted = Some((Kind::Resin, name));
            }
        }
    }
}

/// The drop-down that names the machine a new one is a copy of, into `from`.
fn start_from(ui: &mut Ui, cx: &PanelContext<'_>, from: &mut String) {
    let strings = cx.strings();
    let name = strings.text(ProfileText::StartFrom);
    let empty = strings.text(ProfileText::EmptyMachine);
    ui.horizontal(|ui| {
        let label = ui.label(name);
        let shown = if from.is_empty() {
            empty.to_owned()
        } else {
            printer_name(from)
        };
        ComboBox::from_id_salt("new_machine_from")
            .selected_text(shown)
            // A click in the search field keeps the list open; choosing closes it.
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .height(LIST_HEIGHT * 2.0)
            .show_ui(ui, |ui| {
                ui.set_width(LIST_WIDTH);
                if ui.selectable_label(from.is_empty(), empty).clicked() {
                    from.clear();
                    ui.close();
                }
                let id = egui::Id::unique("new_machine_machines");
                let current = Some(from.as_str()).filter(|from| !from.is_empty());
                if let Some(chosen) = machine_list(ui, cx, id, current, true, LIST_HEIGHT) {
                    *from = chosen;
                    ui.close();
                }
            })
            .response
            .labelled_by(label.id)
            .accessible_name(name);
    });
}

/// The choices of what a new resin starts from, into `start`, and the resin to copy into `from`.
fn resin_start(ui: &mut Ui, cx: &PanelContext<'_>, start: &mut Start, from: &mut String) {
    let strings = cx.strings();
    ui.horizontal(|ui| {
        ui.label(strings.text(ProfileText::StartFrom));
        for (choice, text, hint) in [
            (
                Start::Values,
                ProfileText::StartValues,
                Some(ProfileText::StartValuesHint),
            ),
            (Start::Resin, ProfileText::FromResin, None),
            (
                Start::PrintFile,
                ProfileText::FromPrint,
                Some(ProfileText::FromPrintHint),
            ),
        ] {
            let response = ui.radio_value(start, choice, strings.text(text));
            if let Some(hint) = hint {
                response.on_hover_text(strings.text(hint));
            }
        }
    });
    if *start != Start::Resin {
        return;
    }
    let document = cx.session().editor().document();
    let used = slice_step(document).and_then(|(plate, _)| picked_resin(document, plate));
    let mut names: Vec<String> = cx
        .library()
        .all(Kind::Resin)
        .iter()
        .map(|resin| resin.name.clone())
        .collect();
    names.sort_by_key(|name| used.as_ref().is_none_or(|used| used.name != *name));
    let shown = if from.is_empty() {
        strings.text(ProfileText::ChooseResin)
    } else {
        from.as_str()
    };
    ComboBox::from_id_salt("new_resin_from")
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for resin in &names {
                if ui.selectable_label(from == resin, resin).clicked() {
                    from.clone_from(resin);
                }
            }
        })
        .response
        .accessible_name(strings.text(ProfileText::ResinToCopy));
}

/// The printer of the plate.
fn plate_printer(cx: &PanelContext<'_>) -> Option<Profile> {
    let document = cx.session().editor().document();
    slice_step(document).and_then(|(plate, _)| machine(document, plate))
}

/// Queues giving the plate the resin called `name`.
fn give_plate(cx: &mut PanelContext<'_>, name: &str) {
    let document = cx.session().editor().document();
    if let Some((plate, _)) = slice_step(document) {
        let settings = vec![
            ("plate", Value::Ref(Some(plate))),
            ("name", Value::Text(name.to_owned())),
        ];
        run(cx, "plate.set_resin", settings);
    }
}

/// The rules of a list, a sentence each.
fn rule_sentences(ui: &mut Ui, cx: &PanelContext<'_>, list: &Profile) {
    let strings = cx.strings();
    let Some(Value::Items(rules)) = list.values.get(&built_in_name("rules")) else {
        return;
    };
    for (index, rule) in rules.iter().enumerate() {
        let number = (index + 1).to_string();
        let sentence = sentence(strings, rule);
        let key = if rule.on {
            ProfileText::ListRule
        } else {
            ProfileText::ListRuleOff
        };
        ui.label(strings.format(key, &[("number", &number), ("sentence", &sentence)]));
    }
}

/// Queues writing `profile` to a file the person picks.
fn export(cx: &mut PanelContext<'_>, profile: &Profile) {
    let given = ParamValues::from([
        (built_in_name("kind"), kind_value(profile.kind)),
        (built_in_name("name"), Value::Text(profile.name.clone())),
    ]);
    cx.invoke_with(command_id("profile.export"), given);
}

/// The `values` of the file of `profile`.
fn file_values(profile: &Profile) -> Map<String, Json> {
    let file: Json = serde_json::from_str(&profile.to_text()).expect("a profile's text is JSON");
    file["values"]
        .as_object()
        .expect("a profile file has values")
        .clone()
}

/// Queues giving the profile called `name` the settings `values`.
fn set(cx: &mut PanelContext<'_>, kind: Kind, name: &str, values: Map<String, Json>) {
    let settings = vec![
        ("kind", kind_value(kind)),
        ("name", Value::Text(name.to_owned())),
        ("values", Value::Text(Json::Object(values).to_string())),
    ];
    run(cx, "profile.set", settings);
}
