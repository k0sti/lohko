//! Trees, bushes, cacti and boulders as cells of the ground. A grown form is kept as how
//! full its cells are, at each size of cell, and [`Wood`] is what the forms that reach
//! into a chunk put there. All of it depends only on the seed and the place.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
};

use lohko_render::chunk::MARGIN;

use super::{
    Random, Species, VARIANTS, canopy_color, hash,
    models::{FLATTEST, Forms, HABITS},
    place, who,
};
use crate::{
    city::{self, City},
    grow::{Grid, LEAF, OTHER, PALETTE, recipe::Recipe},
    landscape::{Clearing, Terrain},
    materials::{BOULDER, LEAVES, WOOD},
    params::{Biome, Param, Trait},
    real::{Lone, TREES},
    terrain::{CHUNK_CELLS, CHUNK_LEVELS, METRE, SEA, SEA_METRES, cell_size},
};

/// Voxels along the cube that holds a form: two to this many.
const DEPTH: u8 = 6;
/// Out of 255: finest voxels that are fuller than this are there.
const HALF: f32 = 0.5 * 255.0;
/// How much more room a form takes when coarse, as gaps between leaves close.
const CLOSED: f32 = 1.6;
/// Forms of fewer cells across stand in line with the cells.
const SNAPPED: f64 = 6.0;
/// Groves are at least this many metres wide.
const GROVE: i32 = 32;
const KEPT_GROVES: usize = 4096;

impl Species {
    /// Is it part of the ground? The others are thinner than cells, and only stand on it.
    pub fn is_ground(self) -> bool {
        use Species::*;
        !matches!(self, Fern | Reed | Tuft | Flower | Pebble)
    }
}

/// Empty voxels around the form, so that reading beside it needs no care.
const PAD: i32 = 4;
/// So far from the middle of a cell its eighths may read.
const NEAR: i32 = 2;

/// How full voxels are, each twice as wide as those of the level before.
struct Level {
    side: i32,
    /// How much each counts as there, 0 to 255: more than its real share where something
    /// thin is in it. X goes fastest, then Y.
    there: Vec<u8>,
    /// Share of wood in what is there, 0 to 255.
    woody: Vec<u8>,
    /// Is everything near it empty (0), full (2), or neither?
    sure: Vec<u8>,
    /// From and up to which height that is not 0, by X and then Z.
    span: Vec<[i16; 2]>,
    /// Voxels fuller than this are there, so that the form keeps its volume.
    cut: f32,
}

impl Level {
    /// `full` is how full of wood and leaves they are, and how much they count as there.
    fn new(side: i32, full: &[[f32; 3]], cut: f32) -> Self {
        let wide = side + 2 * PAD;
        let mut level = Self {
            side,
            there: vec![0; (wide * wide * wide) as usize],
            woody: Vec::new(),
            sure: Vec::new(),
            span: Vec::new(),
            cut,
        };
        level.woody = level.there.clone();
        let row = wide as usize;
        let layer = row * row;
        // Rows of bits: where something is, and where a voxel is there for sure.
        let (mut some, mut most) = (vec![0; layer], vec![0; layer]);
        for (n, [wood, leaves, there]) in full.iter().enumerate() {
            let there = *there as u8;
            if there == 0 {
                continue;
            }
            let n = n as i32;
            let at = level.index([n % side, n / side % side, n / (side * side)]);
            level.there[at] = there;
            level.woody[at] = (255.0 * wood / (wood + leaves).max(1.0)) as u8;
            let bit = 1u128 << (at % row);
            some[at / row] |= bit;
            if there as f32 >= cut {
                most[at / row] |= bit;
            }
        }
        let some = near_each(some, row);
        let gaps = near_each(most.into_iter().map(|b: u128| !b).collect(), row);
        level.sure = vec![0; level.there.len()];
        level.span = vec![[i16::MAX, (side + NEAR + 1) as i16]; layer];
        let own = level.woody.clone();
        for (n, (some, gaps)) in some.into_iter().zip(gaps).enumerate() {
            let (y, z) = ((n % row) as i16 - PAD as i16, n / row);
            let mut left = some;
            while left != 0 {
                let x = left.trailing_zeros() as usize;
                left &= left - 1;
                let at = n * row + x;
                level.sure[at] = if gaps >> x & 1 > 0 { 1 } else { 2 };
                let span = &mut level.span[z * row + x];
                *span = [span[0].min(y), y + 1];
                if level.there[at] > 0 {
                    continue;
                }
                // Those beside the form are what it is there.
                let (mut sum, mut all) = (0, 0);
                let corner = at - layer - row - 1;
                for from in (0..9).map(|k| corner + k / 3 * layer + k % 3 * row) {
                    let beside = level.there[from..from + 3].iter().zip(&own[from..from + 3]);
                    for (there, own) in beside {
                        sum += *there as u32 * *own as u32;
                        all += *there as u32;
                    }
                }
                level.woody[at] = sum.checked_div(all).unwrap_or(0) as u8;
            }
        }
        level
    }

    fn index(&self, at: [i32; 3]) -> usize {
        let wide = self.side + 2 * PAD;
        let [x, y, z] = at.map(|v| v + PAD);
        ((z * wide + y) * wide + x) as usize
    }

    /// The voxel at a point, if what is near it can be read.
    fn voxel(&self, p: [f32; 3]) -> Option<usize> {
        let at = p.map(|v| v.floor() as i32);
        let inside = |v: i32| (-NEAR..self.side + NEAR).contains(&v);
        at.into_iter().all(inside).then(|| self.index(at))
    }

    /// From and up to which height there may be something in an upright column.
    fn column(&self, p: [f32; 2]) -> Option<[f32; 2]> {
        let [x, z] = p.map(|v| v.floor() as i32);
        let wide = self.side + 2 * PAD;
        let inside = |v: i32| (-NEAR..self.side + NEAR).contains(&v);
        let span = (inside(x) && inside(z))
            .then(|| self.span[((z + PAD) * wide + x + PAD) as usize].map(f32::from))?;
        (span[0] < span[1]).then_some(span)
    }

    /// How much is there, between the middles of voxels.
    fn between(&self, p: [f32; 3]) -> f32 {
        let low = p.map(|v| (v - 0.5).floor());
        let [x, y, z] = [0, 1, 2].map(|a| p[a] - 0.5 - low[a]);
        let wide = (self.side + 2 * PAD) as usize;
        let at = self.index(low.map(|v| v as i32));
        let near = &self.there[at..at + wide * wide + wide + 2];
        let along = |n: usize| {
            let [a, b] = [near[n] as f32, near[n + 1] as f32];
            a + x * (b - a)
        };
        let across = |n: usize| {
            let [a, b] = [along(n), along(n + wide)];
            a + y * (b - a)
        };
        let [a, b] = [across(0), across(wide * wide)];
        a + z * (b - a)
    }
}

/// Voxels of a padded cube that have one of `rows` within [`NEAR`] along each axis. Each row
/// is the bits of its voxels, and there are `wide` rows in a layer. What is around the cube
/// counts as its outermost voxels, which are all the same.
fn near_each(rows: Vec<u128>, wide: usize) -> Vec<u128> {
    const _: () = assert!((1 << DEPTH) + 2 * PAD <= u128::BITS as i32);
    let along = |b: &u128| b | b << 1 | b << 2 | b >> 1 | b >> 2;
    let mut now: Vec<u128> = rows.iter().map(along).collect();
    for step in [1, wide] {
        let before = now.clone();
        for (n, bits) in now.iter_mut().enumerate() {
            for by in (1..=NEAR as usize).map(|k| k * step) {
                let below = n.checked_sub(by).map_or(0, |n| before[n]);
                *bits |= below | before.get(n + by).unwrap_or(&0);
            }
        }
    }
    now
}

/// Twice as wide voxels of a cube of `side`. `volume` is in the new ones.
fn coarser(side: i32, full: &[[f32; 3]], volume: f32) -> (Vec<[f32; 3]>, f32) {
    let half = side / 2;
    let cells = (0..half * half * half).map(|n| {
        let at = [n % half, n / half % half, n / (half * half)];
        let parts: [[f32; 3]; 8] = std::array::from_fn(|i| {
            let [x, y, z] = [0, 1, 2].map(|a| 2 * at[a] + (i as i32 >> a & 1));
            full[((z * side + y) * side + x) as usize]
        });
        let mean = [0, 1, 2].map(|k| parts.iter().map(|p| p[k]).sum::<f32>() / 8.0);
        let most = parts.iter().fold(0.0, |m: f32, p| m.max(p[2]));
        // Never nothing where there is something, however little.
        [mean[0], mean[1], ((mean[2] + most) / 2.0).ceil()]
    });
    let cells: Vec<[f32; 3]> = cells.collect();
    // As many of the fullest as the volume is.
    let mut counts = [0; 256];
    cells.iter().for_each(|f| counts[f[2] as usize] += 1);
    let (mut cut, mut sum) = (255, counts[255]);
    while cut > 16 && (sum as f32) < volume {
        cut -= 1;
        sum += counts[cut];
    }
    (cells, (cut as f32).min(HALF))
}

/// One individual of a species.
struct Body {
    levels: Vec<Level>,
    /// What is in the finest voxels, one more than the material.
    looks: Vec<u8>,
    /// Metres per voxel.
    scale: f32,
    /// Height of the ground in it, and how much deeper its foot goes, in voxels.
    foot: f32,
    sunk: f32,
    /// How far it reaches from its middle, and up, in metres.
    reach: f32,
    height: f32,
    /// Middle of all the leaves, in metres from the foot.
    crown: [f32; 3],
}

impl Body {
    fn new(
        side: i32,
        look: impl Fn([i32; 3]) -> Option<(u16, bool)>,
        scale: f32,
        foot: f32,
        sunk: f32,
    ) -> Self {
        let (mut full, mut looks) = (Vec::new(), Vec::new());
        let (mut reach, mut high) = (0.0f32, 0.0f32);
        let mut sum = [0.; 3];
        let mut count = 0.;
        for n in 0..side * side * side {
            let at = [n % side, n / side % side, n / (side * side)];
            let look = look(at);
            if look.is_some() {
                let [x, z] =
                    [at[0], at[2]].map(|v| (v as f32 + 0.5 - side as f32 / 2.0).abs() + 0.5);
                reach = reach.max((x * x + z * z).sqrt());
                high = high.max(at[1] as f32 + 1.0 - foot);
            }
            full.push(match look {
                Some((_, true)) => {
                    let half = side as f32 * 0.5;
                    for a in 0..3 {
                        sum[a] += at[a] as f32 + 0.5 - [half, foot, half][a];
                    }
                    count += 1.;
                    [0.0, 255.0, 255.0]
                }
                Some(_) => [255.0, 0.0, 255.0],
                None => [0.0; 3],
            });
            looks.push(look.map_or(0, |l| l.0 as u8 + 1));
        }
        let volume = looks.iter().filter(|l| **l > 0).count() as f32 * CLOSED;
        let mut levels = vec![Level::new(side, &full, HALF)];
        let crown = sum.map(|v| v * scale / f32::max(count, 1.));
        let mut wide = side;
        while wide > 1 {
            // Reading between coarse voxels blurs what is in them.
            let blur = if levels.len() > 1 { 0.7 } else { 1.0 };
            let volume = volume / (1u32 << (3 * levels.len())) as f32;
            let (coarse, cut) = coarser(wide, &full, volume);
            wide /= 2;
            levels.push(Level::new(wide, &coarse, blur * cut));
            full = coarse;
        }
        Self {
            levels,
            looks,
            scale,
            foot,
            sunk: sunk / scale,
            reach: reach * scale,
            height: high * scale,
            crown,
        }
    }

    fn grown(grid: &Grid, habit: usize) -> Self {
        let habit = &HABITS[habit];
        let high = grid.filled().map(|(p, _)| p[1] + 1).max().unwrap_or(0) as f32;
        let side = grid.side();
        let scale = habit.height / high.max(FLATTEST * side as f32);
        let look = |at: [i32; 3]| {
            let material = grid.get(at.map(|v| v as usize))?;
            let leaf = (LEAF..OTHER).contains(&material) && habit.species != Species::Cactus;
            Some((material, leaf))
        };
        Self::new(side as i32, look, scale, 0.0, habit.sunk)
    }

    /// A lump of a few round ones.
    fn boulder(variant: usize) -> Self {
        const SIDE: i32 = 32;
        const SCALE: f32 = 0.08;
        let mut random = Random(hash(Species::Rock as i32, variant as i32, 77) | 1);
        let radius =
            [(0.6, 1.0), (0.4, 0.8), (0.6, 0.95)].map(|(a, b)| random.within(a, b) / SCALE);
        let lumps: [[f32; 4]; 5] = std::array::from_fn(|_| {
            let [x, y, z] = [0; 3].map(|_| random.within(-0.45, 0.45));
            [x, y, z, random.within(0.5, 0.75)]
        });
        let look = |at: [i32; 3]| {
            let p = [0, 1, 2].map(|a| (at[a] as f32 + 0.5 - SIDE as f32 / 2.0) / radius[a]);
            let within = |l: &[f32; 4]| {
                (0..3).map(|a| (p[a] - l[a]) * (p[a] - l[a])).sum::<f32>() < l[3] * l[3]
            };
            lumps.iter().any(within).then_some((0, false))
        };
        Self::new(SIDE, look, SCALE, SIDE as f32 / 2.0 - 0.15 / SCALE, 0.0)
    }

    fn look(&self, p: [f32; 3]) -> Option<u16> {
        let side = self.levels[0].side;
        let [x, y, z] = p.map(|v| v.floor() as i32);
        let inside = |v: i32| (0..side).contains(&v);
        if !(inside(x) && inside(y) && inside(z)) {
            return None;
        }
        (self.looks[((z * side + y) * side + x) as usize] as u16).checked_sub(1)
    }
}

/// From cells to voxels.
struct Inside {
    start: [f32; 3],
    along: [f32; 2],
    up: f32,
    sunk: f32,
}

impl Inside {
    fn at(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [cos, sin] = self.along;
        let y = self.start[1] + y * self.up;
        // The foot goes on into the ground.
        let y = if y < 0.5 && y > -self.sunk { 0.5 } else { y };
        [
            self.start[0] + cos * x + sin * z,
            y,
            self.start[2] + cos * z - sin * x,
        ]
    }
}

/// One that stands in the world.
pub struct Tree {
    pub species: Species,
    body: Rc<Body>,
    /// Of its foot, in metres from the world's corner.
    pub at: [f64; 3],
    width: f32,
    tall: f32,
    turn: [f32; 2],
    tint: [f32; 3],
}

impl Tree {
    /// Lowest and highest corner of what it may fill, in metres.
    fn bounds(&self) -> [[f64; 3]; 2] {
        let reach = (self.body.reach * self.width) as f64;
        let deep = ((self.body.sunk + self.body.foot) * self.body.scale * self.tall) as f64;
        let [x, y, z] = self.at;
        let top = y + (self.body.height * self.tall) as f64;
        [
            [x - reach, y - deep, z - reach],
            [x + reach, top, z + reach],
        ]
    }

    /// Where cells are among its voxels. `from` is where cell 0 is from the foot, and
    /// `size` how wide cells are, in metres.
    fn inside(&self, from: [f32; 3], size: f32) -> Inside {
        let [cos, sin] = self.turn;
        let wide = 1.0 / (self.body.scale * self.width);
        let tall = 1.0 / (self.body.scale * self.tall);
        let half = self.body.levels[0].side as f32 / 2.0;
        let [x, y, z] = from;
        Inside {
            start: [
                (cos * x + sin * z) * wide + half,
                y * tall + self.body.foot,
                (cos * z - sin * x) * wide + half,
            ],
            along: [cos * wide * size, sin * wide * size],
            up: tall * size,
            sunk: self.body.sunk,
        }
    }

    fn color(&self, material: u16, open: bool, size: f32) -> [u8; 3] {
        let habit = HABITS.iter().find(|h| h.species == self.species);
        let (color, light) = match (habit, material) {
            (None, _) => (self.tint, 1.0),
            (Some(h), LEAF..OTHER) if h.species == Species::SnowySpruce && open => {
                // Large cells have green sides too.
                let snow = if size > 0.6 { 0.55 } else { 1.0 };
                let mix =
                    |a: usize| self.tint[a] + ([231.0, 236.0, 241.0][a] - self.tint[a]) * snow;
                (std::array::from_fn(mix), 1.0)
            }
            (_, LEAF..OTHER) => (
                self.tint,
                [0.66, 0.8, 0.92, 1.0][(material - LEAF) as usize],
            ),
            (Some(h), m) if m < LEAF => (h.wood, 0.88 + 0.08 * m as f32),
            (_, m) => (PALETTE[m as usize].map(f32::from), 1.0),
        };
        color.map(|c| (c * light).min(255.0) as u8)
    }
}

/// By habit and variant, with what they are grown from.
type Grown = HashMap<(usize, usize), (Recipe, Vec<u8>)>;

/// By species and variant, with what they are grown from if they are.
type Shared = HashMap<(Species, usize), (Option<Recipe>, Weak<Body>)>;

thread_local! {
    /// The voxels of forms that have been grown, packed, for all lands: they only depend on
    /// what they are grown from, and take long.
    static GROWN: RefCell<Grown> = RefCell::default();
    /// Those that a land of this thread has, for its others: pictures and physics have their own.
    static BODIES: RefCell<Shared> = RefCell::default();
}

/// Species whose forms take long, those that stand in most lands first.
const SLOW: [Species; 9] = [
    Species::Oak,
    Species::Birch,
    Species::Spruce,
    Species::Shrub,
    Species::Acacia,
    Species::SnowySpruce,
    Species::Jungle,
    Species::Pine,
    Species::Palm,
];

/// How many forms are worth growing ahead of time, by number: see [`grow_ahead`].
pub const AHEAD: usize = SLOW.len() * VARIANTS;

/// The habit, variant and recipe with a number.
fn ahead(number: usize) -> Option<(usize, usize, Recipe)> {
    let species = SLOW.get(number / VARIANTS)?;
    let habit = HABITS.iter().position(|h| h.species == *species)?;
    let variant = number % VARIANTS;
    Some((habit, variant, Forms::default().individual(habit, variant)))
}

/// The voxels of one of the usual forms, for [`grown_ahead`] of another thread.
pub fn grow_ahead(number: usize) -> Option<Vec<u8>> {
    let (_, _, recipe) = ahead(number)?;
    Some(recipe.grow().grid(DEPTH).packed())
}

/// Takes what [`grow_ahead`] made, so that lands have it at once. False if it isn't a form.
pub fn grown_ahead(number: usize, packed: Vec<u8>) -> bool {
    let Some((habit, variant, recipe)) = ahead(number) else {
        return false;
    };
    if Grid::unpacked(DEPTH, &packed).is_none() {
        return false;
    }
    GROWN.with_borrow_mut(|grown| grown.insert((habit, variant), (recipe, packed)));
    true
}

/// Is one there already?
pub fn is_grown(number: usize) -> bool {
    ahead(number).is_some_and(|(habit, variant, recipe)| kept(habit, variant, recipe).is_some())
}

fn kept(habit: usize, variant: usize, recipe: Recipe) -> Option<Grid> {
    GROWN.with_borrow(|grown| {
        let (from, packed) = grown.get(&(habit, variant))?;
        (*from == recipe).then(|| Grid::unpacked(DEPTH, packed))?
    })
}

fn voxels(forms: &Forms, habit: usize, variant: usize) -> Grid {
    let recipe = forms.individual(habit, variant);
    kept(habit, variant, recipe).unwrap_or_else(|| {
        let grid = recipe.grow().grid(DEPTH);
        let packed = (recipe, grid.packed());
        GROWN.with_borrow_mut(|grown| grown.insert((habit, variant), packed));
        grid
    })
}

type Grove = Vec<Rc<Tree>>;

/// All trees, worked out where they are needed.
pub struct Forest {
    forms: Forms,
    bodies: HashMap<(Species, usize), Rc<Body>>,
    /// By LOD of the cells, and place in a grid of groves.
    groves: HashMap<(u8, i32, i32), Rc<Grove>>,
}

impl Forest {
    pub fn new(forms: &Forms) -> Self {
        Self {
            forms: *forms,
            bodies: HashMap::new(),
            groves: HashMap::new(),
        }
    }

    /// No tree that stands for itself alone is higher than this, in metres.
    pub fn tallest(terrain: &Terrain) -> f64 {
        let size = terrain.params()[Param::TreeSize].max(terrain.params()[Param::BushSize]);
        let highest = HABITS.iter().fold(0.0f32, |h, habit| h.max(habit.height));
        f64::from(highest * super::highest(terrain.params())) * size
    }

    fn body(&mut self, species: Species, variant: usize) -> Rc<Body> {
        let forms = &self.forms;
        let body = self.bodies.entry((species, variant)).or_insert_with(|| {
            let habit = HABITS.iter().position(|h| h.species == species);
            let recipe = habit.map(|habit| forms.individual(habit, variant));
            let shared = BODIES.with_borrow(|bodies| {
                let (from, body) = bodies.get(&(species, variant))?;
                (*from == recipe).then(|| body.upgrade())?
            });
            shared.unwrap_or_else(|| {
                let body = Rc::new(match habit {
                    Some(habit) => Body::grown(&voxels(forms, habit, variant), habit),
                    None => Body::boulder(variant),
                });
                let own = (recipe, Rc::downgrade(&body));
                BODIES.with_borrow_mut(|bodies| bodies.insert((species, variant), own));
                body
            })
        });
        body.clone()
    }

    fn grove(&mut self, terrain: &Terrain, lod: u8, x: i32, z: i32) -> Rc<Grove> {
        if let Some(grove) = self.groves.get(&(lod, x, z)) {
            return grove.clone();
        }
        let (size, step) = (grove_size(lod), cell_size(lod));
        let origin = [x * size, z * size];
        let spacing = step as f64 / METRE as f64;
        let corner = origin.map(|o| o as f64 / METRE as f64);
        let height = |x: f64, z: f64| terrain.ground(x, z, spacing);
        let plants = place(terrain.params(), origin, size, step, 0..2, |x, z| {
            let [x, z] = [corner[0] + x as f64, corner[1] + z as f64];
            let (here, climate) = height(x, z);
            let slope =
                [height(x + spacing, z).0, height(x, z + spacing).0].map(|h| (h - here).abs());
            super::Spot {
                height: (here.max(SEA_METRES) - SEA_METRES) as f32,
                slope: ((slope[0] + slope[1]) / spacing) as f32,
                climate,
            }
        });
        let trees = plants.iter().filter_map(|plant| {
            let (species, variant) = who(plant.model);
            let i = plant.instance;
            if !species.is_ground() {
                return None;
            }
            let [px, py, pz] = i.position.map(f64::from);
            let [x, z] = [corner[0] + px, corner[1] + pz];
            let y = if terrain.params().is_deep() {
                // On the topmost ground, which takes long to find.
                let (profile, _) = terrain.profile(x, z, spacing);
                let top = profile.surfaces().next()? * spacing;
                (top > SEA_METRES).then_some(top)?
            } else {
                SEA_METRES + py
            };
            let tree = Tree {
                species,
                body: self.body(species, variant % VARIANTS),
                at: [x, y, z],
                width: i.width,
                tall: i.height,
                turn: i.turn,
                tint: [i.color[0], i.color[1], i.color[2]].map(f32::from),
            };
            let reach = (tree.body.reach * tree.width) as f64;
            let away = |c: &Clearing| !c.meets([x, z], reach);
            terrain.clearings.iter().all(away).then(|| Rc::new(tree))
        });
        let grove = Rc::new(trees.collect::<Grove>());
        if self.groves.len() >= KEPT_GROVES {
            self.groves.clear();
        }
        self.groves.insert((lod, x, z), grove.clone());
        grove
    }

    /// Those that a city has planted at places in a square, in metres from the world's corner.
    pub fn planted(
        &mut self,
        terrain: &Terrain,
        city: &City,
        places: &[[i32; 2]],
    ) -> Vec<Rc<Tree>> {
        let [x, z] = city.middle.map(f64::from);
        let (_, climate) = terrain.ground(x, z, 32.0);
        let warmth = climate.warmth();
        let kinds = match () {
            _ if warmth > 0.66 => [Species::Palm; 2],
            _ if warmth < 0.36 => [Species::Birch, Species::Spruce],
            _ => [Species::Oak, Species::Birch],
        };
        let params = terrain.params();
        let share =
            params[Param::Trees].min(1.0) * params.biome(Biome::City, Trait::Trees).min(1.0);
        let size = params[Param::TreeSize] as f32;
        let plant = |at: &[i32; 2]| {
            let mut random = Random(hash(at[0], at[1], city.seed) | 1);
            if !random.chance(0.92 * share as f32) {
                return None;
            }
            // Each street has its own kind.
            let species = kinds[(hash(at[0] / 512, at[1] / 512, city.seed) >> 31) as usize];
            let light = random.within(1.0, 1.25);
            let half = random.within(-1.0, 1.0);
            let turn = [1.0 - half * half, 2.0 * half].map(|v| v / (1.0 + half * half));
            let tree = Tree {
                species,
                body: self.body(species, random.below(VARIANTS)),
                at: [
                    f64::from(at[0]),
                    SEA_METRES + f64::from(city.level) + city::KERB,
                    f64::from(at[1]),
                ],
                // Cut, so that people and cars pass.
                width: size * random.within(0.5, 0.6),
                tall: size * random.within(0.75, 0.95),
                turn,
                tint: canopy_color(&climate).map(|c| c * light),
            };
            let reach = f64::from(tree.body.reach * tree.width);
            let away = |c: &Clearing| !c.meets(at.map(f64::from), reach);
            terrain.clearings.iter().all(away).then(|| Rc::new(tree))
        };
        places.iter().filter_map(plant).collect()
    }

    /// Trees that have places of their own.
    pub(crate) fn lone(&mut self, terrain: &Terrain, trees: &[Lone]) -> Vec<Rc<Tree>> {
        let one = |lone: &Lone| {
            let [x, z] = lone.at;
            let mut random = Random(hash((x * 8.0) as i32, (z * 8.0) as i32, 77) | 1);
            let (species, color) = TREES[usize::from(lone.kind)];
            let light = random.within(0.92, 1.1);
            let half = random.within(-1.0, 1.0);
            let turn = [1.0 - half * half, 2.0 * half].map(|v| v / (1.0 + half * half));
            let body = self.body(species, random.below(VARIANTS));
            let (ground, _) = terrain.ground(x, z, 0.5);
            Rc::new(Tree {
                species,
                at: [x, ground, z],
                width: lone.wide / (2.0 * body.reach),
                tall: lone.tall / body.height,
                body,
                turn,
                tint: color.map(|c| c * light),
            })
        };
        trees.iter().map(one).collect()
    }

    /// Those that reach into a square, made for cells of a LOD. Places are in finest cells.
    pub fn near(&mut self, terrain: &Terrain, lod: u8, low: [i32; 2], size: i32) -> Vec<Rc<Tree>> {
        let wide = grove_size(lod);
        // Where few stand for many, they are larger. Flat forms are wider than high.
        let doubled = (wide / (GROVE * 8 * METRE)).max(1).trailing_zeros();
        let more = (0..doubled).fold(1.0, |m, _| m * 1.45);
        let widest = Self::tallest(terrain) * more / (2.0 * FLATTEST as f64);
        let reach = (widest * METRE as f64) as i32;
        let [xs, zs] =
            low.map(|v| (v - reach).div_euclid(wide)..=(v + size + reach).div_euclid(wide));
        let square = low.map(|v| [v, v + size].map(|v| v as f64 / METRE as f64));
        let mut found = Vec::new();
        for z in zs {
            for x in xs.clone() {
                for tree in self.grove(terrain, lod, x, z).iter() {
                    let [low, high] = tree.bounds();
                    if (0..2).all(|a| low[2 * a] < square[a][1] && high[2 * a] > square[a][0]) {
                        found.push(tree.clone());
                    }
                }
            }
        }
        found
    }
}

/// In finest cells: that of a chunk, but not too small.
fn grove_size(lod: u8) -> i32 {
    cell_size(lod - CHUNK_LEVELS).max(GROVE * METRE)
}

/// Cells along a chunk with its margin.
const WIDE: i32 = CHUNK_CELLS as i32 + 2 * MARGIN;

/// What trees put into the cells of a chunk and its margin.
pub struct Wood {
    /// Which eighths are full, their material and the crown index for leaves.
    /// On wood the spare byte distinguishes a bush stem from a trunk or branch.
    cells: Vec<(u8, u16, u8)>,
    /// In cells from the corner of the chunk.
    crowns: Vec<[f32; 3]>,
    colors: Vec<[u8; 3]>,
    /// Cells from and up to which there is some.
    low: [i32; 3],
    high: [i32; 3],
}

fn index([x, y, z]: [i32; 3]) -> usize {
    (((y + MARGIN) * WIDE + z + MARGIN) * WIDE + x + MARGIN) as usize
}

impl Wood {
    /// Of the chunk with this corner and size of cells, in finest cells. `leaves` can be
    /// left out. None if nothing is there.
    pub fn new(trees: &[Rc<Tree>], corner: [i32; 3], step: i32, leaves: bool) -> Option<Self> {
        let metres = |v: i32| v as f64 / METRE as f64;
        let size = metres(step);
        let corner = corner.map(metres);
        let mut wood: Option<Self> = None;
        for tree in trees {
            let bounds = tree.bounds();
            let cell = |k: usize, a: usize| ((bounds[k][a] - corner[a]) / size).floor() as i32;
            // Coarse voxels reach a little beyond the form.
            let low = [0, 1, 2].map(|a| (cell(0, a) - 1).max(-MARGIN));
            let high = [0, 1, 2].map(|a| (cell(1, a) + 2).min(WIDE - MARGIN));
            if (0..3).any(|a| low[a] >= high[a]) {
                continue;
            }
            let wood = wood.get_or_insert_with(Self::empty);
            // One of a few cells looks the same wherever it stands: its foot is in the
            // middle of a cell, or between two if it is wide.
            let wide = 2.0 * (tree.body.reach * tree.width) as f64 / size;
            let foot = [0, 1, 2].map(|a| {
                let at = (tree.at[a] - corner[a]) / size;
                let at = match a {
                    _ if wide > SNAPPED => at,
                    1 => at.round(),
                    _ if wide > 1.5 => at.round(),
                    _ => at.floor() + 0.5,
                };
                (-at * size) as f32
            });
            wood.put(tree, foot, size as f32, [low, high], leaves);
        }
        wood.filter(|w| w.low[0] < w.high[0])
    }

    /// With nothing in it yet.
    pub(crate) fn empty() -> Self {
        Self {
            crowns: Vec::new(),
            cells: vec![(0, 0, 0); (WIDE * WIDE * WIDE) as usize],
            colors: vec![[0; 3]; (WIDE * WIDE * WIDE) as usize],
            low: [i32::MAX; 3],
            high: [i32::MIN; 3],
        }
    }

    /// Fill eighths of a cell with something else than a tree. It looks as what fills most.
    pub(crate) fn add(&mut self, cell: [i32; 3], mask: u8, (material, color): (u16, [u8; 3])) {
        let at = index(cell);
        let (before, old, _) = self.cells[at];
        if before == 0 || old == LEAVES || mask.count_ones() >= before.count_ones() {
            // A hedge has no crown, even if it takes the place of leaves.
            self.cells[at] = (before, material, u8::MAX);
            self.colors[at] = color;
        }
        self.cells[at].0 |= mask;
        for (a, v) in cell.into_iter().enumerate() {
            self.low[a] = self.low[a].min(v);
            self.high[a] = self.high[a].max(v + 1);
        }
    }

    fn put(
        &mut self,
        tree: &Tree,
        from: [f32; 3],
        size: f32,
        [low, high]: [[i32; 3]; 2],
        leaves: bool,
    ) {
        let body = &*tree.body;
        // Voxels about as wide as half a cell.
        let wide = size / 2.0 / (body.scale * tree.width.min(tree.tall));
        let last = body.levels.len() - 1;
        if tree.body.height * tree.tall < 0.8 * size {
            // Too small to see. Forests also colour the ground.
            return;
        }
        let fine = (0..last)
            .find(|l| 1.5 * (1 << l) as f32 > wide)
            .unwrap_or(last);
        let (form, scale) = (&body.levels[fine], 1.0 / (1 << fine) as f32);
        let inside = tree.inside(from, size);
        let crown = self.crowns.len();
        if leaves {
            let [x, y, z] = body.crown;
            let [c, s] = tree.turn;
            let middle = [
                (x * c - z * s) * tree.width,
                y * tree.tall,
                (x * s + z * c) * tree.width,
            ];
            self.crowns
                .push([0, 1, 2].map(|a| (middle[a] - from[a]) / size));
        }
        for z in low[2]..high[2] {
            for x in low[0]..high[0] {
                let [vx, _, vz] = inside.at([x as f32 + 0.5, 0.0, z as f32 + 0.5]);
                let Some([first, end]) = form.column([vx * scale, vz * scale]) else {
                    continue;
                };
                // The foot goes deeper than its lowest voxels.
                let first = if first <= 0.5 {
                    -inside.sunk
                } else {
                    first / scale
                };
                let cell = |v: f32| ((v - inside.start[1]) / inside.up - 0.5).floor() as i32;
                for y in cell(first).max(low[1])..(cell(end / scale) + 1).min(high[1]) {
                    let point = |by: [f32; 3]| {
                        inside.at([x as f32 + by[0], y as f32 + by[1], z as f32 + by[2]])
                    };
                    let middle = point([0.5; 3]);
                    let Some(voxel) = form.voxel(middle.map(|v| v * scale)) else {
                        continue;
                    };
                    let at = index([x, y, z]);
                    let (before, material, _) = self.cells[at];
                    if before == 255 && (material != LEAVES || form.woody[voxel] < 64) {
                        continue;
                    }
                    let (mut mask, mut look) = (0u8, body.look(middle));
                    // Of wood, and of all.
                    let mut share = [0; 2];
                    if form.sure[voxel] == 0 {
                        continue;
                    } else if form.sure[voxel] == 2 && (leaves || form.woody[voxel] >= 128) {
                        mask = 255;
                        share = [form.woody[voxel] as u32, 255];
                    } else {
                        for i in 0..8 {
                            let by = [0, 1, 2].map(|a| if i >> a & 1 == 1 { 0.75 } else { 0.25 });
                            let at = point(by);
                            let p = at.map(|v| v * scale);
                            if form.between(p) < form.cut {
                                continue;
                            }
                            let voxel = form.index(p.map(|v| v.floor() as i32));
                            let wood = form.woody[voxel] as u32;
                            // Without leaves, what has more wood in it is wood.
                            if !leaves && wood < 128 {
                                continue;
                            }
                            mask |= 1 << i;
                            share = [share[0] + wood, share[1] + 255];
                            look = look.or_else(|| body.look(at));
                        }
                    }
                    if mask == 0 {
                        continue;
                    }
                    let own = match tree.species {
                        Species::Rock => BOULDER,
                        _ if 2 * share[0] >= share[1] => WOOD,
                        _ => LEAVES,
                    };
                    let more = mask.count_ones() > before.count_ones();
                    if before == 0 || (own != LEAVES, more) > (material != LEAVES, false) {
                        let is_leaf = |m: u16| (LEAF..OTHER).contains(&m);
                        let look = look.filter(|m| {
                            tree.species == Species::Cactus || is_leaf(*m) == (own == LEAVES)
                        });
                        let look = look.unwrap_or(if own == LEAVES { LEAF + 2 } else { 1 });
                        let above = point([0.5, 1.6, 0.5]).map(|v| v * scale);
                        let open = form
                            .voxel(above)
                            .is_none_or(|_| form.between(above) < form.cut);
                        self.cells[at].1 = own;
                        self.cells[at].2 = if own == WOOD {
                            u8::from(tree.species == Species::Shrub)
                        } else {
                            u8::try_from(crown).unwrap_or(u8::MAX)
                        };
                        self.colors[at] = tree.color(look, open, size);
                    }
                    self.cells[at].0 |= mask;
                    for (a, v) in [x, y, z].into_iter().enumerate() {
                        self.low[a] = self.low[a].min(v);
                        self.high[a] = self.high[a].max(v + 1);
                    }
                }
            }
        }
    }

    /// Which eighths are full, and of what.
    pub fn at(&self, cell: [i32; 3]) -> Option<(u8, u16)> {
        let cell = self.cells[index(cell)];
        (cell.0 > 0).then_some((cell.0, cell.1))
    }

    pub(crate) fn tree_wood(&self, cell: [i32; 3]) -> bool {
        matches!(self.cells[index(cell)], (_, WOOD, 0))
    }

    pub(crate) fn crown(&self, cell: [i32; 3]) -> Option<[f32; 3]> {
        let (_, material, i) = self.cells[index(cell)];
        if material != LEAVES || i == u8::MAX {
            return None;
        }
        self.crowns.get(usize::from(i)).copied()
    }

    pub fn color(&self, cell: [i32; 3]) -> [u8; 3] {
        self.colors[index(cell)]
    }

    /// Could there be some in a cube of cells?
    pub fn meets(&self, min: [i32; 3], size: i32) -> bool {
        (0..3).all(|a| min[a] < self.high[a] && min[a] + size > self.low[a])
    }

    /// The first row of cells above all of it.
    pub fn top(&self) -> i32 {
        self.high[1]
    }
}

/// Top of the highest of these, in finest cells.
pub fn top(trees: &[Rc<Tree>]) -> i32 {
    let tops = trees
        .iter()
        .map(|t| (t.bounds()[1][1] * METRE as f64) as i32 + 1);
    tops.max().unwrap_or(SEA)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_grown_ahead_are_those_that_are_grown_when_needed() {
        // A birch, which a land would grow itself.
        let number = VARIANTS + 1;
        let (habit, variant, recipe) = ahead(number).unwrap();
        assert!(!is_grown(number));
        let packed = grow_ahead(number).unwrap();
        assert!(packed.len() < 60_000, "{}", packed.len());
        assert!(!grown_ahead(number, packed[..packed.len() - 1].to_vec()));
        assert!(!grown_ahead(AHEAD, packed.clone()));
        assert!(!is_grown(number));
        assert!(grown_ahead(number, packed));
        assert!(is_grown(number));
        let own = recipe.grow().grid(DEPTH);
        assert!(kept(habit, variant, recipe).unwrap() == own);
        // Another form of the same species isn't taken for it.
        assert!(kept(habit, variant, Forms::default().individual(habit, 0)).is_none());
    }

    /// The shares of wood beside a form, what is sure, and the heights, worked out plainly.
    #[test]
    fn levels_know_what_is_near_each_voxel() {
        let side = 8;
        let mut random = Random(77);
        let full: Vec<[f32; 3]> = (0..side * side * side)
            .map(|n| match random.below(4) {
                _ if n % side > 2 => [0.0, 200.0, 255.0],
                0 if n % side < 2 => [255.0 * random.within(0.0, 1.0), 90.0, 140.0],
                _ => [0.0; 3],
            })
            .collect();
        let level = Level::new(side, &full, 128.0);
        let there = |at: [i32; 3]| {
            let inside = at.iter().all(|v| (0..side).contains(v));
            let [wood, leaves, there] = match inside {
                true => full[((at[2] * side + at[1]) * side + at[0]) as usize],
                false => [0.0; 3],
            };
            let woody = (255.0 * wood / (wood + leaves).max(1.0)) as u32;
            (there as u32, woody)
        };
        let near = |[x, y, z]: [i32; 3], far: i32| {
            let along = move |v: i32| v - far..=v + far;
            along(z).flat_map(move |z| {
                along(y).flat_map(move |y| along(x).map(move |x| there([x, y, z])))
            })
        };
        let all = -PAD..side + PAD;
        for z in all.clone() {
            for x in all.clone() {
                let mut heights = Vec::new();
                for y in all.clone() {
                    let (at, n) = ([x, y, z], level.index([x, y, z]));
                    let sure = match () {
                        _ if near(at, NEAR).all(|(t, _)| t == 0) => 0,
                        _ if near(at, NEAR).all(|(t, _)| t >= 128) => 2,
                        _ => 1,
                    };
                    assert_eq!(level.sure[n], sure, "{at:?}");
                    let (own, wood) = there(at);
                    let sum: u32 = near(at, 1).map(|(t, w)| t * w).sum();
                    let beside = sum.checked_div(near(at, 1).map(|(t, _)| t).sum());
                    let woody = if own > 0 { wood } else { beside.unwrap_or(0) };
                    assert_eq!(level.woody[n] as u32, woody, "{at:?}");
                    heights.extend((sure > 0).then_some(y as f32));
                }
                let span = heights
                    .first()
                    .map(|low| [*low, heights[heights.len() - 1] + 1.0]);
                assert_eq!(level.column([x as f32, z as f32]), span, "{x} {z}");
            }
        }
        assert!([0, 1, 2].iter().all(|kind| level.sure.contains(kind)));
    }

    #[test]
    fn lands_share_the_same_bodies_only() {
        let usual = Forms::default();
        let mut other = usual;
        let [mut a, mut b] = [&usual; 2].map(Forest::new);
        assert!(Rc::ptr_eq(
            &a.body(Species::Rock, 0),
            &b.body(Species::Rock, 0)
        ));
        assert!(Rc::ptr_eq(
            &a.body(Species::Birch, 0),
            &b.body(Species::Birch, 0)
        ));
        assert!(!Rc::ptr_eq(
            &a.body(Species::Birch, 0),
            &b.body(Species::Birch, 1)
        ));
        let form = usual.get("oak").unwrap();
        other.set("birch", form).unwrap();
        let mut c = Forest::new(&other);
        assert!(!Rc::ptr_eq(
            &a.body(Species::Birch, 0),
            &c.body(Species::Birch, 0)
        ));
    }

    #[test]
    fn all_numbers_are_forms() {
        assert!((0..AHEAD).all(|n| ahead(n).is_some()));
        assert!(ahead(AHEAD).is_none());
    }
}
