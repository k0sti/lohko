//! Clouds as octrees: a cell that is all inside or all outside stays whole, and the others are made
//! of eight smaller ones, down to the fluff at the edge. Far away, fewer sizes are enough.
//!
//! There are a few forms, and each tile of the sky has one of them or none. The forms change slowly:
//! one of them is always grown again, an eighth at a time, so no picture takes long.

use std::ops::Range;

use glam::{DVec3, Vec3, Vec4};
use glow::HasContext;
use lohko::{Link, Node, Octree, Symmetry};

use crate::{
    air::{Air, GLSL, HEAVEN, Heaven, Places, Sight},
    shader,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Clouds {
    /// How much of the sky they fill: 0 to 1.
    pub cover: f32,
    /// What their places count from, with their height, and how far the wind has moved them.
    pub at: DVec3,
    pub drift: DVec3,
    /// Metres a second.
    pub wind: DVec3,
    /// How long they have been changing.
    pub seconds: f64,
    pub flash: Option<Flash>,
}

/// Lightning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flash {
    /// Where it comes out of the clouds, and how far down it goes.
    pub at: DVec3,
    pub high: f32,
    pub seed: u32,
    /// 0 to 1.
    pub power: f32,
}

/// How many forms there are, and how often the cube around one is halved.
const FORMS: usize = 6;
const LEVELS: u8 = 6;
const CELLS: usize = 1 << LEVELS;
/// Sizes that a form is drawn in, each with cells twice as large.
const LODS: usize = 4;
/// Metres between clouds, and how far they are seen.
const TILE: f64 = 620.0;
const FAR: f32 = 9000.0;
/// Metres along the cube of a usual one.
const WIDE: f32 = 620.0;

/// Always the same for the same numbers: 0 to 1.
pub fn dice(a: i64, b: i64, c: u32) -> f32 {
    let mut v = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ u64::from(c).wrapping_mul(0x1656_67b1_9e37_79f9);
    v = (v ^ v >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    v = (v ^ v >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    ((v ^ v >> 32) >> 40) as f32 / (1u32 << 24) as f32
}

fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let t = t * t * (Vec3::splat(3.0) - 2.0 * t);
    let [x, y, z] = cell.to_array().map(|v| v as i64);
    let at = |i: i64, j: i64, k: i64| dice(x + i, (y + j) << 20 | (z + k) & 0xf_ffff, 5);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let side = |k: i64| {
        let low = mix(at(0, 0, k), at(1, 0, k), t.x);
        mix(low, mix(at(0, 1, k), at(1, 1, k), t.x), t.y)
    };
    mix(side(0), side(1), t.z)
}

/// What a form is at a moment: balls that grow into each other, in a cube of side 1.
struct Form {
    balls: Vec<(Vec3, f32)>,
    /// How far the fluff has moved.
    shift: Vec3,
}

/// How far fluff goes out of the balls, and into them.
const FLUFF: f32 = 0.034;
const FLOOR: f32 = 0.30;

impl Form {
    fn new(number: usize, seconds: f64) -> Self {
        let luck = |i: usize, c: u32| dice(number as i64 + 1, i as i64, c);
        let count = 12 + number % 3 * 4;
        let balls = (0..count).map(|i| {
            // Slowly, and each in its own time.
            let wave = |c: u32| {
                let turn =
                    seconds / f64::from(50.0 + 90.0 * luck(i, c)) + f64::from(luck(i, c + 1));
                (turn.fract() * std::f64::consts::TAU).sin() as f32
            };
            let part = (i as f32 + 0.5) / count as f32;
            let turn = i as f32 * 2.399_963 + 6.0 * luck(0, 9);
            // Large ones low in the middle, and small ones around and on top.
            let out = 0.31 * part.sqrt();
            let high = (1.0 - part) * 0.19 * (0.5 + luck(i, 1)) + 0.03 * luck(i, 2);
            let size = 0.07 + 0.10 * (1.0 - part) * (0.5 + luck(i, 3));
            let at = Vec3::new(
                0.5 + out * turn.cos() * 1.12 + 0.028 * wave(10),
                FLOOR + 0.045 + high + 0.022 * wave(20),
                0.5 + out * turn.sin() * 0.78 + 0.028 * wave(30),
            );
            (at, size * (1.0 + 0.16 * wave(40)))
        });
        let shift = Vec3::new(number as f32 * 13.0, 0.0, 0.0);
        let rises = (seconds * 0.02).rem_euclid(4096.0) as f32;
        Self {
            balls: balls.collect(),
            shift: shift - Vec3::Y * rises,
        }
    }

    /// How far a place is outside of the balls.
    fn balls(&self, p: Vec3) -> f32 {
        let round = 0.045;
        let all = self.balls.iter().map(|(at, r)| p.distance(*at) - r);
        let far = all.fold(f32::MAX, |a, b| {
            let near = (round - (a - b).abs()).max(0.0) / round;
            a.min(b) - near * near * round * 0.25
        });
        // Flat below, where the air is warm.
        far.max(FLOOR - p.y)
    }

    fn holds(&self, p: Vec3) -> bool {
        let far = self.balls(p);
        if far.abs() > FLUFF {
            return far < 0.0;
        }
        // Round outside and with creases between, like cauliflower.
        let puff = |size: f32| (2.0 * noise(p * size + self.shift) - 1.0).abs();
        let fluff = 0.72 * puff(8.0) + 0.28 * puff(17.0);
        let low = ((p.y - FLOOR) / 0.06).clamp(0.25, 1.0);
        far + FLUFF * (2.2 * fluff - 1.0) * low < 0.0
    }

    /// A cell of the octree with its lowest corner, and all that is in it.
    fn grow(&self, tree: &mut Octree, low: Vec3, size: f32, levels: u8) -> Link {
        let middle = low + size / 2.0;
        if levels == 0 {
            return match self.holds(middle) {
                true => tree.solid(1),
                false => Link::EMPTY,
            };
        }
        let far = self.balls(middle);
        let reach = size * 0.87 + FLUFF * 1.7;
        if far > reach {
            return Link::EMPTY;
        }
        if far < -reach {
            return tree.solid(1);
        }
        let children = std::array::from_fn(|i| {
            self.grow(tree, low + corner(i) * size / 2.0, size / 2.0, levels - 1)
        });
        tree.branch(children)
    }
}

fn corner(i: usize) -> Vec3 {
    Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32)
}

/// How full each cell of a cube is, x first, then y and z.
#[derive(Clone)]
struct Cells {
    side: usize,
    full: Vec<f32>,
}

impl Cells {
    fn of(tree: &Octree, root: Link) -> Self {
        let mut all = Self {
            side: CELLS,
            full: vec![0.0; CELLS.pow(3)],
        };
        all.put(tree, root, [0; 3], CELLS);
        all
    }

    fn put(&mut self, tree: &Octree, link: Link, low: [usize; 3], size: usize) {
        if link == Link::EMPTY {
            return;
        }
        if let (Some(children), false) = (
            tree.children(link),
            matches!(tree.node(link), Node::Solid(_)),
        ) {
            let half = size / 2;
            for (i, child) in children.into_iter().enumerate() {
                let low = std::array::from_fn(|a| low[a] + (i >> a & 1) * half);
                self.put(tree, child, low, half);
            }
            return;
        }
        for z in low[2]..low[2] + size {
            for y in low[1]..low[1] + size {
                let first = (z * self.side + y) * self.side + low[0];
                self.full[first..first + size].fill(1.0);
            }
        }
    }

    fn at(&self, [x, y, z]: [i32; 3]) -> f32 {
        let side = self.side as i32;
        if [x, y, z].iter().any(|v| !(0..side).contains(v)) {
            return 0.0;
        }
        self.full[((z * side + y) * side + x) as usize]
    }

    /// With cells twice as large.
    fn halved(&self) -> Self {
        let side = self.side / 2;
        let mut full = vec![0.0; side.pow(3)];
        for (i, v) in self.full.iter().enumerate() {
            let [x, y, z] =
                [i, i / self.side, i / self.side / self.side].map(|v| v % self.side / 2);
            full[(z * side + y) * side + x] += v / 8.0;
        }
        Self { side, full }
    }

    /// Each cell with what is around it.
    fn soft(&self) -> Self {
        let mut full = self.full.clone();
        let mut old = full.clone();
        for step in [1, self.side, self.side * self.side] {
            std::mem::swap(&mut full, &mut old);
            let last = old.len() - step;
            for i in 0..old.len() {
                let before = if i >= step { old[i - step] } else { 0.0 };
                let after = if i < last { old[i + step] } else { 0.0 };
                full[i] = 0.25 * before + 0.5 * old[i] + 0.25 * after;
            }
        }
        Self {
            side: self.side,
            full,
        }
    }
}

/// A corner of a cloud: its place in cells, how open it is there, the way that the cloud looks, and
/// the side of the cell.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Corner {
    at: [u8; 4],
    normal: [i8; 4],
}

type Shape = (Vec<Corner>, Vec<u32>);

/// Adds the sides of cells that are at least half full, where no other is beside them, in some of
/// the layers. `soft` is how full they are with what is around them.
fn sides(cells: &Cells, soft: &Cells, layers: Range<usize>, (corners, indices): &mut Shape) {
    let side = cells.side as i32;
    let full = |at: [i32; 3]| cells.at(at) >= 0.5;
    // Of the eight cells around a corner: how full they are, and where it gets emptier.
    let mut known = vec![None; (cells.side + 1).pow(2) * (layers.len() + 1)];
    let mut look = |at: [i32; 3]| {
        let [x, y, z] = at;
        let place = (((z - layers.start as i32) * (side + 1) + y) * (side + 1) + x) as usize;
        *known[place].get_or_insert_with(|| {
            let (mut sum, mut way) = (0.0, Vec3::ZERO);
            for i in 0..8 {
                let v = soft.at(std::array::from_fn(|a| at[a] - 1 + (i >> a & 1)));
                sum += v;
                way -= (corner(i as usize) * 2.0 - 1.0) * v;
            }
            let way = way.normalize_or(Vec3::Y);
            let open = (1.7 - sum / 8.0 * 1.8).clamp(0.0, 1.0);
            (
                way.to_array().map(|v| (v * 127.0) as i8),
                (open * 255.0) as u8,
            )
        })
    };
    for z in layers.start as i32..layers.end as i32 {
        for y in 0..side {
            for x in 0..side {
                let cell = [x, y, z];
                if !full(cell) {
                    continue;
                }
                for face in 0..6 {
                    let (axis, up) = (face / 2, face % 2);
                    let mut beside = cell;
                    beside[axis] += up as i32 * 2 - 1;
                    if full(beside) {
                        continue;
                    }
                    let first = corners.len() as u32;
                    for (u, v) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                        let mut at = cell;
                        at[axis] += up as i32;
                        at[(axis + 1) % 3] += u;
                        at[(axis + 2) % 3] += v;
                        let ([a, b, c], open) = look(at);
                        let [x, y, z] = at.map(|v| v as u8);
                        corners.push(Corner {
                            at: [x, y, z, open],
                            normal: [a, b, c, face as i8],
                        });
                    }
                    // Both end at the same corner, which gives them one colour.
                    let order = if up == 1 {
                        [0, 1, 2, 3, 0, 2]
                    } else {
                        [1, 0, 2, 0, 3, 2]
                    };
                    indices.extend(order.map(|i| first + i));
                }
            }
        }
    }
}

/// How many cells high lightning is.
const BOLT: i32 = 200;

/// Lightning, as the sides of the cells that it goes through on its way down, with a few branches.
fn bolt(seed: u32) -> Shape {
    let (mut corners, mut indices) = (Vec::new(), Vec::new());
    let mut ways = vec![([128, BOLT, 128], 0, [0.0f32; 2])];
    let mut step = 0;
    while let Some((mut at, end, mut lean)) = ways.pop() {
        while at[1] > end {
            step += 1;
            let luck = |c: u32| dice(i64::from(seed), step, c);
            if luck(1) < 0.13 {
                lean = [luck(2), luck(3)].map(|v| (v - 0.5) * 2.2);
            }
            if end == 0 && luck(4) < 0.022 && at[1] > 40 {
                let lean = [luck(5), luck(6)].map(|v| (v - 0.5) * 3.6);
                // Never below the ground, where it would not end.
                let end = (at[1] - 20 - (luck(7) * 45.0) as i32).max(1);
                ways.push((at, end, lean));
            }
            // Down, or to a side.
            let side = [0, 1].map(|i| luck(8 + i) < lean[i as usize].abs() * 0.5);
            match side {
                [true, _] => at[0] += lean[0].signum() as i32,
                [_, true] => at[2] += lean[1].signum() as i32,
                _ => at[1] -= 1,
            }
            // Not farther to the sides than there are numbers.
            at = at.map(|v| v.clamp(0, 254));
            for face in 0..4 {
                let (axis, up) = ([0, 2][face / 2], face as i32 % 2);
                let first = corners.len() as u32;
                for (u, v) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                    let mut to = at;
                    to[axis] += up;
                    to[1] += u;
                    to[2 - axis] += v;
                    let [x, y, z] = to.map(|v| v as u8);
                    corners.push(Corner {
                        at: [x, y, z, 255],
                        normal: [0; 4],
                    });
                }
                indices.extend([0, 1, 2, 3, 0, 2].map(|i| first + i));
            }
        }
    }
    (corners, indices)
}

/// Layers of cells that get their sides at once.
const LAYERS: usize = 16;

/// A form that is being grown.
struct Growing {
    number: usize,
    form: Form,
    tree: Octree,
    parts: Vec<Link>,
    /// The cells of the size that gets its sides now, alone and with what is around them, and the
    /// next layer.
    cells: Option<(Cells, Cells, usize)>,
    shapes: Vec<Shape>,
}

impl Growing {
    fn new(number: usize, seconds: f64) -> Self {
        Self {
            number,
            form: Form::new(number, seconds),
            tree: Octree::new(Symmetry::None),
            parts: Vec::new(),
            cells: None,
            shapes: Vec::new(),
        }
    }

    /// Does a little more, or gives the form in all of its sizes when they are there.
    fn step(&mut self) -> Option<Vec<Shape>> {
        if self.parts.len() < 8 {
            let low = corner(self.parts.len()) / 2.0;
            let part = self.form.grow(&mut self.tree, low, 0.5, LEVELS - 1);
            self.parts.push(part);
            return None;
        }
        let start = |cells: Cells| (cells.soft().soft(), cells);
        let Some((cells, soft, layer)) = &mut self.cells else {
            let root = self.tree.branch(std::array::from_fn(|i| self.parts[i]));
            let (soft, cells) = start(Cells::of(&self.tree, root));
            self.cells = Some((cells, soft, 0));
            self.shapes.push(Shape::default());
            return None;
        };
        let end = (*layer + LAYERS).min(cells.side);
        let shape = self.shapes.last_mut().expect("begun with the cells");
        sides(cells, soft, *layer..end, shape);
        *layer = end;
        if end < cells.side {
            return None;
        }
        if self.shapes.len() == LODS {
            return Some(std::mem::take(&mut self.shapes));
        }
        let (soft, cells) = start(cells.halved());
        self.cells = Some((cells, soft, 0));
        self.shapes.push(Shape::default());
        None
    }
}

/// One in the sky: which form, how fine, where it is from the base, how large and how it is turned.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    form: usize,
    lod: usize,
    at: Vec3,
    size: f32,
    turn: f32,
}

/// All that are in a view, whose sides are `planes`.
fn placed(clouds: &Clouds, eye: DVec3, base: DVec3, planes: &[Vec4]) -> Vec<Placed> {
    let from = clouds.at + clouds.drift;
    let here = (eye - from) / TILE;
    let (x, z) = (here.x.floor() as i64, here.z.floor() as i64);
    let far = (f64::from(FAR) / TILE) as i64 + 1;
    let mut all = Vec::new();
    for i in x - far..=x + far {
        for k in z - far..=z + far {
            let luck = |c: u32| dice(i, k, c);
            // There are more in some parts of the sky than in others.
            let around = noise(Vec3::new(i as f32 * 0.23, 3.5, k as f32 * 0.23));
            let cover = clouds.cover.clamp(0.0, 1.0);
            let wanted = cover * (0.25 + 1.5 * around * (1.0 - cover) + 1.1 * cover);
            // They grow and shrink while the weather changes.
            let grown = ((wanted - luck(1)) * 6.0).min(1.0);
            if grown <= 0.05 {
                continue;
            }
            let size = grown * WIDE * (0.45 + 1.3 * luck(2) * luck(3) + 0.6 * cover);
            let off = |c: u32| 0.5 + 0.7 * (f64::from(luck(c)) - 0.5);
            let place = DVec3::new(
                (i as f64 + off(4)) * TILE,
                f64::from(luck(5)) * 90.0 - f64::from(size * FLOOR),
                (k as f64 + off(6)) * TILE,
            );
            let at = (from + place - base).as_vec3();
            let middle = at + Vec3::Y * size / 2.0;
            let away = middle.distance((eye - base).as_vec3());
            let reach = size * 0.6;
            let hidden = |p: &Vec4| {
                let n = p.truncate();
                n.dot(middle) + p.w < -reach * n.length()
            };
            if away - reach > FAR || planes.iter().any(hidden) {
                continue;
            }
            let steps = (away / (size * 1.3)).max(1.0).log2();
            all.push(Placed {
                form: (luck(7) * FORMS as f32) as usize % FORMS,
                lod: (steps as usize).min(LODS - 1),
                at,
                size,
                turn: (luck(8) * 4.0).floor() + 0.35 * (luck(9) - 0.5),
            });
        }
    }
    all
}

const VERTEX: &str = "
layout(location = 0) in vec4 at; // in cells, and how open it is
layout(location = 1) in vec4 normal; // and the side of the cell
layout(location = 2) in vec4 place; // the middle of the lowest side, and its size
layout(location = 3) in float turn; // in quarters
uniform mat4 view_projection;
uniform float log_depth;
uniform float cells;
uniform vec3 above;
uniform vec3 below;
uniform vec3 light_from[LIGHTS];
uniform vec3 light_colour[LIGHTS];
uniform int lights;
uniform float gloom;
uniform float far;
uniform float haze;
uniform vec4 flash; // where it is, and how bright
uniform float bolt; // 1 for the lightning itself
flat out vec3 v_flat;
out vec4 v_colour; // and how far it is gone into the sky
out vec3 v_way;
void main() {
    float angle = turn * 1.5707963, c = cos(angle), s = sin(angle);
    vec3 p = vec3(at.x / cells - 0.5, at.y / cells, at.z / cells - 0.5);
    vec3 world = place.xyz + vec3(c * p.x + s * p.z, p.y, c * p.z - s * p.x) * place.w;
    int side = int(normal.w + 0.5);
    vec3 face = vec3(0.0);
    face[side >> 1] = (side & 1) == 1 ? 1.0 : -1.0;
    // Soft like the whole cloud, and a little like the cells that it is made of.
    vec3 n = normalize(normal.xyz / 127.0 + 0.30 * face);
    n = vec3(c * n.x + s * n.z, n.y, c * n.z - s * n.x);
    if (bolt > 0.5) world = place.xyz + (at.xyz - vec3(128.0, BOLT, 128.0)) * place.w;
    gl_Position = view_projection * vec4(world, 1.0);
    gl_Position.z = (log2(max(1e-6, 1.0 + gl_Position.w)) * log_depth - 1.0) * gl_Position.w;
    vec3 off = world - viewer, way = normalize(off);
    v_way = off;
    float open = at.w / 255.0, high = clamp((p.y - 0.3) / 0.35, 0.0, 1.0);
    // Light goes through what is thin, and little of it comes to the floor of the cloud.
    vec3 shine = mix(below * 1.6, above * 1.45, smoothstep(-1.0, 0.5, n.y)) * mix(0.74, 1.0, open);
    for (int i = 0; i < lights; i++) {
        float falls = max((dot(n, light_from[i]) + 0.6) / 1.6, 0.0);
        float ahead = pow(max(dot(way, light_from[i]), 0.0), 7.0);
        float through = mix(0.62, 1.0, open) * mix(0.72, 1.0, high);
        shine += light_colour[i] * (falls * through * 1.05 + ahead * open * 0.55);
    }
    shine *= mix(vec3(1.0), vec3(0.50, 0.53, 0.60) * mix(0.75, 1.15, high), gloom);
    float near = distance(world, flash.xyz) / 700.0;
    shine += vec3(0.80, 0.86, 1.0) * flash.w * (0.12 + 1.1 * exp(-near * near));
    float dist = length(off);
    float gone = max(1.0 - exp(-dist * haze), smoothstep(0.45, 0.97, dist / far));
    v_colour = bolt > 0.5 ? vec4(0.95, 0.96, 1.0, 1.0 - flash.w) : vec4(min(shine, vec3(1.2)), gone);
    v_flat = v_colour.rgb;
}";
const FRAGMENT: &str = "
in vec4 v_colour;
flat in vec3 v_flat;
in vec3 v_way;
uniform float tells;
out vec4 fragment;
void main() {
    vec3 shine = mix(v_colour.rgb, v_flat, 0.35);
    float gone = v_colour.a;
    vec3 colour = min(shine, vec3(1.0));
    if (gone > 0.0) colour = mix(colour, heaven(normalize(v_way)), gone);
    // Filters know clouds by this, and how light they are.
    float light = clamp(dot(shine, vec3(0.299, 0.587, 0.114)) * 0.7, 0.0, 1.0);
    // What is nearly gone looks like the sky.
    fragment = vec4(colour, mix(1.0, gone < 0.7 ? 0.90 + 0.09 * light : 0.895, tells));
}";

struct Buffers {
    array: glow::VertexArray,
    corners: glow::Buffer,
    indices: glow::Buffer,
    count: i32,
}

pub(crate) struct Drawer {
    program: (glow::Program, Places, Heaven),
    /// Each form in each size.
    forms: Vec<Vec<Buffers>>,
    places: glow::Buffer,
    growing: Option<Growing>,
    /// The one that grew last.
    last: usize,
    /// The last lightning, and its number.
    bolt: (Buffers, Option<u32>),
}

impl Drawer {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        let lights = crate::light::LIGHTS;
        let header = format!("{header}#define LIGHTS {lights}\n#define BOLT {BOLT}.0\n{GLSL}");
        unsafe {
            let program = shader(gl, &header, VERTEX, &format!("{HEAVEN}{FRAGMENT}"))?;
            let places = gl.create_buffer()?;
            let forms = (0..FORMS).map(|_| (0..LODS).map(|_| Buffers::new(gl)).collect());
            Ok(Self {
                program: (program, Places::new(gl, program), Heaven::new(gl, program)),
                forms: forms.collect::<Result<_, String>>()?,
                bolt: (Buffers::new(gl)?, None),
                places,
                growing: None,
                last: 0,
            })
        }
    }

    /// Changes the forms a little. The first time, or if all of a picture is wanted, it makes them
    /// all at once.
    pub unsafe fn grow(&mut self, gl: &glow::Context, clouds: &Clouds, whole: bool) {
        if let Some(flash) = clouds.flash.filter(|f| self.bolt.1 != Some(f.seed)) {
            self.bolt.1 = Some(flash.seed);
            unsafe { self.bolt.0.fill(gl, &bolt(flash.seed)) };
        }
        if whole || self.forms[FORMS - 1][0].count == 0 {
            for number in 0..FORMS {
                let mut growing = Growing::new(number, clouds.seconds);
                let shapes = std::iter::repeat_with(|| growing.step()).flatten().next();
                unsafe { self.take(gl, number, &shapes.unwrap_or_default()) };
            }
            self.growing = None;
            return;
        }
        let last = &mut self.last;
        let growing = self.growing.get_or_insert_with(|| {
            *last = (*last + 1) % FORMS;
            Growing::new(*last, clouds.seconds)
        });
        if let Some(shapes) = growing.step() {
            let number = growing.number;
            self.growing = None;
            unsafe { self.take(gl, number, &shapes) };
        }
    }

    unsafe fn take(&mut self, gl: &glow::Context, number: usize, shapes: &[Shape]) {
        for (buffers, shape) in self.forms[number].iter_mut().zip(shapes) {
            unsafe { buffers.fill(gl, shape) };
        }
    }

    pub unsafe fn draw(&self, gl: &glow::Context, air: &Air, sight: &Sight, haze: f32) -> usize {
        let Some(clouds) = &air.clouds else { return 0 };
        let planes = crate::draw::side_planes(sight.matrix);
        let eye = sight.base + sight.viewer.as_dvec3();
        let mut all = placed(clouds, eye, sight.base, &planes[..4]);
        all.sort_by_key(|p| (p.form, p.lod));
        let mut triangles = 0;
        let (program, places, heaven) = &self.program;
        unsafe {
            gl.use_program(Some(*program));
            places.set(gl, Some(air), sight.viewer);
            heaven.set(gl, air, sight);
            let uniform = |name| gl.get_uniform_location(*program, name);
            let matrix = sight.matrix.to_cols_array();
            gl.uniform_matrix_4_f32_slice(uniform("view_projection").as_ref(), false, &matrix);
            gl.uniform_1_f32(uniform("log_depth").as_ref(), sight.log_depth);
            let lit = sight.lit;
            gl.uniform_3_f32_slice(uniform("above").as_ref(), &lit.above.to_array());
            gl.uniform_3_f32_slice(uniform("below").as_ref(), &lit.below.to_array());
            gl.uniform_3_f32_slice(uniform("light_from").as_ref(), lit.from.as_flattened());
            gl.uniform_3_f32_slice(uniform("light_colour").as_ref(), lit.colours.as_flattened());
            gl.uniform_1_i32(uniform("lights").as_ref(), lit.lights);
            gl.uniform_1_f32(uniform("gloom").as_ref(), air.gloom);
            gl.uniform_1_f32(uniform("far").as_ref(), FAR);
            gl.uniform_1_f32(uniform("haze").as_ref(), haze);
            gl.uniform_1_f32(uniform("tells").as_ref(), if lit.tells { 1.0 } else { 0.0 });
            let flash = clouds.flash.map_or(Vec4::ZERO, |f| {
                (f.at - sight.base).as_vec3().extend(f.power)
            });
            let [x, y, z, w] = flash.to_array();
            gl.uniform_4_f32(uniform("flash").as_ref(), x, y, z, w);
            gl.uniform_1_f32(uniform("bolt").as_ref(), 0.0);
            let rows: Vec<[f32; 5]> = all
                .iter()
                .map(|p| [p.at.x, p.at.y, p.at.z, p.size, p.turn])
                .collect();
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.places));
            let bytes = bytemuck::cast_slice(rows.as_flattened());
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
            let mut first = 0;
            for same in all.chunk_by(|a, b| (a.form, a.lod) == (b.form, b.lod)) {
                let buffers = &self.forms[same[0].form][same[0].lod];
                let cells = (CELLS >> same[0].lod) as f32;
                gl.uniform_1_f32(uniform("cells").as_ref(), cells);
                buffers.draw(gl, self.places, (first, same.len()));
                first += same.len();
                triangles += buffers.count as usize / 3 * same.len();
            }
            if let Some(flash) = clouds.flash {
                let from = (flash.at - sight.base).as_vec3();
                let rows = [from.x, from.y, from.z, flash.high / BOLT as f32, 0.0];
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.places));
                let bytes = bytemuck::cast_slice(&rows);
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
                gl.uniform_1_f32(uniform("bolt").as_ref(), 1.0);
                gl.disable(glow::CULL_FACE);
                self.bolt.0.draw(gl, self.places, (0, 1));
                gl.enable(glow::CULL_FACE);
            }
            gl.bind_vertex_array(None);
        }
        triangles
    }
}

impl Buffers {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            Ok(Self {
                array: gl.create_vertex_array()?,
                corners: gl.create_buffer()?,
                indices: gl.create_buffer()?,
                count: 0,
            })
        }
    }

    unsafe fn fill(&mut self, gl: &glow::Context, (corners, indices): &Shape) {
        let stride = size_of::<Corner>() as i32;
        unsafe {
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.corners));
            let bytes = bytemuck::cast_slice(corners);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
            gl.vertex_attrib_pointer_f32(0, 4, glow::UNSIGNED_BYTE, false, stride, 0);
            gl.vertex_attrib_pointer_f32(1, 4, glow::BYTE, false, stride, 4);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            let bytes = bytemuck::cast_slice(indices);
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
            (0..4).for_each(|i| gl.enable_vertex_attrib_array(i));
            (2..4).for_each(|i| gl.vertex_attrib_divisor(i, 1));
            gl.bind_vertex_array(None);
        }
        self.count = indices.len() as i32;
    }

    unsafe fn draw(&self, gl: &glow::Context, places: glow::Buffer, (first, many): (usize, usize)) {
        if self.count == 0 {
            return;
        }
        unsafe {
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(places));
            let from = first as i32 * 20;
            gl.vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, 20, from);
            gl.vertex_attrib_pointer_f32(3, 1, glow::FLOAT, false, 20, from + 16);
            let (kind, count) = (glow::TRIANGLES, self.count);
            gl.draw_elements_instanced(kind, count, glow::UNSIGNED_INT, 0, many as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grown(number: usize, seconds: f64) -> Vec<Shape> {
        let mut growing = Growing::new(number, seconds);
        std::iter::repeat_with(|| growing.step())
            .flatten()
            .next()
            .unwrap()
    }

    #[test]
    fn each_form_is_a_closed_cloud_in_all_sizes() {
        for number in 0..FORMS {
            let shapes = grown(number, 100.0);
            assert_eq!(shapes.len(), LODS);
            for (lod, (corners, indices)) in shapes.iter().enumerate() {
                assert!(indices.len() > 60, "{number} {lod}");
                // Each side has another that looks the other way.
                let mut sum = [0i64; 3];
                for quad in corners.as_chunks::<4>().0 {
                    let side = quad[0].normal[3] as usize;
                    sum[side / 2] += side as i64 % 2 * 2 - 1;
                }
                assert_eq!(sum, [0; 3], "{number} {lod}");
                // The cube is large enough.
                let edge = (CELLS >> lod) as u8;
                let inside = |c: &Corner| c.at[..3].iter().all(|v| *v > 0 && *v < edge);
                assert!(lod > 1 || corners.iter().all(inside), "{number} {lod}");
            }
            let quads = |i: usize| shapes[i].1.len() / 6;
            assert!(quads(0) < 14_000 && quads(1) < quads(0) / 2);
        }
    }

    #[test]
    fn lightning_reaches_the_ground() {
        for seed in 0..50 {
            let (corners, indices) = bolt(seed);
            let low = corners.iter().map(|c| c.at[1]).min();
            assert_eq!(low, Some(0), "{seed}");
            assert!(indices.len() < 60_000, "{}", indices.len());
        }
    }

    #[test]
    fn large_cells_stay_whole_inside() {
        let mut tree = Octree::new(Symmetry::None);
        let form = Form::new(0, 0.0);
        let root = form.grow(&mut tree, Vec3::ZERO, 1.0, LEVELS);
        fn largest(tree: &Octree, link: Link, level: u8) -> u8 {
            match tree.node(link) {
                Node::Solid(_) => level,
                _ => tree.children(link).filter(|_| level > 0).map_or(0, |all| {
                    all.into_iter()
                        .map(|c| largest(tree, c, level - 1))
                        .max()
                        .unwrap_or(0)
                }),
            }
        }
        assert!(largest(&tree, root, LEVELS) >= 3);
        assert!(tree.len() < 12_000, "{}", tree.len());
    }

    #[test]
    fn forms_change_slowly() {
        let cells = |seconds: f64| {
            let mut growing = Growing::new(1, seconds);
            while growing.parts.len() < 8 {
                growing.step();
            }
            let root = growing
                .tree
                .branch(std::array::from_fn(|i| growing.parts[i]));
            Cells::of(&growing.tree, root).full
        };
        let (a, b, c) = (cells(500.0), cells(501.0), cells(560.0));
        let other = |b: &[f32]| a.iter().zip(b).filter(|(a, b)| a != b).count() as f32;
        let all = a.iter().sum::<f32>();
        assert!(
            other(&b) > 0.0 && other(&b) < all * 0.03,
            "{} of {all}",
            other(&b)
        );
        assert!(other(&c) > all * 0.1, "{} of {all}", other(&c));
    }

    #[test]
    fn the_wind_takes_all_along() {
        let mut clouds = Clouds {
            cover: 0.5,
            at: DVec3::new(0.0, 500.0, 0.0),
            drift: DVec3::ZERO,
            wind: DVec3::ZERO,
            seconds: 0.0,
            flash: None,
        };
        let before = placed(&clouds, DVec3::ZERO, DVec3::ZERO, &[]);
        assert!(before.len() > 100, "{}", before.len());
        clouds.drift.x = 5.0;
        let after = placed(&clouds, DVec3::ZERO, DVec3::ZERO, &[]);
        let near = |p: &&Placed| p.at.truncate().length() < 4000.0;
        for p in before.iter().filter(near) {
            let moved = |q: &Placed| q.at.distance(p.at + Vec3::X * 5.0) < 0.01;
            assert!(after.iter().any(moved), "{p:?}");
        }
        clouds.cover = 0.0;
        assert!(placed(&clouds, DVec3::ZERO, DVec3::ZERO, &[]).is_empty());
    }
}
