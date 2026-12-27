//! A rule whose plants find their own shape. Nothing says where branches go: each cell
//! at the form depth that holds a bud feels how much light gets there and what is
//! around, and tells the way that the bud would grow. That goes up from parent to parent. The
//! root knows only what it is told. It gives vigour to the buds by the light they had, lets
//! those with enough grow, makes wood as thick as what it bears, and drops branches that
//! do not pay for themselves. What has grown goes down again, to the cells that it is in.
//!
//! Roots do the same below, and look for soil instead of light.
//!
//! Trunk, limbs and twigs each have habits of their own, and the trunk may lose its lead with
//! age. Limbs sag under what they bear. A plant that gets too large for the cube is made
//! smaller as a whole and grows on, so it is never cut off.
//!
//! After Palubicki et al., Self-organizing tree models for image synthesis (2009), but
//! with light and buds heard through the octree.

use std::sync::Arc;

use glam::Vec3;
use lohko::{Address, Link, Octree};

use super::{
    Cell, Form, Input, Look, Rule, chance,
    light::{self, MAP, Map},
    recipe::{Habit, Recipe},
    shape::{self, Hit, Lump, limb},
};
use crate::{landscape::hash, materials, plants::circle};

/// Pieces of wood in a plant.
const MOST: usize = 2500;
/// Surroundings are felt in cells of this depth.
const FEEL: u8 = 7;
/// Turn from one side bud to the next, as in most plants.
const TWIST: f32 = 0.382;
/// Of the largest that has room: how large a plant is after it was made smaller.
const SPARE: f32 = 0.86;

/// What a plant can do with a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    /// Shoots grow in it.
    Air,
    /// Roots grow in it.
    Soil,
    /// Both go around it, and climbers along it.
    Rock,
}

impl Medium {
    /// Of a material of the land, see [`materials`].
    pub fn of(material: u16) -> Self {
        use materials::{State, *};
        match (material, state(material)) {
            (DIRT | GRASS | SAND | SNOW, _) => Self::Soil,
            (_, State::Solid) => Self::Rock,
            _ => Self::Air,
        }
    }
}

/// What is already where a plant grows: a cube of the same size as its own.
pub struct Surroundings {
    pub tree: Arc<Octree>,
    pub root: Link,
    /// Materials are those of whoever made the octree.
    pub medium: fn(u16) -> Medium,
    /// Where the plant starts. The cube's side is 1.
    pub foot: Vec3,
}

/// A piece of wood as cells know it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Part {
    from: Vec3,
    to: Vec3,
    radius: [f32; 2],
    id: u32,
    /// How many came before it.
    nth: u16,
    /// Radius of the leaves at its end.
    leaf: f32,
    root: bool,
    /// Has buds at its end that may grow.
    buds: bool,
    /// How often wood forked off to the side before it: 0 is a trunk, 1 a limb.
    order: u8,
}

/// What a cell tells of the buds in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Report {
    id: u32,
    /// Where the bud was then. The plant may have moved since.
    at: Vec3,
    light: f32,
    /// Where to go straight on, and to the side; zero if there is no room.
    ways: [Vec3; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Bud {
    #[default]
    Waits,
    /// Into this piece.
    Grew(u32),
    Dead,
}

/// A piece of wood as the root of the octree knows it. Its id is its place in the plan.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    part: Part,
    /// Straight on, and to the side.
    ends: [Bud; 2],
    born: u32,
    dead: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value {
    parts: Vec<Part>,
    reports: Vec<Report>,
    /// As in the branching rule, see [`light`].
    leafy: [Map; 2],
    above: Map,
    /// Only in the root of the octree.
    plan: Vec<Piece>,
    year: u32,
    /// How large the plant is, against what its numbers say.
    scale: f32,
}

/// Where a clump grows: the end of a limb of a larger plant, in a small cube of its own.
#[derive(Clone, Copy, Debug)]
struct Nest {
    /// Lowest corner and side of its cube, in the cube of the whole plant.
    corner: Vec3,
    size: f32,
    /// The way that the limb went.
    along: Vec3,
    /// It stays in this, around its foot.
    room: Vec3,
    /// The shade that it is in from the start.
    above: Map,
}

/// What a limb's end can grow into when somebody comes close.
pub(super) struct Clump {
    /// Of the limb.
    pub id: usize,
    /// Its cube is as large as a cell of this depth, with its corner on cells of
    /// [`CORNERS`].
    pub level: u8,
    pub corner: [u32; 3],
    pub rule: Living,
}

/// Depth of the cells that clumps have their corners on.
pub(super) const CORNERS: u8 = 5;
/// The form depth of clumps.
pub(super) const CLUMP_DEPTH: u8 = 4;

pub struct Living {
    individual: u32,
    form_depth: u8,
    years: u32,
    stride: f32,
    vigour: f32,
    /// Of the trunk, of limbs and of twigs.
    leading: [f32; 3],
    angle: [f32; 3],
    rise: [f32; 3],
    length: [f32; 3],
    /// Share of its years after which the trunk leads no more than limbs do.
    lead_until: f32,
    /// How little the trunk wanders and turns to the light.
    straight: f32,
    sag: f32,
    stems: u32,
    splay: f32,
    seek: f32,
    wander: f32,
    clear: f32,
    shed: f32,
    twig: f32,
    leaf: f32,
    flat: f32,
    leaf_years: u32,
    rough: f32,
    shade: f32,
    roots: f32,
    cling: f32,
    foot: Vec3,
    /// Height of the ground in the cube of the whole plant.
    ground: f32,
    around: Option<Arc<Surroundings>>,
    /// How many years clumps grow; 0 if there are none.
    clumps: u32,
    /// If it is one itself.
    nest: Option<Nest>,
    /// Leaves of these pieces are not drawn, as their clumps are. They still cast shade, so
    /// that nothing else depends on it.
    pub(super) hidden: Vec<bool>,
}

impl Living {
    pub fn new(recipe: &Recipe, around: Option<Surroundings>) -> Self {
        let habit = |h| recipe.habit(h);
        let soil = habit(Habit::Soil);
        let foot = around.as_ref().map(|a| a.foot);
        Self {
            individual: hash(recipe.seed as i32, recipe.individual as i32, 720),
            form_depth: recipe.form_depth,
            years: habit(Habit::Years) as u32,
            stride: habit(Habit::Stride),
            vigour: habit(Habit::Vigour),
            leading: [Habit::Leading, Habit::LimbLeading, Habit::LimbLeading].map(habit),
            angle: [Habit::Angle, Habit::TwigAngle, Habit::TwigAngle].map(habit),
            rise: [Habit::Rise, Habit::LimbRise, Habit::TwigRise].map(habit),
            length: [1.0, habit(Habit::LimbLength), habit(Habit::TwigLength)],
            lead_until: habit(Habit::LeadUntil),
            straight: habit(Habit::Straight),
            sag: habit(Habit::Sag),
            stems: habit(Habit::Stems) as u32,
            splay: habit(Habit::Splay),
            seek: habit(Habit::Seek),
            wander: habit(Habit::Wander),
            clear: habit(Habit::Clear),
            shed: habit(Habit::Shed),
            twig: habit(Habit::Twig),
            leaf: habit(Habit::LeafSize),
            flat: habit(Habit::LeafFlat),
            leaf_years: habit(Habit::LeafYears) as u32,
            rough: habit(Habit::LeafRough),
            shade: habit(Habit::Shade),
            roots: if soil > 0.0 || around.is_some() {
                habit(Habit::Roots)
            } else {
                0.0
            },
            cling: habit(Habit::Cling),
            foot: foot.unwrap_or(Vec3::new(0.5, soil, 0.5)),
            ground: soil,
            around: around.map(Arc::new),
            clumps: habit(Habit::Clumps) as u32,
            nest: None,
            hidden: Vec::new(),
        }
    }

    /// What the leafy ends of a grown plant can grow into. It depends on nothing but the
    /// plant, so clumps are the same in whichever order they grow.
    pub(super) fn nests(form: &Form<Self>) -> Vec<Clump> {
        let rule = &form.rule;
        let scale = form.root().scale;
        let plan = form.root().plan.iter().filter(|p| !p.dead);
        let ends = plan.filter_map(|p| Some((p.part, rule.leaves(&p.part, 0.0)?)));
        let clumps = ends.map(|(part, lump)| {
            // The smallest cube that has it, wherever its corner has to go. Half of the whole is
            // the most, as its cells at the form depth are then those of corners.
            let grid = (1u32 << CORNERS) as f32;
            let wide = 2.0 * (lump.size.max_element() * 1.05 + 1.0 / grid);
            let mut levels = (1..CORNERS).rev();
            let level = levels.find(|l| wide <= 1.0 / (1u32 << l) as f32);
            let level = level.unwrap_or(1);
            let size = 1.0 / (1u32 << level) as f32;
            let most = grid - size * grid;
            let corner = (lump.at - size / 2.0) * grid;
            let corner = corner
                .to_array()
                .map(|v| (v + 0.5).floor().clamp(0.0, most));
            let low = Vec3::from_array(corner) / grid;
            let years = rule.clumps as f32;
            let stride = 1.1 * lump.size.x / size / years;
            Clump {
                id: part.id as usize,
                level,
                corner: corner.map(|v| v as u32),
                rule: Self {
                    individual: hash(part.id as i32, rule.individual as i32, 721),
                    form_depth: CLUMP_DEPTH,
                    years: rule.clumps,
                    stride,
                    vigour: 2.6,
                    leading: [0.5; 3],
                    // They are all twigs.
                    angle: [rule.angle[2]; 3],
                    rise: [rule.rise[2]; 3],
                    length: [1.0; 3],
                    lead_until: 1.0,
                    straight: 0.0,
                    sag: 0.0,
                    clear: 0.0,
                    shed: 0.0,
                    twig: 0.45 * rule.twig * scale / size,
                    leaf: 0.95 * stride,
                    flat: rule.flat,
                    leaf_years: 2,
                    roots: 0.0,
                    foot: (part.to - low) / size,
                    around: rule.around.clone(),
                    clumps: 0,
                    nest: Some(Nest {
                        corner: low,
                        size,
                        along: (part.to - part.from).normalize_or(Vec3::Y),
                        // The leaves that it replaces are rough, and do not fill theirs.
                        room: lump.size * 0.86 / size,
                        above: form
                            .shade_over(low, size)
                            .map(|row| row.map(|v| (v as f32 / scale).min(255.0) as u8)),
                    }),
                    hidden: Vec::new(),
                    ..*rule
                },
            }
        });
        clumps.collect()
    }

    fn medium(&self, at: Vec3) -> Medium {
        let at = self.nest.map_or(at, |n| n.corner + at * n.size);
        let Some(around) = &self.around else {
            return if at.y < self.ground {
                Medium::Soil
            } else {
                Medium::Air
            };
        };
        let side = (1u32 << FEEL) as f32;
        let at = at
            .to_array()
            .map(|v| (v * side).clamp(0.0, side - 1.0) as u64);
        let address = Address::from_grid(at, FEEL).expect("inside the cube");
        let link = around.tree.get(around.root, &address);
        let material = around.tree.material(link);
        material.map_or(Medium::Air, around.medium)
    }

    /// Is the cube all that there is? Then it does not matter how large the plant is in it.
    fn free(&self) -> bool {
        self.nest.is_none() && self.around.is_none()
    }

    /// The way nearest to the one wanted that has room. Zero if none has.
    fn way(&self, at: Vec3, wanted: Vec3, root: bool, scale: f32) -> Vec3 {
        let wanted = wanted.normalize_or(if root { -Vec3::Y } else { Vec3::Y });
        let margin = (self.leaf * scale).max(0.01);
        let stride = self.stride * scale;
        let mut best = (0.0, Vec3::ZERO);
        for i in 0..27 {
            let by = Vec3::new((i % 3) as f32, (i / 3 % 3) as f32, (i / 9) as f32) - 1.0;
            let way = (wanted + by * 0.9).normalize_or_zero();
            let to = at + way * stride;
            let inside = if !self.free() {
                to.min_element() > margin && to.max_element() < 1.0 - margin
            } else if root {
                // Roots have a bowl, as the plant does not get smaller for them.
                let bowl = Vec3::new(0.47, (self.foot.y - 0.01).max(0.01), 0.47);
                let away = (to - self.foot) / bowl;
                to.y < self.foot.y - 0.3 * stride && away.length_squared() < 1.0
            } else {
                true
            };
            let roomy = self.nest.is_none_or(|n| {
                let away = (to - self.foot) / (n.room - self.leaf * 0.8).max(Vec3::splat(1e-3));
                away.length_squared() < 1.0
            });
            if way == Vec3::ZERO || !inside || !roomy {
                continue;
            }
            // From 0 to 2, so that anything with room is better than none.
            let mut score = 1.01 + way.dot(wanted);
            let on_the_way = [0.5, 1.0].map(|t| self.medium(at + way * stride * t));
            let here = on_the_way[1];
            if root {
                if on_the_way.contains(&Medium::Rock) {
                    continue;
                }
                // Bare roots reach down for the ground.
                if here == Medium::Air {
                    score = 0.1 + 0.1 * (1.0 - way.y);
                }
            } else {
                if on_the_way.iter().any(|m| *m != Medium::Air) {
                    continue;
                }
                if self.cling > 0.0 {
                    let beside = [Vec3::X, Vec3::Y, Vec3::Z];
                    let near = beside.iter().flat_map(|b| [*b, -*b]);
                    let holds = |b: Vec3| self.medium(to + b * stride) == Medium::Rock;
                    score += self.cling * near.clone().any(holds) as u32 as f32;
                }
            }
            if score > best.0 {
                best = (score, way);
            }
        }
        best.1
    }

    /// A bud as its cell feels it.
    fn feel(&self, part: &Part, value: &Value) -> Report {
        let (above, scale) = (&value.above, value.scale);
        let order = part.order.min(2) as usize;
        let id = hash(part.id as i32, part.root as i32, self.individual);
        let along = (part.to - part.from).normalize_or(Vec3::Y);
        let across = if along.x.abs() < 0.7 {
            Vec3::X
        } else {
            Vec3::Z
        };
        let u = along.cross(across).normalize_or(Vec3::X);
        let v = u.cross(along);
        let turn = part.nth as f32 * TWIST + 0.2 * chance(id, 1);
        let p = circle(turn);
        let angle = self.angle[order];
        let side = along * (1.0 - angle) + (u * p.x + v * p.y) * angle;
        let free = if part.order == 0 && !part.root {
            1.0 - self.straight
        } else {
            1.0
        };
        // What forks off is of the next order.
        let orders = [order, (order + 1).min(2)];
        let bends = if part.root {
            // Main roots spread, and all go down a little.
            [Vec3::new(0.0, -0.12, 0.0); 2]
        } else {
            let [x, z] = light::lighter(above);
            let light = Vec3::new(x, 0.0, z) * self.seek;
            [free, 1.0].map(|f| light * f)
        };
        let ways = [(along, 10, free), (side.normalize_or(along), 20, 1.0)];
        let ways = [0, 1].map(|end| {
            let (way, salt, free) = ways[end];
            let by = [0, 1, 2].map(|a| 2.0 * chance(id, salt + a) - 1.0);
            let mut way = way + bends[end] + Vec3::from_array(by) * self.wander * free;
            if !part.root {
                way.y += self.rise[orders[end]];
            }
            self.way(part.to, way, part.root, scale)
        });
        let light = match part.root {
            true if self.medium(part.to) == Medium::Soil => 1.0,
            true => 0.3,
            false => (1.0 - self.shade * shaded(value)).max(0.0),
        };
        Report {
            id: part.id,
            at: part.to,
            light,
            ways,
        }
    }

    /// A stem, and roots all around it.
    fn sprout(&self) -> Vec<Piece> {
        let mut plan = Vec::new();
        if let Some(nest) = self.nest {
            // It goes on as the limb did, and to all sides.
            let around = (0..4).map(|i| {
                let p = circle(chance(self.individual, 1) + i as f32 / 4.0);
                Vec3::new(p.x, 0.25, p.y) + nest.along * 0.3
            });
            for way in std::iter::once(nest.along).chain(around) {
                let way = self.way(self.foot, way, false, 1.0);
                if way != Vec3::ZERO {
                    let to = self.foot + way * self.stride;
                    plan.push(self.piece(plan.len(), [0, 2], [self.foot, to], false, (0, 1.0)));
                }
            }
            return plan;
        }
        let up = Vec3::Y * self.stride;
        for i in 0..self.stems {
            let turn = chance(self.individual, 8) + i as f32 / self.stems as f32;
            let p = circle(turn + 0.1 * chance(self.individual, 9 + i));
            // One alone leans as well, but less.
            let lean = self.splay * if self.stems > 1 { 1.0 } else { 0.3 };
            let way = (Vec3::Y + Vec3::new(p.x, 0.0, p.y) * lean).normalize();
            let to = self.foot + way * self.stride;
            plan.push(self.piece(plan.len(), [0, 0], [self.foot, to], false, (0, 1.0)));
        }
        if self.roots > 0.0 {
            let start = chance(self.individual, 1);
            for i in 0..4 {
                let turn = start + (i as f32 + 0.5 * chance(self.individual, 2 + i)) / 4.0;
                let p = circle(turn);
                // From a little above the ground, so that they show at the foot.
                let from = self.foot + up * 0.25;
                let way = self.way(self.foot, Vec3::new(p.x, -0.45, p.y), true, 1.0);
                let to = self.foot + way * self.stride;
                plan.push(self.piece(plan.len(), [0, 0], [from, to], true, (0, 1.0)));
            }
        }
        plan
    }

    fn piece(
        &self,
        id: usize,
        [nth, order]: [u16; 2],
        [from, to]: [Vec3; 2],
        root: bool,
        (born, scale): (u32, f32),
    ) -> Piece {
        let part = Part {
            from,
            to,
            radius: [self.twig; 2],
            id: id as u32,
            nth,
            leaf: 0.0,
            root,
            buds: true,
            order: order as u8,
        };
        // Limbs may hang lower than where they left the trunk, but not creep on the ground.
        let height = to.y - self.foot.y;
        let low = !root && height < self.clear * scale * if order == 0 { 1.0 } else { 0.5 };
        let creeps = !root && order > 0 && self.free() && height < 0.035;
        Piece {
            part,
            ends: match (creeps, low) {
                (true, _) => [Bud::Dead; 2],
                (_, true) => [Bud::Waits, Bud::Dead],
                _ => [Bud::Waits; 2],
            },
            born,
            dead: false,
        }
    }

    /// One year, by what the cells tell. False if nothing grew or died.
    fn grow(&self, plan: &mut Vec<Piece>, reports: &[Report], year: u32, scale: &mut f32) -> bool {
        let mut told = vec![Report::default(); plan.len()];
        for report in reports {
            told[report.id as usize] = *report;
        }
        // What each bud has, and all that grows from it. Those that came later are further on.
        let has = |plan: &[Piece], sums: &[[f32; 2]], i: usize, end: usize| match plan[i].ends[end]
        {
            Bud::Waits if told[i].ways[end] != Vec3::ZERO => [told[i].light, 0.0],
            Bud::Grew(to) => sums[to as usize],
            _ => [0.0; 2],
        };
        let mut sums = vec![[0.0f32; 2]; plan.len()];
        let mut changed = false;
        for i in (0..plan.len()).rev() {
            if plan[i].dead {
                continue;
            }
            // The side branch may cost more than it brings.
            if let Bud::Grew(to) = plan[i].ends[1] {
                let [light, size] = sums[to as usize];
                let old = year > plan[to as usize].born + 3;
                if old && !plan[i].part.root && light < self.shed * size {
                    kill(plan, to as usize);
                    plan[i].ends[1] = Bud::Dead;
                    changed = true;
                }
            }
            let [a, b] = [0, 1].map(|end| has(plan, &sums, i, end));
            sums[i] = [a[0] + b[0], a[1] + b[1] + 1.0];
        }

        // Vigour goes the other way, and is shared where wood forks.
        let feet = |root: bool| -> f32 {
            let feet = plan.iter().zip(&sums);
            let feet = feet.filter(|(p, _)| p.part.nth == 0 && p.part.root == root);
            feet.map(|(_, s)| s[0]).sum()
        };
        let (crown, below) = (feet(false), feet(true));
        let mut vigour = vec![0.0f32; plan.len()];
        for i in 0..told.len() {
            let Piece {
                part, ends, dead, ..
            } = plan[i];
            if dead {
                continue;
            }
            if part.nth == 0 {
                let share = if part.root {
                    self.roots * crown / below.max(1e-6)
                } else {
                    1.0
                };
                vigour[i] = self.vigour * share * sums[i][0];
            }
            let leading = if part.root {
                0.6
            } else {
                self.leading(part.order, year)
            };
            let [on, side] = [0, 1].map(|end| has(plan, &sums, i, end)[0]);
            let (on, side) = (on * leading, side * (1.0 - leading));
            let all = on + side;
            if all <= 0.0 {
                continue;
            }
            for (end, share) in [on / all, side / all].into_iter().enumerate() {
                let gets = vigour[i] * share;
                match ends[end] {
                    Bud::Grew(to) => vigour[to as usize] = gets,
                    Bud::Waits if gets >= 1.0 && share > 0.0 && plan.len() < MOST => {
                        let order = part.order as u16 + end as u16;
                        let own = if part.root {
                            1.0
                        } else {
                            self.length[order.min(2) as usize]
                        };
                        let length = self.stride * *scale * own * (0.5 + 0.25 * gets.min(3.0));
                        let to = part.to + told[i].ways[end] * length;
                        let id = plan.len();
                        let nth = [part.nth + 1, order];
                        plan.push(self.piece(id, nth, [part.to, to], part.root, (year, *scale)));
                        plan[i].ends[end] = Bud::Grew(id as u32);
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        if changed {
            self.thicken(plan, &told, year, *scale);
            if self.free() {
                if self.sag > 0.0 {
                    self.bend(plan, year);
                }
                *scale *= self.fit(plan);
            }
        }
        changed
    }

    /// Share of vigour that goes straight on.
    fn leading(&self, order: u8, year: u32) -> f32 {
        let [trunk, limb, _] = self.leading;
        if order > 0 {
            return limb;
        }
        // It gives up its lead in the course of a few years.
        let until = self.lead_until * self.years as f32;
        let late = ((year as f32 - until) / 3.0).clamp(0.0, 1.0);
        trunk + (limb.min(trunk) - trunk) * late
    }

    /// Limbs go down under what they bear, as long as they are young.
    fn bend(&self, plan: &mut [Piece], year: u32) {
        for i in 0..plan.len() {
            let Piece {
                part, ends, born, ..
            } = plan[i];
            if part.root || plan[i].dead {
                continue;
            }
            let whole = part.to - part.from;
            let length = whole.length();
            let mut to = part.to;
            if part.order > 0 && length > 0.0 {
                let along = whole / length;
                let flat = (1.0 - along.y * along.y).max(0.0).sqrt();
                let age = (year - born) as f32;
                // Thick wood is what bears much.
                let load = (part.radius[1] / self.twig).min(6.0) / 6.0;
                let by = self.sag * (0.08 + 0.25 * load) * flat / (1.0 + 0.5 * age);
                to = part.from + (along - Vec3::Y * by).normalize_or(along) * length;
            }
            // It lies on the ground rather than going into it.
            to.y = to.y.max(self.foot.y + 0.01);
            plan[i].part.to = to;
            for end in ends {
                if let Bud::Grew(next) = end {
                    let next = &mut plan[next as usize].part;
                    next.to += to - next.from;
                    next.from = to;
                }
            }
        }
    }

    /// Make all of it smaller if it gets out of the cube. Gives by how much.
    fn fit(&self, plan: &mut [Piece]) -> f32 {
        let mut most = 0.0f32;
        for Piece { part, .. } in plan.iter().filter(|p| !p.dead && !p.part.root) {
            let size =
                (part.leaf * Vec3::new(1.0, self.flat, 1.0)).max(Vec3::splat(part.radius[1]));
            let away = part.to - self.foot;
            let side = (away.x.abs() + size.x).max(away.z.abs() + size.z) / 0.49;
            most = most.max(side).max((away.y + size.y) / (0.99 - self.foot.y));
        }
        if most <= 1.0 {
            return 1.0;
        }
        let by = SPARE / most;
        for Piece { part, .. } in plan {
            part.from = self.foot + (part.from - self.foot) * by;
            part.to = self.foot + (part.to - self.foot) * by;
            part.radius = part.radius.map(|r| r * by);
            part.leaf *= by;
        }
        by
    }

    /// Wood is thicker the more twigs it bears, and the young bear leaves.
    fn thicken(&self, plan: &mut [Piece], told: &[Report], year: u32, scale: f32) {
        let mut twigs = vec![0.0f32; plan.len()];
        for i in (0..plan.len()).rev() {
            let borne = plan[i].ends.iter().map(|end| match end {
                Bud::Grew(to) => twigs[*to as usize],
                _ => 0.0,
            });
            twigs[i] = borne.sum::<f32>().max(1.0);
            // To the power of 3/8, a little less than if wood kept its area. Square roots
            // are the same on every machine, and powers are not.
            let fourth = twigs[i].sqrt().sqrt();
            let part = &mut plan[i].part;
            // It never gets thinner, even if it lost a branch.
            part.radius[1] = (self.twig * scale * fourth * fourth.sqrt()).max(part.radius[1]);
            part.radius[0] = part.radius[1];
        }
        for i in 0..plan.len() {
            let Piece {
                part, ends, born, ..
            } = plan[i];
            for end in ends {
                if let Bud::Grew(to) = end {
                    let next = &mut plan[to as usize].part;
                    next.radius[0] = part.radius[1].min(next.radius[1] * 1.3);
                }
            }
            let part = &mut plan[i].part;
            part.buds = ends.contains(&Bud::Waits);
            // Those that rest in the light keep theirs.
            let rests =
                !matches!(ends[0], Bud::Grew(_)) && told.get(i).is_some_and(|t| t.light > 0.3);
            let leafy = !part.root && (rests || year < born + self.leaf_years);
            part.leaf = if leafy {
                self.leaf * scale * (0.75 + 0.5 * chance(part.id, self.individual))
            } else {
                0.0
            };
        }
    }

    fn leaves(&self, part: &Part, shade: f32) -> Option<Lump> {
        (part.leaf > 0.0).then(|| Lump {
            at: part.to,
            size: Vec3::new(part.leaf, part.leaf * self.flat, part.leaf),
            id: hash(part.id as i32, 1, self.individual),
            rough: self.rough,
            withered: 0.5 * self.shade * shade,
        })
    }

    /// The strongest of wood and leaves in a cell.
    fn hits(&self, value: &Value, cell: Cell, drawn: bool) -> (Hit, Hit) {
        let (middle, half) = (cell.middle(), cell.size() / 2.0);
        let shade = shaded(value);
        let (mut wood, mut leaves) = (Hit::Outside, Hit::Outside);
        for part in &value.parts {
            let hit = self.wood(part, middle, half);
            wood = if hit > wood { hit } else { wood };
            if drawn && self.hidden.get(part.id as usize) == Some(&true) {
                continue;
            }
            if let Some(lump) = self.leaves(part, shade) {
                let hit = lump.hit(middle, half, leaves < Hit::Within);
                leaves = if hit > leaves { hit } else { leaves };
            }
        }
        (wood, leaves)
    }

    fn wood(&self, part: &Part, middle: Vec3, half: f32) -> Hit {
        let flare = part.nth == 0 && !part.root && self.nest.is_none();
        limb([part.from, part.to], part.radius, flare, true, middle, half)
    }
}

impl Form<Living> {
    /// How much is over a cube, as cells of the grown plant at its top know it.
    fn shade_over(&self, corner: Vec3, size: f32) -> Map {
        let part = |i: usize| (i as f32 + 0.5) / MAP as f32;
        std::array::from_fn(|z| {
            std::array::from_fn(|x| {
                let at = corner + Vec3::new(part(x), 1.0, part(z)) * size;
                let (value, cell) = self.find(at.min(Vec3::splat(1.0 - 1e-6)));
                let inside = (at / cell.size()).fract() * MAP as f32;
                value.above[(inside.z as usize).min(MAP - 1)][(inside.x as usize).min(MAP - 1)]
            })
        })
    }
}

/// As if the plant were as large as its numbers say: leaves of a smaller one are thinner.
fn shaded(value: &Value) -> f32 {
    light::shade(&value.above) / value.scale.max(1e-3)
}

fn kill(plan: &mut [Piece], first: usize) {
    let mut open = vec![first];
    while let Some(i) = open.pop() {
        plan[i].dead = true;
        open.extend(plan[i].ends.iter().filter_map(|end| match end {
            Bud::Grew(to) => Some(*to as usize),
            _ => None,
        }));
        plan[i].ends = [Bud::Dead; 2];
    }
}

/// Is the end of it in the cell?
fn ends_in(part: &Part, cell: Cell) -> bool {
    let side = (1u32 << cell.depth) as f32;
    part.to.to_array().map(|v| (v * side) as u32) == cell.at
}

impl Rule for Living {
    type Value = Value;

    fn next(&self, input: Input<Value>) -> Value {
        let Input {
            parent,
            own,
            children,
            heard,
            cell,
        } = input;
        let mut value = Value::default();
        if heard && let Some(children) = children {
            value.leafy = light::gather(children.map(|c| &c.leafy));
            let reports = children.iter().flat_map(|c| &c.reports);
            value.reports = reports.copied().collect();
        }
        if let Some(parent) = parent {
            let (octant, size) = (cell.octant(), cell.size());
            let (middle, half) = (cell.middle(), size / 2.0);
            let reaches = |part: &Part, shade: f32| {
                (part.buds && ends_in(part, cell))
                    || self.wood(part, middle, half) != Hit::Outside
                    || self
                        .leaves(part, shade)
                        .is_some_and(|l| l.hit(middle, half, false) != Hit::Outside)
            };
            // Shade takes long to work out, and no part reaches further with it.
            let inside = parent.parts.iter().filter(|p| reaches(p, 0.0));
            value.parts = inside.copied().collect();
            if !heard && value.parts.is_empty() {
                return value;
            }
            value.above = light::above(&parent.above, &parent.leafy, octant, size);
            value.scale = parent.scale;
            let shade = shaded(&value);
            value.parts.retain(|p| reaches(p, shade));
        } else {
            (value.plan, value.year, value.scale) = match own {
                Some(own) => (own.plan.clone(), own.year, own.scale),
                None => {
                    let mut plan = self.sprout();
                    self.thicken(&mut plan, &[], 0, 1.0);
                    (plan, 0, 1.0)
                }
            };
            if let Some(nest) = &self.nest {
                value.above = nest.above;
            }
            // Only when the cells of all buds have told of them.
            let buds = value.plan.iter().filter(|p| !p.dead && p.part.buds);
            let mut waits = vec![false; value.plan.len()];
            buds.for_each(|p| waits[p.part.id as usize] = true);
            let plan = &value.plan;
            // Those from before the plant moved are late.
            let holds = |r: &Report| {
                let id = r.id as usize;
                waits.get(id) == Some(&true) && plan[id].part.to == r.at
            };
            value.reports.retain(holds);
            let all = waits.iter().filter(|w| **w).count();
            if value.year < self.years && all > 0 && value.reports.len() == all {
                let year = value.year + 1;
                if self.grow(&mut value.plan, &value.reports, year, &mut value.scale) {
                    value.year = year;
                }
            }
            let living = value.plan.iter().filter(|p| !p.dead);
            value.parts = living.map(|p| p.part).collect();
        }
        if heard && children.is_none() {
            if !value.parts.is_empty() {
                value.leafy = light::even(self.hits(&value, cell, false).1);
            }
            if cell.depth == self.form_depth {
                let buds = value.parts.iter().filter(|p| p.buds && ends_in(p, cell));
                value.reports = buds.map(|p| self.feel(p, &value)).collect();
            }
        }
        value
    }

    fn concerns(&self, old: &Value, new: &Value, octant: usize) -> bool {
        let under = octant & 2 == 0 && old.leafy[0] != new.leafy[0];
        under || old.above != new.above || old.parts != new.parts
    }

    fn look(&self, value: &Value, cell: Cell) -> Look {
        let (wood, leaves) = self.hits(value, cell, true);
        let look = shape::look(wood, leaves, shaded(value), cell, false);
        // Buds are felt at the form depth, also those inside of something. And where clumps may
        // take the place of leaves, there may be wood in them.
        let buds = || {
            let mut parts = value.parts.iter();
            parts.any(|p| p.buds && ends_in(p, cell) || self.clumps > 0 && p.leaf > 0.0)
        };
        match look {
            Look::Full(material) if cell.depth < self.form_depth && buds() => {
                Look::Open(Some(material))
            }
            Look::Empty if cell.depth < self.form_depth && buds() => Look::Open(None),
            look => look,
        }
    }
}
