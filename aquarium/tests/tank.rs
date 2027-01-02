use lohko_aquarium::{
    Cause, Stage, land,
    life::{Gene, HOLD},
    tank::{LIFE, ROCK, SAND, Tank, WATER},
};

fn grown(seed: u32, stage: Stage, age: u32) -> Tank {
    land::grown(seed, Cause::drawn(seed, stage), age)
}

/// Nothing is made and nothing is lost, whatever lives and dies.
#[test]
fn matter_stays() {
    for seed in [1, 2, 3] {
        let mut tank = grown(seed, Stage::Beasts, 0);
        let matter = tank.matter();
        assert!(matter > 10_000);
        for _ in 0..300 {
            tank.step();
            assert_eq!(tank.matter(), matter, "seed {seed}, step {}", tank.tick);
        }
        assert!(tank.count().life > 0, "seed {seed} has nothing alive");
    }
}

#[test]
fn a_seed_gives_one_tank() {
    assert_eq!(grown(7, Stage::Beasts, 120), grown(7, Stage::Beasts, 120));
    assert_ne!(
        grown(7, Stage::Beasts, 120).what,
        grown(8, Stage::Beasts, 120).what
    );
}

/// A stage has all of the one before it, and something more.
#[test]
fn stages_add() {
    let count = |stage| grown(5, stage, 100).count();
    assert_eq!(count(Stage::Floor).sand, 0);
    assert_eq!(count(Stage::Rock).sand, 0);
    assert!(count(Stage::Sand).sand > 0);
    assert_eq!(count(Stage::Sand).life, 0);
    let green = count(Stage::Green);
    assert!(green.life > 0);
    assert_eq!(
        green.traits[1], 0.0,
        "nothing has a mouth before the last stage"
    );
    assert_eq!(green.traits[2], 0.0);
}

/// Settled sand lies on something, and does not stand steeper than it can.
#[test]
fn sand_lies() {
    let tank = grown(4, Stage::Sand, 0);
    let layer = tank.side * tank.side;
    let mut grains = 0;
    for i in layer..tank.what.len() {
        if tank.what[i] == SAND {
            grains += 1;
            assert_ne!(
                tank.what[i - layer],
                WATER,
                "a grain hangs at {:?}",
                tank.place(i)
            );
        }
    }
    assert!(grains > 100);
}

#[test]
fn it_is_dark_under_rock() {
    let tank = grown(2, Stage::Rock, 0);
    let layer = tank.side * tank.side;
    let mut under = 0;
    for i in 0..tank.what.len() - layer {
        if tank.what[i + layer] == ROCK {
            assert_eq!(tank.light[i], 0);
            under += 1;
        } else if tank.what[i + layer] == WATER {
            assert!(tank.light[i] <= tank.light[i + layer]);
        }
    }
    assert!(under > 0);
    let top = tank.index([3, tank.side - 1, 3]);
    assert_eq!(tank.light[top], tank.sun);
}

/// A cell that stays needs something to hold it. Alone in the water it sinks, and on the rock
/// it does not.
#[test]
fn what_nothing_holds_sinks() {
    let mut tank = Tank::new(16, 1);
    for i in 0..tank.what.len() {
        if tank.place(i)[1] == 0 {
            tank.what[i] = ROCK;
        }
    }
    let mut traits = [8, 0, 0, 0, 8, 15, 0, 0];
    traits[HOLD] = 12;
    let loose = tank.index([8, 10, 8]);
    let held = tank.index([4, 1, 4]);
    for i in [loose, held] {
        tank.what[i] = LIFE;
        tank.gene[i] = Gene::of(traits).0;
        tank.mass[i] = 60;
    }
    for _ in 0..4 {
        tank.step();
    }
    assert_eq!(tank.what[loose], WATER);
    assert_eq!(tank.what[held], LIFE);
    let lower = (6..10).any(|y| tank.what[tank.index([8, y, 8])] == LIFE);
    assert!(lower, "the loose cell is not where it should have sunk to");
}

/// Life shades what is under it, so only the upper of two green cells grows as fast.
#[test]
fn light_is_taken() {
    let mut tank = Tank::new(16, 1);
    let (upper, lower) = (tank.index([8, 12, 8]), tank.index([8, 11, 8]));
    tank.what[upper] = LIFE;
    tank.gene[upper] = Gene::of([15, 0, 0, 12, 8, 15, 0, 0]).0;
    tank.shine();
    assert!(u32::from(tank.light[lower]) * 2 < u32::from(tank.light[upper]));
}
