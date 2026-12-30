//! At the wheel: gas and steering count from the vehicle, whichever way its driver looks. It takes bends slowly, as what
//! lies on a van would fall off, and backs out of what it stands against.

use crate::path::Three;

/// Steps in a second.
const STEPS: f64 = 60.0;
/// Metres a second on a straight way.
const FAST: f64 = 8.0;
/// Metres a second a second that the most delicate load on a van bears, with some to spare, and the tightest circle.
const GENTLE: f64 = 2.3;
const CIRCLE: f64 = 6.0;
/// Degrees off its way from which it turns by going back once something stops it, and at which it goes ahead again.
const BEHIND: f64 = 100.0;
const AHEAD: f64 = 50.0;
/// Steps for which it stands with the gas on until something holds it up, and for which it then goes back.
const HELD: u32 = 70;
const BACK: u32 = 100;
/// Steps after which it has turned long enough by going back.
const TURNS: u32 = 240;

/// Which way is from one place to another, in degrees, and how far that is from a heading: more than 0 is to the left.
fn off(at: Three, yaw: f64, to: Three) -> f64 {
    let way = (at[0] - to[0]).atan2(at[2] - to[2]).to_degrees();
    (way - yaw + 540.0).rem_euclid(360.0) - 180.0
}

#[derive(Default)]
pub struct Wheel {
    was: Option<Three>,
    /// Metres a second ahead.
    pub speed: f64,
    /// Gas on top, which grows while it is too slow: snow, sand and slopes take more than a road.
    push: f64,
    held: u32,
    back: u32,
    turns: u32,
    /// So often something has held it up.
    pub jams: usize,
}

impl Wheel {
    /// Sees where it is now. Once in every step.
    pub fn feel(&mut self, at: Three, yaw: f64) {
        let (s, c) = yaw.to_radians().sin_cos();
        // While a way is made it goes on, and then it seems to leap.
        let near = |was: &Three| (at[0] - was[0]).hypot(at[2] - was[2]) < 0.6;
        if let Some(was) = self.was.replace(at).filter(near) {
            let now = (-(at[0] - was[0]) * s - (at[2] - was[2]) * c) * STEPS;
            self.speed += (now - self.speed) * 0.15;
        }
    }

    /// Steering to the right and gas, from -1 to 1, on the way to a place, with so many metres left to the end and as
    /// fast as the bends after it allow. It is true if something has just stopped it.
    pub fn press(
        &mut self,
        at: Three,
        yaw: f64,
        to: Three,
        [left, most]: [f64; 2],
    ) -> ([f64; 2], bool) {
        let off = off(at, yaw, to);
        let side = (-off / 30.0).clamp(-1.0, 1.0);
        if self.back > 0 {
            self.back -= 1;
            // Backwards it turns the other way.
            return ([-side, -0.7], false);
        }
        if self.turns > 0 {
            self.turns -= 1;
            self.held = if self.speed.abs() < 0.3 {
                self.held + 1
            } else {
                0
            };
            if off.abs() < AHEAD {
                (self.turns, self.held) = (0, 0);
            } else if self.held > HELD {
                (self.turns, self.held) = (0, 0);
                self.jams += 1;
            }
            return ([-side.signum(), -0.7], false);
        }
        let bend = (1.0 - off.abs() / 70.0).clamp(0.25, 1.0);
        let goal = (FAST * bend).min(1.0 + left / 3.0).min(most);
        // The faster it is, the less it may turn.
        let turns = (GENTLE * CIRCLE / self.speed.powi(2).max(1.0)).min(1.0);
        let side = side.clamp(-turns, turns);
        let lacks = goal - self.speed;
        let grows = if lacks > 0.5 {
            1.0 / STEPS
        } else {
            -4.0 / STEPS
        };
        self.push = (self.push + grows).clamp(0.0, 1.0);
        let gas = match lacks < -1.5 {
            true => -0.25,
            // Full gas is for getting out of snow.
            false => (lacks / 3.0 + self.push).clamp(0.0, if self.speed < 1.0 { 1.0 } else { 0.6 }),
        };
        // Only full gas shows that something holds it up.
        self.held = if gas >= 1.0 && self.speed < 0.3 {
            self.held + 1
        } else {
            0
        };
        let stands = self.held > HELD;
        if stands {
            (self.held, self.push) = (0, 0.0);
            // With the goal behind it, it turns as it goes back. Else it only makes room.
            match off.abs() > BEHIND {
                true => self.turns = TURNS,
                false => self.back = BACK,
            }
            self.jams += 1;
        }
        ([side, gas], stands)
    }

    /// The gas that stops it, or None if it stands.
    pub fn brake(&self) -> Option<f64> {
        (self.speed.abs() > 0.6).then(|| -0.3 * self.speed.signum())
    }
}

/// How fast it may take a bend from one way to another, both as seen from above, that is so many metres long.
pub fn through_bend([a, b]: [[f64; 2]; 2], long: f64) -> f64 {
    let turn = (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
    (GENTLE * long / turn.abs().max(0.01)).sqrt().max(1.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A van as the game has it, more or less: it turns only while it goes, and a wall stops it.
    fn drives(yaw: f64, to: Three, wall: Option<f64>) -> (Three, usize) {
        let (mut wheel, mut at, mut yaw, mut v) = (Wheel::default(), [0.0; 3], yaw, 0.0_f64);
        for step in 0..60 * 60 {
            wheel.feel(at, yaw);
            let left = (to[0] - at[0]).hypot(to[2] - at[2]);
            if left < 4.0 {
                return (at, step);
            }
            let ([side, gas], _) = wheel.press(at, yaw, to, [left, FAST]);
            v = (v + gas * 5.0 / STEPS).clamp(-6.0, 20.0) * 0.998;
            // The tightest circle has a radius of 6 m.
            yaw -= (v * side / 6.0 / STEPS).to_degrees();
            let (s, c) = yaw.to_radians().sin_cos();
            let next = [at[0] - s * v / STEPS, 0.0, at[2] - c * v / STEPS];
            // A short wall right across the way, from x = -1.5 to 1.5.
            if wall.is_some_and(|z| at[2] > z && next[2] <= z && next[0].abs() < 1.5) {
                v = 0.0;
            } else {
                at = next;
            }
        }
        panic!("it is at {at:?} after a minute, on its way to {to:?}");
    }

    #[test]
    fn it_comes_there_whichever_way_it_stands() {
        for yaw in [0.0, 45.0, -90.0, 135.0, 180.0, -170.0] {
            for to in [[0.0, 0.0, -60.0], [25.0, 0.0, 10.0], [-8.0, 0.0, 3.0]] {
                drives(yaw, to, None);
            }
        }
    }

    #[test]
    fn it_turns_by_going_ahead_and_goes_back_only_if_something_stops_it() {
        let mut wheel = Wheel::default();
        // It never moves, and the goal is behind it.
        let gas: Vec<f64> = (0..400)
            .map(|_| {
                wheel.feel([0.0; 3], 0.0);
                wheel.press([0.0; 3], 0.0, [3.0, 0.0, 30.0], [30.0, FAST]).0[1]
            })
            .collect();
        let held = HELD as usize;
        assert!(gas[10] > 0.0 && gas[held + 60] < 0.0 && gas[2 * held + 90] > 0.0);
        assert!(wheel.jams >= 2);
    }

    #[test]
    fn it_is_gentle_with_its_loads() {
        assert!(through_bend([[1.0, 0.0], [1.0, 0.0]], 7.0) > FAST);
        let right_angle = through_bend([[1.0, 0.0], [0.0, 1.0]], 7.0);
        assert!((2.0..4.0).contains(&right_angle), "{right_angle}");
        let mut wheel = Wheel {
            speed: 7.0,
            ..Wheel::default()
        };
        let ([side, gas], _) = wheel.press([0.0; 3], 0.0, [10.0, 0.0, -5.0], [50.0, FAST]);
        assert!(side * 49.0 / CIRCLE <= GENTLE + 0.01, "{side}");
        assert!((-0.3..0.0).contains(&gas), "{gas}");
    }

    #[test]
    fn it_knows_left_from_right() {
        let mut wheel = Wheel::default();
        // Yaw 0 looks north, where z falls, and east is to the right.
        let ([side, gas], _) = wheel.press([0.0; 3], 0.0, [10.0, 0.0, -20.0], [22.0, FAST]);
        assert!(side > 0.5 && gas > 0.0, "{side} {gas}");
    }

    #[test]
    fn it_backs_out_of_what_holds_it_up() {
        let mut wheel = Wheel::default();
        let to = [0.0, 0.0, -50.0];
        let mut stood = false;
        for _ in 0..HELD + 5 {
            wheel.feel([0.0; 3], 0.0);
            stood |= wheel.press([0.0; 3], 0.0, to, [50.0, FAST]).1;
        }
        assert!(stood && wheel.jams == 1);
        assert!(wheel.press([0.0; 3], 0.0, to, [50.0, FAST]).0[1] < 0.0);
        // The game's tool puts such a place out of the way. Here the goal is moved for it.
        drives(0.0, [20.0, 0.0, -30.0], Some(-6.0));
    }
}
