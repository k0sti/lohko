//! Music in the manner of Marble Madness: tones of a few sine waves that bend each other, as
//! its sound chip made them, odd scales and beats, and a tune of its own for each place. The
//! tunes are not those of that game. They are composed from a number: a [`Mood`] says in which
//! scale, beat and turns of harmony, and chance finds the melody.

use std::f32::consts::TAU;

use crate::synth::{Dice, RATE};

/// How a tune is made.
pub struct Mood {
    pub name: &'static str,
    /// Sixteenths in a minute, and in a bar.
    pace: f32,
    bar: usize,
    /// Half tones over the ground tone.
    scale: &'static [i32],
    /// The ground tone, in half tones from A at 440 Hz.
    ground: i32,
    /// Steps of the scale that the harmony stands on, bar by bar, and in the second part.
    turns: [[i32; 4]; 2],
    /// Sixteenths of a bar on which the bass plays, each with its step over the harmony.
    bass: &'static [(usize, i32)],
    /// The same for the drums: low, high and wooden ones.
    drums: [&'static [usize]; 3],
    lead: Tone,
    /// Of the quick notes under the melody.
    figure: Tone,
}

/// A wave that bends another.
#[derive(Clone, Copy)]
struct Tone {
    /// Its frequency in those of the note, how far it bends, and how soon that is over.
    ratio: f32,
    bend: f32,
    dull: f32,
    /// Seconds until it is loud, and until it is gone to a third.
    rise: f32,
    fall: f32,
}

const fn tone(ratio: f32, bend: f32, dull: f32, rise: f32, fall: f32) -> Tone {
    Tone {
        ratio,
        bend,
        dull,
        rise,
        fall,
    }
}

const BRASS: Tone = tone(1.0, 2.6, 0.25, 0.02, 0.5);
const REED: Tone = tone(2.0, 1.5, 0.4, 0.015, 0.45);
const BELL: Tone = tone(3.5, 1.8, 0.35, 0.002, 0.7);
const GLASS: Tone = tone(7.0, 0.8, 0.12, 0.002, 0.5);
const WOOD: Tone = tone(4.0, 1.2, 0.03, 0.002, 0.13);
const PLUCK: Tone = tone(3.0, 1.9, 0.07, 0.002, 0.2);
const BASS: Tone = tone(1.0, 2.2, 0.09, 0.004, 0.26);

pub const MOODS: [Mood; 6] = [
    // Bright, with a raised fourth.
    Mood {
        name: "meadow",
        pace: 520.0,
        bar: 16,
        scale: &[0, 2, 4, 6, 7, 9, 11],
        ground: -9,
        turns: [[0, 1, 0, 4], [5, 1, 3, 4]],
        bass: &[(0, 0), (3, 0), (6, 4), (8, 0), (11, 2), (14, 4)],
        drums: [&[0, 8, 11], &[2, 6, 10, 14], &[4, 12, 15]],
        lead: REED,
        figure: PLUCK,
    },
    // A march in the dark.
    Mood {
        name: "march",
        pace: 480.0,
        bar: 16,
        scale: &[0, 2, 3, 5, 7, 9, 10],
        ground: -12,
        turns: [[0, 0, 3, 6], [2, 3, 6, 4]],
        bass: &[
            (0, 0),
            (2, 0),
            (4, 7),
            (6, 0),
            (8, 0),
            (10, 4),
            (12, 7),
            (14, 6),
        ],
        drums: [&[0, 4, 8, 12], &[2, 6, 10, 14, 15], &[3, 11]],
        lead: BRASS,
        figure: WOOD,
    },
    // Seven eighths, from the desert.
    Mood {
        name: "sands",
        pace: 540.0,
        bar: 14,
        scale: &[0, 1, 4, 5, 7, 8, 10],
        ground: -10,
        turns: [[0, 0, 1, 0], [3, 1, 6, 0]],
        bass: &[(0, 0), (3, 0), (4, 4), (6, 0), (8, 1), (10, 0), (12, 4)],
        drums: [&[0, 6, 10], &[4, 8, 12], &[2, 3, 7, 11, 13]],
        lead: REED,
        figure: PLUCK,
    },
    // Whole tones: nothing is at rest.
    Mood {
        name: "heights",
        pace: 430.0,
        bar: 12,
        scale: &[0, 2, 4, 6, 8, 10],
        ground: -7,
        turns: [[0, 1, 0, 5], [2, 1, 3, 4]],
        bass: &[(0, 0), (4, 3), (6, 0), (10, 4)],
        drums: [&[0, 6], &[3, 9, 11], &[8]],
        lead: BELL,
        figure: GLASS,
    },
    // Five beats, cold and in haste.
    Mood {
        name: "frost",
        pace: 560.0,
        bar: 20,
        scale: &[0, 2, 3, 5, 7, 8, 11],
        ground: -8,
        turns: [[0, 5, 3, 4], [3, 0, 5, 4]],
        bass: &[
            (0, 0),
            (2, 0),
            (6, 4),
            (8, 0),
            (12, 2),
            (14, 4),
            (16, 6),
            (18, 4),
        ],
        drums: [&[0, 6, 12], &[4, 10, 14, 18], &[8, 9, 16, 19]],
        lead: BELL,
        figure: WOOD,
    },
    // Silly, on five tones.
    Mood {
        name: "jungle",
        pace: 580.0,
        bar: 16,
        scale: &[0, 3, 5, 7, 10],
        ground: -14,
        turns: [[0, 0, 2, 0], [3, 2, 4, 3]],
        bass: &[(0, 0), (3, 2), (4, 0), (7, 3), (10, 0), (12, 4), (13, 3)],
        drums: [&[0, 3, 8, 11], &[6, 14], &[2, 5, 7, 10, 12, 13]],
        lead: BRASS,
        figure: WOOD,
    },
];

/// Which music, and how much of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tune {
    /// In [`MOODS`].
    pub mood: usize,
    pub seed: u32,
    pub part: Part,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Part {
    /// Only the bass and the figure, while everyone waits.
    #[default]
    Quiet,
    Full,
    /// Faster and higher, when time runs out.
    Haste,
}

/// Bars that a tune is made of: a first part, which comes again, and a second one.
const FORM: [usize; 8] = [0, 0, 1, 0, 2, 2, 1, 0];
const PHRASE: usize = 4;

/// A note of the melody: when it begins within the bar, its step of the scale over the
/// harmony, and how many sixteenths it is long.
type Note = (usize, i32, usize);

struct Playing {
    tone: Tone,
    frequency: f32,
    /// Seconds since it began, and after which it is let go.
    age: f32,
    long: f32,
    phases: [f32; 2],
    sides: [f32; 2],
}

/// Plays one tune until it is told another, and changes at the end of a bar.
pub struct Music {
    now: Option<Tune>,
    next: Option<Tune>,
    /// Bars of the melody, by phrase.
    melody: Vec<[Vec<Note>; PHRASE]>,
    /// Steps of the figure, one for each two sixteenths.
    figure: Vec<i32>,
    playing: Vec<Playing>,
    drums: Vec<(usize, f32)>,
    dice: Dice,
    /// Of the bar and sixteenth that come next, and samples until then.
    bar: usize,
    beat: usize,
    wait: f32,
}

/// One phrase of melody: a thought, the same a little changed, and an end.
fn phrase(mood: &Mood, dice: &mut Dice, high: i32) -> [Vec<Note>; PHRASE] {
    let mut pick = |n: usize| (dice.roll() * n as f32) as usize;
    let mut thought = |start: i32| {
        let mut notes: Vec<Note> = Vec::new();
        let (mut at, mut step) = (pick(3), start);
        while at < mood.bar {
            let long = [1, 2, 2, 3, 3, 4, 6][pick(7)].min(mood.bar - at);
            // On the beat it is a tone of the chord, and between them it walks.
            if at.is_multiple_of(4) {
                step = [0, 2, 4, 7][pick(4)] + high;
            } else {
                step += [-2, -1, -1, 1, 1, 2][pick(6)];
            }
            step = step.clamp(high - 3, high + 9);
            // Now and then a breath.
            if pick(6) > 0 {
                notes.push((at, step, long));
            }
            at += long;
        }
        notes
    };
    let first = thought(high + 2);
    let second = thought(high + 4);
    let last = vec![(0, high + 4, 3), (3, high + 2, 3), (6, high, mood.bar - 6)];
    // The same again, but it goes elsewhere in the end.
    let half = mood.bar / 2;
    let early = |n: &&Note| n.0 < half;
    let turned: Vec<Note> = (first.iter().filter(early))
        .chain(second.iter().filter(|n| !early(n)))
        .copied()
        .collect();
    [first, second, turned, last]
}

impl Default for Music {
    fn default() -> Self {
        Self::new()
    }
}

impl Music {
    pub fn new() -> Self {
        Self {
            now: None,
            next: None,
            melody: Vec::new(),
            figure: Vec::new(),
            playing: Vec::new(),
            drums: Vec::new(),
            dice: Dice::new(31),
            bar: 0,
            beat: 0,
            wait: 0.0,
        }
    }

    /// None lets it end with the bar.
    pub fn set(&mut self, tune: Option<Tune>) {
        self.next = tune;
    }

    fn compose(&mut self, tune: Tune) {
        let mood = &MOODS[tune.mood % MOODS.len()];
        let mut dice = Dice::new(tune.seed.wrapping_mul(2654435761) ^ (tune.mood as u32 * 977));
        // The first rolls of close numbers are alike.
        (0..8).for_each(|_| _ = dice.roll());
        let octave = mood.scale.len() as i32;
        self.melody = [0, octave / 2, octave - 2]
            .map(|high| phrase(mood, &mut dice, high))
            .into();
        let steps = [0, 2, 4, octave, octave + 2, 4, 2, 6];
        self.figure = (0..mood.bar / 2)
            .map(|_| steps[(dice.roll() * steps.len() as f32) as usize])
            .collect();
        (self.bar, self.beat) = (0, 0);
    }

    fn note(&mut self, tone: Tone, half_tones: i32, long: f32, loud: f32, pan: f32) {
        let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        self.playing.push(Playing {
            tone,
            frequency: 440.0 * 2f32.powf(half_tones as f32 / 12.0),
            age: 0.0,
            long,
            phases: [0.0; 2],
            sides: [angle.cos() * loud, angle.sin() * loud],
        });
    }

    /// Begin what begins with this sixteenth, and give its length in samples.
    fn step(&mut self) -> f32 {
        let part = |t: Option<Tune>| t.map(|t| t.part);
        // It does not wait when the gate opens.
        let opens = part(self.now) == Some(Part::Quiet) && part(self.next) == Some(Part::Full);
        if (self.beat == 0 || opens) && self.now != self.next {
            // Otherwise another part of the same tune goes on where it is.
            let same = |t: Option<Tune>| t.map(|t| (t.mood, t.seed));
            if let Some(next) = self.next
                && (opens || same(self.now) != same(self.next))
            {
                self.compose(next);
            }
            self.now = self.next;
        }
        let Some(tune) = self.now else {
            // Look again soon.
            return RATE as f32 * 0.05;
        };
        let mood = &MOODS[tune.mood % MOODS.len()];
        let haste = tune.part == Part::Haste;
        let pace = mood.pace * if haste { 1.22 } else { 1.0 };
        let sixteenth = 60.0 / pace;
        let (section, bar) = (FORM[self.bar / PHRASE % FORM.len()], self.bar % PHRASE);
        let harmony = mood.turns[(section == 2) as usize][bar];
        let ground = mood.ground + if haste { 2 } else { 0 };
        let pitch = |step: i32| {
            let count = mood.scale.len() as i32;
            let step = harmony + step;
            ground + 12 * step.div_euclid(count) + mood.scale[step.rem_euclid(count) as usize]
        };
        let full = tune.part != Part::Quiet;
        let beat = self.beat;

        for (_, step) in mood.bass.iter().filter(|(at, _)| *at == beat) {
            self.note(BASS, pitch(*step) - 24, 1.8 * sixteenth, 0.30, 0.0);
        }
        if self.beat.is_multiple_of(2) {
            let step = self.figure[self.beat / 2 % self.figure.len()];
            let pan = if self.beat.is_multiple_of(4) {
                -0.5
            } else {
                0.5
            };
            let loud = if section == 1 { 0.13 } else { 0.10 };
            self.note(mood.figure, pitch(step), sixteenth, loud, pan);
        }
        if full {
            let notes = self.melody[section][bar].clone();
            for (_, step, long) in notes.iter().filter(|n| n.0 == beat) {
                let long = *long as f32 * sixteenth * 0.92;
                self.note(mood.lead, pitch(*step) + 12, long, 0.15, 0.12);
                // An answer from the other side.
                if section == 2 {
                    self.note(mood.lead, pitch(*step - 2), long, 0.09, -0.4);
                }
            }
            for (kind, beats) in mood.drums.iter().enumerate() {
                if beats.contains(&beat) {
                    self.drums.push((kind, 0.0));
                }
            }
        }
        self.beat += 1;
        if self.beat == mood.bar {
            (self.bar, self.beat) = (self.bar + 1, 0);
        }
        sixteenth * RATE as f32
    }

    /// Add the next samples, left and right by turns.
    pub fn add(&mut self, out: &mut [f32], loud: f32) {
        let mut out = out;
        while !out.is_empty() {
            if self.wait < 1.0 {
                self.wait += self.step();
            }
            let count = (self.wait as usize).min(out.len() / 2).max(1);
            let (now, rest) = out.split_at_mut((2 * count).min(out.len()));
            self.ring(now, loud);
            self.wait -= count as f32;
            out = rest;
        }
    }

    fn ring(&mut self, out: &mut [f32], loud: f32) {
        let second = 1.0 / RATE as f32;
        for note in &mut self.playing {
            let Tone {
                ratio,
                bend,
                dull,
                rise,
                fall,
            } = note.tone;
            // What fades is worked out once in a while, and is straight between.
            let level = |age: f32| {
                let over = (age - note.long).max(0.0);
                (age / rise).min(1.0) * (-age / fall - over / 0.05).exp()
            };
            let bent = |age: f32| bend * (0.25 + 0.75 * (-age / dull).exp());
            for out in out.chunks_mut(2 * 32) {
                let count = out.len() as f32 / 2.0;
                let ends = [note.age, note.age + count * second];
                let ([a, b], [c, d]) = (ends.map(level), ends.map(bent));
                for (i, out) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let t = i as f32 / count;
                    let [over, under] = &mut note.phases;
                    *over = (*over + note.frequency * ratio * second).fract();
                    *under = (*under + note.frequency * second).fract();
                    let by = (c + (d - c) * t) * (*over * TAU).sin();
                    let v = (*under * TAU + by).sin() * (a + (b - a) * t) * loud;
                    (out[0], out[1]) = (out[0] + v * note.sides[0], out[1] + v * note.sides[1]);
                }
                note.age = ends[1];
            }
        }
        let gone = |n: &Playing| n.age > n.long + 0.4 || n.age > 7.0 * n.tone.fall;
        self.playing.retain(|n| !gone(n));

        for (kind, age) in &mut self.drums {
            for out in out.as_chunks_mut::<2>().0 {
                let t = *age;
                let v = match kind {
                    0 => {
                        (TAU * (48.0 * t + 5.0 * (1.0 - (-t / 0.03).exp()))).sin()
                            * (-t / 0.09).exp()
                            * 0.42
                    }
                    1 => self.dice.noise() * (-t / 0.018).exp() * 0.07,
                    _ => (TAU * 820.0 * t).sin() * (-t / 0.022).exp() * 0.13,
                };
                out.iter_mut().for_each(|o| *o += v * loud);
                *age += second;
            }
        }
        self.drums.retain(|d| d.1 < 0.6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(music: &mut Music, seconds: f32) -> Vec<f32> {
        let mut all = vec![0.0; 2 * (seconds * RATE as f32) as usize];
        // In uneven pieces, as the speakers ask for them.
        all.chunks_mut(2 * 441).for_each(|out| music.add(out, 1.0));
        all
    }

    fn power(samples: &[f32]) -> f32 {
        (samples.iter().map(|v| v * v).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn every_mood_plays_on_and_is_like_no_other() {
        let mut all: Vec<Vec<f32>> = Vec::new();
        for (mood, Mood { name, .. }) in MOODS.iter().enumerate() {
            for seed in [1, 2] {
                let mut music = Music::new();
                music.set(Some(Tune {
                    mood,
                    seed,
                    part: Part::Full,
                }));
                let samples = play(&mut music, 40.0);
                let most = samples.iter().fold(0f32, |m, v| m.max(v.abs()));
                println!("{name} {seed}: {most:.2}");
                assert!(most < 1.6);
                for second in samples.chunks(2 * RATE as usize) {
                    assert!((0.03..0.5).contains(&power(second)), "{}", power(second));
                }
                assert!(music.playing.len() < 40);
                assert!(!all.contains(&samples));
                all.push(samples);
            }
        }
    }

    #[test]
    fn it_ends_with_the_bar_and_is_quiet_before_the_race() {
        let mut music = Music::new();
        assert_eq!(power(&play(&mut music, 1.0)), 0.0);
        let mut tune = Tune {
            mood: 1,
            seed: 5,
            part: Part::Quiet,
        };
        music.set(Some(tune));
        let quiet = power(&play(&mut music, 16.0));
        tune.part = Part::Full;
        music.set(Some(tune));
        assert!(power(&play(&mut music, 16.0)) > 1.15 * quiet);
        music.set(None);
        play(&mut music, 5.0);
        assert!(power(&play(&mut music, 1.0)) < 1e-3);
    }
}
