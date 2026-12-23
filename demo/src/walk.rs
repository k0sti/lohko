//! Walking on the huge terrain, in first person.

use glam::{DVec3, Vec3};

use crate::{landscape::Terrain, terrain::SEA_METRES};

/// Height of the eyes over the feet, in metres.
pub const EYE: f64 = 1.7;
/// Metres per second, without hurry.
const SPEED: f64 = 4.5;
const GRAVITY: f64 = 9.81;
/// Metres per second up, enough for a jump of about 1.2 m.
const JUMP: f64 = 4.9;
/// Steeper ground than this, up over ahead, is a wall.
const STEEPEST: f64 = 1.6;
/// How far ahead steepness is measured, and the farthest that is walked at once.
const AHEAD: f64 = 0.5;
/// Feet follow ground that falls away by less than this, instead of falling.
const STEP: f64 = 0.4;

#[derive(Clone, Copy, Debug, Default)]
pub struct Walker {
    /// Metres per second up.
    rising: f64,
}

/// Top of the ground or water under feet at a place, as drawn with the finest cells.
pub fn ground(terrain: &Terrain, feet: DVec3) -> f64 {
    let floor = terrain.floor(feet.x, feet.y + STEP, feet.z);
    floor.max(SEA_METRES)
}

impl Walker {
    /// Move eyes for some seconds: `wish` is right, up and forward, looking along `yaw`.
    /// More than 1 is running, and up is a jump.
    pub fn go(
        &mut self,
        terrain: &Terrain,
        eyes: DVec3,
        yaw: f32,
        wish: Vec3,
        seconds: f64,
    ) -> DVec3 {
        let mut feet = eyes - DVec3::Y * EYE;
        let (s, c) = yaw.sin_cos();
        let ahead = Vec3::new(c, 0.0, -s) * wish.x + Vec3::new(-s, 0.0, -c) * wish.z;
        let way = ahead.as_dvec3() * SPEED * seconds;
        let parts = (way.length() / AHEAD).ceil().max(1.0);
        for _ in 0..parts as usize {
            // Along a wall if not through it.
            for by in [DVec3::X * way.x, DVec3::Z * way.z] {
                let by = by / parts;
                if by != DVec3::ZERO && self.free(terrain, feet, by.normalize()) {
                    feet += by;
                    // Up a slope at once, and down it without falling.
                    let floor = ground(terrain, feet);
                    if feet.y < floor || (self.rising == 0.0 && feet.y - floor < STEP) {
                        feet.y = floor;
                        self.rising = self.rising.max(0.0);
                    }
                }
            }
        }

        let floor = ground(terrain, feet);
        if feet.y <= floor {
            feet.y = floor;
            self.rising = if wish.y > 0.0 { JUMP } else { 0.0 };
        }
        if feet.y > floor || self.rising > 0.0 {
            let before = self.rising;
            self.rising -= GRAVITY * seconds;
            let up = (before + self.rising) / 2.0 * seconds;
            // Heads stop at a ceiling, over which there is other ground.
            if up > 0.0 && ground(terrain, feet + DVec3::Y * (up + EYE)) > feet.y + EYE {
                self.rising = 0.0;
            } else {
                feet.y += up;
            }
            if feet.y <= floor {
                (feet.y, self.rising) = (floor, 0.0);
            }
        }
        feet + DVec3::Y * EYE
    }

    fn free(&self, terrain: &Terrain, feet: DVec3, along: DVec3) -> bool {
        let there = ground(terrain, feet + along * AHEAD);
        // In the air, what is under the feet is no obstacle.
        there - feet.y <= STEEPEST * AHEAD
    }
}
