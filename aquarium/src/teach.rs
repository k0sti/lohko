//! Teaches the world function with tanks that the procedure made, simple ones first.
//!
//! A lesson is one tank. The function makes it from the top down, each level is held against
//! what the tank really is at that size of cell, and the blame goes back up: to the numbers, and
//! through what cells remembered to the levels above.
//!
//! The stages are those of [`Stage`]. A stage ends when the function has learned enough of it:
//! when its [`skill`] on tanks that it was not taught with reaches the goal of the stage, or
//! when it stops getting better. Then the next stage adds its tanks. A quarter of every lesson
//! is still from the stages before, so that nothing is forgotten.

use std::thread;

use crate::{
    Cause, LEVELS, Stage,
    function::{
        Acts, HEARD, HIDDEN, LAST, LOTS, LOUD, Level, NUMBERS, Net, OUT, SAID, SAID_LIFE,
        SAID_MASS, SAID_ROCK, SAID_SAND, SECOND, STATE, World, hear, nearest, truths,
    },
    land,
    tank::Tank,
};

/// How much each of what a cell says counts. Life is rare, so a miss there is small.
pub fn weights() -> [f32; SAID] {
    let mut weights = [1.0; SAID];
    weights[SAID_ROCK] = 2.0;
    weights[SAID_SAND] = 2.0;
    for w in &mut weights[SAID_LIFE..=SAID_MASS] {
        *w = 6.0;
    }
    weights
}

/// A tank to learn from.
pub struct Lesson {
    pub seed: u32,
    pub cause: Cause,
    pub tank: Tank,
}

/// Tanks of a stage, made on all processors.
pub fn lessons(stage: Stage, first: u32, count: u32) -> Vec<Lesson> {
    let threads = thread::available_parallelism().map_or(4, |n| n.get()) as u32;
    let made: Vec<Vec<Lesson>> = thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                scope.spawn(move || {
                    (first..first + count)
                        .filter(|n| n % threads == t)
                        .map(|seed| {
                            let cause = Cause::drawn(seed, stage);
                            let tank = land::grown(seed, cause, land::AGE);
                            Lesson { seed, cause, tank }
                        })
                        .collect()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all: Vec<Lesson> = made.into_iter().flatten().collect();
    all.sort_by_key(|l| l.seed);
    all
}

/// How far the function was from a tank: the mean square of each of what it says, at each level.
#[derive(Clone, Debug, Default)]
pub struct Miss {
    pub levels: Vec<[f64; SAID]>,
}

impl Miss {
    fn new() -> Self {
        Self {
            levels: vec![[0.0; SAID]; LEVELS + 1],
        }
    }

    fn add(&mut self, other: &Miss) {
        for (a, b) in self.levels.iter_mut().zip(&other.levels) {
            for (a, b) in a.iter_mut().zip(b) {
                *a += b;
            }
        }
    }

    /// One number, with the [`weights`], for levels 1 to `depth`.
    pub fn sum(&self, depth: usize) -> f64 {
        let weights = weights();
        let level = |l: &[f64; SAID]| {
            l.iter()
                .zip(weights)
                .map(|(m, w)| m * f64::from(w))
                .sum::<f64>()
        };
        self.levels[1..=depth].iter().map(level).sum()
    }
}

/// One lesson. Returns how far off the function was. With `blame` it also adds to it how each
/// number should change to be less so.
pub fn lesson(net: &Net, lesson: &Lesson, depth: usize, mut blame: Option<&mut [f32]>) -> Miss {
    let world = World {
        net,
        seed: lesson.seed,
        cause: lesson.cause,
    };
    let truths = truths(&lesson.tank);
    // The last level is made below, cell by cell.
    let levels = world.levels(depth - 1);
    let weights = weights();
    let mut miss = Miss::new();
    let mut acts = Acts::default();
    let loud = net.loud(&lesson.cause);
    let cause = lesson.cause.numbers();
    // How what the cells of a level remember should change.
    let mut wish: Vec<f32> = Vec::new();
    for level in (1..=depth).rev() {
        let above: &Level = &levels[level - 1];
        let side = 1 << level;
        let count = side * side * side;
        let truth = &truths[level];
        let mut wish_above = vec![0.0; above.state.len()];
        let scale = 2.0 / (count as f32 * depth as f32);
        for i in 0..count {
            let at = [i % side, i / (side * side), i / side % side];
            let (heard, lots) = hear(world.seed, &world.cause, &loud, level, at, above);
            net.say(&heard, &mut acts);
            let mut d_out = [0.0; OUT];
            for n in 0..SAID {
                let off = acts.out[STATE + n] - truth[i * SAID + n];
                miss.levels[level][n] += f64::from(off * off) / count as f64;
                d_out[STATE + n] = scale * weights[n] * off;
            }
            let Some(blame) = blame.as_deref_mut() else {
                continue;
            };
            if !wish.is_empty() {
                for n in 0..STATE {
                    let v = 1.0 + acts.out[n].abs();
                    d_out[n] = wish[i * STATE + n] / (v * v);
                }
            }
            let d_heard = back(net, &heard, &acts, &d_out, blame);
            for l in 0..level {
                let d_loud = d_heard[LOTS + l] * lots[l];
                let row = LOUD + l * (Cause::COUNT + 1);
                for (n, c) in cause.iter().enumerate() {
                    blame[row + n] += d_loud * c;
                }
                blame[row + Cause::COUNT] += d_loud;
            }
            for lift in 0..2 {
                for (cell, share) in nearest(at, above.side, lift) {
                    let Some(cell) = cell else { continue };
                    for n in 0..STATE {
                        wish_above[cell * STATE + n] += share * d_heard[lift * STATE + n];
                    }
                }
            }
        }
        wish = wish_above;
    }
    miss
}

/// From what should change about a cell's answer to what should change about the numbers, and
/// about the states that it heard.
fn back(
    net: &Net,
    heard: &[f32; HEARD],
    acts: &Acts,
    d_out: &[f32; OUT],
    blame: &mut [f32],
) -> [f32; HEARD] {
    let numbers = &net.numbers;
    let mut d_second = [0.0; HIDDEN];
    for (n, v) in acts.second.iter().enumerate() {
        if *v == 0.0 {
            continue;
        }
        let row = LAST + n * OUT;
        let mut sum = 0.0;
        for o in 0..OUT {
            blame[row + o] += v * d_out[o];
            sum += numbers[row + o] * d_out[o];
        }
        d_second[n] = sum;
    }
    for o in 0..OUT {
        blame[LAST + HIDDEN * OUT + o] += d_out[o];
    }
    let mut d_first = [0.0; HIDDEN];
    for (n, v) in acts.first.iter().enumerate() {
        if *v == 0.0 {
            continue;
        }
        let row = SECOND + n * HIDDEN;
        let mut sum = 0.0;
        for o in 0..HIDDEN {
            blame[row + o] += v * d_second[o];
            sum += numbers[row + o] * d_second[o];
        }
        d_first[n] = sum;
    }
    for o in 0..HIDDEN {
        blame[SECOND + HIDDEN * HIDDEN + o] += d_second[o];
    }
    let mut d_heard = [0.0; HEARD];
    for (n, v) in heard.iter().enumerate() {
        let row = n * HIDDEN;
        if *v != 0.0 {
            for o in 0..HIDDEN {
                blame[row + o] += v * d_first[o];
            }
        }
        if n < LOTS + LEVELS {
            d_heard[n] = (0..HIDDEN).map(|o| numbers[row + o] * d_first[o]).sum();
        }
    }
    for o in 0..HIDDEN {
        blame[HEARD * HIDDEN + o] += d_first[o];
    }
    d_heard
}

/// Many lessons at once, each on a processor of its own. The sums are in the order of the
/// lessons, so that the same lessons always teach the same.
pub fn lessons_at_once(
    net: &Net,
    batch: &[&Lesson],
    depth: usize,
    learn: bool,
) -> (Miss, Vec<f32>) {
    let threads = thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(batch.len())
        .max(1);
    let each = batch.len().div_ceil(threads);
    let parts: Vec<(Miss, Vec<f32>)> = thread::scope(|scope| {
        let handles: Vec<_> = batch
            .chunks(each)
            .map(|part| {
                scope.spawn(move || {
                    let mut blame = vec![0.0; if learn { NUMBERS } else { 0 }];
                    let mut miss = Miss::new();
                    for l in part {
                        miss.add(&lesson(net, l, depth, learn.then_some(&mut blame[..])));
                    }
                    (miss, blame)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut miss = Miss::new();
    let mut blame = vec![0.0; if learn { NUMBERS } else { 0 }];
    for (m, b) in &parts {
        miss.add(m);
        for (sum, b) in blame.iter_mut().zip(b) {
            *sum += b;
        }
    }
    let many = batch.len() as f64;
    for level in &mut miss.levels {
        for m in level {
            *m /= many;
        }
    }
    for b in &mut blame {
        *b /= many as f32;
    }
    (miss, blame)
}

/// How far off one is who knows only what tanks hold at each height in the mean: how much rock,
/// life and light there usually is so high up, but nothing of this tank. The function must beat
/// this. With `own` it is the mean of each tank's own layers, which nobody can know before the
/// tank is made: how much of what is left the function gets is how well it knows where things
/// are in a layer.
pub fn plain(lessons: &[Lesson], own: bool) -> Miss {
    let mut miss = Miss::new();
    let all: Vec<Vec<Vec<f32>>> = lessons.iter().map(|l| truths(&l.tank)).collect();
    for level in 1..=LEVELS {
        let side = 1usize << level;
        let layer = side * side * SAID;
        for y in 0..side {
            let layers: Vec<&[f32]> = all
                .iter()
                .map(|t| &t[level][y * layer..(y + 1) * layer])
                .collect();
            let mean = |of: &[&[f32]]| {
                let mut mean = [0.0f64; SAID];
                for cell in of.iter().flat_map(|l| l.as_chunks::<SAID>().0) {
                    for n in 0..SAID {
                        mean[n] += f64::from(cell[n]) / (side * side * of.len()) as f64;
                    }
                }
                mean
            };
            let of_all = mean(&layers);
            for one in &layers {
                let mean = if own { mean(&[one]) } else { of_all };
                for cell in one.as_chunks::<SAID>().0 {
                    for n in 0..SAID {
                        let off = f64::from(cell[n]) - mean[n];
                        miss.levels[level][n] +=
                            off * off / (side * side * side) as f64 / lessons.len() as f64;
                    }
                }
            }
        }
    }
    miss
}

/// 0 for a function that is as far off as [`plain`], and 1 for one that is never off.
pub fn skill(miss: &Miss, plain: &Miss, depth: usize) -> f64 {
    1.0 - miss.sum(depth) / plain.sum(depth).max(1e-12)
}

/// Adam: each number moves by its blame over how large its blame usually is.
pub struct Steps {
    mean: Vec<f32>,
    square: Vec<f32>,
    taken: i32,
}

impl Default for Steps {
    fn default() -> Self {
        Self {
            mean: vec![0.0; NUMBERS],
            square: vec![0.0; NUMBERS],
            taken: 0,
        }
    }
}

impl Steps {
    pub fn take(&mut self, net: &mut Net, blame: &[f32], rate: f32) {
        self.taken += 1;
        let (a, b) = (0.9f32, 0.999f32);
        let (fix_a, fix_b) = (1.0 - a.powi(self.taken), 1.0 - b.powi(self.taken));
        for n in 0..NUMBERS {
            self.mean[n] = a * self.mean[n] + (1.0 - a) * blame[n];
            self.square[n] = b * self.square[n] + (1.0 - b) * blame[n] * blame[n];
            net.numbers[n] -=
                rate * (self.mean[n] / fix_a) / ((self.square[n] / fix_b).sqrt() + 1e-8);
        }
    }
}

/// How the teaching of one stage went.
#[derive(Clone, Debug)]
pub struct Report {
    pub stage: Stage,
    pub steps: u32,
    pub skill: f64,
    /// Why it ended: the goal was met, it got no better, or the steps ran out.
    pub why: &'static str,
    pub seconds: f64,
}

pub struct School {
    pub net: Net,
    pub steps: Steps,
    /// Tanks to learn from, by stage, and others to be asked about.
    pub taught: Vec<Vec<Lesson>>,
    pub asked: Vec<Vec<Lesson>>,
    pub plain: Vec<Miss>,
    pub settings: Settings,
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Tanks of each stage to learn from, and to be asked about.
    pub tanks: u32,
    pub asked: u32,
    /// Tanks in a step.
    pub batch: usize,
    pub rate: f32,
    /// Steps between two askings.
    pub every: u32,
    /// The skill that is enough at each stage.
    pub goals: [f64; 5],
    /// A stage takes at least and at most so many steps.
    pub least: u32,
    pub most: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tanks: 128,
            asked: 32,
            batch: 32,
            rate: 3e-3,
            every: 25,
            goals: [0.92, 0.9, 0.88, 0.75, 0.75],
            least: 100,
            most: 1500,
        }
    }
}

impl School {
    pub fn new(seed: u32, settings: Settings) -> Self {
        Self {
            net: Net::new(seed),
            steps: Steps::default(),
            taught: Vec::new(),
            asked: Vec::new(),
            plain: Vec::new(),
            settings,
        }
    }

    /// The skill at a stage, on tanks that were not learned from.
    pub fn ask(&self, stage: Stage, depth: usize) -> (f64, Miss) {
        let at = stage as usize;
        let batch: Vec<&Lesson> = self.asked[at].iter().collect();
        let (miss, _) = lessons_at_once(&self.net, &batch, depth, false);
        (skill(&miss, &self.plain[at], depth), miss)
    }

    /// Teaches one stage until enough is learned. `tell` hears of every asking.
    pub fn teach(&mut self, stage: Stage, mut tell: impl FnMut(u32, f64, f32)) -> Report {
        let start = std::time::Instant::now();
        let at = stage as usize;
        let set = self.settings;
        assert_eq!(self.taught.len(), at, "the stages come in their order");
        self.taught
            .push(lessons(stage, 1_000_000 * (at as u32 + 1), set.tanks));
        self.asked.push(lessons(
            stage,
            1_000_000 * (at as u32 + 1) + 500_000,
            set.asked,
        ));
        self.plain.push(plain(&self.asked[at], false));
        let depth = stage.depth();
        let mut rate = set.rate;
        let (mut best, mut since, mut slowed) = (f64::MIN, 0, false);
        let mut step = 0;
        let (skill, why) = loop {
            // Three of four tanks are of this stage, and the rest of those before.
            let batch: Vec<&Lesson> = (0..set.batch)
                .map(|n| {
                    let pick = crate::hash(step, n as u32, 31 + at as u32) as usize;
                    let from = if at > 0 && n % 4 == 3 {
                        (pick >> 8) % at
                    } else {
                        at
                    };
                    &self.taught[from][pick % self.taught[from].len()]
                })
                .collect();
            let (_, blame) = lessons_at_once(&self.net, &batch, depth, true);
            self.steps.take(&mut self.net, &blame, rate);
            step += 1;
            if step % set.every != 0 {
                continue;
            }
            let (skill, _) = self.ask(stage, depth);
            tell(step, skill, rate);
            if skill > best + 0.003 {
                best = skill;
                since = 0;
            } else {
                since += 1;
            }
            if step >= set.least && skill >= set.goals[at] {
                break (skill, "goal");
            }
            if step >= set.most {
                break (skill, "steps ran out");
            }
            if since >= 6 {
                if slowed {
                    break (skill, "no better");
                }
                // Smaller steps, once, before giving up.
                slowed = true;
                rate *= 0.3;
                since = 0;
            }
        };
        Report {
            stage,
            steps: step,
            skill,
            why,
            seconds: start.elapsed().as_secs_f64(),
        }
    }
}
