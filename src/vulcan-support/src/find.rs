// SPDX-License-Identifier: AGPL-3.0-only
//! Finding the spots where a model wants support. The model is read as layers of cells, once, from
//! the plate to its top, for every question asked of it.

use crate::SUPPORT;

mod detect;
mod faces;
mod field;
mod islands;
mod low;
mod parts;
mod sample;
mod sheets;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use glam::{DAffine3, DVec2, DVec3, Vec2, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::outlines::{CutPlan, PlateSpot, SkinToCut, SolidToCut};
use vulcan_geom::paint::Painted;
use vulcan_geom::skin::Skin;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Cancelled, TaskContext};

use detect::{REFERENCE_RISE_MM, Rise, ledges};
use faces::Faces;
use field::{Field, Grid, Span};
pub use islands::Island;
use islands::{Trace, standing_on_nothing, take_dust};
pub use sample::widest_reach_mm;
use sample::{sample_rim, sample_whole};
pub use sheets::{SHEET_CELL_MM, Sheet};
use sheets::{Tally, counts, level};

/// The cells rules work on: a few across a tip and coarse enough that a layer 50 mm deep is a few
/// hundred rows.
const GRID: Grid = Grid { pitch_mm: 0.1 };

/// The fine cells across one of [`GRID`]'s.
const FINE: i32 = 5;

/// The cells islands are read on: 0.02 mm, about the smallest pixel of the built-in machines,
/// though not finer than every one, so that a piece a printed stack sees standing on nothing is
/// seen here too unless it is smaller than that.
const FINE_GRID: Grid = Grid {
    pitch_mm: GRID.pitch_mm / FINE as f32,
};

/// How many layers are read in one go.
const BLOCK: usize = 32;

/// How far below level a painted surface looks before it wants support, degrees.
const PAINTED_FROM_DEG: f32 = 10.0;

/// A spot no higher than this is on the build plate itself, millimetres.
const PLATE_CONTACT_MM: f32 = 1e-3;

/// The kind of spot a rule asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Where {
    /// Parts that begin in the air.
    Islands,
    /// Points lower than everything round them.
    Lowest,
    /// Surfaces that lean further than the smaller angle and not further than the larger.
    Overhangs {
        /// The smaller angle, degrees from the vertical.
        from_deg: f32,
        /// The larger angle, degrees from the vertical; 90 takes in a level face.
        to_deg: f32,
    },
    /// The rims of overhangs, of islands or of both.
    Edges {
        /// Whether the rims of overhangs are asked for.
        overhangs: bool,
        /// Whether the rims of islands are asked for.
        islands: bool,
        /// The smaller angle of those overhangs, degrees from the vertical.
        from_deg: f32,
        /// The larger angle of those overhangs, degrees from the vertical.
        to_deg: f32,
    },
    /// The painted surfaces that look down at least 10 degrees below level.
    Painted,
}

/// One question about a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ask {
    /// The kind of spot.
    pub place: Where,
    /// How far apart spots are put, millimetres.
    pub spacing_mm: f32,
    /// The radius of the tip, which spots keep from the outline, millimetres.
    pub inset_mm: f32,
    /// The least and most height above the model's lowest point, millimetres; the most may be
    /// infinite.
    pub height_mm: [f32; 2],
    /// The least and most area of what a spot is on, mm2; the most may be infinite. An overhang
    /// and its rim count the whole face, seen from below; an island the layer it begins with; a
    /// lowest point has no area.
    pub area_mm2: [f32; 2],
    /// Whether the surfaces are wanted besides the spots; only [`Where::Islands`],
    /// [`Where::Overhangs`] and [`Where::Painted`] have any.
    pub sheets: bool,
}

/// A spot an ask found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    /// Where a tip should touch, millimetres in plate coordinates.
    pub at: Vec3,
    /// The area of what the spot is on, mm2: of the whole face of an overhang where the ask limits
    /// the area and of one layer of it where it does not, of the first layer of an island, 0 for a
    /// lowest point.
    pub area_mm2: f32,
    /// The island the spot is on, as an index into [`Finds::islands`].
    pub island: Option<u32>,
}

/// What a model was found to want.
#[derive(Debug, Clone)]
pub struct Finds {
    /// For each ask its spots, from the lowest layer up, then by row and column.
    pub by_ask: Vec<Vec<Candidate>>,
    /// Every part that begins in the air, from the lowest up.
    pub islands: Vec<Island>,
    /// For each ask its surfaces, from the lowest up; empty when not asked for. An ask for islands
    /// has the layer each begins with, one for overhangs the faces that lean, and one for painted
    /// surfaces the painted part of both. The limits of height and area hold for them as for the
    /// spots.
    pub sheets: Vec<Vec<Sheet>>,
}

/// One body of a model.
#[derive(Debug, Clone, Copy)]
pub struct Solid<'a> {
    /// The closed, welded mesh, in its own coordinates.
    pub mesh: &'a Arc<Mesh>,
    /// Takes the mesh's coordinates to the plate's, millimetres. Its determinant is positive.
    pub to_plate: DAffine3,
    /// The skin of its surface, when it has one.
    pub skin: Option<&'a Arc<Skin>>,
    /// Its painted area, when it has one, in the coordinates `size` gives.
    pub paint: Option<&'a Painted>,
    /// What takes the mesh's coordinates to the painted area's, axis by axis.
    pub size: DVec3,
}

/// A solid with a painted area, ready to tell which cells of a layer lie over paint.
struct Brushed<'a> {
    solid: Solid<'a>,
    paint: &'a Painted,
    tree: SurfaceTree,
    from_plate: DAffine3,
}

impl Brushed<'_> {
    /// Whether the first surface under `from`, on the plate and at most `reach_mm` down, is painted.
    fn under(&self, from: Vec3, reach_mm: f32) -> bool {
        let down = self.from_plate.transform_vector3(DVec3::NEG_Z);
        let hit = self.tree.first_hit(
            self.solid.mesh,
            self.from_plate.transform_point3(from.as_dvec3()),
            down,
            f64::from(reach_mm) * down.length(),
        );
        hit.is_some_and(|hit| {
            let size = self.solid.size;
            // A normal goes by the inverse of the size, which keeps it square to its face.
            let facing = (hit.normal / size).normalize_or_zero();
            self.paint
                .covers(hit.face, (hit.at * size).as_vec3(), facing.as_vec3())
        })
    }

    /// The cells of `piece` whose middle, at height `from_mm`, has paint under it.
    fn of(brushed: &[Brushed<'_>], piece: &Field, from_mm: f32, reach_mm: f32) -> Field {
        let mut found: Vec<(i32, Span)> = Vec::new();
        for (y, row) in piece.rows() {
            for span in row {
                for x in span.x0..span.x1 {
                    let from = GRID.centre_mm(x, y).extend(from_mm);
                    if !brushed.iter().any(|one| one.under(from, reach_mm)) {
                        continue;
                    }
                    match found.last_mut() {
                        Some((row, run)) if *row == y && run.x1 == x => run.x1 = x + 1,
                        _ => found.push((y, Span { x0: x, x1: x + 1 })),
                    }
                }
            }
        }
        Field::of_spans(found)
    }
}

/// Where supports go over an area seen from above, `spacing_mm` millimetres apart, as the rules
/// spread them over a piece of a layer. The area is the union of `boxes`, each the lower and the
/// upper corner of a rectangle in plate millimetres; a tip keeps `inset_mm` from its outline.
pub fn spread(boxes: &[[Vec2; 2]], spacing_mm: f32, inset_mm: f32) -> Vec<Vec2> {
    vulcan_prof::scope!(SUPPORT, "find.spread");
    // A cell is of a box when its middle is.
    let cell = |at_mm: f32| (at_mm / GRID.pitch_mm).round() as i32;
    let mut spans: Vec<(i32, Span)> = boxes
        .iter()
        .flat_map(|&[low, high]| {
            let span = Span {
                x0: cell(low.x),
                x1: cell(high.x),
            };
            (cell(low.y)..cell(high.y)).map(move |y| (y, span))
        })
        .filter(|(_, span)| span.x0 < span.x1)
        .collect();
    spans.sort_by_key(|&(y, span)| (y, span.x0));
    spans.dedup_by(|next, last| {
        let joins = next.0 == last.0 && next.1.x0 <= last.1.x1;
        if joins {
            last.1.x1 = last.1.x1.max(next.1.x1);
        }
        joins
    });
    let inset = GRID.cells_of(inset_mm + GRID.pitch_mm);
    let spacing = GRID.cells_of(spacing_mm).max(1);
    Field::of_spans(spans)
        .pieces()
        .iter()
        .flat_map(|piece| sample_whole(piece, &piece.shrunk(inset), inset, spacing))
        .map(|[x, y]| GRID.centre_mm(x, y))
        .collect()
}

/// Answers `asks` about `model`, read in layers of `layer_mm` from the plate up.
pub fn find(
    model: &[Solid<'_>],
    layer_mm: f64,
    asks: &[Ask],
    task: &TaskContext,
) -> Result<Finds, Cancelled> {
    vulcan_prof::scope!(SUPPORT, "find");
    let layer = layer_mm as f32;
    let (mut lows, mut bottom_mm, mut top_mm) = (Vec::new(), f32::INFINITY, 0.0f32);
    for solid in model {
        let points = low::placed(solid.mesh, solid.to_plate, task)?;
        for point in &points {
            bottom_mm = bottom_mm.min(point.z);
            top_mm = top_mm.max(point.z);
        }
        lows.extend(low::low_points(solid.mesh, &points, task)?);
    }
    let layer_of = |low: &Vec3| (low.z / layer).floor().max(0.0) as usize;
    lows.sort_by_key(layer_of);
    let mut brushed = Vec::new();
    if asks.iter().any(|ask| ask.place == Where::Painted) {
        for &solid in model {
            if let Some(paint) = solid.paint {
                brushed.push(Brushed {
                    solid,
                    paint,
                    tree: SurfaceTree::new(solid.mesh, task)?,
                    from_plate: solid.to_plate.inverse(),
                });
            }
        }
    }
    let climb = Climb {
        asks,
        brushed,
        layer_mm: layer,
        bottom_mm,
    };

    // The cuts at the middle of each layer.
    let count = (f64::from(top_mm) / layer_mm - 0.5).ceil().max(0.0) as usize;
    let heights: Vec<f32> = (0..count)
        .map(|index| ((index as f64 + 0.5) * layer_mm) as f32)
        .collect();
    let solids = model
        .iter()
        .map(|solid| SolidToCut {
            mesh: Arc::clone(solid.mesh),
            shape: solid.to_plate,
            places: vec![PlateSpot {
                turn: 0.0,
                shift: DVec2::ZERO,
            }],
            skin: solid.skin.map(|skin| SkinToCut {
                skin: Arc::clone(skin),
                // Without a skin on the first layer, the layer that lies on the plate is smooth.
                smooth_below_mm: if skin.settings.first_layer {
                    0.0
                } else {
                    layer
                },
            }),
        })
        .collect();
    let plan = CutPlan::new(solids, &heights, task)?;

    let mut finds = Finds {
        by_ask: vec![Vec::new(); asks.len()],
        islands: Vec::new(),
        sheets: vec![Vec::new(); asks.len()],
    };
    // The low points with nothing right under them. Where parts of a model overlap, the low points
    // of one lie inside another, which holds them.
    let mut open: Vec<Vec3> = Vec::new();
    // How many layers below a layer its lean is measured over.
    let window = (REFERENCE_RISE_MM / layer).round().max(1.0) as usize;
    // The layers in memory: those of the block and the window under it, the first of them being
    // layer `first`.
    let mut held: Vec<Field> = Vec::new();
    let mut first = 0;
    // The fine layer under the block, and the specks on it too small to be islands.
    let (mut under, mut dust) = (Field::default(), Field::default());
    let mut traces: Vec<Trace> = Vec::new();
    // For each ask the faces its overhangs make, and for each of its spots on one a piece of it.
    let mut faces: Vec<Faces> = asks.iter().map(|_| Faces::default()).collect();
    let mut on_faces: Vec<Vec<Option<u32>>> = vec![Vec::new(); asks.len()];
    let mut tallies: Vec<Tally> = asks.iter().map(|_| Tally::default()).collect();
    let numbers: Vec<usize> = (0..count).collect();
    for block in numbers.chunks(BLOCK) {
        let read = task.map_chunks(block, 1, |_, one| {
            let outlines = plan.outlines(one[0]);
            (
                Field::of_outlines(&outlines, &GRID),
                Field::of_outlines(&outlines, &FINE_GRID),
            )
        })?;
        let (coarse, fine): (Vec<Field>, Vec<Field>) = read.into_iter().unzip();
        held.extend(coarse);

        // Read against the whole layer under each; only a speck under one asks again.
        let standing = task.map_chunks(block, 1, |at, one| {
            // Layer 0 stands on the plate.
            if one[0] == 0 {
                return Vec::new();
            }
            let below = at.checked_sub(1).map_or(&under, |under_at| &fine[under_at]);
            standing_on_nothing(&fine[at], below)
        })?;
        for (at, number) in block.iter().enumerate() {
            let below = at.checked_sub(1).map_or(&under, |under_at| &fine[under_at]);
            let from = lows.partition_point(|low| layer_of(low) < *number);
            let here = lows[from..]
                .iter()
                .take_while(|&low| layer_of(low) == *number);
            open.extend(here.filter(|low| {
                let [x, y] = FINE_GRID.cell_of(low.truncate());
                !below.contains(x, y)
            }));
        }
        // For each layer of the block, its islands and their pieces on the coarse cells.
        let mut begun = Vec::with_capacity(block.len());
        for (at, mut pieces) in standing.into_iter().enumerate() {
            task.check()?;
            if !dust.is_empty() {
                let below = at.checked_sub(1).map_or(&under, |under_at| &fine[under_at]);
                pieces = standing_on_nothing(&fine[at], &below.without(&dust));
            }
            let specks = take_dust(&mut pieces, FINE_GRID);
            let plane_mm = heights[block[at]];
            let trace = |piece: &Field| Trace::of(piece, plane_mm, &traces);
            let mut here = Vec::new();
            for piece in pieces {
                here.push((finds.islands.len() as u32, piece.coarsened(FINE)));
                let traced = trace(&piece);
                finds.islands.push(Island::new(
                    &piece, &traced, FINE_GRID, plane_mm, layer, &lows,
                ));
            }
            let next: Vec<Trace> = specks.iter().map(trace).collect();
            traces = next;
            dust = specks
                .iter()
                .fold(Field::default(), |all, speck| all.with(speck));
            begun.push(here);
        }

        let found = task.map_chunks(block, 1, |at, one| {
            let number = one[0];
            let seen = window.min(number);
            if seen == 0 {
                return asks.iter().map(|_| OfLayer::default()).collect();
            }
            let here = &held[number - first];
            let below = &held[number - 1 - first];
            let ledges = ledges(here, below);
            let rise = Rise {
                layer: here,
                below,
                reference: &held[number - seen - first],
                ledges: &ledges,
                rise_mm: seen as f32 * layer,
                layer_mm: layer,
                grid: GRID,
            };
            climb.layer(number, &rise, &begun[at], &finds.islands)
        })?;
        for (number, of_layer) in block.iter().zip(found) {
            task.check()?;
            for (ask, new) in of_layer.into_iter().enumerate() {
                tallies[ask].level.extend(new.level);
                let first = faces[ask].add(*number, window, new.pieces);
                for (piece, under) in (first..).zip(&new.under) {
                    tallies[ask].add(piece, *number as f32 * layer, under);
                }
                for (spot, piece) in new.spots {
                    finds.by_ask[ask].push(spot);
                    on_faces[ask].push(piece.map(|piece| first + piece));
                }
            }
        }

        under = fine.into_iter().last().unwrap_or_default();
        let past = held.len().saturating_sub(window);
        held.drain(..past);
        first += past;
    }
    for ((ask, spots), (faces, on_faces)) in asks
        .iter()
        .zip(&mut finds.by_ask)
        .zip(faces.iter_mut().zip(on_faces))
    {
        task.check()?;
        let mut on_faces = on_faces.into_iter();
        spots.retain_mut(|spot| {
            let Some(piece) = on_faces.next().flatten() else {
                return true;
            };
            spot.area_mm2 = GRID.area_mm2(faces.cells(piece));
            climb.lets(ask, spot.at.z, spot.area_mm2)
        });
    }
    for ((ask, sheets), (faces, tally)) in asks
        .iter()
        .zip(&mut finds.sheets)
        .zip(faces.iter_mut().zip(tallies))
    {
        task.check()?;
        *sheets = tally.sheets(faces, GRID, |cells, z| {
            climb.lets(ask, z, GRID.area_mm2(cells))
        });
    }
    climb.lowest(&open, &mut finds.by_ask);
    Ok(finds)
}

/// What one ask finds on one layer.
#[derive(Default)]
struct OfLayer {
    /// The spots, by row and column, each with the piece of `pieces` it is on where the area of
    /// that piece's face is still to be judged.
    spots: Vec<(Candidate, Option<u32>)>,
    /// The overhanging pieces of the layer, for an ask that limits the area of their faces or
    /// wants their surfaces.
    pieces: Vec<Field>,
    /// For each of `pieces` its cells in the sheet cells, for an ask that wants the surfaces.
    under: Vec<Vec<([i32; 2], u32)>>,
    /// The surfaces of the islands that begin on the layer, for an ask that wants the surfaces.
    level: Vec<Sheet>,
}

/// What every layer of one climb shares.
struct Climb<'a> {
    asks: &'a [Ask],
    layer_mm: f32,
    /// The model's lowest point, millimetres.
    bottom_mm: f32,
    /// The solids with a painted area, when an ask is for it.
    brushed: Vec<Brushed<'a>>,
}

impl Climb<'_> {
    /// Whether an ask's limits let a spot at height `z` on a piece of `area_mm2` through.
    fn lets(&self, ask: &Ask, z: f32, area_mm2: f32) -> bool {
        let within = |value: f32, [least, most]: [f32; 2]| value >= least && value <= most;
        z > PLATE_CONTACT_MM
            // The bottom of the lowest layer may lie under the model by less than a layer.
            && within((z - self.bottom_mm).max(0.0), ask.height_mm)
            && (ask.place == Where::Lowest || within(area_mm2, ask.area_mm2))
    }

    /// The height a ray for paint starts at and how far down it looks, for a surface that lies up
    /// to `rise_mm` under `z`: from the middle of the layer at `z`, which is inside the solid.
    fn paint_ray(&self, z: f32, rise_mm: f32) -> (f32, f32) {
        (z + self.layer_mm / 2.0, rise_mm + self.layer_mm)
    }

    /// Puts the low points in the lists of the asks for them.
    fn lowest(&self, lows: &[Vec3], by_ask: &mut [Vec<Candidate>]) {
        let order = |point: &Vec3| {
            let [x, y] = GRID.cell_of(point.truncate());
            ((point.z / self.layer_mm).floor() as i64, y, x)
        };
        let mut lows = lows.to_vec();
        lows.sort_by_key(order);
        for (ask, found) in self.asks.iter().zip(by_ask) {
            if ask.place != Where::Lowest {
                continue;
            }
            found.extend(
                lows.iter()
                    .filter(|low| self.lets(ask, low.z, 0.0))
                    .map(|&at| Candidate {
                        at,
                        area_mm2: 0.0,
                        island: None,
                    }),
            );
        }
    }

    /// The spots of each ask on layer `number`, by row and column; `begun` holds the islands that
    /// begin on it, each with its cells.
    fn layer(
        &self,
        number: usize,
        rise: &Rise<'_>,
        begun: &[(u32, Field)],
        islands: &[Island],
    ) -> Vec<OfLayer> {
        // A face that first shows in this layer lies at its bottom.
        let z = number as f32 * self.layer_mm;
        self.asks
            .iter()
            .map(|ask| {
                let (of_islands, angles, rim) = match ask.place {
                    Where::Islands => (true, None, false),
                    Where::Lowest => (false, None, false),
                    Where::Overhangs { from_deg, to_deg } => {
                        (false, Some([from_deg, to_deg]), false)
                    }
                    Where::Painted => (true, Some([PAINTED_FROM_DEG, 90.0]), false),
                    Where::Edges {
                        overhangs,
                        islands,
                        from_deg,
                        to_deg,
                    } => (islands, overhangs.then_some([from_deg, to_deg]), true),
                };
                // A tip ends on the surface when it stands its radius and a cell in.
                let inset = GRID.cells_of(ask.inset_mm + GRID.pitch_mm);
                let spacing = GRID.cells_of(ask.spacing_mm).max(1);
                let sample = |piece: &Field, room: &Field| {
                    if rim {
                        return sample_rim(piece, room, inset, spacing);
                    }
                    sample_whole(piece, room, inset, spacing)
                };
                // The area of a face is known only once all its layers are taken.
                let by_face = angles.is_some() && ask.area_mm2 != [0.0, f32::INFINITY];
                let mut found: Vec<([i32; 2], Candidate, Option<u32>)> = Vec::new();
                let mut faces = Vec::new();
                let mut under = Vec::new();
                let mut flat = Vec::new();
                let mut add = |cell: [i32; 2],
                               at: Vec3,
                               area_mm2: f32,
                               island: Option<u32>,
                               face: Option<u32>| {
                    // A spot on a face passes the area limit here and is judged with its face.
                    let judged_mm2 = if face.is_some() {
                        ask.area_mm2[0]
                    } else {
                        area_mm2
                    };
                    if self.lets(ask, at.z, judged_mm2) {
                        let spot = Candidate {
                            at,
                            area_mm2,
                            island,
                        };
                        found.push((cell, spot, face));
                    }
                };
                let on_layer = |[x, y]: [i32; 2]| GRID.centre_mm(x, y).extend(z);
                if of_islands {
                    for (index, piece) in begun {
                        let island = &islands[*index as usize];
                        let painted = (ask.place == Where::Painted).then(|| {
                            let (from_mm, reach_mm) = self.paint_ray(z, self.layer_mm);
                            Brushed::of(&self.brushed, piece, from_mm, reach_mm)
                        });
                        let wanted = painted.as_ref().unwrap_or(piece);
                        if ask.sheets && !rim && self.lets(ask, z, island.area_mm2) {
                            flat.extend(level(wanted, GRID, z));
                        }
                        let cells = if wanted.is_empty() {
                            Vec::new()
                        } else {
                            sample(wanted, &piece.shrunk(inset))
                        };
                        // An island between the middles of the cells is held at its own.
                        let at_own = cells.is_empty()
                            && (ask.place != Where::Painted || {
                                let (from_mm, reach_mm) =
                                    self.paint_ray(island.at.z, self.layer_mm);
                                let from = island.at.truncate().extend(from_mm);
                                self.brushed.iter().any(|one| one.under(from, reach_mm))
                            });
                        if at_own {
                            let cell = GRID.cell_of(island.at.truncate());
                            add(cell, island.at, island.area_mm2, Some(*index), None);
                        }
                        for cell in cells {
                            add(cell, on_layer(cell), island.area_mm2, Some(*index), None);
                        }
                    }
                }
                if let Some(angles) = angles {
                    // Half of what one tip holds: a ledge that small is inside the tip that
                    // would be put under it. The two constants fit measured holding widths of
                    // about 1.65 mm for a 0.4 mm tip and 1.85 mm for a 0.5 mm one.
                    let tip_mm2 = std::f32::consts::PI * ask.inset_mm * ask.inset_mm;
                    let min_mm = tip_mm2.mul_add(2.9, 1.3) / 2.0;
                    let mut pieces = rise.overhangs(angles, min_mm);
                    if ask.place == Where::Painted {
                        let (from_mm, reach_mm) = self.paint_ray(z, rise.rise_mm);
                        pieces = pieces
                            .iter()
                            .flat_map(|piece| {
                                Brushed::of(&self.brushed, piece, from_mm, reach_mm).pieces()
                            })
                            .collect();
                    }
                    if !pieces.is_empty() {
                        let room = rise.layer.shrunk(inset);
                        for piece in &pieces {
                            let area_mm2 = GRID.area_mm2(piece.cell_count());
                            let face = by_face.then_some(faces.len() as u32);
                            for cell in sample(piece, &room) {
                                add(cell, on_layer(cell), area_mm2, None, face);
                            }
                            if by_face || ask.sheets {
                                faces.push(piece.clone());
                            }
                        }
                        if ask.sheets && !rim {
                            let mut reached = rise.reached(&pieces, min_mm);
                            if ask.place == Where::Painted {
                                let (from_mm, reach_mm) = self.paint_ray(z, rise.rise_mm);
                                for cells in &mut reached {
                                    *cells = Brushed::of(&self.brushed, cells, from_mm, reach_mm);
                                }
                            }
                            under = reached.iter().map(|cells| counts(cells, GRID)).collect();
                        }
                    }
                }
                found.sort_by_key(|([x, y], ..)| (*y, *x));
                found.dedup_by_key(|(cell, ..)| *cell);
                OfLayer {
                    spots: found.into_iter().map(|(_, spot, on)| (spot, on)).collect(),
                    pieces: faces,
                    under,
                    level: flat,
                }
            })
            .collect()
    }
}
