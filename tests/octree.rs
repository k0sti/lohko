use atom::{Address, Link, Node, Octree, Part, Symmetry, Transform};

fn random() -> impl FnMut(u32) -> u32 {
    let mut state = 0x2545_F491u32;
    move |below| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % below
    }
}

/// Every cell down to some depth, as plain nodes.
fn cells(tree: &Octree, link: Link, depth: u8, out: &mut Vec<Node>) {
    match tree.children(link) {
        Some(children) if depth > 0 => {
            children
                .iter()
                .for_each(|c| cells(tree, *c, depth - 1, out));
        }
        _ => {
            for _ in 0..8usize.pow(depth.into()) {
                out.push(tree.node(link));
            }
        }
    }
}

const NEW: fn(usize) -> Part = |i| Part::New(i, Transform::IDENTITY);

/// Solid below x + y = 1, by hand.
fn slope(tree: &mut Octree) -> Link {
    let (solid, empty) = (Part::Known(tree.solid(1)), Part::Known(Link::EMPTY));
    let children = std::array::from_fn(|i| [solid, NEW(0), NEW(0), empty][i & 3]);
    tree.define(&[children], 0).unwrap()[0]
}

#[test]
fn equal_nodes_are_stored_once_in_any_turn() {
    let mut random = random();
    let mut tree = Octree::new(Symmetry::All);
    let leaves = [Link::EMPTY, tree.solid(1), tree.solid(2)];
    for _ in 0..300 {
        let mut make = |tree: &mut Octree| {
            let children = std::array::from_fn(|_| leaves[random(3) as usize]);
            tree.branch(children)
        };
        let below: [Link; 8] = std::array::from_fn(|_| make(&mut tree));
        let node = tree.branch(below);
        let stored = tree.len();
        for by in Transform::all() {
            let mut children = [Link::EMPTY; 8];
            for (i, child) in below.iter().enumerate() {
                children[by.octant(i as u8) as usize] = tree.turned(*child, by);
            }
            let turned = tree.branch(children);
            assert_eq!(turned, tree.turned(node, by));
            assert_eq!(tree.children(turned), Some(children));
        }
        assert_eq!(tree.len(), stored);
    }
}

#[test]
fn eight_equal_leaves_become_one() {
    let mut tree = Octree::new(Symmetry::None);
    let solid = tree.solid(3);
    assert_eq!(tree.branch([solid; 8]), solid);
    assert_eq!(tree.branch([Link::EMPTY; 8]), Link::EMPTY);
    assert_eq!(tree.len(), 2);
}

#[test]
fn edits_make_new_roots_and_can_be_undone() {
    let mut tree = Octree::new(Symmetry::Upright);
    let solid = tree.solid(1);
    let mut random = random();
    let mut root = Link::EMPTY;
    let mut history = Vec::new();
    for _ in 0..100 {
        let place = [0; 3].map(|_| random(32) as u64);
        let address = Address::from_grid(place, 5).unwrap();
        let old = tree.get(root, &address);
        history.push((address.clone(), old, root));
        root = tree.set(root, &address, solid);
        assert_eq!(tree.get(root, &address), solid);
    }
    for (address, old, before) in history.into_iter().rev() {
        root = tree.set(root, &address, old);
        assert_eq!(root, before);
    }
    assert_eq!(root, Link::EMPTY);
}

#[test]
fn a_slope_contains_itself() {
    let mut tree = Octree::new(Symmetry::All);
    let node = slope(&mut tree);
    let stored = tree.len();
    assert_eq!(stored, 3);
    // Far below, still the same node.
    let deep = Address::from_grid([(1 << 40) - 1, 1 << 40, 5], 41).unwrap();
    assert_eq!(tree.get(node, &deep), node);
    // Its own children make the same node again.
    let children = tree.children(node).unwrap();
    assert_eq!(tree.branch(children), node);
    assert_eq!(slope(&mut tree), node);
    assert_eq!(tree.len(), stored);
    // Swapping x and y, or flipping z, changes nothing.
    let swap = Transform::new([1, 0, 2], [false; 3]).unwrap();
    let flip = Transform::new([0, 1, 2], [false, false, true]).unwrap();
    assert_eq!(tree.turned(node, swap), node);
    assert_eq!(tree.turned(node, flip), node);
    // Turned a quarter around z, it is another slope with the same node.
    let quarter = Transform::new([0, 1, 2], [true, false, false]).unwrap();
    let other = tree.turned(node, quarter);
    assert_ne!(other, node);
    assert_eq!(other.index(), node.index());

    let surface = tree.surface(node).unwrap();
    assert_eq!(surface.fill(), 0.5);
    assert!(surface.is_solid());
    let normal = surface.normal().unwrap();
    let half = 0.5f64.sqrt();
    for (n, expected) in normal.iter().zip([half, half, 0.0]) {
        assert!((n - expected).abs() < 1e-9, "{normal:?}");
    }
    let point = surface.point();
    assert!((point[0] + point[1] - 1.0).abs() < 1e-9);
}

#[test]
fn planes_need_few_nodes_and_are_exact() {
    for (normal, distance, most) in [
        ([1, 1, 0], 1, 1),
        ([1, 2, 0], 2, 2),
        ([2, 3, 1], 4, 5),
        ([-3, 4, 2], 2, 8),
    ] {
        let mut tree = Octree::new(Symmetry::None);
        let node = tree.convex(&[(normal, distance)], 1);
        // Besides empty and solid.
        assert!(tree.len() - 2 <= most, "{normal:?}: {}", tree.len());
        let mut random = random();
        for _ in 0..2000 {
            let place = [0; 3].map(|_| random(1 << 12) as u64);
            let address = Address::from_grid(place, 12).unwrap();
            // Twice the middle of the cell, in cells.
            let at: i64 = (0..3)
                .map(|a| normal[a] as i64 * (2 * place[a] as i64 + 1))
                .sum();
            let above = at - ((distance as i64) << 13);
            match tree.node(tree.get(node, &address)) {
                Node::Empty => assert!(above >= 0),
                Node::Solid(_) => assert!(above <= 0),
                _ => {
                    let reach: i32 = normal.iter().map(|n| n.abs()).sum();
                    assert!(above.abs() < reach as i64);
                }
            }
        }
        let surface = tree.surface(node).unwrap();
        let length = (normal.iter().map(|n| n * n).sum::<i32>() as f64).sqrt();
        let got = surface.normal().unwrap();
        for a in 0..3 {
            assert!((got[a] - normal[a] as f64 / length).abs() < 0.01);
        }
        let p = surface.point();
        let off = (0..3).map(|a| normal[a] as f64 * p[a]).sum::<f64>() - distance as f64;
        assert!(off.abs() / length < 0.01, "{normal:?}: {off}");
    }
}

/// |x| + |y| + |z| <= 1 in a cell that spans -1 to 1.
#[test]
fn an_octahedron_is_convex() {
    let mut tree = Octree::new(Symmetry::All);
    let planes: Vec<_> = (0..8)
        .map(|i| {
            let n = [0, 1, 2].map(|a| if i >> a & 1 == 1 { 2 } else { -2 });
            (n, 1 + n.iter().sum::<i32>() / 2)
        })
        .collect();
    let node = tree.convex(&planes, 1);
    let surface = tree.surface(node).unwrap();
    assert!((surface.fill() - 1.0 / 6.0).abs() < 0.01);
    assert_eq!(surface.normal(), None);
    // Every corner cuts one plane, and it looks the same from all sides.
    for by in Transform::all() {
        let children = tree.children(node).unwrap();
        for i in 0..8 {
            let turned = tree.surface(children[by.octant(i) as usize]).unwrap();
            let straight = tree.surface(tree.turned(children[i as usize], by)).unwrap();
            assert_eq!(turned.fill(), straight.fill());
            assert_eq!(turned.normal(), straight.normal());
        }
    }
}

#[test]
fn stored_slopes_combine_into_the_same_plane() {
    let mut tree = Octree::new(Symmetry::None);
    let normal = [0.3, 1.0, -0.2];
    fn build(tree: &mut Octree, point: [f64; 3], normal: [f64; 3], depth: u8) -> Link {
        let whole = tree.plane(point, normal, 1);
        if depth == 0 || matches!(tree.node(whole), Node::Empty | Node::Solid(_)) {
            return whole;
        }
        let children = std::array::from_fn(|i| {
            let below = [0, 1, 2].map(|a| point[a] * 2.0 - (i >> a & 1) as f64);
            build(tree, below, normal, depth - 1)
        });
        tree.branch(children)
    }
    let point = [0.5, 0.45, 0.5];
    let node = build(&mut tree, point, normal, 5);
    let whole = tree.plane(point, normal, 1);
    let [a, b] = [node, whole].map(|n| tree.surface(n).unwrap());
    assert!((a.fill() - b.fill()).abs() < 0.03, "{a:?} {b:?}");
    let (n, m) = (a.normal().unwrap(), b.normal().unwrap());
    let along: f64 = (0..3).map(|i| n[i] * m[i]).sum();
    assert!(along > 0.9995, "{n:?} {m:?}");
    let off: f64 = (0..3).map(|i| m[i] * (a.point()[i] - point[i])).sum();
    assert!(off.abs() < 0.02, "{off}");
}

#[test]
fn nodes_may_contain_each_other() {
    let mut tree = Octree::new(Symmetry::None);
    let solid = Part::Known(tree.solid(4));
    let nodes = [
        std::array::from_fn(|i| if i == 0 { solid } else { NEW(1) }),
        std::array::from_fn(|i| {
            if i == 7 {
                NEW(0)
            } else {
                Part::Known(Link::EMPTY)
            }
        }),
    ];
    let links = tree.define(&nodes, 0).unwrap();
    assert_eq!(tree.children(links[0]).unwrap()[3], links[1]);
    assert_eq!(tree.children(links[1]).unwrap()[7], links[0]);
    assert!(tree.define(&[[NEW(1); 8]], 0).is_none());
    // Volumes: a = (1 + 7b) / 8 and b = a / 8.
    let fill = tree.surface(links[0]).unwrap().fill();
    assert!((fill - 8.0 / 57.0).abs() < 0.005, "{fill}");
}

#[test]
fn a_fractal_without_volume_looks_solid() {
    let mut tree = Octree::new(Symmetry::All);
    let children = std::array::from_fn(|i| {
        if [0, 3, 5, 6].contains(&i) {
            NEW(0)
        } else {
            Part::Known(Link::EMPTY)
        }
    });
    let node = tree.define(&[children], 9).unwrap()[0];
    let surface = tree.surface(node).unwrap();
    assert!(surface.is_solid());
    assert_eq!((surface.material, surface.normal()), (9, None));
    // All 24 symmetries of a tetrahedron.
    let same = Transform::all().filter(|t| tree.turned(node, *t) == node);
    assert_eq!(same.count(), 24);
}

/// Turning a tree and then looking is the same as looking and then turning.
#[test]
fn turned_trees_turn_every_cell() {
    let mut tree = Octree::new(Symmetry::All);
    let slope = slope(&mut tree);
    let solid = tree.solid(2);
    let inner = tree.branch([slope, solid, Link::EMPTY, slope, solid, slope, slope, solid]);
    let root = tree.branch([inner, slope, solid, inner, Link::EMPTY, solid, inner, slope]);
    let mut flat = Vec::new();
    cells(&tree, root, 2, &mut flat);
    assert_eq!(flat.len(), 64);
    for by in Transform::all() {
        let turned = tree.turned(root, by);
        for i in 0..64u8 {
            let path = |a, b| Address::root().child(a).unwrap().child(b).unwrap();
            let (a, b) = (i >> 3, i & 7);
            let from = tree.get(root, &path(a, b));
            let to = tree.get(turned, &path(by.octant(a), by.octant(b)));
            assert_eq!(to, tree.turned(from, by));
        }
    }
}

/// A sliver too thin to count must not turn its surroundings solid.
#[test]
fn slivers_do_not_fill_their_cell() {
    let mut tree = Octree::new(Symmetry::None);
    let sliver = tree.plane([0.5, 0.0005, 0.5], [0.0, 1.0, 0.0], 1);
    assert!(matches!(tree.node(sliver), Node::Cut(_)));
    let mut children = [Link::EMPTY; 8];
    children[0] = sliver;
    let node = tree.branch(children);
    assert!(!tree.surface(node).unwrap().is_solid());
    let solid = tree.solid(1);
    let node = tree.branch([node, solid, node, node, node, node, node, node]);
    assert!((tree.surface(node).unwrap().fill() - 0.125).abs() < 0.01);
}

#[test]
fn sweeping_keeps_only_what_is_used() {
    let mut tree = Octree::new(Symmetry::All);
    let mut random = random();
    let (slope, solid) = (slope(&mut tree), tree.solid(2));
    let mut root = tree.convex(&[([2, 3, 1], 3)], 1);
    for _ in 0..300 {
        let place = [0; 3].map(|_| random(16) as u64);
        let node = [slope, solid, Link::EMPTY][random(3) as usize];
        root = tree.set(root, &Address::from_grid(place, 4).unwrap(), node);
    }
    let mut before = Vec::new();
    cells(&tree, root, 6, &mut before);
    let look = tree.surface(root);
    let old = tree.len();
    let mut roots = [root, slope];
    tree.sweep(&mut roots);
    let [root, slope] = roots;
    assert!(tree.len() * 2 < old, "{} of {old}", tree.len());
    assert_eq!(tree.surface(root), look);
    let mut after = Vec::new();
    cells(&tree, root, 6, &mut after);
    // Links have moved, so compare what does not hold any.
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert!(a == b || matches!((a, b), (Node::Branch(_), Node::Branch(_))));
    }
    // Everything kept is still found, and nothing else is left.
    let count = tree.len();
    let children = tree.children(root).unwrap();
    assert_eq!(tree.branch(children), root);
    assert_eq!(self::slope(&mut tree), slope);
    assert_eq!(tree.len(), count);
    tree.sweep(&mut roots);
    assert_eq!(roots, [root, slope]);
    assert_eq!(tree.len(), count);
    tree.sweep(&mut []);
    assert_eq!(tree.len(), 1);
}

#[test]
fn truncated_trees_look_the_same_from_afar() {
    let mut tree = Octree::new(Symmetry::None);
    let slope = tree.convex(&[([1, 2, 0], 2)], 1);
    let solid = tree.solid(2);
    let node = tree.branch([solid, slope, solid, slope, Link::EMPTY, slope, solid, solid]);
    let short = tree.truncate(node, 2);
    let mut leaves = Vec::new();
    cells(&tree, short, 3, &mut leaves);
    assert!(leaves.iter().all(|n| !matches!(n, Node::Branch(_))));
    let [a, b] = [node, short].map(|n| tree.surface(n).unwrap());
    assert!((a.fill() - b.fill()).abs() < 0.01);
    assert_eq!(tree.truncate(solid, 0), solid);
}
