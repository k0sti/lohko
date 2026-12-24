//! Courses by chance. The same number always gives the same course. Its parts are of the
//! kinds of the first course and some more, each with its own measures, and they get harder
//! on the way.

use std::f32::consts::TAU;

use glam::Vec2;

use crate::{
    course::{Kind, Part, Plan, open, rimmed, wave},
    synth::Dice,
};

/// Metres that a course is long, more or less. There is room for 490.
const LENGTH: [f32; 2] = [330.0, 420.0];
/// How steeply a course as a whole goes to the sides, at most.
const SWAY: [f32; 2] = [0.22, 0.1];

/// Chance, in handy forms.
pub struct Luck(Dice);

impl Luck {
    pub fn new(seed: u32) -> Self {
        let mut dice = Dice::new(seed.wrapping_mul(0x9E37_79B1) ^ 0x5bd1_e995);
        // The first rolls of close numbers are alike.
        (0..16).for_each(|_| _ = dice.roll());
        Self(dice)
    }

    pub fn within(&mut self, [low, high]: [f32; 2]) -> f32 {
        low + (high - low) * self.0.roll()
    }

    pub fn below(&mut self, n: usize) -> usize {
        ((self.0.roll() * n as f32) as usize).min(n - 1)
    }

    /// -1 or 1.
    fn side(&mut self) -> f32 {
        if self.0.roll() < 0.5 { -1.0 } else { 1.0 }
    }

    fn whole(&mut self, range: [f32; 2]) -> f32 {
        self.within(range).round()
    }
}

/// Parts that belong together, and steel marbles by metres from their start.
#[derive(Default)]
struct Piece {
    parts: Vec<Part>,
    steel: Vec<(f32, f32)>,
}

impl From<Part> for Piece {
    fn from(part: Part) -> Self {
        Self {
            parts: vec![part],
            steel: Vec::new(),
        }
    }
}

/// Makes a piece, `hard` from 0 to 1.
type Maker = fn(&mut Luck, f32) -> Piece;

const PIECES: [Maker; 12] = [
    ramp, waves, bridge, lava, jump, two_ways, channel, ice, stairs, posts, islands, moat,
];

pub fn plan(seed: u32, top: f32) -> Plan {
    let mut luck = Luck::new(seed);
    let mut parts = vec![Part::start()];
    let mut steel = Vec::new();
    let length = |parts: &[Part]| parts.iter().map(|p| p.length as f32).sum::<f32>();
    let wish = luck.within(LENGTH);
    parts.extend(ramp(&mut luck, 0.0).parts);
    let mut deck: Vec<Maker> = Vec::new();
    let end = length(&[Part::goal()]);
    while length(&parts) + end < wish {
        // Each kind comes once before any comes again.
        if deck.is_empty() {
            deck = PIECES.to_vec();
            for i in (1..deck.len()).rev() {
                deck.swap(i, luck.below(i + 1));
            }
        }
        let make = deck.pop().expect("it was filled");
        let hard = length(&parts) / wish;
        let piece = make(&mut luck, hard);
        if length(&parts) + length(&piece.parts) + end > wish + 40.0 {
            continue;
        }
        let from = length(&parts);
        steel.extend(piece.steel.iter().map(|(p, x)| (from + p, *x)));
        parts.extend(piece.parts);
        // Somewhere to come back to.
        let half = luck.whole([7.0, 10.0]);
        parts.push(Part::new(8, 0.5, 10.0, move |_, x| rimmed(x, half)));
    }
    parts.push(Part::goal());

    let whole = length(&parts);
    let bends = SWAY.map(|steep| {
        let long = luck.within([130.0, 300.0]) * steep / SWAY[0];
        (steep * long / TAU, long, luck.within([0.0, TAU]))
    });
    let sway = move |p: f32| {
        let ends = (p - 22.0).min(whole - 24.0 - p).clamp(0.0, 50.0) / 50.0;
        let ends = ends * ends * (3.0 - 2.0 * ends);
        let bend = |(high, long, from): (f32, f32, f32)| high * (p / long * TAU + from).sin();
        ends * bends.map(bend).iter().sum::<f32>()
    };
    steel.iter_mut().for_each(|(p, x)| *x += sway(*p));
    Plan {
        parts,
        sway: Box::new(sway),
        steel,
        top,
        pillars: false,
        first: 0,
    }
}

fn ramp(luck: &mut Luck, hard: f32) -> Piece {
    let (length, half) = (luck.whole([18.0, 30.0]), luck.whole([6.0, 9.0]));
    let drop = length * luck.within([0.24, 0.3 + 0.1 * hard]);
    Part::new(length as u16, drop, 14.0, move |_, x| rimmed(x, half)).into()
}

fn waves(luck: &mut Luck, hard: f32) -> Piece {
    let half = luck.whole([7.0, 10.0]);
    let (count, long) = (luck.whole([3.0, 4.0]), luck.whole([9.0, 12.0]));
    let high = luck.within([0.8, 1.0 + 0.3 * hard]);
    let (aside, whole) = (luck.side() * 0.5 * half, count * long);
    Part::new(whole as u16, 0.08 * whole, 10.0, move |_, x| {
        rimmed(x, half)
    })
    .rise(move |p, x| high * wave(p, long) * wave(x + half, 2.0 * half))
    .line(move |p| aside * (p / whole * TAU).sin())
    .into()
}

/// Winds, with nothing beside it.
fn bridge(luck: &mut Luck, hard: f32) -> Piece {
    let half = luck.within([4.2, 5.0]) - 1.2 * hard;
    let long = luck.whole([34.0, 48.0]);
    let count = if long < 40.0 { 1.5 } else { 1.0 };
    // No steeper to the sides than marbles can follow.
    let high = luck.side() * luck.within([0.8, 1.35]) * long / TAU;
    let whole = count * long;
    let line = move |p: f32| {
        let ends = (p.min(whole - p) / 6.0).clamp(0.0, 1.0);
        high * (p / long * TAU).sin() * ends
    };
    Part::new(whole as u16, 0.09 * whole, 7.5 - hard, move |p, x| {
        open(x - line(p), half)
    })
    .line(line)
    .into()
}

/// Pools by turns on each side.
fn lava(luck: &mut Luck, hard: f32) -> Piece {
    let (count, side) = (luck.whole([3.0, 4.0]) as i32, luck.side());
    let apart = luck.within([12.5, 14.0]) - hard;
    let whole = count as f32 * apart;
    let at = move |i: i32| Vec2::new((i as f32 + 0.5) * apart, side * [-4.0, 4.0][i as usize % 2]);
    let part = Part::new(whole as u16, 0.05 * whole, 8.5, move |p, x| {
        let pool = |i: i32| ((Vec2::new(p, x) - at(i)) / Vec2::new(5.0, 6.5)).length() < 1.0;
        match rimmed(x, 11.0) {
            Some(Kind::Floor) if (0..count).any(pool) => Some(Kind::Lava),
            kind => kind,
        }
    })
    .line(move |p| side * 6.0 * (p / apart * 0.5 * TAU).sin());
    Piece {
        parts: vec![part],
        steel: vec![(2.0 * apart, 0.0)],
    }
}

/// Down, and over a gap.
fn jump(luck: &mut Luck, hard: f32) -> Piece {
    let (length, half) = (luck.whole([22.0, 28.0]), luck.whole([6.0, 8.0]));
    let gap = luck.whole([3.0, 3.6 + hard]);
    let wide = half + 3.0;
    Piece {
        parts: vec![
            Part::new(length as u16, 0.36 * length, 15.0, move |_, x| {
                rimmed(x, half)
            }),
            Part::new(6, 0.0, 15.0, move |_, x| rimmed(x, half)),
            Part::new(gap as u16, 2.5, 15.0, |_, _| None),
            Part::new(14, 0.0, 11.0, move |_, x| rimmed(x, wide)),
        ],
        steel: Vec::new(),
    }
}

/// A narrow one that is short of rims, and a wide one with bumps.
fn two_ways(luck: &mut Luck, hard: f32) -> Piece {
    let (side, whole) = (luck.side(), luck.whole([28.0, 38.0]));
    let narrow = luck.within([3.6, 4.6]) - hard;
    let part = Part::new(whole as u16, 0.13 * whole, 9.0, move |_, x| {
        match side * x {
            v if (0.0..9.0).contains(&v) => Some(Kind::Floor),
            v if (9.0..10.0).contains(&v) => Some(Kind::Rim),
            v if (-9.0..narrow - 9.0).contains(&v) => Some(Kind::Floor),
            _ => None,
        }
    })
    .rise(move |p, x| match side * x {
        0.0.. => 0.85 * wave(p.min((whole / 6.0).floor() * 6.0), 6.0),
        _ => 0.0,
    })
    .line(move |_| side * 4.5);
    Piece {
        parts: vec![
            // To the way that is meant.
            Part::new(6, 0.0, 9.0, |_, x| rimmed(x, 10.0)).line(move |p| side * 4.5 * p / 6.0),
            part,
        ],
        steel: vec![(6.0 + 0.6 * whole, side * 4.0)],
    }
}

fn channel(luck: &mut Luck, _: f32) -> Piece {
    let (whole, long) = (luck.whole([44.0, 62.0]), luck.within([36.0, 46.0]));
    let high = luck.side() * luck.within([5.0, 8.0]);
    let line = move |p: f32| {
        let ends = (p.min(whole - p) / 8.0).clamp(0.0, 1.0);
        high * (p / long * TAU).sin() * ends
    };
    Part::new(whole as u16, 0.22 * whole, 13.0, |_, x| rimmed(x, 16.0))
        .rise(move |p, x| {
            let ends = wave(p.min(whole - p).min(6.0), 12.0);
            (0.03 * (x - line(p)).powi(2)).min(1.8) * ends
        })
        .line(line)
        .into()
}

/// With holes in it.
fn ice(luck: &mut Luck, hard: f32) -> Piece {
    let (count, side) = (luck.whole([2.0, 3.0]) as i32, luck.side());
    let apart = 11.0;
    let whole = count as f32 * apart + 8.0;
    let wide = luck.within([2.0, 2.3 + 0.3 * hard]);
    let part = Part::new(whole as u16, 1.0, 7.0, move |p, x| {
        let hole = |at: f32, x0: f32| Vec2::new(p - at, x - x0).length() < wide;
        let row = |i: i32| {
            let at = 8.0 + i as f32 * apart;
            match i % 2 {
                0 => hole(at, 5.5) || hole(at, -5.5),
                _ => hole(at, 0.0) || hole(at, 9.0 * side),
            }
        };
        match rimmed(x, 11.0) {
            Some(Kind::Floor) if (0..count).any(row) => None,
            Some(Kind::Floor) if p > 3.0 && p < whole - 3.0 => Some(Kind::Ice),
            kind => kind,
        }
    })
    .line(move |p| {
        // Between the holes of the odd rows, on the side that is free.
        let near = (((p - 8.0) / apart - 1.0).rem_euclid(2.0) - 1.0).abs();
        let inside = p > 10.0 && p < whole - 2.0;
        if inside {
            -side * 5.0 * near.powi(1)
        } else {
            0.0
        }
    });
    part.into()
}

fn stairs(luck: &mut Luck, hard: f32) -> Piece {
    let (count, half) = (luck.whole([5.0, 8.0]), luck.whole([6.0, 8.0]));
    let long = 4.0;
    let step = luck.within([0.7, 1.0 + 0.2 * hard]);
    Part::new((count * long) as u16, count * step, 9.0, move |_, x| {
        rimmed(x, half)
    })
    .rise(move |p, _| step * (p / long).fract())
    .into()
}

/// Blocks in rows, as in a pinball machine.
fn posts(luck: &mut Luck, hard: f32) -> Piece {
    let (rows, apart) = (luck.whole([4.0, 6.0]) as i32, 7.0);
    let whole = rows as f32 * apart + 4.0;
    let shift = luck.side();
    Part::new(whole as u16, 0.14 * whole, 8.0 + hard, move |p, x| {
        let post = |i: i32| {
            let at = 5.0 + i as f32 * apart;
            let aside = if i % 2 == 0 { 0.0 } else { 2.5 * shift };
            let across = (x - aside + 25.0).rem_euclid(5.0);
            (p - at).abs() < 1.0 && across < 1.6 && x.abs() < 9.0
        };
        match rimmed(x, 10.0) {
            Some(Kind::Floor) if (0..rows).any(post) => Some(Kind::Rim),
            kind => kind,
        }
    })
    // Between the posts of both kinds of rows.
    .line(move |p| {
        let row = (p - 5.0) / apart;
        let to = |i: f32| {
            if i.rem_euclid(2.0) < 1.0 {
                3.3
            } else {
                3.3 + 2.5 * shift
            }
        };
        let (i, t) = (row.floor(), row - row.floor());
        let t = ((t - 0.25) / 0.5).clamp(0.0, 1.0);
        to(i) + (to(i + 1.0) - to(i)) * t
    })
    .into()
}

/// Far enough apart that one must hop.
fn islands(luck: &mut Luck, hard: f32) -> Piece {
    let count = luck.whole([3.0, 4.0]) as i32;
    let gap = luck.whole([2.0, 2.4 + 0.8 * hard]);
    let long = 11.0;
    let half = luck.within([4.0, 5.5]);
    let mut parts = Vec::new();
    for _ in 0..count {
        parts.push(Part::new(gap as u16, 0.8, 10.0, |_, _| None));
        parts.push(Part::new(long as u16, 0.2, 9.0, move |_, x| open(x, half)));
    }
    parts.push(Part::new(gap as u16, 0.8, 10.0, |_, _| None));
    Piece {
        parts,
        steel: Vec::new(),
    }
}

/// Lava across all of it, and bridges over that.
fn moat(luck: &mut Luck, hard: f32) -> Piece {
    let count = luck.whole([2.0, 3.0]) as i32;
    let apart = 15.0;
    let half = luck.within([2.2, 2.6]) - 0.5 * hard;
    let first = luck.side();
    let whole = count as f32 * apart;
    let at = move |i: i32| first * [4.5, -4.5][i.rem_euclid(2) as usize];
    let part = Part::new(whole as u16, 0.05 * whole, 7.5, move |p, x| {
        let i = (p / apart) as i32;
        let along = p - i as f32 * apart;
        match rimmed(x, 10.0) {
            Some(Kind::Floor) if (6.0..12.0).contains(&along) && (x - at(i)).abs() > half => {
                Some(Kind::Lava)
            }
            kind => kind,
        }
    })
    .line(move |p| {
        // At a bridge from a little before it until a little after.
        let i = (p / apart).floor();
        let t = ((p - i * apart - 5.0) / apart).min(0.0) * 3.0 + 1.0;
        let before = if i < 1.0 { 0.0 } else { at(i as i32 - 1) };
        before + (at(i as i32) - before) * t.clamp(0.0, 1.0)
    });
    part.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::Course;

    #[test]
    fn all_courses_can_be_passed() {
        let mut lengths = Vec::new();
        for seed in 0..100 {
            let course = Course::built(plan(seed, 200.0));
            lengths.push(course.length() as i32);
            assert!((300.0..480.0).contains(&course.length()), "{seed}");
            assert!(course.goal < course.length());
            let drop = course.level(0.0) - course.level(course.length());
            assert!((20.0..120.0).contains(&drop), "{seed}: {drop} m down");
            let mut gap = 0;
            for p in 1..course.goal as usize {
                let (place, _) = course.way(p as f32 + 0.5);
                let tile = course.tile(place.x, place.z);
                gap = if tile.is_none() { gap + 1 } else { 0 };
                assert!(gap <= 5, "nothing under the way of {seed} at {p}");
                let deadly = tile.is_some_and(|t| matches!(t.kind, Kind::Lava | Kind::Rim));
                assert!(!deadly, "the way of {seed} is deadly at {p}");
            }
            for (p, x) in &course.steel {
                let place = course.at(*p, *x);
                let tile = course.tile(place.x, place.z);
                assert!(
                    tile.is_some_and(|t| t.kind == Kind::Floor),
                    "{seed}: {p} {x}"
                );
            }
        }
        println!("{:?} m long", (lengths.iter().min(), lengths.iter().max()));
    }
}
