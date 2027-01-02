//! Draws only the bricks of cells that rays find, at the detail the screen can show, in land that
//! is made where they look. See `README.md`.

pub mod land;
pub mod mesh;
pub mod scene;
pub mod source;
#[cfg(test)]
mod tests;
pub mod world;

use glam::{DVec3, IVec3, Vec2, Vec3};
use mesh::{ALONG, Dirty, Mesh, Quad};
use source::Source;
use std::collections::{HashSet, VecDeque};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
use world::{AIR, HEIGHT, Hit, Key, Map, Place, TOP, Tile, World};

/// Numbers of bricks have 14 bits.
const MOST: usize = 16383;
/// Rays at a brick before it goes.
const PROBES: usize = 6;
/// Bricks whose cells are side by side in a row of the texture.
const ROW: usize = 8;
/// Places in a row of the other texture.
const PLACES: usize = 128;
/// Nothing closer to the eye than this is drawn, as in `draw.js`.
const NEAR: f32 = 0.06;
/// Towards the sun.
const SUN: Vec3 = Vec3::new(-0.75, 1., 0.5);
/// Sides that it can shine on.
const LIT: [u8; 3] = [0, 3, 5];

struct Live {
    place: Place,
    tile: u32,
    /// When a ray last met it.
    seen: u32,
    /// Which sides it has faces for, and beyond which cells have another size.
    sides: u8,
    other: u8,
    /// Changes when the number goes to another brick.
    turn: u32,
    used: bool,
}

/// Where the eye is, ahead, and half of the picture to the right and up.
#[derive(Clone, Copy, PartialEq)]
struct Camera {
    eye: DVec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
}

impl Camera {
    fn new(c: &[f64]) -> Self {
        let [forward, right, up] = [3, 6, 9].map(|i| DVec3::from_slice(&c[i..]).as_vec3());
        Self { eye: DVec3::from_slice(c), forward, right, up }
    }

    /// How much of a ray is before the nearest that is drawn.
    fn near(&self, ray: Vec3) -> f32 {
        NEAR * self.forward.length() / ray.dot(self.forward).max(1e-9)
    }

    fn ray(&self, at: Vec2) -> Vec3 {
        self.forward + self.right * at.x + self.up * at.y
    }

    /// Where it will be if it goes on like this.
    fn ahead(&self, before: &Self, steps: f32) -> Self {
        let on = |a: Vec3, b: Vec3| a + (a - b) * steps;
        Self {
            eye: self.eye + (self.eye - before.eye) * steps as f64,
            forward: on(self.forward, before.forward),
            right: on(self.right, before.right),
            up: on(self.up, before.up),
        }
    }

    fn sees(&self, place: Place) -> bool {
        let (low, high) = place.from(self.eye);
        let (middle, half) = ((low + high) * 0.5, (high - low) * 0.5);
        let forward = self.forward / self.forward.length_squared();
        [self.right, self.up].into_iter().all(|side| {
            let side = side / side.length_squared();
            [forward + side, forward - side].into_iter().all(|n| middle.dot(n) + half.dot(n.abs()) >= 0.)
        })
    }
}

#[derive(Clone, Copy)]
struct Options {
    /// How large a cell may look, in pixels.
    pixels: f32,
    /// The share of rays that goes to the middle of the picture.
    focus: f32,
    /// The share that goes to the edges of holes.
    holes: f32,
    /// Frames without a ray before a brick is looked at again.
    life: u32,
    /// How many bricks to keep, seen or not.
    keep: usize,
    /// Send more rays around each find.
    spread: bool,
    /// Look where the camera is going.
    ahead: bool,
    /// Bytes of land to keep.
    memory: usize,
}

#[derive(Clone, Copy, Default)]
struct Counts {
    rays: u32,
    found: u32,
    dropped: u32,
    sun: u32,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct View {
    world: World,
    mesh: Mesh,
    /// Where tiles were last arranged from, and how far the finest cells go.
    from: DVec3,
    reach: f32,
    arrange: bool,
    options: Options,
    live: Vec<Live>,
    free: Vec<u32>,
    /// Material and light of each cell of the live bricks, and where those are.
    cells: Vec<[u8; 2]>,
    places: Vec<[i32; 4]>,
    dirty_cells: Dirty,
    dirty_places: Dirty,
    /// Oldest first: brick, its turn, and when it was seen as it was put here.
    queue: VecDeque<(u32, u32, u32)>,
    /// Places in the picture to look at next, and if that is the picture ahead.
    around: VecDeque<(Vec2, bool)>,
    /// Where the known surface ends: bricks that are not drawn, but are beside some that are.
    /// The surface of anything solid is closed, so each hole has them at its edge.
    edges: VecDeque<Place>,
    at_edge: HashSet<Place, std::hash::BuildHasherDefault<world::Quick>>,
    /// Bricks to work out the sunlight of.
    shade: VecDeque<(u32, u32)>,
    /// Tiles that rays asked for since these were last taken, and how many did.
    wants: Map<Key, u32>,
    before: Option<Camera>,
    frame: u32,
    sequence: u32,
    random: u32,
    samples: Vec<f32>,
    count: u32,
    counts: Counts,
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common(b, a % b) }
}

/// Every pixel once in 64 rounds over the blocks of 8 x 8, and each round all over the picture.
fn pixel(n: u32, width: u32, height: u32) -> Vec2 {
    let (w, h) = (width.div_ceil(8), height.div_ceil(8));
    let blocks = w * h;
    let mut step = (blocks as f32 * 0.618) as u32 | 1;
    while common(step, blocks) != 1 {
        step += 2;
    }
    let round = n / blocks % 64;
    let block = ((n % blocks) as u64 * step as u64 % blocks as u64) as u32;
    // Bits of the round, the lowest to the highest bit of each axis: an ordered dither.
    let mut at = [0, 0];
    for i in 0..3 {
        let (a, b) = (round >> (2 * i) & 1, round >> (2 * i + 1) & 1);
        at[0] |= (a ^ b) << (2 - i);
        at[1] |= b << (2 - i);
    }
    let p = Vec2::new((block % w * 8 + at[0]) as f32, (block / w * 8 + at[1]) as f32) + 0.5;
    let p = p / Vec2::new(width as f32, height as f32) * 2. - 1.;
    Vec2::new(p.x, -p.y)
}

impl View {
    pub fn new(source: Source, radius: i32) -> Self {
        let nowhere = Place { level: 0, at: IVec3::ZERO };
        Self {
            world: World::new(source, radius),
            mesh: Mesh::default(),
            from: DVec3::ZERO,
            reach: 0.,
            arrange: true,
            options: Options {
                pixels: 2., focus: 0., holes: 0.3, life: 60, keep: 8000, spread: true, ahead: true, memory: 256 << 20,
            },
            live: vec![Live { place: nowhere, tile: 0, seen: 0, sides: 0, other: 0, turn: 0, used: false }],
            free: vec![],
            cells: vec![],
            places: vec![[0; 4]; MOST + 1],
            dirty_cells: Dirty::default(),
            dirty_places: Dirty::default(),
            queue: VecDeque::new(),
            around: VecDeque::new(),
            edges: VecDeque::new(),
            at_edge: HashSet::default(),
            shade: VecDeque::new(),
            wants: Map::default(),
            before: None,
            frame: 0,
            sequence: 0,
            random: 0x2545_f491,
            samples: vec![],
            count: 0,
            counts: Counts::default(),
        }
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn quad_list(&self) -> &[Quad] {
        &self.mesh.quads
    }

    #[cfg(test)]
    fn number(&self, place: Place) -> u32 {
        self.world.number(place.tile()).map_or(0, |t| self.world.tile(t).live[place.index()].into())
    }

    pub fn is_live(&self, hit: &Hit) -> bool {
        self.world.tile(hit.tile).live[hit.place.index()] != 0
    }

    fn chance(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as f32 / 4294967296.
    }

    /// Sides that can face the eye, and those with cells of another size beyond.
    fn around(&self, place: Place) -> (u8, u8) {
        let (low, high) = place.from(self.from);
        let (mut sides, mut other) = (0, 0);
        for a in 0..3 {
            sides |= ((high[a] > -6.) as u8) << (2 * a);
            sides |= ((low[a] < 6.) as u8) << (2 * a + 1);
        }
        // Only at the edge of a tile's quarter can another one begin.
        for side in [0, 1, 4, 5] {
            let at = place.at[side / 2] & 3;
            if at == 3 * (side as i32 & 1) || place.level == TOP {
                other |= (self.world.beside(place, side as u8).is_none() as u8) << side;
            }
        }
        (sides, other)
    }

    fn faces(&self, place: Place, tile: u32, sides: u8) -> Vec<Quad> {
        let mut out = Vec::new();
        let solid = self.world.tile(tile).solid(place.index());
        mesh::faces(solid, sides, |side| self.world.beside(place, side), &mut out);
        out
    }

    /// Keep a brick from now on. False if it has nothing to show from here.
    fn add(&mut self, tile: u32, place: Place, seen: u32) -> bool {
        if self.world.tile(tile).live[place.index()] != 0 {
            return true;
        }
        let (sides, other) = self.around(place);
        let faces = self.faces(place, tile, sides);
        if faces.is_empty() || (self.free.is_empty() && self.live.len() > MOST) {
            return false;
        }
        let id = self.free.pop().unwrap_or_else(|| {
            self.live.push(Live { place, tile, seen, sides, other, turn: 0, used: false });
            self.live.len() as u32 - 1
        });
        let turn = self.live[id as usize].turn + 1;
        self.live[id as usize] = Live { place, tile, seen, sides, other, turn, used: true };
        self.queue.push_back((id, turn, seen));
        let now = self.frame;
        let t = self.world.tile_mut(tile);
        t.live[place.index()] = id as u16;
        t.used = now;
        self.mesh.add(id, &faces);
        let p = place.at * 8;
        self.places[id as usize] = [p.x, p.y, p.z, place.level as i32];
        self.dirty_places.mark(id as usize / PLACES);
        self.paint(id);
        self.count += 1;
        if self.options.holes > 0. {
            self.look_beside(place, true);
        }
        true
    }

    /// The bricks that the surface may go on in. New ones are looked at first.
    fn look_beside(&mut self, place: Place, first: bool) {
        let (size, middle) = (place.size(), place.corner() + place.size() / 2);
        for side in 0..6 {
            let axis = side / 2;
            let (u, v) = ALONG[axis];
            let mut last = None;
            for i in 0..4 {
                let mut p = middle;
                p[axis] += if side & 1 == 1 { size / 2 } else { -size / 2 - 1 };
                p[u] += if i & 1 == 1 { size / 4 } else { -size / 4 };
                p[v] += if i >> 1 == 1 { size / 4 } else { -size / 4 };
                let Some((tile, next)) = self.world.brick_at(p) else { continue };
                if last == Some(next) {
                    continue;
                }
                last = Some(next);
                if self.world.tile(tile).live[next.index()] == 0 && self.at_edge.insert(next) {
                    if first { self.edges.push_front(next) } else { self.edges.push_back(next) }
                }
            }
        }
    }

    /// A point on a brick's surface that faces the eye, in finest cells from the eye.
    fn facing(&mut self, tile: u32, place: Place, eye: DVec3) -> Option<Vec3> {
        let (low, high) = place.from(eye);
        let size = (1 << place.level) as f32;
        let start = (self.chance() * 3.) as usize;
        for i in 0..3 {
            let axis = (start + i) % 3;
            let side = if low[axis] + high[axis] > 0. { 2 * axis } else { 2 * axis + 1 } as u8;
            let solid = self.world.tile(tile).solid(place.index());
            let front = mesh::front(solid, self.world.beside(place, side).unwrap_or(&[0; 8]), side);
            let first = (self.random >> 9) as usize;
            for z in (0..8).map(|z| (z + first) % 8) {
                let open = solid[z] & !front[z];
                if open == 0 {
                    continue;
                }
                // Any of them, from any bit on.
                let turn = self.random >> 17 & 63;
                let bit = (open.rotate_right(turn).trailing_zeros() + turn) as usize % 64;
                let mut p = Vec3::new((bit & 7) as f32, (bit >> 3) as f32, z as f32);
                for a in 0..3 {
                    p[a] += if a != axis { self.chance() } else { (side & 1) as f32 };
                }
                return Some(low + p * size);
            }
        }
        None
    }

    /// Rays at the bricks beside what is known.
    fn fill_holes(&mut self, camera: &Camera, most: u32) {
        let end = self.counts.rays + most;
        for _ in 0..self.edges.len().min(most as usize * 4) {
            if self.counts.rays >= end {
                break;
            }
            let place = self.edges.pop_front().unwrap();
            let middle = place.corner() + place.size() / 2;
            let tile = match self.world.brick_at(middle) {
                Some((tile, now)) if now == place && self.world.tile(tile).live[place.index()] == 0 => tile,
                _ => {
                    self.at_edge.remove(&place);
                    continue;
                }
            };
            if camera.sees(place) {
                // No longer beside anything that is drawn?
                let beside = (0..6).any(|side| {
                    let mut p = middle;
                    p[side / 2] += if side & 1 == 1 { place.size() } else { -place.size() };
                    self.world.brick_at(p).is_some_and(|(t, n)| self.world.tile(t).live[n.index()] != 0 || n.level != place.level)
                });
                let point = if beside { self.facing(tile, place, camera.eye) } else { None };
                let Some(ray) = point else {
                    self.at_edge.remove(&place);
                    continue;
                };
                if self.shoot_at(camera, ray, place) {
                    self.at_edge.remove(&place);
                    continue;
                }
            }
            self.edges.push_back(place);
        }
    }

    /// Material and light of a brick's cells.
    fn paint(&mut self, id: u32) {
        let at = id as usize * 512;
        if self.cells.len() < at + 512 {
            self.cells.resize((at + 512).next_multiple_of(512 * ROW), [0; 2]);
        }
        let Live { place, tile, turn, .. } = self.live[id as usize];
        let (level, corner) = (place.level as i32, place.at * 8);
        let t = self.world.tile(tile);
        let solid = t.solid(place.index());
        let open: [[u64; 8]; 6] = std::array::from_fn(|side| {
            let front = mesh::front(solid, self.world.beside(place, side as u8).unwrap_or(&[0; 8]), side as u8);
            std::array::from_fn(|z| solid[z] & !front[z])
        });
        for z in 0..8 {
            let mut bits = open.iter().fold(0, |all, o| all | o[z]);
            while bits != 0 {
                let i = bits.trailing_zeros() as usize + 64 * z;
                bits &= bits - 1;
                let c = ((corner + IVec3::new(i as i32 & 7, i as i32 >> 3 & 7, z as i32)) << level) + ((1 << level) >> 1);
                // How much of the sky is above it and around.
                let far = 3.max(1 << level);
                let sky: f32 = [(0, 0), (far, 1), (-1, far), (-far, -1), (1, -far)].iter()
                    .map(|(x, z)| 1. - ((self.world.high(c.x + x, c.z + z) - c.y - far) as f32 / 14.).clamp(0., 1.))
                    .sum();
                let sky = (sky * 6.2) as u8;
                // Until the sun's rays have been sent, what sees the sky is lit.
                self.cells[at + i] = [self.world.material(t, place, i), sky << 3 | if sky > 22 { 7 } else { 0 }];
            }
        }
        self.dirty_cells.mark(id as usize / ROW);
        self.shade.push_back((id, turn));
    }

    /// Rays to the sun from each face that could be lit. They only need sending once.
    fn shine(&mut self, most: u32) {
        while self.counts.sun < most && let Some((id, turn)) = self.shade.pop_front() {
            let Live { place, tile, turn: now, used, .. } = self.live[id as usize];
            if !used || turn != now {
                continue;
            }
            let size = (1 << place.level) as f64;
            for (bit, side) in LIT.into_iter().enumerate() {
                let t = self.world.tile(tile);
                let solid = t.solid(place.index());
                let front = mesh::front(solid, self.world.beside(place, side).unwrap_or(&[0; 8]), side);
                for z in 0..8 {
                    let mut open = solid[z] & !front[z];
                    while open != 0 {
                        let i = open.trailing_zeros() as usize;
                        open &= open - 1;
                        let mut p = DVec3::new((i & 7) as f64, (i >> 3) as f64, z as f64) + 0.5;
                        p[side as usize / 2] += if side & 1 == 1 { 0.51 } else { -0.51 };
                        let from = (place.at.as_dvec3() * 8. + p) * size;
                        let dark = self.world.cast(from, SUN, 0., 220., |_| ()).is_some();
                        self.counts.sun += 1;
                        let light = &mut self.cells[id as usize * 512 + i + 64 * z][1];
                        *light = *light & !(1 << bit) | (!dark as u8) << bit;
                    }
                }
            }
            self.dirty_cells.mark(id as usize / ROW);
        }
    }

    fn remove(&mut self, id: u32) {
        let Live { place, tile, .. } = self.live[id as usize];
        self.world.tile_mut(tile).live[place.index()] = 0;
        self.live[id as usize].used = false;
        self.mesh.remove(id);
        self.free.push(id);
        self.count -= 1;
    }

    fn remesh(&mut self, id: u32) {
        let Live { place, tile, .. } = self.live[id as usize];
        let (sides, other) = self.around(place);
        let faces = self.faces(place, tile, sides);
        if faces.is_empty() {
            return self.remove(id);
        }
        self.mesh.remove(id);
        self.mesh.add(id, &faces);
        let live = &mut self.live[id as usize];
        (live.sides, live.other) = (sides, other);
    }

    /// All bricks to draw in a part of the world, whether seen or not.
    fn add_within(&mut self, low: IVec3, high: IVec3, seen: u32) {
        for z in low.z >> 6..=(high.z - 1) >> 6 {
            for x in low.x >> 6..=(high.x - 1) >> 6 {
                let Some(tile) = self.world.tile_at(x << 6, z << 6) else { continue };
                let level = self.world.tile(tile).key.0;
                let by = 3 + level as i32;
                let corner = IVec3::new(x << 6, 0, z << 6);
                let (a, b) = (low.max(corner) >> by, (high.min(corner + IVec3::new(64, HEIGHT, 64)) - 1) >> by);
                for z in a.z..=b.z {
                    for y in a.y..=b.y {
                        for x in a.x..=b.x {
                            let place = Place { level, at: IVec3::new(x, y, z) };
                            if self.world.tile(tile).brick(place.index()) {
                                self.add(tile, place, seen);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Other tiles are drawn now: what was there stays there, with their cells.
    fn refit(&mut self) {
        for id in 1..self.live.len() as u32 {
            let Live { place, tile, seen, sides, other, used, .. } = self.live[id as usize];
            if !used {
                continue;
            }
            let corner = place.corner();
            if self.world.tile_at(corner.x, corner.z) != Some(tile) {
                self.remove(id);
                self.add_within(corner, corner + place.size(), seen);
            } else {
                let (s, o) = self.around(place);
                if o != other || s & !sides != 0 {
                    self.remesh(id);
                }
            }
        }
    }

    /// Whether it is a find.
    fn meet(&mut self, hit: &Hit) -> bool {
        let now = self.frame;
        let tile = self.world.tile_mut(hit.tile);
        tile.used = now;
        match tile.live[hit.place.index()] {
            0 => {
                let new = self.add(hit.tile, hit.place, now);
                self.counts.found += new as u32;
                new
            }
            id => {
                self.live[id as usize].seen = now;
                false
            }
        }
    }

    fn cast(&mut self, camera: &Camera, ray: Vec3) -> Option<Hit> {
        self.counts.rays += 1;
        let far = self.world.radius() as f32 / ray.length();
        let wants = &mut self.wants;
        self.world.cast(camera.eye, ray, camera.near(ray), far, |key| *wants.entry(key).or_default() += 1)
    }

    /// True if the ray met that brick.
    fn shoot_at(&mut self, camera: &Camera, ray: Vec3, place: Place) -> bool {
        let hit = self.cast(camera, ray);
        let new = hit.is_some_and(|hit| self.meet(&hit));
        let far = ray.dot(camera.forward) / camera.forward.length_squared();
        let at = |side: Vec3| ray.dot(side) / side.length_squared() / far;
        self.samples.extend([at(camera.right), at(camera.up), if new { 3. } else { 2. }]);
        hit.is_some_and(|hit| hit.place == place)
    }

    fn shoot(&mut self, camera: &Camera, at: Vec2, ahead: bool, size: Vec2) {
        let hit = self.cast(camera, camera.ray(at));
        let new = hit.is_some_and(|hit| self.meet(&hit));
        self.samples.extend([at.x, at.y, new as u8 as f32]);
        if let (true, true, Some(hit)) = (new, self.options.spread, hit) {
            // Where the next bricks of the same size would be.
            let (low, high) = hit.place.from(camera.eye);
            let away = ((low + high) * 0.5).dot(camera.forward.normalize()).max(1.);
            let step = hit.place.size() as f32 * camera.forward.length() / away * 0.7;
            let step = Vec2::new(step / camera.right.length(), step / camera.up.length());
            let step = step.clamp(size * 2., Vec2::splat(0.3));
            for (x, y) in [(1., 0.3), (-0.3, 1.), (-1., -0.3), (0.3, -1.)] {
                let to = at + step * Vec2::new(x, y);
                if to.abs().max_element() < 1. {
                    self.around.push_back((to, ahead));
                }
            }
        }
    }

    /// Rays at the brick itself, as a small thing far away is easily missed by others.
    fn probe(&mut self, id: u32, camera: &Camera) -> bool {
        let place = self.live[id as usize].place;
        for _ in 0..PROBES {
            let n = (self.chance() * 65536.) as usize;
            let Some(q) = self.mesh.any(id, n) else { return false };
            let axis = mesh::side(q) / 2;
            let (u, v) = ALONG[axis];
            let (p, w, h) = mesh::extent(q);
            let mut p = p.as_vec3();
            p[axis] += (mesh::side(q) & 1) as f32;
            p[u] += w as f32 * self.chance();
            p[v] += h as f32 * self.chance();
            let ray = place.from(camera.eye).0 + p * (1 << place.level) as f32;
            if let Some(hit) = self.cast(camera, ray) {
                self.meet(&hit);
                if hit.place == place {
                    return true;
                }
            }
        }
        false
    }

    /// The oldest first. In the picture, a brick goes when it is hidden. Elsewhere it stays as
    /// long as there is room, for when the eye turns back.
    fn expire(&mut self, camera: &Camera, life: u32, rays: u32) {
        for _ in 0..self.queue.len() {
            let Some(&(id, turn, seen)) = self.queue.front() else { break };
            let full = self.count as usize > self.options.keep;
            if (!full && self.frame.wrapping_sub(seen) < life) || self.counts.rays > rays {
                break;
            }
            self.queue.pop_front();
            let Live { place, seen, turn: now, used, .. } = self.live[id as usize];
            if !used || now != turn {
                continue;
            }
            if self.frame.wrapping_sub(seen) < if full { 2 } else { life } {
                self.queue.push_back((id, turn, seen));
            } else if if camera.sees(place) { self.probe(id, camera) } else { !full } {
                self.queue.push_back((id, turn, self.frame));
            } else {
                self.remove(id);
                if self.options.holes > 0. && self.at_edge.insert(place) {
                    self.edges.push_back(place);
                }
                self.counts.dropped += 1;
            }
        }
    }

    /// The shares of pixels, of every `step` in both directions, where something is missing, and
    /// where the land is not as fine as it should be.
    pub fn check(&self, camera: &[f64], width: u32, height: u32, step: u32) -> [f32; 2] {
        let camera = Camera::new(camera);
        let (mut all, mut missing, mut coarse) = (0, 0, 0);
        for y in (0..height).step_by(step as usize) {
            for x in (0..width).step_by(step as usize) {
                let p = (Vec2::new(x as f32, y as f32) + 0.5) / Vec2::new(width as f32, height as f32);
                let ray = camera.ray(p * 2. - 1.);
                let (mut unknown, far) = (false, self.world.radius() as f32 / ray.length());
                let hit = self.world.cast(camera.eye, ray, camera.near(ray), far, |_| unknown = true);
                all += 1;
                missing += hit.map_or(unknown, |hit| !self.is_live(&hit)) as u32;
                coarse += unknown as u32;
            }
        }
        [missing, coarse].map(|n| n as f32 / all as f32)
    }

    /// Change cells, and everything drawn of them, at once.
    fn change(&mut self, middle: IVec3, radius: i32, material: u8) {
        let n = 2 * radius + 1;
        for i in 0..n.pow(3) {
            let by = IVec3::new(i % n, i / n % n, i / n / n) - radius;
            if by.length_squared() <= radius * radius + 1 {
                self.world.set(middle + by, material);
            }
        }
        let (low, high) = (middle - radius - 1, middle + radius + 2);
        for id in 1..self.live.len() as u32 {
            let Live { place, used, .. } = self.live[id as usize];
            if !used {
                continue;
            }
            // One cell of its level further, as faces depend on what is beside them.
            let (a, cell) = (place.corner(), 1 << place.level);
            let b = a + place.size();
            if a.cmplt(high + cell).all() && b.cmpgt(low - cell).all() {
                self.remesh(id);
            }
            // Light and shadow reach further.
            if self.live[id as usize].used && a.cmplt(high + 48).all() && b.cmpgt(low - 48).all() {
                self.paint(id);
            }
        }
        self.add_within(low.max(IVec3::ZERO), high.min(IVec3::new(i32::MAX, HEIGHT, i32::MAX)), self.frame);
    }

    /// Tiles to make now, the most wanted first.
    pub fn take_wanted(&mut self, most: usize) -> Vec<Key> {
        let mut out = self.world.ground();
        out.truncate(most);
        let mut fine: Vec<(u32, Key)> = self.wants.drain()
            .filter(|(key, _)| key.0 < TOP && self.world.number(*key).is_none())
            .map(|(key, n)| (n, key))
            .collect();
        fine.sort_unstable_by(|a, b| b.cmp(a));
        // Some of both, or nothing near would be fine until all that is far is there.
        let half = out.len().min(most.div_ceil(2)).max(most.saturating_sub(fine.len()).min(out.len()));
        out.truncate(half);
        out.extend(fine.into_iter().map(|(_, key)| key).take(most - half));
        out
    }

    pub fn give(&mut self, tile: Tile) {
        self.arrange |= self.world.add(tile);
    }

    /// Make all that is wanted here and now.
    pub fn make_wanted(&mut self, most: usize) -> usize {
        let wanted = self.take_wanted(most);
        for key in &wanted {
            let tile = self.world.source.tile(*key);
            self.give(tile);
        }
        wanted.len()
    }
}

/// A tile of endless land, for [`View::deliver`]. Workers can make them at the same time.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub fn make_tile(seed: u32, level: u8, x: i32, z: i32) -> Vec<u8> {
    land::Land { seed }.tile((level, x, z)).bytes()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl View {
    /// The land of `viewtree`, 256 wide.
    pub fn gorge() -> View {
        View::new(Source::Block(scene::gorge()), 512)
    }

    /// Land that never ends, seen as far as `radius`.
    pub fn endless(seed: u32, radius: i32) -> View {
        View::new(Source::Land(land::Land { seed }), radius)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn configure(&mut self, pixels: f32, focus: f32, holes: f32, life: u32, keep: u32, spread: bool, ahead: bool, megabytes: u32) {
        if holes > 0. && self.options.holes == 0. {
            for id in 1..self.live.len() {
                if self.live[id].used {
                    self.look_beside(self.live[id].place, false);
                }
            }
        }
        let (keep, memory) = ((keep as usize).min(MOST), (megabytes as usize) << 20);
        self.options = Options { pixels: pixels.max(0.25), focus, holes, life, keep, spread, ahead, memory };
    }

    /// Forget what was seen, but not the land.
    pub fn clear(&mut self) {
        for id in 1..self.live.len() as u32 {
            if self.live[id as usize].used {
                self.remove(id);
            }
        }
        self.queue.clear();
        self.around.clear();
        self.edges.clear();
        self.at_edge.clear();
        self.shade.clear();
        self.before = None;
        self.sequence = 0;
    }

    /// Send about `rays` rays into a picture of `width` x `height`. The camera is its place, and
    /// then ahead, right and up, where the last two reach the picture's edges.
    pub fn trace(&mut self, camera: &[f64], width: u32, height: u32, rays: u32) {
        let camera = Camera::new(camera);
        let options = self.options;
        self.frame = self.frame.wrapping_add(1);
        self.counts = Counts::default();
        self.samples.clear();
        let reach = height as f32 * 0.5 * camera.forward.length() / camera.up.length() / options.pixels;
        self.arrange |= self.world.shrink(options.memory, self.frame);
        if self.arrange || reach != self.reach || camera.eye.distance_squared(self.from) > 16. {
            (self.from, self.reach, self.arrange) = (camera.eye, reach, false);
            self.world.arrange(camera.eye, reach);
            self.refit();
        }
        let size = Vec2::new(2. / width as f32, 2. / height as f32);
        let moving = self.before.filter(|b| options.ahead && *b != camera);
        let ahead = moving.map(|b| camera.ahead(&b, 4.)).filter(|c| {
            c.eye.distance(camera.eye) < 64. && c.forward.dot(camera.forward) > 0. && self.free_at(c.eye.x, c.eye.y, c.eye.z)
        });
        self.before = Some(camera);
        // What is hidden goes first, as its rays also count.
        let blocks = width.div_ceil(8) * height.div_ceil(8);
        let round = 64 * blocks / (rays / 2).max(1);
        self.expire(&camera, options.life.max(round), rays / 4);
        if options.holes > 0. {
            self.fill_holes(&camera, (rays as f32 * options.holes) as u32);
        }
        while self.counts.rays < rays {
            let n = self.counts.rays;
            // At least half go everywhere, so nothing waits for what is next to the last find.
            if n & 1 == 0 && let Some((at, later)) = self.around.pop_front() {
                let from = if later { ahead.unwrap_or(camera) } else { camera };
                self.shoot(&from, at, later, size);
                continue;
            }
            if options.focus > 0. && self.chance() < options.focus * 0.75 {
                let far = self.chance() * 0.4;
                let (y, x) = (self.chance() * std::f32::consts::TAU).sin_cos();
                let at = Vec2::new(x * camera.up.length() / camera.right.length(), y) * far;
                self.shoot(&camera, at, false, size);
                continue;
            }
            self.sequence = self.sequence.wrapping_add(1);
            let at = pixel(self.sequence, width, height);
            if at.abs().max_element() > 1. {
                self.counts.rays += 1;
                continue;
            }
            match ahead {
                Some(ahead) if n % 4 == 1 => self.shoot(&ahead, at, true, size),
                _ => self.shoot(&camera, at, false, size),
            }
        }
        if self.around.len() > 65536 {
            self.around.clear();
        }
        self.shine(rays / 2);
    }

    /// Dig a hole where the camera looks, or build there.
    pub fn edit(&mut self, camera: &[f64], radius: i32, material: u8) -> bool {
        let camera = Camera::new(camera);
        let far = 200. / camera.forward.length();
        let Some(hit) = self.world.cast(camera.eye, camera.forward, 0., far, |_| ()) else { return false };
        // The middle of the cell, which may be a coarse one.
        let mut cell = (hit.cell << hit.place.level as i32) + ((1 << hit.place.level) >> 1);
        if material != AIR {
            cell[hit.side as usize / 2] += (radius + 1) * if hit.side & 1 == 1 { 1 } else { -1 };
            if (cell.as_dvec3() + 0.5).distance(camera.eye) < radius as f64 + 3. {
                return false;
            }
        }
        self.change(cell, radius, material);
        true
    }

    /// Tiles to make, as level, x and z of each, the most wanted first.
    pub fn wanted(&mut self, most: usize) -> Vec<i32> {
        self.take_wanted(most).into_iter().flat_map(|(l, x, z)| [l as i32, x, z]).collect()
    }

    /// Make some of them here instead.
    pub fn make_here(&mut self, most: usize) -> usize {
        self.make_wanted(most)
    }

    /// Of a tile from [`make_tile`].
    pub fn deliver(&mut self, bytes: &[u8]) -> bool {
        Tile::from_bytes(bytes).map(|tile| self.give(tile)).is_some()
    }

    pub fn free_at(&self, x: f64, y: f64, z: f64) -> bool {
        y > 0.1 && !self.world.is_solid(DVec3::new(x, y, z).floor().as_ivec3())
    }

    /// Height of the ground or water, also where there is no tile yet.
    pub fn high(&self, x: f64, z: f64) -> i32 {
        self.world.source.high(x.floor() as i32, z.floor() as i32)
    }

    /// How much of the picture is missing, and how much is coarser than it should be, from every
    /// 16th pixel in both directions.
    pub fn missing(&self, camera: &[f64], width: u32, height: u32) -> Vec<f32> {
        self.check(camera, width, height, 16).to_vec()
    }

    pub fn bricks(&self) -> u32 {
        self.count
    }
    pub fn found(&self) -> u32 {
        self.counts.found
    }
    pub fn edge(&self) -> usize {
        self.edges.len()
    }
    pub fn tiles(&self) -> usize {
        self.world.count()
    }
    pub fn land_bytes(&self) -> usize {
        self.world.bytes
    }
    /// Three numbers for each ray: where it was, and 1 if it found a brick. Those at holes have 2 more.
    pub fn samples(&self) -> Vec<f32> {
        self.samples.clone()
    }

    pub fn quads(&self) -> usize {
        self.mesh.quads.len()
    }
    pub fn quads_at(&self) -> *const u32 {
        self.mesh.quads.as_ptr()
    }
    /// What to send again, as first and count of pages of 256 rectangles of 4 bytes.
    pub fn quads_changed(&mut self) -> Vec<u32> {
        self.mesh.dirty.take()
    }
    pub fn cells_at(&self) -> *const u8 {
        self.cells.as_ptr().cast()
    }
    /// The same in rows of eight bricks of 512 cells of 2 bytes.
    pub fn cells_changed(&mut self) -> Vec<u32> {
        self.dirty_cells.take()
    }
    pub fn places_at(&self) -> *const i32 {
        self.places.as_ptr().cast()
    }
    /// The same in rows of 128 bricks of four numbers of 4 bytes.
    pub fn places_changed(&mut self) -> Vec<u32> {
        self.dirty_places.take()
    }
}
