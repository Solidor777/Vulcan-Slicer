// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;

use vulcan_graph::{
    ItemKind, KindId, KindSchema, Message, ParamName, ParamSchema, ParamType, ParamValues, Unit,
    Value,
};
use vulcan_task::PoolConfig;

use super::super::{name, register_kind};
use crate::command::setting;
use crate::engine::{Engine, EngineConfig};
use crate::fixtures::{cmd, pick_printer};
use crate::{CommandDef, Mod, Registrar, RegistryError};

/// A step with a list of items of two kinds, and a command that adds one to the project.
struct ListMod;

impl Mod for ListMod {
    fn namespace(&self) -> &str {
        "fixture"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let kind = |id: &str, label: &str| {
            let ty = ParamType::Number {
                unit: Unit::Millimetre,
                min: 0.0,
                max: 10.0,
            };
            let spacing = setting("spacing", "Spacing", ty, Some(Value::mm(4.0)), "Apart.");
            ItemKind {
                id: ParamName::new(id).unwrap(),
                label: label.to_owned(),
                params: ParamSchema::new(vec![spacing]).unwrap(),
            }
        };
        let items = ParamType::Items {
            kinds: vec![kind("islands", "Islands"), kind("overhangs", "Overhangs")],
            max_len: 10,
        };
        let on = setting("on", "On", ParamType::Bool, Some(Value::Bool(true)), "On.");
        let list = setting(
            "list",
            "List",
            items,
            Some(Value::Items(Vec::new())),
            "List.",
        );
        register_kind(
            registrar,
            &KindSchema {
                id: KindId::parse("fixture.list").unwrap(),
                label: "List".to_owned(),
                params: ParamSchema::new(vec![on, list]).unwrap(),
            },
        )?;
        registrar.command(CommandDef::new(
            cmd("fixture.add"),
            "Add list",
            |context, _| {
                let kind = KindId::parse("fixture.list").unwrap();
                context.edit(|tx| Ok(tx.insert(&kind, ParamValues::new())?))?;
                Ok(())
            },
        ))
    }
}

#[test]
fn items_are_changed_by_number_and_undone() {
    let folder = std::env::temp_dir().join(format!("vulcan-items-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    pick_printer(&folder.join("data"));
    let mut engine = Engine::new(EngineConfig {
        data: folder.join("data"),
        pool: PoolConfig {
            workers: 2,
            screen_workers: 0,
        },
        memory_limit_bytes: None,
        mods: vec![Box::new(ListMod)],
        steps: Vec::new(),
        pictures: None,
    })
    .unwrap();
    engine
        .run(&cmd("fixture.add"), &ParamValues::new(), None)
        .unwrap();
    let kind = KindId::parse("fixture.list").unwrap();
    let document = engine.session().editor().document();
    let step = document.objects_of_kind(&kind).next().unwrap().id();
    let list = |engine: &Engine| {
        let document = engine.session().editor().document();
        let held = document.object(step).unwrap().value(&name("list"));
        let Some(Value::Items(items)) = held else {
            panic!("the step holds a list of items");
        };
        items.clone()
    };
    let run = |engine: &mut Engine, id: &str, own: &[(&str, Value)]| {
        let mut params = ParamValues::from([
            (name("step"), Value::Ref(Some(step))),
            (name("setting"), Value::Text("list".to_owned())),
        ]);
        params.extend(own.iter().map(|(id, value)| (name(id), value.clone())));
        engine.run(&cmd(id), &params, None).unwrap();
    };
    let first = list(&engine);

    for kind in ["islands", "islands", "overhangs"] {
        let kind = ("kind", Value::Text(kind.to_owned()));
        let values = ("values", Value::Text("{}".to_owned()));
        run(&mut engine, "step.add_item", &[kind, values]);
    }
    let third = ("item", Value::Int(3));
    run(
        &mut engine,
        "step.move_item",
        &[third.clone(), ("to", Value::Int(0))],
    );
    let history = engine.session().editor().history();
    let moved = Message::parse("step.item_moved")
        .unwrap()
        .with_arg(name("kind"), Value::Text("Overhangs".to_owned()));
    assert_eq!(history.entries().last().unwrap().label(), &moved);
    let spacing = ("name", Value::Text("spacing".to_owned()));
    run(
        &mut engine,
        "step.set_item",
        &[third, spacing, ("value", Value::mm(2.0))],
    );
    run(
        &mut engine,
        "step.switch_item",
        &[("item", Value::Int(1)), ("on", Value::Bool(false))],
    );

    let changed: Vec<_> = list(&engine)
        .iter()
        .map(|item| (item.number, item.on, item.values[&name("spacing")].clone()))
        .collect();
    assert_eq!(
        changed,
        [
            (3, true, Value::mm(2.0)),
            (1, false, Value::mm(4.0)),
            (2, true, Value::mm(4.0)),
        ]
    );

    for _ in 0..6 {
        engine
            .run(&cmd("edit.undo"), &ParamValues::new(), None)
            .unwrap();
    }
    assert_eq!(list(&engine), first);

    drop(engine);
    // The workers finish their queued work after the engine is gone, so a file may still be open.
    if let Err(error) = vulcan_io::recycle(&folder) {
        eprintln!("{} stays: {error}", folder.display());
    }
}
