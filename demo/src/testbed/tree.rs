//! Checks of the octree itself.

use lohko::{Address, Link, Node, Octree, Part, Symmetry, Transform};

use super::{Outcome, Random};

const NEW: fn(usize) -> Part = |i| Part::New(i, Transform::IDENTITY);
const NOTHING: Part = Part::Known(Link::EMPTY);

/// Solid below x + y = 1, by hand: two of its parts are itself.
fn slope(tree: &mut Octree) -> Link {
    let solid = Part::Known(tree.solid(1));
    let children = std::array::from_fn(|i| [solid, NEW(0), NEW(0), NOTHING][i & 3]);
    tree.define(&[children], 0).unwrap()[0]
}

/// Every cell down to some depth, as plain nodes.
fn cells(tree: &Octree, link: Link, depth: u8, out: &mut Vec<Node>) {
    match tree.children(link) {
        Some(children) if depth > 0 => {
            let below = children.iter();
            below.for_each(|c| cells(tree, *c, depth - 1, out));
        }
        _ => out.extend((0..8usize.pow(depth.into())).map(|_| tree.node(link))),
    }
}

pub fn stored_once() -> Outcome {
    let mut random = Random::default();
    let mut tree = Octree::new(Symmetry::All);
    let solid = tree.solid(1);
    equal!(tree.branch([solid; 8]), solid);
    equal!(tree.branch([Link::EMPTY; 8]), Link::EMPTY);
    let leaves = [Link::EMPTY, solid, tree.solid(2)];
    for _ in 0..200 {
        let below: [Link; 8] = std::array::from_fn(|_| {
            let children = std::array::from_fn(|_| leaves[random.below(3) as usize]);
            tree.branch(children)
        });
        let node = tree.branch(below);
        let stored = tree.len();
        for by in Transform::all() {
            let mut children = [Link::EMPTY; 8];
            for (i, child) in below.iter().enumerate() {
                children[by.octant(i as u8) as usize] = tree.turned(*child, by);
            }
            let turned = tree.branch(children);
            equal!(turned, tree.turned(node, by));
            equal!(tree.children(turned), Some(children));
        }
        equal!(tree.len(), stored);
    }
    Ok("200 random nodes in 48 turns added none".into())
}

pub fn edits() -> Outcome {
    let mut tree = Octree::new(Symmetry::Upright);
    let solid = tree.solid(1);
    let mut random = Random::default();
    let (mut root, mut history) = (Link::EMPTY, Vec::new());
    for _ in 0..100 {
        let address = Address::from_grid(random.place(32), 5).unwrap();
        let old = tree.get(root, &address);
        history.push((address.clone(), old, root));
        root = tree.set(root, &address, solid);
        equal!(tree.get(root, &address), solid);
    }
    for (address, old, before) in history.into_iter().rev() {
        root = tree.set(root, &address, old);
        equal!(root, before);
    }
    Ok("100 edits undone, each to the same root as before".into())
}

pub fn addresses() -> Outcome {
    let first = Address::root().child(5).unwrap();
    let path = Address::from_grid([2, 1, 2], 2).unwrap();
    equal!(path, first.child(2).unwrap());
    equal!((path.parent(), path.lod()), (Some(first), 2));
    ensure!(path.child(8).is_none() && Address::from_grid([4, 0, 0], 2).is_none());
    ensure!(Address::from_grid([u64::MAX; 3], 64).is_some());
    ensure!(Address::from_grid([0; 3], 65).is_none());
    Ok("up to 64 levels".into())
}

pub fn slope_in_itself() -> Outcome {
    let mut tree = Octree::new(Symmetry::All);
    let node = slope(&mut tree);
    equal!(tree.len(), 3);
    let deep = Address::from_grid([(1 << 40) - 1, 1 << 40, 5], 41).unwrap();
    equal!(tree.get(node, &deep), node);
    let children = tree.children(node).unwrap();
    equal!(tree.branch(children), node);
    equal!(slope(&mut tree), node);
    // Swapping x and y, or flipping z, changes nothing. A quarter turn does.
    for (axes, flips, same) in [
        ([1, 0, 2], [false; 3], true),
        ([0, 1, 2], [false, false, true], true),
        ([0, 1, 2], [true, false, false], false),
    ] {
        let turned = tree.turned(node, Transform::new(axes, flips).unwrap());
        equal!((turned == node, turned.index()), (same, node.index()));
    }
    let surface = tree.surface(node).unwrap();
    let (point, normal) = (surface.point(), surface.normal().unwrap());
    let half = 0.5f64.sqrt();
    ensure!(surface.fill() == 0.5 && surface.is_solid());
    ensure!((normal[0] - half).abs() + (normal[1] - half).abs() + normal[2].abs() < 1e-9);
    ensure!((point[0] + point[1] - 1.0).abs() < 1e-9);
    Ok("3 nodes with empty and solid; the same node 41 levels down".into())
}

pub fn planes() -> Outcome {
    let mut counts = Vec::new();
    for (normal, distance, most) in [
        ([1, 1, 0], 1, 1),
        ([1, 2, 0], 2, 2),
        ([2, 3, 1], 4, 5),
        ([-3, 4, 2], 2, 8),
    ] {
        let mut tree = Octree::new(Symmetry::None);
        let node = tree.convex(&[(normal, distance)], 1);
        counts.push(tree.len() - 2);
        ensure!(tree.len() - 2 <= most, "{normal:?} takes {}", tree.len());
        let mut random = Random::default();
        let along = |p: [f64; 3]| (0..3).map(|a| normal[a] as f64 * p[a]).sum::<f64>();
        let reach = along(normal.map(|n| n.signum() as f64));
        for _ in 0..2000 {
            let place = random.place(1 << 12);
            let address = Address::from_grid(place, 12).unwrap();
            // Of the middle of the cell, in half cells.
            let above = along(place.map(|v| 2.0 * v as f64 + 1.0)) - (distance << 13) as f64;
            ensure!(match tree.node(tree.get(node, &address)) {
                Node::Empty => above >= 0.0,
                Node::Solid(_) => above <= 0.0,
                _ => above.abs() < reach,
            });
        }
        let surface = tree.surface(node).unwrap();
        let length = along(normal.map(f64::from)).sqrt();
        let got = surface.normal().unwrap();
        ensure!((0..3).all(|a| (got[a] - normal[a] as f64 / length).abs() < 0.01));
        ensure!((along(surface.point()) - distance as f64).abs() / length < 0.01);
    }
    Ok(format!("slopes of 1:1 to 4:3:2 take {counts:?} nodes"))
}

pub fn shapes() -> Outcome {
    // |x| + |y| + |z| <= 1 in a cell that spans -1 to 1.
    let mut tree = Octree::new(Symmetry::All);
    let planes: [_; 8] = std::array::from_fn(|i| {
        let n = [0, 1, 2].map(|a| if i >> a & 1 == 1 { 2 } else { -2 });
        (n, 1 + n.iter().sum::<i32>() / 2)
    });
    let node = tree.convex(&planes, 1);
    let octahedron = tree.surface(node).unwrap();
    ensure!((octahedron.fill() - 1.0 / 6.0).abs() < 0.01 && octahedron.normal().is_none());

    // Two nodes in each other: a = (1 + 7b) / 8 and b = a / 8.
    let solid = Part::Known(tree.solid(4));
    let a = std::array::from_fn(|i| if i == 0 { solid } else { NEW(1) });
    let b = std::array::from_fn(|i| if i == 7 { NEW(0) } else { NOTHING });
    let links = tree.define(&[a, b], 0).unwrap();
    let fill = tree.surface(links[0]).unwrap().fill();
    ensure!((fill - 8.0 / 57.0).abs() < 0.005, "{fill}");
    ensure!(tree.define(&[[NEW(1); 8]], 0).is_none());

    // A Sierpinski tetrahedron has no volume, but is drawn, and has 24 symmetries.
    let children = std::array::from_fn(|i| {
        if [0, 3, 5, 6].contains(&i) {
            NEW(0)
        } else {
            NOTHING
        }
    });
    let node = tree.define(&[children], 9).unwrap()[0];
    let surface = tree.surface(node).unwrap();
    ensure!(surface.is_solid() && surface.material == 9 && surface.normal().is_none());
    let same = Transform::all().filter(|t| tree.turned(node, *t) == node);
    equal!(same.count(), 24);
    Ok(format!(
        "an octahedron fills {:.3} of its cell",
        octahedron.fill()
    ))
}

pub fn turns() -> Outcome {
    const SIZE: u16 = 1 << 15;
    let corner = |octant: u8| [0, 1, 2].map(|a| (octant >> a & 1) as u16 * SIZE);
    equal!(
        (Transform::all().count(), Transform::upright().count()),
        (48, 8)
    );
    equal!(Transform::all().filter(|t| t.mirrors()).count(), 24);
    let mut tree = Octree::new(Symmetry::All);
    let (slope, solid) = (slope(&mut tree), tree.solid(2));
    let inner = tree.branch([slope, solid, Link::EMPTY, slope, solid, slope, slope, solid]);
    let root = tree.branch([inner, slope, solid, inner, Link::EMPTY, solid, inner, slope]);
    for a in Transform::all() {
        equal!(Transform::new(a.axes(), a.flips()), Some(a));
        equal!(Transform::from_code(a.code()), Some(a));
        equal!(a.after(a.inverse()), Transform::IDENTITY);
        for octant in 0..8 {
            equal!(a.point(corner(octant), SIZE), corner(a.octant(octant)));
            for side in 0..6 {
                let on = |o: u8, side: u8| o >> (side / 2) & 1 == side & 1;
                equal!(on(octant, side), on(a.octant(octant), a.side(side)));
            }
        }
        for b in Transform::all() {
            let p = [1, 20, 300];
            equal!(a.after(b).point(p, SIZE), a.point(b.point(p, SIZE), SIZE));
        }
        let turned = tree.turned(root, a);
        for i in 0..64u8 {
            let path = |a, b| Address::root().child(a).unwrap().child(b).unwrap();
            let from = tree.get(root, &path(i >> 3, i & 7));
            let to = tree.get(turned, &path(a.octant(i >> 3), a.octant(i & 7)));
            equal!(to, tree.turned(from, a));
        }
    }
    ensure!(Transform::from_code(48).is_none() && Transform::new([0, 0, 1], [false; 3]).is_none());
    Ok("all 48 turns, and all pairs of them".into())
}

pub fn surfaces() -> Outcome {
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
    let mut tree = Octree::new(Symmetry::None);
    let (point, normal) = ([0.5, 0.45, 0.5], [0.3, 1.0, -0.2]);
    let node = build(&mut tree, point, normal, 5);
    let whole = tree.plane(point, normal, 1);
    let [a, b] = [node, whole].map(|n| tree.surface(n).unwrap());
    let (n, m) = (a.normal().unwrap(), b.normal().unwrap());
    let along: f64 = (0..3).map(|i| n[i] * m[i]).sum();
    let off: f64 = (0..3).map(|i| m[i] * (a.point()[i] - point[i])).sum();
    ensure!((a.fill() - b.fill()).abs() < 0.03 && along > 0.9995 && off.abs() < 0.02);

    // A sliver too thin to count must not turn its surroundings solid.
    let sliver = tree.plane([0.5, 0.0005, 0.5], [0.0, 1.0, 0.0], 1);
    ensure!(matches!(tree.node(sliver), Node::Cut(_)));
    let mut children = [Link::EMPTY; 8];
    children[0] = sliver;
    let node = tree.branch(children);
    ensure!(!tree.surface(node).unwrap().is_solid());
    Ok(format!("after 5 levels it is {:.3} cells off", off.abs()))
}

pub fn dropping() -> Outcome {
    let mut tree = Octree::new(Symmetry::All);
    let mut random = Random::default();
    let (slope, solid) = (slope(&mut tree), tree.solid(2));
    let mut root = tree.convex(&[([2, 3, 1], 3)], 1);
    for _ in 0..300 {
        let node = [slope, solid, Link::EMPTY][random.below(3) as usize];
        let address = Address::from_grid(random.place(16), 4).unwrap();
        root = tree.set(root, &address, node);
    }
    let flat = |tree: &Octree, root| {
        let mut out = Vec::new();
        cells(tree, root, 6, &mut out);
        out
    };
    let (before, look, old) = (flat(&tree, root), tree.surface(root), tree.len());
    let mut roots = [root, slope];
    tree.sweep(&mut roots);
    let [root, slope] = roots;
    let count = tree.len();
    ensure!(count * 2 < old && tree.surface(root) == look);
    // Links have moved, so compare what does not hold any.
    let after = flat(&tree, root);
    let same =
        |(a, b): (&Node, &Node)| a == b || matches!((a, b), (Node::Branch(_), Node::Branch(_)));
    ensure!(before.len() == after.len() && before.iter().zip(&after).all(same));
    let children = tree.children(root).unwrap();
    equal!(tree.branch(children), root);
    equal!(self::slope(&mut tree), slope);
    equal!(tree.len(), count);

    // Cut short, a tree looks the same from afar.
    let short = tree.truncate(root, 2);
    let mut leaves = Vec::new();
    cells(&tree, short, 3, &mut leaves);
    ensure!(!leaves.iter().any(|n| matches!(n, Node::Branch(_))));
    let [a, b] = [root, short].map(|n| tree.surface(n).unwrap().fill());
    ensure!((a - b).abs() < 0.01);
    Ok(format!("{old} nodes became {count}"))
}
