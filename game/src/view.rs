//! The camera, and the triangles of all that moves.

use atom_render::mesh::Vertex;
use glam::{DVec3, Mat3, Mat4, Quat, Vec3};

use crate::{
    course::{Course, progress},
    play::{Game, MOST, Phase, SPREAD, gate},
    sim::{Marble, RADIUS},
};

/// How far the camera looks down, as angles: while the marbles are together, and when the
/// first and the last are as far apart as they can be. From high up the last is not much
/// nearer than the first, and both can be seen well.
const DOWN: [f32; 2] = [0.72, 1.2];
/// While everyone waits in the land, it can be seen as far as the horizon.
const OUTLOOK: f32 = 0.3;
/// Metres from the first to the last at which it begins to rise.
const TOGETHER: f32 = 10.0;
/// How quickly it tilts, per second.
const TILT: f32 = 1.5;
/// Half of its height of view, as an angle.
const HALF: f32 = 0.42;
/// Metres around each marble that are on the screen too.
const ROOM: f32 = 2.5;
/// The same at the very least, while the camera is late.
const LEAST: f32 = 0.8;
/// Metres ahead of the first that are on the screen.
const AHEAD: f32 = 9.0;
/// The part of the lower half of the screen that the cards of the players cover.
pub const CARDS: f32 = 0.17;
/// Metres from the camera to the marbles, at least.
const NEAREST: f32 = 24.0;
/// How quickly it follows, per second.
const HASTE: f32 = 3.5;

/// Colours of the players, as clear as can be from each other and the course.
pub const COLORS: [[u8; 3]; MOST] = [
    [226, 44, 48],
    [36, 92, 232],
    [252, 212, 32],
    [30, 164, 72],
    [234, 72, 190],
    [250, 134, 22],
];

/// Looks down the course from behind, from where all marbles are in sight. The farther they
/// are apart, the higher it is.
pub struct Eye {
    place: Vec3,
    down: f32,
}

/// Its right, up and ahead in the world.
fn axes(down: f32) -> Mat3 {
    let (s, c) = down.sin_cos();
    Mat3::from_cols(Vec3::X, Vec3::new(0.0, c, -s), Vec3::new(0.0, -s, -c))
}

/// How much is seen at a distance of 1: right and left, up and down.
fn spread(aspect: f32) -> [[f32; 2]; 2] {
    let up = HALF.tan();
    [[up * aspect; 2], [up, up * (1.0 - CARDS)]]
}

/// The nearest place from which all points are seen with some room around them.
fn fit(points: &[Vec3], down: f32, room: f32, aspect: f32) -> Option<Vec3> {
    let tan = spread(aspect);
    let inverse = axes(down).transpose();
    let points: Vec<Vec3> = points.iter().map(|p| inverse * *p).collect();
    let nearest = points.iter().map(|p| p.z).reduce(f32::min)?;
    let mut at = Vec3::new(0.0, 0.0, nearest - NEAREST);
    let mut sides = [[0.0; 2]; 2];
    for (axis, sides) in sides.iter_mut().enumerate() {
        // At a distance d the view goes from `at - low * d` to `at + high * d`.
        let [high, low] = tan[axis];
        let most = |sign: f32, tan: f32| {
            let edge = |p: &Vec3| sign * p[axis] + room - tan * p.z;
            points.iter().map(edge).fold(f32::MIN, f32::max)
        };
        *sides = [most(1.0, high), most(-1.0, low)];
        at.z = at.z.min(-(sides[0] + sides[1]) / (high + low));
    }
    for (axis, [up, below]) in sides.into_iter().enumerate() {
        let [high, low] = tan[axis];
        at[axis] = (up + high * at.z - below - low * at.z) / 2.0;
    }
    Some(axes(down) * at)
}

/// How far down to look at the marbles as they are now.
fn tilt(game: &Game) -> f32 {
    if game.is_in_land() && game.phase == Phase::Waiting {
        return OUTLOOK;
    }
    let along = || game.in_sight().into_iter().map(progress);
    let apart = along().fold(f32::MIN, f32::max) - along().fold(f32::MAX, f32::min);
    let part = ((apart - TOGETHER) / (SPREAD - TOGETHER)).clamp(0.0, 1.0);
    let [low, high] = DOWN;
    low + (high - low) * part * part * (3.0 - 2.0 * part)
}

impl Eye {
    pub fn new(game: &Game, aspect: f32) -> Self {
        let mut eye = Self {
            place: Vec3::ZERO,
            down: tilt(game),
        };
        eye.place = eye.wish(game, aspect);
        eye
    }

    fn wish(&self, game: &Game, aspect: f32) -> Vec3 {
        let mut points = game.in_sight();
        if points.is_empty() {
            points.push(game.middle());
        }
        let first = points.iter().map(|p| progress(*p)).fold(0.0, f32::max);
        let middle = game.middle();
        // What is ahead, where the track goes.
        let (ahead, _) = game.course.way(first + AHEAD);
        points.push(Vec3::new((middle.x + ahead.x) / 2.0, ahead.y, ahead.z));
        fit(&points, self.down, ROOM, aspect).expect("there are points")
    }

    pub fn follow(&mut self, game: &Game, aspect: f32, seconds: f32) {
        self.down += (tilt(game) - self.down) * (1.0 - (-TILT * seconds).exp());
        let wish = self.wish(game, aspect);
        self.place += (wish - self.place) * (1.0 - (-HASTE * seconds).exp());
        // However late it is, everyone stays in sight: back off as far as that needs.
        let tan = spread(aspect);
        let axes = axes(self.down);
        let inverse = axes.transpose();
        let mut at = inverse * self.place;
        for point in game.in_sight() {
            let p = inverse * point;
            for axis in 0..2 {
                let by = p[axis] - at[axis];
                let need = (by.abs() + LEAST) / tan[axis][(by < 0.0) as usize];
                at.z = at.z.min(p.z - need);
            }
        }
        self.place = axes * at;
    }

    pub fn place(&self) -> Vec3 {
        self.place
    }

    /// For places relative to [`Self::place`].
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let axes = axes(self.down);
        Mat4::perspective_rh_gl(2.0 * HALF, aspect, 1.0, 2000.0)
            * Mat4::look_to_rh(Vec3::ZERO, axes.z_axis, axes.y_axis)
    }
}

/// Triangles relative to a place.
struct Drawing {
    around: Vec3,
    all: Vec<Vertex>,
}

impl Drawing {
    /// `out` are the normals; without them it is not lit.
    fn face(&mut self, points: [Vec3; 3], out: [Vec3; 3], [r, g, b]: [u8; 3]) {
        let corners = points.into_iter().zip(out);
        self.all.extend(corners.map(|(p, n)| {
            let n = n * 127.0;
            Vertex {
                position: (p - self.around).to_array(),
                normal: [n.x as i8, n.y as i8, n.z as i8, 0],
                color: [r, g, b, 255],
            }
        }));
    }

    fn block(&mut self, middle: Vec3, half: Vec3, turn: Quat, color: [u8; 3]) {
        for side in 0..6 {
            let mut out = Vec3::ZERO;
            out[side / 2] = if side % 2 == 1 { 1.0 } else { -1.0 };
            let u = Vec3::new(out.y, out.z, out.x).abs();
            let v = out.cross(u);
            let corner = |a: f32, b: f32| middle + turn * ((out + u * a + v * b) * half);
            let [a, b, c, d] =
                [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| corner(a, b));
            let out = turn * out;
            self.face([a, b, c], [out; 3], color);
            self.face([a, c, d], [out; 3], color);
        }
    }

    fn ball(&mut self, (place, turn): (Vec3, Quat), colors: [[u8; 3]; 2]) {
        for (t, band) in sphere() {
            // It shows how it rolls.
            let color = colors[*band as usize];
            let out = t.map(|p| turn * p);
            self.face(out.map(|p| place + p * RADIUS), out, color);
        }
    }

    /// On the track straight below. Without it nobody could tell where they will land.
    fn shadow(&mut self, course: &Course, place: Vec3) {
        const SIDES: usize = 16;
        let Some(under) = course.height(place.x, place.z) else {
            return;
        };
        if under > place.y {
            return;
        }
        let point = |i: usize| {
            let (s, c) = (i as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            let (x, z) = (place.x + c * RADIUS * 0.9, place.z + s * RADIUS * 0.9);
            // Not down the side of a step or an edge.
            let y = course.height(x, z).filter(|y| (y - under).abs() < 0.9);
            Some(Vec3::new(x, y? + 0.05, z))
        };
        let middle = Vec3::new(place.x, under + 0.05, place.z);
        for i in 0..SIDES {
            if let (Some(a), Some(b)) = (point(i), point(i + 1)) {
                self.face([middle, b, a], [Vec3::ZERO; 3], [44, 48, 66]);
            }
        }
    }
}

/// Of radius 1, seen from outside. True for those in the band around its middle.
fn sphere() -> &'static [([Vec3; 3], bool)] {
    const AROUND: usize = 24;
    /// Angles up from the middle. The band ends at some of them.
    const RINGS: [f32; 11] = [
        -90.0, -72.0, -54.0, -36.0, -17.0, 0.0, 17.0, 36.0, 54.0, 72.0, 90.0,
    ];
    static SPHERE: std::sync::LazyLock<Vec<([Vec3; 3], bool)>> = std::sync::LazyLock::new(|| {
        let point = |up: f32, i: usize| {
            let (y, wide) = up.to_radians().sin_cos();
            let (s, c) = (i as f32 / AROUND as f32 * std::f32::consts::TAU).sin_cos();
            Vec3::new(c * wide, y, s * wide)
        };
        let mut all = Vec::new();
        for ring in RINGS.windows(2) {
            let band = ring[0].abs() <= 17.0 && ring[1].abs() <= 17.0;
            for i in 0..AROUND {
                let [a, b] = [i, i + 1].map(|i| point(ring[0], i));
                let [d, c] = [i, i + 1].map(|i| point(ring[1], i));
                // At the poles one of the two has no size.
                if ring[1] < 90.0 {
                    all.push(([a, d, c], band));
                }
                if ring[0] > -90.0 {
                    all.push(([a, c, b], band));
                }
            }
        }
        all
    });
    &SPHERE
}

/// All that moves, as triangles relative to a place near it.
pub fn moving(game: &Game) -> (Vec<Vertex>, DVec3) {
    let mut drawing = Drawing {
        around: game.middle().round(),
        all: Vec::new(),
    };
    let part = game.part();
    let players = (0..MOST).filter_map(|i| Some((game.marble(i)?, COLORS[i], [250, 250, 250])));
    let steel = game.steel().map(|m| (m, [34, 36, 44], [120, 126, 142]));
    let marbles: Vec<(&Marble, _, _)> = players.chain(steel).collect();
    for (marble, color, band) in marbles {
        let pose = marble.between(part);
        drawing.shadow(&game.course, pose.0);
        drawing.ball(pose, [color, band]);
    }
    if game.gate_closed() {
        let (middle, half) = gate(&game.course);
        for i in 0..9 {
            let x = (i as f32 - 4.0) / 4.5 * half.x;
            let color = [[224, 60, 52], [244, 240, 232]][i % 2];
            let part = Vec3::new(half.x / 9.0, half.y, half.z);
            drawing.block(middle + Vec3::X * x, part, Quat::IDENTITY, color);
        }
    }
    for burst in &game.bursts {
        let color = burst.player.map_or([60, 62, 74], |i| COLORS[i]);
        for i in 0..18 {
            let around = i as f32 * 2.4;
            let up = 2.0 + (i * 7 % 5) as f32 * 1.6;
            let out = Vec3::new(around.cos(), 0.0, around.sin()) * (2.0 + (i % 4) as f32);
            let t = burst.age;
            let place = burst.place + (out + Vec3::Y * up) * t - Vec3::Y * 9.0 * t * t;
            let turn = Quat::from_axis_angle(out.normalize(), t * 9.0);
            let half = Vec3::splat(0.22 * (1.0 - t));
            drawing.block(place, half, turn, color);
        }
    }
    (drawing.all, drawing.around.as_dvec3())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_look_outward() {
        for ([a, b, c], _) in sphere() {
            assert!((*b - *a).cross(*c - *a).dot(*a) > 0.0);
        }
        let mut drawing = Drawing {
            around: Vec3::ZERO,
            all: Vec::new(),
        };
        drawing.block(Vec3::ZERO, Vec3::ONE, Quat::IDENTITY, [0; 3]);
        for t in drawing.all.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from_array(t[i].position));
            assert!((b - a).cross(c - a).dot(a + b + c) > 0.0);
        }
    }

    #[test]
    fn the_fit_is_tight() {
        let points = [Vec3::new(-40.0, 3.0, 5.0), Vec3::new(34.0, 0.0, -30.0)];
        let aspect = 1.6;
        for down in DOWN {
            let eye = Eye {
                place: fit(&points, down, 0.0, aspect).unwrap(),
                down,
            };
            let matrix = eye.view_projection(aspect);
            let seen = points.map(|p| matrix.project_point3(p - eye.place()));
            let most = |axis: usize| seen.iter().map(|p| p[axis].abs()).fold(0.0, f32::max);
            let edge = most(0).max(most(1));
            assert!((edge - 1.0).abs() < 1e-3, "{seen:?}");
        }
    }
}
