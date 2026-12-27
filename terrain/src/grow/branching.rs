//! A rule whose cells pass on branches. A cell holds the few branches that reach
//! into it. One that is large for the cell still stands for everything that grows
//! from it; it comes apart into itself and its forks where cells get smaller. So no
//! cell knows the whole plant, and the detail has no end but the levels.
//!
//! Children tell where they are leafy, as seen from above. From this a cell knows how
//! much shade its upper half casts on its lower one, and leaves there wither.

use glam::Vec3;

use super::{
    Cell, Input, Look, Rule, chance,
    light::{self, Map},
    recipe::{Gene, Recipe},
    shape::{self, Hit, Lump, limb},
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
                self.leaf * self.lump(&branch).max(1.0)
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

    /// Size of its leaf cluster, against others.
    fn lump(&self, branch: &Branch) -> f32 {
        0.8 + 0.4 * chance(branch.id, 12)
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
        // Thin wood fills cells, or leaves would float, unless it is short.
        let long = (branch.to - branch.from).length_squared() > half * half || branch.level < 2;
        // The foot widens into roots.
        let flare = branch.level == 0 && !self.green;
        limb(
            [branch.from, branch.to],
            branch.radius,
            flare,
            long,
            middle,
            half,
        )
    }

    /// `finely` if it matters whether the middle of a cell on the surface is inside.
    fn cluster(&self, branch: &Branch, middle: Vec3, half: f32, shade: f32, finely: bool) -> Hit {
        let lump = Lump {
            at: branch.to,
            size: self.leaf * self.lump(branch),
            id: branch.id,
            rough: self.rough,
            withered: self.shade * shade,
        };
        lump.hit(middle, half, finely)
    }

    /// The strongest of wood and leaves in a cell.
    fn hits(&self, value: &Value, cell: Cell) -> (Hit, Hit) {
        let (middle, half) = (cell.middle(), cell.size() / 2.0);
        let shade = light::shade(&value.above);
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
            ..
        }: Input<Value>,
    ) -> Value {
        let mut value = Value::default();
        match parent {
            None => (0..self.stems).for_each(|i| value.branches.push(self.stem(i))),
            Some(parent) => {
                let octant = cell.octant();
                value.above = light::above(&parent.above, &parent.leafy, octant, cell.size());
                let shade = light::shade(&value.above);
                for branch in &parent.branches {
                    self.sort(branch, cell, shade, &mut value);
                }
            }
        }
        if self.shade == 0.0 || !heard {
            return value;
        }
        if let Some(children) = children {
            value.leafy = light::gather(children.map(|c| &c.leafy));
        } else if !value.branches.is_empty() {
            value.leafy = light::even(self.hits(&value, cell).1);
        }
        value
    }

    fn concerns(&self, old: &Value, new: &Value, octant: usize) -> bool {
        let shaded = octant & 2 == 0 && old.leafy[0] != new.leafy[0];
        shaded || old.above != new.above || old.branches != new.branches
    }

    fn look(&self, value: &Value, cell: Cell) -> Look {
        let (wood, leaves) = self.hits(value, cell);
        shape::look(wood, leaves, light::shade(&value.above), cell, self.green)
    }
}
