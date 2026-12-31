// SPDX-License-Identifier: AGPL-3.0-only
//! What the layer picture marks on a layer: the pixels the layer fixes changed and those of the
//! issues.

use egui::Color32;
use glam::DVec2;
use vulcan_cmd::slice::{LayerRuns, PixelRun, Run, SeenLayer};
use vulcan_cmd::{Issue, IssueKind, IssueList, LayerHeights};

use super::{Part, Turn, greys, scales};

/// What removed and added pixels are shown in.
const REMOVED: Color32 = Color32::from_rgb(230, 60, 60);
const ADDED: Color32 = Color32::from_rgb(60, 200, 90);
/// How much of its kind's colour a pixel of the chosen issue takes, and one of another.
const CHOSEN_SHARE: f32 = 0.9;
const OTHER_SHARE: f32 = 0.5;
/// The least width and depth of what an issue's mark is made of, millimetres. Places this close
/// meet every part of it.
const MARK_MM: f64 = 0.2;

/// The colour of the kind of an issue.
pub(super) fn colour_of(kind: IssueKind) -> Color32 {
    let [red, green, blue] = kind.colour().map(|channel| (channel * 255.0).round() as u8);
    Color32::from_rgb(red, green, blue)
}

/// Colours the dots of `part` under which the fixes removed or added a pixel of `seen`.
pub(super) fn repairs(dots: &mut [Color32], seen: &SeenLayer, part: Part) {
    let size = [seen.runs.width(), seen.runs.height()];
    for (pixels, colour) in [(&seen.repair.removed, REMOVED), (&seen.repair.added, ADDED)] {
        if pixels.is_empty() {
            continue;
        }
        let under = greys(&runs_of(size, pixels), part);
        for (dot, lit) in dots.iter_mut().zip(under) {
            if lit > 0 {
                *dot = colour;
            }
        }
    }
}

/// A layer of `size` pixels in which those of `pixels`, in reading order, are lit.
fn runs_of([width, height]: [u32; 2], pixels: &[PixelRun]) -> LayerRuns {
    let mut runs = Vec::with_capacity(2 * pixels.len() + 1);
    let mut at = 0;
    for pixel in pixels {
        let start = pixel.row * width + pixel.x0;
        runs.push(Run {
            length: start - at,
            grey: 0,
        });
        runs.push(Run {
            length: pixel.x1 - pixel.x0,
            grey: 255,
        });
        at = start + pixel.x1 - pixel.x0;
    }
    runs.push(Run {
        length: width * height - at,
        grey: 0,
    });
    LayerRuns::from_runs(width, height, runs.into_iter().filter(|run| run.length > 0))
}

/// The issues to mark, on a screen whose pixels are `pixel_mm` wide and deep.
#[derive(Clone, Copy)]
pub(super) struct Marks<'a> {
    pub(super) issues: &'a IssueList,
    /// The key of the chosen issue.
    pub(super) chosen: Option<&'a str>,
    pub(super) pixel_mm: [f64; 2],
    /// The layer heights of the issues and of the layer shown.
    pub(super) heights: LayerHeights,
}

impl<'a> Marks<'a> {
    fn is_chosen(&self, issue: &Issue) -> bool {
        self.chosen == Some(issue.key.as_str())
    }

    /// The issues that the shown layer `layer` shows and that are not hidden, the chosen one
    /// last, each with the layer of the issue that stands there.
    fn on(&self, layer: u32) -> Vec<(&'a Issue, u32)> {
        let mut on: Vec<(&Issue, u32)> = self
            .issues
            .issues
            .iter()
            .filter(|issue| !issue.hidden)
            .filter_map(|issue| {
                let counted = self.heights.counted(layer, issue.layers.as_ref()?)?;
                Some((issue, counted))
            })
            .collect();
        on.sort_by_key(|(issue, _)| self.is_chosen(issue));
        on
    }

    /// Whether `issue` marks the pixel at `at`, printer pixels from the top left as the plate is
    /// seen from above, of a layer of `rows` rows, when the pixel is `lit`. An island or an
    /// overhang marks what cures, a trap or a cup what stays liquid.
    fn marks(&self, issue: &Issue, layer: u32, rows: u32, at: [f64; 2], lit: bool) -> bool {
        let cured = match issue.kind {
            IssueKind::Island | IssueKind::Overhang => true,
            IssueKind::Trap | IssueKind::Cup => false,
            IssueKind::Bounds | IssueKind::Height | IssueKind::Empty => return false,
        };
        let [wide, deep] = self.pixel_mm;
        let at_mm = DVec2::new(at[0] * wide, (f64::from(rows) - at[1]) * deep);
        cured == lit && issue.holds(layer, at_mm)
    }

    /// The box round `issue` on a screen of `rows` rows: its first corner and the one opposite,
    /// printer pixels from the top left.
    pub(super) fn box_px(&self, issue: &Issue, rows: u32) -> [[f64; 2]; 2] {
        let [wide, deep] = self.pixel_mm;
        let (min, max) = (issue.around.min, issue.around.max);
        let rows = f64::from(rows);
        [
            [min.x / wide, rows - max.y / deep],
            [max.x / wide, rows - min.y / deep],
        ]
    }

    /// Mixes the colours of the issues into the dots of `part` of `seen`, whose greys are `grey`.
    pub(super) fn colour(&self, dots: &mut [Color32], grey: &[u8], seen: &SeenLayer, part: Part) {
        let rows = seen.runs.height();
        let scale = scales(part.zoom, part.tall);
        let width = part.size[0] as usize;
        for (issue, counted) in self.on(seen.index) {
            let corners = self.box_px(issue, rows);
            // The dots the box reaches into.
            let [across, down] = [0, 1].map(|axis| {
                let dot = |px: f64| (px - part.from[axis]) * scale[axis];
                let most = f64::from(part.size[axis]);
                let first = dot(corners[0][axis]).floor().clamp(0.0, most) as usize;
                first..dot(corners[1][axis]).ceil().clamp(0.0, most) as usize
            });
            let share = if self.is_chosen(issue) {
                CHOSEN_SHARE
            } else {
                OTHER_SHARE
            };
            let colour = colour_of(issue.kind);
            // A dot is lit by any cured pixel under it, so a mark of what cures is looked for all
            // over the dot, and one of what stays liquid in its middle, as a dark dot is all dark.
            let places: [u32; 2] = match issue.kind {
                IssueKind::Island | IssueKind::Overhang => [0, 1].map(|axis| {
                    (self.pixel_mm[axis] / scale[axis] / MARK_MM)
                        .ceil()
                        .max(1.0) as u32
                }),
                _ => [1; 2],
            };
            let held = |dot: [usize; 2], lit: bool| {
                (0..places[0]).any(|i| {
                    (0..places[1]).any(|j| {
                        let inside = [i, j];
                        let at = [0, 1].map(|axis| {
                            let share = (f64::from(inside[axis]) + 0.5) / f64::from(places[axis]);
                            part.from[axis] + (dot[axis] as f64 + share) / scale[axis]
                        });
                        self.marks(issue, counted, rows, at, lit)
                    })
                })
            };
            for y in down {
                for x in across.clone() {
                    let dot = y * width + x;
                    if held([x, y], grey[dot] > 0) {
                        dots[dot] = dots[dot].lerp_to_gamma(colour, share);
                    }
                }
            }
        }
    }

    /// The issue whose mark covers the pixel of `seen` that holds the place `at`, the chosen one
    /// before the others.
    pub(super) fn at(&self, seen: &SeenLayer, at: [f64; 2], mirrored: bool) -> Option<&'a Issue> {
        let pixel = at.map(f64::floor);
        let one = Part {
            from: pixel,
            zoom: 1.0,
            tall: 1.0,
            size: [1, 1],
            mirrored,
            turn: Turn::default(),
        };
        let lit = greys(&seen.runs, one)[0] > 0;
        let centre = pixel.map(|px| px + 0.5);
        self.on(seen.index)
            .into_iter()
            .rev()
            .find(|&(issue, counted)| self.marks(issue, counted, seen.runs.height(), centre, lit))
            .map(|(issue, _)| issue)
    }
}
