// SPDX-License-Identifier: GPL-3.0-only
//! Icon buttons: the shared row under the menu bar and the grid along the edge of a panel's pane
//! are drawn from the same button.

use egui::vec2;
use vulcan_cmd::{CheckKind, CommandId, Session};

use vulcan_cmd::Action;

use crate::icons::ICON_FAMILY;
use crate::panel_context::{PanelEnv, command_row, slot_row};
use crate::{Icon, Text, UiRegistry, labels};

/// The seconds a primary press on a button with hold choices lasts before its pop-up opens: the
/// usual press-and-hold threshold of desktop toolkits.
pub(crate) const HOLD_SECONDS: f64 = 0.5;

/// The side of a button in a panel's grid, in points.
const BUTTON_POINTS: f32 = 28.0;

/// The empty space on each side of a panel's grid, in points.
const GRID_MARGIN: f32 = 4.0;

/// The number of buttons in a row of a panel's grid.
const GRID_COLUMNS: usize = 2;

/// The length in points of each of the two short sides of the triangle that marks a button with a
/// menu of choices.
const CORNER_LEG_POINTS: f32 = 5.0;

/// The distance in points from the button's lower right corner to the right angle of that
/// triangle, along each side.
const CORNER_INSET_POINTS: f32 = 2.0;

/// The width in points that a grid of two columns of buttons takes in `ui`, margins included.
pub(crate) fn grid_width(ui: &egui::Ui) -> f32 {
    let gaps = (GRID_COLUMNS - 1) as f32;
    GRID_COLUMNS as f32 * BUTTON_POINTS + gaps * ui.spacing().item_spacing.x + 2.0 * GRID_MARGIN
}

/// The part of the grid's area `rect` that holds the buttons: `rect` less the margin on each side.
pub(crate) fn grid_inset(rect: egui::Rect) -> egui::Rect {
    rect.shrink(GRID_MARGIN)
}

/// Draws the button of `command` showing `icon`, at least `side` points square, and returns its
/// response and its accessible name; `None` when no mod registered the command.
///
/// The accessible name is the command's text, and the tooltip is that text with the first
/// shortcut, when there is one. The button is greyed out while the command is disabled and shows
/// as pressed while its check mark is on. A button that gains the keyboard focus scrolls into
/// view. With `corner` set, a small filled triangle in the lower right corner, in the text colour
/// of the button's current state, shows that the button opens a menu.
pub(crate) fn draw_button(
    ui: &mut egui::Ui,
    env: PanelEnv<'_>,
    (command, icon): (&CommandId, Icon),
    side: f32,
    corner: bool,
) -> Option<(egui::Response, String)> {
    let registry = env.session().registry();
    let def = registry.command(command)?;
    let name = labels::command_text(env.strings, registry, env.toggles, def);
    let tip = match labels::shortcut_text(
        env.session(),
        &Action::Command(command.clone()),
        env.platform,
    ) {
        Some(shortcut) => {
            let args = [("command", name.as_str()), ("shortcut", shortcut.as_str())];
            env.strings.format(Text::ToolbarTooltip, &args)
        }
        None => name.clone(),
    };
    let enabled = env.session().is_enabled(command);
    let pressed = matches!(env.session().check_state(command), Some((_, true)));
    let family = egui::FontFamily::Name(ICON_FAMILY.into());
    let glyph = egui::RichText::new(icon.0).family(family);
    let button = egui::Button::new(glyph)
        .selected(pressed)
        .min_size(vec2(side, side));
    let response = ui.add_enabled(enabled, button);
    if corner {
        let colour = ui.style().interact(&response).text_color();
        let right_angle = response.rect.max - vec2(CORNER_INSET_POINTS, CORNER_INSET_POINTS);
        let triangle = vec![
            right_angle,
            right_angle - vec2(CORNER_LEG_POINTS, 0.0),
            right_angle - vec2(0.0, CORNER_LEG_POINTS),
        ];
        ui.painter().add(egui::Shape::convex_polygon(
            triangle,
            colour,
            egui::Stroke::NONE,
        ));
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let response = response.accessible_name(&name);
    let response = response.on_hover_text(&tip).on_disabled_hover_text(&tip);
    Some((response, name))
}

/// The icon of the first of `choices` whose check state is a checked choice, or `None` when none
/// is checked.
pub(crate) fn checked_icon(session: &Session, choices: &[(CommandId, Icon)]) -> Option<Icon> {
    choices
        .iter()
        .find(|(choice, _)| matches!(session.check_state(choice), Some((CheckKind::Choice, true))))
        .map(|(_, icon)| *icon)
}

/// Opens the pop-up of `choices` beside the button whose `response` is given once its primary
/// press has lasted `HOLD_SECONDS`, or when the button is clicked with the secondary button
/// (a held secondary or middle press opens nothing before its release), draws the pop-up while it
/// is open and adds the commands clicked to `chosen`. With `active` set, the choices are the
/// members of a slot: each row shows its icon and the row of `active` is marked. Without it each
/// row is a plain menu entry. The release of the press that opened the pop-up is not a click: the
/// function returns whether this frame's click is that release, so the caller does not run the
/// button's command for it.
///
/// Alt+Down while the button has the keyboard focus opens the pop-up too, without moving the focus
/// to another button, and gives the keyboard focus to a row: the row of `active`, else the first.
/// The arrow keys then move between the rows, Enter or Space chooses one and Escape closes the
/// pop-up. When the pop-up was opened by that key, closing it gives the keyboard focus back to the
/// button.
fn hold_popup(
    ui: &mut egui::Ui,
    env: PanelEnv<'_>,
    response: &egui::Response,
    name: &str,
    choices: &[(CommandId, Icon)],
    active: Option<&CommandId>,
    chosen: &mut Vec<CommandId>,
) -> bool {
    let memory = response.id.with("press_opened_popup");
    let mut opened_by_press = ui
        .data(|data| data.get_temp::<bool>(memory))
        .unwrap_or(false);
    let down =
        response.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_down());
    let mut open = None;
    if down && !opened_by_press {
        let (now, start) = ui.input(|input| (input.time, input.pointer.press_start_time()));
        if let Some(start) = start {
            let held = now - start;
            if held >= HOLD_SECONDS {
                opened_by_press = true;
                open = Some(egui::SetOpenCommand::Bool(true));
            } else {
                ui.ctx()
                    .request_repaint_after_secs((HOLD_SECONDS - held) as f32);
            }
        }
    }
    if response.secondary_clicked() {
        open = Some(egui::SetOpenCommand::Bool(true));
    }
    let keyboard = response.id.with("keyboard_menu");
    let (mut by_key, mut focus_row, mut shown_before) = ui
        .data(|data| data.get_temp::<(bool, bool, bool)>(keyboard))
        .unwrap_or_default();
    let key = egui::Modifiers::ALT;
    if response.has_focus() && ui.input_mut(|input| input.consume_key(key, egui::Key::ArrowDown)) {
        open = Some(egui::SetOpenCommand::Bool(true));
        (by_key, focus_row, shown_before) = (true, true, false);
    }
    let releases_the_opening_press = response.clicked() && opened_by_press;
    if !down {
        opened_by_press = false;
    }
    ui.data_mut(|data| data.insert_temp(memory, opened_by_press));
    let label = env
        .strings
        .format(Text::ToolbarChoices, &[("command", name)]);
    let target = active
        .and_then(|active| choices.iter().position(|(choice, _)| choice == active))
        .unwrap_or(0);
    let shown = egui::Popup::menu(response)
        .open_memory(open)
        .accessible_name(label)
        .show(|ui| {
            for (index, (choice, icon)) in choices.iter().enumerate() {
                let row = match active {
                    Some(active) => slot_row(ui, env, choice, *icon, choice == active),
                    None => command_row(ui, env, choice),
                };
                let Some(row) = row else {
                    continue;
                };
                if focus_row && index == target && !ui.is_sizing_pass() {
                    row.request_focus();
                    ui.request_repaint();
                    focus_row = false;
                }
                if row.clicked() {
                    chosen.push(choice.clone());
                    ui.close();
                }
            }
        })
        .is_some();
    if by_key && shown_before && !shown {
        response.request_focus();
        by_key = false;
    }
    ui.data_mut(|data| data.insert_temp(keyboard, (by_key, focus_row, shown)));
    releases_the_opening_press
}

/// Draws the buttons `items` into `ui` as a row and returns the commands whose button, or whose
/// entry in a button's pop-up, was clicked this frame.
///
/// A button with hold choices shows the icon of the checked choice and opens them in a pop-up
/// when pressed and held. The buttons wrap onto further rows when they pass the available width,
/// because a mod may add any number of them.
pub(crate) fn show(
    ui: &mut egui::Ui,
    env: PanelEnv<'_>,
    items: &[(CommandId, Icon)],
    registry: &UiRegistry,
) -> Vec<CommandId> {
    let mut chosen = Vec::new();
    ui.horizontal_wrapped(|ui| {
        for (command, icon) in items {
            let hold = registry.toolbar_hold_choices(command);
            let icon = checked_icon(env.session(), hold).unwrap_or(*icon);
            let drawn = draw_button(ui, env, (command, icon), 0.0, !hold.is_empty());
            let Some((response, name)) = drawn else {
                continue;
            };
            let swallowed =
                !hold.is_empty() && hold_popup(ui, env, &response, &name, hold, None, &mut chosen);
            if response.clicked() && !swallowed {
                chosen.push(command.clone());
            }
        }
    });
    chosen
}

/// Draws the buttons `items` into `ui` as a grid of two columns, filled row by row, and returns
/// the commands whose button, or whose entry in a button's pop-up, was clicked this frame.
///
/// Every item takes one cell. A button with hold choices shows the icon of the checked choice and
/// opens them in a pop-up when pressed and held; a slot shows its active member.
pub(crate) fn show_grid(
    ui: &mut egui::Ui,
    env: PanelEnv<'_>,
    items: &[(CommandId, Icon)],
    registry: &UiRegistry,
) -> Vec<CommandId> {
    let mut chosen = Vec::new();
    let grid = egui::Grid::new("tool_grid")
        .min_col_width(BUTTON_POINTS)
        .min_row_height(BUTTON_POINTS);
    grid.show(ui, |ui| {
        let mut column = 0;
        for (command, icon) in items {
            let slot = registry.toolbar_slot(command);
            let hold = registry.toolbar_hold_choices(command);
            let (command, icon, active) = if slot.is_empty() {
                let icon = checked_icon(env.session(), hold).unwrap_or(*icon);
                (command, icon, None)
            } else {
                let (member, member_icon) = env.slots.active(command, slot);
                (member, *member_icon, Some(member))
            };
            let menu = if slot.is_empty() { hold } else { slot };
            // The grid reserves exactly `BUTTON_POINTS` a column. With the usual padding a wide
            // icon glyph makes its button wider than that and the column runs past the pane's
            // edge; every glyph is narrower than the column without it.
            let padding = ui.spacing().button_padding;
            ui.spacing_mut().button_padding.x = 0.0;
            let drawn = draw_button(ui, env, (command, icon), BUTTON_POINTS, !menu.is_empty());
            ui.spacing_mut().button_padding = padding;
            let Some((response, name)) = drawn else {
                continue;
            };
            let swallowed = !menu.is_empty()
                && hold_popup(ui, env, &response, &name, menu, active, &mut chosen);
            if response.clicked() && !swallowed {
                chosen.push(command.clone());
            }
            column += 1;
            if column >= GRID_COLUMNS {
                ui.end_row();
                column = 0;
            }
        }
    });
    chosen
}
