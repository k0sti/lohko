//! A cove to cut into polygons: a beach, slopes of soil, a cliff of rock in beds, and boulders.
//! Every place has a depth in metres, over 0 in the ground, and the ground a material.

use glam::{DVec2, DVec3, dvec2, dvec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Material {
    Sand,
    Soil,
    Rock,
}

impl Material {
    pub const ALL: [Self; 3] = [Self::Sand, Self::Soil, Self::Rock];
}

/// Height of the sea.
pub const SEA: f64 = 0.3;
const BEDS: i32 = 4;
const BED: f64 = 1.65;

struct Boulder {
    middle: DVec3,
    reach: f64,
    /// Directions, and how far each side is from the middle.
    sides: Vec<(DVec3, f64)>,
}

pub struct Land {
    boulders: Vec<Boulder>,
}

/// A number from 0 to 1 for whole numbers.
pub fn chance(x: i32, y: i32, z: i32) -> f64 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ (z as u32).wrapping_mul(0xC2B2_AE3D);
    for _ in 0..2 {
        h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    }
    f64::from(h ^ h >> 15) / f64::from(u32::MAX)
}

fn ramp(v: f64, from: f64, to: f64) -> f64 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth noise, -1 to 1.
pub fn waves(p: DVec2, salt: i32) -> f64 {
    let (low, t) = (p.floor(), p - p.floor());
    let t = t * t * (3.0 - 2.0 * t);
    let at = |i, j| chance(low.x as i32 + i, salt, low.y as i32 + j) * 2.0 - 1.0;
    let row = |j| at(0, j) + (at(1, j) - at(0, j)) * t.x;
    row(0) + (row(1) - row(0)) * t.y
}

/// Noise made of flat triangles, -1 to 1: what breaks rock into sides with edges between.
fn facets(p: DVec2, salt: i32) -> f64 {
    let skew = (p.x + p.y) * 0.366_025_4;
    let q = p + skew;
    let (low, t) = (q.floor(), q - q.floor());
    let at = |i, j| chance(low.x as i32 + i, salt, low.y as i32 + j) * 2.0 - 1.0;
    let (a, b, c) = (
        at(0, 0),
        at(1, 1),
        if t.x > t.y { at(1, 0) } else { at(0, 1) },
    );
    if t.x > t.y {
        a + (c - a) * t.x + (b - c) * t.y
    } else {
        a + (c - a) * t.y + (b - c) * t.x
    }
}

impl Land {
    pub fn new() -> Self {
        let mut all = Self {
            boulders: Vec::new(),
        };
        let mut places = vec![
            (dvec2(8.0, 7.5), 2.1),
            (dvec2(11.0, 4.5), 1.5),
            (dvec2(1.5, 7.0), 0.95),
            (dvec2(-5.5, 6.0), 0.9),
            (dvec2(-4.5, 11.0), 0.9),
            (dvec2(9.5, -17.5), 1.7),
            (dvec2(13.0, -19.0), 2.0),
            (dvec2(1.0, -18.5), 1.1),
        ];
        for n in 0..46 {
            let r = |k| chance(n, k, 77);
            let size = 0.16 + 0.55 * r(3).powi(3);
            places.push((dvec2(-13.0 + 26.0 * r(1), -14.0 + 22.0 * r(2)), size));
        }
        for (n, (at, size)) in (0..).zip(places) {
            let y = all.ground(at).0 + size * 0.25;
            let sides = (0..15).map(|k| {
                // Evenly around, then moved a little.
                let up = 1.0 - (f64::from(k) + 0.5) * 2.0 / 15.0;
                let turn = f64::from(k) * 2.399_963 + 6.3 * chance(n, 1, 5);
                let flat = (1.0 - up * up).sqrt();
                let by = |a| (chance(n, k, a) - 0.5) * 0.7;
                let to = dvec3(
                    flat * turn.cos() + by(1),
                    up + by(2),
                    flat * turn.sin() + by(3),
                );
                (to.normalize(), size * (0.72 + 0.3 * chance(n, k, 4)))
            });
            all.boulders.push(Boulder {
                middle: dvec3(at.x, y, at.y),
                reach: size * 1.7,
                sides: sides.collect(),
            });
        }
        all
    }

    /// How far a place is behind the edge of the cliff, in metres.
    fn behind(p: DVec2) -> f64 {
        let edge = |x: f64| {
            -23.0
                + 15.0 * ramp(-x, 13.0, 27.0)
                + 9.0 * ramp(x, 17.0, 31.0)
                + 1.6 * waves(dvec2(x / 9.0, 0.0), 1)
        };
        let slope = (edge(p.x + 0.5) - edge(p.x - 0.5)).abs();
        (edge(p.x) - p.y) / (1.0 + slope * slope).sqrt()
    }

    /// Height of what is soft, before the cliff, and whether it is sand.
    fn ground(&self, p: DVec2) -> (f64, bool) {
        let c = -Self::behind(p);
        let beach = 0.35 + 1.5 * ramp(-p.y, -9.0, 16.0) - 1.6 * ramp(p.y, 7.0, 16.0)
            + 0.07 * waves(p / 2.7, 2);
        // Slopes of soil under the cliff.
        let slope = 2.2 * (1.0 - ramp(c, 0.0, 8.5 + 1.5 * waves(p / 5.0, 3)));
        let lumps = 0.35 * waves(p / 1.9, 4) * ramp(slope, 0.1, 1.2);
        (beach + slope + lumps, slope < 0.12)
    }

    fn rock(p: DVec3) -> f64 {
        let flat = dvec2(p.x, p.z);
        let behind = Self::behind(flat);
        if behind < -4.0 {
            return behind + 2.0;
        }
        let top = |k: i32| {
            1.6 + BED * f64::from(k)
                + 0.22 * facets(flat / 3.1, 40 + k)
                + 0.5 * f64::from(k == BEDS) * waves(flat / 7.0, 9)
        };
        let mut deepest = f64::MIN;
        for k in 0..BEDS {
            // Beds of whole stones, each some way in or out.
            let stone = facets(flat / 2.6 + f64::from(k) * 7.3, 20 + k);
            let chips = facets(flat / 0.9, 30 + k);
            let out =
                1.25 * stone + 0.2 * chips - 0.6 * f64::from(k) + 1.1 * (chance(k, 3, 3) - 0.5);
            let front = (behind + out) * 0.75;
            let floor = if k == 0 { f64::MAX } else { p.y - top(k) + 0.6 };
            deepest = deepest.max(front.min(floor).min(top(k + 1) - p.y));
        }
        deepest
    }

    fn boulder(&self, p: DVec3) -> f64 {
        let depth = |b: &Boulder| {
            let away = p - b.middle;
            let near = b.reach - away.length();
            if near < -0.6 {
                return near;
            }
            let sides = b.sides.iter().map(|(to, far)| far - to.dot(away));
            sides.fold(f64::MAX, f64::min)
        };
        self.boulders.iter().map(depth).fold(f64::MIN, f64::max)
    }

    pub fn at(&self, p: DVec3) -> (f64, Material) {
        let flat = dvec2(p.x, p.z);
        let rock = Self::rock(p).max(self.boulder(p));
        let (height, sand) = self.ground(flat);
        let mut soft = (height - p.y) * 0.9;
        let behind = Self::behind(flat);
        let mut sandy = sand;
        if behind > 0.0 {
            // Soil on the rock, from some way behind its edge.
            let start = 1.8 + 1.3 * waves(flat / 3.0, 6);
            let top = 1.6 + BED * f64::from(BEDS) - 0.45
                + 1.0 * ramp(behind, start, start + 2.5)
                + 0.5 * waves(flat / 7.0, 9)
                + 0.12 * waves(flat / 1.7, 8);
            let own = (top - p.y).min((behind - start - 1.6) * 0.5);
            if own > soft {
                (soft, sandy) = (own, false);
            }
        }
        let material = match (rock > 0.0, sandy) {
            (true, _) => Material::Rock,
            (_, true) => Material::Sand,
            _ => Material::Soil,
        };
        (rock.max(soft), material)
    }

    pub fn depth(&self, p: DVec3) -> f64 {
        self.at(p).0
    }

    /// Out of the ground.
    pub fn normal(&self, p: DVec3) -> DVec3 {
        const STEP: f64 = 0.004;
        let along = |by: DVec3| self.depth(p - by * STEP) - self.depth(p + by * STEP);
        dvec3(along(DVec3::X), along(DVec3::Y), along(DVec3::Z)).normalize_or(DVec3::Y)
    }
}
