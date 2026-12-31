// SPDX-License-Identifier: AGPL-3.0-only
use super::Motion;

#[test]
fn a_paused_play_with_a_lower_end_goes_on_where_it_was_paused() {
    let mut motion = Motion::default();
    motion.play(Some(true), None, 40, Some(10), 100);

    assert_eq!(motion.layer(0.0, 100), Some(40));
}
