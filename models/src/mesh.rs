//! Shapes become voxels, and voxels a mesh. Every voxel is full, empty or cut by a plane. Faces on
//! the grid give full ones, whose edges stay hard. Bevels and curves give cut ones, which Lohko's
//! mesher turns into slopes.

use std::{
    collections::{HashMap, HashSet},
    panic::resume_unwind,
    sync::{Mutex, OnceLock},
    thread,
};

use glam::{DVec3, IVec3, Vec3, vec3};
use lohko::{Link, Octree, Symmetry, finish, pause};
use lohko_render::{
    contour,
    mesh::{Mesh, Vertex, View},
};

use crate::{
    maker::{MOST_WIDE, Mode, Shape},
    material::{Mat, Material, Materials},
};

mod cells;

/// How far around a cell counts for how round it is, and how many cells that is in a row.
const REACH: i32 = 2;
const WIDE: f32 = (2 * REACH + 1) as f32;
/// Empty cells around all that is made round.
const FRAME: i32 = 1;
const WAYS: [IVec3; 6] = [
    IVec3::X,
    IVec3::NEG_X,
    IVec3::Y,
    IVec3::NEG_Y,
    IVec3::Z,
    IVec3::NEG_Z,
];
/// What is made of fewer corners is drawn the same near and far.
const FEW: usize = 1200;
/// How many times the cells of a piece are made twice as wide.
const TIMES: usize = 3;
/// How much less or more of what is behind it a piece may hide in wider cells, seen along each axis.
/// Posts, wires and thin roofs would else be gone.
const OFF: f32 = 0.15;
/// Voxels along a side of what is skipped at once.
const BLOCK: i32 = 4;
/// Voxels along a side of what becomes cells of a tree in one go.
const AT_ONCE: i32 = 16;
/// So many cells, and so many triangles, are gone through between two pauses.
const CELLS: usize = 1 << 14;
const TRIANGLES: usize = 1 << 7;
/// Most voxels in the box around a part.
const MOST_VOXELS: i64 = 8 << 20;
/// Most voxels that all shapes of a part are looked at in.
const MOST_WORK: i64 = 200 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cell {
    Empty,
    Full(u16),
    Cut { away: f32, normal: Vec3, m: u16 },
}

impl Cell {
    /// All of it is there, or nearly: hard boxes lose a twentieth at most of the cells at their edges.
    fn is_whole(&self) -> bool {
        match self {
            Cell::Empty => false,
            Cell::Full(_) => true,
            Cell::Cut { away, .. } => *away < -0.45,
        }
    }

    fn shade(&self) -> Option<u16> {
        match self {
            Cell::Empty => None,
            Cell::Full(m) | Cell::Cut { m, .. } => Some(*m),
        }
    }
}

/// How much there is of a piece, and where. Lengths are voxels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bulk {
    pub volume: f64,
    /// In kilograms.
    pub weight: f64,
    /// The middle of its weight.
    pub centre: DVec3,
    /// Its weight times the squares of how far it is from the centre along x, y and z, and times
    /// the products xy, yz and zx.
    pub squares: [f64; 6],
    /// `grip`, `bounce` and `hard` of its materials, as much of each as there is of it.
    pub touch: [f64; 3],
}

impl Bulk {
    /// Of the same thing, in voxels that are so many times as long.
    pub(crate) fn smaller(self, times: f64) -> Self {
        let cube = times.powi(3);
        Self {
            volume: self.volume / cube,
            weight: self.weight / cube,
            centre: self.centre / times,
            squares: self.squares.map(|s| s / (cube * times * times)),
            ..self
        }
    }
}

/// How many voxels are a cubic metre.
const CUBIC_METRE: f64 = 32.0 * 32.0 * 32.0;

/// Voxels to look at, below which other cores would cost more than they help.
const FEW_WORK: i64 = 30_000;

/// How many can work at the same time. In a browser it is one.
fn cores() -> usize {
    if cfg!(target_family = "wasm") {
        return 1;
    }
    static ALL: OnceLock<usize> = OnceLock::new();
    *ALL.get_or_init(|| thread::available_parallelism().map_or(1, |n| n.get().min(8)))
}

/// Both of these at the same time.
fn both<A: Send, B>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B) -> (A, B) {
    thread::scope(|scope| {
        let a = scope.spawn(a);
        let b = b();
        (a.join().unwrap_or_else(|why| resume_unwind(why)), b)
    })
}

/// The voxels that shapes fill, and where the first one is. None if nothing adds any. In `parts` it stays
/// on one core and pauses.
async fn fill(
    shapes: &[Shape],
    materials: &Materials,
    parts: bool,
) -> Result<Option<(Grid, Vec3)>, String> {
    let adds = || shapes.iter().filter(|s| s.mode == Mode::Add);
    if adds().next().is_none() {
        return Ok(None);
    }
    let lo = adds().fold(Vec3::splat(1e9), |a, s| a.min(s.lo)).floor();
    let hi = adds().fold(Vec3::splat(-1e9), |a, s| a.max(s.hi)).ceil();
    let wide = (hi - lo).max_element();
    let size = (hi - lo).max(Vec3::ONE).as_ivec3();
    let volume = |v: IVec3| v.as_i64vec3().element_product();
    if wide > MOST_WIDE || volume(size) > MOST_VOXELS {
        return Err(format!(
            "a part of {size} voxels is too large: {MOST_WIDE} a side, and {MOST_VOXELS} in all"
        ));
    }
    let ranges = shapes.iter().map(|s| {
        let from = (s.lo - lo).floor().max(Vec3::ZERO).as_ivec3();
        (from, (s.hi - lo).ceil().as_ivec3().min(size))
    });
    let ranges: Vec<_> = ranges.collect();
    let work = ranges.iter().map(|(a, b)| volume((b - a).max(IVec3::ZERO)));
    let work: i64 = work.sum();
    if work > MOST_WORK {
        return Err("a part has too many large shapes".into());
    }
    let mut grid = Grid {
        cells: Vec::with_capacity(volume(size) as usize),
        size,
    };
    // Even empty ones take their time, if there are millions.
    for left in (0..volume(size) as usize).step_by(CELLS) {
        let some = CELLS.min(volume(size) as usize - left);
        grid.cells.resize(left + some, Cell::Empty);
        pause().await;
    }
    // Which of the blocks around what flows together are near it. It costs much to look at, and most
    // of the box around it is empty.
    let near = |shape: &Shape, (from, to): (IVec3, IVec3)| {
        let blocks = (to - from + BLOCK - 1).max(IVec3::ZERO) / BLOCK;
        let one = |i: i32| {
            let i = IVec3::new(
                i % blocks.x,
                i / blocks.x % blocks.y,
                i / blocks.x / blocks.y,
            );
            let middle = lo + (from + i * BLOCK).as_vec3() + BLOCK as f32 / 2.0;
            // Twice as far as the corners are, as stretched balls only guess how far they are.
            (shape.field)(middle) < BLOCK as f32 * 1.8 + 1.0
        };
        let count = shape.pick.is_some().then(|| blocks.element_product());
        let seen: Vec<bool> = (0..count.unwrap_or(0)).map(one).collect();
        (blocks, seen)
    };
    let mut known = Vec::new();
    for (shape, range) in shapes.iter().zip(&ranges) {
        known.push(near(shape, *range));
        pause().await;
    }
    // A shape in the layers from `first` on. None knows of another, so they can be filled at the same time.
    let layer = (size.x * size.y) as usize;
    let one = |number: usize, first: i32, cells: &mut [Cell]| {
        let last = first + (cells.len() / layer) as i32;
        let (shape, (from, to), (blocks, seen)) =
            (&shapes[number], &ranges[number], &known[number]);
        for z in from.z.max(first)..to.z.min(last) {
            for y in from.y..to.y {
                for x in from.x..to.x {
                    let i = (IVec3::new(x, y, z) - from) / BLOCK;
                    let block = ((i.z * blocks.y + i.y) * blocks.x + i.x) as usize;
                    if !seen.is_empty() && !seen[block] {
                        continue;
                    }
                    let p = lo + vec3(x as f32, y as f32, z as f32) + 0.5;
                    let place = (((z - first) * size.y + y) * size.x + x) as usize;
                    cells[place] = shape.over(cells[place], p, materials);
                }
            }
        }
    };
    let some = |first: i32, cells: &mut [Cell]| {
        (0..shapes.len()).for_each(|number| one(number, first, cells));
    };
    match cores().min(size.z as usize) {
        _ if parts => {
            for (z, cells) in grid.cells.chunks_mut(layer).enumerate() {
                let z = z as i32;
                let here = |i: &usize| (ranges[*i].0.z..ranges[*i].1.z).contains(&z);
                for number in (0..shapes.len()).filter(here) {
                    one(number, z, cells);
                    pause().await;
                }
            }
        }
        many if many > 1 && work > FEW_WORK => {
            // More parts than cores, as some layers have more in them than others.
            let high = (size.z as usize).div_ceil(many * 4);
            let parts = grid.cells.chunks_mut(layer * high).enumerate();
            let parts = Mutex::new(parts);
            let next = || parts.lock().expect("no other has failed").next();
            let work = || {
                while let Some((number, cells)) = next() {
                    some((number * high) as i32, cells);
                }
            };
            thread::scope(|scope| {
                for _ in 1..many {
                    scope.spawn(work);
                }
                work();
            });
        }
        _ => some(0, &mut grid.cells),
    }
    Ok(Some((grid, lo)))
}

fn uses(shapes: &[Shape], materials: &Materials, test: impl Fn(&Material) -> bool) -> bool {
    let matches = |m: &Mat| test(materials.get(*m));
    shapes
        .iter()
        .any(|s| s.mode != Mode::Cut && (matches(&s.m) || s.picks.iter().any(matches)))
}

/// All voxels that are at least half full, by their lowest corners.
pub(crate) fn voxels(
    shapes: &[Shape],
    materials: &Materials,
) -> Result<Vec<(IVec3, String)>, String> {
    let Some((mut grid, lo)) = finish(fill(shapes, materials, false))? else {
        return Ok(Vec::new());
    };
    if uses(shapes, materials, |m| m.round > 0.0) {
        finish(grid.soften(materials, false));
    }
    let names = materials.names();
    let (wide, high) = (grid.size.x, grid.size.y);
    let lo = lo.as_ivec3();
    let one = |(i, cell): (usize, &Cell)| {
        let m = match cell {
            Cell::Full(m) => *m,
            Cell::Cut { away, m, .. } if *away <= 0.0 => *m,
            _ => return None,
        };
        let i = i as i32;
        let at = IVec3::new(i % wide, i / wide % high, i / wide / high);
        Some((at + lo, names[materials.place_of_shade(m)].to_owned()))
    };
    Ok(grid.cells.iter().enumerate().filter_map(one).collect())
}

/// The same piece in wider cells, for who is far away.
#[derive(Clone, Debug, PartialEq)]
pub struct Far {
    /// How wide its cells are, in voxels.
    pub wide: f32,
    pub vertices: Vec<Vertex>,
}

/// What a grid is in cells twice as wide, `wide` voxels each, with its sides. None if it no longer is the
/// same thing, of which one saw so many cells along x, y and z.
async fn simpler(
    grid: &Grid,
    hides: [usize; 3],
    (lo, wide): (Vec3, f32),
    round: &[&Shape],
    materials: &Materials,
    curved: bool,
) -> Option<(Grid, Vec<Vertex>)> {
    let next = grid.wider().await;
    let mut both = hides.iter().zip(next.hides().await);
    let off = both.any(|(old, new)| (new as f32 * wide * wide / *old as f32 - 1.0).abs() > OFF);
    if off {
        return None;
    }
    let vertices = if curved {
        cells::draw(&next, (lo, wide), materials, true).await
    } else {
        surface(&next, (lo, wide), round, materials).await
    };
    Some((next, vertices))
}

/// Adds the number of voxels that are not empty to `voxels`. In `parts` it stays on one core and pauses
/// often, and else it is done sooner.
pub(crate) async fn build(
    shapes: &[Shape],
    materials: &Materials,
    voxels: &mut usize,
    parts: bool,
) -> Result<(Vec<Vertex>, Vec<Far>, Bulk, Option<Vec<Vertex>>), String> {
    let Some((mut grid, lo)) = fill(shapes, materials, parts).await? else {
        return Ok((Vec::new(), Vec::new(), Bulk::default(), None));
    };
    // Paint and collision start from the same cells. Keep just one mesh when they agree.
    let drawn = |m: &Material| m.model_round.unwrap_or(m.round);
    let cells = uses(shapes, materials, |m| m.cells) && !uses(shapes, materials, |m| m.clear > 0.0);
    let rounded = uses(shapes, materials, |m| drawn(m) > 0.0);
    let curved = cells && uses(shapes, materials, |m| drawn(m) > 0.35);
    let separate = cells || uses(shapes, materials, |m| drawn(m) != m.round);
    let soft = uses(shapes, materials, |m| m.round > 0.0);
    let mut plain = (separate && (soft || cells)).then(|| grid.clone());
    if soft {
        grid.soften(materials, false).await;
    }
    for some in grid.cells.chunks(CELLS) {
        *voxels += some.iter().filter(|c| !matches!(c, Cell::Empty)).count();
        pause().await;
    }
    let bulk = grid.bulk(lo.as_dvec3(), materials).await;
    let round: Vec<&Shape> = shapes.iter().filter(|s| s.mode == Mode::Add).collect();
    let solid = if separate {
        let corners = surface(&grid, (lo, 1.0), &round, materials).await;
        // At a distance start with the cut cells of a curve or the full cells
        // of a board. Only the close-up drawing loses the stray bumps.
        if cells {
            if !curved && let Some(raw) = &plain {
                grid.cells.clone_from(&raw.cells);
            }
        } else {
            if let Some(raw) = plain.take() {
                grid = raw;
            }
            if rounded {
                grid.soften(materials, true).await;
            }
        }
        Some(corners)
    } else {
        None
    };
    // What it is in wider cells, until it no longer is the same thing. The first of them is made
    // beside the finest, before it is known whether that has enough triangles.
    let hides = grid.hides().await;
    let finest = || async {
        if let Some(mut raw) = plain {
            cells::clean(&mut raw, rounded).await;
            cells::draw(&raw, (lo, 1.), materials, rounded).await
        } else {
            surface(&grid, (lo, 1.0), &round, materials).await
        }
    };
    let (mut ready, vertices) = if !parts && cores() > 1 && grid.cells.len() as i64 > FEW_WORK {
        let first = || finish(simpler(&grid, hides, (lo, 2.0), &round, materials, curved));
        let finest = || finish(finest());
        let (first, finest) = both(first, finest);
        (Some(first), finest)
    } else {
        let finest = finest().await;
        (None, finest)
    };
    let mut far: Vec<Far> = Vec::new();
    let mut before = vertices.len();
    let mut wide = 1.0;
    for _ in 0..TIMES {
        if before < FEW {
            break;
        }
        wide *= 2.0;
        let next = match ready.take() {
            Some(ready) => ready,
            None => simpler(&grid, hides, (lo, wide), &round, materials, curved).await,
        };
        let Some((next, vertices)) = next else {
            break;
        };
        grid = next;
        // A merged board can already have few faces up close. Keep its cheaper
        // distance mesh even when it saves less than a third.
        if (cells && vertices.len() < before) || vertices.len() * 3 <= before * 2 {
            before = vertices.len();
            far.push(Far { wide, vertices });
        }
    }
    Ok((vertices, far, bulk, solid))
}

/// All sides of the cells of a grid, which are so many voxels wide and begin at `lo`.
async fn surface(
    grid: &Grid,
    (lo, wide): (Vec3, f32),
    round: &[&Shape],
    materials: &Materials,
) -> Vec<Vertex> {
    let n = (grid.size.max_element() as u32).next_power_of_two() as i32;
    let is_clear = |m: u16| materials.of_shade(m).clear > 0.0;
    let mut any = false;
    for some in grid.cells.chunks(CELLS) {
        any = any || some.iter().any(|c| c.shade().is_some_and(is_clear));
        pause().await;
    }
    // What is clear hides nothing, so it gets sides of its own.
    let mut vertices = Vec::new();
    for clear in [false, true] {
        if !clear || any {
            let own = |m: u16| is_clear(m) == clear;
            vertices.extend(sides(grid, &own, lo / wide, n, materials).await);
        }
    }
    if wide > 1.0 {
        for v in &mut vertices {
            v.position = v.position.map(|p| p * wide);
        }
    }
    if round.iter().any(|s| s.pick.is_some()) {
        smooth(&mut vertices, round, wide).await;
    }
    vertices
}

/// What flows together is shaded as the round thing that it is, and not by its small flat sides.
async fn smooth(vertices: &mut [Vertex], shapes: &[&Shape], wide: f32) {
    // Most corners are those of six triangles.
    let mut known: HashMap<(usize, [u32; 3]), Vec3> = HashMap::new();
    for (i, side) in vertices.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        if i % TRIANGLES == 0 {
            pause().await;
        }
        let middle = side.iter().map(|v| Vec3::from(v.position)).sum::<Vec3>() / 3.0;
        let away = |i: usize| (shapes[i].field)(middle).abs();
        let near = if shapes.len() == 1 {
            0
        } else {
            let all = (0..shapes.len()).map(|i| (away(i), i));
            let near = all.min_by(|a, b| a.0.total_cmp(&b.0));
            near.map_or(0, |(_, i)| i)
        };
        if shapes[near].pick.is_none() || away(near) > wide {
            continue;
        }
        let flat = Vec3::from_slice(&side[0].normal.map(f32::from)[..3]);
        for v in side {
            let own = known.entry((near, v.position.map(f32::to_bits)));
            let own = *own.or_insert_with(|| shapes[near].slope(Vec3::from(v.position), 0.4));
            // At an edge that is cut, the side itself knows better.
            if own.dot(flat) > 0.4 * flat.length() {
                let [x, y, z] = (own * 127.0).to_array().map(|n| n.round() as i8);
                v.normal = [x, y, z, v.normal[3]];
            }
        }
    }
}

/// Takes away the triangles that are all inside one of these solids, deeper than a voxel of theirs.
/// Each solid has its shapes, and how fine they are.
pub(crate) async fn bury(vertices: &mut Vec<Vertex>, solids: &[(&[Shape], f32)]) {
    let mut known: HashMap<[u32; 3], u64> = HashMap::new();
    // Which of them a corner is deep in, as bits.
    let mut deep = |v: &Vertex| {
        *known
            .entry(v.position.map(f32::to_bits))
            .or_insert_with(|| {
                let p = Vec3::from(v.position);
                let within = |(shapes, fine): &(&[Shape], f32)| depth(shapes, p) < -1.0 / fine;
                let all = solids.iter().take(64).enumerate();
                all.fold(0, |bits, (i, s)| bits | u64::from(within(s)) << i)
            })
    };
    let mut kept = Vec::new();
    for some in vertices.as_chunks::<3>().0.chunks(TRIANGLES) {
        let seen = some.iter();
        let seen = seen.filter(|side| side.iter().fold(u64::MAX, |all, v| all & deep(v)) == 0);
        kept.extend(seen.flatten());
        pause().await;
    }
    *vertices = kept;
}

/// How far a place is from all of these together.
fn depth(shapes: &[Shape], p: Vec3) -> f32 {
    let mut away = 1e6f32;
    for s in shapes {
        let near = p.cmpge(s.lo).all() && p.cmple(s.hi).all();
        match s.mode {
            Mode::Add if near => away = away.min((s.field)(p)),
            Mode::Cut if away < 0.0 => away = away.max(-(s.field)(p)),
            _ => {}
        }
    }
    away
}

/// The sides of those voxels whose shades are asked for, in a cube of `n`.
async fn sides(
    grid: &Grid,
    own: &dyn Fn(u16) -> bool,
    lo: Vec3,
    n: i32,
    materials: &Materials,
) -> Vec<Vertex> {
    let mut tree = Octree::new(Symmetry::None);
    let root = grid.tree(&mut tree, n, own).await;
    let view = View {
        palette: &materials.looks,
        eye: Vec3::ZERO,
        max_lod: n.trailing_zeros() as u8,
        detail: 0.0,
        tint_lod: false,
        outlines: false,
        smooth: 1.0,
    };
    let mesh = contour::build_in_parts(&tree, root, &view).await;
    let mut vertices = merge(&mesh, n as f32, lo, materials).await;
    // Give triangles along a curve a common normal where the same soft material meets.
    // Leave sharp folds and the edges of a different material alone.
    let soft = |v: &Vertex| {
        let [lo, hi, ..] = v.color;
        let m = u16::from_le_bytes([lo, hi]);
        let round = materials.of_shade(m).model_round?;
        let key = (v.position.map(f32::to_bits), materials.place_of_shade(m));
        (round > 0.0).then_some((key, round))
    };
    let normal = |v: &Vertex| Vec3::from_slice(&v.normal.map(f32::from)[..3]);
    let mut normals = HashMap::new();
    for some in vertices.chunks(CELLS) {
        for v in some {
            if let Some((key, _)) = soft(v) {
                *normals.entry(key).or_insert(Vec3::ZERO) += normal(v);
            }
        }
        pause().await;
    }
    for (i, v) in vertices.iter_mut().enumerate() {
        if i % CELLS == 0 {
            pause().await;
        }
        let [low, high, zero, _] = v.color;
        if let Some((key, round)) = soft(v) {
            let shared = normals[&key].normalize_or_zero();
            let flat = normal(v).normalize_or_zero();
            if shared.dot(flat) > 0.8 {
                let n = flat.lerp(shared, round).normalize() * 127.0;
                let [x, y, z] = n.to_array().map(|p| p.round() as i8);
                v.normal = [x, y, z, v.normal[3]];
            }
        }
        (v.color, v.normal[3]) = materials.look([low, high, zero]);
    }
    vertices
}

/// The one that is there most often, and of those the first.
fn most(shades: impl Iterator<Item = u16>) -> Option<u16> {
    let mut counts: Vec<(u16, u32)> = Vec::new();
    for shade in shades {
        match counts.iter_mut().find(|c| c.0 == shade) {
            Some(one) => one.1 += 1,
            None => counts.push((shade, 1)),
        }
    }
    let first = counts.iter().rev().max_by_key(|c| c.1);
    first.map(|c| c.0)
}

#[derive(Clone)]
struct Grid {
    cells: Vec<Cell>,
    size: IVec3,
}

impl Grid {
    fn place(&self, [x, y, z]: [i32; 3]) -> usize {
        ((z * self.size.y + y) * self.size.x + x) as usize
    }

    /// Corners and steps of materials with `round` give way. How full it is around a cell tells how
    /// far it is from the surface there, and flat sides stay where they are.
    async fn soften(&mut self, materials: &Materials, drawing: bool) {
        let size = self.size;
        let full = |cell: &Cell| match cell {
            Cell::Empty => 0.0,
            Cell::Full(_) => 1.0,
            Cell::Cut { away, .. } => (0.5 - away).clamp(0.0, 1.0),
        };
        // Along one axis after another, in a frame of empty cells.
        let wide = size + 2 * FRAME;
        let index = |p: IVec3| ((p.z * wide.y + p.y) * wide.x + p.x) as usize;
        let mut near = vec![0.0f32; wide.as_i64vec3().element_product() as usize];
        for z in 0..size.z {
            pause().await;
            for y in 0..size.y {
                for x in 0..size.x {
                    let cell = &self.cells[self.place([x, y, z])];
                    near[index(IVec3::new(x, y, z) + FRAME)] = full(cell);
                }
            }
        }
        let steps = [1, wide.x, wide.x * wide.y];
        for (axis, step) in steps.into_iter().enumerate() {
            let old = near.clone();
            for z in 0..wide.z {
                pause().await;
                for y in 0..wide.y {
                    for x in 0..wide.x {
                        let p = IVec3::new(x, y, z);
                        let i = index(p) as i32;
                        let at = |by: i32| match (0..wide[axis]).contains(&(p[axis] + by)) {
                            true => old[(i + by * step) as usize],
                            false => 0.0,
                        };
                        near[i as usize] = (-REACH..=REACH).map(at).sum::<f32>() / WIDE;
                    }
                }
            }
        }
        let old = self.cells.clone();
        for z in 0..size.z {
            pause().await;
            for y in 0..size.y {
                for x in 0..size.x {
                    let place = self.place([x, y, z]);
                    let p = IVec3::new(x, y, z);
                    let beside = |by: IVec3| {
                        let p = p + by;
                        let inside = p.cmpge(IVec3::ZERO).all() && p.cmplt(size).all();
                        inside.then(|| &old[self.place(p.to_array())])
                    };
                    let cell = &old[place];
                    if matches!(cell, Cell::Cut { .. }) {
                        continue;
                    }
                    // Only what is at the surface.
                    let is_full = matches!(cell, Cell::Full(_));
                    let other = |by: &IVec3| {
                        beside(*by).is_some_and(|c| matches!(c, Cell::Full(_))) != is_full
                    };
                    if !WAYS.iter().any(other) {
                        continue;
                    }
                    let shade = match cell {
                        Cell::Full(m) => Some(*m),
                        _ => WAYS.iter().find_map(|by| beside(*by)?.shade()),
                    };
                    let Some(m) = shade else { continue };
                    let material = materials.of_shade(m);
                    let mut round = material.round;
                    if drawing && let Some(value) = material.model_round {
                        // A rod or ball already cuts the cells along its curve. Moving the
                        // full cells beside those cuts would leave teeth along the curve.
                        // Keep the existing smoothing of models made from blocks.
                        if material.round == 0.0
                            && WAYS
                                .iter()
                                .any(|by| matches!(beside(*by), Some(Cell::Cut { .. })))
                        {
                            continue;
                        }
                        round = value;
                    }
                    // A thin thing would be gone.
                    let is_thin = [IVec3::X, IVec3::Y, IVec3::Z].iter().any(|a| {
                        let some = |by: IVec3| beside(by).is_some_and(|c| c.shade().is_some());
                        match is_full {
                            true => !some(*a) && !some(-*a),
                            false => some(*a) && some(-*a),
                        }
                    });
                    if round <= 0.0 || is_thin {
                        continue;
                    }
                    let i = index(p + FRAME);
                    let slope = |a: usize| {
                        (near[i + steps[a] as usize] - near[i - steps[a] as usize]) / 2.0
                    };
                    let slope = vec3(slope(0), slope(1), slope(2));
                    let steep = slope.length();
                    if steep < 0.04 {
                        continue;
                    }
                    let normal = -slope / steep;
                    // Where a plane would have to be so that it is as full around there. Less round, it
                    // goes less far from the side that the cell has.
                    let own = if is_full { -0.5 } else { 0.5 } * normal.abs().element_sum();
                    let away = own + ((0.5 - near[i]) / steep - own) * round;
                    let reach = normal.abs().element_sum() / 2.0 - 0.01;
                    self.cells[place] = match away {
                        a if a >= reach => Cell::Empty,
                        a if a <= -reach => Cell::Full(m),
                        away => Cell::Cut { away, normal, m },
                    };
                }
            }
        }
    }

    /// The same in cells twice as wide. Each is of what most of the surface in it is of, as a roof can
    /// be thin and what is under it isn't seen.
    async fn wider(&self) -> Self {
        let size = (self.size + 1) / 2;
        let at = |p: IVec3| {
            let inside = p.cmpge(IVec3::ZERO).all() && p.cmplt(self.size).all();
            inside.then(|| self.cells[self.place(p.to_array())])
        };
        // The shade of a cell, if it is at the surface.
        let outer = |p: IVec3| {
            let shade = at(p)?.shade()?;
            let open = |by: &IVec3| !at(p + *by).is_some_and(|c| c.is_whole());
            WAYS.iter().any(open).then_some(shade)
        };
        let mut wider = Self {
            cells: vec![Cell::Empty; size.as_i64vec3().element_product() as usize],
            size,
        };
        for i in 0..wider.cells.len() as i32 {
            if (i as usize).is_multiple_of(CELLS / 8) {
                pause().await;
            }
            let p = IVec3::new(i % size.x, i / size.x % size.y, i / size.x / size.y);
            let own = || (0..8).map(|k| p * 2 + IVec3::new(k & 1, k >> 1 & 1, k >> 2));
            let (mut full, mut slope, mut slopes) = (0.0, Vec3::ZERO, 0.0);
            for cell in own().filter_map(at) {
                match cell {
                    Cell::Empty => {}
                    _ if cell.is_whole() => full += 1.0,
                    Cell::Full(_) => {}
                    Cell::Cut { away, normal, .. } => {
                        full += (0.5 - away).clamp(0.0, 1.0);
                        (slope, slopes) = (slope + normal, slopes + 1.0);
                    }
                }
            }
            if full == 0.0 {
                continue;
            }
            let any = || most(own().filter_map(|p| at(p)?.shade()));
            let Some(m) = most(own().filter_map(outer)).or_else(any) else {
                continue;
            };
            let away = 0.5 - full / 8.0;
            wider.cells[i as usize] = match slope.try_normalize() {
                // Where they look the same way, it is a slope.
                Some(normal) if slope.length() > 0.8 * slopes => {
                    let reach = normal.abs().element_sum() / 2.0 - 0.01;
                    match away {
                        a if a >= reach => Cell::Empty,
                        a if a <= -reach => Cell::Full(m),
                        away => Cell::Cut { away, normal, m },
                    }
                }
                _ if away <= 0.0 => Cell::Full(m),
                _ => Cell::Empty,
            };
        }
        wider
    }

    /// How many cells one sees along x, y and z.
    async fn hides(&self) -> [usize; 3] {
        let size = self.size.to_array();
        let mut seen =
            [0, 1, 2].map(|a| vec![false; (size[(a + 1) % 3] * size[(a + 2) % 3]) as usize]);
        for (i, cell) in self.cells.iter().enumerate() {
            if i % CELLS == 0 {
                pause().await;
            }
            // Those that are half full at least.
            if matches!(cell, Cell::Empty) || matches!(cell, Cell::Cut { away, .. } if *away > 0.0)
            {
                continue;
            }
            let i = i as i32;
            let p = [i % size[0], i / size[0] % size[1], i / size[0] / size[1]];
            for (a, seen) in seen.iter_mut().enumerate() {
                let (u, v) = ((a + 1) % 3, (a + 2) % 3);
                seen[(p[v] * size[u] + p[u]) as usize] = true;
            }
        }
        seen.map(|own| own.into_iter().filter(|s| *s).count())
    }

    async fn bulk(&self, lo: DVec3, materials: &Materials) -> Bulk {
        let mut bulk = Bulk::default();
        let (mut first, mut second) = (DVec3::ZERO, [0.0; 6]);
        for (i, cell) in self.cells.iter().enumerate() {
            if i % CELLS == 0 {
                pause().await;
            }
            let (part, m) = match cell {
                Cell::Empty => continue,
                Cell::Full(m) => (1.0, m),
                // What a plane at that distance from the middle leaves, near enough.
                Cell::Cut { away, m, .. } => (f64::from(0.5 - away).clamp(0.0, 1.0), m),
            };
            let (i, wide, high) = (i as i32, self.size.x, self.size.y);
            let at = IVec3::new(i % wide, i / wide % high, i / wide / high);
            // From the corner of the grid, where the numbers are small.
            let p = at.as_dvec3() + 0.5;
            let weight = part * f64::from(materials.of_shade(*m).weight) / CUBIC_METRE;
            bulk.volume += part;
            bulk.weight += weight;
            let own = materials.of_shade(*m);
            for (sum, of) in bulk.touch.iter_mut().zip([own.grip, own.bounce, own.hard]) {
                *sum += part * f64::from(of);
            }
            first += p * weight;
            let pairs = [
                p.x * p.x,
                p.y * p.y,
                p.z * p.z,
                p.x * p.y,
                p.y * p.z,
                p.z * p.x,
            ];
            let own = [1.0, 1.0, 1.0, 0.0, 0.0, 0.0].map(|v| v / 12.0);
            for (k, sum) in second.iter_mut().enumerate() {
                *sum += (pairs[k] + own[k]) * weight;
            }
        }
        if bulk.volume > 0.0 {
            bulk.touch = bulk.touch.map(|sum| sum / bulk.volume);
        }
        if bulk.weight > 0.0 {
            let c = first / bulk.weight;
            let pairs = [
                c.x * c.x,
                c.y * c.y,
                c.z * c.z,
                c.x * c.y,
                c.y * c.z,
                c.z * c.x,
            ];
            bulk.squares = std::array::from_fn(|k| second[k] - pairs[k] * bulk.weight);
            bulk.centre = c + lo;
        }
        bulk
    }

    /// The cells that are asked for, in a cube of `n`.
    async fn tree(&self, tree: &mut Octree, n: i32, own: &dyn Fn(u16) -> bool) -> Link {
        let wide = n.min(AT_ONCE);
        let many = n / wide;
        let mut all = Vec::new();
        for i in 0..many * many * many {
            let at = [i % many, i / many % many, i / many / many].map(|v| v * wide);
            all.push(self.grow(tree, at, wide, own));
            pause().await;
        }
        tree.cube(all)
    }

    fn grow(&self, tree: &mut Octree, min: [i32; 3], size: i32, own: &dyn Fn(u16) -> bool) -> Link {
        if min.iter().zip(self.size.to_array()).any(|(a, b)| *a >= b) {
            return Link::EMPTY;
        }
        if size > 1 {
            let half = size / 2;
            let children = std::array::from_fn(|i| {
                let at = [0, 1, 2].map(|a| min[a] + (i as i32 >> a & 1) * half);
                self.grow(tree, at, half, own)
            });
            return tree.branch(children);
        }
        let cell = self.cells[self.place(min)];
        match cell {
            _ if !cell.shade().is_some_and(own) => Link::EMPTY,
            Cell::Empty => Link::EMPTY,
            Cell::Full(m) => tree.solid(m),
            Cell::Cut { away, normal, m } => {
                let point = Vec3::splat(0.5) - normal * away;
                tree.plane(point.as_dvec3().to_array(), normal.as_dvec3().to_array(), m)
            }
        }
    }
}

impl Shape {
    /// Which way leads out of it.
    fn slope(&self, p: Vec3, e: f32) -> Vec3 {
        if self.pick.is_some() {
            // Four corners of a cube tell it too, in fewer looks.
            let ways = [
                vec3(1.0, -1.0, -1.0),
                vec3(-1.0, -1.0, 1.0),
                vec3(-1.0, 1.0, -1.0),
                Vec3::ONE,
            ];
            let slope: Vec3 = ways.iter().map(|w| *w * (self.field)(p + *w * e)).sum();
            return slope.try_normalize().unwrap_or(Vec3::Y);
        }
        let d = |a: Vec3| (self.field)(p + a) - (self.field)(p - a);
        let slope = vec3(d(Vec3::X * e), d(Vec3::Y * e), d(Vec3::Z * e));
        slope.try_normalize().unwrap_or(Vec3::Y)
    }

    fn over(&self, cell: Cell, p: Vec3, materials: &Materials) -> Cell {
        let away = (self.field)(p);
        let m = match &self.pick {
            Some(pick) if away < 1.0 => pick(p),
            _ => self.m,
        };
        let mine = materials.shade(m, p);
        if self.mode == Mode::Paint {
            return match cell {
                Cell::Full(_) if away < 0.0 => Cell::Full(mine),
                Cell::Cut {
                    away: a, normal, ..
                } if away < 0.0 => Cell::Cut {
                    away: a,
                    normal,
                    m: mine,
                },
                other => other,
            };
        }
        if away > 1.0 {
            return cell;
        }
        // A plane this deep leaves nothing out, however it is turned.
        if self.mode == Mode::Add && away < -0.9 {
            return Cell::Full(mine);
        }
        let normal = self.slope(p, 0.05);
        let reach = normal.abs().element_sum() / 2.0 - 0.01;
        if away >= reach {
            return cell;
        }
        let full = away <= -reach;
        if self.mode == Mode::Cut {
            return match cell {
                Cell::Empty => cell,
                _ if full => Cell::Empty,
                Cell::Full(m) => Cell::Cut {
                    away: -away,
                    normal: -normal,
                    m,
                },
                Cell::Cut { away: a, .. } if a > -away => cell,
                Cell::Cut { m, .. } => Cell::Cut {
                    away: -away,
                    normal: -normal,
                    m,
                },
            };
        }
        let cut = Cell::Cut {
            away,
            normal,
            m: mine,
        };
        match cell {
            _ if full => Cell::Full(mine),
            Cell::Full(_) => cell,
            // Two that share a voxel: whichever fills more of it.
            Cell::Cut { away: a, .. } if a < away => cell,
            _ => cut,
        }
    }
}

type Plane = (usize, bool, i32, [u8; 4]);

/// Flat faces on the grid that look the same become one.
async fn merge(mesh: &Mesh, size: f32, lo: Vec3, materials: &Materials) -> Vec<Vertex> {
    let mut flat: HashMap<Plane, Vec<[i32; 2]>> = HashMap::new();
    let mut out = Vec::new();
    let whole = |v: f32| (v - v.round()).abs() < 2e-3;
    let place = |v: &Vertex| Vec3::from(v.position) * size;
    let mut i = 0;
    let mut next = 0;
    while i < mesh.indices.len() {
        if i >= next {
            next = i + 3 * TRIANGLES * 8;
            pause().await;
        }
        let at = |k: usize| mesh.vertices[mesh.indices[k] as usize];
        // A quad is two triangles that share their first corner and an edge.
        let quad = i + 6 <= mesh.indices.len()
            && mesh.indices[i] == mesh.indices[i + 3]
            && mesh.indices[i + 2] == mesh.indices[i + 4];
        if quad {
            let v = [at(i), at(i + 1), at(i + 2), at(i + 5)];
            let p = v.map(|v| place(&v));
            let side = (0..3).find(|a| v[0].normal[*a].unsigned_abs() == 127);
            if let Some(a) = side
                && p.iter().all(|p| whole(p.x) && whole(p.y) && whole(p.z))
            {
                let low = p[0].min(p[1]).min(p[2]).min(p[3]).round().as_ivec3();
                let high = p[0].max(p[1]).max(p[2]).max(p[3]).round().as_ivec3();
                let (u, w) = ((a + 1) % 3, (a + 2) % 3);
                if high[u] - low[u] == 1 && high[w] - low[w] == 1 {
                    let key = (a, v[0].normal[a] > 0, low[a], v[0].color);
                    flat.entry(key).or_default().push([low[u], low[w]]);
                    i += 6;
                    continue;
                }
            }
        }
        for k in i..i + 3 {
            let v = at(k);
            out.push(Vertex {
                position: (place(&v) + lo).to_array(),
                ..v
            });
        }
        i += 3;
    }
    rectangles(flat, lo, materials, &mut out).await;
    out
}

async fn rectangles(
    flat: HashMap<Plane, Vec<[i32; 2]>>,
    lo: Vec3,
    materials: &Materials,
    out: &mut Vec<Vertex>,
) {
    let mut flat: Vec<_> = flat.into_iter().collect();
    // In the order of the colours, and not of the numbers that stand for them.
    flat.sort_by_key(|((a, up, level, look), _)| {
        let [low, high, zero, _] = *look;
        (*a, *up, *level, materials.look([low, high, zero]).0, *look)
    });
    for ((a, up, level, color), mut cells) in flat {
        pause().await;
        cells.sort_by_key(|c| [c[1], c[0]]);
        let mut left: HashSet<[i32; 2]> = cells.iter().copied().collect();
        for [u, w] in cells {
            if !left.contains(&[u, w]) {
                continue;
            }
            let mut wide = 1;
            while left.contains(&[u + wide, w]) {
                wide += 1;
            }
            let mut high = 1;
            while (0..wide).all(|i| left.contains(&[u + i, w + high])) {
                high += 1;
            }
            for i in 0..wide {
                for j in 0..high {
                    left.remove(&[u + i, w + j]);
                }
            }
            let corner = |i: i32, j: i32| {
                let mut p = [0.0; 3];
                p[a] = level as f32;
                // A little more, as larger faces meet the corners of smaller ones between their own.
                let more = |i: i32| if i == 0 { -0.012 } else { 0.012 };
                p[(a + 1) % 3] = (u + i * wide) as f32 + more(i);
                p[(a + 2) % 3] = (w + j * high) as f32 + more(j);
                (Vec3::from(p) + lo).to_array()
            };
            let mut normal = [0; 4];
            normal[a] = if up { 127 } else { -127 };
            let order = if up {
                [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)]
            } else {
                [(0, 0), (1, 1), (1, 0), (0, 0), (0, 1), (1, 1)]
            };
            out.extend(order.map(|(i, j)| Vertex {
                position: corner(i, j),
                normal,
                color,
            }));
        }
    }
}
