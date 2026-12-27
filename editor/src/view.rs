//! The eye of the editor: how it moves, and where on the screen something is.

use egui::{Key, Pos2, Rect};
use glam::{DMat4, DVec3, DVec4};
use lohko_app::{App, Gaze, Layer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Fly,
    Walk,
    Orbit,
}

impl Mode {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (
            Self::Fly,
            "Fly",
            "W A S D to move, E and Q up and down, Shift faster. Drag with the right button to look",
        ),
        (
            Self::Walk,
            "Walk",
            "As someone in the world: W A S D to walk, Space to jump, Shift to run",
        ),
        (
            Self::Orbit,
            "Orbit",
            "Around a point: drag with the right button to turn, with Shift to move it, wheel to come closer",
        ),
    ];

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % 3].0
    }
}

/// In metres.
const TALL: f64 = 1.8;
const EYES: f64 = 1.62;
const WIDE: f64 = 0.3;
const STEP_UP: f64 = 0.55;

pub struct Camera {
    pub gaze: Gaze,
    pub mode: Mode,
    /// Metres in a second.
    pub speed: f64,
    /// How far ahead the point is that it goes around.
    pub far: f64,
    fall: f64,
    stands: bool,
    now: DVec3,
}

/// What a hand does to the eye in one picture.
#[derive(Default)]
pub struct Hands {
    /// Points that the mouse has gone, for looking around, going around and moving sideways.
    pub look: [f64; 2],
    pub around: [f64; 2],
    pub pan: [f64; 2],
    /// Notches of the wheel.
    pub wheel: f64,
    /// Can the keys move it?
    pub keys: bool,
}

impl Camera {
    pub fn new(gaze: Gaze) -> Self {
        Self {
            gaze,
            mode: Mode::Fly,
            speed: 8.0,
            far: 12.0,
            fall: 0.0,
            stands: false,
            now: DVec3::ZERO,
        }
    }

    pub fn at(&self) -> DVec3 {
        self.gaze.at.into()
    }

    pub fn middle(&self) -> DVec3 {
        self.at() + self.gaze.ways()[2] * self.far
    }

    /// Looks at a place from so far, the same way as now.
    pub fn show(&mut self, middle: DVec3, far: f64) {
        self.far = far.max(0.5);
        self.gaze.at = (middle - self.gaze.ways()[2] * self.far).to_array();
        self.fall = 0.0;
        if self.mode == Mode::Walk {
            self.mode = Mode::Fly;
        }
    }

    fn turn(&mut self, [x, y]: [f64; 2]) {
        self.gaze.yaw -= x * 0.0045;
        self.gaze.pitch = (self.gaze.pitch - y * 0.0045).clamp(-1.55, 1.55);
    }

    pub fn go(&mut self, ctx: &egui::Context, app: &App, layers: &[Layer], hands: &Hands) {
        let dt = ctx.input(|i| f64::from(i.stable_dt)).min(0.1);
        let middle = self.middle();
        self.turn(hands.look);
        if hands.around != [0.0; 2] {
            self.turn(hands.around);
            self.gaze.at = (middle - self.gaze.ways()[2] * self.far).to_array();
        }
        let [right, up, ahead] = self.gaze.ways();
        let across = self.far * (self.gaze.fov / 2.0).tan() / 400.0;
        let pan = (up * hands.pan[1] - right * hands.pan[0]) * across;
        self.gaze.at = (self.at() + pan).to_array();
        if hands.wheel != 0.0 {
            match self.mode {
                Mode::Orbit => {
                    let middle = self.middle();
                    self.far = (self.far * 0.88f64.powf(hands.wheel)).clamp(0.3, 2000.0);
                    self.gaze.at = (middle - ahead * self.far).to_array();
                }
                Mode::Fly => {
                    let by = ahead * hands.wheel * self.speed * 0.25;
                    self.gaze.at = (self.at() + by).to_array();
                }
                Mode::Walk => {}
            }
        }

        let held = |key| hands.keys && ctx.input(|i| i.key_down(key) && !i.modifiers.command);
        let way = |more, less| f64::from(u8::from(held(more))) - f64::from(u8::from(held(less)));
        let fast = hands.keys && ctx.input(|i| i.modifiers.shift);
        let level = DVec3::new(-self.gaze.yaw.sin(), 0.0, -self.gaze.yaw.cos());
        let [x, z] = [way(Key::D, Key::A), way(Key::W, Key::S)];
        if self.mode == Mode::Walk {
            let speed = if fast { 7.5 } else { 4.4 };
            let to = (right * x + level * z).normalize_or_zero() * speed;
            self.now += (to - self.now) * (1.0 - (-14.0 * dt).exp());
            self.walk(app, layers, dt, held(Key::Space));
            return;
        }
        let y = way(Key::E, Key::Q) + f64::from(u8::from(held(Key::Space)));
        let to = match self.mode {
            Mode::Orbit => right * x + level * z + DVec3::Y * y,
            _ => right * x + ahead * z + DVec3::Y * y,
        };
        let speed = match self.mode {
            Mode::Orbit => self.far.max(2.0),
            _ => self.speed,
        };
        let to = to.normalize_or_zero() * speed * if fast { 4.0 } else { 1.0 };
        // It starts and stops softly.
        self.now += (to - self.now) * (1.0 - (-12.0 * dt).exp());
        if self.now.length() < 1e-3 {
            self.now = DVec3::ZERO;
        }
        self.gaze.at = (self.at() + self.now * dt).to_array();
    }

    /// Does it move by itself?
    pub fn moves(&self) -> bool {
        self.now != DVec3::ZERO || (self.mode == Mode::Walk && !self.stands)
    }

    fn walk(&mut self, app: &App, layers: &[Layer], dt: f64, jump: bool) {
        let feet = self.at() - DVec3::Y * EYES;
        let free = |feet: DVec3| !blocked(app, layers, feet);
        let mut feet = feet;
        if !free(feet) {
            // Someone who starts within something comes out at the top.
            self.gaze.at = (self.at() + DVec3::Y * 12.0 * dt).to_array();
            self.fall = 0.0;
            return;
        }
        self.fall = (self.fall - 24.0 * dt).max(-50.0);
        if jump && self.stands {
            self.fall = 7.6;
        }
        // In small steps, so that nobody falls through a floor.
        let steps = ((self.fall.abs() * dt) / 0.2).ceil().max(1.0);
        self.stands = false;
        for _ in 0..steps as u32 {
            let next = feet + DVec3::Y * self.fall * dt / steps;
            if free(next) {
                feet = next;
                continue;
            }
            if self.fall < 0.0 {
                self.stands = true;
                // The rest of the way down to what is there.
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..8 {
                    let half = (low + high) / 2.0;
                    if free(feet + (next - feet) * half) {
                        low = half;
                    } else {
                        high = half;
                    }
                }
                feet += (next - feet) * low;
            }
            self.fall = 0.0;
            break;
        }
        for way in [DVec3::X * self.now.x, DVec3::Z * self.now.z] {
            let next = feet + way * dt;
            if free(next) {
                feet = next;
            } else if self.stands {
                let up = (1..=11).map(|i| next + DVec3::Y * STEP_UP * f64::from(i) / 11.0);
                if let Some(up) = up.into_iter().find(|to| free(*to)) {
                    feet = up;
                }
            }
        }
        self.gaze.at = (feet + DVec3::Y * EYES).to_array();
    }
}

/// Is something solid where someone would stand?
fn blocked(app: &App, layers: &[Layer], feet: DVec3) -> bool {
    let heights = [0.01, 0.45, 0.9, 1.35, TALL];
    heights.iter().any(|y| {
        (0..9).any(|i| {
            let [x, z] = [i % 3, i / 3].map(|i| f64::from(i - 1) * WIDE);
            app.solid(layers, (feet + DVec3::new(x, *y, z)).to_array())
        })
    })
}

/// From the world to a part of the screen and back.
#[derive(Clone, Copy)]
pub struct Lens {
    pub rect: Rect,
    pub eye: DVec3,
    ways: [DVec3; 3],
    matrix: DMat4,
    /// Half of the screen at a distance of 1.
    half: [f64; 2],
}

const NEAR: f64 = 0.05;

impl Lens {
    pub fn new(gaze: &Gaze, rect: Rect) -> Self {
        let ways = gaze.ways();
        let aspect = f64::from(rect.width() / rect.height().max(1.0));
        let high = (gaze.fov / 2.0).tan();
        let eye = DVec3::from(gaze.at);
        let matrix = DMat4::perspective_rh_gl(gaze.fov, aspect, NEAR, 10_000.0)
            * DMat4::look_to_rh(DVec3::ZERO, ways[2], ways[1]);
        Self {
            rect,
            eye,
            ways,
            matrix,
            half: [high * aspect, high],
        }
    }

    fn clip(&self, at: DVec3) -> DVec4 {
        self.matrix * (at - self.eye).extend(1.0)
    }

    fn flat(&self, at: DVec4) -> Pos2 {
        let [x, y] = [at.x / at.w, at.y / at.w].map(|v| v as f32);
        let half = self.rect.size() / 2.0;
        self.rect.center() + egui::vec2(x * half.x, -y * half.y)
    }

    /// Where a place is on the screen, if it is in front of the eye.
    pub fn at(&self, at: DVec3) -> Option<Pos2> {
        let at = self.clip(at);
        (at.w > NEAR).then(|| self.flat(at))
    }

    /// A line, without what is behind the eye.
    pub fn line(&self, a: DVec3, b: DVec3) -> Option<[Pos2; 2]> {
        let (mut a, mut b) = (self.clip(a), self.clip(b));
        if a.w <= NEAR && b.w <= NEAR {
            return None;
        }
        if a.w <= NEAR {
            a = a.lerp(b, (NEAR * 1.01 - a.w) / (b.w - a.w));
        } else if b.w <= NEAR {
            b = b.lerp(a, (NEAR * 1.01 - b.w) / (a.w - b.w));
        }
        Some([self.flat(a), self.flat(b)])
    }

    /// Which way from the eye a point of the screen is.
    pub fn along(&self, at: Pos2) -> DVec3 {
        let half = self.rect.size() / 2.0;
        let by = at - self.rect.center();
        let [x, y] = [by.x / half.x, -by.y / half.y].map(f64::from);
        let [right, up, ahead] = self.ways;
        (ahead + right * x * self.half[0] + up * y * self.half[1]).normalize()
    }

    /// Metres at a place that look as long as a point of the screen.
    pub fn point(&self, at: DVec3) -> f64 {
        let far = (at - self.eye).dot(self.ways[2]).abs().max(NEAR);
        far * self.half[1] * 2.0 / f64::from(self.rect.height().max(1.0))
    }

    /// How far along a line through the world a point of the screen is nearest to.
    pub fn on_line(&self, at: Pos2, from: DVec3, way: DVec3) -> Option<f64> {
        let along = self.along(at);
        let between = from - self.eye;
        let both = way.dot(along);
        let flat = way.length_squared() - both * both;
        // It goes straight away from the eye.
        if flat < 1e-3 * way.length_squared() {
            return None;
        }
        Some((both * between.dot(along) - between.dot(way)) / flat)
    }

    /// Where a point of the screen meets a plane.
    pub fn on_plane(&self, at: Pos2, on: DVec3, normal: DVec3) -> Option<DVec3> {
        let along = self.along(at);
        let across = along.dot(normal);
        let far = (on - self.eye).dot(normal) / across;
        (across.abs() > 1e-6 && far > 0.0 && far < 5000.0).then(|| self.eye + along * far)
    }
}

/// How far a point is from a line between two others.
pub fn away(at: Pos2, [a, b]: [Pos2; 2]) -> f32 {
    let (way, by) = (b - a, at - a);
    let share = (by.dot(way) / way.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (by - way * share).length()
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use super::*;

    fn lens() -> Lens {
        let gaze = Gaze {
            at: [3.0, 4.0, 5.0],
            yaw: 0.7,
            pitch: -0.4,
            fov: 1.1,
            near: 0.05,
            far: 500.0,
            lit: false,
        };
        Lens::new(
            &gaze,
            Rect::from_min_size(pos2(50.0, 20.0), egui::vec2(800.0, 500.0)),
        )
    }

    #[test]
    fn what_a_point_looks_at_is_seen_there() {
        let lens = lens();
        for at in [pos2(450.0, 270.0), pos2(60.0, 40.0), pos2(800.0, 500.0)] {
            let seen = lens.at(lens.eye + lens.along(at) * 7.0).unwrap();
            assert!((seen - at).length() < 0.01, "{at} {seen}");
        }
        assert_eq!(lens.at(lens.eye - lens.along(pos2(450.0, 270.0))), None);
    }

    #[test]
    fn a_line_is_followed() {
        let lens = lens();
        let from = lens.eye + lens.along(pos2(300.0, 200.0)) * 9.0;
        let seen = lens.at(from + DVec3::X * 2.5).unwrap();
        let far = lens.on_line(seen, from, DVec3::X).unwrap();
        assert!((far - 2.5).abs() < 1e-3, "{far}");
        let on = lens.on_plane(seen, from, DVec3::Y).unwrap();
        assert!((on - (from + DVec3::X * 2.5)).length() < 1e-2);
    }
}
