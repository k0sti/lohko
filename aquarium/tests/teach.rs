use lohko_aquarium::{
    Cause, Stage,
    function::{NUMBERS, Net},
    land,
    teach::{Lesson, lesson},
};

fn one(seed: u32, stage: Stage) -> Lesson {
    let cause = Cause::drawn(seed, stage);
    Lesson {
        seed,
        cause,
        tank: land::grown(seed, cause, 40),
    }
}

/// The blame that a lesson gives is how the miss really changes with each number.
#[test]
fn blame_is_the_slope_of_the_miss() {
    let mut net = Net::new(5);
    let l = one(3, Stage::Beasts);
    let depth = 3;
    let mut blame = vec![0.0; NUMBERS];
    lesson(&net, &l, depth, Some(&mut blame));
    let miss = |net: &Net| lesson(net, &l, depth, None).sum(depth) / depth as f64;
    let (mut checked, mut near) = (0, 0);
    for n in (0..NUMBERS).step_by(97).chain(NUMBERS - 45..NUMBERS) {
        let old = net.numbers[n];
        let by = 2e-3;
        net.numbers[n] = old + by;
        let up = miss(&net);
        net.numbers[n] = old - by;
        let down = miss(&net);
        net.numbers[n] = old;
        let slope = (up - down) / (2.0 * f64::from(by));
        let said = f64::from(blame[n]);
        if slope.abs() < 1e-4 && said.abs() < 1e-4 {
            continue;
        }
        // Where a cell of the function is just on or off, a step to the side is no slope.
        near += usize::from((slope - said).abs() < 0.02 * slope.abs().max(said.abs()) + 1e-4);
        checked += 1;
    }
    assert!(checked > 20, "only {checked} numbers mattered");
    assert!(
        near * 10 >= checked * 9,
        "{near} of {checked} numbers have the blame that they should"
    );
}

/// A few steps with simple tanks, and the function is nearer to them than it was.
#[test]
fn lessons_teach() {
    use lohko_aquarium::teach::{Steps, lessons, lessons_at_once};
    let taught = lessons(Stage::Floor, 100, 8);
    let batch: Vec<&Lesson> = taught.iter().collect();
    let mut net = Net::new(1);
    let mut steps = Steps::default();
    let depth = Stage::Floor.depth();
    let (before, _) = lessons_at_once(&net, &batch, depth, false);
    for _ in 0..40 {
        let (_, blame) = lessons_at_once(&net, &batch, depth, true);
        steps.take(&mut net, &blame, 3e-3);
    }
    let (after, _) = lessons_at_once(&net, &batch, depth, false);
    assert!(
        after.sum(depth) < 0.5 * before.sum(depth),
        "{} to {}",
        before.sum(depth),
        after.sum(depth)
    );
}
