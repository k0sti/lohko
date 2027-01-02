//! The tank for a web page: see `web/index.html`. Nothing but numbers goes in and out, so the page
//! needs no glue.

use std::sync::Mutex;

use crate::{
    Cause, LEVELS, Stage,
    function::{Level, Net, SAID_LIGHT, World},
    land,
    picture::Seen,
    tank::{Tank, WATER},
};

struct Shown {
    tank: Tank,
    /// Eight bytes for each cell to draw: its place and size in cells of the finest level, and its
    /// colour with how much of it is seen.
    cells: Vec<u8>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
static CAUSE: Mutex<[f32; Cause::COUNT]> = Mutex::new([0.0; Cause::COUNT]);

fn cause(seed: u32, stage: u32) -> Cause {
    let cause = Cause::drawn(seed, Stage::ALL[stage.min(4) as usize]);
    *CAUSE.lock().unwrap() = cause.numbers();
    cause
}

fn show(tank: Tank) {
    *SHOWN.lock().unwrap() = Some(Shown {
        tank,
        cells: Vec::new(),
    });
}

/// A tank by the procedure: land, settled sand and the first cells of life.
#[unsafe(no_mangle)]
pub extern "C" fn grow(seed: u32, stage: u32) {
    let cause = cause(seed, stage);
    show(land::grown(seed, cause, 0));
}

/// A tank by the world function.
#[unsafe(no_mangle)]
pub extern "C" fn make(seed: u32, stage: u32) {
    let net = Net::taught();
    let cause = cause(seed, stage);
    show(
        World {
            net: &net,
            seed,
            cause,
        }
        .tank(),
    );
}

/// One of the [`Cause`] numbers of the tank that was last made.
#[unsafe(no_mangle)]
pub extern "C" fn why(n: u32) -> f32 {
    CAUSE.lock().unwrap()[n as usize % Cause::COUNT]
}

#[unsafe(no_mangle)]
pub extern "C" fn step(times: u32) {
    if let Some(shown) = SHOWN.lock().unwrap().as_mut() {
        for _ in 0..times {
            shown.tank.step();
        }
    }
}

/// Steps, living cells, those of each way, kinds, mass, food, waste and all matter.
#[unsafe(no_mangle)]
pub extern "C" fn count(n: u32) -> u32 {
    let shown = SHOWN.lock().unwrap();
    let Some(shown) = shown.as_ref() else {
        return 0;
    };
    let c = shown.tank.count();
    match n {
        0 => shown.tank.tick,
        1 => c.life,
        2..=5 => c.ways[n as usize - 2],
        6 => c.kinds,
        7 => c.mass as u32,
        8 => c.food as u32,
        9 => c.waste as u32,
        _ => shown.tank.matter() as u32,
    }
}

fn cells(side: usize, seen: impl Fn(usize) -> Seen, light: impl Fn(usize) -> u8, to: &mut Vec<u8>) {
    to.clear();
    let size = (32 / side) as u8;
    let s = side as i32;
    for i in 0..side * side * side {
        let here = seen(i);
        if here.stops < 0.08 {
            continue;
        }
        let at = [i % side, i / (side * side), i / side % side].map(|v| v as i32);
        // Drawn if something beside it lets the eye through. The glass does, the bottom does not.
        let mut open = false;
        let mut lit = 0u8;
        for by in crate::tank::SIDES {
            let to = [0, 1, 2].map(|a| at[a] + by[a]);
            if to.iter().any(|v| !(0..s).contains(v)) {
                open |= by[1] >= 0;
                lit = lit.max(if by[1] > 0 { 255 } else { 90 });
                continue;
            }
            let j = ((to[1] * s + to[2]) * s + to[0]) as usize;
            if seen(j).stops < 1.0 {
                open = true;
                lit = lit.max(light(j));
            }
        }
        if !open {
            continue;
        }
        let glow = 0.4 + 0.6 * f32::from(lit) / 255.0;
        to.extend(at.map(|v| v as u8 * size));
        to.push(size);
        to.extend(here.colour.map(|c| (f32::from(c) * glow) as u8));
        to.push((here.stops.min(1.0) * 255.0) as u8);
    }
}

/// Works out what to draw of the tank, and returns how many cells that is.
#[unsafe(no_mangle)]
pub extern "C" fn draw() -> u32 {
    let mut shown = SHOWN.lock().unwrap();
    let Some(Shown { tank, cells: to }) = shown.as_mut() else {
        return 0;
    };
    let seen = |i: usize| {
        let mut seen = tank.seen(i);
        if tank.what[i] == WATER {
            // Waste shows as specks where there is much of it.
            seen.stops = if tank.waste[i] >= 40 { 0.3 } else { 0.0 };
        }
        seen
    };
    cells(tank.side, seen, |i| tank.light[i], to);
    (to.len() / 8) as u32
}

/// The same for one level of the world function, as coarse as it is.
#[unsafe(no_mangle)]
pub extern "C" fn draw_level(seed: u32, stage: u32, level: u32) -> u32 {
    let net = Net::taught();
    let cause = cause(seed, stage);
    let level = (level as usize).clamp(1, LEVELS);
    let levels = World {
        net: &net,
        seed,
        cause,
    }
    .levels(level);
    let made: &Level = &levels[level];
    let mut shown = SHOWN.lock().unwrap();
    let shown = shown.get_or_insert_with(|| Shown {
        tank: Tank::new(1 << LEVELS, seed),
        cells: Vec::new(),
    });
    cells(
        made.side,
        |i| crate::function::seen(made.said(i)),
        |i| (made.said(i)[SAID_LIGHT].clamp(0.0, 1.0) * 255.0) as u8,
        &mut shown.cells,
    );
    (shown.cells.len() / 8) as u32
}

/// Where the cells of the last [`draw`] are.
#[unsafe(no_mangle)]
pub extern "C" fn drawn() -> *const u8 {
    SHOWN
        .lock()
        .unwrap()
        .as_ref()
        .map_or(std::ptr::null(), |s| s.cells.as_ptr())
}
