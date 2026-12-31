// SPDX-License-Identifier: AGPL-3.0-only
//! Comparing the layer looked at with those below and above it: the command that chooses how, the
//! menu of the choices and the colours of the dots.

use std::cell::Cell;

use egui::containers::menu::MenuButton;
use egui::{Color32, Ui};
use vulcan_cmd::{CommandDef, ParamValues, Registrar, RegistryError};
use vulcan_graph::{ChoiceOption, ParamDef, ParamSchema, ParamType, Value, built_in_name as name};

use crate::PanelContext;
use crate::shell_mod::command_id;
use crate::strings::define_texts;

define_texts! {
    enum CompareText {
        Compare => "preview.compare" = "Compare",
        CompareHelp => "preview.compare_help"
            = "Compares this layer with the ones below and above it.",
        Command => "preview.compare_command" = "Compare layers",
        With => "preview.compare_with" = "Compare with",
        WithHelp => "preview.compare_with_help" = "What the layer is compared with.",
        Layers => "preview.compare_layers" = "Layers",
        LayersHelp => "preview.compare_layers_help"
            = "3, 5 or 7 layers of onion skin, or how far the other layer of a split is from this one.",
        Off => "preview.compare_off" = "Off",
        OffHelp => "preview.compare_off_help" = "Shows this layer alone.",
        Below => "preview.compare_below" = "Below",
        BelowHelp => "preview.compare_below_help"
            = "Blue shows what only the layer below cures.",
        Above => "preview.compare_above" = "Above",
        AboveHelp => "preview.compare_above_help"
            = "Orange shows what only the layer above cures.",
        Both => "preview.compare_both" = "Both",
        BothHelp => "preview.compare_both_help"
            = "Blue shows what the layer below cures and this one does not, orange the same for the layer above.",
        Shared => "preview.compare_shared" = "Shared",
        SharedHelp => "preview.compare_shared_help"
            = "Green shows what this layer and its neighbours all cure.",
        Onion3 => "preview.compare_onion_3" = "Onion 3",
        Onion5 => "preview.compare_onion_5" = "Onion 5",
        Onion7 => "preview.compare_onion_7" = "Onion 7",
        OnionHelp => "preview.compare_onion_help"
            = "Shows the layers around this one, fainter the further they are: blue below, orange above.",
        SplitDown10 => "preview.compare_split_down_10" = "Split -10",
        SplitDown1 => "preview.compare_split_down_1" = "Split -1",
        SplitUp1 => "preview.compare_split_up_1" = "Split +1",
        SplitUp10 => "preview.compare_split_up_10" = "Split +10",
        SplitHelp => "preview.compare_split_help"
            = "Shows another layer right of a line that you can drag.",
    }
}

/// What a layer below, a layer above and what they share are shown in.
const BELOW: Color32 = Color32::from_rgb(70, 130, 255);
const ABOVE: Color32 = Color32::from_rgb(255, 150, 50);
const SHARED: Color32 = Color32::from_rgb(60, 200, 90);

/// What the layer is compared with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum With {
    #[default]
    Nothing,
    Below,
    Above,
    Both,
    Shared,
    Onion,
    Split,
}

/// Every choice of `preview.compare`, with its id and name.
const WITHS: [(With, &str, &str); 7] = [
    (With::Nothing, "none", "Off"),
    (With::Below, "below", "Below"),
    (With::Above, "above", "Above"),
    (With::Both, "both", "Both"),
    (With::Shared, "shared", "Shared"),
    (With::Onion, "onion", "Onion skin"),
    (With::Split, "split", "Split"),
];

/// The entries of the menu: what each compares with, its number of layers, name and hover text.
const ENTRIES: [(With, i32, CompareText, CompareText); 12] = [
    (With::Nothing, 0, CompareText::Off, CompareText::OffHelp),
    (With::Below, 0, CompareText::Below, CompareText::BelowHelp),
    (With::Above, 0, CompareText::Above, CompareText::AboveHelp),
    (With::Both, 0, CompareText::Both, CompareText::BothHelp),
    (
        With::Shared,
        0,
        CompareText::Shared,
        CompareText::SharedHelp,
    ),
    (With::Onion, 3, CompareText::Onion3, CompareText::OnionHelp),
    (With::Onion, 5, CompareText::Onion5, CompareText::OnionHelp),
    (With::Onion, 7, CompareText::Onion7, CompareText::OnionHelp),
    (
        With::Split,
        -10,
        CompareText::SplitDown10,
        CompareText::SplitHelp,
    ),
    (
        With::Split,
        -1,
        CompareText::SplitDown1,
        CompareText::SplitHelp,
    ),
    (
        With::Split,
        1,
        CompareText::SplitUp1,
        CompareText::SplitHelp,
    ),
    (
        With::Split,
        10,
        CompareText::SplitUp10,
        CompareText::SplitHelp,
    ),
];

/// The comparison chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Compare {
    pub(super) with: With,
    /// The layers of an onion skin, this one among them, or the offset of the other layer of a
    /// split; 0 for the usual one.
    pub(super) layers: i32,
}

thread_local! {
    /// The comparison chosen in the window of this thread, which runs both its commands and its
    /// panels.
    static CHOSEN: Cell<Compare> = const {
        Cell::new(Compare {
            with: With::Nothing,
            layers: 0,
        })
    };
}

impl Compare {
    pub(super) fn chosen() -> Compare {
        CHOSEN.get()
    }

    /// The layers that are compared with, counted from the one looked at, the nearest first.
    pub(super) fn offsets(self) -> Vec<i32> {
        match self.with {
            With::Nothing => Vec::new(),
            With::Below => vec![-1],
            With::Above => vec![1],
            With::Both | With::Shared => vec![-1, 1],
            With::Onion => (1..=self.reach()).flat_map(|far| [-far, far]).collect(),
            With::Split => vec![if self.layers == 0 { -1 } else { self.layers }],
        }
    }

    /// How many layers an onion skin reaches down and up.
    fn reach(self) -> i32 {
        (self.layers / 2).clamp(1, 3)
    }

    /// Colours the dots of the layer looked at, whose greys are `here`, by those of `others`: the
    /// greys of the layers at [`Compare::offsets`] that are drawn, each with its offset.
    pub(super) fn colour(self, dots: &mut [Color32], here: &[u8], others: &[(i32, Vec<u8>)]) {
        if matches!(self.with, With::Nothing | With::Split) || others.is_empty() {
            return;
        }
        for (at, (dot, &grey)) in dots.iter_mut().zip(here).enumerate() {
            if self.with == With::Shared {
                if grey > 0 && others.iter().all(|(_, other)| other[at] > 0) {
                    *dot = SHARED;
                }
                continue;
            }
            if grey > 0 {
                continue;
            }
            let Some(&(offset, _)) = others.iter().find(|(_, other)| other[at] > 0) else {
                continue;
            };
            let colour = if offset < 0 { BELOW } else { ABOVE };
            *dot = if self.with == With::Onion {
                let reach = self.reach();
                let share = (reach + 1 - offset.abs()) as f32 / reach as f32;
                Color32::BLACK.lerp_to_gamma(colour, share)
            } else {
                colour
            };
        }
    }
}

/// Registers `preview.compare`.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let options = WITHS
        .iter()
        .map(|&(_, id, label)| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect();
    let param = |id: &str, label, help, ty, default| ParamDef {
        name: name(id),
        label: text_of(label).to_owned(),
        help: text_of(help).to_owned(),
        ty,
        default: Some(default),
    };
    let params = ParamSchema::new(vec![
        param(
            "with",
            CompareText::With,
            CompareText::WithHelp,
            ParamType::Choice { options },
            Value::Choice("none".to_owned()),
        ),
        param(
            "layers",
            CompareText::Layers,
            CompareText::LayersHelp,
            ParamType::Int { min: -10, max: 10 },
            Value::Int(0),
        ),
    ])
    .expect("the comparison's settings are valid")
    .grouped_as_options();
    let command = CommandDef::new(
        command_id("preview.compare"),
        text_of(CompareText::Command),
        |_, params| {
            let wanted = params.get(&name("with"));
            let layers = match params.get(&name("layers")) {
                Some(&Value::Int(layers)) => layers as i32,
                _ => 0,
            };
            if let Some(&(with, ..)) = WITHS
                .iter()
                .find(|(_, id, _)| matches!(wanted, Some(Value::Choice(wanted)) if wanted == id))
            {
                CHOSEN.set(Compare { with, layers });
            }
            Ok(())
        },
    );
    registrar.command(command.with_params(params).internal())
}

/// The English of `text`, for what the registry holds.
fn text_of(text: CompareText) -> &'static str {
    crate::TextKey::english(text)
}

/// The "Compare" button with its menu. It is lit while something is compared.
pub(super) fn menu(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let chosen = Compare::chosen();
    let button = egui::Button::new(cx.strings().text(CompareText::Compare))
        .selected(chosen.with != With::Nothing);
    let help = cx.strings().text(CompareText::CompareHelp);
    let (response, _) = MenuButton::from_button(button).ui(ui, |ui| {
        for (with, layers, text, help) in ENTRIES {
            let on = chosen.with == with
                && (!matches!(with, With::Onion | With::Split) || chosen.layers == layers);
            let response = ui
                .selectable_label(on, cx.strings().text(text))
                .on_hover_text(cx.strings().text(help));
            if response.clicked() {
                let id = WITHS
                    .iter()
                    .find(|(known, ..)| *known == with)
                    .map_or("none", |&(_, id, _)| id);
                let values = ParamValues::from([
                    (name("with"), Value::Choice(id.to_owned())),
                    (name("layers"), Value::Int(i64::from(layers))),
                ]);
                cx.run_command(command_id("preview.compare"), values, None);
            }
        }
    });
    response.on_hover_text(help);
}
