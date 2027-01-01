// SPDX-License-Identifier: AGPL-3.0-only
//! The "Display" menu of the layer picture, with its commands, and its filters: the borders of
//! the pieces, the distance from them and the middle lines.
//!
//! Sources: the distance is the exact one of P. Felzenszwalb and D. Huttenlocher, "Distance
//! Transforms of Sampled Functions", 2012, which takes long pixels as they are; the middle lines
//! come from the thinning of T. Y. Zhang and C. Y. Suen, "A fast parallel algorithm for thinning
//! digital patterns", 1984.

use egui::Ui;
use egui::containers::menu::MenuButton;
use vulcan_cmd::slice::SeenLayer;
use vulcan_cmd::{CommandDef, LayerFilter, LayerView, Registrar, RegistryError, Session};
use vulcan_graph::{ChoiceOption, ParamDef, ParamSchema, ParamType, Value, built_in_name as name};

use super::{Part, read, scales};
use crate::PanelContext;
use crate::shell_mod::command_id;
use crate::strings::define_texts;

define_texts! {
    enum DisplayText {
        Display => "preview.display" = "Display",
        DisplayHelp => "preview.display_help" = "Turns the picture, adds rulers or filters it.",
        Turn => "preview.turn" = "Turn",
        TurnHelp => "preview.turn_help" = "Turns the picture a quarter clockwise.",
        Flip => "preview.flip" = "Flip",
        FlipHelp => "preview.flip_help" = "Flips the picture left to right.",
        Rulers => "preview.rulers" = "Rulers",
        RulersHelp => "preview.rulers_help" = "Rulers in mm and a scale bar.",
        Map => "preview.map" = "Map",
        MapHelp => "preview.map_help" = "A map of the whole layer with the part in view.",
        Edges => "preview.edges" = "Edge view",
        EdgesHelp => "preview.edges_help" = "Shows only the borders of what hardens.",
        Distance => "preview.distance" = "Distance map",
        DistanceHelp => "preview.distance_help" = "Brighter is further from the border.",
        Skeleton => "preview.skeleton" = "Skeleton",
        SkeletonHelp => "preview.skeleton_help" = "Shows the middle line of each piece.",
    }
}

/// The grey of the darkest lit pixel of a distance map, so that the piece stays visible.
const NEAR_GREY: f64 = 40.0;
/// The grey of what a skeleton runs through.
const BODY_GREY: u8 = 60;

/// A switch of the picture: its command, name, hover text and the field it turns.
type Switch = (
    &'static str,
    DisplayText,
    DisplayText,
    fn(&mut LayerView) -> &mut bool,
);

const SWITCHES: [Switch; 4] = [
    (
        "preview.turn",
        DisplayText::Turn,
        DisplayText::TurnHelp,
        |view| &mut view.turned,
    ),
    (
        "preview.flip",
        DisplayText::Flip,
        DisplayText::FlipHelp,
        |view| &mut view.flipped,
    ),
    (
        "preview.rulers",
        DisplayText::Rulers,
        DisplayText::RulersHelp,
        |view| &mut view.rulers,
    ),
    (
        "preview.map",
        DisplayText::Map,
        DisplayText::MapHelp,
        |view| &mut view.map,
    ),
];

const FILTERS: [(LayerFilter, DisplayText, DisplayText); 3] = [
    (
        LayerFilter::Edges,
        DisplayText::Edges,
        DisplayText::EdgesHelp,
    ),
    (
        LayerFilter::Distance,
        DisplayText::Distance,
        DisplayText::DistanceHelp,
    ),
    (
        LayerFilter::Skeleton,
        DisplayText::Skeleton,
        DisplayText::SkeletonHelp,
    ),
];

/// Changes how the layer picture shows a layer once the running command has succeeded.
pub(super) fn change(session: &Session, by: impl FnOnce(&mut LayerView)) {
    let mut view = session.layer_view();
    by(&mut view);
    session.choose_layer_view(view);
}

/// Registers the switches of the picture and `preview.filter`.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    for (id, label, _, field) in SWITCHES {
        let command = CommandDef::new(command_id(id), text_of(label), move |context, _| {
            change(context.session(), |view| {
                let on = field(view);
                *on = !*on;
            });
            Ok(())
        });
        registrar.command(command.internal())?;
    }
    let options = LayerFilter::ALL.map(|filter| ChoiceOption {
        id: filter.choice_id().to_owned(),
        label: match filter {
            LayerFilter::None => "Off",
            LayerFilter::Edges => "Edge view",
            LayerFilter::Distance => "Distance map",
            LayerFilter::Skeleton => "Skeleton",
        }
        .to_owned(),
    });
    let filter = ParamDef {
        name: name("filter"),
        label: "Filter".to_owned(),
        help: "What the picture shows in place of the greys.".to_owned(),
        ty: ParamType::Choice {
            options: options.to_vec(),
        },
        default: Some(Value::Choice("none".to_owned())),
    };
    let params = ParamSchema::new(vec![filter])
        .expect("the filter's settings are valid")
        .grouped_as_options();
    let command = CommandDef::new(
        command_id("preview.filter"),
        "Filter layer picture",
        |context, params| {
            let chosen = LayerFilter::ALL.into_iter().find(|filter| {
                matches!(params.get(&name("filter")), Some(Value::Choice(id)) if id == filter.choice_id())
            });
            if let Some(filter) = chosen {
                change(context.session(), |view| view.filter = filter);
            }
            Ok(())
        },
    );
    registrar.command(command.with_params(params).internal())
}

/// The English of `text`, for what the registry holds.
fn text_of(text: DisplayText) -> &'static str {
    crate::TextKey::english(text)
}

/// The "Display" button with its menu. It is lit while something of it is on.
pub(super) fn menu(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let mut view = cx.session().layer_view();
    let on =
        SWITCHES.iter().any(|(.., field)| *field(&mut view)) || view.filter != LayerFilter::None;
    let button = egui::Button::new(cx.strings().text(DisplayText::Display)).selected(on);
    let help = cx.strings().text(DisplayText::DisplayHelp);
    let (response, _) = MenuButton::from_button(button).ui(ui, |ui| {
        for (id, label, help, field) in SWITCHES {
            let mut on = *field(&mut view);
            let response = ui
                .checkbox(&mut on, cx.strings().text(label))
                .on_hover_text(cx.strings().text(help));
            if response.clicked() {
                cx.run_command(command_id(id), Default::default(), None);
            }
        }
        ui.separator();
        for (filter, label, help) in FILTERS {
            let on = view.filter == filter;
            let response = ui
                .selectable_label(on, cx.strings().text(label))
                .on_hover_text(cx.strings().text(help));
            if response.clicked() {
                let wanted = if on { LayerFilter::None } else { filter };
                let values = [(name("filter"), Value::Choice(wanted.choice_id().to_owned()))];
                cx.run_command(command_id("preview.filter"), values.into(), None);
            }
        }
    });
    response.on_hover_text(help);
}

/// The greys `filter` makes of `part` of the layer `seen`, on pixels of `pixel_mm`, dot by dot
/// as [`super::greys`] gives the layer's own. Half the part's size round it is read too, so
/// that a border just out of view counts.
pub(super) fn filtered(
    seen: &SeenLayer,
    part: Part,
    filter: LayerFilter,
    pixel_mm: [f64; 2],
) -> Vec<u8> {
    vulcan_prof::scope!(crate::prof::UI, "layer_filter");
    let dot = scales(part.zoom, part.tall).map(f64::recip);
    // A cell of what is filtered is a printer pixel, or a dot where that is larger.
    let cell = dot.map(|step| step.max(1.0));
    let margin =
        [0, 1].map(|axis| (f64::from(part.size[axis]) * dot[axis] / 2.0 / cell[axis]).ceil());
    let from = [0, 1].map(|axis| {
        let from = part.from[axis] - margin[axis] * cell[axis];
        if dot[axis] < 1.0 { from.floor() } else { from }
    });
    let size = [0, 1].map(|axis| {
        let past = part.from[axis] + f64::from(part.size[axis]) * dot[axis];
        ((past - from[axis]) / cell[axis] + margin[axis]).ceil() as u32
    });
    let grid = Grid {
        cells: read(&seen.runs, part.mirrored, from, cell, size),
        width: size[0] as usize,
    };
    let made = match filter {
        LayerFilter::None => grid.cells.clone(),
        LayerFilter::Edges => grid.edges(),
        LayerFilter::Distance => grid.distances([0, 1].map(|axis| cell[axis] * pixel_mm[axis])),
        LayerFilter::Skeleton => grid.skeleton(),
    };
    // The cell under the middle of each dot.
    let under = |axis: usize| -> Vec<usize> {
        (0..part.size[axis])
            .map(|at| {
                let px = part.from[axis] + (f64::from(at) + 0.5) * dot[axis];
                (((px - from[axis]) / cell[axis]).floor().max(0.0) as usize)
                    .min(size[axis] as usize - 1)
            })
            .collect()
    };
    let columns = under(0);
    under(1)
        .into_iter()
        .flat_map(|row| columns.iter().map(move |column| row * grid.width + column))
        .map(|at| made[at])
        .collect()
}

/// Greys row by row; a cell is lit where its grey is above 0.
pub(super) struct Grid {
    pub(super) cells: Vec<u8>,
    pub(super) width: usize,
}

impl Grid {
    /// The cell `across` and `down` from the cell `at`, when the grid has it.
    fn beside(&self, at: usize, across: isize, down: isize) -> Option<usize> {
        let column = (at % self.width).checked_add_signed(across)?;
        let row = (at / self.width).checked_add_signed(down)?;
        let rows = self.cells.len() / self.width;
        (column < self.width && row < rows).then(|| row * self.width + column)
    }

    /// 255 on the lit cells with a dark one at a side.
    fn edges(&self) -> Vec<u8> {
        let dark = |at: usize, (across, down)| {
            self.beside(at, across, down)
                .is_some_and(|other| self.cells[other] == 0)
        };
        (0..self.cells.len())
            .map(|at| {
                let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)];
                let edge = self.cells[at] > 0 && sides.into_iter().any(|side| dark(at, side));
                if edge { 255 } else { 0 }
            })
            .collect()
    }

    /// The lit cells brighter the further they are from a dark one, with cells `cell_mm` wide
    /// and deep.
    fn distances(&self, cell_mm: [f64; 2]) -> Vec<u8> {
        let rows = self.cells.len() / self.width;
        // The square of each cell's distance to a dark one, down the columns and then along
        // the rows.
        let mut square: Vec<f64> = self
            .cells
            .iter()
            .map(|&grey| if grey > 0 { f64::INFINITY } else { 0.0 })
            .collect();
        for column in 0..self.width {
            let line: Vec<f64> = (0..rows)
                .map(|row| square[row * self.width + column])
                .collect();
            for (row, value) in lower_envelope(&line, cell_mm[1]).into_iter().enumerate() {
                square[row * self.width + column] = value;
            }
        }
        for row in square.chunks_exact_mut(self.width) {
            let made = lower_envelope(row, cell_mm[0]);
            row.copy_from_slice(&made);
        }
        let far = square.iter().copied().fold(0.0, f64::max).sqrt();
        square
            .iter()
            .zip(&self.cells)
            .map(|(&square, &grey)| {
                if grey == 0 {
                    return 0;
                }
                // With nothing dark in reach, every cell is as far as any.
                let share = if far.is_finite() {
                    square.sqrt() / far
                } else {
                    1.0
                };
                (NEAR_GREY + share * (255.0 - NEAR_GREY)).round() as u8
            })
            .collect()
    }

    /// 255 on the middle lines, [`BODY_GREY`] on the rest of what is lit.
    fn skeleton(&self) -> Vec<u8> {
        // The neighbours of a cell, clockwise from the one above.
        const ROUND: [(isize, isize); 8] = [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
        ];
        let mut left: Vec<bool> = self.cells.iter().map(|&grey| grey > 0).collect();
        let near = |left: &[bool], at: usize| {
            ROUND.map(|(across, down)| {
                self.beside(at, across, down)
                    .is_some_and(|other| left[other])
            })
        };
        // Only a cell with a dark neighbour can be taken away.
        let mut border: Vec<usize> = (0..left.len())
            .filter(|&at| left[at] && near(&left, at).contains(&false))
            .collect();
        let mut queued = vec![false; left.len()];
        for &at in &border {
            queued[at] = true;
        }
        let mut taking = true;
        while taking {
            taking = false;
            // The two passes take from opposite sides.
            for [first, second] in [[[0, 2, 4], [2, 4, 6]], [[0, 2, 6], [0, 4, 6]]] {
                let gone: Vec<usize> = border
                    .iter()
                    .copied()
                    .filter(|&at| {
                        let round = near(&left, at);
                        let lit = round.iter().filter(|&&lit| lit).count();
                        let starts = (0..8)
                            .filter(|&side| !round[side] && round[(side + 1) % 8])
                            .count();
                        left[at]
                            && (2..=6).contains(&lit)
                            && starts == 1
                            && !first.iter().all(|&side: &usize| round[side])
                            && !second.iter().all(|&side: &usize| round[side])
                    })
                    .collect();
                taking |= !gone.is_empty();
                for &at in &gone {
                    left[at] = false;
                }
                for &at in &gone {
                    for (across, down) in ROUND {
                        if let Some(other) = self.beside(at, across, down)
                            && left[other]
                            && !queued[other]
                        {
                            queued[other] = true;
                            border.push(other);
                        }
                    }
                }
                border.retain(|&at| left[at]);
            }
        }
        left.iter()
            .zip(&self.cells)
            .map(|(&middle, &grey)| match (middle, grey) {
                (true, _) => 255,
                (false, 0) => 0,
                (false, _) => BODY_GREY,
            })
            .collect()
    }
}

/// For each place of a line of places `step` apart, the least of `values` there or elsewhere
/// plus the square of how far off it is: the lower envelope of parabolas.
fn lower_envelope(values: &[f64], step: f64) -> Vec<f64> {
    let at = |index: usize| index as f64 * step;
    // The parabolas of the envelope, each with where it begins to be the lowest.
    let mut lowest: Vec<(usize, f64)> = Vec::new();
    for (index, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            continue;
        }
        let mut from = f64::NEG_INFINITY;
        while let Some(&(last, begins)) = lowest.last() {
            let (here, there) = (at(index), at(last));
            from =
                ((value + here * here) - (values[last] + there * there)) / (2.0 * (here - there));
            if from > begins {
                break;
            }
            lowest.pop();
            from = f64::NEG_INFINITY;
        }
        lowest.push((index, from));
    }
    let mut on = 0;
    (0..values.len())
        .map(|index| {
            while lowest
                .get(on + 1)
                .is_some_and(|&(_, begins)| begins < at(index))
            {
                on += 1;
            }
            lowest.get(on).map_or(f64::INFINITY, |&(from, _)| {
                let off = at(index) - at(from);
                values[from] + off * off
            })
        })
        .collect()
}
