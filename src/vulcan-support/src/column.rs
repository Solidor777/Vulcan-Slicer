// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! One support under each point: the head off the face, and the trunk straight down or leaning to
//! the plate.

use glam::{Vec2, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use crate::SUPPORT;
use crate::clear::{Beam, MIN_BODY_MM, clear, turns};
use crate::groups::Shape;
use crate::mesher::foot_bevel_mm;
use crate::pad::{pad_clear, pad_cut};
use crate::placed::Placed;
use crate::profile::{FLARE_DIAMETER_MM, Profiles, SupportProfile};
use crate::set::NoStand;
use crate::tree::{Landing, PadCut};

mod refit;
mod room;
pub(crate) use refit::refitted_necks;
use room::roomier;
pub(crate) use room::{moved, seat_mm};

/// The plate surface is at z = 0 in the coordinates of the description.
pub(crate) const PLATE_Z_MM: f32 = 0.0;

/// How far below the contact a downward ray starts so it misses the face the contact sits on;
/// a micrometre is under any printable feature and above float noise at plate scale.
pub(crate) const SURFACE_EPSILON_MM: f32 = 1e-3;

/// A column shorter than this is a bump, not a support. It is dropped rather than meshed
/// into a stub that turns itself inside out.
pub(crate) const MIN_PILLAR_HEIGHT_MM: f32 = 0.2;

/// How near the surface a contact is read as sitting on it, mm: a picked point lands on it to
/// within float error.
const ON_SURFACE_MM: f32 = 1e-3;

/// How far under a face a contact without a bite is moved up onto it, mm: further than a layer
/// of any resin printer, and nearer than a contact put in the air.
const ONTO_SURFACE_MM: f32 = 0.5;

/// How far a face a support stands on may lean from horizontal, degrees. Past this the
/// foot has no surface under it: the column runs down the face instead of onto it.
pub(crate) const MAX_LANDING_SLOPE_DEG: f32 = 45.0;

/// How far a face may lean and still be stood on by a support with nowhere better to go,
/// degrees: short of a wall, which a trunk would only run down.
pub(crate) const LAST_RESORT_SLOPE_DEG: f32 = 75.0;

/// Ground anything carrying a support may cover per mm it descends: 45 degrees off vertical,
/// past which a strut sags as an overhang.
pub(crate) const MAX_LEAN_PER_DROP: f32 = 1.0;

/// How far off straight down a head leaves its face square on, degrees: past it the head
/// lies over, as a strut does past 45 degrees.
const STEEPEST_SQUARE_HEAD_DEG: f32 = 45.0;

/// The most a head lying over is turned off its face's normal, degrees: behind a pin its
/// mark grows by (1 + 1/cos) / 2, 9 per cent here.
pub(crate) const MAX_HEAD_LEAN_DEG: f32 = 33.0;

/// The step between the leans an angled trunk is tried at, degrees.
const LEAN_STEP_DEG: f32 = 5.0;

/// How many ways round an angled trunk is tried.
const LEAN_DIRECTIONS: usize = 16;

/// How many points one worker stands between two looks at whether the task is cancelled.
const POINTS_AT_ONCE: usize = 16;

/// How many directions and how many reaches a pad is tried at round its trunk.
const PAD_DIRECTIONS: u32 = 8;
const PAD_REACHES: u32 = 3;

/// Where a support is to touch the model, and what it is built to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportPoint {
    /// The point of the surface, in the coordinates of the description.
    pub contact: Vec3,
    /// The group whose profile the support is built to.
    pub group: u16,
}

/// One support stood against the model: a tip on its face, a head, and a trunk under it, in the
/// coordinates of the description.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    /// Index of the point this column is for.
    pub point: usize,
    /// The group of that point.
    pub group: u16,
    /// Where the support touches the model, which is near the point asked for and not always at
    /// it: a point with no room for a head is moved along its face.
    pub contact: Vec3,
    /// Where the head ends and the trunk begins; the contact itself where there is no head.
    pub neck: Vec3,
    /// Where the trunk comes to rest, or why the support cannot stand.
    pub landing: Result<Landing, NoStand>,
}

/// The column of each of `points`, in their order.
pub fn columns(
    points: &[SupportPoint],
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    task: &TaskContext,
) -> Result<Vec<Column>, Cancelled> {
    vulcan_prof::scope!(SUPPORT, "stand");
    let chunks = task.map_chunks(points, POINTS_AT_ONCE, |chunk, points| {
        points
            .iter()
            .enumerate()
            .map(|(at, support)| {
                let point = chunk * POINTS_AT_ONCE + at;
                column(placed, point, *support, profiles.of(support.group))
            })
            .collect::<Vec<_>>()
    })?;
    Ok(chunks.concat())
}

/// The column of point `point` leaving `contact` by a head ending at `neck`.
pub(crate) fn column_at(
    placed: &Placed<'_>,
    point: usize,
    group: u16,
    (contact, neck): (Vec3, Vec3),
    profile: &SupportProfile,
) -> Column {
    Column {
        point,
        group,
        contact,
        neck,
        landing: trunk_of(placed, neck, profile),
    }
}

/// The column of point `point`, moved along its face where no head fits even turned.
fn column(
    placed: &Placed<'_>,
    point: usize,
    SupportPoint { contact, group }: SupportPoint,
    profile: &SupportProfile,
) -> Column {
    let contact = onto_surface(placed, contact, profile);
    let contact = roomier(placed, contact, profile).unwrap_or(contact);
    let head = match head_of(placed, contact, profile) {
        Ok(neck) => Some((contact, neck)),
        Err(NoHead::Blocked) => moved(placed, contact, profile).next(),
        Err(NoHead::FacesUp) => None,
    };
    let Some((contact, neck)) = head else {
        return Column {
            point,
            group,
            contact,
            neck: contact,
            landing: Err(NoStand::NoRoom),
        };
    };
    column_at(placed, point, group, (contact, neck), profile)
}

/// Where the trunk under `neck` comes to rest: straight down, or for an angled support that
/// does not reach the plate that way, leaning to it.
fn trunk_of(placed: &Placed<'_>, neck: Vec3, profile: &SupportProfile) -> Result<Landing, NoStand> {
    let straight = landing(placed, neck, profile.pillar_radius_mm(), 1, profile);
    if profile.shape != Shape::Angled || straight.is_ok_and(|landing| !landing.on_model) {
        return straight;
    }
    leaning(placed, neck, profile).map_or(straight, Ok)
}

/// The trunk from `neck` that leans to the plate by the smallest step of lean, up to the group's,
/// that is clear all the way; the first direction round from +x of those that lean alike.
fn leaning(placed: &Placed<'_>, neck: Vec3, profile: &SupportProfile) -> Option<Landing> {
    let mut landing = Landing {
        base: Vec3::new(neck.x, neck.y, PLATE_Z_MM),
        on_model: false,
        pad_offset: Vec2::ZERO,
        pad_cut: None,
        on_support: false,
        in_plate: false,
    };
    let bottom_z = profile.pillar_bottom_z(&landing);
    let drop_mm = neck.z - bottom_z;
    if drop_mm < MIN_PILLAR_HEIGHT_MM {
        return None;
    }
    let steps = (profile.lean_deg / LEAN_STEP_DEG + SURFACE_EPSILON_MM).floor() as u32;
    for step in 1..=steps {
        let lean = (step as f32 * LEAN_STEP_DEG).to_radians();
        for way in turns(LEAN_DIRECTIONS) {
            let across = way * (drop_mm * lean.tan());
            let base = landing.base + across.extend(0.0);
            let base_mm = profile
                .trunk_base_radius_mm(drop_mm / lean.cos(), 1)
                .max(profile.pillar_radius_mm());
            let body = Beam {
                from: neck,
                to: Vec3::new(base.x, base.y, bottom_z),
                from_radius_mm: profile.pillar_radius_mm(),
                to_radius_mm: base_mm,
            };
            if !stands_clear(placed, &body, profile) {
                continue;
            }
            if let Some((pad_offset, pad_cut)) = pad_offset(placed, base, base_mm, profile) {
                landing.base = base;
                landing.pad_offset = pad_offset;
                landing.pad_cut = pad_cut;
                return Some(landing);
            }
        }
    }
    None
}

/// `contact` moved down onto the underside under it when inside the model, else up onto the
/// face over it when the tip does not bite.
fn onto_surface(placed: &Placed<'_>, contact: Vec3, profile: &SupportProfile) -> Vec3 {
    if on_surface(placed, contact) {
        return contact;
    }
    // Leaving the model downwards is the one way out through a face that looks down.
    if let Some(hit) = placed
        .raycast(contact, -Vec3::Z)
        .filter(|hit| hit.normal.z < 0.0)
    {
        return hit.point;
    }
    if profile.size.tip_depth_mm > 0.0 {
        return contact;
    }
    placed
        .raycast(contact, Vec3::Z)
        .filter(|hit| hit.distance <= ONTO_SURFACE_MM && hit.normal.z < 0.0)
        .map_or(contact, |hit| hit.point)
}

/// Whether `contact` already sits on the model's surface.
fn on_surface(placed: &Placed<'_>, contact: Vec3) -> bool {
    placed
        .surface_at(contact, None, ON_SURFACE_MM, None)
        .is_some()
}

/// Where a trunk of `radius_mm` carrying `tips` dropped from `from` lands, or why it has nowhere:
/// nothing to stand on, or the model in the way.
pub(crate) fn landing(
    placed: &Placed<'_>,
    from: Vec3,
    radius_mm: f32,
    tips: usize,
    profile: &SupportProfile,
) -> Result<Landing, NoStand> {
    landing_within(
        placed,
        from,
        radius_mm,
        tips,
        profile,
        MAX_LANDING_SLOPE_DEG,
    )
}

/// [`landing`], onto a face of the model leaning no further than `steepest_deg`.
pub(crate) fn landing_within(
    placed: &Placed<'_>,
    from: Vec3,
    radius_mm: f32,
    tips: usize,
    profile: &SupportProfile,
    steepest_deg: f32,
) -> Result<Landing, NoStand> {
    // A head cut at the plate ends on it; anything under it stands nowhere.
    if (from.z - PLATE_Z_MM).abs() <= SURFACE_EPSILON_MM {
        return Ok(in_plate(from));
    }
    let below = placed.raycast(from - Vec3::Z * SURFACE_EPSILON_MM, -Vec3::Z);

    // Where the body stops being asked about: at the top of the foot on the plate, and on
    // the model at the height its rim already meets the face it stands on.
    let (landing, bottom_z, base_mm) = match below {
        Some(hit) if hit.point.z > PLATE_Z_MM => {
            if !profile.on_model {
                return Err(NoStand::NothingBelow);
            }
            // The whole beam meets the face it lands on, clearance and all, so the reach
            // that stops being asked about is measured on the beam's own width.
            let lean = lean_of(hit.normal, steepest_deg).ok_or(NoStand::NothingBelow)?;
            let end_mm = profile.foot_end_radius_mm(tips).min(radius_mm);
            if !stands_whole(placed, hit.point, hit.normal, end_mm) {
                return Err(NoStand::NothingBelow);
            }
            let touch_mm = (radius_mm + profile.size.distance_mm) * lean;
            (
                Landing::on_part(hit.point),
                hit.point.z + touch_mm + SURFACE_EPSILON_MM,
                radius_mm,
            )
        }
        _ => {
            let base = Vec3::new(from.x, from.y, PLATE_Z_MM);
            let base_mm = profile
                .trunk_base_radius_mm(from.z - PLATE_Z_MM, tips)
                .max(radius_mm);
            let (pad_offset, pad_cut) =
                pad_offset(placed, base, base_mm, profile).ok_or(NoStand::NoRoom)?;
            let landing = Landing {
                base,
                on_model: false,
                pad_offset,
                pad_cut,
                on_support: false,
                in_plate: false,
            };
            (landing, profile.pillar_bottom_z(&landing), base_mm)
        }
    };

    let height = from.z - profile.pillar_bottom_z(&landing);
    // A head shortened to the room above the foot leaves exactly the shortest pillar.
    if height < MIN_PILLAR_HEIGHT_MM - SURFACE_EPSILON_MM {
        return Err(NoStand::NoRoom);
    }
    let body = Beam {
        from,
        to: Vec3::new(from.x, from.y, bottom_z),
        from_radius_mm: radius_mm,
        to_radius_mm: base_mm,
    };
    if stands_clear(placed, &body, profile) {
        Ok(landing)
    } else {
        Err(NoStand::NoRoom)
    }
}

/// How many places round the end of a foot are asked for the face under it: every 45 degrees.
const RIM_LOOKS: usize = 8;

/// Whether the face at `base`, looking along `normal`, carries the whole end of a foot of
/// `radius_mm`. Past an edge the end would start in the air beside the model, loose until the
/// layers over it reach the face.
pub(crate) fn stands_whole(placed: &Placed<'_>, base: Vec3, normal: Vec3, radius_mm: f32) -> bool {
    let (across, along) = normal.any_orthonormal_pair();
    turns(RIM_LOOKS).all(|turn| {
        let rim = base + (across * turn.x + along * turn.y) * radius_mm;
        // As far under the face as over it, so a face that curves away still counts.
        placed
            .raycast_within(rim + normal * radius_mm, -normal, 2.0 * radius_mm)
            .is_some()
    })
}

/// A head ending on the plate at `neck`, sunk into it with no foot.
fn in_plate(neck: Vec3) -> Landing {
    Landing {
        base: Vec3::new(neck.x, neck.y, PLATE_Z_MM),
        on_model: false,
        pad_offset: Vec2::ZERO,
        pad_cut: None,
        on_support: false,
        in_plate: true,
    }
}

/// Why a support has no head at its contact.
#[derive(Debug, Clone, Copy)]
pub(crate) enum NoHead {
    /// The model is in the way of every head.
    Blocked,
    /// The face looks so nearly straight up that a trunk would come down on its own contact.
    FacesUp,
}

/// Where the head of the support at `contact` ends: one head length out along the leaned normal;
/// with no room for a head, the contact itself for a small pillar.
pub(crate) fn head_of(
    placed: &Placed<'_>,
    contact: Vec3,
    profile: &SupportProfile,
) -> Result<Vec3, NoHead> {
    match straight_neck(placed, contact, profile) {
        Err(NoHead::Blocked) if profile.size.small_pillars => Ok(contact),
        Err(NoHead::Blocked) => refitted_necks(placed, contact, profile)
            .next()
            .ok_or(NoHead::Blocked),
        found => found,
    }
}

/// The neck of a head leaving `contact` the way its face sends it, or why there is none.
fn straight_neck(
    placed: &Placed<'_>,
    contact: Vec3,
    profile: &SupportProfile,
) -> Result<Vec3, NoHead> {
    let (direction, normal) = tip_direction(placed, contact);
    let neck = neck_along_mm(contact, direction, profile.size.head_mm, profile);
    let Some(normal) = normal else {
        return Ok(neck);
    };
    if !has_head(contact, neck) || !head_clear(placed, contact, neck, normal, profile) {
        return Err(NoHead::Blocked);
    }
    if over_its_contact(contact, neck, profile) {
        return Err(NoHead::FacesUp);
    }
    Ok(neck)
}

/// Whether a head leaving `contact` off its face has room the way its face sends it.
fn has_room(placed: &Placed<'_>, contact: Vec3, profile: &SupportProfile) -> bool {
    straight_neck(placed, contact, profile).is_ok_and(|neck| has_head(contact, neck))
}

/// Whether a head rises so nearly straight up that the trunk dropped from its neck would
/// come down on its own contact.
fn over_its_contact(contact: Vec3, neck: Vec3, profile: &SupportProfile) -> bool {
    neck.z > contact.z
        && (neck - contact).truncate().length()
            < profile.pillar_radius_mm() + profile.contact_radius_mm()
}

/// Whether a support at `contact` leaves it by a head to `neck`. One without is a single strut
/// from the contact itself.
pub(crate) fn has_head(contact: Vec3, neck: Vec3) -> bool {
    contact.distance(neck) >= MIN_BODY_MM
}

/// Where a head of `length_mm` leaving `contact` along `direction` ends, shortened to leave the
/// trunk its room over the plate, or straight down into the plate where no foot fits.
fn neck_along_mm(contact: Vec3, direction: Vec3, length_mm: f32, profile: &SupportProfile) -> Vec3 {
    let drop_mm = -direction.z * length_mm;
    let room_mm = contact.z - PLATE_Z_MM - profile.footing_height_mm() - MIN_PILLAR_HEIGHT_MM;
    if room_mm <= 0.0 && contact.z - PLATE_Z_MM > SURFACE_EPSILON_MM {
        return Vec3::new(contact.x, contact.y, PLATE_Z_MM);
    }
    let room_mm = room_mm.max(0.0);
    let length_mm = if drop_mm > room_mm {
        length_mm * room_mm / drop_mm
    } else {
        length_mm
    };
    contact + direction * length_mm
}

/// Whether the head from `contact` to `neck`, its pin then widening to the pillar, meets
/// nothing once it is a hair past its seat on the face with outward normal `normal` it leaves.
fn head_clear(
    placed: &Placed<'_>,
    contact: Vec3,
    neck: Vec3,
    normal: Vec3,
    profile: &SupportProfile,
) -> bool {
    let axis = neck - contact;
    let pin_mm = pin_mm(profile.contact_radius_mm(), axis, normal);
    // The face may rise under the rim of a seated tip; the head starts past that seat.
    let seat_mm = seat_mm(placed, contact, normal, profile.contact_radius_mm()).unwrap_or(0.0)
        / axis
            .normalize_or_zero()
            .dot(normal)
            .max(MAX_HEAD_LEAN_DEG.to_radians().cos());
    let off_mm = pin_mm + seat_mm + 10.0 * SURFACE_EPSILON_MM;
    let head = Beam {
        from: contact + axis.normalize_or_zero() * off_mm.min(axis.length()),
        to: neck,
        from_radius_mm: profile.contact_radius_mm(),
        to_radius_mm: profile.pillar_radius_mm(),
    };
    clear(placed, &head)
}

/// How far a head leaving along `axis` a face with outward normal `face` runs at the contact's
/// width before it widens, mm: where that width leaves the face's plane.
pub(crate) fn pin_mm(contact_radius_mm: f32, axis: Vec3, face: Vec3) -> f32 {
    let cos = axis
        .normalize_or_zero()
        .dot(face)
        .max(MAX_HEAD_LEAN_DEG.to_radians().cos());
    contact_radius_mm * (1.0 - cos * cos).max(0.0).sqrt() / cos
}

/// How far from straight up, as the sine, a unit normal may be and still be taken as level.
const LEVEL_NOISE: f32 = 1e-4;

/// `normal`, or past [`STEEPEST_SQUARE_HEAD_DEG`] off straight down turned back towards it by at
/// most [`MAX_HEAD_LEAN_DEG`]; a normal straight up has no way down and is kept.
fn leaned(normal: Vec3) -> Vec3 {
    let down = -Vec3::Z;
    let off = normal.dot(down).clamp(-1.0, 1.0).acos();
    let lean = (off - STEEPEST_SQUARE_HEAD_DEG.to_radians()).min(MAX_HEAD_LEAN_DEG.to_radians());
    let across = down - normal * normal.dot(down);
    // Within float noise of straight up, the way down is the noise's, not the face's.
    if lean <= 0.0 || across.length() < LEVEL_NOISE {
        return normal;
    }
    let across = across.normalize();
    normal * lean.cos() + across * lean.sin()
}

/// The outward normal of the face a tip at `contact` sits on and leaves, if it sits on one.
pub(crate) fn face_normal(placed: &Placed<'_>, contact: Vec3) -> Option<Vec3> {
    tip_direction(placed, contact).1
}

/// Which way a tip leaves the surface at `contact`, and the face's outward normal: [`leaned`]
/// for a face looking down or sat on, else straight down; on an edge the lowest face wins.
fn tip_direction(placed: &Placed<'_>, contact: Vec3) -> (Vec3, Option<Vec3>) {
    let Some(found) = placed.surface_at(contact, None, f32::INFINITY, None) else {
        return (-Vec3::Z, None);
    };
    let mut normal = found.normal.as_vec3();
    let on_surface = found.distance_mm <= f64::from(ON_SURFACE_MM);
    if on_surface {
        normal = placed
            .normals_within(contact, ON_SURFACE_MM)
            .into_iter()
            .fold(
                normal,
                |lowest, other| {
                    if other.z < lowest.z { other } else { lowest }
                },
            );
    }
    if normal.z < 0.0 || on_surface {
        (leaned(normal), Some(normal))
    } else {
        (-Vec3::Z, None)
    }
}

/// Where the pad of a trunk of `radius_mm` at `base` goes and how it is cut: whole, moved aside
/// or cut back where the model stands, `None` if none fits.
fn pad_offset(
    placed: &Placed<'_>,
    base: Vec3,
    radius_mm: f32,
    profile: &SupportProfile,
) -> Option<(Vec2, Option<PadCut>)> {
    if pad_clear(placed, base, profile) {
        return Some((Vec2::ZERO, None));
    }
    let inside_mm = (FLARE_DIAMETER_MM / 2.0).max(radius_mm);
    let cut = || pad_cut(placed, base, inside_mm, profile).map(|cut| (Vec2::ZERO, Some(cut)));
    // Inside the rim the pad meets the plate on, which the bevel pulls in.
    let reach_mm = profile.base_radius_mm() - foot_bevel_mm(profile) - inside_mm;
    if reach_mm <= SURFACE_EPSILON_MM {
        return cut();
    }

    (1..=PAD_REACHES)
        .flat_map(|step| (0..PAD_DIRECTIONS).map(move |turn| (step, turn)))
        .map(|(step, turn)| {
            let angle = std::f32::consts::TAU * turn as f32 / PAD_DIRECTIONS as f32;
            Vec2::new(angle.cos(), angle.sin()) * (reach_mm * step as f32 / PAD_REACHES as f32)
        })
        .find(|offset| pad_clear(placed, base + offset.extend(0.0), profile))
        .map(|offset| (offset, None))
        .or_else(cut)
}

/// How much ground the face `normal` belongs to covers per millimetre it rises, or `None`
/// when it is too steep to stand a support on at all.
fn lean_of(normal: Vec3, steepest_deg: f32) -> Option<f32> {
    let up = normal.z;
    (up >= steepest_deg.to_radians().cos()).then(|| (1.0 - up * up).max(0.0).sqrt() / up)
}

/// Whether `body`, a trunk dropped from its joint, has the model out of its way; the sweep
/// starts below the top so a head off a steep face is not refused, that stretch bare.
pub(crate) fn stands_clear(placed: &Placed<'_>, body: &Beam, profile: &SupportProfile) -> bool {
    let axis = body.to - body.from;
    let length = axis.length();
    if length < MIN_BODY_MM {
        return true;
    }
    let under_the_head = body.from_radius_mm + profile.size.distance_mm;
    let top = Beam {
        to: body.from + axis / length * under_the_head.min(length),
        to_radius_mm: body.from_radius_mm,
        ..*body
    };
    clear(placed, &top.trimmed(10.0 * SURFACE_EPSILON_MM))
        && clear(
            placed,
            &body
                .with_clearance(profile.size.distance_mm)
                .trimmed(under_the_head),
        )
}
