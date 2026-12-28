//! Regions without trees.

use lohko_terrain::{
    landscape::{Clearing, Terrain},
    materials::{LEAVES, WOOD},
    params::Params,
    plants::{cells::Forest, models::Forms},
    terrain::METRE,
    world::Land,
};

const WIDE: i32 = 120;
/// In a wood.
const CORNER: [f64; 2] = [2_055_040.0, 2_300_540.0];

fn clearings() -> Vec<Clearing> {
    let [x, z] = CORNER;
    let one = |middle, half, round| Clearing {
        middle,
        half,
        round,
    };
    vec![
        one([x + 30.0, z + 30.0], [20.0; 2], true),
        one([x + 85.0, z + 80.0], [25.0, 12.0], false),
    ]
}

#[test]
fn no_tree_stands_in_a_clearing_or_reaches_into_it() {
    let params = Params::default();
    let forms = Forms::default();
    let whole = Terrain::new(&params);
    let mut cleared = Terrain::new(&params);
    cleared.clearings = clearings();
    let low = CORNER.map(|v| v as i32 * METRE);
    // The land itself, and coarser ones as they are seen from far away.
    for lod in [25, 23, 22] {
        let feet = |terrain: &Terrain| {
            let trees = Forest::new(&forms).near(terrain, lod, low, WIDE * METRE);
            let feet = trees.iter().map(|t| [t.at[0], t.at[2]]);
            feet.collect::<Vec<_>>()
        };
        let (all, left) = (feet(&whole), feet(&cleared));
        let inside = |at: &&[f64; 2]| clearings().iter().any(|c| c.meets(**at, 0.0));
        assert!(all.iter().filter(inside).count() > 0, "{lod}: {all:?}");
        assert_eq!(left.iter().filter(inside).count(), 0, "{lod}");
        // The others stay where they were.
        assert!(!left.is_empty() && left.iter().all(|at| all.contains(at)));
    }
}

#[test]
fn nothing_of_a_tree_is_over_a_clearing() {
    let params = Params::default();
    let count = |clearings| {
        let mut land = Land::new(&params, Some(&Forms::default())).cleared(clearings);
        let mut wood = 0;
        for n in 0..40 * 40 {
            let [x, z] = [
                CORNER[0] + 10.0 + f64::from(n % 40),
                CORNER[1] + 10.0 + f64::from(n / 40),
            ];
            if (x - CORNER[0] - 30.0).hypot(z - CORNER[1] - 30.0) > 19.0 {
                continue;
            }
            let floor = land.terrain.floor(x, 4_194_304.0, z);
            for up in 1..30 {
                let at = [x, floor + f64::from(up), z].map(|v| (v * f64::from(METRE)) as i32);
                let is_tree = |m: &u16| WOOD == *m || LEAVES == *m;
                wood += usize::from(land.holds(at).filter(is_tree).is_some());
            }
        }
        wood
    };
    assert!(count(Vec::new()) > 0);
    assert_eq!(count(clearings()), 0);
}
