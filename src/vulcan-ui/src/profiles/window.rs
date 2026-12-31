// SPDX-License-Identifier: AGPL-3.0-only
//! The Profiles window. Changes to a profile stay in it until the person saves them.

use egui::{Button, ComboBox, Modifiers, PopupCloseBehavior, TextEdit, Ui};
use serde_json::{Map, Value as Json};
use vulcan_cmd::plate::{left_out_of, machine, raised_grey};
use vulcan_graph::{ParamType, ParamValues, Value, built_in_name};
use vulcan_profile::{Kind, MachineValues, Profile, ProfileError, fields};

use super::machines::{LIST_HEIGHT, first_listed, machine_list};
use super::rows::{Edits, Filter, Marks, rows};
use super::{OpenProfiles, ProfileText, invoke, kind_value, run};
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
    /// A resin that the plate is given once it is made.
    PlateResin,
    /// A copy of the profile shown, with its changes.
    Copy,
    /// The profile shown, under another name.
    Rename,
}

/// The row that asks for the name of a profile to be made.
#[derive(Debug)]
struct Naming {
    what: NameFor,
    name: String,
    /// The machine that a new machine is a copy of; empty for an empty one.
    from: String,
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

    /// Opens the window at the profile it showed last.
    pub(crate) fn reveal(&mut self) {
        self.open = true;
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
            OpenProfiles::NewResin => self.name(NameFor::PlateResin),
        }
    }

    fn name(&mut self, what: NameFor) {
        self.naming = Some(Naming {
            what,
            name: String::new(),
            from: String::new(),
        });
    }

    /// Draws the window while it is open, and queues what the person asks for. Escape closes it
    /// when `escape_closes` is true and it belongs to no field, menu or drag of the window.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        escape_closes: bool,
    ) {
        if !self.open {
            return;
        }
        let saved = self.saved(cx);
        self.edits.settle(&saved);
        if std::mem::take(&mut self.quitting) && self.edits.changed().is_empty() {
            self.open = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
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
    }

    /// The profile shown, as it is saved.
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
            let name = first_listed(cx);
            let library = cx.library();
            let first = library.get(Kind::Machine, &name);
            first.expect("a listed machine is in the library").clone()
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
        for (kind, heading) in [
            (Kind::Machine, ProfileText::Machines),
            (Kind::Resin, ProfileText::Resins),
            (Kind::SupportType, ProfileText::SupportTypes),
            (Kind::SupportRules, ProfileText::RuleLists),
        ] {
            ui.weak(strings.text(heading));
            if kind == Kind::Machine {
                let current = (saved.kind == kind).then_some(saved.name.as_str());
                let id = egui::Id::unique("profile_machines");
                let chosen = machine_list(ui, cx, id, current, search, machines_height);
                if let Some(name) = chosen.filter(|name| current != Some(name.as_str())) {
                    *leave = Some(Leave::Open(OpenProfiles::Show(kind, name)));
                }
                continue;
            }
            for profile in cx.library().all(kind) {
                let selected = profile.kind == saved.kind && profile.name == saved.name;
                let text = if profile.to_check.is_empty() {
                    profile.name.clone()
                } else {
                    let count = profile.to_check.len().to_string();
                    let args = [("name", profile.name.as_str()), ("count", count.as_str())];
                    strings.format(ProfileText::ListToCheck, &args)
                };
                if ui.selectable_label(selected, text).clicked() && !selected {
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
                                if other && ui.button(&machine.name).clicked() {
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
            ui.heading(&saved.name);
            let machine = saved.values.get(&vulcan_graph::built_in_name("machine"));
            if let Some(Value::Text(machine)) = machine
                && !machine.is_empty()
            {
                ui.label(strings.format(ProfileText::ForMachine, &[("machine", machine)]));
            }
        });
        let draft = self.edits.draft(saved);
        ui.horizontal_wrapped(|ui| {
            if let Some(source) = &saved.copied_from {
                ui.label(strings.format(ProfileText::CopiedFrom, &[("name", source)]));
            }
            if !draft.to_check.is_empty() {
                let count = draft.to_check.len().to_string();
                ui.label(strings.format(ProfileText::ToCheck, &[("count", &count)]));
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
        // A resin's rows say what the files of the plate's machine leave out.
        let document = cx.session().editor().document();
        let printer = slice_step(document)
            .filter(|_| saved.kind == Kind::Resin)
            .and_then(|(plate, _)| machine(document, plate));
        let marks = printer.as_ref().map(|machine| Marks {
            ending: MachineValues::of(machine).file_ending,
            settings: left_out_of(machine, &draft),
            raised: raised_grey(machine, &draft),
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
                    let (marks, printer) = (marks.as_ref(), printer.as_ref());
                    rows(ui, strings, saved, &mut self.edits, &filter, marks, printer);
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
            NameFor::Resin | NameFor::PlateResin => Kind::Resin,
            NameFor::SupportType => Kind::SupportType,
            NameFor::Copy | NameFor::Rename => saved.kind,
        };
        let own = naming.what == NameFor::Rename && naming.name == saved.name;
        let taken = !own && cx.library().get(kind, &naming.name).is_some();
        let (mut free, mut create, mut cancel) = (false, false, false);
        ui.horizontal(|ui| {
            let label = ui.label(strings.text(ProfileText::Name));
            ui.add(TextEdit::singleline(&mut naming.name).char_limit(255))
                .labelled_by(label.id)
                .accessible_name(strings.text(ProfileText::Name));
            let text = match naming.what {
                NameFor::Rename => ProfileText::Rename,
                _ => ProfileText::Create,
            };
            let button = Button::new(strings.text(text));
            free = !naming.name.is_empty() && !taken && !own;
            // A machine is asked for one thing more, which stands above its buttons.
            if naming.what != NameFor::Machine {
                create = ui.add_enabled(free, button).clicked();
                cancel = ui.button(strings.text(ProfileText::Cancel)).clicked();
            }
        });
        if naming.what == NameFor::Machine {
            start_from(ui, cx, &mut naming.from);
            ui.horizontal(|ui| {
                let button = Button::new(strings.text(ProfileText::Create));
                create = ui.add_enabled(free, button).clicked();
                cancel = ui.button(strings.text(ProfileText::Cancel)).clicked();
            });
        }
        if taken {
            let name = naming.name.clone();
            let message = ProfileError::NameTaken { name }.to_string();
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        if create {
            let (what, name) = (naming.what, naming.name.clone());
            let from = naming.from.clone();
            self.make(cx, saved, (what, from), kind, name);
        }
        if create || cancel {
            self.naming = None;
        }
    }

    /// Queues making the profile of `kind` called `name`; a new machine as a copy of `from`, when
    /// that names one.
    fn make(
        &mut self,
        cx: &mut PanelContext<'_>,
        saved: &Profile,
        (what, from): (NameFor, String),
        kind: Kind,
        name: String,
    ) {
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
        let values = match what {
            NameFor::Machine | NameFor::SupportType | NameFor::Rename => None,
            NameFor::Resin | NameFor::PlateResin => {
                // A new resin is for the machine of the plate.
                let document = cx.session().editor().document();
                let machine = slice_step(document).and_then(|(plate, _)| machine(document, plate));
                machine.map(|machine| {
                    Map::from_iter([("machine".to_owned(), Json::String(machine.name))])
                })
            }
            NameFor::Copy => Some(file_values(&self.edits.draft(saved))),
        };
        if let Some(values) = values {
            set(cx, kind, &name, values);
        }
        let document = cx.session().editor().document();
        if what == NameFor::PlateResin
            && let Some((plate, _)) = slice_step(document)
        {
            let settings = vec![
                ("plate", Value::Ref(Some(plate))),
                ("name", Value::Text(name.clone())),
            ];
            run(cx, "plate.set_resin", settings);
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
            empty
        } else {
            from.as_str()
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
