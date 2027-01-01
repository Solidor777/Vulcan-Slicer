// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

#[test]
fn times_are_sorted_and_the_printer_keeps_what_it_can() {
    let parts_s = [3.0, 2.0, 2.5];
    let planned = |way| plan_times(way, 2.0, &parts_s);
    let plan = |way, times_s: &[f64], ranks: &[u8], lost: &[usize]| TimePlan {
        way,
        times_s: times_s.to_vec(),
        ranks: ranks.to_vec(),
        lost: lost.to_vec(),
    };

    let again = planned(TimesWay::Again);
    assert_eq!(
        again,
        plan(TimesWay::Again, &[2.0, 2.5, 3.0], &[2, 0, 1], &[])
    );
    assert_eq!((again.base_s(), again.added_s()), (2.0, vec![0.5, 0.5]));
    assert_eq!(
        planned(TimesWay::Second),
        plan(TimesWay::Second, &[2.0, 3.0], &[1, 0, 0], &[2])
    );
    assert_eq!(
        planned(TimesWay::One),
        plan(TimesWay::One, &[2.0], &[0, 0, 0], &[0, 2])
    );

    // Two times are both kept, also when neither is the resin's.
    let two = plan_times(TimesWay::Second, 2.0, &[3.0, 4.0, 3.0005]);
    assert_eq!(two, plan(TimesWay::Second, &[3.0, 4.0], &[0, 1, 0], &[]));
}
