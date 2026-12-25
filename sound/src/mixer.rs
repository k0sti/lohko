//! Mixes all that sounds for two ears. A sound to the right is louder and earlier in the right ear,
//! and duller in the left one. One behind is duller in both, which is how it is told from one ahead.

use std::{collections::BTreeMap, sync::Arc};

use glam::Vec3;

use crate::{Sound, file::Playing};

/// Metres a second.
const SPEED: f32 = 343.0;
/// From one ear to the other.
const HEAD: f32 = 0.22;
/// Sounds at once. Those that would be heard least give way.
const MOST: usize = 64;
/// Kept of a sound for the ear that hears it later. More than a head is wide at 192 kHz.
const LATE: usize = 256;
/// What the filters leave alone, in hertz.
const OPEN: f32 = 20_000.0;
/// Seconds until a change is there, so that nothing clicks.
const SOFT: f32 = 0.02;

/// Something that sounds.
#[derive(Clone, Debug)]
pub struct Voice {
    pub sound: Arc<Sound>,
    pub repeat: bool,
    /// Where it was when it began to be heard, in seconds of the file.
    pub from: f64,
    pub volume: f32,
    pub pitch: f32,
    pub place: Vec3,
    pub speed: Vec3,
    /// Its loudest up to the first, and silent from the second on, in metres.
    pub near: f32,
    pub far: f32,
    /// Where it sounds to, and how wide, in degrees. All around if there is none.
    pub cone: Option<(Vec3, f32)>,
    /// Without a place, as music.
    pub flat: bool,
    /// In `Scene::groups`.
    pub group: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct Ear {
    pub place: Vec3,
    pub right: Vec3,
    pub ahead: Vec3,
    pub speed: Vec3,
}

/// Sounds that go through the same filters.
#[derive(Clone, Debug)]
pub struct Group {
    pub volume: f32,
    /// Hertz. What is above the first and below the second is taken away.
    pub lowpass: f32,
    pub highpass: f32,
    /// 0 to 1.
    pub echo: f32,
    /// The one that it goes on through: always one that is before it in the list.
    pub within: Option<usize>,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            volume: 1.0,
            lowpass: OPEN,
            highpass: 0.0,
            echo: 0.0,
            within: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// What goes on, by numbers that stay the same.
    pub voices: Vec<(u64, Voice)>,
    /// What has begun since the last scene and ends by itself.
    pub shots: Vec<Voice>,
    pub ears: Vec<Ear>,
    pub groups: Vec<Group>,
}

/// How a sound comes to the ears.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Way {
    /// For the left ear and the right one.
    loud: [f32; 2],
    /// Seconds.
    late: [f32; 2],
    /// Hertz.
    dull: [f32; 2],
    pitch: f32,
}

fn way(voice: &Voice, ears: &[Ear]) -> Way {
    let flat = Way {
        loud: [voice.volume; 2],
        late: [0.0; 2],
        dull: [OPEN; 2],
        pitch: voice.pitch,
    };
    let away = |e: &Ear| voice.place.distance_squared(e.place);
    let nearest = ears.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
    let (false, Some(ear)) = (voice.flat, nearest) else {
        // Without an ear, only what has no place is heard.
        let loud = [if voice.flat { voice.volume } else { 0.0 }; 2];
        return Way { loud, ..flat };
    };
    let line = voice.place - ear.place;
    let far = line.length();
    let to = line.try_normalize().unwrap_or(Vec3::ZERO);
    let near = voice.near.max(0.01);
    let left = 1.0 - ((far - near) / (voice.far - near).max(0.01)).clamp(0.0, 1.0);
    let mut volume = voice.volume * (near / far.max(near)) * left.sqrt();
    if let Some((ahead, wide)) = voice.cone {
        let half = (wide.clamp(0.0, 360.0) / 2.0).to_radians();
        let off = ahead.dot(-to).clamp(-1.0, 1.0).acos();
        // It fades over a quarter of a turn, and something is heard behind it.
        volume *= 1.0 - 0.85 * ((off - half) / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
    }
    // Inside the nearest metre it is no longer on one side.
    let sure = (far / 0.3).min(1.0);
    let side = to.dot(ear.right) * sure;
    let behind = (-to.dot(ear.ahead) * sure).max(0.0);
    let ears = [-side, side];
    let shade = ears.map(|s| (-s).max(0.0));
    let round = 1.0 - 0.2 * behind;
    // Towards each other makes it higher.
    let limit = SPEED * 0.9;
    let [own, other] = [ear.speed.dot(to), voice.speed.dot(-to)].map(|v| v.clamp(-limit, limit));
    Way {
        loud: ears.map(|s| volume * round * (0.5 * (1.0 + 0.8 * s)).sqrt()),
        late: shade.map(|s| s * HEAD / SPEED),
        dull: shade.map(|s| OPEN * (1.0 - 0.85 * s) * (1.0 - 0.8 * behind)),
        pitch: voice.pitch * ((SPEED + own) / (SPEED - other)).clamp(0.25, 4.0),
    }
}

struct Line {
    playing: Playing,
    group: Option<usize>,
    wanted: Way,
    now: Way,
    kept: [f32; LATE],
    at: usize,
    filter: [f32; 2],
    flat: bool,
    /// It fades out and is gone.
    ends: bool,
}

impl Line {
    fn new(voice: &Voice, wanted: Way) -> Self {
        // One that was going on already comes softly, and a new one at once, or a shot has no crack.
        let mut now = wanted;
        if voice.from > 0.0 {
            now.loud = [0.0; 2];
        }
        Self {
            playing: Playing::new(voice.sound.clone(), voice.repeat, voice.from),
            group: voice.group,
            wanted,
            now,
            kept: [0.0; LATE],
            at: 0,
            filter: [0.0; 2],
            flat: voice.flat,
            ends: false,
        }
    }

    fn mix(&mut self, rate: f32, out: &mut [f32]) {
        let count = (out.len() / 2) as f32;
        let part = 1.0 / count.max(SOFT * rate);
        let (from, to) = (self.now, self.wanted);
        let to_loud = if self.ends { [0.0; 2] } else { to.loud };
        let step = |a: f32, b: f32| (b - a) * part;
        let loud = [0, 1].map(|i| step(from.loud[i], to_loud[i]));
        let late = [0, 1].map(|i| step(from.late[i], to.late[i]));
        let pitch = step(from.pitch, to.pitch);
        let dull = to.dull.map(|hertz| {
            let open = hertz >= OPEN * 0.999 || hertz > rate * 0.45;
            if open {
                1.0
            } else {
                1.0 - (-std::f32::consts::TAU * hertz / rate).exp()
            }
        });
        let speed = f64::from(self.playing.sound.rate) / f64::from(rate);
        for frame in out.as_chunks_mut::<2>().0 {
            let both = self.playing.next(speed * f64::from(self.now.pitch));
            let kept = (both[0] + both[1]) / 2.0;
            self.at = (self.at + 1) % LATE;
            self.kept[self.at] = kept;
            for i in 0..2 {
                self.now.loud[i] += loud[i];
                self.now.late[i] += late[i];
                let sound = if self.flat {
                    both[i]
                } else {
                    let back = (self.now.late[i] * rate).clamp(0.0, LATE as f32 - 2.0);
                    let (whole, part) = (back as usize, back.fract());
                    let old = |n: usize| self.kept[(self.at + LATE - n) % LATE];
                    let heard = old(whole) + (old(whole + 1) - old(whole)) * part;
                    self.filter[i] += (heard - self.filter[i]) * dull[i];
                    self.filter[i]
                };
                frame[i] += sound * self.now.loud[i];
            }
            self.now.pitch += pitch;
        }
        // Adding up many small steps goes a little wrong.
        if part * count >= 0.999 {
            self.now = Way {
                loud: to_loud,
                ..to
            };
        }
    }

    fn silent(&self) -> bool {
        self.now.loud.iter().all(|v| v.abs() < 1e-4)
    }
}

/// A filter of the second order, for both sides.
#[derive(Clone, Copy, Default)]
struct Filter {
    numbers: [f32; 5],
    kept: [[f32; 2]; 2],
}

impl Filter {
    fn tune(&mut self, hertz: f32, high: bool, rate: f32) {
        let (sin, cos) = (std::f32::consts::TAU * hertz / rate).sin_cos();
        let alpha = sin * std::f32::consts::FRAC_1_SQRT_2;
        let sum = 1.0 + alpha;
        let (outer, middle) = if high {
            ((1.0 + cos) / 2.0, -(1.0 + cos))
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos)
        };
        self.numbers = [outer, middle, outer, -2.0 * cos, 1.0 - alpha].map(|v| v / sum);
    }

    fn run(&mut self, out: &mut [f32]) {
        let [b0, b1, b2, a1, a2] = self.numbers;
        for frame in out.as_chunks_mut::<2>().0 {
            for (v, kept) in frame.iter_mut().zip(&mut self.kept) {
                let y = b0 * *v + kept[0];
                kept[0] = b1 * *v - a1 * y + kept[1];
                kept[1] = b2 * *v - a2 * y;
                *v = y;
            }
        }
    }
}

struct Bus {
    volume: f32,
    low: Filter,
    high: Filter,
    /// What comes back as an echo, and where one is in it.
    room: [Vec<f32>; 2],
    at: usize,
    out: Vec<f32>,
}

impl Bus {
    fn new(group: &Group) -> Self {
        Self {
            volume: group.volume,
            low: Filter::default(),
            high: Filter::default(),
            room: Default::default(),
            at: 0,
            out: Vec::new(),
        }
    }

    fn run(&mut self, group: &Group, rate: f32) {
        if group.lowpass < OPEN.min(rate * 0.45) {
            self.low.tune(group.lowpass.max(10.0), false, rate);
            self.low.run(&mut self.out);
        } else {
            self.low.kept = Default::default();
        }
        if group.highpass > 10.0 {
            self.high.tune(group.highpass.min(rate * 0.45), true, rate);
            self.high.run(&mut self.out);
        } else {
            self.high.kept = Default::default();
        }
        if group.echo > 0.0 || !self.room[0].is_empty() {
            if self.room[0].is_empty() {
                self.room = [0.131, 0.173].map(|s| vec![0.0; (s * rate) as usize]);
            }
            let echo = group.echo.clamp(0.0, 1.0);
            for frame in self.out.as_chunks_mut::<2>().0 {
                let [a, b] = [0, 1].map(|i| self.room[i][self.at % self.room[i].len()]);
                for (i, (own, other)) in [(a, b), (b, a)].into_iter().enumerate() {
                    let long = self.room[i].len();
                    // Each time round it is a little weaker, and it goes to the other side.
                    self.room[i][self.at % long] =
                        frame[i] * echo + (own * 0.3 + other * 0.35) * echo;
                    frame[i] += own * 0.7;
                }
                self.at += 1;
            }
            if echo == 0.0 && self.room.iter().flatten().all(|v| v.abs() < 1e-4) {
                self.room = Default::default();
            }
        }
        let count = (self.out.len() / 2).max(1) as f32;
        let step = (group.volume - self.volume) / count.max(SOFT * rate);
        for frame in self.out.as_chunks_mut::<2>().0 {
            self.volume += step;
            frame.iter_mut().for_each(|v| *v *= self.volume);
        }
    }
}

pub struct Mixer {
    rate: f32,
    lines: BTreeMap<u64, Line>,
    shots: Vec<Line>,
    groups: Vec<Group>,
    buses: Vec<Bus>,
    pub muted: bool,
}

impl Mixer {
    /// `rate` is samples a second for each ear.
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f32,
            lines: BTreeMap::new(),
            shots: Vec::new(),
            groups: Vec::new(),
            buses: Vec::new(),
            muted: false,
        }
    }

    /// What sounds from now on. A voice that is no longer in it ends.
    pub fn set(&mut self, scene: Scene) {
        if self.buses.len() != scene.groups.len() {
            self.buses = scene.groups.iter().map(Bus::new).collect();
        }
        self.groups = scene.groups;
        let mut all: Vec<(u64, Voice, Way)> = Vec::new();
        for (key, voice) in scene.voices {
            let way = way(&voice, &scene.ears);
            all.push((key, voice, way));
        }
        let heard = |w: &Way| w.loud[0] + w.loud[1];
        all.sort_by(|a, b| heard(&b.2).total_cmp(&heard(&a.2)));
        all.truncate(MOST);
        let same = |line: &Line, voice: &Voice| Arc::ptr_eq(&line.playing.sound, &voice.sound);
        for (key, line) in &mut self.lines {
            let there = all.iter().find(|(k, ..)| k == key);
            line.ends = !there.is_some_and(|(_, voice, _)| same(line, voice));
        }
        for (key, voice, way) in all {
            match self.lines.get_mut(&key) {
                Some(line) if !line.ends => {
                    line.wanted = way;
                    line.group = voice.group;
                    line.flat = voice.flat;
                    line.playing.repeat = voice.repeat;
                }
                _ => {
                    // The old one may still fade.
                    self.shots.extend(self.lines.remove(&key));
                    self.lines.insert(key, Line::new(&voice, way));
                }
            }
        }
        for voice in scene.shots {
            let way = way(&voice, &scene.ears);
            if heard(&way) > 1e-3 {
                self.shots.push(Line::new(&voice, way));
            }
        }
        if self.shots.len() > MOST {
            let loud = |l: &Line| l.now.loud[0] + l.now.loud[1];
            self.shots.sort_by(|a, b| loud(b).total_cmp(&loud(a)));
            self.shots.truncate(MOST);
        }
    }

    /// Is anything to be heard, now or by itself soon?
    pub fn sounds(&self) -> bool {
        let echoes = self.buses.iter().any(|b| !b.room[0].is_empty());
        echoes || !self.lines.is_empty() || !self.shots.is_empty()
    }

    /// The next samples: left and right take turns.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        for bus in &mut self.buses {
            bus.out.clear();
            bus.out.resize(out.len(), 0.0);
        }
        for line in self.lines.values_mut().chain(&mut self.shots) {
            let bus = line.group.and_then(|g| self.buses.get_mut(g));
            line.mix(self.rate, bus.map_or(&mut *out, |b| &mut b.out));
        }
        let gone = |l: &Line| l.playing.over || (l.ends && l.silent());
        self.lines.retain(|_, l| !(l.ends && gone(l)));
        self.shots.retain(|l| !gone(l));
        // Those inside others come after them in the list, and so are done first.
        for i in (0..self.buses.len()).rev() {
            let (before, own) = self.buses.split_at_mut(i);
            own[0].run(&self.groups[i], self.rate);
            let to = self.groups[i].within.and_then(|w| before.get_mut(w));
            let to = to.map_or(&mut *out, |b| &mut b.out);
            to.iter_mut().zip(&own[0].out).for_each(|(a, b)| *a += b);
        }
        for v in out {
            // Loud sums are pressed together instead of being cut off.
            let loud = v.abs();
            if self.muted || !v.is_finite() {
                *v = 0.0;
            } else if loud > 0.7 {
                *v = v.signum() * (0.7 + 0.3 * ((loud - 0.7) / 0.3).tanh());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn tone(hertz: f32, seconds: f32) -> Arc<Sound> {
        let count = (seconds * RATE as f32) as usize;
        let wave = |i: usize| (i as f32 * hertz * std::f32::consts::TAU / RATE as f32).sin();
        let all = (0..count).map(|i| (wave(i) * 16_000.0) as i16).collect();
        Arc::new(Sound::whole(RATE, 1, all).unwrap())
    }

    fn at(place: [f32; 3], hertz: f32) -> Voice {
        Voice {
            sound: tone(hertz, 1.0),
            repeat: true,
            from: 0.0,
            volume: 1.0,
            pitch: 1.0,
            place: place.into(),
            speed: Vec3::ZERO,
            near: 1.0,
            far: 100.0,
            cone: None,
            flat: false,
            group: None,
        }
    }

    const EAR: Ear = Ear {
        place: Vec3::ZERO,
        right: Vec3::X,
        ahead: Vec3::NEG_Z,
        speed: Vec3::ZERO,
    };

    fn scene(voice: Voice) -> Scene {
        Scene {
            voices: vec![(1, voice)],
            ears: vec![EAR],
            ..Scene::default()
        }
    }

    fn play(scene: Scene, seconds: f32) -> Vec<f32> {
        let mut mixer = Mixer::new(RATE);
        mixer.set(scene);
        let mut out = vec![0.0; (seconds * RATE as f32) as usize * 2];
        out.chunks_mut(960).for_each(|part| mixer.fill(part));
        out
    }

    /// How loud each side is.
    fn power(out: &[f32]) -> [f32; 2] {
        [0, 1].map(|i| {
            let own = out.iter().skip(i).step_by(2);
            (own.map(|v| v * v).sum::<f32>() * 2.0 / out.len() as f32).sqrt()
        })
    }

    /// Hertz, by how often it goes up through zero.
    fn height(out: &[f32]) -> f32 {
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        let ups = left
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        ups as f32 * RATE as f32 / left.len() as f32
    }

    #[test]
    fn a_sound_comes_from_its_side() {
        let [left, right] = power(&play(scene(at([2.0, 0.0, 0.0], 1000.0)), 0.5));
        assert!(right > 2.0 * left && left > 0.01, "{left} {right}");
        let [left, right] = power(&play(scene(at([-2.0, 0.0, 0.0], 1000.0)), 0.5));
        assert!(left > 2.0 * right, "{left} {right}");
        let [left, right] = power(&play(scene(at([0.0, 0.0, -2.0], 1000.0)), 0.5));
        assert!((left - right).abs() < 0.01 * left);
    }

    #[test]
    fn it_comes_later_to_the_other_ear() {
        let out = play(scene(at([2.0, 0.0, 0.0], 200.0)), 0.5);
        let begins = |side: usize| {
            out.iter()
                .skip(side)
                .step_by(2)
                .position(|v| v.abs() > 1e-4)
                .unwrap()
        };
        let late = begins(0) - begins(1);
        assert!((25..45).contains(&late), "{late} samples");
    }

    #[test]
    fn behind_is_duller_than_ahead() {
        let bright = |z| power(&play(scene(at([0.0, 0.0, z], 8000.0)), 0.5))[0];
        let deep = |z| power(&play(scene(at([0.0, 0.0, z], 200.0)), 0.5))[0];
        assert!(bright(2.0) < 0.55 * bright(-2.0));
        assert!(deep(2.0) > 0.7 * deep(-2.0));
    }

    #[test]
    fn it_gets_quieter_and_ends_with_the_distance() {
        let loud = |z: f32| power(&play(scene(at([0.0, 0.0, -z], 500.0)), 0.5))[0];
        assert!((loud(0.9) - loud(0.5)).abs() < 0.01);
        assert!(loud(4.0) < 0.3 * loud(1.0) && loud(4.0) > 0.2 * loud(1.0));
        assert_eq!(loud(101.0), 0.0);
        // Nothing with a place is heard without ears.
        let mut deaf = scene(at([0.0; 3], 500.0));
        deaf.ears.clear();
        assert_eq!(power(&play(deaf, 0.1)), [0.0; 2]);
    }

    #[test]
    fn the_nearest_ear_hears_it() {
        let mut scene = scene(at([50.0, 0.0, -1.0], 500.0));
        let alone = power(&play(scene.clone(), 0.2))[0];
        scene.ears.push(Ear {
            place: Vec3::X * 50.0,
            ..EAR
        });
        assert!(power(&play(scene, 0.2))[0] > 20.0 * alone);
    }

    #[test]
    fn a_cone_sounds_ahead() {
        let to = |z: f32| {
            let mut voice = at([0.0, 0.0, -2.0], 500.0);
            voice.cone = Some((Vec3::Z * z, 60.0));
            power(&play(scene(voice), 0.2))[0]
        };
        assert!(to(1.0) > 5.0 * to(-1.0));
    }

    #[test]
    fn what_comes_nearer_sounds_higher() {
        let mut voice = at([0.0, 0.0, -20.0], 500.0);
        voice.speed = Vec3::Z * 34.3;
        let high = height(&play(scene(voice.clone()), 1.0));
        assert!((high - 555.0).abs() < 8.0, "{high}");
        voice.speed = Vec3::ZERO;
        voice.pitch = 0.5;
        let low = height(&play(scene(voice), 1.0));
        assert!((low - 250.0).abs() < 4.0, "{low}");
    }

    #[test]
    fn shots_end_and_voices_go_softly() {
        let mut mixer = Mixer::new(RATE);
        let mut shot = scene(at([0.0; 3], 500.0));
        let (_, mut voice) = shot.voices.remove(0);
        (voice.repeat, voice.sound) = (false, tone(500.0, 0.15));
        shot.shots.push(voice);
        mixer.set(shot);
        let mut out = vec![0.0; RATE as usize / 5];
        mixer.fill(&mut out);
        assert!(power(&out)[0] > 0.1);
        assert!(mixer.sounds());
        mixer.fill(&mut out);
        assert!(!mixer.sounds());

        mixer.set(scene(at([0.0; 3], 100.0)));
        mixer.fill(&mut out);
        mixer.set(Scene {
            ears: vec![EAR],
            ..Scene::default()
        });
        let last = out[out.len() - 2];
        mixer.fill(&mut out);
        let jump = out.iter().step_by(2).scan(last, |old, v| {
            let jump = (v - *old).abs();
            *old = *v;
            Some(jump)
        });
        assert!(jump.fold(0.0, f32::max) < 0.02);
        assert!(!mixer.sounds());
    }

    #[test]
    fn groups_filter_what_is_in_them() {
        let with = |hertz: f32, group: Group| {
            let mut scene = scene(at([0.0; 3], hertz));
            scene.voices[0].1.group = Some(1);
            scene.groups = vec![
                Group::default(),
                Group {
                    within: Some(0),
                    ..group
                },
            ];
            power(&play(scene, 0.5))[0]
        };
        let plain = with(500.0, Group::default());
        let low = || Group {
            lowpass: 900.0,
            ..Group::default()
        };
        assert!(with(5000.0, low()) < 0.06 * plain && with(200.0, low()) > 0.9 * plain);
        let high = || Group {
            highpass: 900.0,
            ..Group::default()
        };
        assert!(with(5000.0, high()) > 0.9 * plain && with(100.0, high()) < 0.06 * plain);
        assert!(
            (with(
                500.0,
                Group {
                    volume: 0.5,
                    ..Group::default()
                }
            ) - plain / 2.0)
                .abs()
                < 0.02
        );
    }

    #[test]
    fn an_echo_goes_on_and_dies() {
        let mut mixer = Mixer::new(RATE);
        let mut shot = scene(at([0.0; 3], 500.0));
        let (_, mut voice) = shot.voices.remove(0);
        (voice.repeat, voice.sound, voice.group) = (false, tone(500.0, 0.05), Some(0));
        shot.shots.push(voice);
        shot.groups = vec![Group {
            echo: 0.8,
            ..Group::default()
        }];
        mixer.set(shot);
        let mut out = vec![0.0; RATE as usize / 5];
        let loud = [0; 30].map(|_| {
            mixer.fill(&mut out);
            power(&out)[0]
        });
        assert!(loud[1] > 0.01 && loud[29] < 0.001, "{loud:?}");
    }

    #[test]
    fn many_loud_ones_are_not_cut_off() {
        let voices = (0..100)
            .map(|i| (i, at([0.0; 3], 300.0 + i as f32 * 7.0)))
            .collect();
        let out = play(
            Scene {
                voices,
                ears: vec![EAR],
                ..Scene::default()
            },
            0.3,
        );
        assert!(out.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    #[ignore = "a measurement"]
    fn how_long_it_takes() {
        let voices = (0..64)
            .map(|i| (i, at([i as f32, 0.0, 0.0], 300.0)))
            .collect();
        let from = std::time::Instant::now();
        play(
            Scene {
                voices,
                ears: vec![EAR],
                ..Scene::default()
            },
            10.0,
        );
        println!(
            "64 voices: {:.2} ms for each 10 ms",
            from.elapsed().as_secs_f64()
        );
    }
}
