// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::union_find` through the public API.

use lunarschem_netlist::union_find::DisjointSet;

#[test]
fn singletons_start_disconnected_and_merge_transitively() {
    let mut dsu = DisjointSet::new(5);
    assert_eq!(dsu.len(), 5);
    assert!(!dsu.is_empty());
    assert!(!dsu.connected(0, 1));
    assert!(dsu.connected(2, 2));

    assert_eq!(dsu.union(0, 1), Some(0));
    assert_eq!(dsu.union(2, 3), Some(2));
    assert_eq!(dsu.union(1, 3), Some(0));
    assert!(dsu.connected(0, 3));
    assert!(dsu.connected(1, 2));
    assert!(!dsu.connected(0, 4));
}

#[test]
fn path_halving_compresses_deep_chains_and_union_is_idempotent() {
    let mut dsu = DisjointSet::new(0);
    assert!(dsu.is_empty());

    for _ in 0..8 {
        dsu.push();
    }
    assert_eq!(dsu.len(), 8);

    for i in 0..7 {
        assert!(dsu.union(i, i + 1).is_some());
    }
    let root_before = dsu.find(7);
    assert_eq!(root_before, dsu.find(0));
    assert_eq!(dsu.union(3, 6), root_before);
    assert_eq!(dsu.find(7), root_before);
}

#[test]
fn out_of_bounds_indices_return_none_without_panicking() {
    let mut dsu = DisjointSet::new(3);
    assert_eq!(dsu.find(3), None);
    assert_eq!(dsu.union(0, 99), None);
    assert_eq!(dsu.union(99, 0), None);
    assert!(!dsu.connected(0, 3));
    assert!(!dsu.connected(3, 3));
}
