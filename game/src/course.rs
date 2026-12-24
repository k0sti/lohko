//! The course: a floating track downhill, made of parts one after another, as an octree of
//! cells of a metre. What is drawn is also what marbles roll on.
//!
//! It goes toward -z. How far something is along it is its *progress*, in metres; places
//! across it are in metres right of the middle of the world.

use atom::{Link, Octree, Symmetry};
use atom_render::{
    chunk::Mesher,
    mesh::Mesh,
    patch::CHUNK_LEVELS,
    stored::Stored,
    stream::{Key, Source},
};
use glam::{Vec2, Vec3};

/// Levels of the octree, and its side in cells or metres.
const LEVELS: u8 = 9;
pub const SIDE: usize = 1 << LEVELS;
/// Progress counts from here.
pub const START: f32 = 500.0;
pub const MIDDLE: f32 = SIDE as f32 / 2.0;
/// Height of the start, if nothing else is said.
const TOP: f32 = 140.0;
/// How thick the track is.
const THICK: f32 = 5.0;
/// Rims stand this much over the track. With less than two cells, their tops and the track
/// would pull at the same corners and make spikes.
const RIM: f32 = 2.0;
/// How far pillars go down, and how many metres of track there are for each.
const PILLAR: f32 = 70.0;
const APART: usize = 16;
/// Where the gate is that opens at the start.
pub const GATE: f32 = 17.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Floor,
    Rim,
    /// Slippery.
    Ice,
    /// Deadly.
    Lava,
    Goal,
}

#[derive(Clone, Copy, Debug)]
pub struct Tile {
    /// At its corners: x goes first, then z.
    heights: [f32; 4],
    pub kind: Kind,
}

/// A stretch of the course. The functions take metres from its start, and metres right of
/// the middle.
pub struct Part {
    pub length: u16,
    /// How much lower it ends than it starts, on the whole.
    pub drop: f32,
    /// What is there. None for nothing.
    pub kind: Box<dyn Fn(f32, f32) -> Option<Kind>>,
    /// Over an even slope.
    pub rise: Box<dyn Fn(f32, f32) -> f32>,
    /// A good way through.
    pub line: Box<dyn Fn(f32) -> f32>,
    /// Metres per second that are safe here.
    pub pace: f32,
}

impl Part {
    /// Level across, with a way straight through.
    pub fn new(
        length: u16,
        drop: f32,
        pace: f32,
        kind: impl Fn(f32, f32) -> Option<Kind> + 'static,
    ) -> Self {
        Self {
            length,
            drop,
            kind: Box::new(kind),
            rise: Box::new(|_, _| 0.0),
            line: Box::new(|_| 0.0),
            pace,
        }
    }

    pub fn rise(self, rise: impl Fn(f32, f32) -> f32 + 'static) -> Self {
        Self {
            rise: Box::new(rise),
            ..self
        }
    }

    pub fn line(self, line: impl Fn(f32) -> f32 + 'static) -> Self {
        Self {
            line: Box::new(line),
            ..self
        }
    }

    /// Where it begins, closed all around but for the gate.
    pub fn start() -> Self {
        Self::new(20, 0.0, 12.0, |p, x| match rimmed(x, 9.0) {
            Some(_) if p < 1.0 => Some(Kind::Rim),
            kind => kind,
        })
    }

    pub fn goal() -> Self {
        Self::new(20, 0.0, 9.0, |p, x| match rimmed(x, 9.0) {
            Some(_) if p > 19.0 => Some(Kind::Rim),
            Some(Kind::Floor) if p > 6.0 => Some(Kind::Goal),
            kind => kind,
        })
    }
}

/// What to make a [`Course`] of.
pub struct Plan {
    pub parts: Vec<Part>,
    /// Metres that all is moved to the right, by progress. 0 at the start.
    pub sway: Box<dyn Fn(f32) -> f32>,
    /// Where steel marbles wait: their progress, and metres right of the middle.
    pub steel: Vec<(f32, f32)>,
    /// Height of the start.
    pub top: f32,
    /// Does it stand on pillars?
    pub pillars: bool,
    /// Of its materials.
    pub first: u16,
}

/// A track of this half width, with rims beside it.
pub fn rimmed(x: f32, half: f32) -> Option<Kind> {
    match x.abs() {
        x if x < half => Some(Kind::Floor),
        x if x < half + 1.0 => Some(Kind::Rim),
        _ => None,
    }
}

pub fn open(x: f32, half: f32) -> Option<Kind> {
    (x.abs() < half).then_some(Kind::Floor)
}

/// Goes from 0 to 1 and back in a wave of this length.
pub fn wave(p: f32, length: f32) -> f32 {
    0.5 - 0.5 * (p / length * std::f32::consts::TAU).cos()
}

/// The way of the winding bridge.
fn winding(p: f32) -> f32 {
    12.0 * (p / 48.0 * std::f32::consts::TAU).sin()
}

/// Around the pools of lava, by turns on each side.
fn slalom(p: f32) -> f32 {
    6.0 * (p / 24.0 * std::f32::consts::TAU).sin()
}

fn channel(p: f32) -> f32 {
    8.0 * (p / 40.0 * std::f32::consts::TAU).sin()
}

fn zigzag(p: f32) -> f32 {
    7.0 * (p / 36.0 * std::f32::consts::TAU).sin()
}

/// The course that is always the same, and floats in the air.
fn classic() -> Plan {
    let turn = std::f32::consts::TAU;
    let parts = vec![
        Part::start(),
        Part::new(28, 9.0, 14.0, |_, x| rimmed(x, 8.0)),
        // Waves.
        Part::new(40, 3.0, 11.0, |_, x| rimmed(x, 8.0))
            .rise(|p, x| 1.1 * wave(p, 10.0) * wave(x + 8.0, 16.0))
            .line(move |p| 5.0 * (p / 40.0 * turn).sin()),
        // A winding bridge with nothing beside it.
        Part::new(48, 4.0, 8.0, |p, x| open(x - winding(p), 4.5)).line(winding),
        // Pools of lava.
        Part::new(48, 2.0, 9.0, |p, x| {
            let pool =
                |at: f32, side: f32| Vec2::new((p - at) / 5.0, (x - side) / 6.5).length() < 1.0;
            let lava = [(6.0, -4.0), (18.0, 4.0), (30.0, -4.0), (42.0, 4.0)];
            match rimmed(x, 11.0) {
                Some(Kind::Floor) if lava.iter().any(|(at, side)| pool(*at, *side)) => {
                    Some(Kind::Lava)
                }
                kind => kind,
            }
        })
        .line(slalom),
        // Down, and over a gap.
        Part::new(30, 12.0, 15.0, |_, x| rimmed(x, 7.0)),
        Part::new(8, 0.0, 15.0, |_, x| rimmed(x, 7.0)),
        Part::new(4, 3.0, 15.0, |_, _| None),
        Part::new(18, 0.0, 11.0, |_, x| rimmed(x, 10.0)),
        // Two ways: a narrow one that is short of rims, and a wide one with bumps.
        Part::new(36, 5.0, 9.0, |_, x| match x {
            -9.0..-5.0 => Some(Kind::Floor),
            0.0..9.0 => Some(Kind::Floor),
            9.0..10.0 => Some(Kind::Rim),
            _ => None,
        })
        .rise(|p, x| match x {
            0.0.. => 0.9 * wave(p, 6.0),
            _ => 0.0,
        })
        .line(|_| 4.5),
        Part::new(10, 0.0, 9.0, |_, x| rimmed(x, 10.0)).line(|_| 2.0),
        // A winding channel, not so deep that its banks would hide anyone.
        Part::new(60, 14.0, 14.0, |_, x| rimmed(x, 17.0))
            .rise(|p, x| {
                let ends = wave(p.min(60.0 - p).min(6.0), 12.0);
                (0.03 * (x - channel(p)).powi(2)).min(1.8) * ends
            })
            .line(channel),
        // Ice with holes in it.
        Part::new(40, 1.0, 7.0, |p, x| {
            let hole = |at: f32, side: f32| Vec2::new(p - at, x - side).length() < 2.6;
            let holes = [
                (12.0, 5.0),
                (12.0, -5.0),
                (24.0, 0.0),
                (33.0, 7.0),
                (33.0, -7.0),
            ];
            match rimmed(x, 11.0) {
                Some(Kind::Floor) if holes.iter().any(|(at, side)| hole(*at, *side)) => None,
                Some(Kind::Floor) if (4.0..38.0).contains(&p) => Some(Kind::Ice),
                kind => kind,
            }
        })
        .line(|p| match p {
            17.0..29.0 => 4.5,
            _ => 0.0,
        }),
        // Stairs.
        Part::new(24, 6.0, 9.0, |_, x| rimmed(x, 7.0)).rise(|p, _| p / 4.0 - (p / 4.0).floor()),
        // The last bridge.
        Part::new(36, 3.0, 7.0, |p, x| open(x - zigzag(p), 3.5)).line(zigzag),
        Part::goal(),
    ];
    Plan {
        parts,
        sway: Box::new(|_| 0.0),
        steel: vec![(172.0, 0.0), (238.0, 4.0), (345.0, 4.0)],
        top: TOP,
        pillars: false,
        first: 0,
    }
}

/// Colours by twos, for the squares of the track.
pub const PALETTE: [[u8; 3]; 16] = [
    [96, 150, 196],
    [122, 174, 216],
    [150, 116, 178],
    [174, 142, 200],
    [104, 166, 128],
    [132, 190, 152],
    [206, 158, 96],
    [224, 182, 124],
    [70, 76, 104],
    [84, 92, 122],
    [206, 230, 242],
    [226, 242, 250],
    [250, 94, 28],
    [255, 130, 44],
    [240, 240, 236],
    [40, 42, 50],
];
const RIMS: u16 = 8;
const ICE: u16 = 10;
const LAVA: u16 = 12;
const GOAL: u16 = 14;

pub struct Course {
    /// By z, then x.
    tiles: Vec<Option<Tile>>,
    /// Progress and place of the good way through, each metre, with its pace.
    line: Vec<(f32, f32)>,
    /// Height of the even slopes, each metre.
    slope: Vec<f32>,
    /// Progress where the goal begins.
    pub goal: f32,
    /// See [`Plan`].
    pub steel: Vec<(f32, f32)>,
    top: f32,
    pillars: bool,
    first: u16,
    /// What each metre of it is like across.
    pub rows: Vec<Row>,
}

/// A metre of the course.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// The first and the last tile, by x. The first is greater if there is none.
    pub tiles: [usize; 2],
    /// Lowest and highest place on it.
    pub heights: [f32; 2],
    /// With rims on both sides, and no hole.
    pub closed: bool,
}

/// Progress of a place.
pub fn progress(place: Vec3) -> f32 {
    START - place.z
}

impl Default for Course {
    fn default() -> Self {
        Self::new()
    }
}

impl Course {
    pub fn new() -> Self {
        Self::built(classic())
    }

    pub fn built(plan: Plan) -> Self {
        let mut course = Self {
            tiles: vec![None; SIDE * SIDE],
            line: Vec::new(),
            slope: Vec::new(),
            goal: f32::MAX,
            steel: plan.steel,
            top: plan.top,
            pillars: plan.pillars,
            first: plan.first,
            rows: Vec::new(),
        };
        let mut from = plan.top;
        for part in &plan.parts {
            for row in 0..part.length {
                let first = course.line.len();
                let along = row as f32 + 0.5;
                let sway = (plan.sway)(first as f32 + 0.5);
                let slope = |p: f32| from - part.drop * p / part.length as f32;
                for x in 0..SIDE {
                    let across = x as f32 + 0.5 - MIDDLE - sway;
                    let Some(kind) = (part.kind)(along, across) else {
                        continue;
                    };
                    if kind == Kind::Goal {
                        course.goal = course.goal.min(first as f32);
                    }
                    let heights = std::array::from_fn(|i| {
                        // Just within the tile, as steps are between tiles. Greater z is
                        // less progress.
                        let [dx, dz] = [i & 1, i >> 1].map(|v| v as f32 - 0.5);
                        let within = |v: f32| v * 0.9998;
                        let p = along - within(dz);
                        let over = if kind == Kind::Rim { RIM } else { 0.0 };
                        let height = slope(p) + (part.rise)(p, across + within(dx)) + over;
                        // So that neighbours meet in spite of that.
                        (height * 256.0).round() / 256.0
                    });
                    let z = START as usize - 1 - first;
                    course.tiles[z * SIDE + x] = Some(Tile { heights, kind });
                }
                course.line.push(((part.line)(along) + sway, part.pace));
                course.rows.push(course.row_at(first));
                course.slope.push(slope(along));
            }
            from -= part.drop;
        }
        course
    }

    fn row_at(&self, row: usize) -> Row {
        let z = START as usize - 1 - row;
        let tiles = &self.tiles[z * SIDE..][..SIDE];
        let there = |t: &Option<Tile>| t.is_some();
        let first = tiles.iter().position(there).unwrap_or(SIDE);
        let last = tiles.iter().rposition(there).unwrap_or(0);
        let heights = || tiles.iter().flatten().flat_map(|t| t.heights);
        let rim = |x: usize| tiles[x].is_some_and(|t| t.kind == Kind::Rim);
        Row {
            tiles: [first, last],
            heights: [
                heights().fold(f32::MAX, f32::min),
                heights().fold(f32::MIN, f32::max),
            ],
            closed: first <= last
                && rim(first)
                && rim(last)
                && tiles[first..=last].iter().all(there),
        }
    }

    /// How far it goes down under the track.
    pub fn depth(&self) -> f32 {
        if self.pillars { PILLAR } else { THICK + 1.0 }
    }

    /// Metres from start to end.
    pub fn length(&self) -> f32 {
        self.line.len() as f32
    }

    pub fn tile(&self, x: f32, z: f32) -> Option<Tile> {
        let inside = |v: f32| (0.0..SIDE as f32).contains(&v).then_some(v as usize);
        self.tiles[inside(z)? * SIDE + inside(x)?]
    }

    /// Height of the track at a place. None beside it.
    pub fn height(&self, x: f32, z: f32) -> Option<f32> {
        let [a, b, c, d] = self.tile(x, z)?.heights;
        let (u, v) = (x.fract(), z.fract());
        let [low, high] = [a + (b - a) * u, c + (d - c) * u];
        Some(low + (high - low) * v)
    }

    fn row(&self, progress: f32) -> usize {
        (progress.max(0.0) as usize).min(self.line.len() - 1)
    }

    /// About how high the track is there, also beside it and over gaps.
    pub fn level(&self, progress: f32) -> f32 {
        self.slope[self.row(progress)]
    }

    /// A place on the good way through, and the pace that is safe there.
    pub fn way(&self, progress: f32) -> (Vec3, f32) {
        let (x, pace) = self.line[self.row(progress)];
        let place = Vec3::new(MIDDLE + x, self.level(progress), START - progress);
        (place, pace)
    }

    /// A place on the track by progress and metres right of the middle.
    pub fn at(&self, progress: f32, across: f32) -> Vec3 {
        let (x, z) = (MIDDLE + across, START - progress);
        let height = self.height(x, z);
        Vec3::new(x, height.unwrap_or_else(|| self.level(progress)), z)
    }

    /// Can a marble be put on the tile at a place, and not roll or fall off at once?
    fn safe(&self, x: f32, z: f32) -> bool {
        let good = |tile: &Tile| matches!(tile.kind, Kind::Floor | Kind::Ice);
        let Some(here) = self.height(x, z) else {
            return false;
        };
        (-2..=2).all(|dz| {
            (-2..=2).all(|dx| {
                let (x, z) = (x + dx as f32, z + dz as f32);
                self.tile(x, z).is_some_and(|t| good(&t))
                    && self.height(x, z).is_some_and(|h| (h - here).abs() < 1.6)
            })
        })
    }

    /// The safe place on the track that is nearest to a place and away from others.
    pub fn nearest_safe(&self, place: Vec3, others: &[Vec3]) -> Option<Vec3> {
        let free = |x: f32, z: f32| {
            let near = |o: &Vec3| Vec2::new(o.x - x, o.z - z).length() < 2.0;
            !others.iter().any(near)
        };
        let far = |x: f32, z: f32| Vec2::new(x - place.x, z - place.z).length_squared();
        (0..self.tiles.len())
            .filter(|i| self.tiles[*i].is_some())
            .map(|i| ((i % SIDE) as f32 + 0.5, (i / SIDE) as f32 + 0.5))
            .filter(|&(x, z)| progress(Vec3::new(x, 0.0, z)) < self.goal)
            .filter(|&(x, z)| free(x, z) && self.safe(x, z))
            .min_by(|a, b| far(a.0, a.1).total_cmp(&far(b.0, b.1)))
            .and_then(|(x, z)| Some(Vec3::new(x, self.height(x, z)?, z)))
    }

    /// As an octree.
    pub fn stored(&self) -> Stored {
        let mut tree = Octree::new(Symmetry::None);
        let root = self.cell(&mut tree, [0; 3], SIDE);
        Stored {
            tree,
            root,
            clear: Link::EMPTY,
            palette: PALETTE.to_vec(),
            finest: LEVELS - CHUNK_LEVELS,
            merge: false,
            whole: false,
        }
    }

    /// A cube of cells of a metre: its lowest corner, and its side.
    pub fn cell(&self, tree: &mut Octree, at: [usize; 3], size: usize) -> Link {
        let [x, y, z] = at;
        if size == 1 {
            return match &self.tiles[z * SIDE + x] {
                Some(tile) => self.voxel(tree, tile, at),
                None => Link::EMPTY,
            };
        }
        // Most of the world is empty.
        let rows = START as usize - self.line.len()..START as usize;
        let deep = if self.pillars { PILLAR } else { 0.0 };
        let last = self.slope[self.slope.len() - 1];
        let (low, high) = (last - 9.0 - deep, self.top + 9.0);
        let beside = z >= rows.end || z + size <= rows.start;
        if beside || y as f32 > high || ((y + size) as f32) < low {
            return Link::EMPTY;
        }
        let half = size / 2;
        let children = std::array::from_fn(|i| {
            let by = [0, 1, 2].map(|a| (i >> a & 1) * half);
            self.cell(tree, [x + by[0], y + by[1], z + by[2]], half)
        });
        tree.branch(children)
    }

    fn voxel(&self, tree: &mut Octree, tile: &Tile, [x, y, z]: [usize; 3]) -> Link {
        let [a, b, c, d] = tile.heights;
        let low = a.min(b).min(c).min(d);
        let high = a.max(b).max(c).max(d);
        let (bottom, top) = (y as f32, y as f32 + 1.0);
        let progress = START as usize - 1 - z;
        if bottom >= high {
            return Link::EMPTY;
        }
        if bottom < (low - THICK).floor() {
            // Two metres thick, under the way through.
            let along = progress % APART;
            let across = x as f32 + 0.5 - MIDDLE - self.line[progress].0;
            let pillar = self.pillars && along < 2 && across.abs() < 1.01;
            return if pillar && bottom > low - PILLAR {
                tree.solid(self.first + RIMS + along as u16)
            } else {
                Link::EMPTY
            };
        }
        // Squares of two metres. Each stretch of the course has colours of its own.
        let square = (x / 2 + progress / 2) as u16 % 2;
        let colors = (progress / 60 % 4) as u16 * 2;
        let material = self.first
            + square
            + match tile.kind {
                Kind::Floor => colors,
                Kind::Rim => RIMS,
                Kind::Ice => ICE,
                Kind::Lava => LAVA,
                Kind::Goal => GOAL,
            };
        if top <= low {
            return tree.solid(material);
        }
        // The plane nearest to the corners.
        let [a, b, c, d] = [a, b, c, d].map(f64::from);
        let normal = [(a + c - b - d) / 2.0, 1.0, (a + b - c - d) / 2.0];
        let middle = (a + b + c + d) / 4.0 - bottom as f64;
        tree.plane([0.5, middle, 0.5], normal, material)
    }

    /// The surface as it is drawn, in metres.
    pub fn triangles(&self) -> Vec<[[f32; 3]; 3]> {
        let mut stored = self.stored();
        let mut mesher = Mesher::default();
        let lod = stored.finest;
        let (count, size) = (1u32 << lod, (SIDE >> lod) as f32);
        let mut all = Vec::new();
        for i in 0..count.pow(3) {
            let coord = [i % count, i / count % count, i / count / count];
            let key: Key = (lod, coord);
            let Some(mesh) = stored.load(key, &mut mesher).mesh else {
                continue;
            };
            let place = |p: [f32; 3]| [0, 1, 2].map(|a| (p[a] + coord[a] as f32) * size);
            all.extend(surface(&mesh).map(|t| t.map(place)));
        }
        all
    }
}

fn surface(mesh: &Mesh) -> impl Iterator<Item = [[f32; 3]; 3]> {
    mesh.surface().iter().flat_map(|p| p.triangles())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_is_on_the_track() {
        let course = Course::new();
        assert!(course.length() < START && course.goal < course.length());
        let mut gap = 0;
        for p in 1..course.length() as usize {
            let (place, _) = course.way(p as f32 + 0.5);
            let tile = course.tile(place.x, place.z);
            gap = if tile.is_none() { gap + 1 } else { 0 };
            assert!(gap <= 4, "nothing under the way at {p}");
            let deadly = tile.is_some_and(|t| matches!(t.kind, Kind::Lava | Kind::Rim));
            assert!(
                !deadly || p as f32 > course.goal,
                "the way is deadly at {p}"
            );
        }
    }

    #[test]
    fn the_surface_is_where_the_tiles_are() {
        let course = Course::new();
        let triangles = course.triangles();
        // Triangles that look up, against the heights of the course at their middles.
        let (mut worst, mut count) = (0f32, 0);
        for t in triangles {
            let [a, b, c] = t.map(Vec3::from_array);
            let out = (b - a).cross(c - a);
            let middle = (a + b + c) / 3.0;
            let Some(tile) = course.tile(middle.x, middle.z) else {
                continue;
            };
            let height = course.height(middle.x, middle.z).unwrap();
            // Not the sides, the bottom, or what is next to a step.
            let beside = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
            let step = beside.iter().any(|(dx, dz)| {
                let other = course.tile(middle.x + dx, middle.z + dz);
                other.is_none_or(|o| (o.kind == Kind::Rim) != (tile.kind == Kind::Rim))
                    || course
                        .height(middle.x + dx, middle.z + dz)
                        .is_some_and(|h| (h - height).abs() > 0.8)
            });
            if out.normalize().y > 0.5 && !step {
                worst = worst.max((middle.y - height).abs());
                count += 1;
            }
        }
        assert!(count > 5000, "{count}");
        assert!(worst < 0.15, "{worst} m away");
    }
}
