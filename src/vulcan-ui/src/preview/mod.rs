// SPDX-License-Identifier: AGPL-3.0-only
//! The panels of the Preview workspace: the layer picture, the Slice settings, the summary and
//! the Peel graph.

mod all_layers;
mod layer;
mod peel;
mod summary;
mod table;

use std::sync::Arc;

pub(crate) use layer::measure_tag;
pub(crate) use peel::{
    Level, SHARES, level_starts, levels, peel_limit, told, value_help, value_name, values,
};
pub(crate) use summary::grouped;

use vulcan_cmd::engine::Engine;
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{
    CommandDef, DockSide, Mod, PanelDef, PanelId, PeelValue, Registrar, RegistryError, SummaryPage,
};
use vulcan_graph::{
    ChoiceOption, ObjectId, ParamDef, ParamSchema, ParamType, Value, built_in_name,
};

use crate::panel_context::scrolled_rows;
use crate::properties::{mark_in_view, object_fields, slice_step};
use crate::shell_mod::command_id;
use crate::theme;
use crate::{PanelContext, PanelView, UiMod, UiRegistrar, UiRegistryError};

/// The settings of the plate's Slice step.
struct SettingsPanel;

impl PanelView for SettingsPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        mark_in_view(ui.ctx());
        let document = cx.session().editor().document();
        let slice: Vec<ObjectId> = slice_step(document)
            .map(|(_, step)| step)
            .into_iter()
            .collect();
        theme::panel(ui, |ui| {
            scrolled_rows(ui, |ui| object_fields(ui, cx, &slice));
        });
    }
}

/// What the picture asked for last depends on.
#[derive(Debug, PartialEq)]
struct Asked {
    layer: u32,
    revision: u64,
    state: SliceState,
    layers: u32,
}

/// Asks the engine for the picture of the layer on screen whenever it may have changed.
#[derive(Debug, Default)]
pub(crate) struct Follow(Option<Asked>);

impl Follow {
    /// Asks for the picture when the layer or what it is cut from differs from what was asked
    /// for last, or there is no picture yet. True when a picture came that was not there.
    pub(crate) fn look(&mut self, engine: &mut Engine) -> bool {
        let session = engine.session();
        let document = session.editor().document();
        let Some((plate, _)) = slice_step(document) else {
            return false;
        };
        let info = engine.slice(plate);
        let asked = Asked {
            layer: session.view_state().layer,
            revision: document.revision(),
            state: info.state,
            layers: info.layers,
        };
        let had = engine.seen_layer(plate);
        if had.is_some() && self.0.as_ref() == Some(&asked) {
            return false;
        }
        engine.look_at(plate, asked.layer);
        self.0 = Some(asked);
        // A picture that was kept is there at once, without a task to wake the window.
        let has = engine.seen_layer(plate);
        has.is_some_and(|has| !had.is_some_and(|had| Arc::ptr_eq(&had, &has)))
    }
}

/// A panel of this module: id, English name, the side it docks to and its view.
type Panel = (
    &'static str,
    &'static str,
    DockSide,
    fn() -> Box<dyn PanelView>,
);

/// `seconds` of light as a print file holds them: up to two decimals, at least one.
fn lit_seconds(seconds: f64) -> String {
    let text = format!("{seconds:.2}");
    text.strip_suffix('0').unwrap_or(&text).to_owned()
}

/// The least of 1, 2 or 5 times a power of ten that is at least `least`.
fn round_step(least: f64) -> f64 {
    let ten = 10.0_f64.powf(least.log10().floor());
    let times = [1.0, 2.0, 5.0]
        .into_iter()
        .find(|times| times * ten >= least);
    times.unwrap_or(10.0) * ten
}

const PANELS: [Panel; 4] = [
    ("preview.layer", "Layer", DockSide::Left, || {
        Box::<layer::LayerPanel>::default()
    }),
    (
        "preview.settings",
        "Slice settings",
        DockSide::Right,
        || Box::new(SettingsPanel),
    ),
    ("preview.summary", "Summary", DockSide::Right, || {
        Box::<summary::SummaryPanel>::default()
    }),
    ("preview.peel", "Peel", DockSide::Bottom, || {
        Box::<peel::PeelPanel>::default()
    }),
];

/// Registers `preview.peel_shows`, which chooses what the Peel graph draws.
fn register_peel_shows(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let options = PeelValue::ALL.map(|value| {
        let label = match value {
            PeelValue::Pull => "Peel",
            PeelValue::Area => "Area",
            PeelValue::Growth => "Area change",
            PeelValue::Shift => "Centre shift",
            PeelValue::Risk => "Risk",
        };
        ChoiceOption {
            id: value.choice_id().to_owned(),
            label: label.to_owned(),
        }
    });
    let value = ParamDef {
        name: built_in_name("value"),
        label: "Show".to_owned(),
        help: "What the graph draws.".to_owned(),
        ty: ParamType::Choice {
            options: options.to_vec(),
        },
        default: None,
    };
    let params = ParamSchema::new(vec![value])
        .expect("the settings are valid")
        .grouped_as_options();
    let id = command_id("preview.peel_shows");
    let command = CommandDef::new(id, "Peel graph", |context, params| {
        let chosen = match params.get(&built_in_name("value")) {
            Some(Value::Choice(id)) => PeelValue::ALL
                .into_iter()
                .find(|value| value.choice_id() == id),
            _ => None,
        };
        if let Some(value) = chosen {
            context.session().choose_peel_value(value);
        }
        Ok(())
    });
    registrar.command(command.with_params(params).internal())
}

/// Registers `preview.summary_shows`, which chooses what the Summary panel shows.
fn register_summary_shows(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let options = SummaryPage::ALL.map(|page| {
        let label = match page {
            SummaryPage::Summary => "Summary",
            SummaryPage::Table => "Table",
            SummaryPage::AllLayers => "All layers",
        };
        ChoiceOption {
            id: page.choice_id().to_owned(),
            label: label.to_owned(),
        }
    });
    let page = ParamDef {
        name: built_in_name("page"),
        label: "Show".to_owned(),
        help: "What the panel shows.".to_owned(),
        ty: ParamType::Choice {
            options: options.to_vec(),
        },
        default: None,
    };
    let params = ParamSchema::new(vec![page])
        .expect("the settings are valid")
        .grouped_as_options();
    let id = command_id("preview.summary_shows");
    let command = CommandDef::new(id, "Summary view", |context, params| {
        let chosen = match params.get(&built_in_name("page")) {
            Some(Value::Choice(id)) => SummaryPage::ALL
                .into_iter()
                .find(|page| page.choice_id() == id),
            _ => None,
        };
        if let Some(page) = chosen {
            context.session().choose_summary_page(page);
        }
        Ok(())
    });
    registrar.command(command.with_params(params).internal())
}

fn panel_id(id: &str) -> PanelId {
    PanelId::parse(id).expect("a built-in panel id is valid")
}

/// The panels of the Preview workspace. It is both the engine mod that registers them and the
/// interface mod that draws them.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PreviewUiMod;

impl Mod for PreviewUiMod {
    fn namespace(&self) -> &str {
        "preview"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        layer::register(registrar)?;
        for (id, label, default_dock, _) in PANELS {
            registrar.panel(PanelDef {
                id: panel_id(id),
                label: label.to_owned(),
                default_dock,
            })?;
        }
        register_peel_shows(registrar)?;
        register_summary_shows(registrar)
    }
}

impl UiMod for PreviewUiMod {
    fn namespace(&self) -> &str {
        "preview"
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        for (id, _, _, view) in PANELS {
            registrar.panel_view(&panel_id(id), Arc::new(view))?;
        }
        Ok(())
    }
}
