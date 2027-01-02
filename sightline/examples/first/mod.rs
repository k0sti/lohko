//! Progressive ray-guided voxel surfaces.

mod scene;
mod surface;

use glam::{IVec3, Vec2, Vec3};
use self::scene::{Grid, SIZE};
use self::surface::{Face, History, Mesh};

pub struct View {
    world: Grid,
    mesh: Mesh,
    seen: History,
    span: i32,
    frame: u32,
    sequence: u32,
    samples: Vec<f32>,
    dirty: bool,
}

// A low-discrepancy sequence over the image. Keep 1/4 of rays uniform even
// at maximum focus. Scaling both coordinates together preserves directions.
fn sample(i: u32, focus: f32) -> Vec2 {
    let v = Vec2::new(i.wrapping_mul(3_242_176_489) as f32, i.wrapping_mul(2_447_447_817) as f32)
        * (2. / 4294967296.) - Vec2::ONE;
    if i.is_multiple_of(4) { v } else { v * v.abs().max_element().powf(3. * focus) }
}

// Iterate an aligned patch of exposed faces with the hit normal. Patches
// partition the leaves, so an expiry can safely remove every one it owns.
fn visit(world: &Grid, key: Face, span: i32, mut f: impl FnMut(Face, u8)) {
    let normal = key.normal();
    for z in 0..span {
        for y in 0..span {
            for x in 0..span {
                let p = key.p + IVec3::new(x, y, z);
                let m = world.get(p);
                if m != 0 && world.get(p + normal) == 0 {
                    f(Face { p, ..key }, m);
                }
            }
        }
    }
}

impl View {
    fn new(world: Grid) -> Self {
        Self {
            world, mesh: Mesh::default(), seen: History::default(), span: 1,
            frame: 0, sequence: 0, samples: vec![], dirty: true,
        }
    }

    fn key(&self, face: Face) -> Face {
        Face { p: face.p & IVec3::splat(-self.span), ..face }
    }

    fn discover(&mut self, hit: Face) {
        let key = self.key(hit);
        if self.seen.touch(key, self.frame) {
            self.dirty = true;
            visit(&self.world, key, self.span, |f,m| self.mesh.add(f,m));
        }
    }

    fn remove(&mut self, key: Face) {
        self.dirty = true;
        visit(&self.world, key, self.span, |f,_| self.mesh.drop_leaf(f));
    }
}

impl View {
    pub fn gorge() -> View { View::new(Grid::gorge()) }

    pub fn clear(&mut self) {
        self.seen = History::default();
        self.mesh = Mesh::default();
        self.dirty = true;
        self.sequence = 0;
        self.samples.clear();
    }

    pub fn configure(&mut self, span_log: u8, depth: u8) {
        let span = 1 << span_log.min(3);
        if self.span != span {
            self.clear();
            self.span = span;
        }
        let depth = depth.min(8);
        if depth != self.mesh.depth {
            self.mesh = Mesh::default();
            self.mesh.depth = depth;
            for key in self.seen.keys() {
                visit(&self.world, key, self.span, |f,m| self.mesh.add(f,m));
            }
            self.dirty = true;
        }
    }

    pub fn free_at(&self, x: f32, y: f32, z: f32) -> bool {
        let p = Vec3::new(x, y, z);
        p.cmpge(Vec3::splat(0.1)).all() && p.cmplt(SIZE.as_vec3() - 0.1).all()
            && self.world.get(p.as_ivec3()) == 0
    }

    /// Camera = origin, forward, right and up. The last two span the half-frustum.
    pub fn trace(&mut self, camera: &[f32], count: u32, focus: f32, lifetime: u32) -> u32 {
        self.frame = self.frame.wrapping_add(1);
        let mut hits = 0;
        self.samples.clear();
        let vec = |i| Vec3::from_slice(&camera[i..]);
        let (eye, forward, right, up) = (vec(0), vec(3), vec(6), vec(9));
        for _ in 0..count {
            self.sequence = self.sequence.wrapping_add(1);
            let xy = sample(self.sequence, focus);
            self.samples.extend_from_slice(&xy.to_array());
            if let Some(hit) = self.world.cast(eye, forward + right * xy.x + up * xy.y) {
                self.discover(hit);
                hits += 1;
            }
        }
        while let Some(key) = self.seen.expire(self.frame, lifetime) {
            self.remove(key);
        }
        hits
    }

    /// Remove invalid geometry before changing occupancy. No other patches
    /// lose faces when a solid is dug out. Newly exposed ones await rays.
    pub fn dig(&mut self, camera: &[f32]) -> bool {
        let eye = Vec3::from_slice(camera);
        let Some(hit) = self.world.cast(eye, Vec3::from_slice(&camera[3..])) else { return false };
        for side in 0..6 {
            let key = self.key(Face { side, ..hit });
            if self.seen.forget(key) { self.remove(key); }
        }
        self.world.set(hit.p, 0);
        true
    }

    pub fn lighting(&self) -> Vec<u8> { self.world.lighting() }
    pub fn samples(&self) -> *const f32 { self.samples.as_ptr() }
    pub fn sample_count(&self) -> usize { self.samples.len() / 2 }
    pub fn dirty(&self) -> bool { self.dirty }
    pub fn faces(&self) -> u32 { self.mesh.leaves }
    pub fn quads(&self) -> usize { self.mesh.instances.len() }
    pub fn instances(&mut self) -> *const u8 {
        self.dirty = false;
        self.mesh.instances.as_ptr().cast()
    }
}

// Added for the comparison.
impl View {
    /// The share of pixels where the first face is not there.
    pub fn missing(&self, camera: &[f32], width: u32, height: u32, step: u32) -> f32 {
        let vec = |i| Vec3::from_slice(&camera[i..]);
        let (mut all, mut missing) = (0, 0);
        for y in (0..height).step_by(step as usize) {
            for x in (0..width).step_by(step as usize) {
                let p = (Vec2::new(x as f32, y as f32) + 0.5) / Vec2::new(width as f32, height as f32) * 2. - 1.;
                all += 1;
                if let Some(hit) = self.world.cast(vec(0), vec(3) + vec(6) * p.x + vec(9) * p.y) {
                    missing += !self.seen.has(self.key(hit)) as u32;
                }
            }
        }
        missing as f32 / all as f32
    }

    pub fn material(&self, p: IVec3) -> u8 {
        self.world.get(p)
    }
}
