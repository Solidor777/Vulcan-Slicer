// SPDX-License-Identifier: AGPL-3.0-only
//! The Issues panel: all that can spoil the print of the plate, one row each.

use std::time::Duration;

use vulcan_cmd::checks::CheckState;
use vulcan_cmd::{FixAct, Issue, IssueKind, IssueList, IssueSize, IssueSort, ListRow};
use vulcan_graph::{Message, Value, built_in_name};

use super::problems::{fix_button, problem_row};
use super::{glyph, icon_text, run, text_of};
use crate::editors::with_help;
use crate::panel_context::{PanelEnv, plate_of, scrolled_rows};
use crate::preview::grouped;
use crate::profiles::{ask_printer, ask_resin};
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, PanelView, Strings};

#[cfg(test)]
mod tests;

define_texts! {
    pub(crate) enum IssueText {
        Island => "issues.island" = "Island",
        Overhang => "issues.overhang" = "Overhang",
        Trap => "issues.trap" = "Resin trap",
        Cup => "issues.cup" = "Suction cup",
        Bounds => "issues.bounds" = "Bounds",
        Height => "issues.height" = "Height",
        Empty => "issues.empty" = "Empty layers",
        IslandHelp => "issues.island_help"
            = "A piece that starts in mid-air (an island). It floats off or sticks to the film, the clear sheet under the resin.",
        OverhangHelp => "issues.overhang_help"
            = "A part that sticks out too far with nothing under it, so it can sag or tear off.",
        TrapHelp => "issues.trap_help" = "Liquid resin shut inside the model that cannot run out.",
        CupHelp => "issues.cup_help"
            = "A hollow that opens downward and sticks to the film each time the plate lifts.",
        BoundsHelp => "issues.bounds_help"
            = "The model reaches the edge of the screen, so detail there is cut off.",
        HeightHelp => "issues.height_help" = "The model reaches higher than your printer can print.",
        EmptyHelp => "issues.empty_help" = "Layers with nothing in them to harden.",
        SupportHelp => "issues.support_help" = "Adds supports (thin struts that hold the model up while it prints) here.",
        RemoveSpeckHelp => "issues.remove_speck_help"
            = "Leaves this tiny dot, and every one its size or smaller, out of the print. Nothing \
               holds it up, so it would float in the resin.",
        CloseGapHelp => "issues.close_gap_help" = "Fills this small gap and every gap up to its height on the whole plate. Moving parts may stick together.",
        VentHelp => "issues.vent_help" = "Adds a hole that lets air in, so the hollow cannot stick to the film.",
        FillHelp => "issues.fill_help" = "Makes this hollow solid, so no resin is trapped in it.",
        DrainHelp => "issues.drain_help"
            = "Adds a hole that lets resin out. A trap needs a second one for air.",
        MoveInHelp => "issues.move_in_help" = "Moves the model just inside the screen, so nothing is cut off.",
        ArrangeHelp => "issues.arrange_help" = "Places all models apart on the plate.",
        ScaleHelp => "issues.scale_help" = "Makes the model smaller until it fits the printer.",
        SkipEmptyHelp => "issues.skip_empty_help"
            = "Leaves layers with nothing in them out of the print file; what is above moves down.",
        DropHelp => "issues.drop_help" = "Lowers the model, which hangs in mid-air, onto the plate.",
        Estimate => "issues.estimate" = "A guess, not tested on your printer.",
        PeelHelp => "issues.peel_help" = "Turn or hollow the model, or lift more slowly. The force is a guess, not tested on your printer.",
        /// Placeholder: `layer`.
        Layer => "issues.layer" = "Layer {layer}",
        /// Placeholders: `first`, `last`.
        Layers => "issues.layers" = "Layers {first}-{last}",
        None => "issues.none_of" = "-",
        Previous => "issues.previous" = "Previous issue",
        Next => "issues.next" = "Next issue",
        /// Placeholders: `at`, `count`.
        Position => "issues.position" = "{at} / {count}",
        /// Placeholder: `kind`.
        KindOf => "issues.kind_of" = "Kind: {kind}",
        All => "issues.all" = "All",
        /// Placeholder: `order`.
        SortBy => "issues.sort_by" = "Sort: {order}",
        ByLayer => "issues.by_layer" = "Layer",
        BySize => "issues.by_size" = "Size",
        ByKind => "issues.by_kind" = "Kind",
        /// Placeholder: `count`.
        Hidden => "issues.hidden" = "{count} hidden",
        ShowAll => "issues.show_all" = "Show all",
        ShowAllHelp => "issues.show_all_help" = "Brings back every hidden issue.",
        KindHelp => "issues.kind_help"
            = "Shows only one kind of issue. Previous and next go through what is shown.",
        SortHelp => "issues.sort_help"
            = "The order of the list, which previous and next follow.",
        StrongHelp => "issues.strong_help"
            = "Pulls harder than your printer should take and can tear the print. A guess, not tested.",
        /// Placeholder: `size`.
        StrongName => "issues.strong_name" = "{size}, over the limit",
        /// Placeholders: `action`, `row`.
        ButtonName => "issues.button_name" = "{action}: {row}",
        SupportAll => "issues.support_all" = "Support all",
        SupportAllHelp => "issues.support_all_help"
            = "Adds supports under every problem in this list.",
        Hide => "issues.hide" = "Hide",
        HideHelp => "issues.hide_help" = "Hides this issue; \"Show all\" brings it back.",
        /// Placeholder: `percent`.
        Checking => "issues.checking" = "Checking, {percent} %.",
        NoneOfKind => "issues.none_of_kind" = "No issues of this kind.",
        /// Placeholder: `name`.
        Unchecked => "issues.unchecked" = "{name}: a step failed, not checked.",
        NoPrinter => "issues.no_printer" = "Choose a printer.",
        NoResin => "issues.no_resin" = "Choose a resin.",
        ChoosePrinter => "issues.choose_printer" = "Choose printer",
        ChoosePrinterHelp => "issues.choose_printer_help"
            = "The checks need to know your printer. Opens the list of printers.",
        ChooseResin => "issues.choose_resin" = "Choose resin",
        ChooseResinHelp => "issues.choose_resin_help"
            = "The checks of the layers need a resin. Opens the list of resins.",
        SmallOne => "issues.small_one" = "1 small overhang",
        /// Placeholder: `count`.
        Small => "issues.small" = "{count} small overhangs",
        Show => "issues.show" = "Show",
        ShowHelp => "issues.show_help" = "Gives each small overhang a row of its own.",
        Close => "issues.close" = "Close",
        CloseHelp => "issues.close_help" = "Closes this bar. The problem stays in the list.",
        /// Placeholders: `name`, `count`.
        Title => "issues.title" = "{name} ({count})",
    }
}

/// How often the share of the layers checked is read again.
const REFRESH: Duration = Duration::from_millis(100);

/// The widths of the columns of a row: kind, model, layers and size, points.
const COLUMNS: [f32; 4] = [90.0, 110.0, 110.0, 70.0];

fn order_name(sort: IssueSort) -> IssueText {
    match sort {
        IssueSort::Layer => IssueText::ByLayer,
        IssueSort::Size => IssueText::BySize,
        IssueSort::Kind => IssueText::ByKind,
    }
}

/// The name of a kind of issue.
pub(crate) fn kind_name(kind: IssueKind) -> IssueText {
    match kind {
        IssueKind::Island => IssueText::Island,
        IssueKind::Overhang => IssueText::Overhang,
        IssueKind::Trap => IssueText::Trap,
        IssueKind::Cup => IssueText::Cup,
        IssueKind::Bounds => IssueText::Bounds,
        IssueKind::Height => IssueText::Height,
        IssueKind::Empty => IssueText::Empty,
    }
}

fn kind_help(kind: IssueKind) -> IssueText {
    match kind {
        IssueKind::Island => IssueText::IslandHelp,
        IssueKind::Overhang => IssueText::OverhangHelp,
        IssueKind::Trap => IssueText::TrapHelp,
        IssueKind::Cup => IssueText::CupHelp,
        IssueKind::Bounds => IssueText::BoundsHelp,
        IssueKind::Height => IssueText::HeightHelp,
        IssueKind::Empty => IssueText::EmptyHelp,
    }
}

/// What the button with the label of the message key `key` does.
fn button_help(key: &str) -> IssueText {
    match key {
        "issue.support" => IssueText::SupportHelp,
        "issue.remove_speck" => IssueText::RemoveSpeckHelp,
        "issue.close_gap" => IssueText::CloseGapHelp,
        "issue.vent" => IssueText::VentHelp,
        "issue.fill" => IssueText::FillHelp,
        "issue.drain" => IssueText::DrainHelp,
        "issue.move_in" => IssueText::MoveInHelp,
        "issue.scale" => IssueText::ScaleHelp,
        "issue.skip_empty" => IssueText::SkipEmptyHelp,
        "issue.drop" => IssueText::DropHelp,
        // The one button of an issue that is not the issues' own.
        _ => IssueText::ArrangeHelp,
    }
}

/// The colour of the kind of an issue.
pub(crate) fn kind_colour(ctx: &egui::Context, kind: IssueKind) -> egui::Color32 {
    theme::colour(ctx, theme::issue_role(kind))
}

/// How large an issue is, with its unit.
pub(crate) fn size_text(size: &IssueSize) -> String {
    let decimals = |value: f64, whole_from: f64| {
        if value >= whole_from {
            grouped(value.round() as u64)
        } else if value < 0.1 {
            format!("{value:.2}")
        } else {
            format!("{value:.1}")
        }
    };
    match *size {
        IssueSize::AreaMm2(area) => format!("{} mm²", decimals(area, 10.0)),
        IssueSize::VolumeMm3(volume) if volume >= 100.0 => format!("{:.1} ml", volume / 1000.0),
        IssueSize::VolumeMm3(volume) => format!("{} mm³", decimals(volume, 10.0)),
        IssueSize::ForceN(force) => format!("{} N", decimals(force, 10.0)),
        IssueSize::LengthMm(length) => format!("{} mm", decimals(length, 10.0)),
        IssueSize::Layers(layers) => layers.to_string(),
    }
}

/// Draws the buttons that mend `issue`, each with what it does on hover and named after its
/// action and the `row` it belongs to.
pub(crate) fn issue_buttons(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    issue: &Issue,
    row: &str,
) {
    for fix in &issue.fixes {
        let strings = cx.strings();
        let help = strings.text(button_help(&fix.label.key().to_string()));
        let action = strings.message(&fix.label);
        let name = button_name(strings, &action, row);
        fix_button(ui, cx, fix)
            .on_hover_text(help)
            .accessible_name(name);
    }
}

fn button_name(strings: &Strings, action: &str, row: &str) -> String {
    strings.format(IssueText::ButtonName, &[("action", action), ("row", row)])
}

/// The title of the panel's tab: `name`, with the number of rows that are not folded when there
/// are any.
pub(crate) fn tab_title(env: PanelEnv<'_>, name: &str) -> String {
    let rows = env.engine.list_rows(plate_of(env.session()));
    let folded = |row: &&ListRow| matches!(row, ListRow::Small(_));
    match rows.iter().filter(|row| !folded(row)).count() {
        0 => name.to_owned(),
        count => {
            let count = count.to_string();
            let args = [("name", name), ("count", count.as_str())];
            env.strings.format(IssueText::Title, &args)
        }
    }
}

/// The Issues panel.
#[derive(Default)]
pub(crate) struct IssuesPanel {
    /// The key of the issue that was chosen when the panel was drawn last.
    seen: Option<String>,
}

impl PanelView for IssuesPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| self.issues(ui, cx));
    }
}

impl IssuesPanel {
    fn issues(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let strings = cx.strings();
        let list = cx.issues();
        match list.state {
            CheckState::NoPrinter => {
                ui.horizontal(|ui| {
                    ui.label(strings.text(IssueText::NoPrinter));
                    if ui
                        .button(strings.text(IssueText::ChoosePrinter))
                        .on_hover_text(strings.text(IssueText::ChoosePrinterHelp))
                        .clicked()
                    {
                        ask_printer(ui.ctx());
                    }
                });
            }
            CheckState::Checking { progress } => {
                let percent = format!("{:.0}", (progress * 100.0).floor());
                ui.label(strings.format(IssueText::Checking, &[("percent", &percent)]));
                ui.ctx().request_repaint_after(REFRESH);
            }
            CheckState::NoResin => {
                ui.horizontal(|ui| {
                    ui.label(strings.text(IssueText::NoResin));
                    if ui
                        .button(strings.text(IssueText::ChooseResin))
                        .on_hover_text(strings.text(IssueText::ChooseResinHelp))
                        .clicked()
                    {
                        ask_resin(ui.ctx());
                    }
                });
            }
            CheckState::Failed => {
                ui.label(message(strings, "issue.check_failed"));
            }
            CheckState::Ready => {}
        }
        let document = cx.session().editor().document();
        for &model in &list.unchecked {
            let args = [("name", text_of(document, model, "name"))];
            ui.label(strings.format(IssueText::Unchecked, &args));
        }
        let chosen = cx.session().issue();
        let rows = cx.list_rows();
        // The rows that are an issue each: what previous and next go through.
        let issues: Vec<&Issue> = rows
            .iter()
            .filter_map(|row| match row {
                ListRow::Issue(issue) => Some(issue),
                _ => None,
            })
            .collect();
        // A chosen kind stays in sight, so that it can be changed back.
        if !list.issues.is_empty() || cx.session().issue_view().kind.is_some() {
            head(ui, cx, &list, &issues);
        }
        if rows.is_empty() {
            if list.state == CheckState::Ready && list.unchecked.is_empty() {
                let others = cx.session().issue_view().kind.is_some()
                    && list.issues.iter().any(|issue| !issue.hidden);
                ui.label(if others {
                    strings.text(IssueText::NoneOfKind).to_owned()
                } else {
                    message(strings, "issue.none")
                });
            }
            return;
        }
        if cx.has_panel_focus()
            && !cx.keys_blocked()
            && !ui.ctx().text_edit_focused()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let (up, down) = ui.input_mut(|input| {
                let mut pressed = |key| input.consume_key(egui::Modifiers::NONE, key);
                (pressed(egui::Key::ArrowUp), pressed(egui::Key::ArrowDown))
            });
            if up || down {
                go_on(cx, down);
            }
        }
        // A choice made elsewhere, by a key or a click in a view, is brought into sight.
        let moved = chosen != self.seen.as_deref();
        self.seen = chosen.map(str::to_owned);
        let at = rows.iter().position(
            |row| matches!(row, ListRow::Issue(issue) if Some(issue.key.as_str()) == chosen),
        );
        let scroll = at.filter(|_| moved);
        scrolled_rows(ui, |ui| {
            let height = ui.spacing().interact_size.y;
            let step = height + ui.spacing().item_spacing.y;
            let top = ui.cursor().top();
            let clip = ui.clip_rect();
            let index = |y: f32| ((y - top) / step).max(0.0);
            let first = (index(clip.top()).floor() as usize).min(rows.len());
            let last = (index(clip.bottom()).ceil() as usize).clamp(first, rows.len());
            if let Some(at) = scroll {
                let y = top + at as f32 * step;
                let x = ui.cursor().left();
                let row = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(1.0, height));
                ui.scroll_to_rect(row, None);
            }
            ui.add_space(first as f32 * step);
            for (number, listed) in rows.iter().enumerate().take(last).skip(first) {
                ui.push_id(number, |ui| match listed {
                    ListRow::Problem(problem) => problem_row(ui, cx, problem),
                    ListRow::Issue(issue) => {
                        row(ui, cx, issue, Some(issue.key.as_str()) == chosen);
                    }
                    ListRow::Small(small) => small_row(ui, cx, small.len()),
                });
            }
            ui.add_space((rows.len() - last) as f32 * step);
        });
    }
}

/// Draws the one row of the `count` overhangs too small to each have a row.
fn small_row(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, count: usize) {
    let strings = cx.strings();
    let words = if count == 1 {
        strings.text(IssueText::SmallOne).to_owned()
    } else {
        strings.format(IssueText::Small, &[("count", &count.to_string())])
    };
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
        let colour = kind_colour(ui.ctx(), IssueKind::Overhang);
        ui.painter().circle_filled(dot.center(), 4.0, colour);
        ui.label(&words);
        let name = button_name(strings, strings.text(IssueText::Show), &words);
        if ui
            .button(strings.text(IssueText::Show))
            .on_hover_text(strings.text(IssueText::ShowHelp))
            .accessible_name(name)
            .clicked()
        {
            run(cx, "issue.show_small", &[("on", Value::Bool(true))]);
        }
    });
}

/// The arrow to the issue after the chosen one, or to the one before it.
pub(crate) fn step_arrow(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    forward: bool,
    enabled: bool,
) {
    let (icon, name) = if forward {
        (glyph::CHEVRON_RIGHT, IssueText::Next)
    } else {
        (glyph::CHEVRON_LEFT, IssueText::Previous)
    };
    let name = cx.strings().text(name);
    let button = ui.add_enabled(enabled, egui::Button::new(icon_text(icon)));
    if button.on_hover_text(name).accessible_name(name).clicked() {
        go_on(cx, forward);
    }
}

/// The button that closes the bar of the chosen issue.
pub(crate) fn close_button(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let strings = cx.strings();
    if ui
        .button(strings.text(IssueText::Close))
        .on_hover_text(strings.text(IssueText::CloseHelp))
        .clicked()
    {
        run(cx, "issue.close", &[]);
    }
}

/// The arrows, the place in the list, the kind, the order, the hidden ones and Support all.
fn head(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, list: &IssueList, rows: &[&Issue]) {
    let strings = cx.strings();
    let chosen = cx.session().issue();
    let view = cx.session().issue_view();
    ui.horizontal_wrapped(|ui| {
        step_arrow(ui, cx, false, !rows.is_empty());
        let at = rows
            .iter()
            .position(|issue| Some(issue.key.as_str()) == chosen);
        let at = at.map_or_else(
            || strings.text(IssueText::None).to_owned(),
            |at| (at + 1).to_string(),
        );
        let count = rows.len().to_string();
        let args = [("at", at.as_str()), ("count", count.as_str())];
        ui.label(strings.format(IssueText::Position, &args));
        step_arrow(ui, cx, true, !rows.is_empty());
        let kind_text =
            |kind: Option<IssueKind>| strings.text(kind.map_or(IssueText::All, kind_name));
        let shown = [("kind", kind_text(view.kind))];
        let name = strings.format(IssueText::KindOf, &shown);
        let mut kind = view.kind;
        let response = egui::ComboBox::from_id_salt("issues.kind")
            .selected_text(&name)
            .show_ui(ui, |ui| {
                for choice in std::iter::once(None).chain(IssueKind::ALL.map(Some)) {
                    ui.selectable_value(&mut kind, choice, kind_text(choice));
                }
            })
            .response;
        with_help(response, strings.text(IssueText::KindHelp)).accessible_name(name);
        if kind != view.kind {
            let choice = kind.map_or("all", IssueKind::choice_id);
            run(
                cx,
                "issue.show_kind",
                &[("kind", Value::Choice(choice.to_owned()))],
            );
        }
        let shown = [("order", strings.text(order_name(view.sort)))];
        let name = strings.format(IssueText::SortBy, &shown);
        let mut sort = view.sort;
        let response = egui::ComboBox::from_id_salt("issues.order")
            .selected_text(&name)
            .show_ui(ui, |ui| {
                for choice in IssueSort::ALL {
                    ui.selectable_value(&mut sort, choice, strings.text(order_name(choice)));
                }
            })
            .response;
        with_help(response, strings.text(IssueText::SortHelp)).accessible_name(name);
        if sort != view.sort {
            let choice = sort.choice_id().to_owned();
            run(cx, "issue.sort", &[("order", Value::Choice(choice))]);
        }
        let hidden = list.issues.iter().filter(|issue| issue.hidden).count();
        if hidden > 0 {
            let count = hidden.to_string();
            ui.weak(strings.format(IssueText::Hidden, &[("count", &count)]));
            if ui
                .button(strings.text(IssueText::ShowAll))
                .on_hover_text(strings.text(IssueText::ShowAllHelp))
                .clicked()
            {
                run(cx, "issue.show_all", &[]);
            }
        }
        if matches!(view.kind, Some(IssueKind::Island | IssueKind::Overhang))
            && rows.iter().any(|issue| !issue.fixes.is_empty())
            && ui
                .button(strings.text(IssueText::SupportAll))
                .on_hover_text(strings.text(IssueText::SupportAllHelp))
                .clicked()
        {
            support_all(cx, rows);
        }
    });
}

fn message(strings: &Strings, key: &str) -> String {
    strings.message(&Message::parse(key).expect("a built-in message key is valid"))
}

fn go_to(cx: &mut PanelContext<'_>, issue: &Issue) {
    run(
        cx,
        "issue.go_to",
        &[("key", Value::Text(issue.key.clone()))],
    );
}

/// Goes to the row after, or before, the chosen one, as the keys do.
fn go_on(cx: &mut PanelContext<'_>, forward: bool) {
    let command = if forward {
        "issue.next"
    } else {
        "issue.previous"
    };
    run(cx, command, &[]);
}

/// The supports of the Support button of each issue of `rows`, in one run.
fn support_all(cx: &mut PanelContext<'_>, rows: &[&Issue]) {
    let (mut models, mut places) = (Vec::new(), Vec::new());
    for issue in rows {
        // An issue without buttons is of a shape that is being checked anew.
        let held = issue.fixes.iter().find_map(|fix| match &fix.act {
            FixAct::Run { command, params } if command.to_string() == "support.place_under" => {
                params.get(&built_in_name("at"))
            }
            _ => None,
        });
        if let (Some(model), Some(Value::List(at))) = (issue.model, held) {
            models.resize(models.len() + at.len(), model);
            places.extend_from_slice(at);
        }
    }
    if !places.is_empty() {
        let settings = [
            ("models", Value::RefList(models)),
            ("at", Value::List(places)),
        ];
        run(cx, "support.place_all", &settings);
    }
}

/// Draws the row of `issue`. A click beside its buttons goes to it.
fn row(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, issue: &Issue, chosen: bool) {
    let strings = cx.strings();
    let document = cx.session().editor().document();
    let kind = strings.text(kind_name(issue.kind));
    let model = issue.model.map_or_else(
        || strings.text(IssueText::None).to_owned(),
        |model| text_of(document, model, "name").to_owned(),
    );
    // Layers are counted from 1 for a person, and as the layer views count them.
    let shown = issue
        .layers
        .as_ref()
        .map(|layers| cx.layer_heights().shown_range(layers));
    let layers = match &shown {
        None => strings.text(IssueText::None).to_owned(),
        Some(layers) if layers.len() == 1 => {
            let layer = (layers.start + 1).to_string();
            strings.format(IssueText::Layer, &[("layer", &layer)])
        }
        Some(layers) => {
            let first = (layers.start + 1).to_string();
            let args = [("first", first.as_str()), ("last", &layers.end.to_string())];
            strings.format(IssueText::Layers, &args)
        }
    };
    let size = size_text(&issue.size);
    let height = ui.spacing().interact_size.y;
    let area = egui::vec2(ui.available_width(), height);
    // Taken before the buttons are drawn, so that they lie over it and keep their own clicks.
    let rect = egui::Rect::from_min_size(ui.cursor().min, area);
    let response = ui.interact(rect, ui.scope_id().with("row"), egui::Sense::click());
    let size_name = if issue.strong {
        strings.format(IssueText::StrongName, &[("size", &size)])
    } else {
        size.clone()
    };
    let name = format!("{kind}, {model}, {layers}, {size_name}");
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, chosen, &name));
    if chosen || response.hovered() {
        let visuals = ui.visuals();
        let fill = if chosen {
            visuals.selection.bg_fill
        } else {
            visuals.widgets.hovered.weak_bg_fill
        };
        ui.painter().rect_filled(rect, 2.0, fill);
    }
    if response.has_focus() {
        let stroke = ui.visuals().selection.stroke;
        ui.painter()
            .rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
    }
    if response.clicked() {
        go_to(cx, issue);
    }
    let side = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(area, side, |ui| {
        ui.set_min_height(height);
        ui.style_mut().interaction.selectable_labels = false;
        let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(dot.center(), 4.0, kind_colour(ui.ctx(), issue.kind));
        let estimate = matches!(issue.size, IssueSize::ForceN(_));
        let size_help = if issue.strong {
            Some(IssueText::StrongHelp)
        } else {
            estimate.then_some(IssueText::Estimate)
        };
        let cells = [
            (kind, Some(strings.text(kind_help(issue.kind)))),
            (model.as_str(), None),
            (layers.as_str(), None),
            (size.as_str(), size_help.map(|help| strings.text(help))),
        ];
        for (column, ((text, help), width)) in cells.into_iter().zip(COLUMNS).enumerate() {
            ui.allocate_ui_with_layout(egui::vec2(width, height), side, |ui| {
                ui.set_min_width(width);
                let mut text = egui::RichText::new(text);
                if issue.strong && column == 3 {
                    // On the chosen row the text keeps the colour that can be read there.
                    let colour = if chosen {
                        ui.visuals().selection.stroke.color
                    } else {
                        ui.visuals().warn_fg_color
                    };
                    ui.label(icon_text(glyph::WARNING).color(colour));
                    text = text.strong().color(colour);
                }
                let label = ui.add(egui::Label::new(text).truncate());
                if let Some(help) = help {
                    label.on_hover_text(help);
                }
            });
        }
        issue_buttons(ui, cx, issue, &name);
        let hide = button_name(strings, strings.text(IssueText::Hide), &name);
        if ui
            .button(icon_text(glyph::XMARK))
            .on_hover_text(strings.text(IssueText::HideHelp))
            .accessible_name(hide)
            .clicked()
        {
            run(cx, "issue.hide", &[("key", Value::Text(issue.key.clone()))]);
        }
    });
}
