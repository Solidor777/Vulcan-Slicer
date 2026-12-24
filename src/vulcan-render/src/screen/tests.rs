// SPDX-License-Identifier: GPL-3.0-only
use glam::DVec2;

use super::ScreenRect;

#[test]
fn spanning_orders_the_corners() {
    assert_eq!(
        ScreenRect::spanning(DVec2::new(30.0, 20.0), DVec2::new(10.0, 50.0)),
        ScreenRect {
            min: DVec2::new(10.0, 20.0),
            max: DVec2::new(30.0, 50.0)
        }
    );
}
