// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_render::transform` through the public API.

use lunarschem_core::{Point, Rotation};
use lunarschem_render::transform::{MAX_TRANSFORM_DEPTH, Transform2d, TransformStack};

fn all_rotations() -> [Rotation; 4] {
    [
        Rotation::Deg0,
        Rotation::Deg90,
        Rotation::Deg180,
        Rotation::Deg270,
    ]
}

#[test]
fn compose_matches_sequential_application_for_all_d4_combinations() {
    let local_pt = Point::new(17.5, -23.0);
    for r1 in all_rotations() {
        for f1 in [false, true] {
            let parent = Transform2d::new(Point::new(120.0, -45.0), r1, f1);
            for r2 in all_rotations() {
                for f2 in [false, true] {
                    let child = Transform2d::new(Point::new(-30.0, 40.0), r2, f2);
                    let composed = parent.compose(child);
                    assert_eq!(
                        composed.apply_point(local_pt),
                        parent.apply_point(child.apply_point(local_pt)),
                        "mismatch for ({r1:?}, {f1}) x ({r2:?}, {f2})"
                    );
                }
            }
        }
    }
}

#[test]
fn transform_stack_enforces_depth_cap_and_preserves_root() {
    let mut stack = TransformStack::new();
    assert_eq!(stack.depth(), 0);
    assert_eq!(stack.pop(), None);

    for i in 0..MAX_TRANSFORM_DEPTH {
        assert!(
            stack.push(Transform2d::new(
                Point::new(10.0, 0.0),
                Rotation::Deg0,
                false
            )),
            "push {i} should succeed"
        );
    }
    assert_eq!(stack.depth(), MAX_TRANSFORM_DEPTH);
    assert!(!stack.push(Transform2d::identity()));
    assert_eq!(
        stack.current().apply_point(Point::new(0.0, 0.0)),
        Point::new((MAX_TRANSFORM_DEPTH as f64) * 10.0, 0.0)
    );

    for _ in 0..MAX_TRANSFORM_DEPTH {
        assert!(stack.pop().is_some());
    }
    assert_eq!(stack.depth(), 0);
    assert_eq!(stack.pop(), None);
}
