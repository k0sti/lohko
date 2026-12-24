//! What the game sounds like. [`hear`] tells a [`Mixer`] what happens, and that makes the
//! samples for the speakers. What is to the right on the screen is heard from the right.

use glam::Vec3;

use crate::{
    course::{Course, Kind},
    music::{Music, Part, Tune},
    play::{Event, Game, MOST, Phase, What},
    sim::Marble,
    synth::{ALL, Band, Dice, RATE, Sound, sound},
    view::Eye,
};

/// Marbles that can be heard rolling: those of the players, and of steel.
const ROLLS: usize = MOST + 6;
/// More sounds than this at once are not heard anyway.
const VOICES: usize = 40;
/// If the game says nothing for so many seconds, as while its window is hidden, nothing rolls.
const PATIENCE: f32 = 0.25;
/// At this many metres from the camera things are as loud as they are.
const NEAR: f32 = 32.0;
/// Of the music among the sounds.
const MUSIC: f32 = 0.42;
/// So many seconds before the end the music is in haste.
const HASTE: f32 = 12.0;
/// How far lava is heard, in metres.
const LAVA: i32 = 14;
/// Players hop, join and so on in their own pitch.
const PITCH: [f32; MOST] = [1.0, 1.125, 1.25, 0.75, 0.84, 0.94];

/// How loud something is, and where: from -1 at the left to 1 at the right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub loud: f32,
    pub pan: f32,
}

impl Spot {
    const ALL_OVER: Self = Self {
        loud: 1.0,
        pan: 0.0,
    };

    fn times(self, by: f32) -> Self {
        Self {
            loud: self.loud * by,
            ..self
        }
    }

    /// Left and right, together always as powerful.
    fn sides(self) -> [f32; 2] {
        let angle = (self.pan.clamp(-1.0, 1.0) * 0.8 + 1.0) * std::f32::consts::FRAC_PI_4;
        [angle.cos() * self.loud, angle.sin() * self.loud]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Under {
    #[default]
    Track,
    Ice,
}

/// A marble that rolls, as it should be heard now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Roll {
    pub spot: Spot,
    /// Metres per second.
    pub speed: f32,
    pub under: Under,
    pub steel: bool,
}

/// All that goes on, other than single sounds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    pub rolls: [Roll; ROLLS],
    pub wind: f32,
    pub lava: Spot,
    pub tune: Option<Tune>,
}

struct Voice {
    sound: Sound,
    /// Samples from its start, less than 0 if it is still to come.
    at: f32,
    pitch: f32,
    sides: [f32; 2],
}

/// The sound of one rolling marble, which follows the [`Roll`] smoothly.
struct Roller {
    dice: Dice,
    /// One after the other, or it would hiss.
    bands: [Band; 2],
    sides: [f32; 2],
    speed: f32,
    /// Metres rolled, up to the length of two squares of the track.
    way: f32,
    tick: f32,
}

pub struct Mixer {
    samples: Vec<Vec<f32>>,
    voices: Vec<Voice>,
    rollers: [Roller; ROLLS],
    scene: Scene,
    /// Seconds since the scene was told.
    old: f32,
    wind: (Band, f32),
    dice: Dice,
    pub muted: bool,
    /// Is there music?
    pub plays: bool,
    music: Music,
    master: f32,
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mixer {
    pub fn new() -> Self {
        Self {
            samples: ALL.into_iter().map(sound).collect(),
            voices: Vec::new(),
            rollers: std::array::from_fn(|i| Roller {
                dice: Dice::new(i as u32 * 6151 + 3),
                bands: [Band::default(); 2],
                sides: [0.0; 2],
                speed: 0.0,
                way: 0.0,
                tick: 0.0,
            }),
            scene: Scene::default(),
            old: 0.0,
            wind: (Band::default(), 0.0),
            dice: Dice::new(99),
            muted: false,
            plays: true,
            music: Music::new(),
            master: 1.0,
        }
    }

    /// Play a sound once, after a while.
    pub fn play(&mut self, sound: Sound, spot: Spot, pitch: f32, after: f32) {
        if self.voices.len() == VOICES {
            // The one that is nearest to its end.
            let left = |v: &Voice| self.samples[v.sound as usize].len() as f32 - v.at;
            let done =
                |a: &usize, b: &usize| left(&self.voices[*a]).total_cmp(&left(&self.voices[*b]));
            if let Some(i) = (0..VOICES).min_by(done) {
                self.voices.swap_remove(i);
            }
        }
        self.voices.push(Voice {
            sound,
            at: -after * RATE as f32,
            pitch,
            sides: spot.sides(),
        });
    }

    pub fn set(&mut self, scene: Scene) {
        self.scene = scene;
        self.old = 0.0;
    }

    /// Make the next samples, left and right by turns.
    pub fn fill(&mut self, out: &mut [f32]) {
        let seconds = out.len() as f32 / 2.0 / RATE as f32;
        self.old += seconds;
        if self.old > PATIENCE {
            self.scene = Scene::default();
        }
        // About twelve bubbles in a second at the edge of the lava.
        if self.dice.roll() < 12.0 * seconds * self.scene.lava.loud.min(1.0) {
            let pan = self.scene.lava.pan + 0.4 * self.dice.noise();
            let loud = 0.14 * self.scene.lava.loud * (0.4 + 0.6 * self.dice.roll());
            let pitch = 0.6 + 0.9 * self.dice.roll();
            self.play(Sound::Bubble, Spot { loud, pan }, pitch, 0.0);
        }

        out.fill(0.0);
        for voice in &mut self.voices {
            let samples = &self.samples[voice.sound as usize];
            for out in out.as_chunks_mut::<2>().0 {
                if voice.at >= 0.0 {
                    let i = voice.at as usize;
                    let Some([a, b]) = samples.get(i..i + 2) else {
                        voice.at = f32::MAX;
                        break;
                    };
                    let v = a + (b - a) * voice.at.fract();
                    (out[0], out[1]) = (out[0] + v * voice.sides[0], out[1] + v * voice.sides[1]);
                }
                voice.at += voice.pitch;
            }
        }
        self.voices.retain(|v| v.at < f32::MAX);
        for (roller, roll) in self.rollers.iter_mut().zip(&self.scene.rolls) {
            roller.add(roll, out);
        }

        self.music.set(self.scene.tune.filter(|_| self.plays));
        self.music.add(out, MUSIC);

        let master = if self.muted { 0.0 } else { 1.0 };
        let (band, loud) = &mut self.wind;
        for out in out.as_chunks_mut::<2>().0 {
            *loud += (self.scene.wind - *loud) * 0.0003;
            let wind = band.pass(self.dice.noise(), 350.0 + 900.0 * *loud, 0.6) * *loud * 0.12;
            self.master += (master - self.master) * 0.002;
            // However much there is at once, it stays within -1 to 1.
            out.iter_mut()
                .for_each(|v| *v = ((*v + wind) * self.master).tanh());
        }
    }
}

impl Roller {
    fn add(&mut self, roll: &Roll, out: &mut [f32]) {
        let wish = roll.spot.sides();
        if wish == [0.0; 2] && self.sides.iter().all(|v| *v < 1e-4) {
            self.sides = wish;
            return;
        }
        // Its middle frequency, how wide it is, and how loud.
        let (low, more, width, loud) = match (roll.under, roll.steel) {
            (Under::Track, false) => (90.0, 27.0, 0.9, 0.75),
            (Under::Track, true) => (60.0, 17.0, 0.6, 1.3),
            (Under::Ice, _) => (1300.0, 110.0, 0.3, 0.28),
        };
        for out in out.as_chunks_mut::<2>().0 {
            self.speed += (roll.speed - self.speed) * 0.001;
            for (now, wish) in self.sides.iter_mut().zip(wish) {
                *now += (wish - *now) * 0.002;
            }
            // The squares of the track are felt, faster and faster.
            self.way += self.speed / RATE as f32;
            if self.way > 2.0 {
                self.way -= 2.0;
                self.tick = if roll.under == Under::Track { 1.0 } else { 0.0 };
            }
            self.tick *= 0.996;
            let turns = (self.way * std::f32::consts::PI).sin();
            let noise = self.dice.noise() * (1.0 + 2.5 * self.tick);
            let middle = low + more * self.speed;
            let [a, b] = &mut self.bands;
            let rumble = b.pass(a.pass(noise, middle, width), middle, width);
            let v = rumble * loud * (1.0 + 0.3 * turns) * (self.speed / 12.0).min(1.4);
            (out[0], out[1]) = (out[0] + v * self.sides[0], out[1] + v * self.sides[1]);
        }
    }
}

/// Where the lava is that is nearest to a place, and how far.
fn lava(course: &Course, place: Vec3) -> Option<(Vec3, f32)> {
    let around = (-LAVA..=LAVA).flat_map(|dx| (-LAVA..=LAVA).map(move |dz| (dx, dz)));
    around
        .map(|(dx, dz)| place + Vec3::new(dx as f32, 0.0, dz as f32))
        .filter(|p| course.tile(p.x, p.z).is_some_and(|t| t.kind == Kind::Lava))
        .map(|p| (p, p.distance(place)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Which sound, how loud, in which pitch, and after how many seconds.
fn voice(event: &Event) -> [Option<(Sound, f32, f32, f32)>; 2] {
    let pitch = event.player.map_or(0.6, |i| PITCH[i]);
    let one = |sound, loud, pitch| [Some((sound, loud, pitch, 0.0)), None];
    // Loudness by a change of speed.
    let hard = |by: f32| ((by - 0.5) / 9.5).clamp(0.0, 1.0).powf(1.2);
    // Bumps of the track are felt all the time, and should not drown the rest.
    let land = |by: f32| ((by - 1.0) / 9.0).clamp(0.0, 1.0).powf(1.6);
    match event.what {
        What::Joins => one(Sound::Join, 0.35, pitch),
        What::Leaves => one(Sound::Leave, 0.35, pitch),
        What::Hops => one(Sound::Hop, 0.3, pitch),
        What::Dashes => one(Sound::Dash, 0.6, pitch),
        What::Lands(by) => one(Sound::Thud, 0.9 * land(by), 1.2 - 0.3 * land(by)),
        What::Bumps(by) => one(Sound::Knock, 0.8 * hard(by), 1.1 - 0.2 * hard(by)),
        What::Clacks(by, false) => one(Sound::Clack, 0.15 + 0.6 * hard(by), 0.95 + 0.1 * pitch),
        What::Clacks(by, true) => one(Sound::Clang, 0.2 + 0.7 * hard(by), 1.0),
        What::Knocks => one(Sound::Knock, 0.3, 0.9 + 0.3 * pitch),
        What::Falls => one(Sound::Fall, 0.35, pitch),
        What::Breaks if event.player.is_none() => one(Sound::Clang, 0.4, 0.7),
        What::Breaks => one(Sound::Shatter, 0.6, 1.0),
        What::Melts => one(Sound::Sizzle, 0.7, 1.0),
        What::StaysBehind => one(Sound::Zip, 0.35, pitch),
        What::Returns => one(Sound::Return, 0.35, pitch),
        What::Counts(_) => one(Sound::Count, 0.5, 1.0),
        What::Opens => [
            Some((Sound::Go, 0.45, 1.0, 0.0)),
            Some((Sound::Gate, 0.6, 1.0, 0.0)),
        ],
        What::Arrives(1) => one(Sound::Win, 0.5, 1.0),
        What::Arrives(place) => one(Sound::Home, 0.45, 1.0 - 0.06 * (place - 2) as f32),
        What::Ticks => one(Sound::Tick, 0.5, 1.0),
        // After the tune of whoever came last.
        What::Ends => [Some((Sound::End, 0.5, 1.0, 1.4)), None],
    }
}

/// Is it for all, wherever the marbles are?
fn all_over(what: What) -> bool {
    matches!(
        what,
        What::Joins
            | What::Leaves
            | What::Counts(_)
            | What::Opens
            | What::Arrives(_)
            | What::Ticks
            | What::Ends
    )
}

/// Tell the mixer what the game sounds like now, and take what happened in it.
///
/// With several views, each sound is heard from the nearest.
pub fn hear(game: &mut Game, eyes: &[Eye], aspect: f32, mixer: &mut Mixer) {
    let spot = |place: Vec3| {
        let far = |eye: &&Eye| place.distance(eye.place());
        let eye = eyes.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        let eye = eye.expect("there is always a view");
        let matrix = eye.view_projection(aspect);
        let from = place - eye.place();
        Spot {
            loud: (NEAR / from.length()).clamp(0.35, 1.2),
            pan: matrix.project_point3(from).x.clamp(-1.0, 1.0),
        }
    };
    for event in std::mem::take(&mut game.events) {
        let at = match all_over(event.what) {
            true => Spot::ALL_OVER,
            false => spot(event.place),
        };
        for (sound, loud, pitch, after) in voice(&event).into_iter().flatten() {
            mixer.play(sound, at.times(loud), pitch, after);
        }
    }

    let roll = |marble: &Marble, steel: bool| {
        let tile = game.course.tile(marble.place.x, marble.place.z);
        let ice = tile.is_some_and(|t| t.kind == Kind::Ice);
        Roll {
            spot: spot(marble.place).times(marble.stands as u8 as f32),
            speed: marble.speed.length(),
            under: if ice { Under::Ice } else { Under::Track },
            steel,
        }
    };
    let mut scene = Scene::default();
    for (i, to) in scene.rolls[..MOST].iter_mut().enumerate() {
        if let Some(marble) = game.marble(i) {
            *to = roll(marble, false);
        }
    }
    for (to, marble) in scene.rolls[MOST..].iter_mut().zip(game.steel()) {
        *to = roll(marble, true);
    }
    let fast = (0..MOST).filter_map(|i| game.marble(i));
    // More of it in the air.
    let wind = fast.map(|m| m.speed.length() - if m.stands { 9.0 } else { 3.0 });
    scene.wind = (wind.fold(0.0, f32::max) / 14.0).min(1.0);
    if let Some((place, far)) = lava(&game.course, game.middle()) {
        scene.lava = spot(place).times(1.0 - far / (LAVA as f32 * 1.5));
    }
    let (mood, seed) = game.tune;
    let part = match game.phase {
        Phase::Racing(Some(left)) if left < HASTE => Part::Haste,
        Phase::Racing(_) | Phase::Roaming => Part::Full,
        _ => Part::Quiet,
    };
    scene.tune = Some(Tune { mood, seed, part });
    mixer.set(scene);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{play::Control, sim::STEP};

    fn power(samples: &[f32]) -> f32 {
        (samples.iter().map(|v| v * v).sum::<f32>() / samples.len().max(1) as f32).sqrt()
    }

    fn side(samples: &[f32], side: usize) -> f32 {
        let one: Vec<f32> = samples.iter().skip(side).step_by(2).copied().collect();
        power(&one)
    }

    fn at(pan: f32) -> Spot {
        Spot { loud: 0.5, pan }
    }

    #[test]
    fn right_is_right_and_it_ends() {
        let mut mixer = Mixer::new();
        let mut out = vec![0.0; 9600];
        mixer.fill(&mut out);
        assert_eq!(power(&out), 0.0);
        mixer.play(Sound::Clack, at(1.0), 1.0, 0.0);
        mixer.fill(&mut out);
        assert!(side(&out, 1) > 3.0 * side(&out, 0));
        (0..10).for_each(|_| mixer.fill(&mut out));
        assert_eq!(power(&out), 0.0);
        assert!(mixer.voices.is_empty());
    }

    #[test]
    fn rolling_is_louder_when_faster_and_stops_with_the_game() {
        let mut mixer = Mixer::new();
        let mut out = vec![0.0; 960];
        let mut roll = |speed: f32, told: bool| {
            let mut scene = Scene::default();
            scene.rolls[0] = Roll {
                spot: at(0.0),
                speed,
                ..Roll::default()
            };
            let mut last = 0.0;
            for _ in 0..100 {
                if told {
                    mixer.set(scene);
                }
                mixer.fill(&mut out);
                last = power(&out);
            }
            last
        };
        let (still, slow, fast) = (roll(0.0, true), roll(3.0, true), roll(12.0, true));
        assert!(still < 1e-3 && slow > 2.0 * still && fast > 2.0 * slow);
        assert!(roll(12.0, false) < 1e-4);
    }

    #[test]
    fn muted_is_silent() {
        let mut mixer = Mixer::new();
        mixer.muted = true;
        let mut out = vec![0.0; 9600];
        mixer.fill(&mut out);
        mixer.play(Sound::Win, at(0.0), 1.0, 0.0);
        mixer.fill(&mut out);
        assert!(power(&out) < 1e-4);
    }

    #[test]
    fn a_race_is_never_too_loud_nor_silent() {
        let mut game = Game::new();
        (0..MOST).for_each(|_| _ = game.join(true));
        game.start();
        let mut eye = Eye::new(&game, 1.6);
        let mut mixer = Mixer::new();
        let mut out = vec![0.0; 2 * (RATE as f32 * STEP) as usize];
        let mut seconds = Vec::new();
        for step in 0..80 * 60 {
            game.step(&[Control::default(); MOST]);
            eye.follow(&game, 1.6, STEP);
            hear(&mut game, std::slice::from_ref(&eye), 1.6, &mut mixer);
            mixer.fill(&mut out);
            assert!(
                out.iter().all(|v| v.is_finite() && v.abs() < 0.97),
                "{step}"
            );
            if step % 60 == 0 {
                seconds.push(0.0f32);
            }
            *seconds.last_mut().unwrap() += power(&out) / 60.0;
        }
        println!("{seconds:.3?}");
        assert!(seconds[..70].iter().all(|p| (0.005..0.4).contains(p)));
    }
}
