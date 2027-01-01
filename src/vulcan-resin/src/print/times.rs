// SPDX-License-Identifier: AGPL-3.0-only
//! Giving parts of a layer different times: what a form of print file can do and what a print
//! asks for.

/// A way a print file gives parts of one layer different times.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TimesWay {
    /// Every layer is lit once.
    #[default]
    One,
    /// The plate moves a little and the same height is lit again with another picture.
    Again,
    /// Each layer has a second picture, lit on with the plate at rest.
    Second,
}

/// Two times no farther apart than this count as one, seconds.
pub(super) const SAME_TIME_S: f64 = 0.001;

impl TimesWay {
    /// How many different times the parts of a layer can have this way; none when any number.
    pub fn most_times(self) -> Option<usize> {
        match self {
            TimesWay::One => Some(1),
            TimesWay::Second => Some(2),
            TimesWay::Again => None,
        }
    }
}

/// Which time each part of a print gets.
#[derive(Debug, Clone, PartialEq)]
pub struct TimePlan {
    /// The different times the parts get, shortest first, seconds.
    pub times_s: Vec<f64>,
    /// For each part, the place of its time in `times_s`.
    pub ranks: Vec<u8>,
    /// The parts that cannot have their own time and get the resin's, by their place among the
    /// parts, lowest first.
    pub lost: Vec<usize>,
}

impl TimePlan {
    /// How long the first picture of a normal layer is lit, seconds: the shortest time, and 0
    /// without a part.
    pub fn base_s(&self) -> f64 {
        self.times_s.first().copied().unwrap_or(0.0)
    }

    /// The time each later picture adds, seconds: the steps between neighbouring times.
    pub fn added_s(&self) -> Vec<f64> {
        self.times_s
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .collect()
    }
}

/// The times of parts that ask for `parts_s` seconds, in a file that gives times `way` with a
/// resin whose time is `resin_s` seconds. Times within 1 ms are equal. Where the file holds fewer
/// times than are asked for, `One` gives every part the resin's, and `Second` keeps the resin's
/// and the first other one in `parts_s`.
pub fn plan_times(way: TimesWay, resin_s: f64, parts_s: &[f64]) -> TimePlan {
    let same = |a: f64, b: f64| (a - b).abs() <= SAME_TIME_S;
    let distinct = |times_s: &[f64]| {
        let mut sorted = times_s.to_vec();
        sorted.sort_by(f64::total_cmp);
        sorted.dedup_by(|next, kept| same(*next, *kept));
        sorted
    };
    let fits = way
        .most_times()
        .is_none_or(|most| distinct(parts_s).len() <= most);
    let other_s = parts_s
        .iter()
        .copied()
        .find(|&part_s| !same(part_s, resin_s));
    let keeps = |part_s: f64| match way {
        TimesWay::One => same(part_s, resin_s),
        TimesWay::Again => true,
        TimesWay::Second => {
            fits || same(part_s, resin_s) || other_s.is_some_and(|other_s| same(part_s, other_s))
        }
    };
    let mut lost = Vec::new();
    let mut given_s = Vec::with_capacity(parts_s.len());
    for (part, &part_s) in parts_s.iter().enumerate() {
        let kept = keeps(part_s);
        if !kept {
            lost.push(part);
        }
        given_s.push(if kept && way != TimesWay::One {
            part_s
        } else {
            resin_s
        });
    }
    let times_s = distinct(&given_s);
    // Each time stands at or just above the entry it counts as.
    let ranks = given_s
        .iter()
        .map(|&given_s| (times_s.partition_point(|&time_s| time_s <= given_s) - 1) as u8)
        .collect();
    TimePlan {
        times_s,
        ranks,
        lost,
    }
}

/// The exposures a print has besides that of each layer's first picture. The default is none.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Exposures {
    /// How the later pictures are lit.
    pub way: TimesWay,
    /// The time each later picture adds, seconds, one entry per picture in the order they are
    /// lit.
    pub added_s: Vec<f64>,
}

#[cfg(test)]
mod tests;
