//! What plants are grown from, as in [`crate::grow`]: a form for each species, in a few
//! individuals. Trees, bushes and cacti become cells, see [`super::cells`]; here are models
//! of the rest, in a few levels of detail. They are made in the background: by threads, or on
//! the web a little in each frame. Until then the old ones are shown.

use glam::Vec3;
use lohko_render::{mesh::Vertex, models::Library};

use super::{DETAILS, Species, Species::*, VARIANTS};
use crate::grow::{Grid, Grows, LEAF, OTHER, recipe::Recipe};

/// What a species is grown from.
pub struct Habit {
    pub species: Species,
    pub name: &'static str,
    /// See [`Recipe::parse`].
    form: &'static str,
    /// In metres.
    pub height: f32,
    /// Leaves are white and take the colour of the instance; the rest has its own.
    pub wood: [f32; 3],
    /// How far the foot goes into the ground, which may slope.
    pub sunk: f32,
}

const BARK: [f32; 3] = [104.0, 80.0, 58.0];
/// Blades of a tuft, from the finest model to the coarsest.
const BLADES: [usize; DETAILS] = [14, 8, 5, 3];

/// Forms flatter than this share of their width are not as tall as they should be, as
/// they would be too wide.
pub const FLATTEST: f32 = 0.3;

const fn habit(
    (species, name): (Species, &'static str),
    form: &'static str,
    height: f32,
    wood: [f32; 3],
    sunk: f32,
) -> Habit {
    Habit {
        species,
        name,
        form,
        height,
        wood,
        sunk,
    }
}

/// All species but stones, in the order of [`Species`].
#[rustfmt::skip]
pub const HABITS: [Habit; 15] = [
    habit((Oak, "oak"), "tree:4539", 11.0, BARK, 0.8),
    habit((Birch, "birch"), "tree:1703,thickness=0.05,spread=0.4,rise=0.3,leaf-size=0.18,leaf-flat=1.2", 12.5, [214.0, 210.0, 200.0], 0.8),
    habit((Spruce, "spruce"), "conifer:2803", 15.0, BARK, 0.8),
    habit((SnowySpruce, "snowy-spruce"), "conifer:4672", 15.0, BARK, 0.8),
    habit((Pine, "pine"), "tree:5570,splay=0.1,thickness=0.05,levels=2,forks=5,along=0.3,shrink=0.5,leader=0.5,leaf-size=0.16,leaf-flat=0.5,shade=0.2", 17.0, [134.0, 88.0, 58.0], 0.8),
    habit((Jungle, "jungle-tree"), "tree:1364,thickness=0.05", 23.0, [112.0, 96.0, 76.0], 0.8),
    habit((Acacia, "acacia"), "tree:1027,spread=0.75,leaf-flat=0.4", 8.0, [110.0, 90.0, 68.0], 0.8),
    habit((Palm, "palm"), "tree:7,splay=0.3,thickness=0.05,levels=1,forks=11,along=0.05,spread=0.95,rise=-0.45,shrink=0.45,cone=0,leader=0,leaf-size=0.18,leaf-flat=0.3,leaf-rough=0.1,shade=0", 9.0, [140.0, 116.0, 84.0], 0.8),
    habit((Dead, "dead-tree"), "tree:5192,thickness=0.07,levels=3,shrink=0.7,leaf-size=0", 7.5, [150.0, 128.0, 104.0], 0.8),
    habit((Cactus, "cactus"), "branching:3,stems=1,splay=0,thickness=0.09,taper=0.9,levels=1,forks=3,along=0.5,spread=1,rise=0.8,shrink=0.45,cone=0,leader=0.6,order=0.3,leaf-size=0,green=1", 3.6, BARK, 0.3),
    habit((Shrub, "shrub"), "bush:675", 1.3, BARK, 0.25),
    habit((Fern, "fern"), "grass:665,splay=1,rise=-0.4", 0.8, BARK, 0.1),
    habit((Reed, "reed"), "grass:869", 2.2, BARK, 0.4),
    habit((Tuft, "tuft"), "grass:665", 0.5, BARK, 0.05),
    habit((Flower, "flower"), "grass:22,green=0", 0.45, [84.0, 132.0, 58.0], 0.05),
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
        self.made[self.details] = blades(&self.form.grid(5), habit, BLADES[self.details]);
        self.details += 1;
        self.details == DETAILS
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn finish(mut self) -> Made {
        while !self.go_on() {}
        self.made
    }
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

/// A pebble: a ball of a few corners, each pushed in or out, that lies flat and partly in the
/// ground. It is as wide as a hand.
fn stone(variant: usize, detail: usize) -> Shape {
    let around = [7, 5, 4, 3][detail];
    let mut random = super::Random(crate::landscape::hash(variant as i32, 0, 78) | 1);
    let wide = 0.07;
    let flat = random.within(0.5, 0.8);
    let long = random.within(1.0, 1.5);
    let mut ring = |high: f32, out: f32| -> Vec<Vec3> {
        let corner = |i: usize| {
            let at = super::circle(i as f32 / around as f32) * out * random.within(0.8, 1.2);
            Vec3::new(at.x * long, high * flat, at.y) * wide
        };
        (0..around).map(corner).collect()
    };
    let (foot, belly) = (ring(-0.5, 0.8), ring(0.25, 1.0));
    let shoulder = ring(0.8, 0.55);
    let top = Vec3::new(0.0, flat, 0.0) * wide;
    let mut shape = Shape::default();
    let mut triangle = |corners: [Vec3; 3]| {
        let [a, b, c] = corners;
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let [x, y, z] = (normal * 127.0).to_array().map(|v| v as i8);
        let base = shape.vertices.len() as u32;
        shape.vertices.extend(corners.map(|p| Vertex {
            position: p.to_array(),
            normal: [x, y, z, 0],
            color: paint([255.0; 3], 0.85 + 0.15 * normal.y, true),
        }));
        shape.indices.extend([base, base + 1, base + 2]);
    };
    for i in 0..around {
        let j = (i + 1) % around;
        for [low, high] in [[&foot, &belly], [&belly, &shoulder]] {
            triangle([low[i], high[i], high[j]]);
            triangle([low[i], high[j], low[j]]);
        }
        triangle([shoulder[i], top, shoulder[j]]);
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
    pub fn new(forms: &Forms) -> Self {
        let mut models = Self {
            made: vec![None; HABITS.len() * VARIANTS],
            wanted: Vec::new(),
            maker: Maker::default(),
            fresh: false,
            since: 0.0,
        };
        models.want(forms);
        models
    }

    /// Make these from now on. Those that are as wanted stay.
    pub fn want(&mut self, forms: &Forms) {
        let job = |i: usize| {
            let (habit, variant) = (i / VARIANTS, i % VARIANTS);
            Job {
                habit,
                variant,
                recipe: forms.individual(habit, variant),
            }
        };
        let instances = |i: &usize| !HABITS[i / VARIANTS].species.is_ground();
        self.wanted = (0..self.made.len()).filter(instances).map(job).collect();
        let missing = self.wanted.iter().filter(|job| !self.is_made(job));
        // One of each species first.
        let mut jobs: Vec<Job> = missing.copied().collect();
        jobs.sort_by_key(|j| j.variant);
        self.maker = Maker::new(jobs);
    }

    fn is_made(&self, job: &Job) -> bool {
        let made = &self.made[job.habit * VARIANTS + job.variant];
        made.as_ref().is_some_and(|m| m.0 == *job)
    }

    /// How many are still to be made.
    pub fn missing(&self) -> usize {
        self.wanted.iter().filter(|job| !self.is_made(job)).count()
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
        for species in Species::ALL {
            let habit = HABITS.iter().position(|h| h.species == species);
            for variant in 0..VARIANTS {
                let stone = (species == Pebble).then(|| [0, 1, 2, 3].map(|d| stone(variant, d)));
                let of = |v: usize| self.made[habit? * VARIANTS + v].as_ref().map(|m| &m.1);
                // Another one stands in for what is not made yet.
                let made = of(variant).or_else(|| (0..VARIANTS).find_map(of));
                let made = made.or(stone.as_ref());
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
        library.tallest = far.fold(3.0, f32::max);
        library
    }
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
