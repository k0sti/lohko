use lohko_aquarium::{
    Cause, LEVELS, Stage,
    function::{Lone, Net, SAID, SAID_ROCK, World, coarser, truth, truths},
    land,
};

fn world(net: &Net, seed: u32, stage: Stage) -> World<'_> {
    World {
        net,
        seed,
        cause: Cause::drawn(seed, stage),
    }
}

/// A cell made alone is the same as in the whole tank, bit for bit, and takes far fewer cells.
#[test]
fn a_cell_alone_is_as_in_the_whole() {
    let net = Net::new(3);
    let levels = world(&net, 9, Stage::Beasts).levels(LEVELS);
    let mut lone = Lone::new(world(&net, 9, Stage::Beasts));
    for at in [[0, 0, 0], [31, 31, 31], [17, 5, 22], [8, 30, 1]] {
        let i = (at[1] * 32 + at[2]) * 32 + at[0];
        assert_eq!(lone.said(LEVELS, at), levels[LEVELS].said(i), "{at:?}");
    }
    let all: usize = (1..=LEVELS).map(|l| 1 << (3 * l)).sum();
    assert!(
        lone.made() * 20 < all,
        "{} cells for four, of {all}",
        lone.made()
    );
}

/// The function is the same whoever asks: same seed and cause, same tank.
#[test]
fn a_seed_gives_one_world() {
    let net = Net::new(3);
    assert_eq!(
        world(&net, 4, Stage::Beasts).tank(),
        world(&net, 4, Stage::Beasts).tank()
    );
}

/// Every level of what a tank is holds the same in sum: a coarse cell is the mean of its parts.
#[test]
fn levels_of_a_tank_agree() {
    let tank = land::grown(6, Cause::drawn(6, Stage::Beasts), 60);
    let levels = truths(&tank);
    assert_eq!(levels.len(), LEVELS + 1);
    assert_eq!(levels[0].len(), SAID);
    let fine = truth(&tank);
    let rock = fine
        .as_chunks::<SAID>()
        .0
        .iter()
        .map(|c| f64::from(c[SAID_ROCK]))
        .sum::<f64>()
        / tank.what.len() as f64;
    assert!((f64::from(levels[0][SAID_ROCK]) - rock).abs() < 1e-4);
    assert_eq!(coarser(32, &fine), levels[LEVELS - 1]);
}

/// The numbers that are kept in the crate are a function that was taught: it knows where the
/// rock of a tank is, though nobody told it but in lessons with other tanks.
#[test]
fn the_taught_function_knows_the_land() {
    let net = Net::taught();
    let mut same = 0;
    let mut all = 0;
    for seed in [11, 12, 13] {
        let cause = Cause::drawn(seed, Stage::Sand);
        let made = World {
            net: &net,
            seed,
            cause,
        }
        .tank();
        let grown = land::grown(seed, cause, 0);
        same += made
            .what
            .iter()
            .zip(&grown.what)
            .filter(|(a, b)| a == b)
            .count();
        all += made.what.len();
    }
    assert!(
        same * 100 >= all * 90,
        "{same} of {all} cells are as the procedure makes them"
    );
}

/// A tank that the function made is one that the rules can go on with: it has life, and after
/// many steps still the same matter.
#[test]
fn a_made_tank_lives() {
    let net = Net::taught();
    let mut tank = world(&net, 21, Stage::Beasts).tank();
    let (matter, life) = (tank.matter(), tank.count().life);
    assert!(life > 50, "only {life} cells live in a tank that was made");
    for _ in 0..200 {
        tank.step();
    }
    assert_eq!(tank.matter(), matter);
    assert!(tank.count().life > 50);
}

#[test]
fn a_picture_is_a_png() {
    let tank = land::grown(1, Cause::drawn(1, Stage::Sand), 0);
    let png = tank.picture(64, 0).png();
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
}
