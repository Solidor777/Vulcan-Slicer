// SPDX-License-Identifier: AGPL-3.0-only
//! The painted area as a setting of a step: its items, what they say and where they are found.

use glam::DVec3;
use vulcan_geom::Spot;
use vulcan_geom::anchor::{Found, Surface};
use vulcan_geom::paint::{PaintMark, Painted, fared, find_paint};
use vulcan_graph::built_in_name as name;
use vulcan_graph::step::PlaceFound;
use vulcan_graph::{ItemKind, ParamDef, ParamSchema, ParamType, ParamValues, Unit, Value};
use vulcan_task::{Cancelled, TaskContext};

use crate::made;

/// The most items an area holds, and the most spots one stroke passes.
const MOST: usize = 100_000;

/// The width of the brush a new stroke has, mm.
const BRUSH_MM: f64 = 5.0;

/// The angle a new fill has, degrees.
const FILL_DEG: f64 = 30.0;

/// The setting `paint`: the strokes and fills of a painted area, later ones over earlier ones.
pub(crate) fn paint_setting() -> ParamDef {
    let needed = |id: &str, label: &str, ty, help: &str| ParamDef {
        name: name(id),
        label: label.to_owned(),
        ty,
        default: None,
        help: help.to_owned(),
    };
    let erase = || {
        made::def(
            "erase",
            "Erase",
            ParamType::Bool,
            Value::Bool(false),
            "Whether it takes paint away.",
        )
    };
    let kind = |id: &str, label: &str, params| ItemKind {
        id: name(id),
        label: label.to_owned(),
        params: ParamSchema::new(params).expect("the settings of a paint item are valid"),
    };
    let spots = ParamType::List {
        item: Box::new(ParamType::Spot),
        min_len: 0,
        max_len: MOST,
    };
    let size = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.2,
        max: 100.0,
    };
    let angle = ParamType::Number {
        unit: Unit::Radian,
        min: 1.0_f64.to_radians(),
        max: 180.0_f64.to_radians(),
    };
    let angle_start = Value::Number {
        value: FILL_DEG.to_radians(),
        unit: Unit::Radian,
    };
    let kinds = vec![
        kind(
            "stroke",
            "Stroke",
            vec![
                needed("spots", "Places", spots, "The places the brush passed."),
                made::def(
                    "size",
                    "Size",
                    size,
                    Value::mm(BRUSH_MM),
                    "The width of the brush.",
                ),
                erase(),
            ],
        ),
        kind(
            "fill",
            "Fill",
            vec![
                needed("spot", "Place", ParamType::Spot, "Where the fill starts."),
                made::def(
                    "angle",
                    "Angle",
                    angle,
                    angle_start,
                    "How far a face may turn from the first and still be filled.",
                ),
                erase(),
            ],
        ),
    ];
    made::def(
        "paint",
        "Painted area",
        ParamType::Items {
            kinds,
            max_len: MOST,
        },
        Value::Items(Vec::new()),
        "Where the surface is painted, later strokes and fills over earlier ones.",
    )
}

/// The marks of the items of `paint` in `settings` that are on, each with the item's number.
pub fn paint_marks(settings: &ParamValues) -> Vec<(u32, PaintMark)> {
    let Some(Value::Items(items)) = settings.get(&name("paint")) else {
        return Vec::new();
    };
    let spot = |value: &Value| match value {
        &Value::Spot { at, facing, origin } => Spot { at, facing, origin },
        _ => unreachable!("a place of a painted area is a spot"),
    };
    items
        .iter()
        .filter(|item| item.on)
        .map(|item| {
            let values = &item.values;
            let erase = values.get(&name("erase")) == Some(&Value::Bool(true));
            let mark = match item.kind.as_str() {
                "stroke" => {
                    let Some(Value::List(spots)) = values.get(&name("spots")) else {
                        unreachable!("a stroke holds its places");
                    };
                    PaintMark::Stroke {
                        spots: spots.iter().map(spot).collect(),
                        radius_mm: made::number(values, "size", BRUSH_MM) / 2.0,
                        erase,
                    }
                }
                "fill" => PaintMark::Fill {
                    spot: spot(values.get(&name("spot")).expect("a fill holds its place")),
                    angle_deg: made::number(values, "angle", FILL_DEG.to_radians()).to_degrees(),
                    erase,
                },
                _ => unreachable!("a painted area holds strokes and fills"),
            };
            (item.number, mark)
        })
        .collect()
}

/// The painted area that `marks` leave on each of `surfaces`, the parts of one model, whose
/// sized coordinates are imported ones times `size`, and how each mark fared: each of its places
/// counted on the part that holds it best.
pub(crate) fn find_on(
    marks: &[(u32, PaintMark)],
    surfaces: &[Surface<'_>],
    size: DVec3,
    task: &TaskContext,
) -> Result<(Vec<Painted>, Vec<PlaceFound>), Cancelled> {
    let off_mm = |found: &Option<Found>| found.map_or(f64::INFINITY, |found| found.off_mm);
    let mut best: Vec<Vec<Option<Found>>> = Vec::new();
    let mut painted = Vec::with_capacity(surfaces.len());
    for surface in surfaces {
        let (area, found) = find_paint(marks, surface, size, task)?;
        if best.is_empty() {
            best = found.into_iter().map(|(_, found)| found).collect();
        } else {
            for (best, (_, found)) in best.iter_mut().zip(found) {
                for (best, found) in best.iter_mut().zip(found) {
                    if off_mm(&found) < off_mm(best) {
                        *best = found;
                    }
                }
            }
        }
        painted.push(area);
    }
    // No surface to look on loses every mark.
    best.resize_with(marks.len(), Vec::new);
    let places = marks
        .iter()
        .zip(best)
        .map(|(&(item, _), found)| {
            let (state, to) = fared(&found);
            PlaceFound { item, state, to }
        })
        .collect();
    Ok((painted, places))
}
