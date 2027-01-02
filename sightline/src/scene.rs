//! Codex's gorge from `viewtree`, cell for cell.

use glam::IVec3;
use lohko::{Link, Node, Octree, Symmetry};

use crate::source::Block;

pub const HEIGHT: i32 = 128;
const SEA: i32 = 19;
const ROCK: u8 = 1;
const GRASS: u8 = 4;
const SAND: u8 = 6;
const WATER: u8 = 7;
const WOOD: u8 = 8;
const SNOW: u8 = 12;
const CRYSTAL: u8 = 13;

fn random(x: i32, z: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(374761393).wrapping_add((z as u32).wrapping_mul(668265263));
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    (n ^ (n >> 16)) as f32 / u32::MAX as f32
}

fn noise(x: f32, z: f32, scale: f32) -> f32 {
    let (a, b) = (x / scale, z / scale);
    let (i, j) = (a.floor() as i32, b.floor() as i32);
    let smooth = |v: f32| v * v * (3. - 2. * v);
    let mix = |l, r, w| l + (r - l) * w;
    let u = smooth(a - i as f32);
    let row = |j| mix(random(i, j), random(i + 1, j), u);
    mix(row(j), row(j + 1), smooth(b - j as f32))
}

fn river(z: f32) -> f32 {
    120. + 10. * ((z - 148.) * 0.073).sin() + 5. * ((z - 162.) * 0.136).sin()
}

pub fn gorge() -> Block {
    let mut world = Block::new(IVec3::new(256, HEIGHT, 256));
    let mut trees = Octree::new(Symmetry::None);
    let models = [pine(&mut trees, 10, 9), pine(&mut trees, 15, 10), pine(&mut trees, 12, 11)];
    let mut forest = Vec::new();
    for iz in 0..256 {
        for ix in 0..256 {
            let (x, z) = (ix as f32, iz as f32);
            let n = |s| noise(x, z, s) - 0.5;
            let grain = n(3.) * 3.5 + n(1.3) * 1.6;
            let rough = n(12.) * 12. + n(6.) * 6. + grain;
            let d = (x - river(z)).abs();
            let bank = d - 9. - 3. * (z * 0.17).cos() + n(9.) * 6.;
            let ridge = (1. - ((z - 111. + n(23.) * 17.) / 34.).abs().powi(4)).clamp(0., 1.);
            let sides = ((d + rough - 24.) / 24.).clamp(0., 1.);
            let peaks = ((88. - z) / 74.).clamp(0., 1.);
            let height = 19. + bank.clamp(-5., 18.) * 0.50 + grain * 0.5
                + sides.max(ridge) * (31. + n(31.) * 28. + rough)
                + peaks * (26. + n(22.) * 64. + rough);
            let top = (height as i32).clamp(10, 112);
            let moss = noise(x + 54., z, 7.);
            let mut ground = 0;
            for y in 0..=top.max(SEA) {
                let h = y as f32;
                let tunnel = ((x - 116. - (z * 0.08).sin() * 5.) / 21.).powi(2)
                    + ((h - 23.) / 19.).powi(2);
                let crossing = ((z - 111. - (x * 0.09).sin() * 7.) / 11.).powi(2)
                    + ((h - 27. - (x * 0.17).sin() * 3.) / 11.).powi(2);
                let chimney = ((x - 120.) / 11.).powi(2) + ((z - 103.) / 13.).powi(2);
                let cave = (z < 149. && z > 51. && tunnel < 1. + rough * 0.034)
                    || (crossing < 1. + grain * 0.12 && x > 32.)
                    || (h > 28. && chimney < 1. + grain * 0.14);
                let pos = IVec3::new(ix, y, iz);
                if y > top || (cave && h > (14. + bank * 0.54 + grain).clamp(15., 23.)) {
                    if y <= SEA { world.put(pos, WATER); }
                    continue;
                }
                ground = y;
                let band = (h + 5. * n(20.) + n(4.) * 1.8) as i32 % 14;
                let material = if y == top && height > 72. + rough * 0.6 {
                    SNOW
                } else if y == top && top <= SEA + 2 {
                    SAND
                } else if y == top && (moss > 0.19 || sides + ridge < 0.5) {
                    GRASS + (moss > 0.63) as u8
                } else if y >= top - 2 && top > SEA + 2 && moss > 0.32 {
                    14
                } else if band < 2 { 3 } else if band < 7 { 2 } else { ROCK };
                world.put(pos, material);
            }
            let base = IVec3::new(ix, ground, iz);
            let chance = random(ix - 782, iz);
            if matches!(world.get(base), 4 | 5) && ground > SEA && ground == top {
                if chance < 0.024 && (d > 25. || z < 147.) && moss > 0.36 {
                    let model = if random(ix, iz + 17) < 0.10 { 2 } else { (chance > 0.011) as usize };
                    forest.push((base, model));
                } else if chance > 0.91 {
                    world.put(base + IVec3::Y, if chance > 0.993 { 15 } else { 5 });
                }
            }
        }
    }
    for (base, model) in forest {
        stamp(&mut world, &trees, models[model], base - IVec3::new(8, 0, 8), 16);
    }
    for (x, z) in [(99, 174), (103, 167), (151, 185), (139, 158), (88, 158), (155, 172)] {
        if let Some(y) = (20..72).rev().find(|&y| world.get(IVec3::new(x, y, z)) != 0) {
            stamp(&mut world, &trees, models[(x % 3) as usize], IVec3::new(x - 8, y, z - 8), 16);
        }
    }
    for (x, z) in [(99, 133), (127, 123), (108, 91), (136, 107), (95, 106), (104, 119)] {
        for dx in -2..=2 {
            let p = IVec3::new(x + dx, 20, z + dx % 2);
            for y in 0..(5. + random(x + dx, z) * 5.) as i32 {
                if world.get(p + IVec3::Y * y) == 0 { world.put(p + IVec3::Y * y, CRYSTAL); }
            }
        }
    }
    world
}

/// A model of whole cells, each part as large as in the octree.
fn stamp(world: &mut Block, tree: &Octree, link: Link, at: IVec3, size: i32) {
    match tree.node(link) {
        Node::Empty => (),
        Node::Solid(m) => {
            for i in 0..size * size * size {
                world.put(at + IVec3::new(i % size, i / size % size, i / size / size), m as u8);
            }
        }
        Node::Branch(parts) if size > 1 => {
            for (i, part) in parts.into_iter().enumerate() {
                let i = i as i32;
                let at = at + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * (size / 2);
                stamp(world, tree, part, at, size / 2);
            }
        }
        _ => panic!("expected a finite model of whole cells"),
    }
}

fn pine(tree: &mut Octree, height: i32, leaves: u16) -> Link {
    let trunk = tree.solid(WOOD.into());
    let crown = tree.solid(leaves);
    let mut cells = vec![Link::EMPTY; 16 * 16 * 16];
    for y in 0..=height {
        let width = ((height - y) as f32 * 0.26 + 0.55) * if (height - y) % 4 == 3 { 0.58 } else { 1. };
        for x in -4..=4 {
            for z in -4..=4 {
                let r = ((x*x + z*z) as f32).sqrt();
                cells[(x + 8 + 16 * (y + 16 * (z + 8))) as usize] = if r == 0. && y < height - 2 {
                    trunk
                } else if y >= 3 && r < width + random(x + y, z) * 0.74 {
                    crown
                } else { Link::EMPTY };
            }
        }
    }
    tree.cube(cells)
}
