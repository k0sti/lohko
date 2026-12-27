//! Details of a block, by a rule that repeats itself: a cell of some kind gives each of its eight
//! smaller cells a kind, down to a unit of a quarter voxel. So what is large has the same in small
//! in it. The surface of each side becomes a map of heights, apart from the other sides.

use lohko_catalogue::mix;
use lohko_render::mesh::Vertex;

use crate::{
    maker::{Axis, Maker, Model, Piece},
    material::{Mat, Materials, Pattern},
    mesh::Bulk,
};
use std::rc::Rc;

/// Units along a voxel.
pub const UNITS: i32 = 4;
/// Units that can be cut away.
pub const DEEPEST: u8 = 4;
/// Blocks with details are at most `2^level` voxels wide.
pub const LARGEST: u8 = 5;

/// Kinds of cells with their weights. Those are not all 0.
pub type Chances = Vec<(u32, usize)>;

/// What a cell is, and what the smaller ones in it are. Others are named by their places.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kind {
    /// Which of the four shades of the material.
    pub shade: u8,
    /// Units cut away at the surface.
    pub deep: u8,
    /// If this and `parts` are empty, the smaller ones are the same.
    pub becomes: Chances,
    /// Instead of `becomes`, for cells at an edge.
    pub edge: Chances,
    /// The eight smaller ones, in octant order.
    pub parts: Option<[usize; 8]>,
    /// A cell of at most so many units becomes another kind.
    pub until: Option<(i32, usize)>,
    /// From here on, edges are those of this cell.
    pub frame: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// The first is what the whole block begins as.
    pub kinds: Vec<Kind>,
    /// Chance is the same all along it.
    pub along: Option<Axis>,
    /// Blocks that are larger than `2^from` voxels have the details of many of that size.
    pub from: u8,
}

/// How fine a block is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Finest {
    /// With all that is cut away.
    Unit,
    Voxel,
    /// Each side in one colour.
    Block,
}

impl Rule {
    /// Each pattern has one, so every material has details.
    pub fn built_in(pattern: Pattern) -> Self {
        let kind = |shade, deep, becomes: &[(u32, usize)], edge: &[(u32, usize)]| Kind {
            shade,
            deep,
            becomes: becomes.to_vec(),
            edge: edge.to_vec(),
            ..Kind::default()
        };
        let mut along = None;
        let kinds = match pattern {
            // Blotches with blotches in them, and hollows with deeper ones.
            Pattern::Rock => vec![
                kind(1, 0, &[(60, 0), (4, 1), (4, 2), (1, 3)], &[(20, 0), (3, 1)]),
                kind(0, 0, &[(20, 1), (4, 0)], &[]),
                kind(2, 0, &[(40, 2), (8, 0), (1, 3)], &[]),
                kind(2, 2, &[(14, 3), (3, 0), (2, 4)], &[]),
                kind(3, 4, &[(10, 4), (3, 3)], &[]),
            ],
            // Streaks, some of them open.
            Pattern::Grain => {
                along = Some(Axis::X);
                vec![
                    kind(1, 0, &[(16, 0), (3, 1), (3, 2), (1, 3)], &[]),
                    kind(0, 0, &[(14, 1), (3, 0)], &[]),
                    kind(2, 0, &[(14, 2), (3, 0), (1, 3)], &[]),
                    kind(3, 1, &[(9, 3), (3, 2)], &[]),
                ]
            }
            // Panels with panels in them, each with a seam around it.
            Pattern::Plate => vec![
                kind(1, 0, &[(70, 0), (3, 1), (2, 2)], &[]),
                kind(0, 0, &[(70, 1), (3, 0)], &[]),
                Kind {
                    frame: true,
                    ..kind(1, 0, &[(1, 0)], &[(1, 3)])
                },
                kind(3, 1, &[(1, 0)], &[(1, 3)]),
            ],
            // Stones of four voxels with joints between them, and flaws in them.
            Pattern::Brick => vec![
                Kind {
                    until: Some((16, 1)),
                    ..Kind::default()
                },
                Kind {
                    frame: true,
                    ..kind(0, 0, &[(3, 3), (2, 4), (2, 5)], &[(1, 2)])
                },
                kind(3, 2, &[(3, 3), (2, 4), (2, 5)], &[(1, 2)]),
                kind(0, 0, &[(30, 3), (2, 4)], &[]),
                kind(1, 0, &[(30, 4), (2, 3), (2, 5)], &[]),
                kind(2, 0, &[(30, 5), (3, 4), (1, 6)], &[]),
                kind(2, 1, &[(3, 6), (1, 5)], &[]),
            ],
            // Threads over and under each other, worn here and there.
            Pattern::Weave => vec![
                Kind {
                    until: Some((8, 1)),
                    ..Kind::default()
                },
                Kind {
                    parts: Some([2, 3, 3, 2, 3, 2, 2, 3]),
                    ..Kind::default()
                },
                kind(0, 0, &[(60, 2), (1, 3)], &[]),
                kind(2, 1, &[(60, 3), (1, 2)], &[]),
            ],
            Pattern::Plain => vec![
                kind(1, 0, &[(50, 0), (1, 1), (1, 2)], &[]),
                kind(0, 0, &[(20, 1), (1, 0)], &[]),
                kind(2, 0, &[(20, 2), (1, 0)], &[]),
            ],
        };
        Self {
            kinds,
            along,
            from: LARGEST,
        }
    }

    /// What the cell of `finest` units with a unit in it is, in a block `wide` units wide.
    fn at(&self, unit: [i32; 3], wide: i32, finest: i32, seed: u32) -> &Kind {
        let (mut kind, mut size) = (0, wide.min(UNITS << self.from.min(LARGEST)));
        let mut frame = (unit.map(|v| v & -size), size);
        loop {
            // As there are only so many kinds, one that comes again would come forever.
            for _ in 0..self.kinds.len() {
                match self.kinds[kind].until {
                    Some((most, then)) if size <= most => kind = then,
                    _ => break,
                }
            }
            let own = &self.kinds[kind];
            if own.frame {
                frame = (unit.map(|v| v & -size), size);
            }
            if size <= finest {
                return own;
            }
            size /= 2;
            let cell = unit.map(|v| v / size);
            if let Some(parts) = own.parts {
                kind = parts[((cell[0] & 1) | (cell[1] & 1) << 1 | (cell[2] & 1) << 2) as usize];
                continue;
            }
            let (from, to) = (frame.0, frame.1 / size - 1);
            let sides = (0..3).filter(|a| {
                let at = cell[*a] - from[*a] / size;
                at == 0 || at == to
            });
            let chances = if !own.edge.is_empty() && sides.count() >= 2 {
                &own.edge
            } else {
                &own.becomes
            };
            let all: u32 = chances.iter().map(|c| c.0).sum();
            if all == 0 {
                continue;
            }
            let mut cell = cell.map(|v| v as u32);
            if let Some(axis) = self.along {
                cell[axis as usize] = 0;
            }
            let mut dice = mix(&[seed, size as u32, cell[0], cell[1], cell[2]]) % all;
            for (weight, to) in chances {
                if dice < *weight {
                    kind = *to;
                    break;
                }
                dice -= weight;
            }
        }
    }
}

const COLOURS: usize = 3 * STEPS as usize + 1;
/// Between two shades of a material, for a voxel whose units have both.
const STEPS: u8 = 4;
/// The units of a voxel that are looked at: one in each row and each column, so that a line of
/// units along an edge counts as the quarter that it is.
const LOOKED_AT: [[i32; 2]; STEPS as usize] = [[0, 1], [1, 3], [2, 0], [3, 2]];

/// A side of a block: for each unit or voxel how deep it is cut, and its shade in steps.
fn side(
    rule: &Rule,
    wide: i32,
    finest: Finest,
    seed: u32,
    axis: usize,
    up: bool,
) -> Vec<(i32, u8)> {
    let cell = match finest {
        Finest::Unit => 1,
        _ => UNITS.min(wide),
    };
    let across = wide / cell;
    let mut all = Vec::with_capacity((across * across) as usize);
    for w in 0..across {
        for u in 0..across {
            let mut unit = [0; 3];
            unit[axis] = if up { wide - 1 } else { 0 };
            unit[(axis + 1) % 3] = u * cell;
            unit[(axis + 2) % 3] = w * cell;
            if finest != Finest::Unit && cell == UNITS {
                let shades = LOOKED_AT.map(|[i, j]| {
                    let mut unit = unit;
                    unit[(axis + 1) % 3] += i;
                    unit[(axis + 2) % 3] += j;
                    rule.at(unit, wide, 1, seed).shade
                });
                all.push((0, shades.iter().sum()));
                continue;
            }
            let kind = rule.at(unit, wide, cell, seed);
            // Never deeper than it is far from the edge, so that the sides don't meet inside.
            let far = u.min(w).min(across - 1 - u).min(across - 1 - w);
            let deep = if finest == Finest::Unit {
                i32::from(kind.deep).min(far)
            } else {
                0
            };
            all.push((deep, kind.shade * STEPS));
        }
    }
    all
}

/// How wide a pillar is, by the block that it stands in.
pub const PILLAR: f32 = 0.9;
/// The sides of a pillar around a quarter of it.
const TURNS: i32 = 8;

/// Where a place on one of the sides around a cube is on a pillar: `along` the side, -1 to 1. Gives
/// how far that is out and to the side. Between the edges of the pillar it is straight.
fn around(along: f32) -> [f32; 2] {
    let edge = |k: f32| {
        let turn = (k / TURNS as f32 * 2.0 - 1.0) * std::f32::consts::FRAC_PI_4;
        [turn.cos(), turn.sin()]
    };
    let at = (along + 1.0) / 2.0 * TURNS as f32;
    let first = at.floor().clamp(0.0, TURNS as f32 - 1.0);
    let ([a, b], [c, d]) = (edge(first), edge(first + 1.0));
    let part = at - first;
    [a + (c - a) * part, b + (d - b) * part]
}

struct Mesh<'a> {
    /// The four shades with steps between them, and the alpha.
    colours: [[u8; 4]; COLOURS],
    wide: f32,
    /// What the normals say of the material.
    mark: i8,
    /// The sides around it are those of a pillar.
    pillar: bool,
    out: &'a mut Vec<Vertex>,
}

impl Mesh<'_> {
    /// A flat face, in units.
    fn face(&mut self, axis: usize, up: bool, low: [i32; 3], high: [i32; 3], color: [u8; 4]) {
        let half = self.wide / 2.0;
        let corner = |i: bool, j: bool| {
            let mut p = low.map(|v| v as f32 / UNITS as f32);
            for (a, far) in [((axis + 1) % 3, i), ((axis + 2) % 3, j)] {
                let to = if far { high[a] } else { low[a] } as f32 / UNITS as f32;
                // A little more, as larger faces meet the corners of smaller ones.
                p[a] = to + if far { 0.004 } else { -0.004 };
            }
            [p[0] - half, p[1], p[2] - half]
        };
        let mut normal = [0, 0, 0, self.mark];
        normal[axis] = if up { 127 } else { -127 };
        let (a, b, c, d) = ((false, false), (true, false), (true, true), (false, true));
        let order = if up {
            [a, b, c, a, c, d]
        } else {
            [a, c, b, a, d, c]
        };
        self.out.extend(order.map(|(i, j)| Vertex {
            position: corner(i, j),
            normal,
            color,
        }));
    }

    fn side(&mut self, map: &[(i32, u8)], wide: i32, axis: usize, up: bool) {
        let across = (map.len() as f64).sqrt() as i32;
        let cell = wide / across;
        let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
        let get = |i: i32, j: i32| map[(j * across + i) as usize];
        let level = |deep: i32| if up { wide - deep } else { deep };
        // Nothing goes over an edge of a pillar.
        let pillar = self.pillar;
        let strip = |a: usize, i: i32| match pillar && a != 1 {
            true => i * TURNS / across,
            false => 0,
        };
        // Units with the same height and shade as large rectangles.
        let mut done = vec![false; map.len()];
        for j in 0..across {
            for i in 0..across {
                if done[(j * across + i) as usize] {
                    continue;
                }
                let own = get(i, j);
                let place = [strip(u, i), strip(w, j)];
                let free = |i: i32, j: i32, done: &[bool]| {
                    get(i, j) == own
                        && !done[(j * across + i) as usize]
                        && [strip(u, i), strip(w, j)] == place
                };
                let right = (i..across).take_while(|i| free(*i, j, &done)).count() as i32 + i;
                let end = (j..across)
                    .take_while(|j| (i..right).all(|i| free(i, *j, &done)))
                    .count() as i32
                    + j;
                for j in j..end {
                    done[(j * across + i) as usize..(j * across + right) as usize].fill(true);
                }
                let (mut low, mut high) = ([level(own.0); 3], [level(own.0); 3]);
                (low[u], high[u]) = (i * cell, right * cell);
                (low[w], high[w]) = (j * cell, end * cell);
                self.face(axis, up, low, high, self.colours[usize::from(own.1)]);
            }
        }
        // Where heights differ, there is a wall that looks to the deeper one.
        for (across_axis, along_axis) in [(u, w), (w, u)] {
            let at = |line: i32, k: i32| {
                if across_axis == u {
                    (get(line, k), get(line + 1, k))
                } else {
                    (get(k, line), get(k, line + 1))
                }
            };
            for line in 0..across - 1 {
                let mut k = 0;
                while k < across {
                    let (a, b) = at(line, k);
                    let start = k;
                    k += 1;
                    if a.0 == b.0 {
                        continue;
                    }
                    let shade = if a.0 < b.0 { a.1 } else { b.1 };
                    let same = |k: i32| {
                        let (c, d) = at(line, k);
                        (c.0, d.0) == (a.0, b.0) && if c.0 < d.0 { c.1 } else { d.1 } == shade
                    };
                    while k < across && same(k) && strip(along_axis, k) == strip(along_axis, start)
                    {
                        k += 1;
                    }
                    let (mut low, mut high) = ([(line + 1) * cell; 3], [(line + 1) * cell; 3]);
                    let levels = [level(a.0), level(b.0)];
                    low[axis] = levels[0].min(levels[1]);
                    high[axis] = levels[0].max(levels[1]);
                    (low[along_axis], high[along_axis]) = (start * cell, k * cell);
                    let colour = self.colours[usize::from(shade + STEPS).min(COLOURS - 1)];
                    self.face(across_axis, a.0 < b.0, low, high, colour);
                }
            }
        }
    }
}

/// A full block of a material, `2^level` voxels wide, with a piece for each side: -x, +x, -y, +y, -z
/// and +z. x and z are around 0, and y goes up from 0, in voxels.
pub fn block(
    materials: &Rc<Materials>,
    material: Mat,
    rule: &Rule,
    level: u8,
    seed: u32,
    finest: Finest,
) -> Result<Model, String> {
    let level = level.min(LARGEST);
    let wide = UNITS << level;
    let mut model = Maker::new(materials.clone()).build()?;
    let mut colours = steps(materials, material);
    let mark = materials.get(material).mark();
    let sides = (0..6).map(|i| side(rule, wide, finest, seed, i / 2, i % 2 == 1));
    let mut sides: Vec<_> = sides.collect();
    if finest == Finest::Block {
        let all = sides.iter().flatten();
        let mut sums = [0u64; 3];
        for (_, shade) in all {
            let colour = colours[usize::from(*shade)];
            (0..3).for_each(|i| sums[i] += u64::from(colour[i]));
        }
        let count = sides.iter().map(Vec::len).sum::<usize>() as u64;
        (0..3).for_each(|i| colours[0][i] = (sums[i] / count) as u8);
        sides = vec![vec![(0, 0)]; 6];
    }
    for (i, map) in sides.iter().enumerate() {
        let mut vertices = Vec::new();
        let mut mesh = Mesh {
            colours,
            wide: f32::from(1u16 << level),
            mark,
            pillar: false,
            out: &mut vertices,
        };
        mesh.side(map, wide, i / 2, i % 2 == 1);
        model.pieces.push(Piece::still(vertices, Bulk::default()));
    }
    Ok(model)
}

/// The four shades of a material with steps between them.
fn steps(materials: &Materials, material: Mat) -> [[u8; 4]; COLOURS] {
    let shades = materials.colours(material);
    std::array::from_fn(|i| {
        let (at, part) = (i / usize::from(STEPS), i as u32 % u32::from(STEPS));
        let next = shades[(at + 1).min(3)];
        let between = |k: usize| {
            let (a, b) = (u32::from(shades[at][k]), u32::from(next[k]));
            ((a * (u32::from(STEPS) - part) + b * part) / u32::from(STEPS)) as u8
        };
        std::array::from_fn(between)
    })
}

/// A round pillar in place of a block, with the same pieces: a quarter of what is around it for
/// each of the four sides, and its ends. Its pattern runs up and down, and its ends have rings, as
/// the trunk of a tree has.
pub fn pillar(
    materials: &Rc<Materials>,
    (material, ends): (Mat, Mat),
    rule: &Rule,
    level: u8,
    seed: u32,
    finest: Finest,
) -> Result<Model, String> {
    let level = level.min(LARGEST);
    let wide = UNITS << level;
    let mut model = Maker::new(materials.clone()).build()?;
    let rule = Rule {
        along: Some(Axis::Y),
        ..rule.clone()
    };
    let mut colours = steps(materials, material);
    let mut maps = [0, 1, 4, 5].map(|i| side(&rule, wide, finest, seed, i / 2, i % 2 == 1));
    if finest == Finest::Block {
        let all = maps.iter().flatten();
        let mean = |k: usize| {
            let own = all
                .clone()
                .map(|(_, s)| u32::from(colours[usize::from(*s)][k]));
            (own.sum::<u32>() / all.clone().count() as u32) as u8
        };
        let mean = [0, 1, 2, 3].map(mean);
        colours[0] = mean;
        maps = std::array::from_fn(|_| vec![(0, 0); (TURNS * TURNS) as usize]);
    }
    let half = f32::from(1u16 << level) / 2.0;
    let mut maps = maps.iter();
    for i in 0..6 {
        let (axis, up) = (i / 2, i % 2 == 1);
        let mut vertices = Vec::new();
        if axis == 1 {
            let colours = (colours, steps(materials, ends));
            let mark = materials.get(ends).mark();
            rings(&mut vertices, (half, seed, finest), colours, mark, up);
        } else {
            let mut mesh = Mesh {
                colours,
                wide: half * 2.0,
                mark: materials.get(material).mark(),
                pillar: true,
                out: &mut vertices,
            };
            mesh.side(maps.next().expect("one for each"), wide, axis, up);
            let (other, sign) = (2 - axis, if up { 1.0 } else { -1.0 });
            for v in &mut vertices {
                let [out, aside] = around((v.position[other] / half).clamp(-1.0, 1.0));
                let far = v.position[axis] * sign * PILLAR;
                (v.position[axis], v.position[other]) = (far * out * sign, far * aside);
                let long = out.hypot(aside);
                let [out, aside] = [out / long, aside / long];
                let [n, m] = [f32::from(v.normal[axis]) * sign, f32::from(v.normal[other])];
                v.normal[axis] = ((n * out - m * aside) * sign) as i8;
                v.normal[other] = (n * aside + m * out) as i8;
            }
        }
        model.pieces.push(Piece::still(vertices, Bulk::default()));
    }
    Ok(model)
}

/// An end of a pillar, with a ring for each year and bark around them.
fn rings(
    out: &mut Vec<Vertex>,
    (half, seed, finest): (f32, u32, Finest),
    (bark, wood): ([[u8; 4]; COLOURS], [[u8; 4]; COLOURS]),
    mark: i8,
    up: bool,
) {
    let whole = half * PILLAR;
    // From the middle outward: where each ring ends, and its colour.
    let mut all: Vec<(f32, [u8; 4])> = Vec::new();
    if finest == Finest::Block {
        all.push((whole, wood[usize::from(STEPS) * 3 / 2]));
    } else {
        let edge = whole - half * 0.09;
        let dice = |i: usize| (mix(&[seed, i as u32, 17]) % 100) as f32 / 100.0;
        let mut at = half * 0.05;
        all.push((at, wood[COLOURS - 1]));
        while at < edge {
            let i = all.len();
            // Light wood of a summer, and a thin dark line of its winter.
            at += half * (0.055 + 0.07 * dice(i));
            all.push((at.min(edge), wood[(dice(i + 50) * 6.0) as usize]));
            at += half * 0.022;
            all.push((at.min(edge), wood[COLOURS - 2]));
        }
        all.push((whole, bark[COLOURS - 3]));
    }
    let turn = |k: i32| {
        let quarter = k.div_euclid(TURNS);
        let [a, b] = around(k.rem_euclid(TURNS) as f32 / TURNS as f32 * 2.0 - 1.0);
        match quarter % 4 {
            0 => [a, b],
            1 => [-b, a],
            2 => [-a, -b],
            _ => [b, -a],
        }
    };
    let high = if up { half * 2.0 } else { 0.0 };
    let normal = [0, if up { 127 } else { -127 }, 0, mark];
    // Trees are never quite round inside.
    let bent = |far: f32, k: i32| {
        let k = k.rem_euclid(TURNS * 4) as u32;
        let own = |k: u32| (mix(&[seed, k / 4 % 8, 5]) % 100) as f32 / 100.0 - 0.5;
        let part = (k % 4) as f32 / 4.0;
        let by = own(k) * (1.0 - part) + own(k + 4) * part;
        1.0 + 0.2 * by * (1.0 - far / whole)
    };
    let mut before = 0.0;
    for (far, color) in &all {
        for k in 0..TURNS * 4 {
            let corner = |far: f32, k: i32| {
                let [x, z] = turn(k).map(|v| v * far * bent(far, k));
                Vertex {
                    position: [x, high, z],
                    normal,
                    color: *color,
                }
            };
            let [a, b] = [corner(before, k), corner(before, k + 1)];
            let [c, d] = [corner(*far, k + 1), corner(*far, k)];
            let order = if up {
                [a, b, c, a, c, d]
            } else {
                [a, c, b, a, d, c]
            };
            // In the middle they are triangles.
            let from = if before == 0.0 { 3 } else { 0 };
            out.extend(&order[from..]);
        }
        before = *far;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Material;
    use glam::Vec3;
    use std::collections::BTreeMap;

    fn stone() -> (Rc<Materials>, Mat) {
        let stone = Material {
            colour: [120; 3],
            spread: 0.1,
            ..Material::default()
        };
        let all = Rc::new(Materials::new(BTreeMap::from([(
            "rough".to_owned(),
            stone,
        )])));
        let mat = all.find("rough").unwrap();
        (all, mat)
    }

    #[test]
    fn every_pattern_has_a_rule_that_shows() {
        for (name, pattern) in Pattern::ALL {
            let rule = Rule::built_in(pattern);
            for kind in &rule.kinds {
                let named = kind.becomes.iter().chain(&kind.edge).map(|c| c.1);
                let named = named.chain(kind.parts.into_iter().flatten());
                assert!(named.max().unwrap_or(0) < rule.kinds.len(), "{name}");
                assert!(kind.shade < 4 && kind.deep <= DEEPEST, "{name}");
            }
            let shades: std::collections::BTreeSet<u8> = (0..8)
                .flat_map(|seed| side(&rule, 64, Finest::Unit, seed, 1, true))
                .map(|(_, shade)| shade)
                .collect();
            assert!(shades.len() >= 2, "{name} has only {shades:?}");
        }
    }

    #[test]
    fn edges_stay_whole_and_nothing_is_too_deep() {
        let mut deepest = 0;
        for seed in 0..20 {
            for i in 0..6 {
                let rule = Rule::built_in(Pattern::Rock);
                let map = side(&rule, 64, Finest::Unit, seed, i / 2, i % 2 == 1);
                for (at, (deep, _)) in map.iter().enumerate() {
                    let (u, w) = (at as i32 % 64, at as i32 / 64);
                    let far = u.min(w).min(63 - u).min(63 - w);
                    assert!(*deep <= far && *deep <= i32::from(DEEPEST));
                    deepest = deepest.max(*deep);
                }
            }
        }
        assert_eq!(deepest, 4);
    }

    /// The same rule at each size: what is in a cell of some kind looks like that, whichever size
    /// the cell has.
    #[test]
    fn blotches_come_in_all_sizes() {
        let rule = Rule::built_in(Pattern::Rock);
        for finest in [16, 8, 4, 2, 1] {
            let other = (0..100).filter(|seed| {
                let at = |f| rule.at([32, 63, 32], 64, f, *seed).shade;
                at(finest) != at(finest * 2)
            });
            assert!(other.count() >= 3, "little new comes at {finest} units");
        }
    }

    #[test]
    fn grain_runs_along_its_axis() {
        let rule = Rule::built_in(Pattern::Grain);
        let map = side(&rule, 64, Finest::Unit, 3, 1, true);
        // On top, u is z and w is x.
        for z in 0..64 {
            assert!((1..64).all(|x| map[x * 64 + z].1 == map[z].1));
        }
    }

    #[test]
    fn a_kind_that_becomes_itself_ends() {
        let round = Rule {
            kinds: vec![
                Kind {
                    until: Some((64, 1)),
                    ..Kind::default()
                },
                Kind {
                    until: Some((64, 0)),
                    ..Kind::default()
                },
            ],
            along: None,
            from: LARGEST,
        };
        side(&round, 64, Finest::Unit, 0, 0, false);
    }

    #[test]
    fn a_side_covers_all_of_the_block() {
        let (all, mat) = stone();
        let rule = Rule::built_in(Pattern::Rock);
        for finest in [Finest::Unit, Finest::Voxel, Finest::Block] {
            let made = block(&all, mat, &rule, 3, 7, finest).unwrap();
            let again = block(&all, mat, &rule, 3, 7, finest).unwrap();
            assert_eq!(made.pieces.len(), 6);
            for (i, piece) in made.pieces.iter().enumerate() {
                let places = |p: &Piece| {
                    p.vertices
                        .iter()
                        .map(|v| (v.position, v.color))
                        .collect::<Vec<_>>()
                };
                assert_eq!(places(piece), places(&again.pieces[i]));
                let (axis, up) = (i / 2, i % 2 == 1);
                let mut area = 0.0;
                for face in piece.vertices.chunks(3) {
                    let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(face[k].position));
                    let across = (b - a).cross(c - a);
                    let normal = Vec3::from([0, 1, 2].map(|k| f32::from(face[0].normal[k])));
                    assert!(across.dot(normal) > 0.0, "a face looks the wrong way");
                    let sign = if up { 1.0 } else { -1.0 };
                    if normal[axis] * sign > 0.0 {
                        area += across.length() / 2.0;
                    }
                }
                assert!((63.5..68.0).contains(&area), "{finest:?} {i}: {area}");
            }
            if finest == Finest::Block {
                assert!(made.pieces.iter().all(|p| p.vertices.len() == 6));
            }
        }
    }

    /// So nothing gets darker or lighter where the details begin.
    #[test]
    fn voxels_are_as_bright_as_their_units() {
        for (name, pattern) in Pattern::ALL {
            let rule = Rule::built_in(pattern);
            let mean = |finest| {
                let all: Vec<_> = (0..8)
                    .flat_map(|seed| side(&rule, 64, finest, seed, 1, true))
                    .collect();
                all.iter().map(|(_, shade)| f64::from(*shade)).sum::<f64>() / all.len() as f64
            };
            let (units, voxels) = (mean(Finest::Unit), mean(Finest::Voxel));
            assert!((units - voxels).abs() < 0.25, "{name}: {units} {voxels}");
        }
    }

    #[test]
    fn a_pillar_is_round_and_closed() {
        let (all, mat) = stone();
        let rule = Rule::built_in(Pattern::Grain);
        for finest in [Finest::Unit, Finest::Voxel, Finest::Block] {
            let made = pillar(&all, (mat, mat), &rule, 5, 3, finest).unwrap();
            let mut shades = std::collections::BTreeSet::new();
            for (i, piece) in made.pieces.iter().enumerate() {
                let mut area = 0.0;
                for face in piece.vertices.chunks(3) {
                    let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(face[k].position));
                    let across = (b - a).cross(c - a);
                    for v in face {
                        let [x, y, z, _] = v.normal.map(f32::from);
                        // Tiny ones may be off by what little sides reach over each other.
                        let looks = across.dot(Vec3::new(x, y, z)) > 0.0;
                        assert!(looks || across.length() < 0.2, "{finest:?} {i}");
                        let far = v.position[0].hypot(v.position[2]);
                        assert!(far < 16.0 * PILLAR + 0.01, "{far}");
                    }
                    area += across.length() / 2.0;
                    if i == 3 {
                        shades.insert(face[0].color);
                    }
                }
                let ends = std::f32::consts::PI * (16.0 * PILLAR).powi(2);
                let whole = if i / 2 == 1 {
                    ends
                } else {
                    ends / 4.0 * 2.0 * 32.0 / 14.4
                };
                assert!(area > whole * 0.98, "{finest:?} {i}: {area} of {whole}");
            }
            assert!(finest == Finest::Block || shades.len() >= 4, "{shades:?}");
        }
    }

    #[test]
    #[ignore = "measures"]
    fn how_long_it_takes() {
        let (all, mat) = stone();
        for (name, pattern) in Pattern::ALL {
            for level in [3, 4, 5] {
                let start = std::time::Instant::now();
                let made = block(&all, mat, &Rule::built_in(pattern), level, 1, Finest::Unit);
                let count: usize = made
                    .unwrap()
                    .pieces
                    .iter()
                    .map(|p| p.vertices.len() / 3)
                    .sum();
                let took = start.elapsed().as_secs_f64() * 1000.0;
                println!(
                    "{name:6} {:3} voxels: {count:6} triangles, {took:.1} ms",
                    1 << level
                );
            }
        }
    }
}
