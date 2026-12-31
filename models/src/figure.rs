//! Bodies that bend: a mesh that hangs on bones, in many shapes, with layers over it such as
//! clothes. A file has them, and here one is made of it. Nothing here knows what they look like.
//!
//! The file, all numbers with their lowest byte first: `LOHKOFIG`, the version, how many corners,
//! bones, shapes and layers there are, and how long a step of a place is. Then the bones, each with
//! its name, the bone that it hangs on and its pivot. Then for all corners of the body their
//! places, four bones and how much each holds. Then the shapes: a name, a size, how far each
//! corner goes in 127ths of that, and how far the pivots go. Then the layers. A corner of a layer
//! follows four corners of the body, is so far beside them, and has a tone of 128ths. Its
//! triangles are in groups, each with a name and a material. Last are the corners of the body
//! that it hides, a bit for each.

use std::collections::BTreeMap;

use glam::{DVec3, Vec3};
use lohko_render::mesh::Vertex;

use crate::{
    material::{Mat, Materials},
    mesh::Bulk,
};

const MAGIC: &[u8] = b"LOHKOFIG";
const VERSION: u32 = 1;
/// As many as a graphics card takes at once.
pub const MOST_BONES: usize = lohko_render::figures::MOST_BONES;
/// Farthest that a shape can be from none.
const FARTHEST: f32 = 8.0;

struct Bone {
    name: String,
    up: usize,
    pivot: Vec3,
}

struct Shape {
    size: f32,
    moves: Vec<[i8; 3]>,
    pivots: Vec<Vec3>,
}

struct Corner {
    of: [u16; 4],
    shares: [u8; 4],
    beside: Vec3,
    tone: u8,
}

struct Layer {
    corners: Vec<Corner>,
    groups: Vec<(String, Vec<[u16; 3]>)>,
    hides: Vec<u8>,
}

/// What a file has.
pub struct Figure {
    bones: Vec<Bone>,
    places: Vec<Vec3>,
    holds: Vec<([u8; 4], [u8; 4])>,
    shapes: BTreeMap<String, Shape>,
    layers: BTreeMap<String, Layer>,
}

/// How one is to be: how much of which shape, and the layers with the materials of their groups.
/// The group `main` counts for those that are not named.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    pub shapes: Vec<(String, f32)>,
    pub wears: Vec<(String, BTreeMap<String, Mat>)>,
}

/// A mesh that bends, in voxels from the foot of the model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// For each vertex four bones, and how much each holds it, 255 in all.
    pub holds: Vec<[u8; 8]>,
    /// The part of the model that each bone is, and its pivot at rest.
    pub bones: Vec<(usize, Vec3)>,
}

/// A bone of what was made: its name, the bone it hangs on, and its pivot.
pub(crate) type Joint = (String, usize, DVec3);

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let (own, rest) = self.0.split_at_checked(count).ok_or("it ends too early")?;
        self.0 = rest;
        Ok(own)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let own = self.take(N)?;
        Ok(own.try_into().expect("as many as were taken"))
    }

    fn many<const N: usize>(&mut self, count: usize) -> Result<&'a [[u8; N]], String> {
        Ok(self.take(count * N)?.as_chunks().0)
    }

    fn byte(&mut self) -> Result<usize, String> {
        Ok(self.array::<1>()?[0].into())
    }

    fn short(&mut self) -> Result<usize, String> {
        Ok(u16::from_le_bytes(self.array()?).into())
    }

    fn number(&mut self) -> Result<f32, String> {
        let n = f32::from_le_bytes(self.array()?);
        if n.abs() < 1e4 {
            Ok(n)
        } else {
            Err("a number is too large".into())
        }
    }

    fn three(&mut self) -> Result<Vec3, String> {
        Ok(Vec3::new(self.number()?, self.number()?, self.number()?))
    }

    fn text(&mut self) -> Result<String, String> {
        let long = self.byte()?;
        let text = std::str::from_utf8(self.take(long)?);
        Ok(text.map_err(|_| "a name is no text")?.to_owned())
    }

    fn places(&mut self, count: usize, step: f32) -> Result<Vec<Vec3>, String> {
        let one = |b: &[u8; 6]| {
            let n = |i: usize| f32::from(i16::from_le_bytes([b[i], b[i + 1]])) * step;
            Vec3::new(n(0), n(2), n(4))
        };
        Ok(self.many::<6>(count)?.iter().map(one).collect())
    }
}

fn four(b: &[u8; 8]) -> [u16; 4] {
    [0, 2, 4, 6].map(|i| u16::from_le_bytes([b[i], b[i + 1]]))
}

impl std::fmt::Debug for Figure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Figure({:?})", self.names())
    }
}

impl Figure {
    /// It may come from anyone, so nothing in it is taken for granted.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader(bytes);
        if r.take(MAGIC.len())? != MAGIC {
            return Err("is no figure".into());
        }
        let version = u32::from_le_bytes(r.array()?);
        if version != VERSION {
            return Err(format!("is of version {version}, and {VERSION} is known"));
        }
        let count = r.short()?;
        let [bones, shapes, layers] = [r.byte()?, r.byte()?, r.byte()?];
        let step = r.number()?;
        if count == 0 || bones == 0 || bones > MOST_BONES {
            return Err(format!("needs corners, and 1 to {MOST_BONES} bones"));
        }
        let mut own = Self {
            bones: Vec::new(),
            places: Vec::new(),
            holds: Vec::new(),
            shapes: BTreeMap::new(),
            layers: BTreeMap::new(),
        };
        for i in 0..bones {
            let bone = Bone {
                name: r.text()?,
                up: r.byte()?,
                pivot: r.three()?,
            };
            if bone.up >= i.max(1) || (i > 0 && bone.name.is_empty()) {
                return Err("each bone has a name and hangs on one before it".into());
            }
            own.bones.push(bone);
        }
        own.places = r.places(count, step)?;
        let ids = r.many::<4>(count)?;
        if ids.iter().flatten().any(|b| usize::from(*b) >= bones) {
            return Err("a corner hangs on a bone that is not there".into());
        }
        own.holds = ids.iter().copied().zip(r.many(count)?.to_vec()).collect();
        for _ in 0..shapes {
            let (name, size) = (r.text()?, r.number()?);
            let moves = r.many::<3>(count)?.iter();
            let shape = Shape {
                size,
                moves: moves.map(|m| m.map(|b| b as i8)).collect(),
                pivots: (0..bones).map(|_| r.three()).collect::<Result<_, _>>()?,
            };
            own.shapes.insert(name, shape);
        }
        for _ in 0..layers {
            let name = r.text()?;
            let names = r.byte()?;
            let names = (0..names)
                .map(|_| r.text())
                .collect::<Result<Vec<_>, _>>()?;
            let many = r.short()?;
            let of: Vec<_> = r.many::<8>(many)?.iter().map(four).collect();
            if of.iter().flatten().any(|i| usize::from(*i) >= count) {
                return Err(format!("`{name}` follows a corner that is not there"));
            }
            let shares = r.many::<4>(many)?;
            let beside = r.places(many, step)?;
            let tones = r.take(many)?;
            let corners = (0..many).map(|i| Corner {
                of: of[i],
                shares: shares[i],
                beside: beside[i],
                tone: tones[i],
            });
            let corners = corners.collect();
            let mut groups = Vec::new();
            for group in names {
                let sides = r.short()?;
                let sides = r.many::<6>(sides)?.iter();
                let side = |b: &[u8; 6]| [0, 2, 4].map(|i| u16::from_le_bytes([b[i], b[i + 1]]));
                let sides: Vec<_> = sides.map(side).collect();
                if sides.iter().flatten().any(|i| usize::from(*i) >= many) {
                    return Err(format!("`{name}` has a side without corners"));
                }
                groups.push((group, sides));
            }
            let hides = r.take(count.div_ceil(8))?.to_vec();
            let layer = Layer {
                corners,
                groups,
                hides,
            };
            own.layers.insert(name, layer);
        }
        if !r.0.is_empty() {
            return Err("has more than it says".into());
        }
        Ok(own)
    }

    /// The names of all shapes and of all layers.
    pub fn names(&self) -> [Vec<&str>; 2] {
        let shapes = self.shapes.keys().map(String::as_str);
        [
            shapes.collect(),
            self.layers.keys().map(String::as_str).collect(),
        ]
    }

    /// One of these bodies, with its lowest corner at height 0.
    pub(crate) fn make(
        &self,
        wish: &Wish,
        materials: &Materials,
    ) -> Result<(Vec<Joint>, Skin, Bulk), String> {
        let mut places = self.places.clone();
        let mut pivots: Vec<Vec3> = self.bones.iter().map(|b| b.pivot).collect();
        for (name, much) in &wish.shapes {
            let shape = self.shapes.get(name);
            let shape = shape.ok_or_else(|| format!("the figure has no shape `{name}`"))?;
            if much.is_nan() || much.abs() > FARTHEST {
                return Err(format!(
                    "shape `{name}` can be up to {FARTHEST}, not {much}"
                ));
            }
            let size = shape.size * much;
            for (at, by) in places.iter_mut().zip(&shape.moves) {
                *at += Vec3::from(by.map(f32::from)) * size;
            }
            for (at, by) in pivots.iter_mut().zip(&shape.pivots) {
                *at += *by * *much;
            }
        }
        let mut hidden = vec![0u8; self.places.len().div_ceil(8)];
        let mut worn = Vec::new();
        for (name, groups) in &wish.wears {
            let layer = self.layers.get(name);
            let layer = layer.ok_or_else(|| format!("the figure has no layer `{name}`"))?;
            hidden
                .iter_mut()
                .zip(&layer.hides)
                .for_each(|(a, b)| *a |= b);
            worn.push((name, layer, groups));
        }
        let is_hidden = |i: u16| hidden[usize::from(i / 8)] >> (i % 8) & 1 == 1;
        let mut skin = Skin::default();
        let mut bulk = Bulk::default();
        for (name, layer, materials_of) in worn {
            // What stands beside the body is there for its own sake, and is not hidden.
            let under = |c: &Corner| {
                let mut of = c.of.iter().zip(c.shares).filter(|(_, share)| *share > 0);
                c.beside.length_squared() < 1e-4 && of.all(|(i, _)| is_hidden(*i))
            };
            let under: Vec<bool> = layer.corners.iter().map(under).collect();
            let at = |c: &Corner| {
                let of = c.of.iter().zip(c.shares);
                let sum = of.fold(Vec3::ZERO, |sum, (i, share)| {
                    sum + places[usize::from(*i)] * f32::from(share)
                });
                sum / 255.0 + c.beside
            };
            let own: Vec<Vec3> = layer.corners.iter().map(at).collect();
            let mut normals = vec![Vec3::ZERO; own.len()];
            let place = |i: u16| own[usize::from(i)];
            for [a, b, c] in layer.groups.iter().flat_map(|(_, sides)| sides) {
                let out = (place(*b) - place(*a)).cross(place(*c) - place(*a));
                for i in [a, b, c] {
                    normals[usize::from(*i)] += out;
                }
            }
            // The body itself has a weight, and what it wears adds little.
            if bulk.weight == 0.0 {
                let sides = layer.groups.iter().flat_map(|(_, sides)| sides);
                let sides = sides.map(|side| side.map(|i| place(i).as_dvec3()));
                bulk = solid(sides);
            }
            for (group, sides) in &layer.groups {
                let found = materials_of.get(group).or_else(|| materials_of.get("main"));
                let m = *found.ok_or_else(|| {
                    format!("`{name}` needs a material for `{group}`, or for `main`")
                })?;
                let [_, [r, g, b, alpha], ..] = materials.colours(m);
                let mut known = vec![u32::MAX; own.len()];
                for side in sides {
                    if side.iter().all(|i| under[usize::from(*i)]) {
                        continue;
                    }
                    for &i in side {
                        let i = usize::from(i);
                        if known[i] == u32::MAX {
                            known[i] = skin.vertices.len() as u32;
                            let corner = &layer.corners[i];
                            let tone =
                                |c: u8| (u32::from(c) * u32::from(corner.tone) / 128).min(255);
                            let [x, y, z] = (normals[i].normalize_or_zero() * 127.0)
                                .to_array()
                                .map(|v| v.round() as i8);
                            skin.vertices.push(Vertex {
                                position: own[i].to_array(),
                                normal: [x, y, z, 0],
                                color: [tone(r) as u8, tone(g) as u8, tone(b) as u8, alpha],
                            });
                            skin.holds.push(self.holds_of(corner));
                        }
                        skin.indices.push(known[i]);
                    }
                }
            }
        }
        let low = skin.vertices.iter().map(|v| v.position[1]);
        let low = low.fold(f32::MAX, f32::min);
        let low = if low == f32::MAX { 0.0 } else { low };
        skin.vertices.iter_mut().for_each(|v| v.position[1] -= low);
        bulk.centre.y -= f64::from(low);
        pivots.iter_mut().skip(1).for_each(|p| p.y -= low);
        let joints = self.bones.iter().zip(&pivots);
        let joints = joints.map(|(b, p)| (b.name.clone(), b.up, p.as_dvec3()));
        Ok((joints.collect(), skin, bulk))
    }

    /// Four bones for a corner of a layer: those that hold most of the corners that it follows.
    fn holds_of(&self, corner: &Corner) -> [u8; 8] {
        let mut sums = [0u32; MOST_BONES];
        for (i, share) in corner.of.iter().zip(corner.shares) {
            let (bones, holds) = self.holds[usize::from(*i)];
            for (bone, hold) in bones.into_iter().zip(holds) {
                sums[usize::from(bone)] += u32::from(hold) * u32::from(share);
            }
        }
        let mut order: [u8; MOST_BONES] = std::array::from_fn(|i| i as u8);
        order.sort_by_key(|i| std::cmp::Reverse(sums[usize::from(*i)]));
        let first = [order[0], order[1], order[2], order[3]];
        let all: u32 = first.iter().map(|i| sums[usize::from(*i)]).sum();
        let mut holds = first.map(|i| (sums[usize::from(i)] * 255 / all.max(1)) as u8);
        holds[0] = 255 - holds[1] - holds[2] - holds[3];
        let [a, b, c, d] = first;
        let [e, f, g, h] = holds;
        [a, b, c, d, e, f, g, h]
    }
}

/// How much is within these sides, as heavy as water, which a body nearly is.
fn solid(sides: impl Iterator<Item = [DVec3; 3]>) -> Bulk {
    let (mut six, mut first) = (0.0, DVec3::ZERO);
    let (mut low, mut high) = (DVec3::splat(1e9), DVec3::splat(-1e9));
    for [a, b, c] in sides {
        let part = a.dot(b.cross(c));
        six += part;
        first += (a + b + c) * part / 4.0;
        low = low.min(a).min(b).min(c);
        high = high.max(a).max(b).max(c);
    }
    if six <= 0.0 {
        return Bulk::default();
    }
    let volume = six / 6.0;
    let weight = volume * 1000.0 / 32f64.powi(3);
    // As a box of that size would have it.
    let [x, y, z] = ((high - low).powf(2.0) * weight / 12.0).to_array();
    Bulk {
        volume,
        weight,
        centre: first / six,
        squares: [x, y, z, 0.0, 0.0, 0.0],
        ..Bulk::default()
    }
}

/// 0 to 1, the same for the same seed and word, and another one for any other.
pub fn chance(seed: u64, word: &str) -> f64 {
    let mut h = 0xcbf2_9ce4_8422_2325;
    for b in seed.to_le_bytes().iter().chain(word.as_bytes()) {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    for by in [0xbf58_476d_1ce4_e5b9, 0x94d0_49bb_1331_11eb] {
        h = (h ^ h >> 30).wrapping_mul(by);
    }
    ((h ^ h >> 31) >> 11) as f64 / (1u64 << 53) as f64
}
