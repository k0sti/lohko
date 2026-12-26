//! Checks of nodes at any place, region edits, rays, saving, and worlds in metres.
//! Most compare with the same thing done unit by unit.

use lohko::{
    Address, Frame, Id, Instance, Limb, Link, Model, Names, Node, Octree, Part, Paste, Pose, Ray,
    Surface, Symmetry, Transform, World,
};

use super::{Outcome, Random};

const SYMMETRIES: [Symmetry; 3] = [Symmetry::None, Symmetry::Upright, Symmetry::All];

fn random_node(tree: &mut Octree, random: &mut Random, levels: u8) -> Link {
    if levels == 0 || random.below(6) == 0 {
        let material = random.below(4) as u16;
        return if material == 0 {
            Link::EMPTY
        } else {
            tree.solid(material)
        };
    }
    let children = std::array::from_fn(|_| random_node(tree, random, levels - 1));
    tree.branch(children)
}

/// Nodes of every kind: random ones, solids that contain themselves, cut and placed ones.
fn nodes(tree: &mut Octree, random: &mut Random) -> Vec<Link> {
    let mut nodes: Vec<Link> = (0..4).map(|_| random_node(tree, random, 3)).collect();
    nodes.push(tree.solid(2));
    nodes.push(tree.convex(&[([2, 3, 1], 3)], 1));
    nodes.push(crate::scene::sierpinski(tree));
    nodes.push(tree.plane([0.5, 0.4, 0.5], [0.3, 1.0, 0.2], 3));
    let placed = tree.window(nodes[0], 3, [3, -1, 1], 3).unwrap();
    nodes.push(placed);
    nodes
}

/// The unit at `place` of a node `2^size` units wide. Outside it is empty.
fn unit(tree: &mut Octree, link: Link, size: u8, place: [i64; 3]) -> Link {
    if place.iter().any(|v| *v < 0 || *v >= 1 << size) {
        return Link::EMPTY;
    }
    let mut link = link;
    for level in (0..size).rev() {
        let octant = (0..3).map(|a| (place[a] >> level & 1) << a).sum::<i64>();
        link = tree.split(link)[octant as usize];
    }
    link
}

fn units(size: u8) -> impl Iterator<Item = [i64; 3]> {
    let n = 1i64 << size;
    (0..n * n * n).map(move |i| [i % n, i / n % n, i / n / n])
}

fn sub(a: [i64; 3], b: [i64; 3]) -> [i64; 3] {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn anywhere(random: &mut Random, low: i64, high: i64) -> [i64; 3] {
    [0; 3].map(|_| low + random.below((high - low) as u32) as i64)
}

pub fn placed_exactly() -> Outcome {
    let mut random = Random::default();
    let mut compared = 0;
    for symmetry in SYMMETRIES {
        let mut tree = Octree::new(symmetry);
        let nodes = nodes(&mut tree, &mut random);
        for round in 0..270 {
            let node = nodes[round % nodes.len()];
            let (size, cell) = (random.below(5) as u8, random.below(4) as u8);
            let at = anywhere(&mut random, -(1 << size), (1 << cell) + 1);
            let shown = tree.window(node, size, at, cell).unwrap();
            for place in units(cell) {
                let there = unit(&mut tree, shown, cell, place);
                let own = unit(&mut tree, node, size, sub(place, at));
                equal!(there, own);
                compared += 1;
            }
        }
    }
    Ok(format!("{compared} units in 810 placements are the same"))
}

pub fn placed_like_others() -> Outcome {
    let mut random = Random::default();
    let (mut turned, mut aligned, mut worst) = (0, 0, 0.0f64);
    for symmetry in SYMMETRIES {
        let mut tree = Octree::new(symmetry);
        let nodes = nodes(&mut tree, &mut random);
        for &node in &nodes {
            // What lies on the grid is an ordinary child.
            for octant in 0..8 {
                let at = [0, 1, 2].map(|a| -(octant >> a & 1) * 4);
                let child = tree.split(node)[octant as usize];
                equal!(tree.window(node, 3, at, 2), Some(child));
                aligned += 1;
            }
            // The same place counted in smaller units is the same cell.
            let at = anywhere(&mut random, -7, 7);
            for finer in 1..5 {
                let to = at.map(|v| v << finer);
                let same = tree.window(node, 3 + finer, to, 3 + finer);
                equal!(same, tree.window(node, 3, at, 3));
            }
            let placed = tree.window(node, 3, at, 3).unwrap();
            for by in Transform::all() {
                // Turning the cell turns the place too.
                let to = [0, 1, 2].map(|a| {
                    let from = by.axes().iter().position(|t| *t == a as u8).unwrap();
                    if by.flips()[a] { -at[from] } else { at[from] }
                });
                let inner = tree.turned(node, by);
                let other = tree.window(inner, 3, to, 3).unwrap();
                let this = tree.turned(placed, by);
                for place in units(2) {
                    let place = place.map(|v| v * 2);
                    let (a, b) = (
                        unit(&mut tree, this, 3, place),
                        unit(&mut tree, other, 3, place),
                    );
                    if symmetry == Symmetry::All {
                        equal!(a, b);
                    }
                    // In other octrees equal nodes may be missed when turned.
                    equal!(tree.material(a), tree.material(b));
                    equal!(tree.surface(a), tree.surface(b));
                }
                if symmetry == Symmetry::All {
                    equal!(this, other);
                }
                turned += 1;
            }
            // It looks as it does when worked out.
            let open = tree.open(placed, 3);
            if tree.material(open).is_some() {
                let fill = |l| tree.surface(l).map_or(1.0, |s| s.fill());
                worst = worst.max((fill(placed) - fill(open)).abs());
            }
        }
    }
    ensure!(worst < 0.2, "a placed node looks {worst} fuller or emptier");
    Ok(format!(
        "{aligned} aligned, {turned} turned; fill at most {worst:.3} off before it is opened"
    ))
}

pub fn pasting() -> Outcome {
    let mut random = Random::default();
    let mut compared = 0;
    for symmetry in SYMMETRIES {
        let mut tree = Octree::new(symmetry);
        let nodes = nodes(&mut tree, &mut random);
        for round in 0..180 {
            let (node, size) = (nodes[round % nodes.len()], random.below(5) as u8);
            let at = anywhere(&mut random, -8, 16);
            let root = nodes[random.below(4) as usize];
            let how = [Paste::Replace, Paste::Add { detail: 0 }][round / 9 % 2];
            let new = tree.paste(root, 4, node, size, at, how).unwrap();
            let low = anywhere(&mut random, -2, 12);
            let high = low.map(|v| v + 1 + random.below(8) as i64);
            let filled = tree.fill_box(new, 4, low, high, nodes[5]).unwrap();
            let painted = tree.paint_box(new, 4, low, high, 9).unwrap();
            for place in units(4) {
                let old = unit(&mut tree, root, 4, place);
                let own = sub(place, at);
                let over = own.iter().all(|v| *v >= 0 && *v < 1 << size);
                let copy = unit(&mut tree, node, size, own);
                let now = unit(&mut tree, new, 4, place);
                let fill = |l| match tree.node(l) {
                    Node::Empty => 0.0,
                    _ => tree.surface(l).map_or(1.0, |s| s.fill()),
                };
                let expected = match how {
                    _ if !over => old,
                    Paste::Replace => copy,
                    _ if copy == Link::EMPTY => old,
                    _ if matches!(tree.node(copy), Node::Solid(_)) => copy,
                    _ if fill(old) > fill(copy) => old,
                    _ => copy,
                };
                equal!(now, expected);
                let inside = (0..3).all(|a| place[a] >= low[a] && place[a] < high[a]);
                let there = unit(&mut tree, filled, 4, place);
                equal!(there, if inside { nodes[5] } else { now });
                let there = unit(&mut tree, painted, 4, place);
                if inside {
                    let painted = tree.material(there);
                    equal!(painted, tree.material(now).map(|_| 9));
                    equal!(
                        tree.surface(there).map(|s| s.point()),
                        tree.surface(now).map(|s| s.point())
                    );
                } else {
                    equal!(there, now);
                }
                compared += 1;
            }
        }
    }
    Ok(format!(
        "{compared} units after 540 pastes, fills and paints"
    ))
}

pub fn small_and_far() -> Outcome {
    // A slope of one node, off the grid by the smallest unit of a world of 2^30.
    let mut tree = Octree::new(Symmetry::Upright);
    let slope = tree.convex(&[([1, 1, 0], 1)], 1);
    let before = tree.len();
    let at = [(1 << 29) + 1, (1 << 28) + 3, 5];
    let root = tree
        .paste(Link::EMPTY, 30, slope, 7, at, Paste::Replace)
        .unwrap();
    let added = tree.len() - before;
    ensure!(added < 200, "{added} nodes for one placement");
    let place = [at[0] + 20, at[1] + 107, at[2] + 9];
    equal!(unit(&mut tree, root, 30, place), slope);
    ensure!(tree.window(slope, 61, [0; 3], 3).is_none());
    ensure!(tree.window(slope, 3, [i64::MAX; 3], 3).is_none());
    // Dropping keeps what placed nodes show.
    let kept = &mut [root];
    tree.sweep(kept);
    let links = tree.len();
    let [root] = *kept;
    let slope = tree.convex(&[([1, 1, 0], 1)], 1);
    equal!(unit(&mut tree, root, 30, place), slope);
    Ok(format!(
        "{added} nodes to place a slope in a world of 2^30 units, {links} after a sweep"
    ))
}

pub fn neighbours_and_rays() -> Outcome {
    let mut random = Random::default();
    for _ in 0..200 {
        let place = random.place(32);
        let side = random.below(6) as u8;
        let mut to = place.map(|v| v as i64);
        to[side as usize / 2] += if side % 2 == 1 { 1 } else { -1 };
        let inside = to.iter().all(|v| (0..32).contains(v));
        let expected = inside.then(|| Address::from_grid(to.map(|v| v as u64), 5).unwrap());
        equal!(
            Address::from_grid(place, 5).unwrap().neighbour(side),
            expected
        );
    }
    let mut tree = Octree::new(Symmetry::All);
    let mut hits = 0;
    for round in 0..600 {
        let node = random_node(&mut tree, &mut random, 3);
        // Half of them through placed nodes.
        let at = anywhere(&mut random, -3, 4);
        let root = if round % 2 == 0 {
            node
        } else {
            tree.window(node, 3, at, 3).unwrap()
        };
        // From anywhere around, or inside, toward a point in the cube.
        let mut number = |low: f64, size: f64| low + size * random.below(4001) as f64 / 4001.5;
        let origin = [0; 3].map(|_| number(-1.0, 3.0));
        let target = [0; 3].map(|_| number(0.0002, 1.0));
        let ray = Ray {
            origin,
            direction: [0, 1, 2].map(|a| target[a] - origin[a]),
        };
        // The nearest of all solid units.
        let mut nearest = f64::INFINITY;
        for place in units(3) {
            if unit(&mut tree, root, 3, place) == Link::EMPTY {
                continue;
            }
            let (mut from, mut to) = (0.0f64, f64::INFINITY);
            for (a, corner) in place.iter().enumerate() {
                let side = |s: i64| ((corner + s) as f64 / 8.0 - ray.origin[a]) / ray.direction[a];
                from = from.max(side(0).min(side(1)));
                to = to.min(side(0).max(side(1)));
            }
            if from < to {
                nearest = nearest.min(from);
            }
        }
        match tree.cast(root, ray, 3) {
            Some(hit) => {
                ensure!(
                    (hit.distance - nearest).abs() < 1e-9,
                    "{} not {nearest}",
                    hit.distance
                );
                hits += 1;
            }
            None => {
                ensure!(nearest == f64::INFINITY, "missed at {nearest}");
            }
        }
    }
    let slope = tree.convex(&[([1, 1, 0], 1)], 1);
    let down = Ray {
        origin: [0.3, 2.0, 0.6],
        direction: [0.0, -1.0, 0.0],
    };
    let hit = tree.cast(slope, down, 20).ok_or("went through a slope")?;
    ensure!((hit.distance - 1.3).abs() < 1e-5, "{}", hit.distance);
    Ok(format!(
        "{hits} of 600 rays hit, all where the nearest solid is"
    ))
}

/// Not for real use, where names must be hard to forge.
fn hash(bytes: &[u8]) -> Id {
    let mut id = [0; 32];
    for (i, part) in id.chunks_mut(8).enumerate() {
        let start = 0xcbf2_9ce4_8422_2325 ^ i as u64;
        let mix = |h: u64, b: &u8| (h.rotate_left(5) ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        part.copy_from_slice(&bytes.iter().fold(start, mix).to_le_bytes());
    }
    id
}

/// Several kinds of nodes in one, made after `extra` others.
fn sample(tree: &mut Octree, extra: u32) -> Link {
    let mut other = Random::default();
    // Which way symmetric nodes are stored depends on what came first.
    for material in if extra > 0 { [3, 2, 1] } else { [1, 2, 3] } {
        tree.solid(material);
    }
    for _ in 0..extra {
        random_node(tree, &mut other, 2);
        tree.solid(100 + other.below(50) as u16);
    }
    let mut random = Random(77);
    let nodes = nodes(tree, &mut random);
    // Layers of two materials, turned in different ways.
    let [low, high] = [1, 3].map(|m| tree.solid(m));
    let layers = tree.branch([low, low, high, high, low, low, high, high]);
    let turns: Vec<_> = Transform::all().collect();
    let turned: [Link; 8] = std::array::from_fn(|i| tree.turned(layers, turns[i * 5]));
    let layers = tree.branch(turned);
    let ground = tree.branch(std::array::from_fn(
        |i| if i == 4 { layers } else { nodes[i] },
    ));
    let root = tree.branch([
        ground, nodes[5], nodes[6], ground, nodes[8], nodes[1], nodes[2], nodes[7],
    ]);
    tree.paste(root, 5, nodes[5], 3, [9, 14, 3], Paste::Replace)
        .unwrap()
}

pub fn names() -> Outcome {
    let mut count = 0;
    for symmetry in SYMMETRIES {
        let (mut one, mut two) = (Octree::new(symmetry), Octree::new(symmetry));
        let (a, b) = (sample(&mut one, 0), sample(&mut two, 40));
        let (mut of_one, mut of_two) = (Names::default(), Names::default());
        for by in Transform::all() {
            let (a, b) = (one.turned(a, by), two.turned(b, by));
            equal!(of_one.name(&one, a, &hash), of_two.name(&two, b, &hash));
            count += 1;
        }
        let kept = &mut [b];
        two.sweep(kept);
        let again = of_two.name(&two, kept[0], &hash);
        equal!(again, of_one.name(&one, a, &hash));
        let other = one.set(a, &Address::from_grid([3, 1, 2], 3).unwrap(), Link::EMPTY);
        ensure!(of_one.name(&one, other, &hash).id != again.id);
    }
    // Small patterns, many of them symmetric in some way, turned at random. Which way
    // they are stored depends on the order of the materials.
    for symmetry in SYMMETRIES {
        let mut of_all = Vec::new();
        for order in [[1, 2, 3], [3, 1, 2], [2, 3, 1]] {
            let mut tree = Octree::new(symmetry);
            let solids = order.map(|m| (m, tree.solid(m)));
            let (mut random, mut names, mut ids) = (Random(5), Names::default(), Vec::new());
            for _ in 0..60 {
                let children = std::array::from_fn(|_| {
                    let pattern = std::array::from_fn(|_| {
                        let material = [1, 1, 1, 2, 2, 3][random.below(6) as usize];
                        solids.iter().find(|s| s.0 == material).unwrap().1
                    });
                    tree.branch(pattern)
                });
                let node = tree.branch(children);
                ids.push(names.name(&tree, node, &hash));
            }
            of_all.push(ids);
        }
        ensure!(of_all.iter().all(|ids| *ids == of_all[0]));
        count += 60;
    }
    // Two nodes that lead to each other, listed either way around.
    let mut tree = Octree::new(Symmetry::Upright);
    let solid = Part::Known(tree.solid(1));
    let new = |i| Part::New(i, Transform::IDENTITY);
    let none = Part::Known(Link::EMPTY);
    let pair = |a, b| {
        [
            std::array::from_fn(|i| [solid, new(b), new(b), none][i & 3]),
            std::array::from_fn(|i| [solid, new(a), none, none][i & 3]),
        ]
    };
    let first = tree.define(&pair(0, 1), 0).unwrap();
    let [x, y] = pair(1, 0);
    let second = tree.define(&[y, x], 0).unwrap();
    let mut names = Names::default();
    equal!(
        names.name(&tree, first[0], &hash),
        names.name(&tree, second[1], &hash)
    );
    Ok(format!(
        "{count} names agree between octrees made in different orders"
    ))
}

/// The same but for rounding, which depends on the way a node was first made.
fn alike(a: Option<Surface>, b: Option<Surface>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a == b;
    };
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.02);
    let normals = [a, b].map(|s| s.normal().unwrap_or([0.0; 3]));
    near(a.point(), b.point()) && near(normals[0], normals[1]) && a.fill() == b.fill()
}

pub fn saving() -> Outcome {
    let (mut sizes, mut missing) = (Vec::new(), 0);
    for symmetry in SYMMETRIES {
        let mut tree = Octree::new(symmetry);
        let root = sample(&mut tree, 0);
        let mut names = Names::default();
        let name = names.name(&tree, root, &hash);
        let whole = tree.save(&[root], 64, &mut names, &hash);
        sizes.push(whole.len());

        let mut other = Octree::new(symmetry);
        let loaded = other.load(&whole).map_err(|_| "a whole pack is broken")?[0];
        let mut of_other = Names::default();
        equal!(of_other.name(&other, loaded, &hash), name);
        ensure!(other.missing(loaded).is_empty());

        // A part, which is named as the whole. The rest comes one by one.
        let edit = |tree: &mut Octree, root| {
            let post = tree.solid(7);
            let root = tree
                .paste(root, 5, post, 1, [21, 3, 11], Paste::Replace)
                .unwrap();
            tree.fill_box(root, 5, [2, 2, 2], [5, 9, 4], Link::EMPTY)
                .unwrap()
        };
        let mut far = Octree::new(symmetry);
        let part = tree.save(&[root], 1, &mut names, &hash);
        let mut near = far.load(&part).map_err(|_| "a part is broken")?[0];
        let mut of_far = Names::default();
        equal!(of_far.name(&far, near, &hash), name);
        // What is left out looks as it is.
        for place in units(2) {
            let address = Address::from_grid(place.map(|v| v as u64), 1);
            let Some(address) = address else { continue };
            let (a, b) = (tree.get(root, &address), far.get(near, &address));
            ensure!(
                alike(tree.surface(a), far.surface(b)),
                "{address:?} looks different"
            );
            equal!(tree.material(a), far.material(b));
        }
        let mut edited = edit(&mut far, near);
        // Every node of the whole by its name, to ask for.
        let mut stored = std::collections::HashMap::new();
        let mut open = vec![root];
        while let Some(link) = open.pop() {
            let name = names.name(&tree, link, &hash);
            // The way it was named.
            let named = tree.turned(link, name.turn.inverse());
            if stored.insert(name.id, named).is_none() {
                match tree.node(link) {
                    Node::Branch(children) => open.extend(children),
                    Node::Placed(placed) => open.push(placed.link),
                    _ => {}
                }
            }
        }
        for _ in 0..20 {
            let mut wanted = far.missing(near);
            wanted.extend(far.missing(edited));
            if wanted.is_empty() {
                break;
            }
            let mut found = std::collections::HashMap::new();
            for (id, _) in wanted {
                let link = *stored.get(&id).ok_or("asked for an unknown name")?;
                let pack = tree.save(&[link], 1, &mut names, &hash);
                let link = far.load(&pack).map_err(|_| "a node is broken")?[0];
                equal!(of_far.name(&far, link, &hash).id, id);
                found.insert(id, link);
                missing += 1;
            }
            near = far.completed(near, &mut |id| found.get(&id).copied());
            edited = far.completed(edited, &mut |id| found.get(&id).copied());
        }
        ensure!(far.missing(near).is_empty() && far.missing(edited).is_empty());
        equal!(of_far.name(&far, near, &hash), name);
        // An edit made before the rest came is the same edit.
        let expected = edit(&mut tree, root);
        for place in units(5) {
            let a = unit(&mut tree, expected, 5, place);
            let b = unit(&mut far, edited, 5, place);
            equal!(names.name(&tree, a, &hash), of_far.name(&far, b, &hash));
        }

        // Broken packs are refused or give something, but never panic.
        let mut random = Random::default();
        for pack in [&whole, &part] {
            for _ in 0..150 {
                let mut bad = pack.clone();
                let at = random.below(bad.len() as u32) as usize;
                bad[at] = random.below(256) as u8;
                let _ = Octree::new(symmetry).load(&bad);
                bad.truncate(at);
                ensure!(Octree::new(symmetry).load(&bad).is_err());
            }
        }
    }
    Ok(format!(
        "{sizes:?} bytes; {missing} nodes were asked for by name"
    ))
}

pub fn worlds() -> Outcome {
    let mut tree = Octree::new(Symmetry::Upright);
    let (stone, tuft) = (tree.solid(1), tree.solid(2));
    let mut world = World::new(Frame::centred(4, 0).ok_or("no frame")?);
    equal!(world.frame.corner(), [-8; 3]);
    let replace = Paste::Replace;
    ensure!(world.paste(&mut tree, stone, 0, 0, [3, -2, 1], replace));
    let block = |world: &World, tree: &mut Octree, point: [f64; 3]| {
        let frame = &world.frame;
        let address = frame.address(frame.at(point), frame.unit());
        address.map_or(Link::EMPTY, |a| tree.reach(world.root, &a))
    };
    // Far outside, which makes the root grow, and then finer than its unit.
    ensure!(world.paste(&mut tree, stone, 3, 0, [-300, 41, 1000], replace));
    let grown = world.frame.root();
    ensure!(world.paste(&mut tree, tuft, -3, -3, [28, -8, 9], replace));
    equal!(world.frame.unit(), -3);
    for (point, expected) in [
        ([3.9, -1.9, 1.1], stone),
        ([4.1, -1.9, 1.1], Link::EMPTY),
        ([-299.5, 41.5, 1007.9], stone),
        ([-300.1, 41.5, 1000.5], Link::EMPTY),
        ([3.55, -0.95, 1.15], tuft),
        ([3.55, -0.95, 1.3], Link::EMPTY),
    ] {
        equal!(block(&world, &mut tree, point), expected);
    }
    let down = Ray {
        origin: [3.55, 50.0, 1.15],
        direction: [0.0, -1.0, 0.0],
    };
    let hit = world.cast(&mut tree, down, -3).ok_or("missed the tuft")?;
    let (corner, size) = world.frame.place(&hit.address);
    equal!((hit.distance, hit.side), (50.875, Some(3)));
    equal!((corner, size), ([3.5, -1.0, 1.125], 0.125));

    let before = world;
    ensure!(!world.paste(&mut tree, stone, 0, 0, [i64::MAX, 0, 0], replace));
    ensure!(!world.refine(-100));
    equal!(world, before);

    // A lamp post with an arm that turns, standing askew at another scale.
    let limb = |parent, corner, level, pivot| Limb {
        name: "arm".into(),
        parent,
        link: stone,
        level,
        corner,
        pivot,
    };
    ensure!(Model::new(vec![limb(Some(0), [0.0; 3], 0, [0.0; 3])]).is_none());
    let model = Model::new(vec![
        limb(None, [0.0; 3], 1, [0.0; 3]),
        limb(Some(0), [2.0, 0.0, 0.0], 0, [2.0, 0.0, 0.0]),
    ]);
    let mut models = [model.ok_or("a fine model")?];
    let half = 0.5f64.sqrt();
    let instance = Instance {
        model: 0,
        pose: Pose {
            position: [10.0, 0.0, 0.0],
            // A quarter turn around Y: X goes to -Z.
            rotation: [0.0, half, 0.0, half],
            scale: 2.0,
        },
        // And one around Z for the arm: X goes to Y.
        joints: vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, half, half]],
    };
    // The arm spans 1 to 2 along X, 0 to 1 along Y and Z in the model.
    let ray = Ray {
        origin: [11.0, 1.0, -20.0],
        direction: [0.0, 0.0, 1.0],
    };
    let (limb, hit) = models[0]
        .cast(&mut tree, &instance, ray, -3)
        .ok_or("missed")?;
    equal!(limb, 0);
    ensure!((hit.distance - 16.0).abs() < 1e-9, "{}", hit.distance);
    let normal = hit.normal.ok_or("no normal")?;
    ensure!((normal[2] + 1.0).abs() < 1e-9, "{normal:?}");
    let arm = models[0].poses(&instance)[1].point([0.5; 3]);
    for (a, b) in arm.iter().zip([11.0, 1.0, -3.0]) {
        ensure!((a - b).abs() < 1e-9, "the arm is at {arm:?}");
    }

    World::sweep(&mut tree, std::slice::from_mut(&mut world), &mut models);
    equal!(tree.material(models[0].limbs()[1].link), Some(1));
    let mut names = Names::default();
    let bytes = world.save(&tree, 64, &mut names, &hash);
    let mut other = Octree::new(Symmetry::Upright);
    let loaded = World::load(&mut other, &bytes).map_err(|_| "a broken world")?;
    equal!(loaded.frame, world.frame);
    let found = block(&loaded, &mut other, [3.55, -0.95, 1.15]);
    equal!(other.material(found), Some(2));
    ensure!(World::load(&mut other, &bytes[..30]).is_err());
    Ok(format!(
        "grew from level 4 to {grown}, and is saved in {} bytes",
        bytes.len()
    ))
}
