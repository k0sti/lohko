//! Forms grown by a cellular automaton on an octree: plants, and anything else that
//! a rule can make.
//!
//! A step starts from the root. Each cell gets a new value from its parent's new
//! value, the values its children had after the last step, its own last value, and its
//! place. A cell that is neither empty nor full then opens, one level per step.
//!
//! Children are heard only down to the *form depth*. Below it values only flow
//! down, so finer cells can be made when somebody comes close enough to see them,
//! and nothing above them changes. Cells do not see their neighbours: they affect
//! each other through the parent they share.

pub mod branching;
mod light;
pub mod living;
pub mod local;
pub mod picture;
pub mod recipe;
pub mod rules;
pub mod search;
mod shape;
pub mod species;
pub mod table;
pub mod tiered;
pub mod viewer;
pub mod wall;

use glam::Vec3;
use lohko::{Address, Link, Octree, Symmetry};

use crate::landscape::hash;

/// Bark, leaves from dark to light, and the materials of forms that are not plants.
pub const BARK: u16 = 0;
pub const LEAF: u16 = 4;
pub const OTHER: u16 = 8;
pub const PALETTE: [[u8; 3]; 16] = [
    [92, 70, 50],
    [104, 80, 58],
    [116, 91, 66],
    [128, 101, 74],
    [66, 112, 44],
    [88, 138, 54],
    [112, 162, 66],
    [142, 188, 84],
    [226, 170, 62],
    [198, 92, 60],
    [92, 134, 178],
    [122, 124, 130],
    [156, 96, 160],
    [84, 160, 146],
    [214, 206, 188],
    [70, 66, 76],
];

/// Deepest cells that can be asked for.
pub const DEEPEST: u8 = 10;

/// Place of a cell in the cube that holds the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub depth: u8,
    pub at: [u32; 3],
}

impl Cell {
    pub const ROOT: Self = Self {
        depth: 0,
        at: [0; 3],
    };

    pub fn child(self, octant: usize) -> Self {
        Self {
            depth: self.depth + 1,
            at: [0, 1, 2].map(|a| self.at[a] * 2 + (octant as u32 >> a & 1)),
        }
    }

    /// Which of its parent's children it is.
    pub fn octant(self) -> usize {
        (0..3).map(|a| ((self.at[a] & 1) as usize) << a).sum()
    }

    /// The cube's side is 1.
    pub fn size(self) -> f32 {
        1.0 / (1u32 << self.depth) as f32
    }

    pub fn middle(self) -> Vec3 {
        Vec3::from_array(self.at.map(|v| (v as f32 + 0.5) * self.size()))
    }

    /// A number that is its own, whatever the rule.
    pub fn grain(self) -> u32 {
        hash(
            self.at[0] as i32 + ((self.at[1] as i32) << 12),
            self.at[2] as i32,
            500 + self.depth as u32,
        )
    }
}

/// All that a cell knows when it gets its next value.
pub struct Input<'a, V> {
    /// None for the root.
    pub parent: Option<&'a V>,
    /// What the cell was after the last step. None if it is new, or below the form depth.
    pub own: Option<&'a V>,
    /// After the last step. None if there are none, or from the form depth on.
    pub children: Option<[&'a V; 8]>,
    /// Will its parent hear of it? Not below the form depth.
    pub heard: bool,
    pub cell: Cell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Empty,
    /// The same all through.
    Full(u16),
    /// Has finer parts. What it looks like if these are not shown, if anything.
    Open(Option<u16>),
}

pub trait Rule: Send + Sync {
    type Value: Clone + Default + PartialEq + Send + Sync;
    fn next(&self, input: Input<Self::Value>) -> Self::Value;
    fn look(&self, value: &Self::Value, cell: Cell) -> Look;

    /// Can a parent's change matter to this child? Saves work where it cannot.
    fn concerns(&self, _old: &Self::Value, _new: &Self::Value, _octant: usize) -> bool {
        true
    }
}

struct Node<V> {
    value: V,
    /// The first of eight in a row; 0 if there are none.
    children: u32,
    /// Its children are not what they were when it got its value.
    stirred: bool,
    /// Something changed in it or below it in the last step.
    active: bool,
}

impl<V> Node<V> {
    fn new(value: V) -> Self {
        Self {
            value,
            children: 0,
            stirred: false,
            active: false,
        }
    }
}

/// The cells of a form down to the form depth, while it grows.
pub struct Form<R: Rule> {
    pub rule: R,
    form_depth: u8,
    nodes: Vec<Node<R::Value>>,
    /// Places in `nodes` of eight that are no longer used.
    free: Vec<u32>,
    steps: u32,
}

impl<R: Rule> Form<R> {
    pub fn new(rule: R, form_depth: u8) -> Self {
        let value = rule.next(Input {
            parent: None,
            own: None,
            children: None,
            heard: true,
            cell: Cell::ROOT,
        });
        Self {
            rule,
            form_depth: form_depth.min(DEEPEST),
            nodes: vec![Node {
                active: true,
                ..Node::new(value)
            }],
            free: Vec::new(),
            steps: 0,
        }
    }

    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// Cells kept.
    pub fn len(&self) -> usize {
        self.nodes.len() - 8 * self.free.len()
    }

    /// It always has a root.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// One step. False if nothing changed, and then nothing ever will.
    pub fn step(&mut self) -> bool {
        self.steps += 1;
        self.renew(0, Cell::ROOT, None, false).1
    }

    /// Up to this many steps, fewer if the form settles. True if it did.
    pub fn run(&mut self, steps: u32) -> bool {
        (0..steps).any(|_| !self.step())
    }

    fn root(&self) -> &R::Value {
        &self.nodes[0].value
    }

    /// The smallest cell at a point, of those that are kept.
    fn find(&self, at: Vec3) -> (&R::Value, Cell) {
        let (mut id, mut cell) = (0, Cell::ROOT);
        while self.nodes[id].children > 0 {
            let above = at.cmpge(cell.middle());
            let octant = (0..3).map(|a| (above.test(a) as usize) << a).sum();
            id = self.nodes[id].children as usize + octant;
            cell = cell.child(octant);
        }
        (&self.nodes[id].value, cell)
    }

    fn values(&self, first: u32) -> [&R::Value; 8] {
        std::array::from_fn(|i| &self.nodes[first as usize + i].value)
    }

    /// Whether the cell's value changed, and whether anything in it did. As a value
    /// depends on nothing else, cells whose parent and children are as before are
    /// left alone.
    fn renew(
        &mut self,
        id: usize,
        cell: Cell,
        parent: Option<&R::Value>,
        parent_changed: bool,
    ) -> (bool, bool) {
        let Node {
            children: first,
            stirred,
            active,
            ..
        } = self.nodes[id];
        if !(parent_changed || stirred || active) {
            return (false, false);
        }
        // Held here while the cells below are renewed.
        let old = std::mem::take(&mut self.nodes[id].value);
        let mut value = old.clone();
        if parent_changed || stirred {
            let children = (first > 0).then(|| self.values(first));
            value = self.rule.next(Input {
                parent,
                own: Some(&old),
                children,
                heard: true,
                cell,
            });
        }
        let changed = value != old;
        let opens =
            cell.depth < self.form_depth && matches!(self.rule.look(&value, cell), Look::Open(_));
        let (mut stirred, mut active) = (false, changed);
        match (opens, first) {
            (true, 0) => {
                let first = self.eight();
                self.nodes[id].children = first;
                for i in 0..8 {
                    let value = self.below(&value, cell.child(i));
                    // They may open in the next step.
                    self.nodes[first as usize + i] = Node {
                        active: true,
                        ..Node::new(value)
                    };
                }
                (stirred, active) = (true, true);
            }
            (true, first) => {
                for i in 0..8 {
                    let concerned = changed && self.rule.concerns(&old, &value, i);
                    let below =
                        self.renew(first as usize + i, cell.child(i), Some(&value), concerned);
                    stirred |= below.0;
                    active |= below.1;
                }
            }
            (false, 0) => {}
            (false, first) => {
                self.drop_eight(first);
                self.nodes[id].children = 0;
                (stirred, active) = (true, true);
            }
        }
        self.nodes[id].value = value;
        self.nodes[id].stirred = stirred;
        self.nodes[id].active = active;
        (changed, active)
    }

    /// Value of a cell that hears only its parent.
    fn below(&self, parent: &R::Value, cell: Cell) -> R::Value {
        self.rule.next(Input {
            parent: Some(parent),
            own: None,
            children: None,
            heard: cell.depth <= self.form_depth,
            cell,
        })
    }

    fn eight(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            let first = self.nodes.len() as u32;
            self.nodes
                .extend((0..8).map(|_| Node::new(R::Value::default())));
            first
        })
    }

    fn drop_eight(&mut self, first: u32) {
        for i in 0..8 {
            let below = std::mem::take(&mut self.nodes[first as usize + i].children);
            if below > 0 {
                self.drop_eight(below);
            }
        }
        self.free.push(first);
    }

    /// Go through the form as it looks with cells down to `depth`. `join` gets a
    /// cell's look, or what its eight parts became.
    fn fold<T>(&self, depth: u8, join: &mut impl FnMut(Cell, Shown<T>) -> T) -> T {
        self.fold_at(0, Cell::ROOT, depth.min(DEEPEST), join)
    }

    fn fold_at<T>(
        &self,
        id: usize,
        cell: Cell,
        depth: u8,
        join: &mut impl FnMut(Cell, Shown<T>) -> T,
    ) -> T {
        let node = &self.nodes[id];
        if cell.depth >= self.form_depth {
            return self.fold_below(&node.value, cell, depth, join);
        }
        if node.children == 0 || cell.depth >= depth {
            // Not grown further yet, or not shown.
            let look = self.rule.look(&node.value, cell);
            return join(cell, Shown::Whole(material(look)));
        }
        let first = node.children as usize;
        let parts = std::array::from_fn(|i| self.fold_at(first + i, cell.child(i), depth, join));
        let look = self.rule.look(&node.value, cell);
        join(cell, Shown::Parts(parts, material(look)))
    }

    fn fold_below<T>(
        &self,
        value: &R::Value,
        cell: Cell,
        depth: u8,
        join: &mut impl FnMut(Cell, Shown<T>) -> T,
    ) -> T {
        let look = self.rule.look(value, cell);
        if !matches!(look, Look::Open(_)) || cell.depth >= depth {
            return join(cell, Shown::Whole(material(look)));
        }
        let parts = std::array::from_fn(|i| {
            let cell = cell.child(i);
            self.fold_below(&self.below(value, cell), cell, depth, join)
        });
        join(cell, Shown::Parts(parts, material(look)))
    }
}

enum Shown<T> {
    Whole(Option<u16>),
    /// And what it would be as a whole.
    Parts([T; 8], Option<u16>),
}

fn material(look: Look) -> Option<u16> {
    match look {
        Look::Empty => None,
        Look::Full(material) => Some(material),
        Look::Open(material) => material,
    }
}

/// What came of a little finer growth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refined {
    /// All that is wanted is there.
    Done,
    /// There is more to do, and nothing to see yet.
    Working,
    /// It looks different between these corners.
    Changed([Vec3; 2]),
}

/// A form with either kind of rule behind it, for those who do not care which.
pub trait Grows: Send + Sync {
    fn step(&mut self) -> bool;
    fn run(&mut self, steps: u32) -> bool;
    fn steps(&self) -> u32;
    /// Cells kept.
    fn cells(&self) -> usize;
    /// What is in a cell, with cells down to `depth`, put in an octree. The cell must
    /// not be below the form depth.
    /// `smooth` gives the finest a surface, from cells half their size.
    fn part(&self, cell: Cell, depth: u8, smooth: bool, tree: &mut Octree) -> Link;
    /// All of it.
    fn tree(&self, depth: u8) -> (Octree, Link) {
        let mut tree = Octree::new(Symmetry::None);
        let root = self.part(Cell::ROOT, depth, false, &mut tree);
        (tree, root)
    }
    /// As voxels.
    fn grid(&self, depth: u8) -> Grid;
    /// Which places should have the finest growth, by corner and size, if it has such.
    fn want(&mut self, _near: &dyn Fn(Vec3, f32) -> bool) {}
    /// A little of that, once all steps are done.
    fn refine(&mut self) -> Refined {
        Refined::Done
    }
}

impl<R: Rule> Grows for Form<R> {
    fn step(&mut self) -> bool {
        self.step()
    }

    fn run(&mut self, steps: u32) -> bool {
        self.run(steps)
    }

    fn steps(&self) -> u32 {
        self.steps
    }

    fn cells(&self) -> usize {
        self.len()
    }

    fn part(&self, cell: Cell, depth: u8, smooth: bool, tree: &mut Octree) -> Link {
        debug_assert!(cell.depth <= self.form_depth);
        let (mut id, mut above) = (0, Cell::ROOT);
        for level in (0..cell.depth).rev() {
            let node = &self.nodes[id];
            if node.children == 0 {
                let look = self.rule.look(&node.value, above);
                return material(look).map_or(Link::EMPTY, |m| tree.solid(m));
            }
            let octant = (0..3).map(|a| ((cell.at[a] >> level & 1) as usize) << a);
            let octant = octant.sum();
            (id, above) = (node.children as usize + octant, above.child(octant));
        }
        let made = (depth + smooth as u8).min(DEEPEST);
        self.fold_at(id, cell, made, &mut |cell, shown| match shown {
            Shown::Whole(None) => Link::EMPTY,
            Shown::Whole(Some(material)) => tree.solid(material),
            // Something thin inside, too little to take a shape from.
            Shown::Parts(parts, Some(material))
                if cell.depth == depth
                    && parts.iter().filter(|p| **p != Link::EMPTY).count() < 4 =>
            {
                tree.solid(material)
            }
            Shown::Parts(parts, _) => {
                let whole = tree.branch(parts);
                if cell.depth == depth {
                    tree.truncate(whole, 0)
                } else {
                    whole
                }
            }
        })
    }

    fn grid(&self, depth: u8) -> Grid {
        let mut grid = Grid::new(depth);
        self.fold(depth, &mut |cell, shown| {
            if let Shown::Whole(Some(material)) = shown {
                grid.fill(cell, material);
            }
        });
        grid
    }
}

/// All voxels at one depth, for looking at a form from the outside.
#[derive(Clone, PartialEq)]
pub struct Grid {
    pub depth: u8,
    /// One more than the material, or 0 for none. X goes fastest, then Y.
    voxels: Vec<u8>,
}

impl Grid {
    fn new(depth: u8) -> Self {
        Self {
            depth,
            voxels: vec![0; 1 << (3 * depth)],
        }
    }

    /// In few bytes: what comes next, and how often as two bytes.
    pub fn packed(&self) -> Vec<u8> {
        let same = self.voxels.chunk_by(|a, b| a == b);
        let runs = same.flat_map(|run| run.chunks(u16::MAX as usize));
        let bytes = runs.flat_map(|run| {
            let [low, high] = (run.len() as u16).to_le_bytes();
            [run[0], low, high]
        });
        bytes.collect()
    }

    /// None if these aren't the bytes of a grid that deep.
    pub fn unpacked(depth: u8, packed: &[u8]) -> Option<Self> {
        let (runs, []) = packed.as_chunks::<3>() else {
            return None;
        };
        let count = |run: &[u8; 3]| usize::from(u16::from_le_bytes([run[1], run[2]]));
        if runs.iter().map(count).sum::<usize>() != 1 << (3 * depth) {
            return None;
        }
        let voxels = runs
            .iter()
            .flat_map(|r| std::iter::repeat_n(r[0], count(r)));
        let voxels = voxels.collect();
        Some(Self { depth, voxels })
    }

    pub fn side(&self) -> usize {
        1 << self.depth
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        (z << self.depth | y) << self.depth | x
    }

    fn fill(&mut self, cell: Cell, material: u16) {
        let levels = self.depth - cell.depth;
        let [x, y, z] = cell.at.map(|v| (v as usize) << levels);
        for (z, y) in
            (z..z + (1 << levels)).flat_map(|z| (y..y + (1 << levels)).map(move |y| (z, y)))
        {
            let first = self.index([x, y, z]);
            self.voxels[first..first + (1 << levels)].fill(material as u8 + 1);
        }
    }

    /// Put what is in an octree of the same size where nothing is yet, as `to` has it from
    /// the place and the material there.
    pub fn lay(&mut self, tree: &Octree, root: Link, to: impl Fn([usize; 3], u16) -> Option<u16>) {
        let last = self.side() - 1;
        for i in 0..self.voxels.len() {
            let at = [i & last, i >> self.depth & last, i >> (2 * self.depth)];
            let place = at.map(|v| v as u64);
            let address = Address::from_grid(place, self.depth).expect("inside the cube");
            let there = tree.material(tree.get(root, &address));
            if self.voxels[i] == 0
                && let Some(material) = there.and_then(|m| to(at, m))
            {
                self.voxels[i] = material as u8 + 1;
            }
        }
    }

    /// Put something where nothing is yet.
    fn add(&mut self, at: [usize; 3], material: u16) {
        let i = self.index(at);
        if self.voxels[i] == 0 {
            self.voxels[i] = material as u8 + 1;
        }
    }

    pub fn get(&self, at: [usize; 3]) -> Option<u16> {
        (self.voxels[self.index(at)] as u16).checked_sub(1)
    }

    /// Voxels that hold something.
    pub fn filled(&self) -> impl Iterator<Item = ([usize; 3], u16)> + '_ {
        let last = self.side() - 1;
        let place = move |i: usize| [i & last, i >> self.depth & last, i >> (2 * self.depth)];
        let filled = self.voxels.iter().enumerate().filter(|(_, v)| **v > 0);
        filled.map(move |(i, v)| (place(i), *v as u16 - 1))
    }
}

/// How many threads grow and make things at once. One is left for the window.
#[cfg(not(target_arch = "wasm32"))]
fn threads() -> usize {
    let all = std::thread::available_parallelism().map_or(2, usize::from);
    all.saturating_sub(1).clamp(1, 16)
}

/// Do something for each, on threads. What comes of it is in the order of `items`.
#[cfg(not(target_arch = "wasm32"))]
fn each<T: Send, U: Send>(items: Vec<T>, work: impl Fn(T) -> U + Sync) -> Vec<U> {
    use std::sync::Mutex;
    let count = items.len();
    if count < 2 {
        return items.into_iter().map(work).collect();
    }
    let items = Mutex::new(items.into_iter().enumerate());
    let mut done: Vec<(usize, U)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads().min(count))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let item = items.lock().unwrap().next();
                        let Some((i, item)) = item else { return done };
                        done.push((i, work(item)));
                    }
                })
            })
            .collect();
        let results = threads.into_iter();
        results.flat_map(|t| t.join().unwrap()).collect()
    });
    done.sort_unstable_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// A number from 0 to 1 that depends only on these.
fn chance(id: u32, salt: u32) -> f32 {
    (hash(id as i32, salt as i32, 900) >> 8) as f32 / (1 << 24) as f32
}
