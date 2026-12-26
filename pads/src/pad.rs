//! What a gamepad asks for. Both shells give its state in the layout that browsers call
//! standard: <https://w3c.github.io/gamepad/#remapping>.

use glam::{Vec2, Vec3};

/// Places of buttons in [`Pad::buttons`], by their names on an Xbox gamepad.
pub mod button {
    pub const A: usize = 0;
    pub const B: usize = 1;
    pub const X: usize = 2;
    pub const Y: usize = 3;
    pub const LB: usize = 4;
    pub const RB: usize = 5;
    pub const LT: usize = 6;
    pub const RT: usize = 7;
    pub const VIEW: usize = 8;
    pub const MENU: usize = 9;
    pub const LEFT_STICK: usize = 10;
    pub const RIGHT_STICK: usize = 11;
    pub const UP: usize = 12;
    pub const DOWN: usize = 13;
    pub const LEFT: usize = 14;
    pub const RIGHT: usize = 15;
    pub const COUNT: usize = 17;
}

/// Sticks do not rest exactly in the middle.
const DEAD: f32 = 0.15;
/// Nor do triggers at 0.
const DEAD_TRIGGER: f32 = 0.1;
/// A fully tilted stick turns as fast as a pointer that moves this many pixels per second.
const TURN: f32 = 700.0;
/// Steps of the mouse wheel per second.
const ZOOM: f32 = 10.0;
/// As much faster as with Shift.
pub const HURRY: f32 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    /// Left x and y, right x and y, from -1 to 1. Right and down are positive.
    pub sticks: [f32; 4],
    /// From 0 to 1.
    pub buttons: [f32; button::COUNT],
}

/// What to do in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wish {
    /// Right, up and forward.
    pub direction: Vec3,
    /// As a pointer movement, in pixels per second.
    pub turn: Vec2,
    /// Steps per second, closer if positive.
    pub zoom: f32,
    /// These are true only in the frame when their button goes down.
    pub throw: bool,
    pub clear: bool,
    pub land: bool,
    pub mode: bool,
}

/// All connected gamepads, taken as one.
#[derive(Default)]
pub struct Pads {
    now: Pad,
    before: Pad,
}

impl Pads {
    /// Add the state of a gamepad in this frame. Of several, what is pushed furthest counts.
    pub fn hear(&mut self, pad: &Pad) {
        let all = self.now.sticks.iter_mut().chain(&mut self.now.buttons);
        for (old, new) in all.zip(pad.sticks.iter().chain(&pad.buttons)) {
            if new.abs() > old.abs() {
                *old = *new;
            }
        }
    }

    /// What was asked for in this frame. Gamepads that are not heard again let go of all.
    pub fn take(&mut self) -> Wish {
        let now = std::mem::take(&mut self.now);
        let before = std::mem::replace(&mut self.before, now);
        let held = |b: usize| now.buttons[b] > 0.5;
        let pressed = |b: usize| held(b) && before.buttons[b] <= 0.5;
        let trigger = |b: usize| ((now.buttons[b] - DEAD_TRIGGER) / (1.0 - DEAD_TRIGGER)).max(0.0);
        let [x, y, turn_x, turn_y] = now.sticks;
        let go = stick(x, y);
        let turn = stick(turn_x, turn_y);
        let up = (trigger(button::RT) + held(button::A) as u8 as f32).min(1.0);
        let hurry = match held(button::LB) || held(button::LEFT_STICK) {
            true => HURRY,
            false => 1.0,
        };
        Wish {
            direction: Vec3::new(go.x, up - trigger(button::LT), -go.y) * hurry,
            // Finer near the middle, to aim.
            turn: turn * turn.length() * TURN,
            zoom: (held(button::UP) as i8 - held(button::DOWN) as i8) as f32 * ZOOM,
            throw: pressed(button::X) || pressed(button::RB),
            clear: pressed(button::VIEW),
            land: pressed(button::B),
            mode: pressed(button::Y),
        }
    }
}

/// Without the dead middle, and no longer than 1 in any direction.
pub fn stick(x: f32, y: f32) -> Vec2 {
    let v = Vec2::new(x, y);
    let far = ((v.length() - DEAD) / (1.0 - DEAD)).clamp(0.0, 1.0);
    v.normalize_or_zero() * far
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(sticks: [f32; 4], held: &[usize]) -> Pad {
        let mut pad = Pad {
            sticks,
            ..Pad::default()
        };
        held.iter().for_each(|&b| pad.buttons[b] = 1.0);
        pad
    }

    fn wish(sticks: [f32; 4], held: &[usize]) -> Wish {
        let mut pads = Pads::default();
        pads.hear(&pad(sticks, held));
        pads.take()
    }

    #[test]
    fn resting_sticks_ask_for_nothing() {
        assert_eq!(wish([0.1, -0.1, 0.05, 0.14], &[]), Wish::default());
    }

    #[test]
    fn sticks_go_and_turn() {
        let up = wish([0.0, -1.0, 0.0, 0.0], &[]);
        assert_eq!(up.direction, Vec3::Z);
        // Corners are no faster, though browsers give more than 1 there.
        let corner = wish([1.0, -1.0, 0.0, 0.0], &[]).direction;
        assert!((corner.length() - 1.0).abs() < 1e-5 && corner.x > 0.0 && corner.z > 0.0);
        assert_eq!(wish([0.0, 0.0, 1.0, 0.0], &[]).turn, Vec2::X * TURN);
        let half = wish([0.0, 0.0, 0.575, 0.0], &[]).turn.x;
        assert!((half - TURN / 4.0).abs() < 0.1, "{half}");
    }

    #[test]
    fn buttons_rise_sink_and_hurry() {
        let up = |held: &[usize]| wish([0.0; 4], held).direction.y;
        assert_eq!(up(&[button::A]), 1.0);
        assert_eq!(up(&[button::A, button::RT]), 1.0);
        assert_eq!(up(&[button::LT]), -1.0);
        let fast = wish([0.0, -1.0, 0.0, 0.0], &[button::LB]);
        assert_eq!(fast.direction, Vec3::Z * HURRY);
    }

    #[test]
    fn a_press_counts_once() {
        let mut pads = Pads::default();
        let mut mode = |held: &[usize]| {
            pads.hear(&pad([0.0; 4], held));
            pads.take().mode
        };
        assert!(mode(&[button::Y]));
        assert!(!mode(&[button::Y]));
        assert!(!mode(&[]));
        assert!(mode(&[button::Y]));
    }

    #[test]
    fn a_lost_gamepad_lets_go() {
        let mut pads = Pads::default();
        pads.hear(&pad([1.0, 0.0, 0.0, 0.0], &[]));
        // Another one at rest does not hold it back.
        pads.hear(&Pad::default());
        assert_eq!(pads.take().direction, Vec3::X);
        assert_eq!(pads.take(), Wish::default());
    }
}
