//! Islands that are made from a number.

use std::collections::BTreeMap;

use lohko_terrain::{
    drawn::Map,
    island::island,
    params::{Biome, Param, Params},
    terrain::SEA_METRES,
    world::Land,
};

const MIDDLE: [i32; 2] = [2_055_120, 2_300_620];
const RADIUS: i32 = 6000;

fn land(seed: u32) -> Land {
    let mut params = Params::default();
    params.set(Param::Seed, f64::from(seed));
    let mut land = Land::new(&params, None);
    let map = island(seed, MIDDLE, RADIUS).unwrap();
    land.terrain.draw(map.into());
    land
}

/// What is at places so many metres apart, in rows: the biome, if it is land.
fn seen(land: &Land, reach: i32, apart: i32) -> (usize, Vec<Option<Biome>>) {
    let side = 2 * reach / apart;
    let of = |n: i32| {
        let [x, z] =
            [n % side, n / side].map(|v| f64::from(v * apart - reach) + f64::from(apart) / 2.0);
        let (x, z) = (f64::from(MIDDLE[0]) + x, f64::from(MIDDLE[1]) + z);
        let (height, climate) = land.terrain.ground(x, z, f64::from(apart));
        (height > SEA_METRES).then_some(climate.biome)
    };
    (side as usize, (0..side * side).map(of).collect())
}

fn seen_wide(land: &Land) -> (usize, Vec<Option<Biome>>) {
    seen(land, 60_000, 400)
}

#[test]
fn every_island_has_every_biome() {
    let made = |seed: u32| {
        let land = land(seed);
        let (side, seen) = seen(&land, 10_000, 200);
        let all = seen.iter().flatten().count();
        let mut count = BTreeMap::<usize, usize>::new();
        for biome in seen.iter().flatten() {
            *count.entry(*biome as usize).or_default() += 1;
        }
        for biome in Biome::ALL {
            let own = count.get(&(biome as usize)).copied().unwrap_or(0) as f64 / all as f64;
            // Towns take land of the others, and stand where there is room.
            let least = if biome == Biome::City { 0.0 } else { 0.015 };
            assert!(
                own >= least,
                "{biome:?} has {own:.3} of the island of {seed}"
            );
        }
        // It is one: nearly all of the land hangs together, though rivers cut it.
        let start = (0..seen.len())
            .find(|n| seen[*n].is_some() && n % side == side / 2 && n / side >= side / 2);
        let mut known = vec![false; seen.len()];
        let mut left = vec![start.expect("land in the middle")];
        let mut together = 0;
        while let Some(n) = left.pop() {
            if known[n] || seen[n].is_none() {
                continue;
            }
            known[n] = true;
            together += 1;
            // Around it is sea, so none is at a side.
            left.extend(
                [n - side, n, n + side]
                    .iter()
                    .flat_map(|n| [n - 1, *n, n + 1]),
            );
        }
        assert!(
            together as f64 > 0.92 * all as f64,
            "{together} of {all} for {seed}"
        );
        // And no other land is near it.
        let (side, wide) = seen_wide(&land);
        let out = |n: usize| {
            [n % side, n / side]
                .iter()
                .any(|v| (*v as f64 - side as f64 / 2.0).abs() > 25.0)
        };
        assert!(
            (0..wide.len()).all(|n| wide[n].is_none() || !out(n)),
            "more land by {seed}"
        );
        let area = all as f64 * 0.04;
        assert!((50.0..140.0).contains(&area), "{area} km2 for {seed}");
    };
    std::thread::scope(|s| {
        for seed in 1..=16 {
            s.spawn(move || made(seed));
        }
    });
}

#[test]
fn an_island_is_the_same_from_a_file() {
    let mut params = Params::default();
    params.set(Param::Seed, 12.0);
    let map = island(12, MIDDLE, RADIUS).unwrap();
    let read = Map::read(&map.write()).unwrap();
    let [own, filed] = [map, read].map(|map| {
        let mut land = Land::new(&params, None);
        land.terrain.draw(map.into());
        land.terrain
    });
    let [x, z] = MIDDLE.map(f64::from);
    // Also its towns, and the sea around it.
    let [low, high] = [-6000.0, 6000.0].map(|v| [x + v, z + v]);
    let towns = own.cities(low, high);
    assert!(!towns.is_empty());
    assert_eq!(towns, filed.cities(low, high));
    for n in 0..900 {
        let [i, j] = [n % 30, n / 30].map(|v| f64::from(v) * 1700.0 - 25_000.0);
        let step = 32.0;
        assert_eq!(
            own.ground(x + i, z + j, step).0,
            filed.ground(x + i, z + j, step).0
        );
    }
}
