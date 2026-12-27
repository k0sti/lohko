//! Wood and leaves as cells see them.

use glam::Vec3;

use super::{BARK, Cell, LEAF, Look};
use crate::landscape::hash;

/// Where a cell is, as seen by a shape.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Hit {
    Outside,
    /// The surface may pass through, but the middle is outside.
    Near,
    /// Too thin to have the middle, but shown.
    Line,
    /// The surface may pass through, and the middle is inside.
    Within,
    Inside,
}

/// A piece of wood, with a radius at each end. `flare` widens its start into roots, and
/// `long` has it fill cells also where it is thinner than they are.
pub fn limb(
    [from, to]: [Vec3; 2],
    radius: [f32; 2],
    flare: bool,
    long: bool,
    middle: Vec3,
    half: f32,
) -> Hit {
    let whole = to - from;
    let t = (middle - from).dot(whole) / whole.length_squared().max(1e-12);
    let t = t.clamp(0.0, 1.0);
    let away = (middle - from - whole * t).length();
    let mut radius = radius[0] + (radius[1] - radius[0]) * t;
    if flare {
        let low = (1.0 - t * 7.0).max(0.0);
        radius *= 1.0 + 0.7 * low * low;
    }
    let corner = half * 1.733;
    if away > radius + corner {
        Hit::Outside
    } else if away < radius - corner {
        Hit::Inside
    } else {
        // This far from the middle, a line at any angle leaves no gaps.
        let thin = if long { 1.42 * half } else { 0.0 };
        match away {
            a if a < radius => Hit::Within,
            a if a < thin => Hit::Line,
            _ => Hit::Near,
        }
    }
}

/// A cluster of leaves.
pub struct Lump {
    pub at: Vec3,
    pub size: Vec3,
    pub id: u32,
    pub rough: f32,
    /// How much of it is gone, 0 to 1.
    pub withered: f32,
}

impl Lump {
    /// `finely` if it matters whether the middle of a cell on the surface is inside.
    pub fn hit(&self, middle: Vec3, half: f32, finely: bool) -> Hit {
        let place = (middle - self.at) / self.size;
        let away = place.length();
        let corner = half * 1.733 / self.size.min_element();
        if away > 1.0 + corner {
            return Hit::Outside;
        }
        let least = 1.0 - self.rough - self.withered;
        if away < least - corner {
            return Hit::Inside;
        }
        if least <= -corner && self.withered >= 1.0 {
            return Hit::Outside;
        }
        // Noise is slow, and matters only near the surface.
        if away < least || away >= 1.0 || !finely {
            return if away < least { Hit::Within } else { Hit::Near };
        }
        let edge = 1.0 - self.rough * lumps(place * 3.0, self.id) - self.withered;
        if away < edge { Hit::Within } else { Hit::Near }
    }
}

/// What a cell with these in it looks like. `green` wood has the colour of leaves.
pub fn look(wood: Hit, leaves: Hit, shade: f32, cell: Cell, green: bool) -> Look {
    let grain = cell.grain();
    let bark = if green {
        LEAF + 1 + (grain % 3) as u16
    } else {
        BARK + (grain % 4) as u16
    };
    // Lighter where the sun gets to, and a little by chance.
    let light = 2.6 - 3.0 * shade + (grain % 256) as f32 / 160.0;
    let leaf = LEAF + light.clamp(0.0, 3.0) as u16;
    match (wood, leaves) {
        (Hit::Inside, _) => Look::Full(if green { LEAF + 2 } else { BARK + 1 }),
        (Hit::Outside, Hit::Inside) => Look::Full(LEAF + 1),
        (Hit::Outside, Hit::Outside) => Look::Empty,
        (Hit::Within, _) => Look::Open(Some(bark)),
        // Leaves hide thin wood, also from afar.
        (_, Hit::Within | Hit::Inside) => Look::Open(Some(leaf)),
        (Hit::Line, _) => Look::Open(Some(bark)),
        _ => Look::Open(None),
    }
}

/// Smooth noise from 0 to 1.
fn lumps(place: Vec3, id: u32) -> f32 {
    let low = place.floor();
    let t = place - low;
    let t = t * t * (3.0 - 2.0 * t);
    let [x, y, z] = low.to_array().map(|v| v as i32);
    let corner = |i: i32| {
        let h = hash(x + (i & 1) + 1024 * (y + (i >> 1 & 1)), z + (i >> 2), id);
        (h >> 8) as f32 / (1 << 24) as f32
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let row = |i: i32| mix(corner(i), corner(i + 1), t.x);
    mix(mix(row(0), row(2), t.y), mix(row(4), row(6), t.y), t.z)
}
