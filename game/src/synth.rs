//! All short sounds of the game, computed at the start. There are no sound files.

use std::f32::consts::TAU;

/// Samples per second.
pub const RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Glass on glass, and on steel.
    Clack,
    Clang,
    /// On the track, and against a rim.
    Thud,
    Knock,
    Hop,
    Dash,
    /// Whistles down.
    Fall,
    Shatter,
    Sizzle,
    /// Is taken along.
    Zip,
    Return,
    Join,
    Leave,
    Count,
    Go,
    /// The gate drops.
    Gate,
    /// In the goal, as the first and later.
    Win,
    Home,
    Tick,
    End,
    /// In lava.
    Bubble,
}

pub const ALL: [Sound; 21] = [
    Sound::Clack,
    Sound::Clang,
    Sound::Thud,
    Sound::Knock,
    Sound::Hop,
    Sound::Dash,
    Sound::Fall,
    Sound::Shatter,
    Sound::Sizzle,
    Sound::Zip,
    Sound::Return,
    Sound::Join,
    Sound::Leave,
    Sound::Count,
    Sound::Go,
    Sound::Gate,
    Sound::Win,
    Sound::Home,
    Sound::Tick,
    Sound::End,
    Sound::Bubble,
];

/// Chance that is the same each time.
pub struct Dice(u32);

impl Dice {
    pub fn new(seed: u32) -> Self {
        Self(seed | 1)
    }

    /// From 0 to 1.
    pub fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    /// From -1 to 1.
    pub fn noise(&mut self) -> f32 {
        self.roll() * 2.0 - 1.0
    }
}

/// Lets through what is near a frequency, less so the wider it is.
#[derive(Clone, Copy, Default)]
pub struct Band {
    low: f32,
    band: f32,
}

impl Band {
    /// `width` is about the part of the frequency that is let through, from 0 to 2.
    pub fn pass(&mut self, input: f32, frequency: f32, width: f32) -> f32 {
        // Twice for each sample, or it would not be stable up high.
        let f = 2.0 * (TAU / 4.0 * frequency / RATE as f32).sin();
        for _ in 0..2 {
            self.low += f * self.band;
            let high = input - self.low - width * self.band;
            self.band += f * high;
        }
        self.band * width
    }
}

/// Gone to a third after this time.
fn fade(t: f32, seconds: f32) -> f32 {
    (-t / seconds).exp()
}

/// So many seconds of a sound over time.
fn make(seconds: f32, mut wave: impl FnMut(f32) -> f32) -> Vec<f32> {
    let count = (seconds * RATE as f32) as usize;
    (0..count).map(|i| wave(i as f32 / RATE as f32)).collect()
}

/// A tone whose frequency changes.
fn sweep(seconds: f32, frequency: impl Fn(f32) -> f32, loud: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut phase = 0.0;
    make(seconds, |t| {
        phase = (phase + frequency(t) / RATE as f32).fract();
        ((phase * TAU).sin() + 0.25 * (phase * 2.0 * TAU).sin()) * loud(t)
    })
}

/// Something hard that is struck: frequency, loudness and seconds of each of its tones, with
/// so much of a click.
fn struck(seconds: f32, tones: &[(f32, f32, f32)], click: f32) -> Vec<f32> {
    let mut dice = Dice::new(7);
    make(seconds, |t| {
        let ring = |(f, loud, long): &(f32, f32, f32)| (t * f * TAU).sin() * loud * fade(t, *long);
        tones.iter().map(ring).sum::<f32>() + click * dice.noise() * fade(t, 0.002)
    })
}

fn add(to: &mut Vec<f32>, at: f32, loud: f32, sound: &[f32]) {
    let from = (at * RATE as f32) as usize;
    to.resize(to.len().max(from + sound.len()), 0.0);
    for (to, v) in to[from..].iter_mut().zip(sound) {
        *to += v * loud;
    }
}

/// Notes one after another: when each begins, its frequency, and how long it is.
fn tune(notes: &[(f32, f32, f32)]) -> Vec<f32> {
    let mut all = Vec::new();
    for (at, f, long) in notes {
        // A bright pluck, with less and less over the ground tone.
        let note = make(long * 3.0, |t| {
            let tone = |n: f32| (t * f * n * TAU).sin() / n * fade(t, long / n);
            let start = (t / 0.004).min(1.0);
            [1.0, 2.0, 3.0, 4.0, 6.0].map(tone).iter().sum::<f32>() * start
        });
        add(&mut all, *at, 1.0, &note);
    }
    all
}

const C: f32 = 523.25;
const D: f32 = 587.33;
const E: f32 = 659.26;
const G: f32 = 783.99;

/// As loud as 1 at the most, and with nothing cut off at its end.
pub fn sound(sound: Sound) -> Vec<f32> {
    let mut dice = Dice::new(sound as u32 * 7919 + 1);
    let mut band = Band::default();
    let mut all = match sound {
        Sound::Clack => struck(
            0.25,
            &[
                (2130.0, 1.0, 0.030),
                (3470.0, 0.7, 0.022),
                (5290.0, 0.5, 0.014),
                (7910.0, 0.3, 0.008),
            ],
            0.8,
        ),
        Sound::Clang => struck(
            0.9,
            &[
                (640.0, 0.8, 0.16),
                (1390.0, 1.0, 0.20),
                (2310.0, 0.6, 0.13),
                (3730.0, 0.5, 0.09),
                (5170.0, 0.3, 0.05),
            ],
            0.8,
        ),
        Sound::Thud => {
            let mut all = sweep(0.3, |t| 75.0 + 130.0 * fade(t, 0.02), |t| fade(t, 0.06));
            let tap = make(0.1, |t| {
                band.pass(dice.noise(), 700.0, 0.9) * fade(t, 0.012)
            });
            add(&mut all, 0.0, 2.0, &tap);
            all
        }
        Sound::Knock => struck(
            0.3,
            &[
                (330.0, 1.0, 0.045),
                (735.0, 0.7, 0.03),
                (1480.0, 0.3, 0.015),
            ],
            0.6,
        ),
        Sound::Hop => sweep(
            0.2,
            |t| 260.0 + 2400.0 * t,
            |t| (t / 0.008).min(1.0) * fade(t, 0.06),
        ),
        Sound::Dash => make(0.5, |t| {
            let up = (t / 0.08).min(1.0);
            let f = 500.0 + 2600.0 * up * fade(t, 0.16);
            band.pass(dice.noise(), f, 0.5) * up * fade(t, 0.12)
        }),
        Sound::Fall => sweep(
            0.7,
            |t| 1250.0 * fade(t, 0.55) + 18.0 * (t * 9.0 * TAU).sin(),
            |t| (t / 0.03).min(1.0) * (1.0 - t / 0.7),
        ),
        Sound::Shatter => {
            let mut all = make(0.12, |t| {
                band.pass(dice.noise(), 4200.0, 1.4) * fade(t, 0.025)
            });
            for _ in 0..34 {
                let r = dice.roll();
                let (at, f) = (r * r * 0.35, 2200.0 + 5600.0 * dice.roll());
                let piece = struck(0.2, &[(f, 1.0, 0.03), (f * 1.52, 0.6, 0.02)], 0.2);
                add(&mut all, at, 0.35 * (1.0 - at * 2.0), &piece);
            }
            all
        }
        Sound::Sizzle => {
            let mut hold = 0.0;
            let mut all = make(1.0, |t| {
                // Crackles.
                if dice.roll() < 0.002 {
                    hold = 1.0;
                }
                hold *= 0.995;
                let hiss = band.pass(dice.noise(), 5200.0, 1.2);
                hiss * (0.45 + hold) * (t / 0.01).min(1.0) * fade(t, 0.28)
            });
            let gulp = sweep(0.35, |t| 90.0 + 260.0 * fade(t, 0.09), |t| fade(t, 0.1));
            add(&mut all, 0.0, 0.8, &gulp);
            all
        }
        Sound::Zip => sweep(
            0.3,
            |t| 320.0 + 5200.0 * t * t * 8.0,
            |t| (t / 0.02).min(1.0) * (1.0 - t / 0.3),
        ),
        Sound::Return => {
            let mut all = tune(&[(0.0, G, 0.07), (0.06, 2.0 * C, 0.07), (0.12, 2.0 * E, 0.14)]);
            let air = make(0.3, |t| {
                band.pass(dice.noise(), 6500.0, 0.4) * (t / 0.1).min(1.0) * fade(t, 0.08)
            });
            add(&mut all, 0.0, 0.8, &air);
            all
        }
        Sound::Join => tune(&[(0.0, C, 0.08), (0.08, E, 0.08), (0.16, G, 0.18)]),
        Sound::Leave => tune(&[(0.0, G, 0.08), (0.09, E, 0.08), (0.18, C, 0.18)]),
        Sound::Count => tune(&[(0.0, G, 0.13)]),
        Sound::Go => tune(&[
            (0.0, C * 2.0, 0.3),
            (0.0, E * 2.0, 0.3),
            (0.0, G * 2.0, 0.35),
        ]),
        Sound::Gate => {
            let mut all = Vec::new();
            for (i, at) in [0.0, 0.07, 0.12, 0.155, 0.18].into_iter().enumerate() {
                let f = 190.0 + 17.0 * i as f32;
                let tones = [(f, 1.0, 0.05), (f * 2.7, 0.6, 0.04), (f * 5.1, 0.3, 0.02)];
                add(
                    &mut all,
                    at,
                    0.7f32.powi(i as i32),
                    &struck(0.3, &tones, 0.8),
                );
            }
            all
        }
        Sound::Win => tune(&[
            (0.0, C, 0.1),
            (0.11, E, 0.1),
            (0.22, G, 0.1),
            (0.33, 2.0 * C, 0.2),
            (0.55, G, 0.1),
            (0.66, C, 0.45),
            (0.66, E, 0.45),
            (0.66, G, 0.45),
            (0.66, 2.0 * C, 0.5),
        ]),
        Sound::Home => tune(&[(0.0, G, 0.1), (0.1, 2.0 * C, 0.1), (0.1, 2.0 * E, 0.22)]),
        Sound::Tick => struck(0.1, &[(1150.0, 1.0, 0.018), (2750.0, 0.5, 0.009)], 0.4),
        Sound::End => tune(&[
            (0.0, G, 0.12),
            (0.15, G, 0.08),
            (0.25, G, 0.08),
            (0.35, 2.0 * C, 0.2),
            (0.6, D * 1.5, 0.15),
            (0.8, C, 0.6),
            (0.8, E, 0.6),
            (0.8, G, 0.6),
            (0.8, 2.0 * C, 0.7),
        ]),
        Sound::Bubble => sweep(
            0.14,
            |t| 130.0 + 2300.0 * t,
            |t| (t / 0.015).min(1.0) * fade(t, 0.035),
        ),
    };
    let most = all.iter().fold(0f32, |most, v| most.max(v.abs()));
    let end = all.len();
    let last = (0.02 * RATE as f32) as usize;
    for (i, v) in all.iter_mut().enumerate() {
        *v *= ((end - i) as f32 / last as f32).min(1.0) / most;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sounds_can_be_heard_and_end_softly() {
        for (i, which) in ALL.into_iter().enumerate() {
            assert_eq!(which as usize, i);
            let samples = sound(which);
            assert!(samples.iter().all(|v| v.is_finite() && v.abs() <= 1.0001));
            let power = samples.iter().map(|v| v * v).sum::<f32>() / samples.len() as f32;
            assert!(power.sqrt() > 0.02, "{which:?} is as good as silent");
            assert!(samples.last().unwrap().abs() < 0.01, "{which:?} clicks");
            // As much above as below, or speakers would thump.
            let mean = samples.iter().sum::<f32>() / samples.len() as f32;
            assert!(mean.abs() < 0.02, "{which:?} is {mean} off");
        }
    }
}
