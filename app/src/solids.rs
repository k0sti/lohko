//! What is solid of a node: the shape of its model, its blocks, or a ball, a box or a capsule. And
//! how heavy that is.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use glam::{DMat3, DQuat, DVec3, Vec3};
use holodeck_vehicle::CarParams;
use rapier3d::{
    math::{IVector, Pose, Rotation, Vector},
    prelude::*,
};

use crate::{
    bends::{self, Bends},
    blocks::Blocks,
    cells::State,
    components,
    grid::Corner,
    host::World,
    models::{Made, Models, VOXELS},
    place::Frame,
    tree::Id,
    value::Value,
};

/// Blocks become solid in cubes of this many voxels, which is the size of the largest block.
pub(crate) const CHUNK: u8 = 8;
/// Of one size in such a cube. If there are more, what is all the same counts as larger ones.
const MOST_CUBES: usize = 40_000;

/// The weight of something and how it is spread, from the place of its body.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Heft {
    pub weight: f64,
    centre: DVec3,
    /// The sum of weight times the products of how far it is from the centre.
    spread: DMat3,
}

impl Default for Heft {
    fn default() -> Self {
        Self {
            weight: 0.0,
            centre: DVec3::ZERO,
            spread: DMat3::ZERO,
        }
    }
}

fn product(a: DVec3) -> DMat3 {
    DMat3::from_cols(a * a.x, a * a.y, a * a.z)
}

impl Heft {
    pub fn new(weight: f64, squares: DVec3) -> Self {
        Self {
            weight,
            centre: DVec3::ZERO,
            spread: DMat3::from_diagonal(squares * weight),
        }
    }

    fn cuboid(weight: f64, size: DVec3) -> Self {
        Self::new(weight, size * size / 12.0)
    }

    fn moved(self, turn: DMat3, by: DVec3) -> Self {
        Self {
            weight: self.weight,
            centre: turn * self.centre + by,
            spread: turn * self.spread * turn.transpose(),
        }
    }

    pub fn at(self, frame: &Frame) -> Self {
        self.moved(matrix(frame), frame.at.into())
    }

    /// As that frame has it: the opposite of `at`.
    pub fn from(self, frame: &Frame) -> Self {
        let back = matrix(frame).transpose();
        self.moved(back, -(back * DVec3::from(frame.at)))
    }

    pub fn and(self, other: Self) -> Self {
        let weight = self.weight + other.weight;
        if weight <= 0.0 {
            return self;
        }
        let centre = (self.centre * self.weight + other.centre * other.weight) / weight;
        let from = |one: &Self| one.spread + product(one.centre - centre) * one.weight;
        Self {
            weight,
            centre,
            spread: from(&self) + from(&other),
        }
    }

    /// As Rapier wants it, with another weight if one is given.
    pub fn properties(&self, weight: Option<f64>) -> MassProperties {
        let more = weight.map_or(1.0, |w| w / self.weight);
        let (axes, squares) = principal(self.spread);
        // Around an axis counts what is far from it along the other two. Nothing is thinner than
        // a centimetre, or it would spin without end.
        let weight = self.weight * more;
        let least = weight * 1e-4;
        let s = (squares * more).max(DVec3::splat(least));
        let around = DVec3::new(s.y + s.z, s.z + s.x, s.x + s.y);
        let turn = DQuat::from_mat3(&axes).normalize().to_array();
        MassProperties::with_principal_inertia_frame(
            vector(self.centre),
            weight as f32,
            vector(around),
            Rotation::from_array(turn.map(|v| v as f32)),
        )
    }
}

/// The axes of a symmetric matrix, and its values along them. By Jacobi, with nothing but roots, so
/// it is the same on every machine.
fn principal(mut m: DMat3) -> (DMat3, DVec3) {
    let mut axes = DMat3::IDENTITY;
    for _ in 0..12 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            let off = m.col(q)[p];
            if off.abs() <= 1e-15 * (m.col(p)[p].abs() + m.col(q)[q].abs()) {
                continue;
            }
            let theta = (m.col(q)[q] - m.col(p)[p]) / (2.0 * off);
            let sign = if theta < 0.0 { -1.0 } else { 1.0 };
            let t = sign / (theta.abs() + (theta * theta + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            let mut turn = DMat3::IDENTITY;
            turn.col_mut(p)[p] = c;
            turn.col_mut(q)[q] = c;
            turn.col_mut(q)[p] = s;
            turn.col_mut(p)[q] = -s;
            m = turn.transpose() * m * turn;
            axes *= turn;
        }
    }
    (axes, DVec3::new(m.x_axis.x, m.y_axis.y, m.z_axis.z))
}

/// Something without hollows, to see how much of it is in a liquid: from the solid's own place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lump {
    pub at: Vec3,
    pub half: Vec3,
    /// In cubic metres.
    pub volume: f32,
}

pub(crate) struct Solid {
    pub shape: SharedShape,
    /// Where it is from the body, without a scale.
    pub at: Frame,
    /// From the body too.
    pub heft: Heft,
    pub grip: f32,
    pub bounce: f32,
    pub lumps: Vec<Lump>,
}

pub(crate) fn vector(v: impl Into<[f64; 3]>) -> Vector {
    Vector::from_array(v.into().map(|v| v as f32))
}

/// Of a turn, by its columns.
pub(crate) fn matrix(frame: &Frame) -> DMat3 {
    DMat3::from_cols_array_2d(&frame.turn).transpose()
}

pub(crate) fn pose(frame: &Frame) -> Pose {
    let turn = DQuat::from_mat3(&matrix(frame)).normalize().to_array();
    let turn = Rotation::from_array(turn.map(|v| v as f32));
    Pose::from_parts(vector(frame.at), turn)
}

pub(crate) fn frame(pose: &Pose) -> Frame {
    let turn = DQuat::from_array(pose.rotation.to_array().map(f64::from)).normalize();
    Frame {
        at: pose.translation.to_array().map(f64::from),
        turn: DMat3::from_quat(turn).transpose().to_cols_array_2d(),
        scale: 1.0,
    }
}

/// Eight lumps for what fills about `part` of a box.
fn lumps(low: Vec3, high: Vec3, volume: f32) -> Vec<Lump> {
    let half = (high - low) / 4.0;
    let of = |i: i32| {
        let side = Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32);
        Lump {
            at: low + half * (side * 2.0 + 1.0),
            half,
            volume: volume / 8.0,
        }
    };
    (0..8).map(of).collect()
}

/// The shape that `shape.form` and `shape.size` name, `at` the node.
pub(crate) fn plain(world: &World, id: Id, form: &str, at: Frame) -> Result<Solid, String> {
    let size = world.tree.get(id, "shape.size");
    let size = size.and_then(components::sizes).unwrap_or_default();
    let s = at.scale;
    let name = world.tree.get(id, "model.material").and_then(Value::text);
    let material = world.models.material(name);
    let weight = f64::from(material.weight);
    let (shape, heft, middle, half, volume) = match (form, size.as_slice()) {
        ("ball", [r]) => {
            let r = r * s;
            let volume = 4.0 / 3.0 * std::f64::consts::PI * r * r * r;
            let heft = Heft::new(volume * weight, DVec3::splat(r * r / 5.0));
            let shape = SharedShape::ball(r as f32);
            (shape, heft, DVec3::ZERO, DVec3::splat(r), volume)
        }
        ("box", [x, y, z]) => {
            let size = DVec3::new(*x, *y, *z) * s;
            let volume = size.x * size.y * size.z;
            let half = size / 2.0;
            let shape = SharedShape::cuboid(half.x as f32, half.y as f32, half.z as f32);
            let heft = Heft::cuboid(volume * weight, size);
            (shape, heft, DVec3::Y * half.y, half, volume)
        }
        ("capsule", [r, high]) => {
            if *high < r * 2.0 {
                return Err("a capsule is at least as high as it is wide".into());
            }
            let (r, long) = (r * s, (high - r * 2.0) * s);
            let pi = std::f64::consts::PI;
            let (rod, ends) = (pi * r * r * long, 4.0 / 3.0 * pi * r * r * r);
            let aside = rod * r * r / 4.0 + ends * r * r / 5.0;
            // Each end is half a ball, whose middle of weight is 3/8 out.
            let out = long / 2.0 + r * 3.0 / 8.0;
            let end = ends * (r * r * (1.0 / 5.0 - 9.0 / 64.0) + out * out);
            let up = rod * long * long / 12.0 + end;
            let volume = rod + ends;
            let squares = DVec3::new(aside, up, aside) / volume;
            let half = DVec3::new(r, r + long / 2.0, r);
            let shape = SharedShape::capsule_y((long / 2.0) as f32, r as f32);
            let heft = Heft::new(volume * weight, squares);
            (shape, heft, DVec3::Y * half.y, half, volume)
        }
        ("ball", _) => return Err("a ball needs `shape.size`, its radius".into()),
        ("box", _) => return Err("a box needs `shape.size`, three numbers".into()),
        _ => return Err("a capsule needs `shape.size`: its radius and its height".into()),
    };
    let at = Frame {
        at: (DVec3::from(at.at) + matrix(&at) * middle).to_array(),
        scale: 1.0,
        ..at
    };
    Ok(Solid {
        shape,
        heft: heft.at(&at),
        at,
        grip: material.grip,
        bounce: material.bounce,
        lumps: lumps(-half.as_vec3(), half.as_vec3(), volume as f32),
    })
}

/// The body of a car, without its wheels. The node is on the ground under its middle.
pub(crate) fn car(sheet: &CarParams, at: Frame) -> Solid {
    let [w, h, l] = sheet.chassis.body_size_m;
    let half = Vec3::new(w, h, l) / 2.0;
    let middle = DVec3::Y * f64::from(sheet.chassis.body_bottom_clearance_m + half.y);
    let at = Frame {
        at: (DVec3::from(at.at) + matrix(&at) * middle).to_array(),
        scale: 1.0,
        ..at
    };
    Solid {
        shape: SharedShape::cuboid(half.x, half.y, half.z),
        // What it weighs is in its sheet.
        heft: Heft::cuboid(sheet.chassis.mass_kg.into(), half.as_dvec3() * 2.0).at(&at),
        at,
        // Metal that slides, and no rubber.
        grip: 0.4,
        bounce: 0.0,
        lumps: lumps(-half, half, w * h * l),
    }
}

/// From the voxels of a model, whose front is +Z, to metres.
fn out(p: DVec3, scale: f64) -> DVec3 {
    p * DVec3::new(-1.0, 1.0, -1.0) * scale / VOXELS
}

/// A part of a model, the bits of its scale, and whether it is exact.
type Shape = (usize, u64, bool);

/// What was made solid of a model, so that many nodes with the same one share it.
#[derive(Default)]
pub(crate) struct Shapes {
    made: RefCell<HashMap<Shape, Rc<Vec<Stiff>>>>,
    /// Those that are being made in parts.
    begun: RefCell<HashMap<Shape, Begun>>,
}

/// A script can turn a scale all the time, and none of these should stay then.
const MOST_SHAPES: usize = 64;
/// A surface of more triangles becomes several, as one of 200,000 takes a quarter of a second in a
/// browser. The triangles stay the same.
const AT_ONCE: usize = 8000;

/// One stiff piece of a model, from the place of its part.
struct Stiff {
    shape: SharedShape,
    heft: Heft,
    lumps: Vec<Lump>,
}

/// One whose shape isn't made yet: the corners of its triangles.
struct Rough {
    points: Vec<DVec3>,
    heft: Heft,
    lumps: Vec<Lump>,
}

struct Begun {
    all: Vec<Stiff>,
    /// The last one is next.
    left: Vec<Rough>,
}

impl Begun {
    fn new(made: &Made, part: usize, scale: f64, exact: bool) -> Self {
        let mut left = rough(made, part, scale, exact);
        left.reverse();
        let all = Vec::with_capacity(left.len());
        Self { all, left }
    }

    /// Makes one more.
    fn next(&mut self, exact: bool) {
        if let Some(one) = self.left.pop() {
            let (low, high) = ends(&one.points);
            self.all.push(Stiff {
                shape: if exact {
                    surface(&one.points)
                } else {
                    hull(&one.points, low, high)
                },
                heft: one.heft,
                lumps: one.lumps,
            });
        }
    }
}

/// The lowest and the highest corner around some.
fn ends(points: &[DVec3]) -> (DVec3, DVec3) {
    let first = points.first().copied().unwrap_or_default();
    let low = points.iter().fold(first, |a, p| a.min(*p));
    let high = points.iter().fold(first, |a, p| a.max(*p));
    (low, high)
}

/// Goes on with what [`model`] would make at once, as long as there is `time`. True if it is there.
pub(crate) fn go_on(
    made: &Made,
    (part, scale, exact): (usize, f64, bool),
    time: impl Fn() -> bool,
) -> bool {
    let key = (part, scale.to_bits(), exact);
    if made.shapes.made.borrow().contains_key(&key) {
        return true;
    }
    let mut begun = made.shapes.begun.borrow_mut();
    if begun.len() >= MOST_SHAPES && !begun.contains_key(&key) {
        begun.clear();
    }
    let own = begun.entry(key);
    let own = own.or_insert_with(|| Begun::new(made, part, scale, exact));
    while !own.left.is_empty() {
        if !time() {
            return false;
        }
        own.next(exact);
    }
    let all = begun.remove(&key).map(|b| b.all).unwrap_or_default();
    let mut shapes = made.shapes.made.borrow_mut();
    if shapes.len() >= MOST_SHAPES {
        shapes.clear();
    }
    shapes.insert(key, Rc::new(all));
    true
}

/// Every stiff piece of a part of a model. Exact if `exact`, else each a hull.
pub(crate) fn model(
    made: &Made,
    part: usize,
    at: Frame,
    touch: [f32; 2],
    exact: bool,
) -> Vec<Solid> {
    go_on(made, (part, at.scale, exact), || true);
    let all = made.shapes.made.borrow();
    let all = all.get(&(part, at.scale.to_bits(), exact));
    let place = Frame { scale: 1.0, ..at };
    let solid = |one: &Stiff| Solid {
        shape: one.shape.clone(),
        at: place,
        heft: one.heft.at(&place),
        grip: touch[0],
        bounce: touch[1],
        lumps: one.lumps.clone(),
    };
    all.iter().flat_map(|all| all.iter()).map(solid).collect()
}

fn rough(made: &Made, part: usize, scale: f64, exact: bool) -> Vec<Rough> {
    let mut all = Vec::new();
    for piece in made.model.pieces.iter().filter(|p| p.part == part) {
        // Flames are not solid, and have no pose without power.
        let Some(own) = piece.pose(0.0, 0.0) else {
            continue;
        };
        let bulk = &piece.bulk;
        if bulk.weight <= 0.0 {
            continue;
        }
        let own = own.as_dmat4();
        // To a sixteenth of a voxel, so that corners of neighbouring faces are the same.
        let point = |v: &[f32; 3]| {
            let p = own.transform_point3(Vec3::from(*v).as_dvec3());
            out((p * 16.0).round() / 16.0, scale)
        };
        let points: Vec<DVec3> = match &piece.solid {
            Some(solid) => solid.iter().map(point).collect(),
            None => piece.corners().map(|v| point(&v.position)).collect(),
        };
        if points.is_empty() {
            continue;
        }
        let (low, high) = ends(&points);
        let size = scale / VOXELS;
        let [xx, yy, zz, xy, yz, zx] = bulk.squares;
        let spread = DMat3::from_cols(
            DVec3::new(xx, xy, zx),
            DVec3::new(xy, yy, yz),
            DVec3::new(zx, yz, zz),
        );
        let turn = DMat3::from_diagonal(DVec3::new(-1.0, 1.0, -1.0)) * DMat3::from_mat4(own);
        let more = scale.powi(3);
        let heft = Heft {
            weight: bulk.weight * more,
            centre: DVec3::ZERO,
            spread: spread * (more * size * size),
        };
        let centre = out(own.transform_point3(bulk.centre), scale);
        let volume = (bulk.volume * size.powi(3)) as f32;
        let mut groups = Vec::new();
        if exact {
            apart(points, &mut groups);
        } else {
            groups.push(points);
        }
        // What it weighs is with the first.
        let mut whole = Some((
            heft.moved(turn, centre),
            lumps(low.as_vec3(), high.as_vec3(), volume),
        ));
        all.extend(groups.into_iter().map(|points| {
            let (heft, lumps) = whole.take().unwrap_or_default();
            Rough {
                points,
                heft,
                lumps,
            }
        }));
    }
    all
}

/// Triangles in groups of at most [`AT_ONCE`], each of those that are near each other.
fn apart(points: Vec<DVec3>, groups: &mut Vec<Vec<DVec3>>) {
    if points.len() <= AT_ONCE * 3 {
        groups.push(points);
        return;
    }
    let (low, high) = ends(&points);
    let along = (high - low).max_position();
    let middle = (low + high)[along] * 1.5;
    let (sides, _) = points.as_chunks::<3>();
    let first = |s: &&[DVec3; 3]| s.iter().map(|p| p[along]).sum::<f64>() < middle;
    let (one, other): (Vec<&[DVec3; 3]>, Vec<&[DVec3; 3]>) = sides.iter().partition(first);
    if one.is_empty() || other.is_empty() {
        groups.push(points);
        return;
    }
    let parts = [one, other].map(|s| s.into_iter().flatten().copied().collect());
    drop(points);
    parts.into_iter().for_each(|p| apart(p, groups));
}

/// Things roll as over one surface, as the edges between triangles are left out.
fn surface(points: &[DVec3]) -> SharedShape {
    triangles(points, TriMeshFlags::FIX_INTERNAL_EDGES)
}

/// A ray only needs the triangles. A body also needs to know which side is inside.
/// `Seams` takes care of the edges, as with the flag of `surface` small feet sink into the land.
pub(crate) fn ground(points: &[DVec3], body: bool) -> SharedShape {
    let flags = if body {
        TriMeshFlags::ORIENTED
    } else {
        TriMeshFlags::empty()
    };
    triangles(points, flags)
}

/// Add the normals for a body when it reaches ground first seen by a ray.
pub(crate) fn orient(shape: &mut SharedShape) {
    if let Some(mesh) = shape.as_trimesh()
        && !mesh.flags().contains(TriMeshFlags::ORIENTED)
    {
        let flags = mesh.flags() | TriMeshFlags::ORIENTED;
        let mesh = shape.make_mut().as_trimesh_mut().expect("a mesh");
        mesh.set_flags(flags).expect("only adding normals");
    }
}

fn triangles(points: &[DVec3], flags: TriMeshFlags) -> SharedShape {
    let sides = (0..points.len() as u32 / 3).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]);
    let flags = flags | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES;
    let all: Vec<Vector> = points.iter().map(|p| vector(*p)).collect();
    let made = SharedShape::trimesh_with_flags(all.clone(), sides.clone().collect(), flags);
    // One that is not closed has no inside. Its triangles are solid all the same.
    made.or_else(|_| SharedShape::trimesh(all, sides.collect()))
        .unwrap_or_else(|_| SharedShape::ball(0.001))
}

/// All that is between the points that are farthest out, in many directions.
fn hull(points: &[DVec3], low: DVec3, high: DVec3) -> SharedShape {
    let mut far: Vec<DVec3> = Vec::new();
    for i in 0..125 {
        let way = [i % 5, i / 5 % 5, i / 25].map(|v| f64::from(v - 2));
        if way.iter().all(|v| v.abs() < 2.0) {
            continue;
        }
        let way = DVec3::from(way);
        let mut best = points[0];
        for p in points {
            if p.dot(way) > best.dot(way) {
                best = *p;
            }
        }
        if !far.contains(&best) {
            far.push(best);
        }
    }
    let corner = |p: &DVec3| (0..3).all(|a| p[a] == low[a] || p[a] == high[a]);
    let half = ((high - low) / 2.0).max(DVec3::splat(0.001));
    let whole = far.len() == 8 && far.iter().all(corner);
    let far: Vec<Vector> = far.iter().map(|p| vector(*p)).collect();
    if let Some(hull) = (!whole).then(|| SharedShape::convex_hull(&far)).flatten() {
        return hull;
    }
    let middle = Pose::from_translation(vector((low + high) / 2.0));
    let cuboid = SharedShape::cuboid(half.x as f32, half.y as f32, half.z as f32);
    SharedShape::compound(vec![(middle, cuboid)])
}

/// What is solid of the blocks in a box, `at` their node. Of those with `round` the surface is
/// solid if they are `ground`, and else they are cubes, as what moves needs an inside.
pub(crate) fn blocks(
    state: &State,
    (blocks, models): (&Blocks, &Models),
    bounds: [Corner; 2],
    at: Frame,
    ground: bool,
) -> Vec<Solid> {
    let mut found: BTreeMap<u16, usize> = BTreeMap::new();
    // What is around the box too, so that nothing stumbles where two boxes meet.
    let wide = [
        bounds[0].map(|v| v.saturating_sub(1)),
        bounds[1].map(|v| v.saturating_add(1)),
    ];
    state.leaves(blocks, wide, &mut |at, size, n| {
        let level = blocks.level(n).unwrap_or(0);
        let count = match size >= level {
            true => crate::grid::cells(at, size, level, wide).count(),
            false => usize::from(crate::grid::corner(at, level) == at),
        };
        *found.entry(n).or_default() += count;
    });
    // By size, grip and weight.
    let mut all: BTreeMap<(u8, u32, u32), Vec<Corner>> = BTreeMap::new();
    let mut around: BTreeMap<u8, BTreeSet<Corner>> = BTreeMap::new();
    let mut kinds = BTreeMap::new();
    let mut slanted = BTreeMap::new();
    for (&number, &count) in &found {
        let Some(shown) = blocks
            .shown(number)
            .filter(|s| s.solid && s.natural.is_none())
        else {
            continue;
        };
        let look = shown.model.as_ref().and_then(|l| l.material.as_deref());
        let material = models.material(shown.material.as_deref().or(look));
        let level = blocks.level(number).unwrap_or(0);
        if let Some(way) = shown.slant {
            slanted.insert(number, (level, way, material.grip, material.weight));
            continue;
        }
        let kind = (material.grip.to_bits(), material.weight.to_bits());
        kinds.insert(number, (level, kind, count > MOST_CUBES));
    }
    let one_size = |(level, _, many): (u8, _, bool), size: u8| {
        if many {
            size.clamp(level, CHUNK)
        } else {
            level
        }
    };
    state.leaves(blocks, wide, &mut |low, size, number| {
        let Some(&kind) = kinds.get(&number) else {
            return;
        };
        let level = one_size(kind, size);
        let cells = crate::grid::cells(low, size.max(level), level, wide);
        let cells = cells.map(|at| at.map(|v| v >> level));
        around.entry(level).or_default().extend(cells);
    });
    let mut bends = Bends::new(state, blocks);
    // Triangles, by their grip.
    let mut bent: BTreeMap<u32, Vec<DVec3>> = BTreeMap::new();
    state.leaves(blocks, bounds, &mut |low, size, number| {
        let Some(&kind) = kinds.get(&number) else {
            return;
        };
        let level = one_size(kind, size);
        let (_, (grip, weight), _) = kind;
        let cubes = all.entry((level, grip, weight)).or_default();
        if size < level {
            // Its first corner stands for all of it.
            if crate::grid::corner(low, level) == low {
                cubes.push(low.map(|v| v >> level));
            }
            return;
        }
        let is_pillar = ground && blocks.shown(number).is_some_and(|s| s.pillar);
        for low in crate::grid::cells(low, size, level, bounds) {
            if is_pillar && level == blocks.level(number).unwrap_or(level) {
                let ends = [-1, 1].map(|by| {
                    let beside = [low[0], low[1] + (by << level), low[2]];
                    state.seen(blocks, beside, level) != number
                });
                let points = bends::pillar((level, low), ends).into_iter().flatten();
                let points = points.map(|p| p / VOXELS * at.scale);
                bent.entry(grip).or_default().extend(points);
                continue;
            }
            let moved = ground.then(|| bends.of(number, (level, low))).flatten();
            let Some(moved) = moved else {
                cubes.push(low.map(|v| v >> level));
                continue;
            };
            let corners = bends::corners((level, low), &moved);
            for side in 0..6 {
                let mut beside = low;
                beside[side / 2] += if side % 2 == 1 { 1 } else { -1 } << level;
                let other = state.seen(blocks, beside, level);
                if blocks.is_full(other) && blocks.shown(other).is_some_and(|s| s.solid) {
                    continue;
                }
                let points = bends::triangles(&corners, side).into_iter().flatten();
                let points = points.map(|p| p / VOXELS * at.scale);
                bent.entry(grip).or_default().extend(points);
            }
        }
    });
    let place = Frame { scale: 1.0, ..at };
    let mut wedges: BTreeMap<u16, BTreeSet<Corner>> = BTreeMap::new();
    if !slanted.is_empty() {
        state.leaves(blocks, bounds, &mut |low, size, number| {
            let Some(&(level, ..)) = slanted.get(&number) else {
                return;
            };
            let own = wedges.entry(number).or_default();
            if size >= level {
                own.extend(crate::grid::cells(low, size, level, bounds));
            } else if crate::grid::corner(low, level) == low {
                own.insert(low);
            }
        });
    }
    let bent = bent.into_iter().map(|(grip, points)| Solid {
        shape: surface(&points),
        at: place,
        heft: Heft::default(),
        grip: f32::from_bits(grip),
        bounce: 0.0,
        lumps: Vec::new(),
    });
    let mut more: Vec<Solid> = bent.collect();
    for (number, mut left) in wedges {
        let (level, way, grip, weight) = slanted[&number];
        // Those beside each other are one, along the axis that stays level.
        let along = if way[0] == 0 { 0 } else { 2 };
        while let Some(first) = left.pop_first() {
            let (mut next, mut long) = (first, 1);
            loop {
                next[along] += 1 << level;
                if !left.remove(&next) {
                    break;
                }
                long += 1;
            }
            let size = f64::from(1u32 << level) / VOXELS * at.scale;
            let low = DVec3::from(first.map(f64::from)) / VOXELS * at.scale;
            let mut block = DVec3::splat(size);
            block[along] *= f64::from(long);
            more.push(wedge(way, (low, block), grip, f64::from(weight), place));
        }
    }
    let solids = all.into_iter().filter(|(_, cubes)| !cubes.is_empty());
    solids
        .map(|((level, grip, weight), cubes)| {
            let size = f64::from(1u32 << level) / VOXELS * at.scale;
            let weight = f64::from(f32::from_bits(weight)) * size.powi(3);
            let (lumps, heft) = heap(&cubes, size, weight);
            let voxels = |cubes: &mut dyn Iterator<Item = &Corner>| {
                let cubes: Vec<IVector> = cubes.map(|c| IVector::from_array(*c)).collect();
                Voxels::new(Vector::splat(size as f32), &cubes)
            };
            let own: BTreeSet<Corner> = cubes.iter().copied().collect();
            let mut shape = voxels(&mut cubes.iter());
            let mut beside = around[&level]
                .iter()
                .filter(|c| !own.contains(*c))
                .peekable();
            if beside.peek().is_some() {
                shape.combine_voxel_states(&mut voxels(&mut beside), IVector::ZERO);
            }
            Solid {
                shape: SharedShape::new(shape),
                heft: heft.at(&place),
                at: place,
                grip: f32::from_bits(grip),
                bounce: 0.0,
                lumps,
            }
        })
        .chain(more)
        .collect()
}

/// Half of a box, cut from edge to edge. `way` is where the cut looks.
fn wedge(way: [i8; 3], (low, size): (DVec3, DVec3), grip: f32, weight: f64, at: Frame) -> Solid {
    let way = DVec3::from(way.map(f64::from));
    let corners = (0..8).map(|i| DVec3::from([0, 1, 2].map(|a| f64::from(i >> a & 1))));
    let left = corners.filter(|c| (*c - 0.5).dot(way) <= 0.0);
    let points: Vec<Vector> = left.map(|c| vector(low + c * size)).collect();
    let volume = size.element_product() / 2.0;
    // Of a triangle, the middle of weight is a sixth from that of the box.
    let centre = low + size * (0.5 - way / 6.0);
    let mut spread = DMat3::ZERO;
    for a in 0..3 {
        spread.col_mut(a)[a] = size[a] * size[a] / if way[a] == 0.0 { 12.0 } else { 18.0 };
        for b in (0..3).filter(|b| *b != a) {
            spread.col_mut(a)[b] = -way[a] * way[b] * size[a] * size[b] / 36.0;
        }
    }
    let heft = Heft {
        weight: weight * volume,
        centre,
        spread: spread * weight * volume,
    };
    Solid {
        shape: SharedShape::convex_hull(&points).unwrap_or_else(|| SharedShape::ball(0.001)),
        heft: heft.at(&at),
        at,
        grip,
        bounce: 0.0,
        lumps: lumps(low.as_vec3(), (low + size).as_vec3(), volume as f32),
    }
}

/// Cubes as at most 64 lumps, and what they weigh together.
fn heap(cubes: &[Corner], size: f64, weight: f64) -> (Vec<Lump>, Heft) {
    let low: Corner = std::array::from_fn(|a| cubes.iter().map(|c| c[a]).min().unwrap_or(0));
    let high: Corner = std::array::from_fn(|a| cubes.iter().map(|c| c[a]).max().unwrap_or(0));
    let step: Corner = std::array::from_fn(|a| (high[a] - low[a]) / 4 + 1);
    let mut heaps: BTreeMap<Corner, (usize, DVec3, DVec3)> = BTreeMap::new();
    for cube in cubes {
        let key = std::array::from_fn(|a| (cube[a] - low[a]) / step[a]);
        let at = DVec3::from(cube.map(f64::from)) + 0.5;
        let (count, first, second) = heaps.entry(key).or_default();
        *count += 1;
        *first += at;
        *second += at * at;
    }
    let mut lumps = Vec::new();
    for (count, first, _) in heaps.values() {
        let count = *count as f64;
        lumps.push(Lump {
            at: (*first / count * size).as_vec3(),
            half: Vec3::splat((size * libm::cbrt(count) / 2.0) as f32),
            volume: (count * size.powi(3)) as f32,
        });
    }
    // The products of different axes are needed too, so each cube is added by itself.
    let n = cubes.len() as f64;
    let middle = heaps.values().fold(DVec3::ZERO, |a, h| a + h.1) / n;
    let mut spread = DMat3::from_diagonal(DVec3::splat(n / 12.0));
    for cube in cubes {
        spread += product(DVec3::from(cube.map(f64::from)) + 0.5 - middle);
    }
    let heft = Heft {
        weight: weight * n,
        centre: middle * size,
        spread: spread * (weight * size * size),
    };
    (lumps, heft)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_halves_weigh_as_much_as_the_whole() {
        let size = DVec3::new(1.0, 2.0, 3.0);
        let whole = Heft::cuboid(12.0, size);
        let half = Heft::cuboid(6.0, DVec3::new(1.0, 1.0, 3.0));
        let at = |y: f64| half.moved(DMat3::IDENTITY, DVec3::Y * y);
        let both = at(-0.5).and(at(0.5));
        assert!((both.weight - 12.0).abs() < 1e-12 && both.centre.length() < 1e-12);
        assert!((both.spread - whole.spread).abs_diff_eq(DMat3::ZERO, 1e-9));
    }

    #[test]
    fn a_surface_apart_has_the_same_triangles() {
        // A sheet of 200 by 200 squares.
        let corner = |n: usize| DVec3::new((n % 201) as f64, (n % 7) as f64, (n / 201) as f64);
        let squares = (0..200 * 200).map(|n| n / 200 * 201 + n % 200);
        let points = squares.flat_map(|n| [n, n + 201, n + 1, n + 1, n + 201, n + 202]);
        let points: Vec<DVec3> = points.map(corner).collect();
        let mut groups = Vec::new();
        apart(points.clone(), &mut groups);
        assert!(groups.len() >= 80_000 / AT_ONCE && groups.len() < 40);
        assert!(groups.iter().all(|g| g.len() <= AT_ONCE * 3));
        let sorted = |points: &[DVec3]| {
            let side = |t: &[DVec3; 3]| t.map(|p| p.to_array().map(|v| v as i32));
            let mut all: Vec<_> = points.as_chunks().0.iter().map(side).collect();
            all.sort();
            all
        };
        assert_eq!(sorted(&groups.concat()), sorted(&points));
        // Those in one place can't be apart.
        let mut groups = Vec::new();
        apart(vec![DVec3::ONE; AT_ONCE * 6], &mut groups);
        assert_eq!(groups.len(), 1);
    }

    #[test]
    fn two_wedges_weigh_as_much_as_their_box() {
        let (low, size) = (DVec3::new(1.0, 2.0, 3.0), DVec3::new(4.0, 0.5, 0.5));
        let at = Frame {
            at: [0.0; 3],
            turn: DMat3::IDENTITY.to_cols_array_2d(),
            scale: 1.0,
        };
        let [a, b] = [[0, 1, 1], [0, -1, -1]].map(|way| wedge(way, (low, size), 1.0, 10.0, at));
        let both = a.heft.and(b.heft);
        let whole = Heft::cuboid(10.0, size);
        assert!((both.weight - 10.0).abs() < 1e-12);
        assert!(both.centre.abs_diff_eq(low + size / 2.0, 1e-12));
        assert!((both.spread - whole.spread).abs_diff_eq(DMat3::ZERO, 1e-9));
    }

    #[test]
    fn a_turned_blockhas_the_same_axes() {
        let turn = DMat3::from_quat(DQuat::from_xyzw(0.1, 0.5, -0.3, 0.8).normalize());
        let turned = Heft::cuboid(5.0, DVec3::new(1.0, 2.0, 3.0)).moved(turn, DVec3::ONE);
        let (axes, values) = principal(turned.spread);
        let back = axes * DMat3::from_diagonal(values) * axes.transpose();
        assert!(back.abs_diff_eq(turned.spread, 1e-9));
        let mut got = values.to_array();
        got.sort_by(f64::total_cmp);
        for (got, size) in got.iter().zip([1.0, 2.0, 3.0]) {
            assert!((got - 5.0 * size * size / 12.0).abs() < 1e-9);
        }
        assert!((axes.determinant() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn cubes_weigh_as_the_blockthat_they_fill() {
        let mut cubes = Vec::new();
        for i in 0..4 * 2 * 6 {
            cubes.push([i % 4, i / 4 % 2, i / 8]);
        }
        let (lumps, heft) = heap(&cubes, 0.5, 2.0);
        let whole = Heft::cuboid(96.0, DVec3::new(2.0, 1.0, 3.0));
        assert!((heft.spread - whole.spread).abs_diff_eq(DMat3::ZERO, 1e-9));
        assert!(heft.centre.abs_diff_eq(DVec3::new(1.0, 0.5, 1.5), 1e-12));
        let volume: f32 = lumps.iter().map(|l| l.volume).sum();
        assert!((volume - 6.0).abs() < 1e-5);
    }
}
