//! Models of the plants, grown as in [`crate::grow`]: a form for each species, in a few
//! individuals and levels of detail. They are made in the background: by threads, or on
//! the web a little in each frame. Until then the old ones are shown.

use atom::{Octree, Symmetry};
use atom_render::{
    contour,
    mesh::{Mesh, Vertex, View},
    models::Library,
};
use glam::Vec3;

use super::{DETAILS, Random, Species, Species::*, VARIANTS, blob, hash};
use crate::grow::{Cell, Grid, Grows, LEAF, OTHER, PALETTE, recipe::Recipe};

/// What a species is grown from.
pub struct Habit {
    pub species: Species,
    pub name: &'static str,
    /// See [`Recipe::parse`].
    form: &'static str,
    /// In metres.
    pub height: f32,
    /// Leaves are white and take the colour of the instance; the rest has its own.
    wood: [f32; 3],
    /// From the finest model to the coarsest.
    details: [Build; DETAILS],
    /// How far the foot goes into the ground, which may slope.
    sunk: f32,
}

const BARK: [f32; 3] = [104.0, 80.0, 58.0];
/// How a grown form becomes a model.
#[derive(Clone, Copy)]
enum Build {
    /// Its surface, with two to this many cells along the plant.
    Cells(u8),
    /// See [`outline`]: sides and rings.
    Outline(usize, usize),
    /// See [`blades`]: how many.
    Blades(usize),
}

use Build::*;

/// Forms flatter than this share of their width are not as tall as they should be, as
/// they would be too wide.
const FLATTEST: f32 = 0.3;

const TREE: [Build; DETAILS] = [Cells(6), Cells(4), Outline(7, 5), Outline(4, 3)];
const LOW: [Build; DETAILS] = [Cells(5), Cells(3), Outline(5, 3), Outline(4, 3)];
const BLADES: [Build; DETAILS] = [Blades(14), Blades(8), Blades(5), Blades(3)];

const fn habit(
    (species, name): (Species, &'static str),
    form: &'static str,
    height: f32,
    wood: [f32; 3],
    details: [Build; DETAILS],
    sunk: f32,
) -> Habit {
    Habit {
        species,
        name,
        form,
        height,
        wood,
        details,
        sunk,
    }
}

/// All species but rocks, in the order of [`Species`].
#[rustfmt::skip]
pub const HABITS: [Habit; 15] = [
    habit((Oak, "oak"), "tree:4539", 11.0, BARK, TREE, 0.8),
    habit((Birch, "birch"), "tree:1703,thickness=0.05,spread=0.4,rise=0.3,leaf-size=0.18,leaf-flat=1.2", 12.5, [214.0, 210.0, 200.0], TREE, 0.8),
    habit((Spruce, "spruce"), "conifer:2803", 15.0, BARK, TREE, 0.8),
    habit((SnowySpruce, "snowy-spruce"), "conifer:4672", 15.0, BARK, TREE, 0.8),
    habit((Pine, "pine"), "tree:5570,splay=0.1,thickness=0.05,levels=2,forks=5,along=0.3,shrink=0.5,leader=0.5,leaf-size=0.16,leaf-flat=0.5,shade=0.2", 17.0, [134.0, 88.0, 58.0], TREE, 0.8),
    habit((Jungle, "jungle-tree"), "tree:1364,thickness=0.05", 23.0, [112.0, 96.0, 76.0], TREE, 0.8),
    habit((Acacia, "acacia"), "tree:1027,spread=0.75,leaf-flat=0.4", 8.0, [110.0, 90.0, 68.0], TREE, 0.8),
    habit((Palm, "palm"), "tree:7,splay=0.3,thickness=0.05,levels=1,forks=11,along=0.05,spread=0.95,rise=-0.45,shrink=0.45,cone=0,leader=0,leaf-size=0.18,leaf-flat=0.3,leaf-rough=0.1,shade=0", 9.0, [140.0, 116.0, 84.0], TREE, 0.8),
    habit((Dead, "dead-tree"), "tree:5192,thickness=0.07,levels=3,shrink=0.7,leaf-size=0", 7.5, [150.0, 128.0, 104.0], TREE, 0.8),
    habit((Cactus, "cactus"), "branching:3,stems=1,splay=0,thickness=0.09,taper=0.9,levels=1,forks=3,along=0.5,spread=1,rise=0.8,shrink=0.45,cone=0,leader=0.6,order=0.3,leaf-size=0,green=1", 3.6, BARK, LOW, 0.3),
    habit((Shrub, "shrub"), "bush:675", 1.3, BARK, LOW, 0.25),
    habit((Fern, "fern"), "grass:665,splay=1,rise=-0.4", 0.8, BARK, BLADES, 0.1),
    habit((Reed, "reed"), "grass:869", 2.2, BARK, BLADES, 0.4),
    habit((Tuft, "tuft"), "grass:665", 0.5, BARK, BLADES, 0.05),
    habit((Flower, "flower"), "grass:22,green=0", 0.45, [84.0, 132.0, 58.0], BLADES, 0.05),
];

/// The form of each species, in the order of [`HABITS`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forms(pub [Recipe; HABITS.len()]);

impl Default for Forms {
    fn default() -> Self {
        Self(HABITS.map(|h| Recipe::parse(h.form).expect("the usual forms are valid")))
    }
}

impl Forms {
    fn place(name: &str) -> Result<usize, String> {
        let names = || HABITS.map(|h| h.name).join(", ");
        let at = HABITS.iter().position(|h| h.name == name);
        at.ok_or_else(|| format!("no plant {name}: try {}", names()))
    }

    pub fn get(&self, name: &str) -> Result<Recipe, String> {
        Ok(self.0[Self::place(name)?])
    }

    pub fn set(&mut self, name: &str, recipe: Recipe) -> Result<(), String> {
        self.0[Self::place(name)?] = recipe;
        Ok(())
    }

    /// What one of the individuals of a species is grown from.
    pub fn individual(&self, habit: usize, variant: usize) -> Recipe {
        let mut recipe = self.0[habit];
        recipe.individual = (recipe.individual + variant as u32) % 1000;
        recipe
    }

    /// Set one by text: NAME:FORM.
    pub fn read(&mut self, text: &str) -> Result<(), String> {
        let (name, form) = text.split_once(':').ok_or("a plant is NAME:FORM")?;
        self.set(name, Recipe::parse(form)?)
    }

    /// Names with the text of their forms, as JSON.
    pub fn json(&self) -> String {
        let forms = HABITS.iter().zip(&self.0);
        let forms: Vec<_> = forms
            .map(|(h, r)| format!("[{:?},{:?}]", h.name, r.text()))
            .collect();
        format!("[{}]", forms.join(","))
    }
}

/// A model in all its details, in metres.
type Made = [Shape; DETAILS];

#[derive(Clone, Default)]
pub struct Shape {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// One individual of one species to be made.
#[derive(Clone, Copy, PartialEq)]
struct Job {
    habit: usize,
    variant: usize,
    recipe: Recipe,
    smooth: bool,
}

impl Job {
    fn plant(&self) -> Work {
        Work {
            job: *self,
            form: self.recipe.plant(),
            made: Made::default(),
            details: 0,
        }
    }
}

/// A job that has been begun.
struct Work {
    job: Job,
    form: Box<dyn Grows>,
    made: Made,
    details: usize,
}

impl Work {
    /// A step of the form, or one detail. True when all is done.
    fn go_on(&mut self) -> bool {
        let steps = self.job.recipe.steps;
        if self.details == 0 && self.form.steps() < steps && self.form.step() {
            return false;
        }
        let habit = &HABITS[self.job.habit];
        self.made[self.details] = match habit.details[self.details] {
            Cells(level) => shape(&*self.form, habit, level, self.job.smooth),
            Outline(sides, rings) => outline(&self.form.grid(5), habit, sides, rings),
            Blades(count) => blades(&self.form.grid(5), habit, count),
        };
        self.details += 1;
        self.details == DETAILS
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn finish(mut self) -> Made {
        while !self.go_on() {}
        self.made
    }
}

/// A form as triangles, a plant's height tall.
pub fn shape(form: &dyn Grows, habit: &Habit, level: u8, smooth: bool) -> Shape {
    let mut tree = Octree::new(Symmetry::None);
    let root = form.part(Cell::ROOT, level, smooth, &mut tree);
    // Tells which material it is by its colour.
    let materials: [[u8; 3]; PALETTE.len()] = std::array::from_fn(|m| [m as u8, 0, 0]);
    let mesh = contour::build(
        &tree,
        root,
        &View {
            palette: &materials,
            eye: Vec3::ZERO,
            max_lod: level,
            detail: 0.0,
            tint_lod: false,
            outlines: false,
            smooth: smooth as u8 as f32,
        },
    );
    stand(mesh, habit)
}

fn stand(mesh: Mesh, habit: &Habit) -> Shape {
    let top = mesh.vertices.iter().map(|v| v.position[1]);
    let scale = habit.height / top.fold(FLATTEST, f32::max);
    let on_ground = |i: u32| mesh.vertices[i as usize].position[1] == 0.0;
    // Nobody sees it from below.
    let sides = mesh.indices.chunks(3);
    let sides = sides.filter(|t| !t.iter().all(|&i| on_ground(i)));
    let indices = sides.flatten().copied().collect();
    let vertices = mesh.vertices.iter().map(|v| {
        let [x, y, z] = v.position;
        let y = if y == 0.0 { -habit.sunk } else { y * scale };
        let material = v.color[0] as u16;
        let snowy = habit.species == SnowySpruce && v.normal[1] > 70;
        let color = match material {
            m if (LEAF..OTHER).contains(&m) && snowy => {
                let light = 0.92 + 0.02 * (m - LEAF) as f32;
                paint([238.0, 243.0, 248.0], light, false)
            }
            m if (LEAF..OTHER).contains(&m) => {
                let light = [0.66, 0.8, 0.92, 1.0][(m - LEAF) as usize];
                paint([255.0; 3], light, true)
            }
            m if m < LEAF => paint(habit.wood, 0.88 + 0.08 * m as f32, false),
            m => paint(PALETTE[m as usize].map(f32::from), 1.0, false),
        };
        Vertex {
            position: [(x - 0.5) * scale, y, (z - 0.5) * scale],
            normal: v.normal,
            color,
        }
    });
    Shape {
        vertices: vertices.collect(),
        indices,
    }
}

/// For those far away: rings around the leaves, as wide as they are in each direction,
/// and a trunk below.
fn outline(grid: &Grid, habit: &Habit, sides: usize, rings: usize) -> Shape {
    let is_leaf = |m: u16| (LEAF..OTHER).contains(&m);
    let at = |[x, y, z]: [usize; 3]| Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5);
    let has_leaves = grid.filled().any(|(_, m)| is_leaf(m));
    // Without leaves, all of it.
    let crown: Vec<Vec3> = grid
        .filled()
        .filter(|(_, m)| !has_leaves || is_leaf(*m))
        .map(|(p, _)| at(p))
        .collect();
    let mut shape = Shape::default();
    if crown.is_empty() {
        return shape;
    }
    let ends = |v: &mut dyn Iterator<Item = f32>| {
        v.fold((f32::MAX, 0.0f32), |(lo, hi), y| {
            (lo.min(y), hi.max(y + 1.0))
        })
    };
    let (low, high) = ends(&mut crown.iter().map(|p| p.y));
    let scale = habit.height / high.max(FLATTEST * grid.side() as f32);
    let foot = grid.side() as f32 / 2.0;
    let metres = |p: Vec3| {
        let y = if p.y == 0.0 { -habit.sunk } else { p.y * scale };
        Vec3::new((p.x - foot) * scale, y, (p.z - foot) * scale)
    };
    // Bare branches fill little of the space that they reach through.
    if !has_leaves && crown.len() * 12 < grid.side().pow(2) * high as usize {
        return limbs(&crown, habit, sides * (rings - 2), metres);
    }
    let mut face = |points: [Vec3; 3], out: Vec3, color: [u8; 4]| {
        let [a, b, c] = points;
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let normal = normal * if normal.dot(out) < 0.0 { -127.0 } else { 127.0 };
        let base = shape.vertices.len() as u32;
        shape.vertices.extend(points.map(|p| Vertex {
            position: p.to_array(),
            normal: [normal.x as i8, normal.y as i8, normal.z as i8, 0],
            color,
        }));
        shape.indices.extend([base, base + 1, base + 2]);
    };

    let layer = (high - low) / rings as f32;
    let mut last = Vec3::new(foot, 0.0, foot);
    let around: Vec<Vec<Vec3>> = (0..rings)
        .map(|ring| {
            let bottom = low + ring as f32 * layer;
            let near = || {
                let inside = move |p: &&Vec3| (bottom - 0.5..bottom + layer + 0.5).contains(&p.y);
                crown.iter().filter(inside)
            };
            let count = near().count();
            if count > 0 {
                last = near().sum::<Vec3>() / count as f32;
            }
            // Ends are at the bottom and top, and narrower than the middle of their layer.
            let share = ring as f32 / (rings - 1) as f32;
            let end = ring == 0 || ring == rings - 1;
            let middle = Vec3::new(last.x, low + share * (high - low), last.z);
            (0..sides)
                .map(|side| {
                    let out = super::circle(side as f32 / sides as f32);
                    let out = Vec3::new(out.x, 0.0, out.y);
                    let reach = near().map(|p| (*p - middle).dot(out)).fold(0.3, f32::max);
                    metres(middle + out * reach * if end { 0.6 } else { 0.95 })
                })
                .collect()
        })
        .collect();
    let axis = metres(Vec3::new(last.x, (low + high) / 2.0, last.z));
    let snowy = habit.species == SnowySpruce;
    // Without leaves it is of many colours, seen as one from afar.
    let colors = grid.filled().map(|(_, m)| match m {
        m if m < LEAF => Vec3::from(habit.wood),
        m => Vec3::from(PALETTE[m as usize].map(f32::from)),
    });
    let own = (colors.sum::<Vec3>() / crown.len() as f32).to_array();
    // Snow lies on every other ring, as on the tiers of the finer models.
    let tone = |light: f32, snow: bool| match (has_leaves, snowy && snow) {
        (true, true) => paint([200.0, 212.0, 214.0], light, false),
        (true, false) => paint([255.0; 3], light, true),
        (false, _) => paint(own, light, false),
    };
    for ring in 0..rings - 1 {
        // Darker below, as leaves under others are.
        let color = tone(
            0.78 + 0.21 * ring as f32 / (rings - 1) as f32,
            ring % 2 == 1,
        );
        for i in 0..sides {
            let j = (i + 1) % sides;
            let [a, b] = [around[ring][i], around[ring][j]];
            let [c, d] = [around[ring + 1][i], around[ring + 1][j]];
            let out = (a + d) / 2.0 - Vec3::new(axis.x, (a.y + d.y) / 2.0, axis.z);
            face([a, c, d], out, color);
            face([a, d, b], out, color);
        }
    }
    for (ring, out, light) in [(0, Vec3::NEG_Y, 0.7), (rings - 1, Vec3::Y, 0.95)] {
        // From afar nobody looks up into it.
        if ring == 0 && sides < 5 {
            continue;
        }
        for i in 1..sides - 1 {
            let r = &around[ring];
            face([r[0], r[i], r[i + 1]], out, tone(light, ring > 0));
        }
    }

    // As thick as the wood between the ground and the leaves is on average.
    let wood = grid
        .filled()
        .filter(|(p, m)| !is_leaf(*m) && (p[1] as f32) < low);
    let area = wood.count() as f32 / low.max(1.0);
    if has_leaves && area > 0.0 {
        let radius = (area * 0.4).sqrt() * scale;
        let top = metres(Vec3::new(last.x, low + 0.5 * layer, last.z));
        for i in 0..3 {
            let [p, q] = [i, i + 1].map(|i| {
                let p = super::circle((i % 3) as f32 / 3.0) * radius;
                Vec3::new(p.x, 0.0, p.y)
            });
            let sunk = Vec3::Y * habit.sunk;
            let color = paint(habit.wood, 0.95, false);
            face([p - sunk, top, q - sunk], p + q, color);
            if sides >= 5 {
                face([p - sunk, top + p, top], p + q, color);
            }
        }
    }
    shape
}

/// How thick the wood is at the height of a walker, as a radius in metres. 0 if there
/// is none.
pub fn trunk(recipe: &Recipe, habit: &Habit) -> f32 {
    let grid = recipe.grow().grid(6);
    let high = grid.filled().map(|(p, _)| p[1] + 1).max().unwrap_or(0);
    let scale = habit.height / (high as f32).max(FLATTEST * grid.side() as f32);
    // The lowest two metres, without what spreads at the foot.
    let layers = ((2.0 / scale) as usize).max(1);
    let wood = grid.filled().filter(|(p, m)| {
        let leaf = (LEAF..OTHER).contains(m) && habit.species != Cactus;
        !leaf && (1..=layers).contains(&p[1])
    });
    let area = wood.count() as f32 / layers as f32;
    (area * std::f32::consts::FRAC_1_PI).sqrt() * scale
}

/// A leafless tree from afar: a trunk and as many limbs to the tips that stand out most.
fn limbs(cells: &[Vec3], habit: &Habit, count: usize, metres: impl Fn(Vec3) -> Vec3) -> Shape {
    let mut shape = Shape::default();
    let color = paint(habit.wood, 0.95, false);
    let wide = habit.height * 0.03;
    let mut limb = |from: Vec3, to: Vec3, wide: f32| {
        // Two crossed blades, seen from all around.
        for across in [Vec3::X, Vec3::Z] {
            let points = [from - across * wide, from + across * wide, to];
            let base = shape.vertices.len() as u32;
            let normal = (points[1] - points[0])
                .cross(to - from)
                .normalize_or(Vec3::Y);
            // Towards the sun, as both sides are seen.
            let normal = normal
                * if normal.x + normal.z < 0.0 {
                    -127.0
                } else {
                    127.0
                };
            shape.vertices.extend(points.map(|p| Vertex {
                position: p.to_array(),
                normal: [normal.x as i8, normal.y as i8, normal.z as i8, 0],
                color,
            }));
            shape.indices.extend([base, base + 1, base + 2]);
        }
    };
    let top = cells.iter().copied().max_by(|a, b| a.y.total_cmp(&b.y));
    let top = metres(top.expect("some cells") + Vec3::Y);
    limb(Vec3::Y * -habit.sunk, top, wide);
    let fork = top * 0.45;
    let mut tips = vec![top];
    for _ in 1..count {
        let apart = |p: Vec3| {
            tips.iter()
                .fold(p.distance(fork), |d, t| d.min(p.distance(*t)))
        };
        let ends = cells.iter().map(|c| metres(*c)).filter(|p| p.y > fork.y);
        let Some(tip) = ends.max_by(|a, b| apart(*a).total_cmp(&apart(*b))) else {
            break;
        };
        limb(fork, tip, wide * 0.5);
        tips.push(tip);
    }
    shape
}

/// Grass: a blade from the foot to each of the tips that stand out most, lit like the
/// ground so that it blends into it.
fn blades(grid: &Grid, habit: &Habit, count: usize) -> Shape {
    let foot = grid.side() as f32 / 2.0;
    let is_leaf = |m: u16| (LEAF..OTHER).contains(&m);
    let cells: Vec<(Vec3, bool)> = grid
        .filled()
        .map(|([x, y, z], m)| {
            let [x, z] = [x, z].map(|v| v as f32 + 0.5 - foot);
            (Vec3::new(x, y as f32 + 1.0, z), is_leaf(m))
        })
        .collect();
    let high = cells
        .iter()
        .fold(FLATTEST * grid.side() as f32, |h, c| h.max(c.0.y));
    let scale = habit.height / high;
    let heads = cells.iter().any(|c| !c.1);
    let mut shape = Shape::default();
    let mut triangle = |points: [Vec3; 3], colors: [[u8; 4]; 3]| {
        let base = shape.vertices.len() as u32;
        shape.vertices.extend((0..3).map(|i| Vertex {
            position: points[i].to_array(),
            normal: [0, 127, 0, 0],
            color: colors[i],
        }));
        shape.indices.extend([base, base + 1, base + 2]);
    };
    // Fewer are wider, so that a tuft covers as much from afar.
    let wide = habit.height * 0.3 / (count as f32).sqrt();
    let mut tips: Vec<Vec3> = Vec::new();
    for _ in 0..count {
        // Far from the foot and from the tips there are.
        let apart = |p: Vec3| tips.iter().fold(p.length(), |d, t| d.min(p.distance(*t)));
        let worth = |p: Vec3| apart(p) * p.length();
        let Some((tip, _)) = cells
            .iter()
            .filter(|c| !heads || c.1)
            .copied()
            .max_by(|a, b| worth(a.0).total_cmp(&worth(b.0)))
        else {
            break;
        };
        tips.push(tip);
        let i = tips.len() as f32;
        let across = super::circle(0.618 * i);
        let across = Vec3::new(across.x, 0.0, across.y);
        let tip = tip * scale;
        let sunk = Vec3::Y * habit.sunk;
        let light = 0.86 + 0.03 * (i % 5.0);
        let (low, top) = match heads {
            true => (paint(habit.wood, 0.7, false), paint(habit.wood, 1.0, false)),
            false => (
                paint([255.0; 3], 0.62, true),
                paint([255.0; 3], light + 0.1, true),
            ),
        };
        let side = across * wide * if heads { 0.2 } else { 0.5 };
        triangle([-side - sunk, side - sunk, tip], [low, low, top]);
        if heads {
            let size = habit.height * 0.13;
            let color = [paint([255.0; 3], light + 0.1, true); 3];
            for across in [across, Vec3::new(-across.z, 0.0, across.x)] {
                let up = Vec3::Y * size;
                triangle([tip - across * size, tip + across * size, tip + up], color);
                triangle([tip - across * size, tip + across * size, tip - up], color);
            }
        }
    }
    shape
}

fn paint(color: [f32; 3], light: f32, tinted: bool) -> [u8; 4] {
    let [r, g, b] = color.map(|c| (c * light).clamp(0.0, 255.0) as u8);
    [r, g, b, if tinted { 255 } else { 0 }]
}

/// All models, and the making of those that are not as they should be.
pub struct Models {
    /// What each is, and how it was made.
    made: Vec<Option<(Job, Made)>>,
    wanted: Vec<Job>,
    maker: Maker,
    /// Something was made since the last library.
    fresh: bool,
    since: f64,
}

impl Models {
    pub fn new(forms: &Forms, smooth: bool) -> Self {
        let mut models = Self {
            made: vec![None; HABITS.len() * VARIANTS],
            wanted: Vec::new(),
            maker: Maker::default(),
            fresh: false,
            since: 0.0,
        };
        models.want(forms, smooth);
        models
    }

    /// Make these from now on. Those that are as wanted stay.
    pub fn want(&mut self, forms: &Forms, smooth: bool) {
        let job = |i: usize| {
            let (habit, variant) = (i / VARIANTS, i % VARIANTS);
            Job {
                habit,
                variant,
                recipe: forms.individual(habit, variant),
                smooth,
            }
        };
        self.wanted = (0..self.made.len()).map(job).collect();
        let missing = self.wanted.iter().zip(&self.made);
        let missing = missing.filter(|(job, made)| made.as_ref().is_none_or(|m| m.0 != **job));
        // One of each species first.
        let mut jobs: Vec<Job> = missing.map(|m| *m.0).collect();
        jobs.sort_by_key(|j| j.variant);
        self.maker = Maker::new(jobs);
    }

    /// How many are still to be made.
    pub fn missing(&self) -> usize {
        let done = |(job, made): &(&Job, &Option<(Job, Made)>)| {
            made.as_ref().is_some_and(|m| m.0 == **job)
        };
        self.wanted.len() - self.wanted.iter().zip(&self.made).filter(done).count()
    }

    /// Make some, for about `budget_ms`. Gives all when there are new ones to show.
    pub fn work(&mut self, budget_ms: f64) -> Option<Library> {
        for (job, made) in self.maker.work(budget_ms) {
            self.made[job.habit * VARIANTS + job.variant] = Some((job, made));
            self.fresh = true;
        }
        // Not for each of them, as all are uploaded again.
        let now = crate::now_ms();
        if !self.fresh || (self.missing() > 0 && now - self.since < 400.0) {
            return None;
        }
        (self.fresh, self.since) = (false, now);
        Some(self.library())
    }

    fn library(&self) -> Library {
        let mut library = Library::default();
        let rocks: Vec<Made> = (0..VARIANTS).map(rock).collect();
        for species in Species::ALL {
            let habit = HABITS.iter().position(|h| h.species == species);
            for (variant, rock) in rocks.iter().enumerate() {
                let of = |v: usize| self.made[habit? * VARIANTS + v].as_ref().map(|m| &m.1);
                // Another one stands in for what is not made yet.
                let made = match habit {
                    Some(_) => of(variant).or_else(|| (0..VARIANTS).find_map(of)),
                    None => Some(rock),
                };
                for detail in 0..DETAILS {
                    let first = library.indices.len() as u32;
                    let base = library.vertices.len() as u32;
                    if let Some(shape) = made.map(|m| &m[detail]) {
                        library.vertices.extend(&shape.vertices);
                        library
                            .indices
                            .extend(shape.indices.iter().map(|i| i + base));
                    }
                    let count = library.indices.len() as u32 - first;
                    library.ranges.push((first, count));
                }
            }
        }
        let far = library.vertices.iter();
        let far = far.map(|v| Vec3::from_array(v.position).length());
        // Before anything is made, as large as they may get.
        library.tallest = far.fold(30.0, f32::max);
        library
    }
}

pub fn rock(variant: usize) -> Made {
    std::array::from_fn(|detail| {
        let mut random = Random(hash(Rock as i32, variant as i32, 77) | 1);
        let radius = Vec3::new(
            random.within(0.6, 1.1),
            random.within(0.4, 0.8),
            random.within(0.6, 1.0),
        );
        let mut shape = Shape::default();
        let fineness = [2, 1, 1, 0][detail];
        blob(
            &mut shape,
            Vec3::Y * 0.15,
            radius,
            fineness,
            0.25,
            &mut random,
        );
        shape
    })
}

/// Does jobs in turn, a little at a time.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct Maker {
    /// The next one last.
    jobs: Vec<Job>,
    work: Option<Work>,
}

#[cfg(target_arch = "wasm32")]
impl Maker {
    fn new(mut jobs: Vec<Job>) -> Self {
        jobs.reverse();
        Self { jobs, work: None }
    }

    fn work(&mut self, budget_ms: f64) -> Vec<(Job, Made)> {
        let start = crate::now_ms();
        let mut done = Vec::new();
        loop {
            let Some(mut work) = self
                .work
                .take()
                .or_else(|| self.jobs.pop().map(|j| j.plant()))
            else {
                return done;
            };
            if work.go_on() {
                done.push((work.job, work.made));
            } else {
                self.work = Some(work);
            }
            if crate::now_ms() - start >= budget_ms {
                return done;
            }
        }
    }
}

/// Does jobs on threads.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Maker {
    left: usize,
    results: Option<std::sync::mpsc::Receiver<(Job, Made)>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Maker {
    fn new(jobs: Vec<Job>) -> Self {
        use std::sync::{Arc, Mutex, mpsc};
        let left = jobs.len();
        let (send, results) = mpsc::channel();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
        let jobs = Arc::new(Mutex::new(jobs.into_iter()));
        // One is left for the window.
        for _ in 0..threads.saturating_sub(1).clamp(1, left.max(1)) {
            let (jobs, send) = (jobs.clone(), send.clone());
            std::thread::spawn(move || {
                loop {
                    let job = jobs.lock().unwrap().next();
                    let Some(job) = job else { return };
                    // Nobody listens any more once others are wanted.
                    if send.send((job, job.plant().finish())).is_err() {
                        return;
                    }
                }
            });
        }
        Self {
            left,
            results: Some(results),
        }
    }

    /// Waits for all if there is no end to the budget.
    fn work(&mut self, budget_ms: f64) -> Vec<(Job, Made)> {
        let Some(results) = &self.results else {
            return Vec::new();
        };
        let done: Vec<_> = if budget_ms.is_infinite() {
            results.iter().take(self.left).collect()
        } else {
            results.try_iter().collect()
        };
        self.left -= done.len();
        done
    }
}
