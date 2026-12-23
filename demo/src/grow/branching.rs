//! A rule whose cells pass on branches. A cell holds the few branches that reach
//! into it. One that is large for the cell still stands for everything that grows
//! from it; it comes apart into itself and its forks where cells get smaller. So no
//! cell knows the whole plant, and the detail has no end but the levels.
//!
//! Children tell where they are leafy, as seen from above. From this a cell knows how
//! much shade its upper half casts on its lower one, and leaves there wither.

use glam::Vec3;

use super::{
    BARK, Cell, Input, LEAF, Look, Rule, chance,
    recipe::{Gene, Recipe},
};
use crate::{landscape::hash, plants::circle};

/// Branches of a plant. One that would have more forks fewer times.
const MOST: usize = 2000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Branch {
    from: Vec3,
    to: Vec3,
    /// At its start and its end.
    radius: [f32; 2],
    id: u32,
    level: u8,
    /// Stands also for all that grows from it.
    whole: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value {
    branches: Vec<Branch>,
    /// Share of the cell that is leaves, seen from above, of its upper half and of
    /// its lower one.
    leafy: [Map; 2],
    /// Leaves above the cell, in [`SHADES`] of the cube's side.
    above: Map,
}

/// A square of numbers over a cell, by X and Z.
type Map = [[u8; MAP]; MAP];
const MAP: usize = 8;
/// Leaves as thick as the cube.
const SHADES: f32 = 255.0;

/// The quarter of a map that is over a child, stretched to a map of its own.
fn quarter(map: &Map, octant: usize) -> Map {
    let corner = [octant >> 2 & 1, octant & 1].map(|o| o * MAP / 2);
    let get = |z: usize, x: usize| map[z.min(MAP - 1)][x.min(MAP - 1)] as u32;
    std::array::from_fn(|z| {
        std::array::from_fn(|x| {
            // Between the four nearest, by quarters.
            let place = |v: usize, corner: usize| {
                let v = 2 * (2 * corner + v) + 1;
                let low = v.saturating_sub(2) / 4;
                (low, if v < 2 { 0 } else { (v - 2) as u32 % 4 })
            };
            let ((zi, zt), (xi, xt)) = (place(z, corner[0]), place(x, corner[1]));
            let row = |z| get(z, xi) * (4 - xt) + get(z, xi + 1) * xt;
            ((row(zi) * (4 - zt) + row(zi + 1) * zt + 8) / 16) as u8
        })
    })
}

impl Value {
    /// Leaves above, against what lets hardly any light through.
    fn shade(&self) -> f32 {
        let sum: u32 = self.above.iter().flatten().map(|v| *v as u32).sum();
        sum as f32 / ((MAP * MAP) as f32 * SHADES) * 6.0
    }
}

pub struct Branching {
    individual: u32,
    stems: usize,
    splay: f32,
    thickness: f32,
    taper: f32,
    levels: u8,
    forks: usize,
    along: f32,
    spread: f32,
    rise: f32,
    shrink: f32,
    cone: f32,
    leader: f32,
    twist: f32,
    order: f32,
    /// Sideways and up.
    leaf: Vec3,
    leaf_levels: u8,
    rough: f32,
    shade: f32,
    green: bool,
    /// Length of a stem, so that the plant fills the cube.
    length: f32,
    /// How far all that grows from a branch gets, against its length, by level.
    reaches: [f32; 8],
}

/// Where a cell is, as seen by a shape.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Hit {
    Outside,
    /// The surface may pass through, but the middle is outside.
    Near,
    /// Too thin to have the middle, but shown.
    Line,
    /// The surface may pass through, and the middle is inside.
    Within,
    Inside,
}

impl Branching {
    pub fn new(recipe: &Recipe) -> Self {
        let gene = |g| recipe.gene(g);
        let leaf = gene(Gene::LeafSize);
        let mut rule = Self {
            individual: hash(recipe.seed as i32, recipe.individual as i32, 710),
            stems: gene(Gene::Stems) as usize,
            splay: gene(Gene::Splay),
            thickness: gene(Gene::Thickness),
            taper: gene(Gene::Taper),
            levels: gene(Gene::Levels) as u8,
            forks: gene(Gene::Forks) as usize,
            along: gene(Gene::Along),
            spread: gene(Gene::Spread),
            rise: gene(Gene::Rise),
            shrink: gene(Gene::Shrink),
            cone: gene(Gene::Cone),
            leader: gene(Gene::Leader),
            twist: gene(Gene::Twist),
            order: gene(Gene::Order),
            leaf: Vec3::new(leaf, leaf * gene(Gene::LeafFlat), leaf),
            leaf_levels: gene(Gene::LeafLevels) as u8,
            rough: gene(Gene::LeafRough),
            shade: gene(Gene::Shade),
            green: gene(Gene::Green) > 0.5,
            length: 1.0,
            reaches: [1.0; 8],
        };
        // Forks multiply: 16 at each of 5 levels would be over a million branches.
        let each = rule.forks + (rule.leader > 0.0) as usize;
        let total = |levels: u8| {
            let sum = (0..levels).fold(1, |sum, _| 1 + sum * each);
            rule.stems * sum
        };
        while total(rule.levels) > MOST {
            rule.levels -= 1;
        }
        let next = (rule.shrink * rule.vary_most(0.35)).max(rule.leader);
        for level in (0..rule.levels as usize).rev() {
            rule.reaches[level] = 1.0 + next * rule.reaches[level + 1];
        }
        let (wide, high) = rule.measure();
        rule.length = (0.97 / high).min(0.485 / wide);
        rule.leaf *= rule.length;
        rule
    }

    /// Distance from the axis and height that the plant reaches.
    fn measure(&self) -> (f32, f32) {
        let foot = Vec3::new(0.5, 0.0, 0.5);
        let mut open: Vec<Branch> = (0..self.stems).map(|i| self.stem(i)).collect();
        let (mut wide, mut high, mut at) = (0.05f32, 0.05f32, 0);
        while at < open.len() {
            let branch = open[at];
            let size = if self.leaves(&branch) {
                self.leaf
            } else {
                Vec3::splat(branch.radius[1])
            };
            let end = (branch.to - foot).abs();
            wide = wide.max((end.x + size.x).max(end.z + size.z));
            high = high.max(branch.to.y + size.y);
            self.forks(&branch, |b| open.push(b));
            at += 1;
        }
        (wide, high)
    }

    /// A number around 1, nearer to it the more order there is.
    fn vary(&self, id: u32, salt: u32, by: f32) -> f32 {
        1.0 + (1.0 - self.order) * by * (2.0 * chance(id, salt) - 1.0)
    }

    fn stem(&self, i: usize) -> Branch {
        let id = hash(i as i32, 0, self.individual);
        let turn = i as f32 / self.stems as f32 + 0.5 * (self.vary(id, 1, 0.3) - 1.0);
        let side = circle(turn);
        let side = Vec3::new(side.x, 0.0, side.y);
        // A single stem leans as well, but less.
        let lean = self.splay * if self.stems > 1 { 1.0 } else { 0.25 };
        let foot = Vec3::new(0.5, 0.0, 0.5);
        let gap = if self.stems > 1 { self.thickness } else { 0.0 };
        let from = foot + side * gap * self.length;
        let along = (Vec3::Y + side * lean * self.vary(id, 2, 0.8)).normalize();
        let radius = self.thickness * self.length;
        Branch {
            from,
            to: from + along * self.length * self.vary(id, 3, 0.4),
            radius: [radius, radius * self.taper],
            id,
            level: 0,
            whole: true,
        }
    }

    fn forks(&self, branch: &Branch, mut each: impl FnMut(Branch)) {
        if branch.level >= self.levels {
            return;
        }
        let whole = branch.to - branch.from;
        let length = whole.length();
        let along = whole / length.max(1e-9);
        let across = if along.x.abs() < 0.7 {
            Vec3::X
        } else {
            Vec3::Z
        };
        let u = along.cross(across).normalize_or(Vec3::X);
        let v = u.cross(along);
        let mut grow = |i: usize, at: f32, direction: Vec3, length: f32| {
            let id = hash(i as i32, branch.level as i32 + 1, branch.id);
            let radius = branch.radius[0] + (branch.radius[1] - branch.radius[0]) * at;
            // Forks share what their branch can carry.
            let thick = if i == self.forks {
                0.95
            } else {
                0.45 + 0.4 * self.shrink
            };
            let from = branch.from + whole * at;
            each(Branch {
                from,
                to: from + direction * length,
                radius: [radius * thick, radius * thick * self.taper],
                id,
                level: branch.level + 1,
                whole: true,
            });
        };
        let start = chance(branch.id, 4);
        for i in 0..self.forks {
            let salt = 10 * i as u32;
            let share = (i as f32 + 1.0) / self.forks as f32;
            let at = 1.0 - self.along * (1.0 - share) * 0.9;
            let turn =
                start + i as f32 * self.twist + 0.5 * (self.vary(branch.id, 5 + salt, 0.5) - 1.0);
            let p = circle(turn);
            let side = (u * p.x + v * p.y) * self.spread * self.vary(branch.id, 6 + salt, 0.5);
            let direction = along * (1.0 - self.spread) + side + Vec3::Y * self.rise;
            let shorter = self.shrink * (1.0 - self.cone * at);
            let vary = self.vary(branch.id, 7 + salt, 0.35);
            grow(
                i,
                at,
                direction.normalize_or(Vec3::Y),
                length * (shorter * vary).max(0.05),
            );
        }
        if self.leader > 0.0 {
            let bend = Vec3::new(chance(branch.id, 8) - 0.5, 0.0, chance(branch.id, 9) - 0.5);
            let direction = along + bend * 0.5 * (1.0 - self.order);
            grow(
                self.forks,
                1.0,
                direction.normalize_or(Vec3::Y),
                length * self.leader,
            );
        }
    }

    fn leaves(&self, branch: &Branch) -> bool {
        self.leaf.x > 0.0 && branch.level + self.leaf_levels > self.levels
    }

    /// How far from its start a branch gets with all that grows from it, at most.
    fn reach(&self, branch: &Branch) -> f32 {
        let length = (branch.to - branch.from).length();
        let reach = length * self.reaches[branch.level as usize];
        reach + (1.2 * self.leaf.max_element()).max(branch.radius[0])
    }

    fn vary_most(&self, by: f32) -> f32 {
        1.0 + (1.0 - self.order) * by
    }

    fn wood(&self, branch: &Branch, middle: Vec3, half: f32) -> Hit {
        let whole = branch.to - branch.from;
        let t = (middle - branch.from).dot(whole) / whole.length_squared().max(1e-12);
        let t = t.clamp(0.0, 1.0);
        let away = (middle - branch.from - whole * t).length();
        let mut radius = branch.radius[0] + (branch.radius[1] - branch.radius[0]) * t;
        // The foot widens into roots.
        if branch.level == 0 && !self.green {
            let low = (1.0 - t * 7.0).max(0.0);
            radius *= 1.0 + 0.7 * low * low;
        }
        let corner = half * 1.733;
        if away > radius + corner {
            Hit::Outside
        } else if away < radius - corner {
            Hit::Inside
        } else {
            // Thin wood fills cells, or leaves would float, unless it is short. This far
            // from the middle, a line at any angle leaves no gaps.
            let long = whole.length_squared() > half * half || branch.level < 2;
            let thin = if long { 1.42 * half } else { 0.0 };
            match away {
                a if a < radius => Hit::Within,
                a if a < thin => Hit::Line,
                _ => Hit::Near,
            }
        }
    }

    /// `finely` if it matters whether the middle of a cell on the surface is inside.
    fn cluster(&self, branch: &Branch, middle: Vec3, half: f32, shade: f32, finely: bool) -> Hit {
        let size = self.leaf * (0.8 + 0.4 * chance(branch.id, 12));
        let place = (middle - branch.to) / size;
        let away = place.length();
        let corner = half * 1.733 / size.min_element();
        if away > 1.0 + corner {
            return Hit::Outside;
        }
        let least = 1.0 - self.rough - self.shade * shade;
        if away < least - corner {
            return Hit::Inside;
        }
        if least <= -corner && self.shade * shade >= 1.0 {
            return Hit::Outside;
        }
        // Noise is slow, and matters only near the surface.
        if away < least || away >= 1.0 || !finely {
            return if away < least { Hit::Within } else { Hit::Near };
        }
        let edge = 1.0 - self.rough * lumps(place * 3.0, branch.id) - self.shade * shade;
        if away < edge { Hit::Within } else { Hit::Near }
    }

    /// The strongest of wood and leaves in a cell.
    fn hits(&self, value: &Value, cell: Cell) -> (Hit, Hit) {
        let (middle, half) = (cell.middle(), cell.size() / 2.0);
        let shade = value.shade();
        let (mut wood, mut leaves) = (Hit::Outside, Hit::Outside);
        let most = |into: &mut Hit, hit: Hit| {
            if hit > *into {
                *into = hit;
            }
        };
        for branch in &value.branches {
            most(&mut wood, self.wood(branch, middle, half));
            if self.leaves(branch) {
                let hit = self.cluster(branch, middle, half, shade, leaves < Hit::Within);
                most(&mut leaves, hit);
            }
            if branch.whole {
                // All of it is about as large as the cell.
                let near = (middle - branch.to).length() < half * 1.2;
                let shown = self.leaf.x > 0.0 && self.shade * shade < 0.7 && near;
                most(&mut leaves, if shown { Hit::Within } else { Hit::Near });
            }
        }
        (wood, leaves)
    }

    /// Keep what reaches into the cell, taking apart what is large for it.
    fn sort(&self, branch: &Branch, cell: Cell, shade: f32, into: &mut Value) {
        let (middle, half) = (cell.middle(), cell.size() / 2.0);
        let corner = half * 1.733;
        if branch.whole {
            let reach = self.reach(branch);
            if (middle - branch.from).length() > reach + corner {
                return;
            }
            if reach < cell.size() && branch.level < self.levels {
                into.branches.push(*branch);
                return;
            }
            self.forks(branch, |b| self.sort(&b, cell, shade, into));
        }
        let alone = Branch {
            whole: false,
            ..*branch
        };
        let leaves =
            self.leaves(branch) && self.cluster(branch, middle, half, shade, false) != Hit::Outside;
        if leaves || self.wood(branch, middle, half) != Hit::Outside {
            into.branches.push(alone);
        }
    }
}

impl Rule for Branching {
    type Value = Value;

    fn next(
        &self,
        Input {
            parent,
            children,
            heard,
            cell,
        }: Input<Value>,
    ) -> Value {
        let mut value = Value::default();
        match parent {
            None => (0..self.stems).for_each(|i| value.branches.push(self.stem(i))),
            Some(parent) => {
                let octant = cell.octant();
                value.above = quarter(&parent.above, octant);
                if octant & 2 == 0 {
                    // The upper half is in the way too.
                    let over = quarter(&parent.leafy[0], octant);
                    for (above, over) in value.above.iter_mut().zip(over) {
                        for (above, over) in above.iter_mut().zip(over) {
                            let more = over as f32 * cell.size() + 0.5;
                            *above = above.saturating_add(more as u8);
                        }
                    }
                }
                let shade = value.shade();
                for branch in &parent.branches {
                    self.sort(branch, cell, shade, &mut value);
                }
            }
        }
        if self.shade == 0.0 || !heard {
            return value;
        }
        if let Some(children) = children {
            for (half, map) in value.leafy.iter_mut().enumerate() {
                for (z, row) in map.iter_mut().enumerate() {
                    for (x, leafy) in row.iter_mut().enumerate() {
                        let [[xo, x], [zo, z]] = [x, z].map(|v| [v / (MAP / 2), v % (MAP / 2) * 2]);
                        let child = &children[xo | (1 - half) << 1 | zo << 2];
                        let sum: u32 = (0..8)
                            .map(|i| child.leafy[i & 1][z + (i >> 1 & 1)][x + (i >> 2)] as u32)
                            .sum();
                        *leafy = (sum / 8) as u8;
                    }
                }
            }
        } else if !value.branches.is_empty() {
            let leafy = match self.hits(&value, cell).1 {
                Hit::Outside => 0,
                Hit::Near | Hit::Line => 50,
                Hit::Within => 150,
                Hit::Inside => 255,
            };
            value.leafy = [[[leafy; MAP]; MAP]; 2];
        }
        value
    }

    fn concerns(&self, old: &Value, new: &Value, octant: usize) -> bool {
        let shaded = octant & 2 == 0 && old.leafy[0] != new.leafy[0];
        shaded || old.above != new.above || old.branches != new.branches
    }

    fn look(&self, value: &Value, cell: Cell) -> Look {
        let (wood, leaves) = self.hits(value, cell);
        let grain = cell.grain();
        let bark = if self.green {
            LEAF + 1 + (grain % 3) as u16
        } else {
            BARK + (grain % 4) as u16
        };
        // Lighter where the sun gets to, and a little by chance.
        let light = 2.6 - 3.0 * value.shade() + (grain % 256) as f32 / 160.0;
        let leaf = LEAF + light.clamp(0.0, 3.0) as u16;
        match (wood, leaves) {
            (Hit::Inside, _) => Look::Full(if self.green { LEAF + 2 } else { BARK + 1 }),
            (Hit::Outside, Hit::Inside) => Look::Full(LEAF + 1),
            (Hit::Outside, Hit::Outside) => Look::Empty,
            (Hit::Within, _) => Look::Open(Some(bark)),
            // Leaves hide thin wood, also from afar.
            (_, Hit::Within | Hit::Inside) => Look::Open(Some(leaf)),
            (Hit::Line, _) => Look::Open(Some(bark)),
            _ => Look::Open(None),
        }
    }
}

/// Smooth noise from 0 to 1.
fn lumps(place: Vec3, id: u32) -> f32 {
    let low = place.floor();
    let t = place - low;
    let t = t * t * (3.0 - 2.0 * t);
    let [x, y, z] = low.to_array().map(|v| v as i32);
    let corner = |i: i32| {
        let h = hash(x + (i & 1) + 1024 * (y + (i >> 1 & 1)), z + (i >> 2), id);
        (h >> 8) as f32 / (1 << 24) as f32
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let row = |i: i32| mix(corner(i), corner(i + 1), t.x);
    mix(mix(row(0), row(2), t.y), mix(row(4), row(6), t.y), t.z)
}
