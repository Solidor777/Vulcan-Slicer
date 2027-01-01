// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the colours of the picture of the 3D view.

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::Color32;
use vulcan_cmd::Value;
use vulcan_graph::eval::MeshSource;
use vulcan_graph::scene::steps_of;
use vulcan_render::{Detail, ItemKind, LayerColours};

use super::Worn;
use crate::ThemeChoice;
use crate::fixtures::{PanelBench, scratch_dir};
use crate::theme::{Base, Role, Theme, Themes, apply_theme, stock};
use crate::view3d::tests::{graphics, view_with_commands};
use crate::view3d::{View3dUiMod, lock};

/// The colours of the picture the view draws once its models are built.
fn worn(bench: &mut PanelBench, ui_mod: &View3dUiMod) -> Worn {
    bench.wait_for_steps();
    crate::view3d::tests::settle(bench);
    lock(&ui_mod.shared)
        .worn
        .clone()
        .expect("a picture was drawn")
}

#[test]
fn the_view_wears_the_theme() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let folder = scratch_dir();
    let mut themes = Themes::load(&folder, Base::Dark);
    apply_theme(&bench.harness.ctx, &ThemeChoice::Light, &themes);
    let scene = worn(&mut bench, &ui_mod);
    assert_eq!(scene.palette.background, [222, 226, 232]);

    let theme = Theme {
        name: "Own".to_owned(),
        base: Base::Light,
        own: BTreeMap::from([(Role::Background, Color32::from_rgb(9, 9, 9))]),
    };
    themes.save(&theme).expect("the theme is written");
    let chosen = ThemeChoice::Own(theme.name);
    apply_theme(&bench.harness.ctx, &chosen, &themes);
    let scene = worn(&mut bench, &ui_mod);
    assert_eq!(scene.palette.background, [9, 9, 9]);
}

#[test]
fn the_colours_by_layer_follow_the_theme_and_the_choice() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    bench.import();
    bench.pick_resin();
    let themes = Themes::load(&scratch_dir(), Base::Dark);
    let colours_of = |choice: &str, bench: &mut PanelBench| {
        bench.run(
            "view.colours",
            &[("colours", Value::Choice(choice.to_owned()))],
        );
        worn(bench, &ui_mod).layers.expect("colours by layer")
    };
    let [dark, light] =
        [Base::Dark, Base::Light].map(|base| stock(base, Role::Contact).to_array()[..3].to_vec());
    let on_plate = |table: &LayerColours| match &table.detail {
        Detail::Undersides(under) => under.on_plate.to_vec(),
        other => panic!("no undersides: {other:?}"),
    };

    apply_theme(&bench.harness.ctx, &ThemeChoice::Dark, &themes);
    assert_eq!(on_plate(&colours_of("contact", &mut bench)), dark);
    apply_theme(&bench.harness.ctx, &ThemeChoice::Light, &themes);
    assert_eq!(on_plate(&colours_of("contact", &mut bench)), light);
    // Both have the same colour for every layer.
    let zones = colours_of("zones", &mut bench);
    assert!(matches!(zones.detail, Detail::None), "{:?}", zones.detail);
    assert_eq!(on_plate(&colours_of("contact", &mut bench)), light);
}

#[test]
fn a_given_colour_is_kept_in_every_theme() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let given = bench.import();
    let plain = bench.import();
    bench.run("select.set", &[("objects", Value::RefList(Vec::new()))]);
    let settings = [
        ("objects", Value::RefList(vec![given])),
        ("colour", Value::Text("#336699".to_owned())),
    ];
    bench.run("object.set_colour", &settings);
    let themes = Themes::load(&scratch_dir(), Base::Dark);
    let colour_of = |worn: &Worn, id| {
        let held = worn.models.iter().find(|(model, _)| *model == id);
        held.expect("the model is drawn").1
    };
    let mut plain_colours = Vec::new();
    for choice in [ThemeChoice::Dark, ThemeChoice::Light] {
        apply_theme(&bench.harness.ctx, &choice, &themes);
        let worn = worn(&mut bench, &ui_mod);
        assert_eq!(colour_of(&worn, given), [0.2, 0.4, 0.6], "{choice:?}");
        plain_colours.push(colour_of(&worn, plain));
    }
    assert_ne!(plain_colours[0], plain_colours[1], "a plain model follows");
}

#[test]
fn a_templated_step_is_drawn_faintly() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let model = bench.import_boxes(&[[[0.0; 3], [20.0; 3]]]);
    let document = bench.engine().session().editor().document();
    let chain = steps_of(document, model);
    let (import, last) = (chain[0], chain[chain.len() - 1]);
    for step in [import, last] {
        let settings = [("step", Value::Ref(Some(step))), ("on", Value::Bool(true))];
        bench.run("step.template", &settings);
    }
    let scene = worn(&mut bench, &ui_mod);
    let parts = bench.engine().evaluator().parts(model, Some(import));
    let parts = parts.expect("the template is held");
    let MeshSource::Held(mesh) = &parts[0].mesh else {
        panic!("a held mesh");
    };
    // The last step is the shown one, so it is drawn once, as the model.
    let [(of, kind, drawn)] = &scene.templates[..] else {
        panic!("one template: {:?}", scene.templates.len());
    };
    assert_eq!((*of, *kind), (model, ItemKind::Faint));
    assert!(Arc::ptr_eq(drawn, mesh));
    assert_eq!(scene.models.len(), 1);
    assert!(lock(&ui_mod.shared).faint.is_empty(), "the model is solid");
}
