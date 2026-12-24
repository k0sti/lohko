//! The camera, and the triangles of all that moves.

use atom_render::mesh::Vertex;
use atom_rules::radio::Lock;
use glam::{DVec3, Mat3, Mat4, Quat, Vec2, Vec3};

use crate::{
    course::{Course, progress},
    crew::Base,
    lode::{self, Lode, ROCK},
    play::{Game, MOST, Phase, gate},
    remote::SEEN,
    sim::{Marble, RADIUS},
};

/// How far the camera looks down by itself, as angles: while the marbles are together, and
/// when they are far apart. From high up the last is not much nearer than the first, and both
/// can be seen well.
const DOWN: [f32; 2] = [0.72, 1.2];
/// The same as far as the players can turn it.
const LOWEST: f32 = 0.16;
const HIGHEST: f32 = 1.5;
/// While everyone waits in the land, it can be seen as far as the horizon.
const OUTLOOK: f32 = 0.3;
/// Metres from the first to the last at which it begins to rise, and from which it does not
/// rise any more.
const TOGETHER: f32 = 10.0;
const APART: f32 = 45.0;
/// Times the usual distance, as far as the players can zoom.
const ZOOMS: [f32; 2] = [0.35, 5.0];
/// By how much the players turn it, tilt it and zoom in a second.
const TURNS: f32 = 2.2;
const TILTS: f32 = 1.0;
const ZOOMS_BY: f32 = 1.3;
/// Metres over the ground, at least.
const OVER: f32 = 2.5;
/// Around marbles behind trees and hills one can see through those, so many metres wide.
const HOLE: f32 = 1.7;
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

/// How the players move the camera, each from -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// To the right, up, and away.
    pub turn: f32,
    pub rise: f32,
    pub away: f32,
    /// Back to how it moves by itself.
    pub reset: bool,
}

/// Whom a view has in sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Who {
    /// The players, and then the robots that they steer from afar.
    pub players: [bool; SEEN],
    /// And the ship, if there is one and someone is on it.
    pub ship: bool,
}

impl Who {
    pub const ALL: Self = Self {
        players: [true; SEEN],
        ship: true,
    };
}

/// Follows from behind, from where all marbles are in sight. The farther they are apart, the
/// farther away and the higher it is. The players can turn, raise and move it.
#[derive(Clone)]
pub struct Eye {
    pub who: Who,
    /// The part of its lower half that cards and menus cover.
    pub covered: f32,
    place: Vec3,
    down: f32,
    /// To the right from looking down the course, as an angle.
    yaw: f32,
    /// What the players added to how far it looks down.
    more: f32,
    /// Times the usual distance.
    zoom: f32,
}

/// Its right, up and ahead in the world.
fn axes(down: f32, yaw: f32) -> Mat3 {
    let (s, c) = down.sin_cos();
    Mat3::from_rotation_y(-yaw)
        * Mat3::from_cols(Vec3::X, Vec3::new(0.0, c, -s), Vec3::new(0.0, -s, -c))
}

/// How much is seen at a distance of 1: right and left, up and down.
fn spread(aspect: f32, covered: f32) -> [[f32; 2]; 2] {
    let up = HALF.tan();
    [[up * aspect; 2], [up, up * (1.0 - covered)]]
}

/// The nearest place from which all points are seen with some room around them.
fn fit(points: &[Vec3], axes: Mat3, zoom: f32, room: f32, tan: [[f32; 2]; 2]) -> Option<Vec3> {
    let inverse = axes.transpose();
    let points: Vec<Vec3> = points.iter().map(|p| inverse * *p).collect();
    let nearest = points.iter().map(|p| p.z).reduce(f32::min)?;
    let mut at = Vec3::new(0.0, 0.0, nearest - NEAREST * zoom.min(1.0));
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
    let middle = points.iter().map(|p| p.z).sum::<f32>() / points.len() as f32;
    at.z -= (zoom - 1.0).max(0.0) * (middle - at.z);
    Some(axes * at)
}

/// How far down to look by itself at the marbles as they are now, turned by `yaw`.
fn tilt(game: &Game, points: &[Vec3], yaw: f32) -> f32 {
    if game.is_in_land() && game.phase == Phase::Waiting {
        return OUTLOOK;
    }
    let (s, c) = yaw.sin_cos();
    let along = || points.iter().map(|p| p.x * s - p.z * c);
    let apart = along().fold(f32::MIN, f32::max) - along().fold(f32::MAX, f32::min);
    let part = ((apart - TOGETHER) / (APART - TOGETHER)).clamp(0.0, 1.0);
    let [low, high] = DOWN;
    low + (high - low) * part * part * (3.0 - 2.0 * part)
}

impl Eye {
    pub fn new(game: &Game, aspect: f32) -> Self {
        let mut eye = Self {
            who: Who::ALL,
            covered: CARDS,
            place: Vec3::ZERO,
            down: tilt(game, &game.in_sight(), 0.0),
            yaw: 0.0,
            more: 0.0,
            zoom: 1.0,
        };
        eye.place = eye.wish(game, eye.down, aspect);
        eye
    }

    /// The same for another course: the players keep their view.
    pub fn moved(&self, game: &Game, aspect: f32) -> Self {
        let mut eye = self.clone();
        eye.down = eye.wish_down(game, aspect);
        eye.place = eye.wish(game, eye.down, aspect);
        eye
    }

    /// The same view for others.
    pub fn with(&self, who: Who) -> Self {
        Self {
            who,
            ..self.clone()
        }
    }

    /// Those of its players that must be on the screen.
    fn in_sight(&self, game: &Game) -> Vec<Vec3> {
        game.seen(&self.who.players)
    }

    /// Their middle, or that of the ship.
    pub fn middle(&self, game: &Game) -> Vec3 {
        let places = self.in_sight(game);
        match (places.len(), game.ride()) {
            (0, Some(ride)) => ride.place,
            // As it always was where all share a view.
            _ if self.who == Who::ALL => game.middle(),
            (0, None) => game.middle(),
            (count, _) => places.iter().sum::<Vec3>() / count as f32,
        }
    }

    /// Let the players move it.
    pub fn look(&mut self, look: Look, game: &Game, seconds: f32) {
        if look.reset {
            (self.yaw, self.more, self.zoom) = (0.0, 0.0, 1.0);
        }
        self.yaw += look.turn * TURNS * seconds;
        // No farther than it can go, or it would seem stuck on the way back.
        let own = tilt(game, &self.in_sight(game), self.yaw);
        self.more = (self.more + look.rise * TILTS * seconds).clamp(LOWEST - own, HIGHEST - own);
        let [least, most] = ZOOMS;
        self.zoom = (self.zoom * (look.away * ZOOMS_BY * seconds).exp()).clamp(least, most);
    }

    /// What the stick asks for, with ahead as the camera sees it, as a way in the world.
    pub fn turned(&self, go: Vec2) -> Vec2 {
        let (s, c) = self.yaw.sin_cos();
        Vec2::new(go.x * c + go.y * s, go.y * c - go.x * s)
    }

    fn wish(&self, game: &Game, down: f32, aspect: f32) -> Vec3 {
        let mut points = self.in_sight(game);
        if points.is_empty() {
            points.push(self.middle(game));
        }
        // Less of it when close.
        let near = self.zoom.min(1.0);
        if game.roams() {
            let mine = (0..SEEN).filter(|i| self.who.players[*i]);
            let speeds = mine.clone().filter_map(|i| game.body(i));
            points.extend(speeds.map(|m| m.place + m.speed * 0.6 * near));
            // All of the ship, if anyone is on it.
            if let (Some(ship), Some(ride)) = (&game.ship, game.ride()) {
                let on = |m: &Marble| ship.is_over(ride.own(m.place));
                let mut near = mine.filter_map(|i| game.body(i));
                if self.who.ship && (near.any(on) || game.in_sight().is_empty()) {
                    let (place, turn) = ride.between(game.part());
                    points.extend(ship.corners().map(|c| place + turn * c));
                }
            }
        } else {
            let first = points.iter().map(|p| progress(*p)).fold(0.0, f32::max);
            let middle = self.middle(game);
            // What is ahead, where the track goes.
            let (ahead, _) = game.course.way(first + AHEAD * near);
            points.push(Vec3::new((middle.x + ahead.x) / 2.0, ahead.y, ahead.z));
        }
        let axes = axes(down, self.yaw);
        fit(&points, axes, self.zoom, ROOM, spread(aspect, self.covered)).expect("there are points")
    }

    /// As far down as the players want, or farther if a hill is in the way.
    fn wish_down(&self, game: &Game, aspect: f32) -> f32 {
        let mut down =
            (tilt(game, &self.in_sight(game), self.yaw) + self.more).clamp(LOWEST, HIGHEST);
        if !game.is_in_land() {
            return down;
        }
        let middle = self.middle(game);
        let hidden = |down: f32| {
            let from = self.wish(game, down, aspect);
            (0..8).any(|i| {
                let p = from.lerp(middle, i as f32 / 9.0);
                game.cover(p)
                    .is_some_and(|g| g + OVER * (1.0 - i as f32 / 8.0) > p.y)
            })
        };
        while down < HIGHEST && hidden(down) {
            down += 0.12;
        }
        down.min(HIGHEST)
    }

    pub fn follow(&mut self, game: &Game, aspect: f32, seconds: f32) {
        let down = self.wish_down(game, aspect);
        self.down += (down - self.down) * (1.0 - (-TILT * seconds).exp());
        let wish = self.wish(game, self.down, aspect);
        self.place += (wish - self.place) * (1.0 - (-HASTE * seconds).exp());
        // However late it is, everyone stays in sight: back off as far as that needs.
        let tan = spread(aspect, self.covered);
        let axes = axes(self.down, self.yaw);
        let inverse = axes.transpose();
        let mut at = inverse * self.place;
        for point in self.in_sight(game) {
            let p = inverse * point;
            for axis in 0..2 {
                let by = p[axis] - at[axis];
                let need = (by.abs() + LEAST) / tan[axis][(by < 0.0) as usize];
                at.z = at.z.min(p.z - need);
            }
        }
        self.place = axes * at;
        if let Some(ground) = game.cover(self.place) {
            self.place.y = self.place.y.max(ground + OVER);
        }
    }

    pub fn place(&self) -> Vec3 {
        self.place
    }

    /// For places relative to [`Self::place`].
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let axes = axes(self.down, self.yaw);
        Mat4::perspective_rh_gl(2.0 * HALF, aspect, 1.0, 2000.0)
            * Mat4::look_to_rh(Vec3::ZERO, axes.z_axis, axes.y_axis)
    }
}

/// Corners of a shadow.
const SIDES: usize = 16;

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

    /// The edges of a box.
    fn edges(&mut self, middle: Vec3, half: Vec3, turn: Quat, color: [u8; 3]) {
        const THIN: f32 = 0.035;
        for axis in 0..3 {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            for (i, j) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                let (mut at, mut size) = (Vec3::ZERO, Vec3::splat(THIN));
                size[axis] = half[axis] + THIN;
                (at[a], at[b]) = (i * half[a], j * half[b]);
                let from = self.all.len();
                self.block(middle + turn * at, size, turn, color);
                self.glow(from);
            }
        }
    }

    /// What was added since then is not in any shade: it has no normal.
    fn glow(&mut self, from: usize) {
        let added = self.all[from..].iter_mut();
        added.for_each(|v| v.normal = [0; 4]);
    }

    /// Other bodies than balls, with their feet where a ball touches the ground.
    fn robot(&mut self, (place, face): (Vec3, f32), base: Base, time: f32, colors: [[u8; 3]; 2]) {
        let turn = Quat::from_rotation_y(-face);
        let [own, white] = colors;
        let dark = [44, 48, 58];
        let mut add = |at: Vec3, half: Vec3, more: Quat, color| {
            self.block(place + turn * at, half, turn * more, color);
        };
        let still = Quat::IDENTITY;
        let corners = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
        match base {
            Base::Ball => {}
            Base::Wheels => {
                add(Vec3::Y * 0.05, Vec3::new(0.42, 0.2, 0.62), still, own);
                let cabin = Vec3::new(0.3, 0.14, 0.34);
                add(Vec3::new(0.0, 0.36, 0.1), cabin, still, white);
                for (x, z) in corners {
                    for i in 0..3 {
                        let around = Quat::from_rotation_x(time + i as f32 * 1.047);
                        let at = Vec3::new(0.52 * x, -0.28, 0.45 * z);
                        add(at, Vec3::new(0.1, 0.3, 0.16), around, dark);
                    }
                }
            }
            Base::Legs => {
                add(Vec3::Y * 0.45, Vec3::new(0.34, 0.34, 0.28), still, own);
                add(Vec3::Y * 0.95, Vec3::splat(0.2), still, white);
                for side in [-1.0, 1.0] {
                    let swing = Quat::from_rotation_x(0.6 * (time * 1.4).sin() * side);
                    let hip = Vec3::new(0.2 * side, 0.15, 0.0);
                    let leg = Vec3::new(0.09, 0.38, 0.1);
                    add(hip + swing * Vec3::NEG_Y * 0.36, leg, swing, dark);
                }
            }
            Base::Drone => {
                add(Vec3::ZERO, Vec3::new(0.34, 0.13, 0.34), still, own);
                add(Vec3::Y * 0.17, Vec3::new(0.16, 0.06, 0.16), still, white);
                for (x, z) in corners {
                    let around = Quat::from_rotation_y(time * 5.0 * x * z);
                    let at = Vec3::new(0.45 * x, 0.14, 0.45 * z);
                    add(at, Vec3::new(0.3, 0.015, 0.04), around, dark);
                }
            }
        }
    }

    /// A heap of lumps, smaller as it is dug away.
    fn heap(&mut self, lode: &Lode, color: [u8; 3]) {
        if lode.floats {
            let grey: [u8; 3] = [128, 124, 134];
            let middle = lode.place - Vec3::Y * ROCK.y;
            self.block(middle, ROCK, Quat::IDENTITY, grey);
            let low = Vec3::new(0.6 * ROCK.x, 1.2, 0.6 * ROCK.z);
            let under = middle - Vec3::Y * (ROCK.y + 1.2);
            self.block(under, low, Quat::IDENTITY, grey.map(|v| v - 16));
        }
        if lode.left == 0 {
            return;
        }
        let size = 0.45 + 0.55 * lode.left as f32 / lode::MUCH as f32;
        for i in 0..6 {
            let around = i as f32 * 1.047 + lode.place.x;
            let far = if i == 0 { 0.0 } else { 0.75 * size };
            let half = Vec3::new(0.42, if i == 0 { 0.75 } else { 0.36 }, 0.38) * size;
            let at = Vec3::new(around.cos() * far, 0.6 * half.y, around.sin() * far);
            let turn = Quat::from_euler(glam::EulerRot::YXZ, around, 0.25, 0.15 * i as f32);
            let shade = 0.82 + 0.06 * (i % 4) as f32;
            let color = color.map(|v| (f32::from(v) * shade) as u8);
            self.block(lode.place + at, half, turn, color);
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

    /// On the land straight below.
    fn shadow_on_land(&mut self, (under, normal): (Vec3, Vec3)) {
        let u = normal.any_orthonormal_vector() * RADIUS * 0.9;
        let v = normal.cross(u);
        let middle = under + normal * 0.07;
        let point = |i: usize| {
            let (s, c) = (i as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            middle + u * c + v * s
        };
        for i in 0..SIDES {
            self.face(
                [middle, point(i), point(i + 1)],
                [Vec3::ZERO; 3],
                [44, 48, 66],
            );
        }
    }

    /// On the track straight below. Without it nobody could tell where they will land.
    fn shadow(&mut self, course: &Course, place: Vec3) {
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

/// Where one should see through the land, and how wide around.
pub fn holes(game: &Game, who: Who) -> impl Iterator<Item = (Vec3, f32)> {
    let marbles = (0..SEEN).filter(move |i| who.players[*i]);
    let marbles = marbles.filter_map(|i| game.body(i));
    marbles.map(|m| (m.between(game.part()).0, HOLE))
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
    // In the same order: a chassis for each player, and none for steel.
    let there = (0..MOST).filter(|i| game.marble(*i).is_some());
    let bases = there.map(|i| game.players[i].map(|p| (p.gait.base, p.face)));
    let bases = bases.chain(std::iter::repeat(None));
    for ((marble, color, band), base) in marbles.into_iter().zip(bases) {
        let pose = marble.between(part);
        match game.roams() {
            true => {
                let under = game.under(pose.0);
                under.into_iter().for_each(|u| drawing.shadow_on_land(u));
            }
            false => drawing.shadow(&game.course, pose.0),
        }
        match base {
            Some((base, face)) if base != Base::Ball => {
                let far = (marble.place.x + marble.place.z) / RADIUS;
                let drone = base == Base::Drone;
                let time = if drone { game.time * 5.0 } else { far };
                drawing.robot((pose.0, face), base, time, [color, band]);
            }
            _ => drawing.ball(pose, [color, band]),
        }
    }
    if let (Some(ship), Some(ride)) = (&game.ship, game.ride()) {
        let (place, turn) = ride.between(part);
        for look in ship.looks() {
            let from = drawing.all.len();
            let middle = place + turn * look.middle;
            drawing.block(middle, look.half, turn * look.turn, look.color);
            if look.glows {
                drawing.glow(from);
            }
        }
        for rover in &game.rovers {
            let Some(marble) = game.rover_marble(rover) else {
                continue;
            };
            let steers = (0..MOST).find(|i| rover.key.is_some() && game.steers[*i] == rover.key);
            // Those of others show how their radio is locked.
            let own = match (rover.key, rover.lock) {
                (Some(_), _) => steers.map_or([198, 204, 214], |i| COLORS[i]),
                (None, Lock::Open) => [88, 190, 96],
                (None, Lock::Code) => [232, 186, 60],
                (None, Lock::Sealed) => [150, 52, 60],
            };
            let pose = marble.between(part);
            let under = game.under(pose.0);
            under.into_iter().for_each(|u| drawing.shadow_on_land(u));
            let colors = [own, [70, 76, 92]];
            match rover.body.gait.base {
                Base::Ball => drawing.ball(pose, colors),
                base => {
                    let far = (marble.place.x + marble.place.z) / RADIUS;
                    let drone = base == Base::Drone;
                    let time = if drone { game.time * 5.0 } else { far };
                    drawing.robot((pose.0, rover.body.face), base, time, colors);
                }
            }
        }
        for lode in &game.lodes {
            drawing.heap(lode, ship.color(&lode.material));
        }
        // Where parts would go, or which would be taken off.
        for (i, color) in COLORS.iter().enumerate() {
            let Some((cell, fits)) = game.aim(i) else {
                continue;
            };
            let (middle, half) = match game.carries(i) {
                Some(model) => ship.box_for(model, cell),
                None => (ship.part_at(cell).and_then(|p| ship.box_of(p)))
                    .unwrap_or(ship.box_for("", cell)),
            };
            let color = if fits { *color } else { [120, 120, 120] };
            drawing.edges(place + turn * middle, half + 0.03, turn, color);
        }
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
            let yaw = 0.5;
            let eye = Eye {
                who: Who::ALL,
                covered: CARDS,
                place: fit(&points, axes(down, yaw), 0.35, 0.0, spread(aspect, CARDS)).unwrap(),
                down,
                yaw,
                more: 0.0,
                zoom: 1.0,
            };
            let matrix = eye.view_projection(aspect);
            let seen = points.map(|p| matrix.project_point3(p - eye.place()));
            let most = |axis: usize| seen.iter().map(|p| p[axis].abs()).fold(0.0, f32::max);
            let edge = most(0).max(most(1));
            assert!((edge - 1.0).abs() < 1e-3, "{seen:?}");
        }
    }
}
