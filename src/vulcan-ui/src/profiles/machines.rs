// SPDX-License-Identifier: AGPL-3.0-only
//! The list the plate's machine and the Profiles window pick a machine from: a search field, the
//! person's own machines, then the built-in ones under their makers.

use egui::{Align, Button, Id, Key, Modifiers, RichText, ScrollArea, Sense, TextEdit, Ui};
use vulcan_profile::{Kind, MachineValues, Profile, maker};

use super::ProfileText;
use crate::PanelContext;

/// The height at which the list starts to scroll, points.
pub(super) const LIST_HEIGHT: f32 = 400.0;

/// What one list holds between frames.
#[derive(Clone, Debug, Default)]
struct Search {
    query: String,
    /// The machine the keys stand on, once they have moved or the query has changed.
    cursor: Option<String>,
    /// Whether the search field still has to take the keyboard focus.
    focus: bool,
    /// Whether the machine in use still has to be scrolled into sight.
    show: bool,
    /// The toolkit's number of the pass the list was drawn in last.
    pass: u64,
}

/// A machine as the list shows it.
struct Entry {
    /// The heading above the entry, when it is the first under one.
    heading: Option<String>,
    name: String,
    text: String,
    ending: String,
}

/// The name of a printer as the window shows it: with its maker before it, once.
pub(super) fn printer_name(name: &str) -> String {
    match maker(name) {
        Some(maker) if !name.starts_with(maker) => format!("{maker} {name}"),
        _ => name.to_owned(),
    }
}

/// Draws the list called `id`, scrolling at `height` points, and returns the machine chosen by a
/// click or by Enter. `current` is the machine in use, which is marked until the keys move. When
/// the list opens, its search field is emptied and, with `take_focus`, takes the keyboard.
pub(super) fn machine_list(
    ui: &mut Ui,
    cx: &PanelContext<'_>,
    id: Id,
    current: Option<&str>,
    take_focus: bool,
    height: f32,
) -> Option<String> {
    let strings = cx.strings();
    let pass = ui.ctx().cumulative_pass_nr();
    let held = ui.data_mut(|data| data.get_temp::<Search>(id));
    // A list that was not drawn in the pass before has just been opened.
    let opened = held.as_ref().is_none_or(|held| held.pass + 1 < pass);
    let mut search = held.filter(|_| !opened).unwrap_or_default();
    search.focus |= opened && take_focus;
    search.show |= opened;
    search.pass = pass;

    let field = id.with("search");
    let mut entries = entries(cx, &search.query);
    let (mut moved, mut chosen) = (false, None);
    if ui.memory(|memory| memory.has_focus(field)) {
        // Taken before the field sees them: Enter would make it give up the focus.
        let (up, down, enter) = ui.input_mut(|input| {
            let mut pressed = |key| input.consume_key(Modifiers::NONE, key);
            (
                pressed(Key::ArrowUp),
                pressed(Key::ArrowDown),
                pressed(Key::Enter),
            )
        });
        let on = search.cursor.as_deref().or(current);
        let at = entries
            .iter()
            .position(|entry| on == Some(entry.name.as_str()));
        if up || down {
            let last = entries.len().saturating_sub(1);
            let next = match at {
                Some(at) if up => at.saturating_sub(1),
                Some(at) => (at + 1).min(last),
                None => 0,
            };
            search.cursor = entries.get(next).map(|entry| entry.name.clone());
            moved = true;
        }
        if enter {
            let on = search.cursor.as_deref().or(current);
            chosen = entries
                .iter()
                .find(|entry| on == Some(entry.name.as_str()))
                .map(|entry| entry.name.clone());
        }
    }

    let hint = strings.text(ProfileText::FindMachine);
    let edit = TextEdit::singleline(&mut search.query)
        .id(field)
        .hint_text(hint)
        .desired_width(f32::INFINITY);
    let response = ui.add(edit);
    response.clone().accessible_name(hint);
    if search.focus && !ui.is_sizing_pass() {
        response.request_focus();
        search.focus = false;
    }
    if response.changed() {
        entries = self::entries(cx, &search.query);
        search.cursor = entries.first().map(|entry| entry.name.clone());
        moved = true;
    }

    if entries.is_empty() {
        ui.add(egui::Label::new(strings.text(ProfileText::NoMachine)).wrap())
            .on_hover_text(strings.text(ProfileText::NoMachineKinds));
    }
    let marked = search.cursor.as_deref().or(current);
    let show = search.show;
    ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for entry in &entries {
                if let Some(heading) = &entry.heading {
                    ui.weak(heading);
                }
                let selected = marked == Some(entry.name.as_str());
                let ending = match entry.ending.as_str() {
                    // A machine of one's own may not state its ending yet.
                    "" => String::new(),
                    ending => format!(".{ending}"),
                };
                let font = egui::TextStyle::Button.resolve(ui.style());
                let colour = ui.visuals().weak_text_color();
                let galley = ui.painter().layout_no_wrap(ending.clone(), font, colour);
                let ending_width = galley.size().x;
                let ending = RichText::new(ending).weak();
                let button = Button::selectable(selected, entry.text.as_str())
                    .right_text(ending)
                    .min_size(egui::vec2(ui.available_width(), 0.0));
                let response = ui.add(button);
                response.clone().accessible_name(&entry.text);
                if ending_width > 0.0 {
                    let mut beside = response.rect;
                    beside.min.x = beside.max.x - ui.spacing().button_padding.x - ending_width;
                    ui.interact(beside, response.id.with("ending"), Sense::hover())
                        .on_hover_text(strings.text(ProfileText::EndingHint));
                }
                if selected && show {
                    response.scroll_to_me(Some(Align::Center));
                } else if selected && moved {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    chosen = Some(entry.name.clone());
                }
            }
        });
    // A sizing pass draws nothing, so the scroll is asked again in the pass after it.
    search.show &= ui.is_sizing_pass();
    ui.data_mut(|data| data.insert_temp(id, search));
    chosen
}

/// The name of the machine that the list shows first.
pub(super) fn first_listed(cx: &PanelContext<'_>) -> String {
    // The list of an empty query holds every machine, and the built-in ones are always there.
    entries(cx, "").swap_remove(0).name
}

/// The machines that hold every word of `query` in their maker, name or ending, in the order they
/// are listed.
fn entries(cx: &PanelContext<'_>, query: &str) -> Vec<Entry> {
    let strings = cx.strings();
    let library = cx.library();
    let query = query.to_lowercase();
    let machines = library.all(Kind::Machine);
    let (built_in, own): (Vec<&Profile>, Vec<&Profile>) = machines
        .iter()
        .partition(|machine| library.is_built_in(Kind::Machine, &machine.name));
    let yours = strings.text(ProfileText::Yours);
    let listed = own.into_iter().map(|machine| (Some(yours), machine)).chain(
        built_in
            .into_iter()
            .map(|machine| (maker(&machine.name), machine)),
    );
    let mut above = None;
    let mut entries = Vec::new();
    for (heading, machine) in listed {
        let ending = MachineValues::of(machine).file_ending;
        let maker = maker(&machine.name).unwrap_or_default();
        let searched = format!("{maker} {} .{ending}", machine.name).to_lowercase();
        if !query.split_whitespace().all(|word| searched.contains(word)) {
            continue;
        }
        let shown = printer_name(&machine.name);
        let text = if machine.to_check.is_empty() {
            shown
        } else {
            let count = machine.to_check.len().to_string();
            let args = [("name", shown.as_str()), ("count", count.as_str())];
            strings.format(ProfileText::ListToCheck, &args)
        };
        entries.push(Entry {
            heading: heading.filter(|_| heading != above).map(ToOwned::to_owned),
            name: machine.name.clone(),
            text,
            ending,
        });
        above = heading;
    }
    entries
}
