//! Built-in sounds use the same paths in scripts, tracks and packets. Loading an app (including
//! on a server with no ears) doesn't require decoding the whole library.

use lohko_sound::Sound;
use std::sync::{Arc, OnceLock};

struct Clip {
    name: &'static str,
    bytes: &'static [u8],
    decoded: OnceLock<Arc<Sound>>,
}

macro_rules! clips {
    ($($name:literal),*) => {
        static CLIPS: [Clip; [$($name),*].len()] = [$(Clip {
            name: concat!("@", $name),
            bytes: include_bytes!(concat!("../../audio/", $name, ".ogg")),
            decoded: OnceLock::new(),
        }),*];
    }
}

clips!(
    "wind", "birds", "insects", "water", "fire", "splash", "scrape", "wood", "stone", "metal",
    "earth", "soft", "wood2", "stone2", "earth2", "metal2", "scrape2"
);

fn clip(name: &str) -> Option<&'static Clip> {
    CLIPS.iter().find(|c| c.name == name)
}

pub(super) fn known(name: &str) -> bool {
    clip(name).is_some()
}

pub(super) fn get(name: &str) -> Option<Arc<Sound>> {
    let c = clip(name)?;
    Some(
        c.decoded
            .get_or_init(|| Arc::new(Sound::read(c.bytes.into()).expect("checked built-in Ogg")))
            .clone(),
    )
}

#[test]
fn every_clip_decodes_and_has_headroom() {
    use glam::Vec3;
    use lohko_sound::{Mixer, Scene, Voice};
    for clip in &CLIPS {
        let sound = get(clip.name).unwrap();
        assert!((0.2..16.0).contains(&sound.seconds()), "{}", clip.name);
        let mut mixer = Mixer::new(sound.rate);
        let mut out = vec![0.0; sound.frames as usize * 2];
        mixer.set(Scene {
            shots: vec![Voice {
                sound,
                repeat: false,
                from: 0.0,
                volume: 0.5,
                pitch: 1.0,
                place: Vec3::ZERO,
                speed: Vec3::ZERO,
                near: 1.0,
                far: 2.0,
                cone: None,
                flat: true,
                group: None,
            }],
            ..Scene::default()
        });
        mixer.fill(&mut out);
        let peak = out.iter().map(|v| v.abs()).fold(0.0, f32::max);
        assert!((0.05..0.5).contains(&peak), "{} {peak}", clip.name);
    }
}
