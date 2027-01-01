// SPDX-License-Identifier: AGPL-3.0-only
//! What the layer picture marks on a layer: the pixels the layer fixes changed and those of the
//! issues.

use egui::Color32;
use glam::DVec2;
use vulcan_cmd::slice::{LayerRuns, PixelRun, Run, SeenLayer};
use vulcan_cmd::{Issue, IssueKind, IssueList, LayerHeights, SPARE_PX};

use super::{Inks, Part, Turn, greys, scales};
use crate::theme::{contrast_ratio, readable_on};

/// How much of its kind's colour a pixel of the chosen issue takes, and one of another, where
/// that can be seen.
const CHOSEN_SHARE: f32 = 0.9;
const OTHER_SHARE: f32 = 0.5;
/// The least contrast of a mark to the pixels it covers, of the chosen issue and of another.
///
/// Source: Web Content Accessibility Guidelines 2.x, contrast of a graphical object (3) and of
/// text (4.5), which keeps the chosen one apart from the others.
const CHOSEN_CONTRAST: f64 = 4.5;
const OTHER_CONTRAST: f64 = 3.0;
/// The step in which a share is raised until its mark can be seen.
const SHARE_STEP: f32 = 0.02;
/// The least width and depth of what an issue's mark is made of, millimetres. Places this close
/// meet every part of it.
const MARK_MM: f64 = 0.2;

/// How a mark colours the dots it covers.
#[derive(Debug, Clone, Copy)]
pub(super) struct Tint {
    colour: Color32,
    /// Black or white, the one further from the pixels covered.
    far: Color32,
    /// Up to 1 the share of `colour` in a dot, past it the share of `far` in the mark.
    share: f32,
}

impl Tint {
    /// The tint towards `colour` of pixels of the colour `under`, with the share `share` or as much
    /// more of one as gives a contrast of `least` to them.
    fn new(under: Color32, colour: Color32, share: f32, least: f64) -> Tint {
        let mut tint = Tint {
            colour,
            far: readable_on(under),
            share,
        };
        while contrast_ratio(tint.on(under), under) < least {
            tint.share += SHARE_STEP;
        }
        tint
    }

    /// The colour of a marked dot whose own is `dot`.
    pub(super) fn on(self, dot: Color32) -> Color32 {
        if self.share <= 1.0 {
            dot.lerp_to_gamma(self.colour, self.share)
        } else {
            self.colour.lerp_to_gamma(self.far, self.share - 1.0)
        }
    }
}

/// Whether an issue of the kind `kind` marks cured pixels or those that stay liquid; none for a
/// kind that marks no pixel. A model out of bounds marks the cured pixels at the screen's edge.
fn marks_cured(kind: IssueKind) -> Option<bool> {
    match kind {
        IssueKind::Island | IssueKind::Overhang | IssueKind::Bounds => Some(true),
        IssueKind::Trap | IssueKind::Cup => Some(false),
        IssueKind::Height | IssueKind::Empty => None,
    }
}

/// The black or white of the pixels an issue of the kind `kind` marks, and the tint it gives them
/// with its colour `colour`; none for a kind that marks no pixel.
pub(super) fn tint(kind: IssueKind, colour: Color32, chosen: bool) -> Option<(Color32, Tint)> {
    let under = if marks_cured(kind)? {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    let (share, least) = if chosen {
        (CHOSEN_SHARE, CHOSEN_CONTRAST)
    } else {
        (OTHER_SHARE, OTHER_CONTRAST)
    };
    Some((under, Tint::new(under, colour, share, least)))
}

/// The colour of a line drawn across the layer in the colour `colour`, which can be seen on cured
/// and on uncured pixels.
pub(super) fn line_colour(colour: Color32) -> Color32 {
    let on_black = Tint::new(Color32::BLACK, colour, 1.0, OTHER_CONTRAST).on(Color32::BLACK);
    Tint::new(Color32::WHITE, on_black, 1.0, OTHER_CONTRAST).on(Color32::WHITE)
}

/// Colours the dots of `part` under which the fixes removed or added a pixel of `seen`.
pub(super) fn repairs(dots: &mut [Color32], seen: &SeenLayer, part: Part, inks: &Inks) {
    let size = [seen.runs.width(), seen.runs.height()];
    for (pixels, colour) in [
        (&seen.repair.removed, inks.removed),
        (&seen.repair.added, inks.added),
    ] {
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

/// How far a dot that a later picture lights goes towards the tint.
const LATER_SHARE: f32 = 0.6;

/// Tints the dots of `part` that a later picture of `seen` lights, alike for any number of them. A
/// dot keeps the share of its grey.
pub(super) fn later(dots: &mut [Color32], seen: &SeenLayer, part: Part, inks: &Inks) {
    let mut longer = vec![false; dots.len()];
    for picture in &seen.later {
        for (longer, lit) in longer.iter_mut().zip(greys(picture, part)) {
            *longer |= lit > 0;
        }
    }
    for (dot, longer) in dots.iter_mut().zip(longer) {
        if longer {
            *dot = dot.lerp_to_gamma(*dot * inks.longer, LATER_SHARE);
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
                // A model out of bounds is so on every layer it cures.
                let counted = match issue.kind {
                    IssueKind::Bounds => layer,
                    _ => self.heights.counted(layer, issue.layers.as_ref()?)?,
                };
                Some((issue, counted))
            })
            .collect();
        on.sort_by_key(|(issue, _)| self.is_chosen(issue));
        on
    }

    /// Whether `issue` marks the pixel at `at`, printer pixels from the top left as the plate is
    /// seen from above, of a screen of `size` pixels, when the pixel is `lit`. An island or an
    /// overhang marks what cures, a trap or a cup what stays liquid, and a model out of bounds
    /// what cures nearer the screen's edge than a model may stand.
    fn marks(&self, issue: &Issue, layer: u32, size: [u32; 2], at: [f64; 2], lit: bool) -> bool {
        let Some(cured) = marks_cured(issue.kind) else {
            return false;
        };
        let [wide, deep] = self.pixel_mm;
        let at_mm = DVec2::new(at[0] * wide, (f64::from(size[1]) - at[1]) * deep);
        let there = match issue.kind {
            IssueKind::Bounds => {
                let (min, max) = (issue.around.min, issue.around.max);
                let near_edge = [0, 1]
                    .into_iter()
                    .any(|axis| at[axis] < SPARE_PX || at[axis] > f64::from(size[axis]) - SPARE_PX);
                near_edge && at_mm.cmpge(min.truncate()).all() && at_mm.cmple(max.truncate()).all()
            }
            _ => issue.holds(layer, at_mm),
        };
        cured == lit && there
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
    pub(super) fn colour(
        &self,
        dots: &mut [Color32],
        grey: &[u8],
        seen: &SeenLayer,
        part: Part,
        inks: &Inks,
    ) {
        let size = [seen.runs.width(), seen.runs.height()];
        let rows = size[1];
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
            let colour = inks.issue(issue.kind);
            let Some((_, tint)) = tint(issue.kind, colour, self.is_chosen(issue)) else {
                continue;
            };
            // A dot is lit by any cured pixel under it, so a mark of what cures is looked for all
            // over the dot, and one of what stays liquid in its middle, as a dark dot is all dark.
            let places: [u32; 2] = match issue.kind {
                IssueKind::Island | IssueKind::Overhang | IssueKind::Bounds => [0, 1].map(|axis| {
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
                        self.marks(issue, counted, size, at, lit)
                    })
                })
            };
            for y in down {
                for x in across.clone() {
                    let dot = y * width + x;
                    if held([x, y], grey[dot] > 0) {
                        dots[dot] = tint.on(dots[dot]);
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
        let size = [seen.runs.width(), seen.runs.height()];
        self.on(seen.index)
            .into_iter()
            .rev()
            .find(|&(issue, counted)| self.marks(issue, counted, size, centre, lit))
            .map(|(issue, _)| issue)
    }
}
