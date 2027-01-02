//! Draws only the bricks of cells that rays find, at the detail the screen can show.
//! See `README.md`.

pub mod mesh;
pub mod scene;
#[cfg(test)]
mod tests;
pub mod world;

use glam::{IVec3, Vec2, Vec3};
use mesh::{ALONG, Dirty, Mesh, Quad};
use std::collections::VecDeque;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
use world::{AIR, Detail, Place, World};

/// Numbers of bricks have 15 bits.
const MOST: usize = 32767;
/// Rays at a brick before it goes.
const PROBES: usize = 6;
/// Bricks whose cells are side by side in a row of the texture.
const ROW: usize = 8;
/// Entries in a row of the other texture, which says which brick is where.
const WIDE: usize = 1024;

struct Live {
    place: Place,
    /// When a ray last met it.
    seen: u32,
    /// Which sides it has faces for, and beyond which there are finer cells.
    sides: u8,
    finer: u8,
    /// Changes when the number goes to another brick.
    turn: u32,
    used: bool,
}

/// Where the eye is, ahead, and half of the picture to the right and up.
#[derive(Clone, Copy, PartialEq)]
struct Camera {
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
}

impl Camera {
    fn new(c: &[f32]) -> Self {
        let [eye, forward, right, up] = [0, 3, 6, 9].map(|i| Vec3::from_slice(&c[i..]));
        Self { eye, forward, right, up }
    }

    fn ray(&self, at: Vec2) -> Vec3 {
        self.forward + self.right * at.x + self.up * at.y
    }

    /// Where it will be if it goes on like this.
    fn ahead(&self, before: &Self, steps: f32) -> Self {
        let on = |a: Vec3, b: Vec3| a + (a - b) * steps;
        Self {
            eye: on(self.eye, before.eye),
            forward: on(self.forward, before.forward),
            right: on(self.right, before.right),
            up: on(self.up, before.up),
        }
    }

    fn sees(&self, place: Place) -> bool {
        let (low, high) = place.bounds();
        let (middle, half) = ((low + high) * 0.5 - self.eye, (high - low) * 0.5);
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
    /// Frames without a ray before a brick is looked at again.
    life: u32,
    /// How many bricks to keep, seen or not.
    keep: usize,
    /// Send more rays around each find.
    spread: bool,
    /// Look where the camera is going.
    ahead: bool,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct View {
    world: World,
    mesh: Mesh,
    detail: Detail,
    options: Options,
    live: Vec<Live>,
    free: Vec<u32>,
    /// The number of the brick at each place, or 0, for all levels after another.
    index: Vec<u16>,
    first: Vec<usize>,
    /// Materials of the live bricks.
    cells: Vec<u8>,
    dirty_index: Dirty,
    dirty_cells: Dirty,
    /// Oldest first: brick, its turn, and when it was seen as it was put here.
    queue: VecDeque<(u32, u32, u32)>,
    /// Places in the picture to look at next, and if that is the picture ahead.
    around: VecDeque<(Vec2, bool)>,
    before: Option<Camera>,
    frame: u32,
    sequence: u32,
    random: u32,
    samples: Vec<f32>,
    count: u32,
    found: u32,
    dropped: u32,
    rays: u32,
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
    pub fn new(world: World) -> Self {
        let mut first = vec![0];
        for l in 0..world.levels() {
            first.push(first[l] + world.level_size(l as u8).element_product() as usize);
        }
        let mut view = Self {
            index: vec![0; first[world.levels()].next_multiple_of(WIDE)],
            first,
            world,
            mesh: Mesh::new(4),
            detail: Detail { eye: Vec3::splat(-1e9), reach: 0. },
            options: Options { pixels: 2., focus: 0., life: 60, keep: 24000, spread: true, ahead: true },
            live: vec![],
            free: vec![],
            cells: vec![],
            dirty_index: Dirty::default(),
            dirty_cells: Dirty::default(),
            queue: VecDeque::new(),
            around: VecDeque::new(),
            before: None,
            frame: 0,
            sequence: 0,
            random: 0x2545_f491,
            samples: vec![],
            count: 0,
            found: 0,
            dropped: 0,
            rays: 0,
        };
        view.clear();
        view
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn detail(&self) -> &Detail {
        &self.detail
    }

    pub fn quad_list(&self) -> &[Quad] {
        &self.mesh.quads
    }

    fn slot(&self, place: Place) -> Option<usize> {
        Some(self.first[place.level as usize] + self.world.index(place)?)
    }

    pub fn is_live(&self, place: Place) -> bool {
        self.slot(place).is_some_and(|i| self.index[i] != 0)
    }

    fn chance(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as f32 / 4294967296.
    }

    /// Sides that can face the eye, and sides with finer cells beyond.
    fn around(&self, place: Place) -> (u8, u8) {
        let (low, high) = place.bounds();
        let (mut sides, mut finer) = (0, 0);
        for a in 0..3 {
            sides |= ((self.detail.eye[a] < high[a] + 2.) as u8) << (2 * a);
            sides |= ((self.detail.eye[a] > low[a] - 2.) as u8) << (2 * a + 1);
            for up in 0..2 {
                let mut next = place;
                next.at[a] += 2 * up - 1;
                if self.detail.split(next) && self.world.exists(next) {
                    finer |= 1 << (2 * a as i32 + up);
                }
            }
        }
        (sides, finer)
    }

    /// Keep a brick from now on. False if it has nothing to show from here.
    fn add(&mut self, place: Place, seen: u32) -> bool {
        let Some(slot) = self.slot(place) else { return false };
        if self.index[slot] != 0 {
            return true;
        }
        let (sides, finer) = self.around(place);
        let mut faces = Vec::new();
        mesh::faces(&self.world, place, sides, finer, &mut faces);
        if faces.is_empty() || (self.free.is_empty() && self.live.len() > MOST) {
            return false;
        }
        let id = self.free.pop().unwrap_or_else(|| {
            self.live.push(Live { place, seen, sides, finer, turn: 0, used: false });
            self.live.len() as u32 - 1
        });
        let live = &mut self.live[id as usize];
        *live = Live { place, seen, sides, finer, turn: live.turn + 1, used: true };
        self.queue.push_back((id, live.turn, seen));
        self.index[slot] = id as u16;
        self.dirty_index.mark(slot / WIDE);
        self.mesh.add(id, &faces);
        self.copy_cells(id);
        self.count += 1;
        true
    }

    fn copy_cells(&mut self, id: u32) {
        let at = id as usize * 512;
        if self.cells.len() < at + 512 {
            self.cells.resize((at + 512).next_multiple_of(512 * ROW), 0);
        }
        self.cells[at..at + 512].copy_from_slice(self.world.cells(self.live[id as usize].place));
        self.dirty_cells.mark(id as usize / ROW);
    }

    fn remove(&mut self, id: u32) {
        let slot = self.slot(self.live[id as usize].place).unwrap();
        self.index[slot] = 0;
        self.dirty_index.mark(slot / WIDE);
        self.live[id as usize].used = false;
        self.mesh.remove(id);
        self.free.push(id);
        self.count -= 1;
    }

    fn remesh(&mut self, id: u32) {
        let place = self.live[id as usize].place;
        let (sides, finer) = self.around(place);
        let mut faces = Vec::new();
        mesh::faces(&self.world, place, sides, finer, &mut faces);
        if faces.is_empty() {
            return self.remove(id);
        }
        self.mesh.remove(id);
        self.mesh.add(id, &faces);
        let live = &mut self.live[id as usize];
        (live.sides, live.finer) = (sides, finer);
    }

    fn add_finer(&mut self, place: Place, seen: u32) {
        for child in (0..8).map(|i| place.child(i)) {
            if !self.world.exists(child) {
            } else if self.detail.split(child) {
                self.add_finer(child, seen);
            } else {
                self.add(child, seen);
            }
        }
    }

    /// After the eye has moved: what is there stays there, at the detail that is right now.
    fn refit(&mut self) {
        let top = self.world.levels() as u8 - 1;
        for id in 1..self.live.len() as u32 {
            let Live { place, seen, sides, finer, used, .. } = self.live[id as usize];
            if !used {
                continue;
            }
            if self.detail.split(place) {
                self.remove(id);
                self.add_finer(place, seen);
            } else if place.level < top && !self.detail.split(place.parent()) {
                self.remove(id);
                let mut to = place.parent();
                while to.level < top && !self.detail.split(to.parent()) {
                    to = to.parent();
                }
                self.add(to, seen);
            } else {
                let (s, f) = self.around(place);
                if f != finer || s & !sides != 0 {
                    self.remesh(id);
                }
            }
        }
    }

    fn touch(&mut self, place: Place) -> bool {
        let slot = self.slot(place).unwrap();
        match self.index[slot] {
            0 => self.add(place, self.frame),
            id => {
                self.live[id as usize].seen = self.frame;
                false
            }
        }
    }

    fn shoot(&mut self, camera: &Camera, at: Vec2, ahead: bool, size: Vec2) {
        self.rays += 1;
        let hit = self.world.cast(camera.eye, camera.ray(at), &self.detail);
        let new = hit.is_some_and(|hit| self.touch(hit.place));
        self.samples.extend([at.x, at.y, new as u8 as f32]);
        if let (true, Some(hit)) = (new, hit) {
            self.found += 1;
            if self.options.spread {
                // Where the next bricks of the same size would be.
                let (low, high) = hit.place.bounds();
                let away = ((low + high) * 0.5 - camera.eye).dot(camera.forward.normalize()).max(1.);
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
    }

    /// Rays at the brick itself, as a small thing far away is easily missed by others.
    fn probe(&mut self, id: u32, camera: &Camera) -> bool {
        let place = self.live[id as usize].place;
        for _ in 0..PROBES {
            let n = (self.chance() * 65536.) as usize;
            let Some(q) = self.mesh.any(id, n) else { return false };
            let axis = mesh::side(q) / 2;
            let (u, v) = ALONG[axis];
            let (w, h) = mesh::extent(q);
            let mut p = IVec3::new(q[0].into(), q[1].into(), q[2].into()).as_vec3();
            p[axis] += (mesh::side(q) & 1) as f32;
            p[u] += w as f32 * self.chance();
            p[v] += h as f32 * self.chance();
            let ray = p * (1 << place.level) as f32 - camera.eye;
            self.rays += 1;
            let hit = self.world.cast(camera.eye, ray, &self.detail);
            if let Some(hit) = hit {
                self.touch(hit.place);
                if hit.place == place {
                    return true;
                }
            }
        }
        false
    }

    /// The oldest first. In the picture, a brick goes when it is hidden. Elsewhere it stays as
    /// long as there is room, for when the eye turns back.
    fn expire(&mut self, camera: &Camera, life: u32) {
        for _ in 0..self.queue.len() {
            let Some(&(id, turn, seen)) = self.queue.front() else { break };
            let full = self.count as usize > self.options.keep;
            if !full && self.frame.wrapping_sub(seen) < life {
                break;
            }
            self.queue.pop_front();
            let live = &self.live[id as usize];
            if !live.used || live.turn != turn {
                continue;
            }
            if self.frame.wrapping_sub(live.seen) < if full { 2 } else { life } {
                self.queue.push_back((id, turn, live.seen));
            } else if if camera.sees(live.place) { self.probe(id, camera) } else { !full } {
                self.queue.push_back((id, turn, self.frame));
            } else {
                self.remove(id);
                self.dropped += 1;
            }
        }
    }

    /// The share of pixels, of every `step` in both directions, where something is missing.
    pub fn missing_of(&self, camera: &[f32], width: u32, height: u32, step: u32) -> f32 {
        let camera = Camera::new(camera);
        let (mut all, mut missing) = (0, 0);
        for y in (0..height).step_by(step as usize) {
            for x in (0..width).step_by(step as usize) {
                let p = (Vec2::new(x as f32, y as f32) + 0.5) / Vec2::new(width as f32, height as f32);
                let p = p * 2. - 1.;
                all += 1;
                if let Some(hit) = self.world.cast(camera.eye, camera.ray(p), &self.detail) {
                    missing += !self.is_live(hit.place) as u32;
                }
            }
        }
        missing as f32 / all as f32
    }

    /// All bricks to draw in a part of the world, whether seen or not.
    fn add_within(&mut self, place: Place, low: IVec3, high: IVec3) {
        let corner = place.at * place.size();
        if !self.world.exists(place) || corner.cmpgt(high).any() || (corner + place.size()).cmple(low).any() {
        } else if self.detail.split(place) {
            for i in 0..8 {
                self.add_within(place.child(i), low, high);
            }
        } else {
            self.add(place, self.frame);
        }
    }

    /// Change cells, and everything drawn of them, at once.
    fn change(&mut self, middle: IVec3, radius: i32, material: u8) {
        for i in 0..(2 * radius + 1).pow(3) {
            let n = 2 * radius + 1;
            let by = IVec3::new(i % n, i / n % n, i / n / n) - radius;
            let cell = middle + by;
            let inside = cell.as_uvec3().cmplt(self.world.size.as_uvec3()).all();
            if inside && by.length_squared() <= radius * radius + 1 && self.world.get(0, cell) != material {
                self.world.set(cell, material);
            }
        }
        let (low, high) = (middle - radius - 1, middle + radius + 1);
        for level in 0..self.world.levels() as u8 {
            // One cell of that level further, as faces depend on what is beside them.
            let (a, b): (IVec3, IVec3) = (((low >> level as i32) - 1) >> 3, ((high >> level as i32) + 1) >> 3);
            for z in a.z..=b.z {
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let place = Place { level, at: IVec3::new(x, y, z) };
                        if let Some(id) = self.slot(place).map(|i| self.index[i]).filter(|id| *id != 0) {
                            self.copy_cells(id.into());
                            self.remesh(id.into());
                        }
                    }
                }
            }
        }
        self.add_within(Place { level: self.world.levels() as u8 - 1, at: IVec3::ZERO }, low, high);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl View {
    pub fn gorge(width: i32) -> View {
        View::new(scene::gorge(width))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn configure(&mut self, pixels: f32, focus: f32, life: u32, keep: u32, joins: u16, spread: bool, ahead: bool) {
        if joins != self.mesh.joins {
            self.clear();
            self.mesh.joins = joins;
        }
        let keep = (keep as usize).min(MOST);
        self.options = Options { pixels: pixels.max(0.25), focus, life, keep, spread, ahead };
    }

    pub fn clear(&mut self) {
        for id in 1..self.live.len() as u32 {
            if self.live[id as usize].used {
                self.remove(id);
            }
        }
        if self.live.is_empty() {
            let place = Place { level: 0, at: IVec3::ZERO };
            self.live.push(Live { place, seen: 0, sides: 0, finer: 0, turn: 0, used: false });
        }
        self.queue.clear();
        self.around.clear();
        self.before = None;
        self.sequence = 0;
    }

    /// Send about `rays` rays into a picture of `width` x `height`. The camera is its place, and
    /// then ahead, right and up, where the last two reach the picture's edges.
    pub fn trace(&mut self, camera: &[f32], width: u32, height: u32, rays: u32) {
        let camera = Camera::new(camera);
        let options = self.options;
        self.frame = self.frame.wrapping_add(1);
        (self.rays, self.found, self.dropped) = (0, 0, 0);
        self.samples.clear();
        let reach = height as f32 * 0.5 * camera.forward.length() / camera.up.length() / options.pixels;
        if reach != self.detail.reach || camera.eye.distance_squared(self.detail.eye) > 1. {
            self.detail = Detail { eye: camera.eye, reach };
            self.refit();
        }
        let size = Vec2::new(2. / width as f32, 2. / height as f32);
        let moving = self.before.filter(|b| options.ahead && *b != camera);
        let ahead = moving.map(|b| camera.ahead(&b, 4.)).filter(|c| {
            c.eye.distance(camera.eye) < 16. && c.forward.dot(camera.forward) > 0. && self.free_at(c.eye.x, c.eye.y, c.eye.z)
        });
        self.before = Some(camera);
        // What is hidden goes first, as its rays also count.
        let blocks = width.div_ceil(8) * height.div_ceil(8);
        let round = 64 * blocks / (rays / 2).max(1);
        self.expire(&camera, options.life.max(round));
        while self.rays < rays {
            // At least half go everywhere, so nothing waits for what is next to the last find.
            if self.rays & 1 == 0 && let Some((at, later)) = self.around.pop_front() {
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
                self.rays += 1;
                continue;
            }
            match &ahead {
                Some(ahead) if self.rays % 4 == 1 => self.shoot(&{ *ahead }, at, true, size),
                _ => self.shoot(&camera, at, false, size),
            }
        }
        if self.around.len() > 65536 {
            self.around.clear();
        }
    }

    /// Dig a hole where the camera looks, or build there.
    pub fn edit(&mut self, camera: &[f32], radius: i32, material: u8) -> bool {
        let camera = Camera::new(camera);
        let finest = Detail { eye: camera.eye, reach: f32::INFINITY };
        let Some(hit) = self.world.cast(camera.eye, camera.forward, &finest) else { return false };
        let mut cell = hit.cell;
        if material != AIR {
            cell[hit.side as usize / 2] += (radius + 1) * if hit.side & 1 == 1 { 1 } else { -1 };
            if (cell.as_vec3() + 0.5).distance(camera.eye) < radius as f32 + 3. {
                return false;
            }
        }
        self.change(cell, radius, material);
        true
    }

    pub fn free_at(&self, x: f32, y: f32, z: f32) -> bool {
        let p = Vec3::new(x, y, z);
        p.cmpge(Vec3::splat(0.1)).all()
            && p.cmplt(self.world.size.as_vec3() - 0.1).all()
            && self.world.get(0, p.as_ivec3()) == AIR
    }

    /// How much of the picture is missing, from every 16th pixel in both directions.
    pub fn missing(&self, camera: &[f32], width: u32, height: u32) -> f32 {
        self.missing_of(camera, width, height, 16)
    }

    pub fn bricks(&self) -> u32 {
        self.count
    }
    pub fn found(&self) -> u32 {
        self.found
    }
    pub fn dropped(&self) -> u32 {
        self.dropped
    }
    pub fn rays(&self) -> u32 {
        self.rays
    }
    /// Three numbers for each ray: where it was, and whether it found a brick.
    pub fn samples(&self) -> Vec<f32> {
        self.samples.clone()
    }

    pub fn quads(&self) -> usize {
        self.mesh.quads.len()
    }
    pub fn quads_at(&self) -> *const u16 {
        self.mesh.quads.as_ptr().cast()
    }
    /// What to send again, as first and count of pages of 128 rectangles of 8 bytes.
    pub fn quads_changed(&mut self) -> Vec<u32> {
        self.mesh.dirty.take()
    }
    pub fn cells_at(&self) -> *const u8 {
        self.cells.as_ptr()
    }
    /// The same in rows of eight bricks of 512 bytes.
    pub fn cells_changed(&mut self) -> Vec<u32> {
        self.dirty_cells.take()
    }
    pub fn index_at(&self) -> *const u16 {
        self.index.as_ptr()
    }
    pub fn index_rows(&self) -> usize {
        self.index.len() / WIDE
    }
    /// The same in rows of 1024 numbers of two bytes.
    pub fn index_changed(&mut self) -> Vec<u32> {
        self.dirty_index.take()
    }
    /// For each level, how many bricks are beside each other each way, and where it starts.
    pub fn levels(&self) -> Vec<i32> {
        (0..self.world.levels())
            .flat_map(|l| {
                let s = self.world.level_size(l as u8);
                [s.x, s.y, s.z, self.first[l] as i32]
            })
            .collect()
    }
    pub fn sky_at(&self) -> *const u16 {
        self.world.sky.as_ptr()
    }
    pub fn sun_at(&self) -> *const u16 {
        self.world.sun.as_ptr()
    }
    pub fn width(&self) -> i32 {
        self.world.size.x
    }
    pub fn height(&self) -> i32 {
        self.world.size.y
    }
}
