//! The weather of an app with air in its sky: how grey it is, where lightning strikes, and how rain
//! and thunder sound.

use std::{
    f64::consts::TAU,
    sync::{Arc, OnceLock},
};

use glam::{DVec3, Vec3};
use lohko_render::{
    air::{Air, Aurora, CLEAR, Colours, Rain},
    clouds::{Clouds, Flash, dice},
};
use lohko_sound::Sound;

/// Metres from the node of the sky up to its clouds.
const HIGH: f64 = 480.0;
/// Metres a second.
const FALLS: f64 = 11.0;
const FLAKES_FALL: f64 = 1.5;
const SOUND: f64 = 343.0;
/// Seconds in which lightning strikes once at most, and how long thunder can be on its way.
const SPELL: f64 = 5.0;
const LONGEST: f64 = 24.0;
/// Metres around someone in which it strikes, which are places in a grid as wide.
const AROUND: f64 = 3000.0;

/// What the properties of a sky say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Weather {
    /// Where the node is.
    pub at: DVec3,
    pub insects: bool,
    pub chimneys: bool,
    pub clouds: f64,
    pub wind: DVec3,
    pub rain: f64,
    pub snow: f64,
    pub thunder: f64,
    pub volume: f64,
    pub aurora: f64,
    /// How long the app has run.
    pub seconds: f64,
}

/// One lightning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Strike {
    pub when: f64,
    pub at: DVec3,
    pub seed: u32,
}

impl Strike {
    /// How bright it is so long after it struck. It goes up and down once, as light that flickers
    /// is bad for some people.
    fn power(&self, seconds: f64) -> f32 {
        let since = seconds - self.when;
        if !(0.0..1.2).contains(&since) {
            return 0.0;
        }
        ((since / 0.06).min(1.0) * (-4.5 * (since - 0.06).max(0.0)).exp()) as f32
    }

    /// How far its thunder is for one who is here, in seconds, or nothing if it has not come yet.
    pub fn heard(&self, seconds: f64, here: DVec3) -> Option<f64> {
        let since = seconds - self.when - self.at.distance(here) / SOUND;
        (since >= 0.0).then_some(since)
    }
}

impl Weather {
    fn gloom(&self) -> f64 {
        let full = (self.clouds - 0.75).max(0.0) * 1.6;
        let snow = self.snow * 0.55;
        (self.rain * 0.9)
            .max(self.thunder * 0.75)
            .max(full)
            .max(snow)
    }

    /// Metres after which fog hides about two thirds, if it is `fog` without rain or snow.
    pub fn fog(&self, fog: f32) -> f32 {
        let fog = if fog > 0.0 { fog } else { CLEAR };
        1.0 / (1.0 / fog + self.rain as f32 / 4000.0 + self.snow as f32 / 900.0)
    }

    pub fn air(&self, sun: Vec3, moon: Option<Vec3>) -> Air {
        let falls = self.rain.max(self.snow);
        let cover = self.clouds.max(falls * 0.95).max(self.thunder * 0.8);
        // Of both it is the one that there is more of.
        let is_snow = self.snow > self.rain;
        let speed = self
            .wind
            .with_y(if is_snow { -FLAKES_FALL } else { -FALLS });
        Air {
            sun,
            moon,
            gloom: self.gloom() as f32,
            clouds: (cover > 0.0).then(|| Clouds {
                cover: cover as f32,
                at: self.at + DVec3::Y * HIGH,
                drift: self.wind * self.seconds,
                wind: self.wind,
                seconds: self.seconds,
                flash: None,
            }),
            rain: (falls > 0.0).then(|| Rain {
                amount: falls as f32,
                speed: speed.as_vec3(),
                seconds: self.seconds,
                fallen: speed * self.seconds,
                snow: is_snow,
            }),
            aurora: (self.aurora > 0.0).then_some(Aurora {
                power: self.aurora as f32,
                seconds: self.seconds,
            }),
        }
    }

    /// The lightning of the last while that one who is here may see or hear, the last one first.
    /// It is the same on every machine.
    pub fn strikes(&self, here: DVec3) -> impl Iterator<Item = Strike> + use<> {
        let Self {
            at,
            thunder,
            seconds,
            ..
        } = *self;
        let tile = (here / AROUND).round();
        let now = (seconds / SPELL).floor() as i64;
        let spells = (0..=(LONGEST / SPELL) as i64).map(move |ago| now - ago);
        spells.filter_map(move |spell| {
            let luck = |c: u32| f64::from(dice(spell, 77, c));
            let when = (spell as f64 + 0.6 * luck(1)) * SPELL;
            if spell < 0 || luck(2) >= thunder * 0.9 || when > seconds {
                return None;
            }
            let (turn, far) = (luck(3) * TAU, 400.0 + 2300.0 * luck(4));
            let ground = tile * AROUND + DVec3::new(turn.cos(), 0.0, turn.sin()) * far;
            Some(Strike {
                when,
                at: DVec3::new(ground.x, at.y + HIGH + 30.0, ground.z),
                seed: spell as u32,
            })
        })
    }

    pub fn flash(&self, here: DVec3) -> Option<Flash> {
        let last = self.strikes(here).next()?;
        let power = last.power(self.seconds);
        (power > 0.004).then_some(Flash {
            at: last.at,
            // A little into the land, which may be lower than the node.
            high: HIGH as f32 + 130.0,
            seed: last.seed,
            power,
        })
    }
}

/// The light of the sun, of a moon, and from all around, beside a sun of a clear day.
pub(crate) fn light(air: &Air) -> (Vec3, Vec3, Vec3) {
    let colours: Colours = air.colours();
    let up = air.moon.map_or(0.0, |m| (m.y * 6.0).clamp(0.0, 1.0));
    let moon = Vec3::new(0.40, 0.52, 0.78) * Colours::night(air.sun.y) * up;
    (colours.sun, moon * (1.0 - 0.9 * air.gloom), colours.around)
}

const RATE: u32 = 22_050;

/// Noise from -1 to 1, always the same one.
fn noise(seed: u32) -> impl FnMut() -> f32 {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn sound(samples: &[f32]) -> Arc<Sound> {
    let samples = samples
        .iter()
        .map(|v| (v.clamp(-1.0, 1.0) * 32_000.0) as i16);
    Arc::new(Sound::whole(RATE, 1, samples.collect()).expect("a usual rate and one channel"))
}

/// Rain that goes on without an end.
pub(crate) fn rain() -> Arc<Sound> {
    static MADE: OnceLock<Arc<Sound>> = OnceLock::new();
    let make = || {
        let (long, over) = (RATE as usize * 6, RATE as usize / 2);
        let mut next = noise(7);
        let (mut low, mut soft, mut drop, mut ring) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let all: Vec<f32> = (0..long + over)
            .map(|i| {
                let v = next();
                low += (v - low) * 0.03;
                soft += (v - soft) * 0.35;
                // Single drops close by.
                if next() > 0.9985 {
                    (drop, ring) = (0.25 + 0.25 * next().abs(), 0.35 + 0.5 * next().abs());
                }
                drop *= 0.985;
                (soft - low) * 0.32 + low * 0.5 + drop * (i as f32 * ring).sin() * 0.5
            })
            .collect();
        // The end goes over into the beginning.
        let loops = (0..long).map(|i| {
            let part = (i as f32 / over as f32).min(1.0);
            match i < over {
                true => all[i] * part.sqrt() + all[long + i] * (1.0 - part).sqrt(),
                false => all[i],
            }
        });
        sound(&loops.collect::<Vec<_>>())
    };
    MADE.get_or_init(make).clone()
}

/// Kinds of thunder.
const CLAPS: usize = 3;

pub(crate) fn thunder(seed: u32) -> Arc<Sound> {
    static MADE: [OnceLock<Arc<Sound>>; CLAPS] = [const { OnceLock::new() }; CLAPS];
    let kind = seed as usize % CLAPS;
    let make = || {
        let mut next = noise(seed % CLAPS as u32 + 31);
        // It comes from all along the lightning: many claps one after another, less and less.
        let claps: Vec<(f32, f32)> = (0..9)
            .map(|i| {
                let when = i as f32 * 0.42 + 0.35 * next().abs();
                (when, (0.35 + 0.65 * next().abs()) * (-0.38 * when).exp())
            })
            .collect();
        let (mut low, mut deep) = (0.0f32, 0.0f32);
        let all = (0..RATE as usize * 8).map(|i| {
            let t = i as f32 / RATE as f32;
            let loud: f32 = claps
                .iter()
                .filter(|(when, _)| t > *when)
                .map(|(when, how)| {
                    let since = t - when;
                    how * (since / 0.02).min(1.0) * (-2.6 * since).exp()
                })
                .sum();
            // It gets duller.
            let v = next();
            low += (v - low) * (0.012 + 0.16 * (-1.6 * t).exp());
            deep += (low - deep) * 0.05;
            let end = ((8.0 - t) / 1.5).min(1.0);
            let v = (low * 1.6 + deep * 3.0) * loud * end;
            v / (1.0 + v.abs())
        });
        let all: Vec<f32> = all.collect();
        let most = all.iter().fold(0.01, |m: f32, v| m.max(v.abs()));
        sound(&all.iter().map(|v| v / most * 0.9).collect::<Vec<_>>())
    };
    MADE[kind].get_or_init(make).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storm(seconds: f64) -> Weather {
        Weather {
            at: DVec3::ZERO,
            insects: true,
            chimneys: true,
            clouds: 0.5,
            wind: DVec3::X,
            snow: 0.0,
            rain: 1.0,
            thunder: 1.0,
            volume: 1.0,
            aurora: 0.0,
            seconds,
        }
    }

    #[test]
    fn it_flashes_seldom_and_thunder_comes_later() {
        let here = DVec3::new(100.0, 2.0, 0.0);
        let step = 1.0 / 60.0;
        let (mut flashes, mut was) = (0, false);
        for i in 0..60 * 300 {
            let bright = storm(f64::from(i) * step).flash(here).is_some();
            flashes += i32::from(bright && !was);
            was = bright;
        }
        assert!((40..=60).contains(&flashes), "{flashes} in five minutes");
        let strike = storm(60.0).strikes(here).next().unwrap();
        let far = strike.at.distance(here);
        assert!(strike.heard(strike.when + far / 344.0, here).is_none());
        assert!(strike.heard(strike.when + far / 342.0, here).is_some());
        let calm = Weather {
            thunder: 0.0,
            ..storm(60.0)
        };
        assert_eq!(calm.strikes(here).count(), 0);
    }

    #[test]
    fn its_sounds_can_be_heard() {
        assert_eq!(rain().seconds(), 6.0);
        assert_eq!(thunder(0).seconds(), 8.0);
        assert!(Arc::ptr_eq(&thunder(1), &thunder(4)));
    }
}
