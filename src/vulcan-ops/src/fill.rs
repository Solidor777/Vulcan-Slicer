// SPDX-License-Identifier: AGPL-3.0-only
//! The step that fills hollows of a model, so that no resin is held in them.

use std::borrow::Cow;
use std::sync::Arc;

use vulcan_geom::Mesh;
use vulcan_geom::anchor::{Surface, find, state};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::FILL;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlaceFound, PlacementUse, ShapeStep, StepCall, StepError,
    StepOutput, StepType, Work,
};
use vulcan_graph::{
    Bodies, BodyRole, Item, ItemKind, KindSchema, Message, ParamDef, ParamSchema, ParamType,
    ParamValues, Unit, Value,
};
use vulcan_shape::fill::{Fill, Filled, fill};
use vulcan_shape::solid::Solid;
use vulcan_shape::{FaceFrom, Piece, ShapeError};

use crate::made;

#[cfg(test)]
mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 2] = [
    (OPEN, "Fill {number} is open at a side."),
    (
        NOT_CLOSED,
        "This model is not closed, so nothing can be filled.",
    ),
];

const OPEN: &str = "ops.fill_open";
const NOT_CLOSED: &str = "ops.fill_not_closed";

/// The most fills of one step.
const MOST: usize = 100_000;

/// The highest a fill reaches above its place, mm.
const HIGHEST_MM: f64 = 1000.0;

/// The tags of the walls and of the pattern. The fillings carry the tag 1 that [`fill`] gives them.
const WALLS: u32 = 0;
const PATTERNS: u32 = 2;

/// The Fill hollow step.
pub(crate) struct FillStep {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl FillStep {
    pub(crate) fn new() -> FillStep {
        FillStep {
            schema: made::kind(FILL, "Fill hollow", vec![made::mark_def(), fills_setting()]),
            inputs: [made::input("input", "Input", InputFrom::Step)],
        }
    }
}

/// The setting `fills`.
fn fills_setting() -> ParamDef {
    let spot = ParamDef {
        name: name("spot"),
        label: "Place".to_owned(),
        ty: ParamType::Spot,
        default: None,
        help: "A place on the inside wall of the hollow to fill.".to_owned(),
    };
    let height = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.0,
        max: HIGHEST_MM,
    };
    let params = vec![
        spot,
        made::def(
            "height",
            "Height",
            height,
            Value::mm(0.0),
            "How far above the place the hollow is filled. 0 fills a shut hollow whole.",
        ),
    ];
    let kind = ItemKind {
        id: name("fill"),
        label: "Fill".to_owned(),
        params: ParamSchema::new(params).expect("the settings of a fill are valid"),
    };
    made::def(
        "fills",
        "Fills",
        ParamType::Items {
            kinds: vec![kind],
            max_len: MOST,
        },
        Value::Items(Vec::new()),
        "The hollows that are made solid.",
    )
}

impl StepType for FillStep {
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

impl ShapeStep for FillStep {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::SizeAndUp
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        let items: Vec<&Item> = match call.settings.get(&name("fills")) {
            Some(Value::Items(items)) => items.iter().filter(|item| item.on).collect(),
            _ => Vec::new(),
        };
        // A step without a fill leaves the model as it is, closed or not.
        let (done, used) = if items.is_empty() {
            (Done::default(), Cow::Borrowed(&**input))
        } else {
            made::or_repaired(input, call.context, |input| filled(input, &items, &call))
                .map_err(|error| made::failed(error, NOT_CLOSED))?
        };
        call.context.set_progress(0.9);
        let Done {
            places,
            count,
            open,
            pieces,
        } = done;

        let mut warnings: Vec<Message> = open
            .iter()
            .map(|&item| made::message(OPEN).with_arg(name("number"), Value::Int(i64::from(item))))
            .collect();
        let bodies = match pieces {
            None => Bodies {
                spare: Vec::new(),
                ..Bodies::clone(input)
            },
            Some(pieces) => {
                if matches!(used, Cow::Owned(_)) {
                    warnings.push(made::message(made::REPAIRED_COPY));
                }
                let mark = made::mark(call.settings);
                let mut bodies = made::bodies(pieces, &[&used], mark, input.frame);
                bodies.extend(made::passed_on(input));
                Bodies {
                    bodies,
                    spare: Vec::new(),
                    supports: input.supports.clone(),
                    frame: input.frame,
                }
            }
        };
        let plural = if count == 1 { "" } else { "s" };
        call.context.set_progress(1.0);
        Ok(StepOutput {
            bodies,
            facts: format!("{count} fill{plural}"),
            warnings,
            places,
        })
    }
}

/// What became of the fills of one model.
#[derive(Default)]
struct Done {
    places: Vec<PlaceFound>,
    /// How many hollows are filled.
    count: usize,
    /// The numbers of the items whose hollow is open at a side.
    open: Vec<u32>,
    /// The model with the fillings, when at least one is made.
    pieces: Option<Vec<Piece>>,
}

/// Finds the place of each of `items` on the walls of `input` and fills the hollows. Each filling is
/// worked out on the model as it is given, so that their order does not matter.
fn filled(input: &Bodies, items: &[&Item], call: &StepCall<'_>) -> Result<Done, ShapeError> {
    let bodies: Vec<_> = made::shape_bodies(input).collect();
    // The index in `bodies` of each pattern and of each wall. A pattern is left out of the hollow
    // that is filled: it would part it into cells.
    let (patterns, walls): (Vec<u32>, Vec<u32>) =
        (0..bodies.len() as u32).partition(|&body| bodies[body as usize].role == BodyRole::Infill);
    let meshes_of = |indices: &[u32]| -> Vec<&Mesh> {
        indices
            .iter()
            .map(|&body| &*bodies[body as usize].mesh)
            .collect()
    };
    // A model that is not closed is refused here.
    let model = Solid::of(WALLS, &meshes_of(&walls), call.context)?;

    let trees = walls
        .iter()
        .map(|&body| {
            let mesh = &bodies[body as usize].mesh;
            Ok((Arc::clone(mesh), call.surfaces.of(mesh, call.context)?))
        })
        .collect::<Result<Vec<_>, ShapeError>>()?;
    let surfaces: Vec<Surface<'_>> = trees
        .iter()
        .map(|(mesh, tree)| Surface { mesh, tree })
        .collect();

    let mut done = Done::default();
    let mut with_fills: Option<Solid> = None;
    for item in items {
        let Some(&Value::Spot { at, facing, origin }) = item.values.get(&name("spot")) else {
            unreachable!("a fill holds its place");
        };
        let spot = vulcan_geom::Spot { at, facing, origin };
        let found = find(&surfaces, &spot, call.size);
        done.places.push(PlaceFound {
            item: item.number,
            state: state(found.as_ref()),
            to: found.map(|found| found.spot),
        });
        let Some(found) = found else {
            continue;
        };
        let asked = Fill {
            at: found.spot.at,
            height: made::number(&item.values, "height", 0.0),
        };
        match fill(&model, &asked, call.up, call.size, call.context)? {
            Filled::Open => done.open.push(item.number),
            Filled::Done(solid) => {
                done.count += 1;
                with_fills = Some(match with_fills {
                    Some(before) => before.join(&solid, call.context)?,
                    None => solid,
                });
            }
        }
    }

    let Some(mut solid) = with_fills else {
        return Ok(done);
    };
    if !patterns.is_empty() {
        let pattern = Solid::of(PATTERNS, &meshes_of(&patterns), call.context)?;
        solid = solid.join(&pattern, call.context)?;
    }
    let mut pieces = solid.pieces(call.context)?;
    // The faces name their bodies by their places in `bodies`.
    for from in pieces
        .iter_mut()
        .flat_map(|piece| piece.from.iter_mut().flatten())
    {
        let FaceFrom { solid, body, .. } = from;
        match *solid {
            WALLS => *body = walls[*body as usize],
            PATTERNS => (*solid, *body) = (WALLS, patterns[*body as usize]),
            _ => {}
        }
    }
    done.pieces = Some(pieces);
    Ok(done)
}
