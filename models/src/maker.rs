//! Takes shapes one after another. Each says how far a place is from its surface.

use std::{collections::BTreeMap, rc::Rc, sync::Arc};

use glam::{DAffine3, DMat3, DVec3, Mat4, Vec3, vec3};
use lohko::finish;

use crate::{
    figure::{Figure, Skin, Wish},
    material::{Mat, Materials, noise},
    mesh::{self, Bulk, Far},
};
use lohko_render::mesh::Vertex;

const MOST_SHAPES: usize = 20_000;
/// Parts and small movements.
const MOST_GROUPS: usize = 256;
/// Voxels along a side of one part.
pub const MOST_WIDE: f32 = 256.0;
/// Farthest from the middle that anything can be.
const FAR: f64 = 4096.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn vector(self) -> DVec3 {
        [DVec3::X, DVec3::Y, DVec3::Z][self as usize]
    }
}

/// Small movements that go on by themselves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Still,
    /// Round an axis through a place, in radians a second.
    Spin(Axis, Vec3, f32),
    /// To and fro: so far, in radians, and how fast.
    Swing(Axis, Vec3, f32, f32),
    Bob(f32, f32),
    /// Grows and shrinks from a foot.
    Flame(Vec3, f32),
    /// Seen only now and then.
    Blink(f32, f32),
}

/// Several cores may ask it at once.
type Field = Arc<dyn Fn(Vec3) -> f32 + Send + Sync>;
type Pick = Arc<dyn Fn(Vec3) -> Mat + Send + Sync>;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    Add,
    Cut,
    Paint,
}

#[derive(Clone)]
pub(crate) struct Shape {
    pub field: Field,
    pub lo: Vec3,
    pub hi: Vec3,
    pub m: Mat,
    pub mode: Mode,
    /// Of several that flow together: which material is where. It is shaded as a round thing.
    pub pick: Option<Pick>,
    /// All that `pick` can say.
    pub picks: Arc<[Mat]>,
}

impl Shape {
    /// The same shape somewhere else, turned but not stretched.
    fn moved(self, frame: DAffine3) -> Self {
        let there = Mat4::from(frame.as_affine3a());
        let back = Mat4::from(frame.inverse().as_affine3a());
        let (mut lo, mut hi) = (Vec3::splat(1e9), Vec3::splat(-1e9));
        for i in 0..8 {
            let part = vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32);
            let p = there.transform_point3(self.lo + (self.hi - self.lo) * part);
            (lo, hi) = (lo.min(p), hi.max(p));
        }
        let field = self.field;
        let pick = self
            .pick
            .map(|pick| -> Pick { Arc::new(move |p| pick(back.transform_point3(p))) });
        Self {
            field: Arc::new(move |p| field(back.transform_point3(p))),
            lo,
            hi,
            pick,
            ..self
        }
    }

    /// So many times as large.
    fn larger(&self, times: f32) -> Self {
        let (field, pick) = (self.field.clone(), self.pick.clone());
        Self {
            field: Arc::new(move |p| field(p / times) * times),
            lo: self.lo * times,
            hi: self.hi * times,
            pick: pick.map(|pick| -> Pick { Arc::new(move |p| pick(p / times)) }),
            picks: self.picks.clone(),
            ..*self
        }
    }

    /// Shapes that flow together where they are nearer than `soft`, as one. Those that cut do it as
    /// softly, and those that paint only colour what is there.
    fn flow(shapes: Vec<Self>, soft: f32) -> Option<Self> {
        let adds = || shapes.iter().filter(|s| s.mode == Mode::Add);
        let m = adds().next()?.m;
        // What fills a corner between two is never farther out than this.
        let more = soft / 4.0;
        let lo = adds().fold(Vec3::splat(1e9), |a, s| a.min(s.lo)) - more;
        let hi = adds().fold(Vec3::splat(-1e9), |a, s| a.max(s.hi)) + more;
        let picks = shapes.iter().map(|s| s.m).collect();
        let shapes: Arc<[Self]> = shapes.into();
        let own = shapes.clone();
        let least = move |a: f32, b: f32| {
            let near = (soft - (a - b).abs()).max(0.0);
            a.min(b) - near * near / (4.0 * soft.max(1e-6))
        };
        let field = move |p| {
            let one = |away: f32, s: &Self| match s.mode {
                Mode::Add => least(away, (s.field)(p)),
                Mode::Cut => -least(-away, (s.field)(p)),
                Mode::Paint => away,
            };
            own.iter().fold(1e6, one)
        };
        let pick = move |p| {
            let (mut best, mut found) = (f32::MAX, m);
            for s in shapes.iter() {
                let away = (s.field)(p);
                match s.mode {
                    Mode::Add if away < best => (best, found) = (away, s.m),
                    Mode::Paint if away < 0.0 => found = s.m,
                    _ => {}
                }
            }
            found
        };
        Some(Self {
            field: Arc::new(field),
            lo,
            hi,
            m,
            mode: Mode::Add,
            pick: Some(Arc::new(pick)),
            picks,
        })
    }
}

/// What moves together.
struct Group {
    /// Another group, before this one. The first has none.
    up: usize,
    /// From this group's places to those of `up`.
    frame: DAffine3,
    motion: Motion,
    /// Which part it is in.
    part: usize,
    /// How many of its voxels are as long as one of the model.
    fine: u8,
    shapes: Vec<Shape>,
}

/// A part that moves, or a socket: a place without a shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    /// Which part it hangs on. The first part is the model itself.
    pub up: usize,
    /// Its pivot, in voxels from the pivot of `up`.
    pub place: DVec3,
    /// How it is turned there.
    pub turn: DMat3,
    pub socket: bool,
    /// The pivot, as its own shapes count.
    pivot: DVec3,
}

/// A mesh that is stiff, in voxels from the pivot of its part.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub part: usize,
    /// From the outside in: where each group is, and how it moves there.
    motions: Vec<(Mat4, Motion)>,
    /// Alpha is 0 where it glows.
    pub vertices: Vec<Vertex>,
    /// The original triangles for collision if the drawing has different corners.
    pub solid: Option<Vec<[f32; 3]>>,
    /// The same in wider and wider cells, if it has many triangles.
    pub far: Vec<Far>,
    /// How far from the pivot any of it is.
    pub reach: f32,
    pub bulk: Bulk,
    /// If it bends: then this is all there is of it, and `vertices` is empty.
    pub skin: Option<Box<Skin>>,
}

#[derive(PartialEq)]
pub struct Model {
    pub parts: Vec<Part>,
    pub pieces: Vec<Piece>,
    pub voxels: usize,
}

/// What holds the shapes that come until it is closed.
#[derive(Clone, Copy, Debug)]
pub enum Hold {
    Cut,
    Paint,
    /// In degrees, around a place.
    Turn(Axis, f64, DVec3),
    Motion(Motion),
    /// Shapes flow together where they are nearer than this.
    Blend(f32),
    /// So many voxels along each of the model's.
    Fine(usize),
}

/// What to go back to.
#[derive(Clone, Copy)]
pub struct Kept {
    group: usize,
    turn: DAffine3,
    mode: Mode,
    /// How softly, and the first shape of the group that does.
    blend: Option<(f32, usize)>,
}

/// Builds one model. x and z are around 0, y goes up from 0, all in voxels.
pub struct Maker {
    materials: Rc<Materials>,
    parts: Vec<Part>,
    groups: Vec<Group>,
    now: Kept,
    shapes: usize,
    /// The mesh that bends, if there is one.
    skin: Option<(Skin, Bulk)>,
}

type Done = Result<(), String>;

fn round(a: Axis, p: Vec3) -> (f32, f32) {
    let a = a as usize;
    let q = [p[(a + 1) % 3], p[(a + 2) % 3]];
    ((q[0] * q[0] + q[1] * q[1]).sqrt(), p[a])
}

/// Turned around an axis, in degrees.
fn turned(axis: Axis, degrees: f64) -> DMat3 {
    // The same on every machine, as glam's own is not.
    let (s, c) = libm::sincos(degrees.to_radians());
    let (a, b) = ((axis as usize + 1) % 3, (axis as usize + 2) % 3);
    let mut columns = [DVec3::ZERO; 3];
    columns[axis as usize] = axis.vector();
    (columns[a][a], columns[a][b]) = (c, s);
    (columns[b][a], columns[b][b]) = (-s, c);
    DMat3::from_cols(columns[0], columns[1], columns[2])
}

fn number(n: f32) -> Result<f32, String> {
    if n.is_finite() && f64::from(n.abs()) <= FAR {
        Ok(n)
    } else {
        Err(format!("{n} is too far or too large for a model"))
    }
}

fn numbers(all: &[f32]) -> Done {
    all.iter().try_for_each(|n| number(*n).map(|_| ()))
}

/// Sizes that divide something.
fn sizes(all: &[f32]) -> Done {
    numbers(all)?;
    if all.iter().any(|n| *n <= 0.0) {
        return Err("a size must be more than 0".into());
    }
    Ok(())
}

impl Part {
    fn root() -> Self {
        Self {
            name: String::new(),
            up: 0,
            place: DVec3::ZERO,
            turn: DMat3::IDENTITY,
            socket: false,
            pivot: DVec3::ZERO,
        }
    }
}

impl Maker {
    pub fn new(materials: Rc<Materials>) -> Self {
        let whole = Part::root();
        let group = Group {
            up: 0,
            frame: DAffine3::IDENTITY,
            motion: Motion::Still,
            part: 0,
            fine: 1,
            shapes: Vec::new(),
        };
        Self {
            materials,
            parts: vec![whole],
            groups: vec![group],
            now: Kept {
                group: 0,
                turn: DAffine3::IDENTITY,
                mode: Mode::Add,
                blend: None,
            },
            shapes: 0,
            skin: None,
        }
    }

    pub fn materials(&self) -> &Materials {
        &self.materials
    }

    /// `half` is around `middle`, before turning.
    fn put(
        &mut self,
        middle: Vec3,
        half: Vec3,
        m: Mat,
        field: impl Fn(Vec3) -> f32 + Send + Sync + 'static,
    ) -> Done {
        numbers(&middle.to_array())?;
        numbers(&half.to_array())?;
        self.shapes += 1;
        if self.shapes > MOST_SHAPES {
            return Err(format!("a model can have {MOST_SHAPES} shapes"));
        }
        let plain = self.now.turn == DAffine3::IDENTITY;
        let turn = Mat4::from(self.now.turn.as_affine3a());
        let (mut lo, mut hi) = (Vec3::splat(1e9), Vec3::splat(-1e9));
        for i in 0..8 {
            let s = vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * 2.0 - 1.0;
            let p = turn.transform_point3(middle + half * s);
            (lo, hi) = (lo.min(p), hi.max(p));
        }
        let field: Field = if plain {
            Arc::new(move |p| field(p - middle))
        } else {
            let back = Mat4::from(self.now.turn.inverse().as_affine3a());
            Arc::new(move |p| field(back.transform_point3(p) - middle))
        };
        self.groups[self.now.group].shapes.push(Shape {
            field,
            lo,
            hi,
            m,
            mode: self.now.mode,
            pick: None,
            picks: Arc::new([]),
        });
        Ok(())
    }

    /// Hard box: `at` is the middle of its floor.
    pub fn cuboid(&mut self, at: Vec3, size: Vec3, m: Mat) -> Done {
        let half = size / 2.0;
        self.put(at + Vec3::Y * half.y, half, m, move |p| {
            (p.abs() - half).max_element()
        })
    }

    /// Box whose edges are cut off by `k`.
    pub fn bevel(&mut self, at: Vec3, size: Vec3, k: f32, m: Mat) -> Done {
        number(k)?;
        let half = size / 2.0;
        self.put(at + Vec3::Y * half.y, half, m, move |p| {
            let q = p.abs() - half;
            let slant = (q.x + q.y).max(q.y + q.z).max(q.x + q.z) + k;
            let corner = q.element_sum() + 2.0 * k;
            q.max_element()
                .max(slant * std::f32::consts::FRAC_1_SQRT_2)
                .max(corner * 0.577)
        })
    }

    /// Box with round edges.
    pub fn rounded(&mut self, at: Vec3, size: Vec3, r: f32, m: Mat) -> Done {
        number(r)?;
        let half = size / 2.0;
        self.put(at + Vec3::Y * half.y, half, m, move |p| {
            let q = p.abs() - half + r;
            q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - r
        })
    }

    /// Box that is `top` wide above, and slopes the same on all sides.
    pub fn taper(&mut self, at: Vec3, size: Vec3, top: f32, m: Mat) -> Done {
        sizes(&[size.y])?;
        number(top)?;
        let (half, w, d) = (size / 2.0, size.x, size.z);
        let slope = (w - top) / 2.0 / size.y;
        let flat = 1.0 / (1.0 + slope * slope).sqrt();
        self.put(at + Vec3::Y * half.y, half, m, move |p| {
            let side = |v: f32| (v + slope * p.y - (w + top) / 4.0) * flat;
            let end = |v: f32| (v + slope * p.y - (d - (w - top) / 2.0) / 2.0) * flat;
            side(p.x.abs()).max(end(p.z.abs())).max(p.y.abs() - half.y)
        })
    }

    /// Cone from radius `r` to `s`, `long` along an axis.
    pub fn cone(&mut self, a: Axis, at: Vec3, [r, s, long]: [f32; 3], m: Mat) -> Done {
        numbers(&[r, s])?;
        sizes(&[long])?;
        let mut half = Vec3::splat(r.max(s));
        half[a as usize] = long / 2.0;
        let slope = (s - r) / long;
        let flat = 1.0 / (1.0 + slope * slope).sqrt();
        self.put(at, half, m, move |p| {
            let (out, along) = round(a, p);
            ((out - (r + s) / 2.0 - slope * along) * flat).max(along.abs() - long / 2.0)
        })
    }

    /// Ring with a square section: middle radius, thickness and width.
    pub fn ring(&mut self, a: Axis, at: Vec3, [r, thick, wide]: [f32; 3], m: Mat) -> Done {
        numbers(&[r, thick, wide])?;
        let mut half = Vec3::splat(r + thick / 2.0);
        half[a as usize] = wide / 2.0;
        self.put(at, half, m, move |p| {
            let (out, along) = round(a, p);
            ((out - r).abs() - thick / 2.0).max(along.abs() - wide / 2.0)
        })
    }

    /// Round ring.
    pub fn tube(&mut self, a: Axis, at: Vec3, [r, thick]: [f32; 2], m: Mat) -> Done {
        numbers(&[r, thick])?;
        let mut half = Vec3::splat(r + thick);
        half[a as usize] = thick;
        self.put(at, half, m, move |p| {
            let (out, along) = round(a, p);
            let out = out - r;
            (out * out + along * along).sqrt() - thick
        })
    }

    pub fn ball(&mut self, at: Vec3, r: f32, m: Mat) -> Done {
        self.put(at, Vec3::splat(r), m, move |p| p.length() - r)
    }

    /// Ball stretched three ways.
    pub fn egg(&mut self, at: Vec3, r: Vec3, m: Mat) -> Done {
        sizes(&r.to_array())?;
        self.put(at, r, m, move |p| {
            let (k, l) = ((p / r).length(), (p / (r * r)).length());
            if l < 1e-6 {
                -r.min_element()
            } else {
                k * (k - 1.0) / l
            }
        })
    }

    /// Round bar between two places.
    pub fn bar(&mut self, from: Vec3, to: Vec3, r: f32, m: Mat) -> Done {
        numbers(&from.to_array())?;
        numbers(&to.to_array())?;
        let (middle, along) = ((from + to) / 2.0, (to - from) / 2.0);
        let long = along.length_squared().max(1e-9);
        self.put(middle, along.abs() + r, m, move |p| {
            let t = (p.dot(along) / long).clamp(-1.0, 1.0);
            (p - along * t).length() - r
        })
    }

    /// Round bar between two places, of another radius at each.
    pub fn limb(&mut self, from: Vec3, to: Vec3, [r, s]: [f32; 2], m: Mat) -> Done {
        numbers(&from.to_array())?;
        numbers(&to.to_array())?;
        sizes(&[r, s])?;
        let (middle, along) = ((from + to) / 2.0, to - from);
        let long = along.length();
        if long <= (r - s).abs() {
            return Err("a limb has to be longer than its radii differ".into());
        }
        let way = along / long;
        let (sin, cos) = ((r - s) / long, 1.0 - ((r - s) / long).powi(2));
        let cos = cos.sqrt();
        self.put(middle, along.abs() / 2.0 + r.max(s), m, move |p| {
            let p = p + along / 2.0;
            let high = p.dot(way);
            let out = (p - way * high).length();
            // Where the side of the cone begins and ends, along itself.
            let on = high * cos - out * sin;
            if on <= 0.0 {
                p.length() - r
            } else if on >= long * cos {
                (p - along).length() - s
            } else {
                out * cos + high * sin - r
            }
        })
    }

    /// Upright, with `n` flat sides.
    pub fn prism(&mut self, n: usize, at: Vec3, [r, s, long]: [f32; 3], m: Mat) -> Done {
        if !(3..=64).contains(&n) {
            return Err("a prism has 3 to 64 sides".into());
        }
        numbers(&[r, s])?;
        sizes(&[long])?;
        let half = vec3(r.max(s) * 1.2, long / 2.0, r.max(s) * 1.2);
        let slope = (s - r) / long;
        let flat = 1.0 / (1.0 + slope * slope).sqrt();
        let sides: Vec<(f32, f32)> = (0..n)
            .map(|i| libm::sincosf(i as f32 * std::f32::consts::TAU / n as f32 + 0.2))
            .collect();
        self.put(at, half, m, move |p| {
            let side = |(sin, cos): &(f32, f32)| p.x * cos + p.z * sin;
            let out = sides.iter().map(side).fold(f32::MIN, f32::max);
            ((out - (r + s) / 2.0 - slope * p.y) * flat).max(p.y.abs() - long / 2.0)
        })
    }

    /// Rough rock.
    pub fn lump(&mut self, at: Vec3, r: f32, seed: u32, m: Mat) -> Done {
        let sides: Vec<(Vec3, f32)> = (0..14)
            .map(|i| {
                let h = |k| noise([(seed as i32).wrapping_add(31), i, k]);
                let n = vec3(h(1) - 0.5, h(2) - 0.5, h(3) - 0.5);
                (
                    n.try_normalize().unwrap_or(Vec3::Y),
                    r * (0.72 + 0.28 * h(4)),
                )
            })
            .collect();
        self.put(at, Vec3::splat(r), m, move |p| {
            let flat = sides.iter().map(|(n, d)| n.dot(p) - d);
            flat.fold(f32::MIN, f32::max).max(p.length() - r)
        })
    }

    /// Ground under a height, within a box around 0. `heights` has rows along x, each half a voxel
    /// from the last, from [`Self::heights`].
    pub fn land(&mut self, half: f32, top: f32, m: Mat, heights: Vec<f32>) -> Done {
        let (wide, from) = Self::heights(half)?;
        if heights.len() != wide * wide {
            return Err("land needs all its heights".into());
        }
        numbers(&heights)?;
        let height = move |x: f32, z: f32| {
            let at = |v: f32| {
                let v = ((v - from) * 2.0).clamp(0.0, (wide - 1) as f32);
                let i = (v as usize).min(wide - 2);
                (i, v - i as f32)
            };
            let ((i, u), (j, v)) = (at(x), at(z));
            let g = |i: usize, j: usize| heights[j * wide + i];
            let row = |j: usize| g(i, j) * (1.0 - u) + g(i + 1, j) * u;
            row(j) * (1.0 - v) + row(j + 1) * v
        };
        let size = vec3(half, top / 2.0, half);
        self.put(Vec3::Y * top / 2.0, size, m, move |p| {
            let h = height(p.x, p.z) - top / 2.0;
            let e = 0.5;
            let dx = height(p.x + e, p.z) - height(p.x - e, p.z);
            let dz = height(p.x, p.z + e) - height(p.x, p.z - e);
            let sides = (p.x.abs() - half).max(p.z.abs() - half);
            ((p.y - h) / (1.0 + dx * dx + dz * dz).sqrt()).max(sides)
        })
    }

    /// How many heights are in a row for `land`, and where the first is.
    pub fn heights(half: f32) -> Result<(usize, f32), String> {
        sizes(&[half])?;
        if half * 2.0 > MOST_WIDE {
            return Err(format!("land can be {MOST_WIDE} voxels wide"));
        }
        Ok(((half * 4.0).ceil() as usize + 3, -half - 0.5))
    }

    /// What comes until `close` is within this.
    pub fn open(&mut self, hold: Hold) -> Result<Kept, String> {
        let kept = self.now;
        match hold {
            Hold::Cut => self.now.mode = Mode::Cut,
            Hold::Paint => self.now.mode = Mode::Paint,
            Hold::Turn(axis, degrees, at) => {
                Self::place(at)?;
                if !degrees.is_finite() {
                    return Err("the turn has no value".into());
                }
                let turn = turned(axis, degrees);
                let around = DAffine3::from_mat3_translation(turn, at - turn * at);
                self.now.turn = kept.turn * around;
            }
            Hold::Motion(motion) => {
                let part = self.groups[kept.group].part;
                self.group(motion, part)?;
            }
            Hold::Blend(soft) => {
                number(soft)?;
                if soft < 0.0 || kept.blend.is_some() || kept.mode != Mode::Add {
                    return Err(
                        "`blend` takes 0 or more, and is in no other, nor a cut or paint".into(),
                    );
                }
                self.now.blend = Some((soft, self.groups[kept.group].shapes.len()));
            }
            Hold::Fine(times) => {
                let of = &self.groups[kept.group];
                if !(1..=4).contains(&times) || of.fine != 1 {
                    return Err("`fine` takes 1 to 4, and is in no other".into());
                }
                let part = of.part;
                self.group(Motion::Still, part)?;
                // Its places are those of what it is in.
                self.now.turn = kept.turn;
                let own = &mut self.groups[self.now.group];
                (own.fine, own.frame) = (times as u8, DAffine3::IDENTITY);
            }
        }
        Ok(kept)
    }

    pub fn close(&mut self, kept: Kept) {
        if let (None, Some((soft, first))) = (kept.blend, self.now.blend) {
            let all = &mut self.groups[self.now.group].shapes;
            let own = all.split_off(first);
            all.extend(Shape::flow(own, soft));
        }
        self.now = kept;
    }

    fn place(at: DVec3) -> Done {
        if at.is_finite() && at.abs().max_element() <= FAR {
            Ok(())
        } else {
            Err("a place is too far for a model".into())
        }
    }

    fn group(&mut self, motion: Motion, part: usize) -> Done {
        if self.now.blend.is_some() {
            return Err("`blend` is for shapes: put it into the part or movement".into());
        }
        let fine = self.groups[self.now.group].fine;
        if self.groups.len() >= MOST_GROUPS {
            return Err(format!(
                "a model can have {MOST_GROUPS} parts and movements"
            ));
        }
        self.groups.push(Group {
            up: self.now.group,
            frame: self.now.turn,
            motion,
            part,
            fine,
            shapes: Vec::new(),
        });
        self.now = Kept {
            group: self.groups.len() - 1,
            turn: DAffine3::IDENTITY,
            mode: Mode::Add,
            blend: None,
        };
        Ok(())
    }

    fn hang(&mut self, name: &str, pivot: DVec3, socket: bool) -> Result<usize, String> {
        Self::place(pivot)?;
        if name.is_empty() || self.parts.iter().any(|p| p.name == name) {
            return Err(format!(
                "each part and socket needs a name of its own, not `{name}`"
            ));
        }
        if self.parts.len() > MOST_GROUPS {
            return Err(format!("a model can have {MOST_GROUPS} parts and sockets"));
        }
        let group = &self.groups[self.now.group];
        // Small movements are only in the picture, and nodes could not follow them.
        if group.motion != Motion::Still {
            return Err(format!("`{name}` is in a movement: put that into the part"));
        }
        let up = group.part;
        self.parts.push(Part {
            name: name.to_owned(),
            up,
            place: self.now.turn.transform_point3(pivot) - self.parts[up].pivot,
            turn: self.now.turn.matrix3,
            socket,
            pivot,
        });
        Ok(self.parts.len() - 1)
    }

    /// A part that moves, until `close`. The pivot is given in the same places as shapes.
    pub fn part(&mut self, name: &str, pivot: DVec3) -> Result<Kept, String> {
        let kept = self.now;
        let part = self.hang(name, pivot, false)?;
        self.group(Motion::Still, part)?;
        Ok(kept)
    }

    pub fn socket(&mut self, name: &str, at: DVec3) -> Done {
        self.hang(name, at, true).map(|_| ())
    }

    /// A body that bends. Its bones become parts, which come before all other parts.
    pub fn figure(&mut self, figure: &Figure, wish: &Wish) -> Done {
        if self.parts.len() > 1 || self.now.group != 0 || self.now.turn != DAffine3::IDENTITY {
            return Err("a figure comes before all parts, and is in none and not turned".into());
        }
        let (joints, mut skin, bulk) = figure.make(wish, &self.materials)?;
        for (name, up, pivot) in joints.into_iter().skip(1) {
            Self::place(pivot)?;
            if self.parts.iter().any(|p| p.name == name) || name == "seconds" {
                return Err(format!("the figure can't have a bone called `{name}`"));
            }
            self.parts.push(Part {
                name,
                up,
                place: pivot - self.parts[up].pivot,
                turn: DMat3::IDENTITY,
                socket: false,
                pivot,
            });
        }
        let bones = self.parts.iter().map(|p| p.pivot.as_vec3());
        skin.bones = bones.enumerate().collect();
        self.skin = Some((skin, bulk));
        Ok(())
    }

    /// All voxels that are at least half full, by their lowest corners and materials, with every
    /// part where it is at rest. Where parts share one, the last counts.
    pub fn voxels(mut self) -> Result<BTreeMap<[i32; 3], String>, String> {
        if self.skin.is_some() {
            return Err("a figure can't become voxels yet".into());
        }
        let mut all = BTreeMap::new();
        for at in 0..self.groups.len() {
            let (mut frame, mut up) = (DAffine3::IDENTITY, at);
            while up != 0 {
                frame = self.groups[up].frame * frame;
                up = self.groups[up].up;
            }
            let mut shapes = std::mem::take(&mut self.groups[at].shapes);
            if frame != DAffine3::IDENTITY {
                shapes = shapes.into_iter().map(|s| s.moved(frame)).collect();
            }
            let found = mesh::voxels(&shapes, &self.materials)?;
            all.extend(found.into_iter().map(|(at, name)| (at.to_array(), name)));
        }
        Ok(all)
    }

    /// Does it stay where its part is, in the same places?
    fn is_still<'a>(&'a self, mut group: &'a Group) -> bool {
        loop {
            if group.motion != Motion::Still {
                return false;
            }
            let up = &self.groups[group.up];
            if std::ptr::eq(up, group) || up.part != group.part {
                return true;
            }
            group = up;
        }
    }

    fn is_clear(&self, group: &Group) -> bool {
        let mut all = group
            .shapes
            .iter()
            .flat_map(|s| s.picks.iter().chain([&s.m]));
        all.any(|m| self.materials.get(*m).clear > 0.0)
    }

    pub fn build(self) -> Result<Model, String> {
        finish(self.make(false))
    }

    /// The same model, made on one core with a pause at least every few milliseconds.
    pub async fn build_in_parts(self) -> Result<Model, String> {
        self.make(true).await
    }

    async fn make(mut self, parts: bool) -> Result<Model, String> {
        let mut pieces = Vec::new();
        let mut voxels = 0;
        if let Some((skin, bulk)) = self.skin.take() {
            pieces.push(Piece {
                skin: Some(Box::new(skin)),
                ..Piece::still(Vec::new(), bulk)
            });
        }
        for group in self.groups.iter().filter(|g| !g.shapes.is_empty()) {
            let times = f32::from(group.fine);
            let larger: Vec<Shape>;
            let shapes = if group.fine == 1 {
                &group.shapes
            } else {
                larger = group.shapes.iter().map(|s| s.larger(times)).collect();
                &larger
            };
            let made = mesh::build(shapes, &self.materials, &mut voxels, parts).await?;
            let (mut vertices, mut far, bulk, mut solid) = made;
            let mut bulk = bulk.smaller(times.into());
            far.iter_mut().for_each(|f| f.wide /= times);
            let mut all: Vec<_> = far.iter_mut().map(|f| &mut f.vertices).collect();
            all.push(&mut vertices);
            all.extend(solid.iter_mut());
            for v in all.iter_mut().flat_map(|own| own.iter_mut()) {
                v.position = v.position.map(|p| p / times);
            }
            // Others that always are in the same places hide some of it.
            let is_round = |g: &Group| g.fine > 1 || g.shapes.iter().any(|s| s.pick.is_some());
            let still = |g: &Group| g.part == group.part && self.is_still(g);
            if is_round(group) && still(group) {
                let solid = |g: &&Group| !std::ptr::eq(*g, group) && still(g) && !self.is_clear(g);
                let solids = self.groups.iter().filter(solid);
                let solids: Vec<_> = solids.map(|g| (&g.shapes[..], f32::from(g.fine))).collect();
                for own in &mut all {
                    mesh::bury(own, &solids).await;
                }
            }
            let mut motions = Vec::new();
            let mut at = group;
            // One that is only finer moves as what it is in.
            loop {
                if at.motion != Motion::Still {
                    motions.push((Mat4::from(at.frame.as_affine3a()), at.motion));
                } else if self.groups[at.up].part != at.part || std::ptr::eq(at, &self.groups[0]) {
                    break;
                }
                at = &self.groups[at.up];
            }
            motions.reverse();
            let pivot = self.parts[group.part].pivot.as_vec3();
            if motions.is_empty() {
                for v in all.iter_mut().flat_map(|own| own.iter_mut()) {
                    v.position = (Vec3::from(v.position) - pivot).to_array();
                }
                bulk.centre -= self.parts[group.part].pivot;
            } else {
                motions[0].0 = Mat4::from_translation(-pivot) * motions[0].0;
            }
            let solid = solid.map(|body| {
                keep_size(&mut vertices, &body);
                body.into_iter().map(|v| v.position).collect()
            });
            pieces.push(Piece {
                part: group.part,
                motions,
                reach: reach(&vertices),
                vertices,
                solid,
                far,
                bulk,
                skin: None,
            });
        }
        Ok(Model {
            parts: self.parts,
            pieces,
            voxels,
        })
    }
}

impl Model {
    /// A rigid model with only the root part, as returned by a mesh worker.
    pub fn rigid(pieces: Vec<Piece>, voxels: usize) -> Self {
        Self {
            parts: vec![Part::root()],
            pieces,
            voxels,
        }
    }

    /// Each piece as six, by where its faces look: -x, +x, -y, +y, -z and +z. For boxes that are
    /// drawn in great numbers, as each of the six gets a plain face just below its own.
    pub fn sides(mut self) -> Self {
        let split = |piece: Piece| {
            let mut sides = [const { Vec::new() }; 6];
            for face in piece.vertices.chunks(3) {
                let normal = face[0].normal;
                let axis = (0..3)
                    .max_by_key(|a| normal[*a].unsigned_abs())
                    .unwrap_or(0);
                sides[axis * 2 + usize::from(normal[axis] > 0)].extend_from_slice(face);
            }
            for (side, vertices) in sides.iter_mut().enumerate() {
                back(vertices, side / 2, side % 2 == 1);
            }
            sides.map(|vertices| Piece {
                part: piece.part,
                motions: piece.motions.clone(),
                reach: reach(&vertices),
                vertices,
                solid: None,
                far: Vec::new(),
                // It is of all sides together.
                bulk: piece.bulk,
                skin: None,
            })
        };
        self.pieces = self.pieces.into_iter().flat_map(split).collect();
        self
    }
}

/// Rounding can draw the end of a narrow part inwards. Keep the six limits of the body.
fn keep_size(drawing: &mut [Vertex], body: &[Vertex]) {
    if drawing.is_empty() || body.is_empty() {
        return;
    }
    let bounds = |vertices: &[Vertex]| {
        let start = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        vertices.iter().fold(start, |(lo, hi), v| {
            let p = Vec3::from(v.position);
            (lo.min(p), hi.max(p))
        })
    };
    let (lo, hi) = bounds(drawing);
    let (from, to) = bounds(body);
    if (lo, hi) == (from, to) {
        return;
    }
    let size = (to - from) / (hi - lo).max(Vec3::splat(f32::EPSILON));
    for v in drawing {
        v.position = (from + (Vec3::from(v.position) - lo) * size).to_array();
    }
}

fn reach(vertices: &[Vertex]) -> f32 {
    let far = vertices.iter().map(|v| Vec3::from(v.position).length());
    far.fold(0.0, f32::max)
}

/// Where large faces meet small ones, their edges round to other pixels far away, and what is
/// behind would shine through. So there is a face of one colour, half a voxel below.
fn back(vertices: &mut Vec<Vertex>, axis: usize, up: bool) {
    let Some(first) = vertices.first().copied() else {
        return;
    };
    let count = vertices.len() as u32;
    let color = std::array::from_fn(|i| {
        let sum: u32 = vertices.iter().map(|v| u32::from(v.color[i])).sum();
        (sum / count) as u8
    });
    let (mut low, mut high) = (first.position, first.position);
    for vertex in &*vertices {
        for a in 0..3 {
            low[a] = low[a].min(vertex.position[a]);
            high[a] = high[a].max(vertex.position[a]);
        }
    }
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |k: usize| {
        let mut position = low;
        position[axis] = if up {
            high[axis] - 0.5
        } else {
            low[axis] + 0.5
        };
        position[u] = if k == 1 || k == 2 { high[u] } else { low[u] };
        position[v] = if k >= 2 { high[v] } else { low[v] };
        Vertex {
            position,
            color,
            ..first
        }
    };
    let order = if up {
        [0, 1, 2, 0, 2, 3]
    } else {
        [0, 2, 1, 0, 3, 2]
    };
    vertices.extend(order.map(corner));
}

impl Piece {
    /// One of the model itself that doesn't move.
    pub fn still(vertices: Vec<Vertex>, bulk: Bulk) -> Self {
        Self {
            part: 0,
            motions: Vec::new(),
            reach: reach(&vertices),
            vertices,
            solid: None,
            far: Vec::new(),
            bulk,
            skin: None,
        }
    }

    /// The corners of its triangles, three for each. Of one that bends, as it is at rest.
    pub fn corners(&self) -> impl Iterator<Item = &Vertex> {
        let skin = self.skin.iter();
        let bent = skin.flat_map(|s| s.indices.iter().map(|i| &s.vertices[*i as usize]));
        self.vertices.iter().chain(bent)
    }

    pub fn moves(&self) -> bool {
        !self.motions.is_empty()
    }

    /// Where it is at a moment, from the pivot of its part. None while it can't be seen.
    pub fn pose(&self, seconds: f32, power: f32) -> Option<Mat4> {
        let mut all = Mat4::IDENTITY;
        for (frame, motion) in &self.motions {
            all = all * *frame * motion.at(seconds, power)?;
        }
        Some(all)
    }
}

impl Motion {
    fn at(self, t: f32, power: f32) -> Option<Mat4> {
        let around = |axis: Axis, c: Vec3, angle: f32| {
            Mat4::from_translation(c)
                * Mat4::from_axis_angle(axis.vector().as_vec3(), angle)
                * Mat4::from_translation(-c)
        };
        let off = power < 0.5;
        Some(match self {
            Self::Still => Mat4::IDENTITY,
            Self::Spin(a, c, speed) => around(a, c, t * speed * power),
            Self::Swing(a, c, far, speed) => around(a, c, (t * speed).sin() * far * power),
            Self::Bob(far, speed) => {
                Mat4::from_translation(Vec3::Y * (t * speed).sin() * far * power)
            }
            Self::Flame(..) | Self::Blink(..) if off => return None,
            Self::Flame(foot, phase) => {
                let high =
                    1.0 + 0.16 * (t * 7.0 + phase).sin() + 0.08 * (t * 13.0 + phase * 3.0).sin();
                let wide = 1.0 + 0.07 * (t * 5.0 + phase * 2.0).cos();
                Mat4::from_translation(foot)
                    * Mat4::from_scale(vec3(wide, high, wide))
                    * Mat4::from_translation(-foot)
            }
            Self::Blink(speed, phase) if (t * speed / 3.0 + phase).fract() > 0.22 => return None,
            Self::Blink(..) => Mat4::IDENTITY,
        })
    }
}
