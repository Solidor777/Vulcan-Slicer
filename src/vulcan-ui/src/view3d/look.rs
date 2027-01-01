// SPDX-License-Identifier: AGPL-3.0-only
//! How the models look: the choices of each workspace, the commands that make them, their menus
//! in the bar of the view and the colours by layer.

use std::sync::{Arc, Mutex};

use eframe::egui::containers::menu::MenuButton;
use eframe::egui::{self, Ui};
use vulcan_cmd::plate::print_settings;
use vulcan_cmd::slice::{SliceInfo, SliceState};
use vulcan_cmd::{Action, CommandDef, KeyChord, ParamValues, Registrar, RegistryError, Value};
use vulcan_graph::{KindId, ObjectId, scene};
use vulcan_render::{Colours, CutPlane, Detail, LayerColours, Light, Look};

use super::bars::{View3dText, hint};
use super::colours;
use super::section::{options, param, schema};
use super::{Shared, chosen, command_id, lock, name};
use crate::theme::{self, Role};
use crate::{PanelContext, TextKey};

/// A layer that leaves an object its own colour.
pub(super) const NONE: [u8; 4] = [0; 4];

/// What colours the models.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ColourChoice {
    /// Each its own colour.
    #[default]
    Own,
    /// The value chosen in the Peel panel, layer by layer of the last slice.
    Peel,
    /// Faces that look down.
    Overhang,
    /// The bottom and the transition layers.
    Zones,
    /// What the first layer cures.
    Contact,
}

/// What the view shows besides the models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Show {
    /// The issues the checks found.
    pub(super) issues: bool,
    /// The box round the chosen models, or all, with its sizes.
    pub(super) size_box: bool,
    /// Where the weight of the models falls.
    pub(super) balance: bool,
    /// What the cross-section cuts away, faintly.
    pub(super) cut_part: bool,
}

/// How one workspace shows the view.
#[derive(Clone, Copy, Debug)]
pub(super) struct Choices {
    pub(super) look: Look,
    pub(super) colours: ColourChoice,
    /// The sliced layers stand in place of the models.
    pub(super) layers: bool,
    pub(super) light: Light,
    pub(super) show: Show,
    /// The cross-section keeps the other side.
    pub(super) flip: bool,
    /// The cross-section keeps only a slice, `slab_mm` millimetres thick.
    pub(super) slab: bool,
    pub(super) slab_mm: f64,
}

impl Choices {
    /// The choices a workspace starts with.
    pub(super) fn new(issues: bool) -> Choices {
        Choices {
            look: Look::default(),
            colours: ColourChoice::default(),
            layers: false,
            light: Light::default(),
            show: Show {
                issues,
                size_box: false,
                balance: false,
                cut_part: false,
            },
            flip: false,
            slab: false,
            slab_mm: 1.0,
        }
    }

    /// The plane of the cross-section `plane` with its side and its thickness as chosen.
    pub(super) fn section_plane(&self, plane: CutPlane) -> CutPlane {
        CutPlane {
            normal: if self.flip {
                -plane.normal
            } else {
                plane.normal
            },
            slab_mm: self.slab.then_some(self.slab_mm),
            ghost: self.show.cut_part,
            ..plane
        }
    }
}

impl Shared {
    /// Where in `choices` those of the workspace that shows the view are. A workspace that is
    /// neither Preview nor Support shares Prepare's.
    fn workspace(&self) -> usize {
        if self.preview {
            2
        } else {
            usize::from(self.support)
        }
    }

    /// The choices of the workspace that shows the view.
    pub(super) fn choices(&self) -> &Choices {
        &self.choices[self.workspace()]
    }

    /// The choices of the workspace that shows the view, to change them.
    pub(super) fn choices_mut(&mut self) -> &mut Choices {
        let at = self.workspace();
        &mut self.choices[at]
    }

    /// How the models are drawn.
    pub(super) fn look(&self) -> Look {
        self.choices().look
    }

    /// What colours the models.
    pub(super) fn colours(&self) -> ColourChoice {
        self.choices().colours
    }

    /// Where the light comes from.
    pub(super) fn light(&self) -> Light {
        self.choices().light
    }

    /// What is shown besides the models.
    pub(super) fn show(&self) -> Show {
        self.choices().show
    }
}

/// One choice of a menu: its value, its choice id, its name and its hover text.
type MenuChoice<T> = (T, &'static str, View3dText, View3dText);

/// Every look.
const LOOKS: [MenuChoice<Look>; 3] = [
    (
        Look::Solid,
        "solid",
        View3dText::Solid,
        View3dText::SolidHelp,
    ),
    (Look::Xray, "xray", View3dText::Xray, View3dText::XrayHelp),
    (
        Look::Wire,
        "wire",
        View3dText::Wireframe,
        View3dText::WireframeHelp,
    ),
];

/// What is drawn: the models, or the layers sliced from them.
const BODIES: [MenuChoice<bool>; 2] = [
    (false, "models", View3dText::Models, View3dText::ModelsHelp),
    (
        true,
        "layers",
        View3dText::SlicedLayers,
        View3dText::SlicedLayersHelp,
    ),
];

/// Every colouring.
const COLOURS: [MenuChoice<ColourChoice>; 5] = [
    (
        ColourChoice::Own,
        "own",
        View3dText::OwnColour,
        View3dText::OwnColourHelp,
    ),
    (
        ColourChoice::Peel,
        "peel",
        View3dText::Peel,
        View3dText::PeelHelp,
    ),
    (
        ColourChoice::Overhang,
        "overhang",
        View3dText::Overhang,
        View3dText::OverhangHelp,
    ),
    (
        ColourChoice::Zones,
        "zones",
        View3dText::Zones,
        View3dText::ZonesHelp,
    ),
    (
        ColourChoice::Contact,
        "contact",
        View3dText::Contact,
        View3dText::ContactHelp,
    ),
];

/// Every light.
const LIGHTS: [MenuChoice<Light>; 3] = [
    (
        Light::Camera,
        "camera",
        View3dText::Headlight,
        View3dText::HeadlightHelp,
    ),
    (
        Light::Studio,
        "studio",
        View3dText::Studio,
        View3dText::StudioHelp,
    ),
    (Light::Flat, "flat", View3dText::Flat, View3dText::FlatHelp),
];

/// Everything that can show besides the models, with its choice id, name and hover text.
const SHOWN: [(&str, View3dText, View3dText); 4] = [
    ("issues", View3dText::Issues, View3dText::IssuesHelp),
    ("box", View3dText::SizeBox, View3dText::SizeBoxHelp),
    ("balance", View3dText::Balance, View3dText::BalanceHelp),
    ("cut_part", View3dText::CutPart, View3dText::CutPartHelp),
];

/// The value of `all` whose choice id the setting `id` of `params` holds.
fn picked<T: Copy>(all: &[MenuChoice<T>], params: &ParamValues, id: &str) -> Option<T> {
    let wanted = chosen(params, id);
    all.iter()
        .find(|(_, known, ..)| *known == wanted)
        .map(|&(value, ..)| value)
}

/// A command of one choice among `all`, which `apply` writes into the choices.
fn choice_command<T: Copy + Send + Sync + 'static>(
    shared: &Arc<Mutex<Shared>>,
    command: &str,
    label: View3dText,
    id: &str,
    all: &'static [MenuChoice<T>],
    apply: fn(&mut Choices, T),
) -> CommandDef {
    let shared = Arc::clone(shared);
    let held = id.to_owned();
    let ids: Vec<_> = all
        .iter()
        .map(|&(_, id, name, _)| (id, name.english()))
        .collect();
    let first = Value::Choice(all[0].1.to_owned());
    CommandDef::new(command_id(command), label.english(), move |_, params| {
        if let Some(value) = picked(all, params, &held) {
            apply(lock(&shared).choices_mut(), value);
        }
        Ok(())
    })
    .with_params(schema(vec![param(
        id,
        label.english(),
        options(&ids),
        first,
    )]))
}

/// `command` with the shortcut of each of the choices in `keys`.
fn with_keys(command: CommandDef, keys: &[(&str, &str)]) -> CommandDef {
    keys.iter().fold(command, |command, &(option, key)| {
        let chord = KeyChord::parse(key).expect("a built-in shortcut is valid");
        command.with_choice_shortcut(option, chord)
    })
}

/// Registers `view.look`, `view.body`, `view.xray`, `view.colours`, `view.light` and `view.show`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let look = choice_command(
        shared,
        "view.look",
        View3dText::Look,
        "look",
        &LOOKS,
        |choices, look| choices.look = look,
    );
    // X-ray has the key of `view.xray`.
    registrar.command(with_keys(
        look,
        &[("solid", "Shift+S"), ("wire", "Shift+W")],
    ))?;
    let body = choice_command(
        shared,
        "view.body",
        View3dText::Body,
        "body",
        &BODIES,
        |choices, layers| choices.layers = layers,
    );
    registrar.command(with_keys(
        body,
        &[("models", "Shift+M"), ("layers", "Shift+L")],
    ))?;
    let held = Arc::clone(shared);
    let id = command_id("view.xray");
    let xray = CommandDef::new(id, View3dText::Xray.english(), move |_, _| {
        let mut shared = lock(&held);
        let choices = shared.choices_mut();
        choices.look = if choices.look == Look::Xray {
            Look::Solid
        } else {
            Look::Xray
        };
        Ok(())
    });
    let chord = KeyChord::parse("Shift+X").expect("a built-in shortcut is valid");
    registrar.command(xray.with_shortcut(chord))?;
    let colours = choice_command(
        shared,
        "view.colours",
        View3dText::Colours,
        "colours",
        &COLOURS,
        |choices, colours| choices.colours = colours,
    );
    registrar.command(with_keys(
        colours,
        &[
            ("own", "Shift+O"),
            ("peel", "Shift+P"),
            ("overhang", "Shift+H"),
            ("zones", "Shift+Z"),
            ("contact", "Shift+C"),
        ],
    ))?;
    registrar.command(choice_command(
        shared,
        "view.light",
        View3dText::Light,
        "light",
        &LIGHTS,
        |choices, light| choices.light = light,
    ))?;
    let held = Arc::clone(shared);
    let id = command_id("view.show");
    let show = CommandDef::new(id, View3dText::Show.english(), move |_, params| {
        let on = params.get(&name("on")) == Some(&Value::Bool(true));
        let mut shared = lock(&held);
        let show = &mut shared.choices_mut().show;
        match chosen(params, "what") {
            "issues" => show.issues = on,
            "box" => show.size_box = on,
            "balance" => show.balance = on,
            "cut_part" => show.cut_part = on,
            _ => {}
        }
        Ok(())
    });
    let what = options(&SHOWN.map(|(id, name, _)| (id, name.english())));
    registrar.command(show.with_params(schema(vec![
        param(
            "what",
            View3dText::Show.english(),
            what,
            Value::Choice("issues".to_owned()),
        ),
        param("on", "On", vulcan_graph::ParamType::Bool, Value::Bool(true)),
    ])))
}

/// The colour of each layer for peel, zones and plate contact; `None` for other colourings, for
/// peel without a slice, and for zones and contact until `plate` has a printer and a resin.
pub(super) fn layer_colours(
    shared: &Shared,
    ctx: &egui::Context,
    cx: &PanelContext<'_>,
    plate: ObjectId,
) -> Option<Arc<LayerColours>> {
    let choice = shared.colours();
    if choice == ColourChoice::Peel {
        let peel = colours::peel(cx)?;
        let table = colours::peel_colours(ctx, &peel);
        return Some(Arc::new(table));
    }
    if !matches!(choice, ColourChoice::Zones | ColourChoice::Contact) {
        return None;
    }
    let print = print_settings(cx.session().editor().document(), plate);
    let (layer_mm, colours, detail) = {
        let print = print?;
        let bottom = theme::colour(ctx, Role::Bottom).to_array();
        let mut colours = vec![bottom; print.bottom_layers as usize];
        let transition = colours.len() + print.transition_layers as usize;
        colours.resize(transition, theme::colour(ctx, Role::Transition).to_array());
        colours.push(NONE);
        let detail = if choice == ColourChoice::Contact {
            colours::undersides(ctx)
        } else {
            Detail::None
        };
        (print.layer_mm, colours, detail)
    };
    Some(Arc::new(LayerColours {
        layer_mm,
        colours,
        detail,
    }))
}

/// What colours the models of the picture.
pub(super) fn colours(shared: &Shared, ctx: &egui::Context, cx: &PanelContext<'_>) -> Colours {
    if shared.colours() == ColourChoice::Overhang {
        return Colours::Overhang;
    }
    let kind = KindId::parse(scene::PLATE).expect("a built-in kind id is valid");
    let document = cx.session().editor().document();
    let plate = document.objects_of_kind(&kind).next();
    plate
        .and_then(|plate| layer_colours(shared, ctx, cx, plate.id()))
        .map_or(Colours::Own, Colours::Layers)
}

/// Why the view cannot take the choice `option` of the command `command` now; `None` while it can.
pub(super) fn refusal(
    shared: &Shared,
    slice: &SliceInfo,
    command: &str,
    option: &str,
) -> Option<View3dText> {
    // Why the sliced layers cannot show now.
    let layers = if shared.support && !shared.preview {
        Some(View3dText::LayersNotInSupport)
    } else if slice.figures.is_empty() {
        Some(View3dText::SliceFirst)
    } else {
        (slice.state != SliceState::Ready).then_some(View3dText::SliceAgain)
    };
    let layered = shared.choices().layers && layers.is_none();
    match (command, option) {
        ("view.body", "layers") => layers,
        ("view.look", "wire") => layered.then_some(View3dText::LayersNoWire),
        ("view.colours", "peel") => slice.figures.is_empty().then_some(View3dText::SliceFirst),
        ("view.colours", "overhang") => layered.then_some(View3dText::LayersNoOverhang),
        _ => None,
    }
}

/// The menus "Look", "Colours" and "Show". A button is lit while its choice is not the first.
/// `cuts` says that a cross-section cuts the picture.
pub(super) fn bar(ui: &mut Ui, cx: &mut PanelContext<'_>, shared: &Mutex<Shared>, cuts: bool) {
    // The menus draw from a copy, so no lock is held while they run commands.
    let held = *lock(shared).choices();
    let shown = lock(shared).show();
    let slice = cx.slice();
    let refused = |command: &str, option: &str| refusal(&lock(shared), &slice, command, option);
    let lit = held.look != Look::default() || held.layers;
    let texts = (View3dText::Look, View3dText::LookHelp);
    menu(ui, cx, texts, lit, |ui, cx| {
        for (look, id, text, help) in LOOKS {
            let on = held.look == look;
            if let Some(why) = refused("view.look", id) {
                greyed(ui, cx, on, text, why);
            } else {
                entry(ui, cx, on, (text, help), "view.look", ("look", id));
            }
        }
        ui.separator();
        for (layers, id, text, help) in BODIES {
            let on = held.layers == layers;
            match refused("view.body", id) {
                Some(why) => greyed(ui, cx, on, text, why),
                None => entry(ui, cx, on, (text, help), "view.body", ("body", id)),
            }
        }
    });
    let lit = held.colours != ColourChoice::default();
    let texts = (View3dText::Colours, View3dText::ColoursHelp);
    menu(ui, cx, texts, lit, |ui, cx| {
        for (colours, id, text, help) in COLOURS {
            let on = held.colours == colours;
            if let Some(why) = refused("view.colours", id) {
                greyed(ui, cx, on, text, why);
            } else {
                entry(ui, cx, on, (text, help), "view.colours", ("colours", id));
            }
        }
    });
    let lit = held.light != Light::default();
    let texts = (View3dText::Show, View3dText::ShowHelp);
    menu(ui, cx, texts, lit, |ui, cx| {
        let held_on = [shown.issues, shown.size_box, shown.balance, shown.cut_part];
        for ((id, text, help), mut on) in SHOWN.into_iter().zip(held_on) {
            let label = cx.strings().text(text);
            let help = cx.strings().text(help);
            let enabled = id != "cut_part" || cuts;
            let response = ui
                .add_enabled(enabled, egui::Checkbox::new(&mut on, label))
                .on_hover_text(help)
                .on_disabled_hover_text(cx.strings().text(View3dText::CutPartNeedsCut));
            if response.changed() {
                let values = ParamValues::from([
                    (name("what"), Value::Choice(id.to_owned())),
                    (name("on"), Value::Bool(on)),
                ]);
                cx.run_command(command_id("view.show"), values, None);
            }
        }
        ui.separator();
        ui.label(cx.strings().text(View3dText::Light))
            .on_hover_text(cx.strings().text(View3dText::LightHelp));
        for (light, id, text, help) in LIGHTS {
            let on = held.light == light;
            entry(ui, cx, on, (text, help), "view.light", ("light", id));
        }
    });
}

/// A button that opens a menu of `contents`.
fn menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    (text, help): (View3dText, View3dText),
    lit: bool,
    contents: impl FnOnce(&mut Ui, &mut PanelContext<'_>),
) {
    let button = egui::Button::new(cx.strings().text(text)).selected(lit);
    let help = cx.strings().text(help);
    let (response, _) = MenuButton::from_button(button).ui(ui, |ui| contents(ui, cx));
    response.on_hover_text(help);
}

/// A choice that cannot be made now, which says `why` on hover.
fn greyed(ui: &mut Ui, cx: &PanelContext<'_>, on: bool, text: View3dText, why: View3dText) {
    let button = egui::Button::selectable(on, cx.strings().text(text));
    ui.add_enabled(false, button)
        .on_disabled_hover_text(cx.strings().text(why));
}

/// One choice of a menu, which runs `command` with `setting`.
fn entry(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    on: bool,
    (text, help): (View3dText, View3dText),
    command: &str,
    (param, id): (&str, &str),
) {
    let action = Action::Choice {
        command: command_id(command),
        option: id.to_owned(),
    };
    let help = hint(cx, &action, cx.strings().text(help));
    let response = ui
        .selectable_label(on, cx.strings().text(text))
        .on_hover_text(help);
    if response.clicked() {
        let values = ParamValues::from([(name(param), Value::Choice(id.to_owned()))]);
        cx.run_command(command_id(command), values, None);
    }
}
