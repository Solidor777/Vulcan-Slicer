// SPDX-License-Identifier: AGPL-3.0-only
//! The appearance page: the list of themes, and the colours of the chosen one with the picker
//! over each.

use egui::{Button, Color32, Popup, PopupCloseBehavior, RichText, ScrollArea, Stroke, Ui, vec2};
use vulcan_graph::{ParamValues, Value, built_in_name};

use super::{PrefsAnswer, PrefsChange, PrefsText};
use crate::editors::{EditorEnv, FieldValue, ParamEdit, colour_picker};
use crate::icons::Icon;
use crate::theme::{
    self, Base, CMD_COPY, CMD_DELETE, CMD_RENAME, CMD_RESET, CMD_SET_COLOUR, PAIRS, Role,
    RoleGroup, Theme, Themes, colour_text, contrast_ratio,
};
use crate::{Strings, ThemeChoice};

/// The width of the list of themes, in logical pixels.
const LIST_WIDTH: f32 = 150.0;

/// The size of the swatch of a role, in logical pixels.
const SWATCH: [f32; 2] = [32.0, 16.0];

/// The groups of roles in the order shown, each with the text of its heading.
const GROUPS: [(RoleGroup, PrefsText); 5] = [
    (RoleGroup::Window, PrefsText::GroupWindow),
    (RoleGroup::Graph, PrefsText::GroupGraph),
    (RoleGroup::View, PrefsText::GroupView),
    (RoleGroup::Marks, PrefsText::GroupMarks),
    (RoleGroup::Scales, PrefsText::GroupScales),
];

/// The state of the appearance page.
#[derive(Default)]
pub(super) struct Appearance {
    /// The colour the picker shows and the file does not hold yet, with its theme and role.
    picking: Option<(String, Role, Color32)>,
}

/// The settings of a command, each a name and a text.
fn settings(of: &[(&str, &str)]) -> ParamValues {
    of.iter()
        .map(|&(name, text)| (built_in_name(name), Value::Text(text.to_owned())))
        .collect()
}

impl Appearance {
    /// Draws the page. `chosen` is the theme in use.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        strings: &Strings,
        chosen: &ThemeChoice,
        themes: &Themes,
        answer: &mut PrefsAnswer,
    ) {
        let base_in_use = match ui.ctx().theme() {
            egui::Theme::Dark => Base::Dark,
            egui::Theme::Light => Base::Light,
        };
        let stock_of = match chosen {
            ThemeChoice::System => Some(base_in_use),
            ThemeChoice::Light => Some(Base::Light),
            ThemeChoice::Dark => Some(Base::Dark),
            ThemeChoice::Own(name) => match themes.get(name) {
                Some(_) => None,
                None => Some(themes.fallback()),
            },
        };
        let (shown, source) = match (stock_of, chosen) {
            (None, ThemeChoice::Own(name)) => (
                themes.get(name).cloned().expect("the theme is among them"),
                name.clone(),
            ),
            (base, _) => {
                let base = base.unwrap_or(base_in_use);
                let source = match base {
                    Base::Dark => "Dark",
                    Base::Light => "Light",
                };
                (Theme::stock(base), source.to_owned())
            }
        };
        let own = stock_of.is_none();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(LIST_WIDTH);
                list(ui, strings, chosen, themes, answer);
                ui.separator();
                ui.horizontal(|ui| {
                    let button = ui.button(strings.text(PrefsText::CopyTheme));
                    let button = button.on_hover_text(strings.text(PrefsText::CopyHelp));
                    let button = button.accessible_name(strings.text(PrefsText::CopyThemeName));
                    if button.clicked() {
                        ask_copy(&source, answer);
                    }
                    let rename = Button::new(strings.text(PrefsText::Rename));
                    let help = strings.text(PrefsText::RenameHelp);
                    let rename = ui.add_enabled(own, rename).on_hover_text(help);
                    let rename = rename.on_disabled_hover_text(help);
                    let rename = rename.accessible_name(strings.text(PrefsText::RenameName));
                    if rename.clicked() {
                        answer.changes.push(PrefsChange::Ask {
                            command: CMD_RENAME,
                            params: settings(&[("theme", &source)]),
                        });
                    }
                    let delete = Button::new(strings.text(PrefsText::Delete));
                    let help = strings.text(PrefsText::DeleteHelp);
                    let delete = ui.add_enabled(own, delete).on_hover_text(help);
                    let delete = delete.on_disabled_hover_text(help);
                    let delete = delete.accessible_name(strings.text(PrefsText::DeleteName));
                    if delete.clicked() {
                        answer.changes.push(PrefsChange::Run {
                            command: CMD_DELETE,
                            params: settings(&[("theme", &source)]),
                        });
                    }
                });
            });
            ui.separator();
            ui.vertical(|ui| {
                if own {
                    reset_all(ui, strings, &shown, answer);
                } else {
                    let button = ui.button(strings.text(PrefsText::CopyTheme));
                    let button = button.on_hover_text(strings.text(PrefsText::CopyHelp));
                    let button = button.accessible_name(strings.text(PrefsText::CopyThisName));
                    if button.clicked() {
                        ask_copy(&source, answer);
                    }
                }
                ScrollArea::vertical()
                    .id_salt("theme_roles")
                    .auto_shrink([false, false])
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        for (group, heading) in GROUPS {
                            ui.strong(strings.text(heading));
                            for &role in Role::ALL.iter().filter(|role| role.group() == group) {
                                ui.push_id(role.id(), |ui| {
                                    self.row(ui, strings, &shown, role, own, answer);
                                });
                            }
                        }
                    });
            });
        });
        self.keep(ui.ctx(), answer);
    }

    /// Writes the picked colour once the pointer is released.
    fn keep(&mut self, ctx: &egui::Context, answer: &mut PrefsAnswer) {
        if ctx.input(|input| input.pointer.any_down()) {
            return;
        }
        let Some((theme, role, colour)) = self.picking.take() else {
            return;
        };
        let colour = colour_text(colour);
        answer.changes.push(PrefsChange::Run {
            command: CMD_SET_COLOUR,
            params: settings(&[("theme", &theme), ("role", role.id()), ("colour", &colour)]),
        });
    }

    /// The row of `role`: its swatch, its name, the arrow that puts the base's colour back and
    /// the mark of a poor contrast.
    fn row(
        &mut self,
        ui: &mut Ui,
        strings: &Strings,
        shown: &Theme,
        role: Role,
        own: bool,
        answer: &mut PrefsAnswer,
    ) {
        let name = strings.text(role.name());
        ui.horizontal(|ui| {
            let fill = shown.colour(role);
            // The line keeps the swatch of a surface in sight on that surface.
            let line = Stroke::new(1.0, theme::colour(ui.ctx(), Role::WeakText));
            let swatch = Button::new("")
                .fill(fill)
                .stroke(line)
                .min_size(vec2(SWATCH[0], SWATCH[1]));
            let swatch_name = strings.format(PrefsText::RoleColour, &[("role", name)]);
            let help = strings.text(role.help());
            let swatch = ui.add_enabled(own, swatch).on_hover_text(help);
            let stock = strings.text(PrefsText::BuiltInColour);
            let swatch = swatch.on_disabled_hover_text(format!("{help}\n{stock}"));
            let swatch = swatch.accessible_name(&swatch_name);
            Popup::from_toggle_button_response(&swatch)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.picker(ui, strings, shown, role, answer));
            ui.label(name).on_hover_text(help);
            if shown.own.contains_key(&role) {
                let reset = strings.format(PrefsText::ResetRole, &[("role", name)]);
                let arrow = RichText::new(Icon::UNDO.0)
                    .family(egui::FontFamily::Name(crate::icons::ICON_FAMILY.into()));
                let button = ui.button(arrow).accessible_name(&reset);
                if button.on_hover_text(&reset).clicked() {
                    reset_role(shown, role, answer);
                }
            }
            if let Some(why) = hard_to_read(strings, shown, role) {
                let mark = RichText::new("⚠").color(theme::colour(ui.ctx(), Role::Warning));
                ui.label(mark).accessible_name(&why).on_hover_text(why);
            }
        });
    }

    /// The picker over the colour of `role`, whose "Automatic" is the colour of the base.
    fn picker(
        &mut self,
        ui: &mut Ui,
        strings: &Strings,
        shown: &Theme,
        role: Role,
        answer: &mut PrefsAnswer,
    ) {
        let value = FieldValue::Single(Value::Text(colour_text(shown.colour(role))));
        let env = EditorEnv {
            strings,
            enabled: true,
        };
        let (change, _) = colour_picker(ui, strings.text(role.name()), &value, &env);
        let Some(change) = change else {
            return;
        };
        let ParamEdit::Set(Value::Text(text)) = change.edit else {
            return;
        };
        match Color32::from_hex(&text) {
            Ok(colour) => {
                let mut theme = shown.clone();
                theme.own.insert(role, colour);
                answer.changes.push(PrefsChange::Preview(theme));
                self.picking = Some((shown.name.clone(), role, colour));
            }
            Err(_) => reset_role(shown, role, answer),
        }
    }
}

/// The list of themes: the system's look, the stock themes and the own ones.
fn list(
    ui: &mut Ui,
    strings: &Strings,
    chosen: &ThemeChoice,
    themes: &Themes,
    answer: &mut PrefsAnswer,
) {
    let stock = [
        (ThemeChoice::System, PrefsText::ThemeSystem),
        (ThemeChoice::Light, PrefsText::ThemeLight),
        (ThemeChoice::Dark, PrefsText::ThemeDark),
    ];
    let stock = stock.map(|(choice, text)| (choice, strings.text(text).to_owned()));
    let own = themes
        .own()
        .map(|theme| (ThemeChoice::Own(theme.name.clone()), theme.name.clone()));
    for (choice, name) in stock.into_iter().chain(own) {
        let mut current = chosen.clone();
        if ui.radio_value(&mut current, choice, name).changed() {
            answer.changes.push(PrefsChange::Theme(current));
        }
    }
}

/// The button that puts every colour of `shown` back to its base's; greyed while none differs.
fn reset_all(ui: &mut Ui, strings: &Strings, shown: &Theme, answer: &mut PrefsAnswer) {
    let help = strings.text(PrefsText::ResetAllHelp);
    let button = Button::new(strings.text(PrefsText::ResetAll));
    let button = ui.add_enabled(!shown.own.is_empty(), button);
    let button = button.on_hover_text(help).on_disabled_hover_text(help);
    let button = button.accessible_name(strings.text(PrefsText::ResetAllName));
    if button.clicked() {
        answer.changes.push(PrefsChange::Run {
            command: CMD_RESET,
            params: settings(&[("theme", &shown.name)]),
        });
    }
}

/// Asks for the name of a copy of the theme `from`.
fn ask_copy(from: &str, answer: &mut PrefsAnswer) {
    answer.changes.push(PrefsChange::Ask {
        command: CMD_COPY,
        params: settings(&[("from", from)]),
    });
}

/// Puts the colour of the base back for `role`.
fn reset_role(shown: &Theme, role: Role, answer: &mut PrefsAnswer) {
    answer.changes.push(PrefsChange::Run {
        command: CMD_RESET,
        params: settings(&[("theme", &shown.name), ("role", role.id())]),
    });
}

/// Why the colour of `role` in `shown` is hard to read, with a sentence for each surface it has
/// too little contrast against.
fn hard_to_read(strings: &Strings, shown: &Theme, role: Role) -> Option<String> {
    let colour = shown.colour(role);
    let poor = PAIRS
        .iter()
        .filter(|&&(mark, _, _)| mark == role)
        .filter_map(|&(_, surface, needed)| {
            let ratio = contrast_ratio(colour, shown.colour(surface));
            (ratio < needed).then(|| {
                // Cut off, so that a ratio just short of the needed one does not read as it.
                let ratio = format!("{:.1}", (ratio * 10.0).floor() / 10.0);
                let needed = needed.to_string();
                let args = [
                    ("surface", strings.text(surface.name())),
                    ("ratio", ratio.as_str()),
                    ("needed", needed.as_str()),
                ];
                strings.format(PrefsText::HardToRead, &args)
            })
        })
        .collect::<Vec<_>>();
    (!poor.is_empty()).then(|| poor.join("\n"))
}
