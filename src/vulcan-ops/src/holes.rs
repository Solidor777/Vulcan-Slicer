// SPDX-License-Identifier: AGPL-3.0-only
//! The step that drills drain holes into a hollow model, and gives the plugs that close them.

use std::borrow::Cow;
use std::sync::Arc;

use glam::DVec3;
use vulcan_geom::anchor::{Found, Surface, find, state};
use vulcan_geom::surface::{SurfaceCache, SurfaceTree};
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::HOLES;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlaceFound, PlacementUse, ShapeStep, StepCall, StepError,
    StepOutput, StepType, Work,
};
use vulcan_graph::{
    Bodies, BodyRole, Item, ItemKind, KindSchema, Message, ParamDef, ParamSchema, ParamType,
    ParamValues, Unit, Value,
};
use vulcan_shape::ShapeError;
use vulcan_shape::holes::{Drill, Drilled, Hole, drill, drill_all};
use vulcan_shape::solid::Solid;
use vulcan_task::TaskContext;

use crate::made;

#[cfg(test)]
mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 3] = [
    (MEETS_NONE, "Hole {hole} meets no cavity."),
    (NO_PLUG, "No plug could be made for hole {hole}."),
    (NOT_CLOSED, "This model is not closed. Add a Repair step."),
];

const MEETS_NONE: &str = "ops.hole_meets_no_cavity";
const NO_PLUG: &str = "ops.no_plug";
const NOT_CLOSED: &str = "ops.holes_not_closed";

/// The most holes of one step.
const MOST: usize = 100_000;

/// The width of a new hole, mm.
const WIDTH_MM: f64 = 3.0;

/// The sides of a new hole that is not round.
const SIDES: i64 = 6;

/// The Drain holes step.
pub(crate) struct Holes {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Holes {
    pub(crate) fn new() -> Holes {
        Holes {
            schema: made::kind(
                HOLES,
                "Drain holes",
                vec![made::mark_def(), holes_setting()],
            ),
            inputs: [made::input("input", "Input", InputFrom::Step)],
        }
    }
}

/// The setting `holes`.
fn holes_setting() -> ParamDef {
    let spot = ParamDef {
        name: name("spot"),
        label: "Place".to_owned(),
        ty: ParamType::Spot,
        default: None,
        help: "The middle of the hole, on the surface of the model.".to_owned(),
    };
    let width = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.5,
        max: 20.0,
    };
    let sides = ParamType::Int { min: 3, max: 12 };
    let params = vec![
        spot,
        made::def(
            "width",
            "Width",
            width,
            Value::mm(WIDTH_MM),
            "Wider holes let resin run out faster.",
        ),
        made::def(
            "round",
            "Round",
            ParamType::Bool,
            Value::Bool(true),
            "Off makes a hole with flat sides.",
        ),
        made::def(
            "sides",
            "Sides",
            sides,
            Value::Int(SIDES),
            "The sides of a hole that is not round.",
        ),
        made::def(
            "plug",
            "Plug",
            ParamType::Bool,
            Value::Bool(false),
            "Also makes a plug that closes the hole.",
        ),
    ];
    let kind = ItemKind {
        id: name("hole"),
        label: "Hole".to_owned(),
        params: ParamSchema::new(params).expect("the settings of a hole are valid"),
    };
    made::def(
        "holes",
        "Holes",
        ParamType::Items {
            kinds: vec![kind],
            max_len: MOST,
        },
        Value::Items(Vec::new()),
        "Holes that let resin run out of the hollow model (drain holes).",
    )
}

impl StepType for Holes {
    fn schema(&self) -> &KindSchema {
        &self.schema
    }

    fn version(&self) -> u32 {
        1
    }

    fn inputs(&self) -> &[InputDef] {
        &self.inputs
    }

    fn makes(&self) -> Carries {
        Carries::Bodies
    }

    fn work(&self) -> Work<'_> {
        Work::Shape(self)
    }
}

impl ShapeStep for Holes {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Size
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        let items: Vec<&Item> = match call.settings.get(&name("holes")) {
            Some(Value::Items(items)) => items.iter().filter(|item| item.on).collect(),
            _ => Vec::new(),
        };
        // A step without a hole leaves the model as it is, closed or not.
        let (holed, used) = if items.is_empty() {
            (Holed::default(), Cow::Borrowed(&**input))
        } else {
            made::or_repaired(input, call.context, |input| drilled(input, &items, &call))
                .map_err(|error| made::failed(error, NOT_CLOSED))?
        };
        call.context.set_progress(0.9);
        let Holed {
            places,
            drills,
            unmet,
            drilled,
        } = holed;

        let about = |key: &str, item: u32| -> Message {
            made::message(key).with_arg(name("hole"), Value::Int(i64::from(item)))
        };
        let mut warnings: Vec<Message> =
            unmet.iter().map(|&item| about(MEETS_NONE, item)).collect();
        let count = drills.len();
        let mut plugged = 0;
        let bodies = match drilled {
            None => Bodies {
                spare: Vec::new(),
                ..Bodies::clone(input)
            },
            Some(Drilled { pieces, plugs }) => {
                if matches!(used, Cow::Owned(_)) {
                    warnings.push(made::message(made::REPAIRED_COPY));
                }
                // A plug's sides are faces of its drill, the tool that its pieces name 1.
                for (index, (item, (hole, _))) in (0..).zip(&drills) {
                    let made = plugs.iter().any(|plug| {
                        let mut from = plug.from.iter().flatten();
                        from.any(|from| from.solid == 1 && from.body == index)
                    });
                    if hole.plug && !made {
                        warnings.push(about(NO_PLUG, *item));
                    }
                }
                plugged = plugs.len();
                let mark = made::mark(call.settings);
                let made_of = |pieces| made::bodies(pieces, &[&used], mark, input.frame);
                let mut bodies = made_of(pieces);
                bodies.extend(made::passed_on(input));
                Bodies {
                    bodies,
                    spare: made_of(plugs),
                    supports: input.supports.clone(),
                    frame: input.frame,
                }
            }
        };
        let numbered = |count: usize, what: &str| {
            let plural = if count == 1 { "" } else { "s" };
            format!("{count} {what}{plural}")
        };
        let mut facts = numbered(count, "hole");
        if plugged > 0 {
            facts = format!("{facts}, {}", numbered(plugged, "plug"));
        }
        call.context.set_progress(1.0);
        Ok(StepOutput {
            bodies,
            facts,
            warnings,
            places,
        })
    }
}

/// What became of the holes on one model.
#[derive(Default)]
struct Holed {
    places: Vec<PlaceFound>,
    /// Each hole that is made, with the number of its item.
    drills: Vec<(u32, (Hole, Drill))>,
    /// The numbers of the items whose hole meets no cavity.
    unmet: Vec<u32>,
    /// The model with the holes, when at least one is made.
    drilled: Option<Drilled>,
}

/// What the drain holes of a model are drilled into: its parts, on which the places of the holes
/// are found, and all its walls.
pub struct HoleWalls {
    parts: Vec<(Arc<Mesh>, Arc<SurfaceTree>)>,
    /// The outer and inner walls as one mesh: a hole goes into the hollow space it meets first.
    walls: (Mesh, SurfaceTree),
}

impl HoleWalls {
    /// The walls of `input` as the Drain holes step takes them: those of a repaired copy where
    /// `input` is not closed. Fails with [`ShapeError::NotClosed`] where the copy is not closed
    /// either.
    pub fn of(
        input: &Bodies,
        surfaces: &SurfaceCache,
        task: &TaskContext,
    ) -> Result<HoleWalls, ShapeError> {
        let attempt = |input: &Bodies| HoleWalls::as_given(input, surfaces, task);
        Ok(made::or_repaired(input, task, attempt)?.0)
    }

    fn as_given(
        input: &Bodies,
        surfaces: &SurfaceCache,
        task: &TaskContext,
    ) -> Result<HoleWalls, ShapeError> {
        let walls: Vec<&Mesh> = made::shape_bodies(input)
            .filter(|body| body.role != BodyRole::Infill)
            .map(|body| &*body.mesh)
            .collect();
        // A model that is not closed is refused here.
        let (mesh, _) = Solid::of(0, &walls, task)?.mesh();
        let tree = SurfaceTree::new(&mesh, task)?;
        let parts = made::shape_bodies(input)
            .filter(|body| body.role == BodyRole::Part)
            .map(|body| Ok((Arc::clone(&body.mesh), surfaces.of(&body.mesh, task)?)))
            .collect::<Result<Vec<_>, ShapeError>>()?;
        Ok(HoleWalls {
            parts,
            walls: (mesh, tree),
        })
    }

    /// Where the place of `hole` is found on the parts, and the hole moved there with its drill,
    /// when there is a hollow space behind it. `size` is the plate millimetres per unit of each
    /// imported axis.
    pub fn drill(&self, hole: Hole, size: DVec3) -> (Option<Found>, Option<(Hole, Drill)>) {
        let surfaces: Vec<Surface<'_>> = self
            .parts
            .iter()
            .map(|(mesh, tree)| Surface { mesh, tree })
            .collect();
        let found = find(&surfaces, &hole.spot, size);
        let drilled = found.as_ref().and_then(|found| {
            let hole = Hole {
                spot: found.spot,
                ..hole
            };
            let (mesh, tree) = &self.walls;
            let walls = Surface { mesh, tree };
            let drill = drill(&hole, &surfaces[found.body], &walls, size)?;
            Some((hole, drill))
        });
        (found, drilled)
    }
}

/// Finds the place of each of `items` on the parts of `input` and drills the holes.
fn drilled(input: &Bodies, items: &[&Item], call: &StepCall<'_>) -> Result<Holed, ShapeError> {
    let walls = HoleWalls::as_given(input, call.surfaces, call.context)?;

    let mut holed = Holed::default();
    for item in items {
        let values = &item.values;
        let Some(&Value::Spot { at, facing, origin }) = values.get(&name("spot")) else {
            unreachable!("a hole holds its place");
        };
        let sides = match values.get(&name("sides")) {
            Some(&Value::Int(sides)) => sides as u32,
            _ => SIDES as u32,
        };
        let asked = Hole {
            spot: Spot { at, facing, origin },
            width_mm: made::number(values, "width", WIDTH_MM),
            sides: (values.get(&name("round")) == Some(&Value::Bool(false))).then_some(sides),
            plug: values.get(&name("plug")) == Some(&Value::Bool(true)),
        };
        let (found, drill) = walls.drill(asked, call.size);
        holed.places.push(PlaceFound {
            item: item.number,
            state: state(found.as_ref()),
            to: found.map(|found| found.spot),
        });
        match drill {
            Some(drill) => holed.drills.push((item.number, drill)),
            None if found.is_some() => holed.unmet.push(item.number),
            None => {}
        }
    }
    if !holed.drills.is_empty() {
        let bodies: Vec<(&Mesh, bool)> = made::shape_bodies(input)
            .map(|body| (&*body.mesh, body.role == BodyRole::Infill))
            .collect();
        let drills: Vec<(Hole, Drill)> = holed.drills.iter().map(|(_, one)| one.clone()).collect();
        holed.drilled = Some(drill_all(&bodies, &drills, call.size, call.context)?);
    }
    Ok(holed)
}
