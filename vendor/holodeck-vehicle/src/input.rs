//! The raw inputs the simulation takes each tick. Every control set, from full manual to full
//! auto, ends up producing exactly this, so the vehicle model never knows who is driving.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RawInput {
    /// −1 (full left) … 1 (full right)
    pub steer: f32,
    /// 0 … 1
    pub throttle: f32,
    /// 0 … 1
    pub brake: f32,
    /// 0 … 1, analog, rear wheels only
    pub handbrake: f32,
    /// 0 (pedal up, engaged) … 1 (pedal down, disengaged)
    pub clutch: f32,
    /// Sequential gearbox events this tick.
    #[serde(default)]
    pub shift_up: bool,
    #[serde(default)]
    pub shift_down: bool,
}

impl RawInput {
    pub fn clamped(mut self) -> Self {
        let fin = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
        self.steer = fin(self.steer, -1.0, 1.0);
        self.throttle = fin(self.throttle, 0.0, 1.0);
        self.brake = fin(self.brake, 0.0, 1.0);
        self.handbrake = fin(self.handbrake, 0.0, 1.0);
        self.clutch = fin(self.clutch, 0.0, 1.0);
        self
    }

    /// Compact encoding for input logs: 5 floats quantized to 1/1000 and shift bits.
    pub fn encode(&self) -> [i16; 6] {
        let q = |v: f32| (v * 1000.0).round() as i16;
        [
            q(self.steer),
            q(self.throttle),
            q(self.brake),
            q(self.handbrake),
            q(self.clutch),
            (self.shift_up as i16) | ((self.shift_down as i16) << 1),
        ]
    }

    pub fn decode(e: [i16; 6]) -> Self {
        let f = |v: i16| v as f32 / 1000.0;
        RawInput {
            steer: f(e[0]),
            throttle: f(e[1]),
            brake: f(e[2]),
            handbrake: f(e[3]),
            clutch: f(e[4]),
            shift_up: e[5] & 1 != 0,
            shift_down: e[5] & 2 != 0,
        }
    }

    /// Quantize to the log encoding, so live play and replay see the same values.
    pub fn quantized(&self) -> Self {
        Self::decode(self.clamped().encode())
    }
}

impl RawInput {
    /// World input order: steer, throttle, brake, handbrake, clutch, shift bits.
    pub fn from_values(values: &[f32]) -> Self {
        let v = |i| values.get(i).copied().unwrap_or(0.0);
        let bits = v(5) as i16;
        Self {
            steer: v(0),
            throttle: v(1),
            brake: v(2),
            handbrake: v(3),
            clutch: v(4),
            shift_up: bits & 1 != 0,
            shift_down: bits & 2 != 0,
        }
        .quantized()
    }
    pub fn values(self) -> Vec<f32> {
        let q = self.quantized();
        vec![
            q.steer,
            q.throttle,
            q.brake,
            q.handbrake,
            q.clutch,
            (q.shift_up as u8 | ((q.shift_down as u8) << 1)) as f32,
        ]
    }
}
