//! Nodes that are copied from one octree to another.

use std::collections::HashMap;

use lohko::{Address, Octree, Symmetry};

#[test]
fn a_copy_is_the_same_and_shares_what_is_there() {
    let mut from = Octree::new(Symmetry::None);
    let slope = from.plane([0.5, 0.4, 0.5], [0.2, 1.0, 0.1], 3);
    let stone = from.solid(7);
    let mut root = slope;
    for at in [[1, 2, 3], [7, 0, 5], [4, 4, 4]] {
        root = from.set(root, &Address::from_grid(at, 3).unwrap(), stone);
    }
    let mut to = Octree::new(Symmetry::None);
    // Something else is there already, so that places differ.
    to.solid(1);
    to.solid(2);
    let copy = to.copy(&from, root, &mut HashMap::new()).unwrap();
    assert!(to.surface(copy) == from.surface(root));
    for i in 0..512u64 {
        let at = Address::from_grid([i & 7, i >> 3 & 7, i >> 6], 3).unwrap();
        let (a, b) = (from.get(root, &at), to.get(copy, &at));
        assert_eq!(from.material(a), to.material(b));
        assert!(from.surface(a) == to.surface(b));
    }
    let nodes = to.len();
    assert_eq!(to.copy(&from, root, &mut HashMap::new()), Some(copy));
    assert_eq!(to.len(), nodes);
}

#[test]
fn a_node_that_contains_itself_is_not_copied() {
    let mut from = Octree::new(Symmetry::None);
    let slope = from.convex(&[([1, 1, 0], 1)], 3);
    assert!(from.children(slope).is_some());
    let mut to = Octree::new(Symmetry::None);
    assert_eq!(to.copy(&from, slope, &mut HashMap::new()), None);
}
