// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The sizes a support is built to, as the code that stands and shapes it reads them.

use std::cmp::Ordering;

use crate::groups::{Group, Shape, SupportType};
use crate::set::{Base, Braces, Raft};
use crate::tree::Landing;

/// Diameter where the flare under a trunk meets its foot or the raft, mm.
pub const FLARE_DIAMETER_MM: f32 = 2.2;
/// Diameter of a small pillar, a thin strut between two parts of the model, mm.
pub const SMALL_DIAMETER_MM: f32 = 0.5;
/// The longest run a small pillar is built thin over, mm.
pub const SMALL_LENGTH_MM: f32 = 10.0;
/// Sides of the polygon the round parts of a support are drawn as.
pub const SIDES: u32 = 12;
/// The exponent that adds the radii of two struts into the radius of the trunk they join.
pub const TRUNK_EXPONENT: f32 = 2.5;
/// How far apart two tips may be and still be joined on one trunk, mm.
pub const JOIN_DISTANCE_MM: f32 = 12.0;
/// The longest strut between a tip and the joint under it, mm.
pub const LONGEST_STRUT_MM: f32 = 6.0;
/// Diameter of a brace, mm.
pub const BRACE_DIAMETER_MM: f32 = 0.8;
/// How far apart two trunks may be and still be braced, mm.
pub const BRACE_SPAN_MM: f32 = 12.0;
/// The rise from one level of bracing to the next, mm.
pub const BRACE_RISE_MM: f32 = 10.0;

/// How many times its own base diameter a trunk may stand tall: a slenderer column buckles on
/// the peel.
const TRUNK_SLENDERNESS: f32 = 15.0;

/// What the supports of one group are built to: the sizes of the group and what all the supports
/// of the body share.
#[derive(Debug, Clone, PartialEq)]
pub struct SupportProfile {
    /// The sizes of the group's type.
    pub size: SupportType,
    /// The way the supports go down.
    pub shape: Shape,
    /// How far an angled trunk leans from the vertical, degrees.
    pub lean_deg: f32,
    /// The slab under the feet; none where the lift leaves no room for it under the model.
    pub raft: Raft,
    /// The struts between tall trunks.
    pub braces: Braces,
    /// Whether a support may stand on the model.
    pub on_model: bool,
}

impl SupportProfile {
    /// The profile of `group` on `base`.
    pub fn of(group: &Group, base: &Base) -> SupportProfile {
        let raft = match base.raft {
            Raft::Plate { thickness_mm } | Raft::Strips { thickness_mm }
                if base.lift_mm < thickness_mm =>
            {
                Raft::None
            }
            raft => raft,
        };
        SupportProfile {
            size: group.size.clone(),
            shape: group.shape,
            lean_deg: group.lean_deg,
            raft,
            braces: base.braces,
            on_model: base.on_model,
        }
    }

    /// Radius of the tip where it touches the model, mm.
    pub fn contact_radius_mm(&self) -> f32 {
        self.size.tip_mm / 2.0
    }

    /// Radius of the end of a foot on the model under `tips` tips, mm: a tip's, or a small
    /// pillar's where one tip alone may be built as one.
    pub(crate) fn foot_end_radius_mm(&self, tips: usize) -> f32 {
        if tips == 1 && self.size.small_pillars {
            self.contact_radius_mm().max(SMALL_DIAMETER_MM / 2.0)
        } else {
            self.contact_radius_mm()
        }
    }

    /// Radius of the trunk, mm.
    pub fn pillar_radius_mm(&self) -> f32 {
        self.size.trunk_mm / 2.0
    }

    /// Radius of the foot on the plate, mm.
    pub fn base_radius_mm(&self) -> f32 {
        self.size.foot_mm / 2.0
    }

    /// How high a support standing on the plate starts, mm: the top of its foot, or of the raft
    /// that takes the foot's place.
    pub fn footing_height_mm(&self) -> f32 {
        match self.raft {
            Raft::None => self.size.foot_height_mm,
            Raft::Plate { thickness_mm } | Raft::Strips { thickness_mm } => thickness_mm,
        }
    }

    /// Height at which the wall of a fin ends, mm: the plate, or the middle of the raft.
    pub(crate) fn wall_bottom_mm(&self) -> f32 {
        match self.raft {
            Raft::None => 0.0,
            Raft::Plate { thickness_mm } | Raft::Strips { thickness_mm } => thickness_mm / 2.0,
        }
    }

    /// Height at which the trunk of a support resting on `landing` ends, mm.
    pub fn pillar_bottom_z(&self, landing: &Landing) -> f32 {
        landing.pillar_bottom_z(&self.size, self.raft)
    }

    /// Height of the lowest point of a support resting on `landing`, mm.
    pub fn bottom_z(&self, landing: &Landing) -> f32 {
        landing.bottom_z(&self.size, self.raft)
    }

    /// The radius of a trunk of radius `a` and one of radius `b` joined into one, mm.
    pub fn merged_radius_mm(&self, a: f32, b: f32) -> f32 {
        let merged = a.powf(TRUNK_EXPONENT) + b.powf(TRUNK_EXPONENT);
        merged
            .powf(1.0 / TRUNK_EXPONENT)
            .min(self.size.widest_trunk_mm / 2.0)
            .max(a.max(b))
    }

    /// Radius a trunk `height_mm` tall carrying `tips` widens to at its base, mm: as its height
    /// and load ask, within the widest the type allows and no thinner than the trunk.
    pub fn trunk_base_radius_mm(&self, height_mm: f32, tips: usize) -> f32 {
        let pillar = self.pillar_radius_mm();
        let carried = (1..tips).fold(pillar, |radius, _| self.merged_radius_mm(radius, pillar));
        let slender = height_mm.max(0.0) / TRUNK_SLENDERNESS / 2.0;
        carried
            .max(slender)
            .min(self.size.widest_trunk_mm / 2.0)
            .max(pillar)
    }
}

/// One profile per group, in group order. A support carries its group's number.
#[derive(Debug, Clone, Copy)]
pub struct Profiles<'a>(&'a [SupportProfile]);

impl<'a> Profiles<'a> {
    /// The table of `profiles`, or `None` when it has none.
    pub fn new(profiles: &'a [SupportProfile]) -> Option<Profiles<'a>> {
        (!profiles.is_empty()).then_some(Profiles(profiles))
    }

    /// The profile a support of `group` is built to; group 0's for a group past the table.
    pub fn of(&self, group: u16) -> &'a SupportProfile {
        self.0.get(usize::from(group)).unwrap_or(&self.0[0])
    }

    /// Every group in turn, as its number and its profile.
    pub(crate) fn groups(&self) -> impl Iterator<Item = (u16, &'a SupportProfile)> {
        self.0
            .iter()
            .enumerate()
            .map(|(group, profile)| (group as u16, profile))
    }

    /// `a` before `b` when its head is the heavier: the larger tip, then the wider trunk, then
    /// the lower number.
    pub(crate) fn heavier_first(&self, a: u16, b: u16) -> Ordering {
        let (one, two) = (self.of(a), self.of(b));
        two.contact_radius_mm()
            .total_cmp(&one.contact_radius_mm())
            .then_with(|| two.pillar_radius_mm().total_cmp(&one.pillar_radius_mm()))
            .then_with(|| a.cmp(&b))
    }

    /// Which of two groups a joint of their tips is built to: the one with the heavier head.
    pub(crate) fn heavier(&self, a: u16, b: u16) -> u16 {
        match self.heavier_first(a, b) {
            Ordering::Greater => b,
            Ordering::Less | Ordering::Equal => a,
        }
    }

    /// The profile the raft is built to.
    pub fn ground(&self) -> &'a SupportProfile {
        self.of(0)
    }
}
