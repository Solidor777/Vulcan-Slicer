// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for skins.

use super::*;

#[test]
fn every_pattern_keeps_to_its_depth_and_repeats() {
    let patterns = [
        Pattern::Classic,
        Pattern::Perlin,
        Pattern::Billow,
        Pattern::Ridged,
        Pattern::Cells,
        Pattern::Ripple,
    ];
    // Points scattered through a box 40 mm wide.
    let points: Vec<Vec3> = (0..10_000)
        .map(|i| {
            let share = |step: f32| (i as f32 * step).fract() - 0.5;
            Vec3::new(share(0.754_877_7), share(0.569_840_3), share(0.324_717_9)) * 40.0
        })
        .collect();
    for pattern in patterns {
        let pushed = |seed| -> Vec<f32> {
            let settings = SkinSettings {
                pattern,
                depth_mm: 0.2,
                point_mm: 0.3,
                feature_mm: 1.0,
                detail: 4,
                roughness: 0.5,
                wave_mm: 2.0,
                shift: 0.5,
                every_mm: 0.2,
                first_layer: false,
                seed,
            };
            let push = |&at| settings.push_mm(at, Vec3::ZERO, 10.0);
            points.iter().map(push).collect()
        };
        let first = pushed(1);
        let largest = first
            .iter()
            .fold(0.0_f32, |most, push| most.max(push.abs()));
        assert!(largest > 0.1 && largest <= 0.2, "{pattern:?}: {largest}");
        assert_eq!(pushed(1), first, "{pattern:?}");
        if pattern != Pattern::Ripple {
            assert_ne!(pushed(2), first, "{pattern:?}");
        }
    }
}
