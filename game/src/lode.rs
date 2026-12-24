//! What lies in the land to be dug: lumps of each material that the place has, near where the
//! ship is.

use glam::Vec3;

use crate::{levels::Luck, place::Site};

/// How much there is in one, and how much comes out at a time.
pub const MUCH: i64 = 24;
pub const BITE: i64 = 2;
/// Seconds between bites.
pub const CHEWS: f32 = 0.35;
/// A robot digs what is this near its middle, in metres.
pub const NEAR: f32 = 2.4;
/// Lumps of each material, and metres between any two.
const EACH: usize = 5;
const APART: f32 = 6.0;
/// Metres from the ship: nearer ones are looked for first.
const FAR: [f32; 2] = [35.0, 230.0];
/// Floating rocks are this much over the sea, and half as wide as that.
const HIGH: [f32; 2] = [16.0, 34.0];
pub const ROCK: Vec3 = Vec3::new(5.0, 1.2, 5.0);

#[derive(Clone, Debug)]
pub struct Lode {
    /// On the ground.
    pub place: Vec3,
    pub material: String,
    pub left: i64,
    /// It lies on a rock in the air.
    pub floats: bool,
}

/// Always the same for a place and its number.
pub fn lodes(site: &Site, materials: &[String], in_air: bool) -> Vec<Lode> {
    let Some((berth, _)) = site.berth else {
        return Vec::new();
    };
    let mut luck = Luck::new(site.origin().x as u32 ^ (site.origin().z as u32).rotate_left(16));
    let mut all: Vec<Lode> = Vec::new();
    if materials.is_empty() {
        return all;
    }
    let count = materials.len() * EACH;
    for i in 0..12_000 {
        if all.len() == count {
            break;
        }
        let far = FAR[0] + (FAR[1] - FAR[0]) * (i as f32 / 4000.0).min(1.0);
        let [x, z] = [berth.x, berth.z].map(|v| v + luck.within([-far, far]));
        let sea = site.sea();
        let ground = site.ground(x, z);
        let place = if in_air {
            let high = sea.max(ground) + luck.within(HIGH);
            Vec3::new(x, high, z)
        } else {
            Vec3::new(x, ground, z)
        };
        let steep = [(3.0, 0.0), (0.0, 3.0)]
            .map(|(a, b)| (site.ground(x + a, z + b) - ground).abs())
            .into_iter()
            .fold(0.0, f32::max);
        let dry = in_air || ground > sea + 0.4 && steep < 2.5;
        let gap = if in_air { 3.0 * ROCK.x } else { APART };
        let free = all.iter().all(|l| l.place.distance(place) > gap);
        if dry && free && place.distance(berth) > 14.0 {
            all.push(Lode {
                place,
                material: materials[all.len() % materials.len()].clone(),
                left: MUCH,
                floats: in_air,
            });
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shore_has_some_of_all() {
        let materials: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        for seed in 0..8 {
            let site = Site::shore(seed, &[]);
            let found = lodes(&site, &materials, false);
            for material in &materials {
                let some = found.iter().filter(|l| l.material == *material).count();
                assert!(some >= 2, "{seed}: {some} of {material}");
            }
        }
    }
}
