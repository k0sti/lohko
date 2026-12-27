//! Finds good seeds: grows each coarsely, measures it, and scores how much it is like
//! what is looked for.

use super::{
    Grid, LEAF, OTHER,
    recipe::{Kind, Limit, Recipe},
};

/// Voxels per side are two to this when a form is measured.
pub const DEPTH: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Tree,
    Conifer,
    Bush,
    Grass,
    /// Anything whole that is neither a lump nor dust.
    Artificial,
}

impl Wanted {
    pub const ALL: [Self; 5] = [
        Self::Tree,
        Self::Conifer,
        Self::Bush,
        Self::Grass,
        Self::Artificial,
    ];

    pub fn name(self) -> &'static str {
        ["tree", "conifer", "bush", "grass", "artificial"][self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }

    /// Where to look for it.
    pub fn kind(self) -> Kind {
        match self {
            Self::Artificial => Kind::Table,
            _ => Kind::Branching,
        }
    }

    /// What its numbers are drawn from. Any plant could be drawn without, but few
    /// seeds would give one.
    pub fn limits(self) -> &'static [Limit] {
        match self {
            Self::Tree => &[
                ("stems", 1.0, 1.0),
                ("splay", 0.0, 0.6),
                ("thickness", 0.06, 0.13),
                ("levels", 2.0, 4.0),
                ("forks", 2.0, 5.0),
                ("along", 0.0, 0.5),
                ("spread", 0.35, 0.8),
                ("rise", 0.0, 0.5),
                ("shrink", 0.45, 0.85),
                ("leaf-size", 0.14, 0.36),
                ("leaf-flat", 0.5, 1.1),
                ("green", 0.0, 0.0),
            ],
            Self::Conifer => &[
                ("stems", 1.0, 1.0),
                ("splay", 0.0, 0.15),
                ("thickness", 0.03, 0.06),
                ("taper", 0.2, 0.4),
                ("levels", 1.0, 2.0),
                ("forks", 11.0, 16.0),
                ("along", 0.8, 1.0),
                ("spread", 0.75, 1.0),
                ("rise", -0.5, 0.1),
                ("shrink", 0.3, 0.55),
                ("cone", 0.8, 1.0),
                ("leader", 0.0, 0.1),
                ("leaf-size", 0.04, 0.14),
                ("leaf-flat", 0.3, 1.2),
                ("shade", 0.0, 0.3),
                ("green", 0.0, 0.0),
            ],
            Self::Bush => &[
                ("stems", 3.0, 10.0),
                ("splay", 0.4, 1.0),
                ("thickness", 0.02, 0.07),
                ("levels", 1.0, 3.0),
                ("forks", 2.0, 4.0),
                ("along", 0.3, 1.0),
                ("leaf-size", 0.2, 0.5),
                ("shade", 0.0, 0.4),
                ("green", 0.0, 0.0),
            ],
            Self::Grass => &[
                ("stems", 6.0, 10.0),
                ("splay", 0.1, 0.7),
                ("thickness", 0.01, 0.04),
                ("taper", 0.2, 0.4),
                ("levels", 0.0, 2.0),
                ("forks", 1.0, 3.0),
                ("leaf-size", 0.0, 0.06),
                ("green", 1.0, 1.0),
            ],
            Self::Artificial => &[],
        }
    }

    pub fn recipe(self, seed: u32) -> Recipe {
        Recipe {
            like: self.name(),
            ..Recipe::from_seed(self.kind(), seed, self.limits())
        }
    }
}

/// How a form looks, in shares of the cube or of the form.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measures {
    /// Of the cube.
    pub fill: f32,
    /// Of the form, that hangs together with what stands on the ground.
    pub joined: f32,
    pub height: f32,
    /// The wider way.
    pub width: f32,
    /// Of the form, that is leaves or green.
    pub leaves: f32,
    /// Of the height, below the lowest leaves worth mentioning.
    pub bare: f32,
    /// Area of the foot against the largest layer.
    pub foot: f32,
    /// Width of the upper third against the lower third of the crown.
    pub top: f32,
    /// Sides open to the air, per voxel.
    pub open: f32,
}

impl Measures {
    pub fn of(grid: &Grid) -> Self {
        let side = grid.side();
        let filled: Vec<_> = grid.filled().collect();
        if filled.is_empty() {
            return Self::default();
        }
        let count = filled.len() as f32;
        let (mut low, mut high) = ([side; 3], [0; 3]);
        let mut layers = vec![[0u32; 2]; side];
        let mut open = 0;
        for &(at, material) in &filled {
            for a in 0..3 {
                low[a] = low[a].min(at[a]);
                high[a] = high[a].max(at[a] + 1);
            }
            layers[at[1]][(LEAF..OTHER).contains(&material) as usize] += 1;
            open += beside(at, side, false)
                .filter(|&b| grid.get(b).is_none())
                .count();
        }
        let leaves: u32 = layers.iter().map(|l| l[1]).sum();
        let area = |l: &[u32; 2]| (l[0] + l[1]) as f32;
        let largest = layers.iter().map(area).fold(0.0, f32::max);
        // The lowest layer that has 2% of the leaves.
        let bare = layers.iter().position(|l| l[1] > 0 && l[1] * 50 >= leaves);
        let height = high[1] as f32;
        let crown = bare.unwrap_or(0)..high[1];
        let third = (crown.len() / 3).max(1);
        let sum = |r: std::ops::Range<usize>| layers[r].iter().map(area).sum::<f32>();
        Self {
            fill: count / (side * side * side) as f32,
            joined: joined(grid, &filled) as f32 / count,
            height: height / side as f32,
            width: (high[0] - low[0]).max(high[2] - low[2]) as f32 / side as f32,
            leaves: leaves as f32 / count,
            bare: bare.map_or(1.0, |b| b as f32 / height),
            foot: area(&layers[0]) / largest,
            top: sum(high[1] - third..high[1]) / sum(crown.start..crown.start + third).max(1.0),
            open: open as f32 / count,
        }
    }

    /// From 0 to 1.
    pub fn score(&self, wanted: Wanted) -> f32 {
        let near = |v: f32, [none, from, to, end]: [f32; 4]| {
            let up = ((v - none) / (from - none)).clamp(0.0, 1.0);
            up.min(((end - v) / (end - to)).clamp(0.0, 1.0))
        };
        let shape = self.width / self.height.max(0.01);
        let parts: &[f32] = match wanted {
            Wanted::Tree => &[
                near(self.bare, [0.1, 0.3, 0.4, 0.65]),
                near(shape, [0.5, 0.85, 1.0, 1.4]),
                near(self.leaves, [0.4, 0.7, 0.98, 1.0]),
                near(self.foot, [0.0, 0.02, 0.04, 0.12]),
                near(self.fill, [0.03, 0.1, 0.2, 0.4]),
                near(self.top, [0.1, 0.5, 1.0, 2.0]),
                near(self.open, [0.3, 0.7, 1.2, 2.2]),
            ],
            Wanted::Conifer => &[
                near(self.bare, [-0.01, 0.05, 0.25, 0.4]),
                near(shape, [0.15, 0.3, 0.55, 0.75]),
                near(self.leaves, [0.4, 0.7, 0.97, 1.0]),
                near(self.foot, [0.0, 0.02, 0.25, 0.5]),
                near(self.top, [-0.1, 0.0, 0.12, 0.35]),
                near(self.height, [0.7, 0.9, 1.0, 1.1]),
            ],
            Wanted::Bush => &[
                near(self.bare, [-0.2, -0.1, 0.04, 0.15]),
                near(shape, [0.8, 1.2, 1.9, 2.6]),
                near(self.leaves, [0.5, 0.8, 0.99, 1.01]),
                near(self.foot, [0.02, 0.3, 0.8, 1.1]),
                near(self.open, [0.2, 0.4, 0.6, 1.4]),
            ],
            Wanted::Grass => &[
                near(self.leaves, [0.8, 0.99, 1.0, 1.1]),
                near(shape, [0.3, 0.5, 1.1, 1.6]),
                near(self.fill, [0.002, 0.008, 0.012, 0.04]),
                near(self.open, [2.2, 3.2, 5.0, 6.0]),
                near(self.foot, [0.0, 0.05, 0.9, 1.1]),
            ],
            Wanted::Artificial => &[
                near(self.fill, [0.02, 0.1, 0.2, 0.5]),
                near(self.height, [0.4, 0.9, 1.0, 1.1]),
                near(self.top, [0.0, 0.2, 0.5, 1.2]),
                near(self.open, [0.3, 0.7, 1.0, 1.8]),
            ],
        };
        let joined = near(self.joined, [0.8, 0.98, 1.0, 1.1]);
        let product: f32 = parts.iter().product();
        joined * product
    }
}

/// Neighbours in the grid: across sides, or also across edges and corners.
fn beside(at: [usize; 3], side: usize, corners: bool) -> impl Iterator<Item = [usize; 3]> {
    (0..27usize).filter_map(move |i| {
        let by = [i % 3, i / 3 % 3, i / 9];
        let moved = by.iter().filter(|b| **b != 1).count();
        if moved == 0 || (moved > 1 && !corners) {
            return None;
        }
        let to = [0, 1, 2].map(|a| (at[a] + by[a]).wrapping_sub(1));
        to.iter().all(|v| *v < side).then_some(to)
    })
}

/// Voxels that hang together with those on the ground.
fn joined(grid: &Grid, filled: &[([usize; 3], u16)]) -> usize {
    let side = grid.side();
    let index = |[x, y, z]: [usize; 3]| (z * side + y) * side + x;
    let mut seen = vec![false; side * side * side];
    // Roots may end above the bottom.
    let low = filled.iter().map(|f| f.0[1]).min().unwrap_or(0);
    let low = if low * 5 < side { low } else { 0 };
    let places = filled.iter().map(|f| f.0);
    let mut open: Vec<[usize; 3]> = places.filter(|p| p[1] == low).collect();
    open.iter().for_each(|&p| seen[index(p)] = true);
    let mut count = 0;
    while let Some(at) = open.pop() {
        count += 1;
        for next in beside(at, side, true) {
            if !seen[index(next)] && grid.get(next).is_some() {
                seen[index(next)] = true;
                open.push(next);
            }
        }
    }
    count
}

#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub recipe: Recipe,
    pub measures: Measures,
    pub score: f32,
}

pub fn judge(recipe: Recipe, wanted: Wanted) -> Found {
    let measures = Measures::of(&recipe.grow().grid(DEPTH));
    Found {
        recipe,
        measures,
        score: measures.score(wanted),
    }
}

/// The best of some seeds, best first. Native spreads the work over threads.
pub fn search(wanted: Wanted, seeds: std::ops::Range<u32>, keep: usize) -> Vec<Found> {
    let look = |seeds: &mut dyn Iterator<Item = u32>| {
        let mut found: Vec<Found> = seeds
            .map(|seed| judge(wanted.recipe(seed), wanted))
            .filter(|f| f.score > 0.0)
            .collect();
        order(&mut found, keep);
        found
    };
    #[cfg(target_arch = "wasm32")]
    let found = look(&mut seeds.into_iter());
    #[cfg(not(target_arch = "wasm32"))]
    let found = {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let mut found: Vec<Found> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|i| {
                    let mut seeds = seeds.clone().skip(i).step_by(threads);
                    scope.spawn(move || look(&mut seeds))
                })
                .collect();
            let results = workers.into_iter();
            results
                .flat_map(|w| w.join().expect("seeds do not fail"))
                .collect()
        });
        order(&mut found, keep);
        found
    };
    found
}

/// Equal scores go by seed, so that threads make no difference.
fn order(found: &mut Vec<Found>, keep: usize) {
    found.sort_by(|a, b| {
        let by_score = b.score.total_cmp(&a.score);
        by_score.then(a.recipe.seed.cmp(&b.recipe.seed))
    });
    found.truncate(keep);
}

/// Good ones that were found.
#[rustfmt::skip]
pub const PRESETS: [(&str, Wanted, u32); 24] = [
    ("Broad oak", Wanted::Tree, 4539),
    ("Forked oak", Wanted::Tree, 5192),
    ("Layered oak", Wanted::Tree, 3122),
    ("Meadow tree", Wanted::Tree, 1364),
    ("Umbrella tree", Wanted::Tree, 1027),
    ("Round tree", Wanted::Tree, 1703),
    ("Slim spruce", Wanted::Conifer, 1032),
    ("Full spruce", Wanted::Conifer, 441),
    ("Open fir", Wanted::Conifer, 5570),
    ("Dense fir", Wanted::Conifer, 2803),
    ("Tiered fir", Wanted::Conifer, 4672),
    ("Mounded bush", Wanted::Bush, 675),
    ("Hedge", Wanted::Bush, 1839),
    ("Clustered bush", Wanted::Bush, 2185),
    ("Low bush", Wanted::Bush, 2496),
    ("Tuft", Wanted::Grass, 665),
    ("Reeds", Wanted::Grass, 869),
    ("Budding grass", Wanted::Grass, 109),
    ("Wide tuft", Wanted::Grass, 230),
    ("Flower heads", Wanted::Grass, 22),
    ("Temple", Wanted::Artificial, 43),
    ("Lattice hull", Wanted::Artificial, 4649),
    ("Terraces", Wanted::Artificial, 1451),
    ("Ziggurat", Wanted::Artificial, 1777),
];
