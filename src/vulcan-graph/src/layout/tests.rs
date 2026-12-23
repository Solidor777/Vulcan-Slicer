// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the automatic node placement.

use super::*;

/// The id with the number `raw`.
fn id(raw: u64) -> ObjectId {
    ObjectId::from_raw(raw).unwrap()
}

/// In a tree of twelve nodes with long names, one of them moved by hand, no node or name covers
/// another, the moved node stays, and every node stands below the one that leads to it.
#[test]
fn names_never_overlap_after_tidy() {
    let pinned = DVec2::new(100.0, 72.0);
    let nodes: Vec<LayoutNode> = (1..=12)
        .map(|n| LayoutNode {
            id: id(n),
            size: DVec2::new(40.0, 20.0),
            label_width: if n % 3 == 0 { 420.0 } else { 180.0 },
            fixed: (n == 3).then_some(pinned),
        })
        .collect();
    let wires: Vec<(ObjectId, ObjectId)> = (2..=12).map(|n| (id(n / 2), id(n))).collect();

    let placed = tidy(&nodes, &wires);

    assert_eq!(placed.len(), nodes.len());
    assert_eq!(placed[&id(3)], pinned);
    for (from, to) in &wires {
        assert!(placed[from].y < placed[to].y, "{from} is not above {to}");
    }
    for (index, a) in nodes.iter().enumerate() {
        for b in &nodes[index + 1..] {
            let (at, bt) = (placed[&a.id], placed[&b.id]);
            let apart = at.x + a.width() <= bt.x
                || bt.x + b.width() <= at.x
                || at.y + a.size.y <= bt.y
                || bt.y + b.size.y <= at.y;
            assert!(apart, "{} covers {}", a.id, b.id);
        }
    }
    assert_eq!(tidy(&nodes, &wires), placed);
}
