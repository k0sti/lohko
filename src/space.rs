//! Octrees in metres: a world whose root can grow, and objects that stand in it
//! at any place, turn and scale.
//!
//! Cells have levels: one of level `n` is `2^n` metres wide, and level 0 is the
//! block of 1 m.

use crate::{Address, Broken, Hit, Id, Link, MOST, Names, Octree, Paste, Ray, pack::Bytes};

const MAGIC: &[u8; 5] = b"LOHW\x01";
/// Units are counted up to `2^FAR` from the origin.
const FAR: u8 = 60;

/// `2^level`.
fn metres(level: i8) -> f64 {
    f64::from_bits(((1023 + level as i64) as u64) << 52)
}

/// Where a root cube is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Level of the root.
    root: i8,
    /// Level of the unit: positions are whole numbers of these.
    unit: i8,
    /// Lowest corner of the root, in units.
    corner: [i64; 3],
}

impl Frame {
    /// None if the root is smaller than the unit, or over `2^60` units wide,
    /// or if the corner is over `2^60` units away.
    pub fn new(root: i8, unit: i8, corner: [i64; 3]) -> Option<Self> {
        let fits = (0..=MOST as i16).contains(&(root as i16 - unit as i16));
        let near = corner.iter().all(|v| v.unsigned_abs() <= 1 << FAR);
        (fits && near).then_some(Self { root, unit, corner })
    }

    /// With the origin in the middle.
    pub fn centred(root: i8, unit: i8) -> Option<Self> {
        let depth = Self::new(root, unit, [0; 3])?.depth();
        Self::new(root, unit, [-((1i64 << depth) / 2); 3])
    }

    pub fn root(&self) -> i8 {
        self.root
    }

    pub fn unit(&self) -> i8 {
        self.unit
    }

    pub fn corner(&self) -> [i64; 3] {
        self.corner
    }

    /// Halvings from the root to a unit.
    pub fn depth(&self) -> u8 {
        (self.root as i16 - self.unit as i16) as u8
    }

    /// The unit that holds a point, given in metres.
    pub fn at(&self, point: [f64; 3]) -> [i64; 3] {
        point.map(|v| (v / metres(self.unit)).floor() as i64)
    }

    /// The cell of a level that holds a unit. None outside the root, or if the
    /// level is not between the unit's and the root's.
    pub fn address(&self, at: [i64; 3], level: i8) -> Option<Address> {
        if level < self.unit || level > self.root {
            return None;
        }
        let up = (level as i16 - self.unit as i16) as u8;
        let mut grid = [0; 3];
        for a in 0..3 {
            grid[a] = u64::try_from(at[a].checked_sub(self.corner[a])?).ok()? >> up;
        }
        Address::from_grid(grid, self.depth() - up)
    }

    /// Lowest corner and size of a cell, in metres.
    pub fn place(&self, address: &Address) -> ([f64; 3], f64) {
        let unit = metres(self.unit);
        let mut corner = self.corner.map(|v| v as f64 * unit);
        let mut size = metres(self.root);
        for octant in address.octants() {
            size /= 2.0;
            for (a, v) in corner.iter_mut().enumerate() {
                *v += (octant >> a & 1) as f64 * size;
            }
        }
        (corner, size)
    }
}

/// An octree's root with its place. The octree holds the nodes, also those of
/// earlier states and of other worlds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct World {
    pub frame: Frame,
    pub root: Link,
}

impl World {
    pub fn new(frame: Frame) -> Self {
        Self {
            frame,
            root: Link::EMPTY,
        }
    }

    /// Doubles the root until it holds the units from `low` up to but not
    /// including `high`. False, and nothing changes, if it would be too large.
    pub fn grow(&mut self, tree: &mut Octree, low: [i64; 3], high: [i64; 3]) -> bool {
        let mut new = *self;
        loop {
            let (corner, size) = (new.frame.corner, 1i64 << new.frame.depth());
            let under = [0, 1, 2].map(|a| low[a] < corner[a]);
            let inside = (0..3).all(|a| high[a] <= corner[a] + size);
            if inside && under == [false; 3] {
                *self = new;
                return true;
            }
            let corner = [0, 1, 2].map(|a| corner[a] - if under[a] { size } else { 0 });
            let Some(root) = new.frame.root.checked_add(1) else {
                return false;
            };
            let Some(frame) = Frame::new(root, new.frame.unit, corner) else {
                return false;
            };
            let octant = (0..3).map(|a| (under[a] as usize) << a).sum::<usize>();
            let mut children = [Link::EMPTY; 8];
            children[octant] = new.root;
            new = Self {
                frame,
                root: tree.branch(children),
            };
        }
    }

    /// Smaller units, for finer edits. Nothing moves. False, and nothing
    /// changes, if there would be too many of them.
    pub fn refine(&mut self, unit: i8) -> bool {
        let finer = self.frame.unit as i16 - unit as i16;
        if finer <= 0 {
            return true;
        }
        if finer > MOST as i16 {
            return false;
        }
        let corner = self.frame.corner.map(|v| (v as i128) << finer);
        if corner.iter().any(|v| v.unsigned_abs() > 1 << FAR) {
            return false;
        }
        match Frame::new(self.frame.root, unit, corner.map(|v| v as i64)) {
            Some(frame) => {
                self.frame = frame;
                true
            }
            None => false,
        }
    }

    /// A copy of a node as a cube of `level`, its lowest corner at `at`, which
    /// counts cells of level `grid`. The root grows and the unit shrinks as
    /// needed. False, and nothing changes, if that is not possible.
    pub fn paste(
        &mut self,
        tree: &mut Octree,
        link: Link,
        level: i8,
        grid: i8,
        at: [i64; 3],
        how: Paste,
    ) -> bool {
        let mut new = *self;
        if !new.refine(level.min(grid)) {
            return false;
        }
        let unit = new.frame.unit as i16;
        let (size, up) = (level as i16 - unit, grid as i16 - unit);
        if size > MOST as i16 || up > MOST as i16 {
            return false;
        }
        let low = at.map(|v| (v as i128) << up);
        if low.iter().any(|v| v.unsigned_abs() > 1 << FAR) {
            return false;
        }
        let low = low.map(|v| v as i64);
        if !new.grow(tree, low, low.map(|v| v + (1 << size))) {
            return false;
        }
        let at = [0, 1, 2].map(|a| low[a] - new.frame.corner[a]);
        let depth = new.frame.depth();
        match tree.paste(new.root, depth, link, size as u8, at, how) {
            Some(root) => {
                new.root = root;
                *self = new;
                true
            }
            None => false,
        }
    }

    /// Every unit from `low` up to but not including `high` becomes `with`. The
    /// root grows as needed. False, and nothing changes, if it cannot.
    pub fn fill(&mut self, tree: &mut Octree, low: [i64; 3], high: [i64; 3], with: Link) -> bool {
        if !self.grow(tree, low, high) {
            return false;
        }
        let corner = self.frame.corner;
        let [low, high] = [low, high].map(|p| [0, 1, 2].map(|a| p[a] - corner[a]));
        let root = tree.fill_box(self.root, self.frame.depth(), low, high, with);
        self.root = root.expect("frames are not too deep");
        true
    }

    /// All that is solid from `low` up to but not including `high` becomes of
    /// `material`.
    pub fn paint(&mut self, tree: &mut Octree, low: [i64; 3], high: [i64; 3], material: u16) {
        let corner = self.frame.corner;
        let [low, high] = [low, high].map(|p| [0, 1, 2].map(|a| p[a].saturating_sub(corner[a])));
        let root = tree.paint_box(self.root, self.frame.depth(), low, high, material);
        self.root = root.expect("frames are not too deep");
    }

    /// What a ray in metres meets first, down to cells of `level`.
    pub fn cast(&self, tree: &mut Octree, ray: Ray, level: i8) -> Option<Hit> {
        let (corner, size) = self.frame.place(&Address::root());
        let levels = (self.frame.root as i16 - level as i16).clamp(0, 64) as u8;
        let ray = Ray {
            origin: [0, 1, 2].map(|a| (ray.origin[a] - corner[a]) / size),
            direction: ray.direction.map(|d| d / size),
        };
        tree.cast(self.root, ray, levels)
    }

    /// Forget every node that is not in these worlds and models.
    pub fn sweep(tree: &mut Octree, worlds: &mut [World], models: &mut [Model]) {
        let limbs = models.iter_mut().flat_map(|m| &mut m.limbs);
        let mut links: Vec<&mut Link> = worlds.iter_mut().map(|w| &mut w.root).collect();
        links.extend(limbs.map(|l| &mut l.link));
        let mut roots: Vec<Link> = links.iter().map(|l| **l).collect();
        tree.sweep(&mut roots);
        for (link, root) in links.into_iter().zip(roots) {
            *link = root;
        }
    }

    /// As [`Octree::save`], with the frame.
    pub fn save(
        &self,
        tree: &Octree,
        levels: usize,
        names: &mut Names,
        hash: &dyn Fn(&[u8]) -> Id,
    ) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend([self.frame.root as u8, self.frame.unit as u8]);
        let corner = self.frame.corner.iter();
        corner.for_each(|v| out.extend(v.to_le_bytes()));
        out.extend(tree.save(&[self.root], levels, names, hash));
        out
    }

    pub fn load(tree: &mut Octree, world: &[u8]) -> Result<Self, Broken> {
        let mut bytes = Bytes(world);
        if bytes.take()? != *MAGIC {
            return Err(Broken);
        }
        let [root, unit] = bytes.take()?.map(|v: u8| v as i8);
        let mut corner = [0; 3];
        for v in &mut corner {
            *v = i64::from_le_bytes(bytes.take()?);
        }
        let frame = Frame::new(root, unit, corner).ok_or(Broken)?;
        match tree.load(bytes.0)?[..] {
            [root] => Ok(Self { frame, root }),
            _ => Err(Broken),
        }
    }
}

type Vector = [f64; 3];
/// x, y, z, w, of length 1.
type Quaternion = [f64; 4];

fn rotated([x, y, z, w]: Quaternion, v: Vector) -> Vector {
    let cross = |a: Vector, b: Vector| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let twice = cross([x, y, z], v).map(|c| c * 2.0);
    let more = cross([x, y, z], twice);
    [0, 1, 2].map(|a| v[a] + w * twice[a] + more[a])
}

/// First scaled, then turned, then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: Vector,
    /// x, y, z, w, of length 1.
    pub rotation: Quaternion,
    pub scale: f64,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
        }
    }
}

impl Pose {
    pub fn point(&self, p: Vector) -> Vector {
        let turned = rotated(self.rotation, p.map(|v| v * self.scale));
        [0, 1, 2].map(|a| turned[a] + self.position[a])
    }

    /// First `inner`, then this.
    pub fn after(&self, inner: &Self) -> Self {
        let ([ax, ay, az, aw], [bx, by, bz, bw]) = (self.rotation, inner.rotation);
        Self {
            position: self.point(inner.position),
            rotation: [
                aw * bx + ax * bw + ay * bz - az * by,
                aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw,
                aw * bw - ax * bx - ay * by - az * bz,
            ],
            scale: self.scale * inner.scale,
        }
    }

    /// The same ray seen from inside. Distances stay the same.
    fn inside(&self, ray: Ray) -> Ray {
        let [x, y, z, w] = self.rotation;
        let back = |v: Vector| rotated([-x, -y, -z, w], v).map(|v| v / self.scale);
        Ray {
            origin: back([0, 1, 2].map(|a| ray.origin[a] - self.position[a])),
            direction: back(ray.direction),
        }
    }
}

/// A rigid part of a model: a node as a cube, which turns around its pivot.
#[derive(Clone, Debug, PartialEq)]
pub struct Limb {
    pub name: String,
    /// Moves with this one, which comes before it.
    pub parent: Option<usize>,
    pub link: Link,
    pub level: i8,
    /// Lowest corner of the cube, in metres from the model's origin.
    pub corner: [f64; 3],
    /// In metres from the model's origin.
    pub pivot: [f64; 3],
}

/// A thing made of nodes that can stand anywhere, many times.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    limbs: Vec<Limb>,
}

/// A model in the world.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance {
    /// Index in the caller's list of models.
    pub model: usize,
    pub pose: Pose,
    /// How each limb is turned around its pivot, as [`Pose::rotation`]. Those
    /// left out are not.
    pub joints: Vec<[f64; 4]>,
}

impl Model {
    /// None if a parent does not come before its limb.
    pub fn new(limbs: Vec<Limb>) -> Option<Self> {
        let fine = |(i, l): (usize, &Limb)| l.parent.is_none_or(|p| p < i);
        limbs.iter().enumerate().all(fine).then_some(Self { limbs })
    }

    pub fn limbs(&self) -> &[Limb] {
        &self.limbs
    }

    /// Replace the octree at a limb without moving the rig or reallocating it.
    pub fn set_link(&mut self, limb: usize, link: Link) {
        self.limbs[limb].link = link;
    }

    /// Where each limb's cube is, as the pose of one that spans 0 to 1.
    pub fn poses(&self, instance: &Instance) -> Vec<Pose> {
        let mut moved: Vec<Pose> = Vec::with_capacity(self.limbs.len());
        for (i, limb) in self.limbs.iter().enumerate() {
            let rotation = instance.joints.get(i).copied();
            let rotation = rotation.unwrap_or(Pose::default().rotation);
            let turned = rotated(rotation, limb.pivot);
            let joint = Pose {
                position: [0, 1, 2].map(|a| limb.pivot[a] - turned[a]),
                rotation,
                scale: 1.0,
            };
            let parent = limb.parent.map_or(&instance.pose, |p| &moved[p]);
            moved.push(parent.after(&joint));
        }
        let cube = |limb: &Limb| Pose {
            position: limb.corner,
            scale: metres(limb.level),
            ..Pose::default()
        };
        let limbs = self.limbs.iter().zip(moved);
        limbs.map(|(l, pose)| pose.after(&cube(l))).collect()
    }

    /// The limb a ray in metres meets first, and where, down to cells of
    /// `level` as if the instance were not scaled. The normal is the world's.
    pub fn cast(
        &self,
        tree: &mut Octree,
        instance: &Instance,
        ray: Ray,
        level: i8,
    ) -> Option<(usize, Hit)> {
        let mut first: Option<(usize, Hit)> = None;
        for (i, pose) in self.poses(instance).iter().enumerate() {
            let limb = &self.limbs[i];
            let levels = (limb.level as i16 - level as i16).clamp(0, 64) as u8;
            let Some(mut hit) = tree.cast(limb.link, pose.inside(ray), levels) else {
                continue;
            };
            if first.as_ref().is_none_or(|f| hit.distance < f.1.distance) {
                hit.normal = hit.normal.map(|n| rotated(pose.rotation, n));
                first = Some((i, hit));
            }
        }
        first
    }
}
