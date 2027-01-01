// SPDX-License-Identifier: AGPL-3.0-only
//! Fins in the 3D view: the two places of a fin being drawn, the handles of the chosen fins and
//! what of both is drawn over the picture.

use eframe::egui::{Painter, Pos2, Stroke};
use glam::{DVec3, Vec3};
use vulcan_cmd::Value;
use vulcan_cmd::supports::ghost::GhostAsk;
use vulcan_geom::Spot;
use vulcan_graph::{Item, ObjectId, built_in_name};
use vulcan_support::Shape;
use vulcan_support::fins::Fin;
use vulcan_support::pick::FinPart;

use super::ends::shown_ends;
use super::{Held, Pending, SLACK_PT, Sight, SupportView, Then, Tooling, held};
use crate::PanelContext;
use crate::theme::{self, Role};
use crate::view3d::SupportTool;
use crate::view3d::scene::Model;

/// The radius of the ring at the first place of a fin being drawn, in points.
const RING_PT: f32 = 6.0;

/// The radius of a handle of a chosen fin or support, in points.
pub(super) const HANDLE_PT: f32 = 5.0;

/// The first place of a fin being drawn, on a model.
#[derive(Clone, Copy)]
pub(super) struct Begun {
    pub(super) model: ObjectId,
    pub(super) spot: Spot,
}

/// A handle of a chosen fin under the pointer.
pub(super) struct OnHandle {
    /// The fin, by its index in the set.
    pub(super) fin: usize,
    pub(super) part: FinPart,
    /// Where the handle is, world millimetres.
    pub(super) at: DVec3,
}

impl Tooling {
    /// Whether a click puts an end of a fin.
    pub(super) fn draws_fins(&self) -> bool {
        self.tool == SupportTool::Add && self.shape == Shape::Fin
    }

    /// The ask for the fin from `first` to the pointer; without `first`, for a fin that begins
    /// at the pointer.
    pub(super) fn fin_ask(&self, sight: &Sight, pos: Pos2, first: Option<Spot>) -> GhostAsk {
        let ray = sight.ray(pos);
        GhostAsk::AddFin {
            first,
            from: ray.from,
            direction: ray.direction,
            type_name: self.type_name.clone(),
            cut: sight.cut_away(),
        }
    }
}

/// The places of the handles of `fin`, in the coordinates of its supports: its two ends and the
/// middle of its line, as long as it is seen from above.
fn handles(fin: &Fin) -> Vec<(FinPart, Vec3)> {
    let tops: Vec<Vec3> = fin
        .pieces
        .iter()
        .flat_map(|piece| piece.stations.iter().map(|station| station.top))
        .collect();
    let (Some(&first), Some(&last)) = (tops.first(), tops.last()) else {
        return Vec::new();
    };
    let step = |pair: &[Vec3]| pair[0].truncate().distance(pair[1].truncate());
    let mut left = tops.windows(2).map(step).sum::<f32>() / 2.0;
    let mut middle = first;
    for pair in tops.windows(2) {
        let long = step(pair);
        if long >= left && long > 0.0 {
            middle = pair[0].lerp(pair[1], left / long);
            break;
        }
        left -= long;
    }
    // The middle comes last, so that it is drawn over the ends where the handles of a short fin
    // overlap.
    vec![
        (FinPart::End(0), first),
        (FinPart::End(1), last),
        (FinPart::Middle, middle),
    ]
}

/// The handles of the fins `chosen` of `held` that the picture shows, each with the index of its
/// fin, its part, where it is in the world and where on the screen.
fn shown_handles(
    sight: &Sight,
    held: Held<'_>,
    chosen: &[usize],
) -> Vec<(usize, FinPart, DVec3, Pos2)> {
    let set = &held.supports.set;
    let all = chosen
        .iter()
        .flat_map(|&fin| handles(&set.fins[fin]).into_iter().map(move |h| (fin, h)));
    all.filter_map(|(fin, (part, top))| {
        let at = held.supports.placement.transform_point3(top.as_dvec3());
        if sight.beyond(at) > 0.0 {
            return None;
        }
        let on = sight.camera.project(at, sight.viewport())?;
        let on = sight.rect.min + eframe::egui::vec2(on.x as f32, on.y as f32);
        Some((fin, part, at, on))
    })
    .collect()
}

/// The handle of the fins `chosen` that the pointer at `pos` is on, the nearest one.
pub(super) fn handle_under(
    sight: &Sight,
    held: Held<'_>,
    chosen: &[usize],
    pos: Pos2,
) -> Option<OnHandle> {
    let reach = HANDLE_PT + SLACK_PT as f32 / 2.0;
    shown_handles(sight, held, chosen)
        .into_iter()
        .filter(|&(.., on)| on.distance(pos) <= reach)
        .min_by(|a, b| a.3.distance(pos).total_cmp(&b.3.distance(pos)))
        .map(|(fin, part, at, _)| OnHandle { fin, part, at })
}

impl SupportView {
    /// Takes the pointer at `pos` as the next place of a fin on `model`: the first one, else the
    /// one that draws it. Both are known once their ghosts are there.
    pub(super) fn draw_fin(
        &mut self,
        model: ObjectId,
        sight: &Sight,
        tooling: &Tooling,
        pos: Pos2,
    ) {
        if let Some(begun) = self.begun.filter(|begun| begun.model == model) {
            let ask = tooling.fin_ask(sight, pos, Some(begun.spot));
            self.wait(model, ask, Then::Place, pos);
        } else if let Some(Pending {
            then: Then::Begin(second),
            ..
        }) = &mut self.pending
        {
            *second = Some(Box::new((tooling.fin_ask(sight, pos, None), pos)));
        } else {
            let ask = tooling.fin_ask(sight, pos, None);
            self.wait(model, ask, Then::Begin(None), pos);
        }
    }

    /// Takes the place of `edit`, the ghost of a first click, as the first end, and asks for the
    /// fin to `second` when the second place is already known.
    pub(super) fn begin_fin(
        &mut self,
        model: ObjectId,
        edit: &Item,
        second: Option<Box<(GhostAsk, Pos2)>>,
    ) {
        let spot = edit.values.get(&built_in_name("first"));
        let Some(spot) = spot.and_then(Value::as_spot) else {
            return;
        };
        self.begun = Some(Begun { model, spot });
        if let Some(second) = second {
            let (mut ask, pos) = *second;
            if let GhostAsk::AddFin { first, .. } = &mut ask {
                *first = Some(spot);
            }
            self.wait(model, ask, Then::Place, pos);
        }
    }

    /// Whether a first place of a fin is taken or waited for.
    pub(in crate::view3d) fn drawing_fin(&self) -> bool {
        let waited = self.pending.as_ref().map(|pending| &pending.then);
        self.begun.is_some() || matches!(waited, Some(Then::Begin(_)))
    }

    /// The ring at the first place of a fin being drawn and, with `with_handles`, the handles of
    /// the chosen fins and supports.
    pub(in crate::view3d) fn paint_handles(
        &mut self,
        painter: &Painter,
        cx: &PanelContext<'_>,
        sight: Sight,
        models: &[Model],
        with_handles: bool,
    ) {
        let ctx = painter.ctx();
        let dark = Stroke::new(1.5, theme::veil(ctx, Role::Panel, 200));
        let new = theme::colour(ctx, Role::New);
        let chosen_mark = theme::colour(ctx, Role::ChosenMark);
        if let Some(begun) = self.begun
            && let Some(model) = models.iter().find(|model| model.id == begun.model)
        {
            let lift_mm = held(model).map_or(0.0, |held| held.supports.set.base.lift_mm);
            let frame = cx.evaluator().frames().end(begun.model);
            let at = frame.transform_point3(begun.spot.at) + DVec3::Z * f64::from(lift_mm);
            if let Some(on) = sight.camera.project(at, sight.viewport()) {
                let on = sight.rect.min + eframe::egui::vec2(on.x as f32, on.y as f32);
                painter.circle_stroke(on, RING_PT + 1.0, dark);
                painter.circle_stroke(on, RING_PT, Stroke::new(2.0, new));
            }
        }
        let of = cx.session().supports().model;
        let model = models.iter().find(|model| Some(model.id) == of);
        if with_handles
            && let Some(model) = model
            && let Some(held) = held(model)
        {
            let chosen = self.chosen(cx, model.id, held);
            let fins = shown_handles(&sight, held, &chosen.fins);
            let ends = shown_ends(&sight, held, &chosen.tips);
            let places = fins.into_iter().map(|(.., on)| on);
            for on in places.chain(ends.into_iter().map(|(_, on)| on)) {
                painter.circle(on, HANDLE_PT, chosen_mark, dark);
            }
        }
    }
}
