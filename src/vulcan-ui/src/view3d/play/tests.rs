// SPDX-License-Identifier: AGPL-3.0-only
use super::Motion;

#[test]
fn a_play_with_a_lower_end_starts_there_and_goes_on_after_a_pause() {
    let mut motion = Motion::default();
    motion.play(Some(true), None, 40, Some(10), 100);
    assert_eq!(motion.layer(0.0, 100), Some(10));
    assert_eq!(motion.layer(1.0, 100), Some(20));

    motion.play(Some(false), None, 20, Some(10), 100);
    motion.play(Some(true), None, 20, Some(10), 100);

    assert_eq!(motion.layer(2.0, 100), Some(20));
}
