// SPDX-License-Identifier: AGPL-3.0-only
//! Fitting the settings to what a form of print file holds. Where the form states one value for
//! several, distances add up, speeds take the slower one, and rests add up or take the longer
//! one. What a form has no place for at all is left out: the rests round the lift, or every rest,
//! and the movement of a printer that moves by itself. A printer that fades from the first layer on
//! gets 1 bottom layer, and its fade is as long as the bottom and transition layers together:
//! further bottom layers are lit for less than the full bottom exposure. A faintest grey below the
//! least grey a form holds as lit is raised to it, so that no lit pixel is written as dark. A time
//! of their own for supports is left out where every part of a layer gets the same time. A form
//! without transition layers gets none. A form of whole numbers gets each value rounded, half away
//! from zero, and a value above 0 stays at least one step above it; the rest before exposure is at
//! least 1 s there. A form without a light power gets full light; no one is shown the setting
//! for such a file, so nothing names it.

use std::collections::BTreeSet;

use super::form::{Holds, Moving, Resting, form_of};
use super::times::SAME_TIME_S;
use super::{FileKind, Moves, PrintSettings, TimesWay};

#[cfg(test)]
mod tests;

/// A setting of the movement of bottom or normal layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MoveSetting {
    /// The distance of the first lift.
    Lift1,
    /// The speed of the first lift.
    Lift1Speed,
    /// The distance of the second lift.
    Lift2,
    /// The speed of the second lift.
    Lift2Speed,
    /// The first speed of the way down.
    Return1Speed,
    /// The second speed of the way down.
    Return2Speed,
    /// The wait before the light goes on.
    RestBeforeExposure,
    /// The wait after the light goes off.
    RestBeforeLift,
    /// The wait at the top of the lift.
    RestAfterLift,
}

/// A setting that the file does not state as it was set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    /// The time of a normal layer.
    Exposure,
    /// The time of a bottom layer.
    BottomExposure,
    /// The time of the supports.
    SupportExposure,
    /// The number of bottom layers.
    BottomLayers,
    /// The number of transition layers.
    TransitionLayers,
    /// A setting of the movement.
    Move {
        /// Whether it is that of the bottom layers.
        bottom: bool,
        /// Which setting.
        setting: MoveSetting,
    },
    /// The faintest grey, raised to the least one the file holds.
    FaintestGrey,
}

/// Settings fitted to a form of print file.
#[derive(Debug, Clone, PartialEq)]
pub struct Narrowed {
    /// What the file states.
    pub settings: PrintSettings,
    /// What gave way, in the order of the resin's settings: bottom before normal.
    pub left_out: Vec<LeftOut>,
}

/// `settings` as the form of their file holds them.
pub fn narrowed(settings: &PrintSettings) -> Narrowed {
    narrowed_to(settings, form_of(&settings.file).holds())
}

/// Whether files of this kind state how the plate moves. Where they do not, the printer moves by
/// itself and no setting of the movement changes what is written.
pub fn states_movement(file: &FileKind) -> bool {
    form_of(file).holds().moving != Moving::Nothing
}

/// Whether files of this kind state how strong the light is. Where they do not, no setting of the
/// light power changes what is written.
pub fn states_light_power(file: &FileKind) -> bool {
    form_of(file).holds().light_power
}

/// The settings of the movement that gave way. The order is that of [`LeftOut`] values: bottom
/// layers first, then by setting.
#[derive(Default)]
struct Gone(BTreeSet<(bool, MoveSetting)>);

impl Gone {
    /// Takes note that `setting` of the bottom or the normal layers was `set` and the file states
    /// `written`. A value of 0 asks for nothing, so it cannot give way.
    fn note(&mut self, bottom: bool, setting: MoveSetting, set: f64, written: f64) {
        if set != 0.0 && set != written {
            self.0.insert((!bottom, setting));
        }
    }
}

pub(super) fn narrowed_to(settings: &PrintSettings, holds: Holds) -> Narrowed {
    let mut out = settings.clone();
    let mut gone = Gone::default();
    if !holds.second_stage {
        one_stage(&mut out.bottom, true, &mut gone);
        one_stage(&mut out.normal, false, &mut gone);
    }
    match holds.moving {
        Moving::Full => {}
        Moving::BottomLift => {
            let (bottom, normal) = (&mut out.bottom, &mut out.normal);
            let slower = bottom.down_speed_mm_s[0].min(normal.down_speed_mm_s[0]);
            for (moves, is_bottom) in [(bottom, true), (normal, false)] {
                let set = moves.down_speed_mm_s[0];
                gone.note(is_bottom, MoveSetting::Return1Speed, set, slower);
                moves.down_speed_mm_s[0] = slower;
            }
        }
        Moving::Nothing => {
            no_moves(&mut out.bottom, true, &mut gone);
            no_moves(&mut out.normal, false, &mut gone);
        }
    }
    match holds.resting {
        Resting::Each => {}
        Resting::OnePause => {
            let again =
                settings.exposures.way == TimesWay::Again && !settings.exposures.added_s.is_empty();
            one_pause(&mut out.bottom, true, again, &mut gone);
            one_pause(&mut out.normal, false, again, &mut gone);
        }
        Resting::OneBeforeExposure => {
            let longer = out
                .bottom
                .rest_before_exposure_s
                .max(out.normal.rest_before_exposure_s);
            for (moves, bottom) in [(&mut out.bottom, true), (&mut out.normal, false)] {
                let set = moves.rest_before_exposure_s;
                gone.note(bottom, MoveSetting::RestBeforeExposure, set, longer);
                moves.rest_before_exposure_s = longer;
                no_rest_round_the_lift(moves, bottom, &mut gone);
            }
        }
        Resting::Nothing => {
            for (moves, bottom) in [(&mut out.bottom, true), (&mut out.normal, false)] {
                let set = moves.rest_before_exposure_s;
                gone.note(bottom, MoveSetting::RestBeforeExposure, set, 0.0);
                moves.rest_before_exposure_s = 0.0;
                no_rest_round_the_lift(moves, bottom, &mut gone);
            }
        }
    }
    let mut left_out = Vec::new();
    if holds.whole_numbers {
        out.exposure_s = held_exposure_s(settings.exposure_s);
        if out.exposure_s != settings.exposure_s {
            left_out.push(LeftOut::Exposure);
        }
        out.bottom_exposure_s = whole(settings.bottom_exposure_s);
        if out.bottom_exposure_s != settings.bottom_exposure_s {
            left_out.push(LeftOut::BottomExposure);
        }
        for (moves, set, bottom) in [
            (&mut out.bottom, &settings.bottom, true),
            (&mut out.normal, &settings.normal, false),
        ] {
            whole_moves(moves, set, bottom, &mut gone);
        }
    }
    if !holds.light_power {
        out.light_power = 1.0;
        out.bottom_light_power = 1.0;
    }
    if settings.exposures.way == TimesWay::One
        && settings
            .support_exposure_s
            .is_some_and(|support_s| (support_s - settings.exposure_s).abs() > SAME_TIME_S)
    {
        left_out.push(LeftOut::SupportExposure);
    }
    if holds.fades_from_first {
        out.transition_layers =
            (settings.bottom_layers + settings.transition_layers).saturating_sub(1);
        out.bottom_layers = 1;
        if settings.bottom_layers != 1 {
            left_out.push(LeftOut::BottomLayers);
        }
    }
    if !holds.transitions && settings.transition_layers != 0 {
        out.transition_layers = 0;
        left_out.push(LeftOut::TransitionLayers);
    }
    left_out.extend(gone.0.into_iter().map(|(normal, setting)| LeftOut::Move {
        bottom: !normal,
        setting,
    }));
    let faintest = settings.edges.faintest_grey;
    if faintest != 0 && faintest < holds.least_grey {
        out.edges.faintest_grey = holds.least_grey;
        left_out.push(LeftOut::FaintestGrey);
    }
    Narrowed {
        settings: out,
        left_out,
    }
}

/// The exposure of a normal layer as a form of whole numbers holds it: in tenths of a second.
pub(super) fn held_exposure_s(seconds: f64) -> f64 {
    whole(seconds * 10.0) / 10.0
}

/// `value` to the nearest whole number, half away from zero, and at least 1 where it is above 0.
fn whole(value: f64) -> f64 {
    if value > 0.0 {
        value.round().max(1.0)
    } else {
        value
    }
}

/// Rounds the one stage and the rest of `moves`, whose settings as they were asked for are `set`.
fn whole_moves(moves: &mut Moves, set: &Moves, bottom: bool, gone: &mut Gone) {
    let [lift, _] = &mut moves.lift;
    for (setting, value) in [
        (MoveSetting::Lift1, &mut lift.height_mm),
        (MoveSetting::Lift1Speed, &mut lift.speed_mm_s),
        (MoveSetting::Return1Speed, &mut moves.down_speed_mm_s[0]),
    ] {
        let rounded = whole(*value);
        gone.note(bottom, setting, *value, rounded);
        *value = rounded;
    }
    // A rest of 0 is raised too, which changes what was asked for.
    moves.rest_before_exposure_s = moves.rest_before_exposure_s.round().max(1.0);
    if moves.rest_before_exposure_s != set.rest_before_exposure_s {
        gone.0.insert((!bottom, MoveSetting::RestBeforeExposure));
    }
}

/// Makes one stage of two: the whole distance at the slower speeds.
fn one_stage(moves: &mut Moves, bottom: bool, gone: &mut Gone) {
    let [first, second] = moves.lift;
    if second.height_mm <= 0.0 {
        return;
    }
    let [down, last_down] = moves.down_speed_mm_s;
    gone.note(bottom, MoveSetting::Lift2, second.height_mm, 0.0);
    gone.note(bottom, MoveSetting::Lift2Speed, second.speed_mm_s, 0.0);
    gone.note(bottom, MoveSetting::Return2Speed, last_down, 0.0);
    moves.lift[0].height_mm = first.height_mm + second.height_mm;
    moves.lift[0].speed_mm_s = first.speed_mm_s.min(second.speed_mm_s);
    moves.lift[1].height_mm = 0.0;
    moves.lift[1].speed_mm_s = 0.0;
    moves.down_speed_mm_s = [down.min(last_down), 0.0];
}

fn no_moves(moves: &mut Moves, bottom: bool, gone: &mut Gone) {
    let [first, second] = &mut moves.lift;
    let [down, last_down] = &mut moves.down_speed_mm_s;
    for (setting, value) in [
        (MoveSetting::Lift1, &mut first.height_mm),
        (MoveSetting::Lift1Speed, &mut first.speed_mm_s),
        (MoveSetting::Lift2, &mut second.height_mm),
        (MoveSetting::Lift2Speed, &mut second.speed_mm_s),
        (MoveSetting::Return1Speed, down),
        (MoveSetting::Return2Speed, last_down),
    ] {
        gone.note(bottom, setting, *value, 0.0);
        *value = 0.0;
    }
}

/// Adds the three rests into the one before exposure. Where layers are lit `again`, the settings
/// keep them apart, as the pause of a repeated row has the rests round the lift and no rest before
/// exposure. Those two are named as left out either way, as no file states them on their own.
fn one_pause(moves: &mut Moves, bottom: bool, again: bool, gone: &mut Gone) {
    let apart = *moves;
    moves.rest_before_exposure_s += moves.rest_before_lift_s + moves.rest_after_lift_s;
    no_rest_round_the_lift(moves, bottom, gone);
    if again {
        *moves = apart;
    }
}

fn no_rest_round_the_lift(moves: &mut Moves, bottom: bool, gone: &mut Gone) {
    for (setting, value) in [
        (MoveSetting::RestBeforeLift, &mut moves.rest_before_lift_s),
        (MoveSetting::RestAfterLift, &mut moves.rest_after_lift_s),
    ] {
        gone.note(bottom, setting, *value, 0.0);
        *value = 0.0;
    }
}
