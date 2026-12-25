//! What comes in while it plays: the voices of people, and what a microphone hears.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Seconds that are kept. Who reads later than that jumps ahead.
const KEPT: f64 = 0.5;
/// Seconds that one waits for, so that parts which come late leave no gap.
const AHEAD: f64 = 0.06;

/// The last samples of something that has no end. Many can read it, each at its own place.
#[derive(Clone, Debug)]
pub struct Live(Arc<Mutex<Ring>>);

#[derive(Debug)]
struct Ring {
    rate: f64,
    samples: VecDeque<i16>,
    /// How many there were before the first of them.
    gone: u64,
}

impl Live {
    pub fn new(rate: u32) -> Self {
        Self(Arc::new(Mutex::new(Ring {
            rate: rate.into(),
            samples: VecDeque::new(),
            gone: 0,
        })))
    }

    fn ring(&self) -> MutexGuard<'_, Ring> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, samples: impl IntoIterator<Item = i16>) {
        let ring = &mut *self.ring();
        ring.samples.extend(samples);
        let most = (ring.rate * KEPT) as usize;
        let over = ring.samples.len().saturating_sub(most);
        ring.samples.drain(..over);
        ring.gone += over as u64;
    }

    /// The sample at a place, which moves if there is nothing there. Then all is silent until
    /// enough has come.
    pub(crate) fn read(&self, at: &mut f64, waits: &mut bool, by: f64) -> f32 {
        let ring = &*self.ring();
        let (first, end) = (
            ring.gone as f64,
            ring.gone as f64 + ring.samples.len() as f64,
        );
        let ahead = ring.rate * AHEAD;
        if *at < first || *at > end {
            *at = (end - ahead).max(first);
        }
        if *waits {
            if end - *at < ahead {
                return 0.0;
            }
            *waits = false;
        }
        let place = (*at - first) as usize;
        let (Some(a), Some(b)) = (ring.samples.get(place), ring.samples.get(place + 1)) else {
            *waits = true;
            return 0.0;
        };
        let part = at.fract() as f32;
        *at += by;
        (f32::from(*a) + (f32::from(*b) - f32::from(*a)) * part) / 32768.0
    }
}

/// How loud samples are, 0 to 1. Speech near a microphone is above 0.05.
pub fn loudness(samples: &[f32]) -> f32 {
    let sum: f32 = samples.iter().map(|v| v * v).sum();
    (sum / samples.len().max(1) as f32).sqrt()
}

/// Samples a second of what is written down.
pub const SPOKEN: u32 = 16_000;
/// 20 ms.
const PART: usize = SPOKEN as usize / 50;
/// In parts of 20 ms: how long someone has time to begin, how long a pause ends it, and how long
/// they can go on.
const BEGIN: usize = 8 * 50;
const PAUSE: usize = 60;
const LONGEST: usize = 25 * 50;
/// Kept of before they began.
const BEFORE: usize = 15;
/// Parts that must be loud, so that a knock is not speech.
const SURE: usize = 4;

/// Listens to one person until they stop.
#[derive(Debug)]
pub struct Listener {
    /// Samples that come for one that is kept, and what is added up of the next one.
    each: f64,
    due: f64,
    sum: (f32, u32),
    kept: Vec<i16>,
    part: Vec<f32>,
    /// How loud the room is by itself.
    floor: f32,
    parts: usize,
    loud: usize,
    quiet: usize,
    began: bool,
}

impl Listener {
    /// `rate` is samples a second of the microphone.
    pub fn new(rate: u32) -> Self {
        let each = f64::from(rate) / f64::from(SPOKEN);
        Self {
            each,
            due: each,
            sum: (0.0, 0),
            kept: Vec::new(),
            part: Vec::new(),
            floor: 0.02,
            parts: 0,
            loud: 0,
            quiet: 0,
            began: false,
        }
    }

    /// Takes samples of one channel. When they have stopped, gives a WAV file of what was said, or
    /// none if there was nothing.
    pub fn hear(&mut self, samples: &[f32]) -> Option<Option<Vec<u8>>> {
        for v in samples {
            self.sum.0 += v;
            self.sum.1 += 1;
            self.due -= 1.0;
            if self.due > 0.0 {
                continue;
            }
            self.due += self.each;
            let (sum, count) = std::mem::take(&mut self.sum);
            self.part.push(sum / count as f32);
            if self.part.len() == PART
                && let Some(end) = self.part()
            {
                return Some(end);
            }
        }
        None
    }

    fn part(&mut self) -> Option<Option<Vec<u8>>> {
        let part = std::mem::take(&mut self.part);
        let loud = loudness(&part);
        self.floor = if loud < self.floor {
            loud
        } else {
            self.floor + (loud - self.floor) * 0.002
        };
        let whole = part.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16);
        self.kept.extend(whole);
        self.parts += 1;
        if loud > (self.floor * 3.0).max(0.008) {
            (self.loud, self.quiet) = (self.loud + 1, 0);
        } else {
            self.quiet += 1;
            if !self.began {
                self.loud = 0;
            }
        }
        if !self.began {
            self.began = self.loud >= SURE;
            let over = self.kept.len().saturating_sub(BEFORE * PART);
            self.kept.drain(..over);
            if self.began {
                self.parts = 0;
            } else if self.parts >= BEGIN {
                return Some(None);
            }
            return None;
        }
        let ended = self.quiet >= PAUSE || self.parts >= LONGEST;
        ended.then(|| Some(mono(SPOKEN, &self.kept)))
    }
}

/// A WAV file of one channel.
pub fn mono(rate: u32, samples: &[i16]) -> Vec<u8> {
    crate::write(rate, 1, samples.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sound;

    fn tone(rate: u32, seconds: f64, loud: f32) -> Vec<f32> {
        let wave = |i: usize| (i as f32 * 300.0 * std::f32::consts::TAU / rate as f32).sin();
        let count = (f64::from(rate) * seconds) as usize;
        (0..count).map(|i| wave(i) * loud).collect()
    }

    fn listen(rate: u32, parts: &[(f64, f32)]) -> Option<Option<Vec<u8>>> {
        let mut listener = Listener::new(rate);
        let all: Vec<f32> = parts.iter().flat_map(|(s, l)| tone(rate, *s, *l)).collect();
        all.chunks(441).find_map(|part| listener.hear(part))
    }

    #[test]
    fn it_ends_when_they_stop() {
        for rate in [16_000, 44_100, 48_000] {
            let wav = listen(rate, &[(1.0, 0.002), (2.0, 0.2), (3.0, 0.002)]);
            let sound = Sound::read(wav.unwrap().unwrap().into()).unwrap();
            assert_eq!(sound.rate, SPOKEN);
            let seconds = sound.seconds();
            assert!((3.2..3.6).contains(&seconds), "{seconds} at {rate}");
        }
    }

    #[test]
    fn short_pauses_and_knocks_do_not_count() {
        let wav = listen(48_000, &[(1.0, 0.2), (0.8, 0.0), (1.0, 0.2), (2.0, 0.0)]);
        let seconds = Sound::read(wav.unwrap().unwrap().into()).unwrap().seconds();
        assert!(seconds > 3.8, "{seconds}");
        assert_eq!(
            listen(48_000, &[(1.0, 0.0), (0.04, 0.5), (8.0, 0.0)]),
            Some(None)
        );
        // Nobody has said anything yet, but there is still time.
        assert_eq!(listen(48_000, &[(5.0, 0.001)]), None);
        // Nobody can go on for ever.
        assert!(listen(48_000, &[(30.0, 0.2)]).unwrap().is_some());
    }

    #[test]
    fn many_read_what_comes_and_nobody_waits_for_what_is_lost() {
        let live = Live::new(1000);
        let (mut at, mut waits) = (0.0, true);
        live.push([1000; 40]);
        assert_eq!(live.read(&mut at, &mut waits, 1.0), 0.0);
        live.push([1000; 40]);
        let other = (at, waits);
        let heard = |at: &mut f64, waits: &mut bool| live.read(at, waits, 1.0) > 0.0;
        assert_eq!((0..200).filter(|_| heard(&mut at, &mut waits)).count(), 79);
        let (mut at, mut waits) = other;
        assert!(heard(&mut at, &mut waits));
        // It was away for long: it goes on near the end.
        live.push([1000; 5000]);
        assert!(heard(&mut at, &mut waits));
        assert!(at > 5000.0, "{at}");
    }
}
