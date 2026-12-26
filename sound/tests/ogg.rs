//! Ogg files, as ffmpeg writes them. `long.ogg` gets louder all the time, so that one hears where
//! in it one is.

use glam::Vec3;
use lohko_sound::{Mixer, Scene, Sound, Voice};

fn read(name: &str) -> Sound {
    let path = format!("{}/tests/files/{name}.ogg", env!("CARGO_MANIFEST_DIR"));
    Sound::read(std::fs::read(path).unwrap().into()).unwrap()
}

fn play(sound: Sound, from: f64, repeat: bool, seconds: f32) -> Vec<f32> {
    let voice = Voice {
        sound: sound.into(),
        repeat,
        from,
        volume: 1.0,
        pitch: 1.0,
        place: Vec3::ZERO,
        speed: Vec3::ZERO,
        near: 1.0,
        far: 2.0,
        cone: None,
        flat: true,
        group: None,
    };
    let mut mixer = Mixer::new(44_100);
    mixer.set(Scene {
        voices: vec![(1, voice)],
        ..Scene::default()
    });
    let mut out = vec![0.0; (seconds * 44_100.0) as usize * 2];
    out.chunks_mut(1000).for_each(|part| mixer.fill(part));
    out
}

fn peak(out: &[f32]) -> f32 {
    out.iter().fold(0.0, |a, v| v.abs().max(a))
}

#[test]
fn files_have_their_length() {
    assert!((read("short").seconds() - 0.5).abs() < 0.01);
    assert!((read("long").seconds() - 12.0).abs() < 0.01);
    assert!(peak(&play(read("short"), 0.0, false, 0.4)) > 0.05);
}

#[test]
fn a_long_one_is_read_while_it_plays() {
    let all = play(read("long"), 0.0, true, 14.0);
    let at = |seconds: usize| peak(&all[seconds * 88_200..][..8820]);
    for (early, late) in [(1, 4), (4, 7), (7, 11), (12, 1)] {
        assert!(at(early) < at(late), "{early} {late}");
    }
    // It can begin anywhere.
    let half = play(read("long"), 6.0, true, 0.5);
    assert!((peak(&half[8820..17640]) - at(6)).abs() < 0.01);
    assert_eq!(peak(&play(read("long"), 12.5, false, 0.5)), 0.0);
}

#[test]
fn a_broken_file_ends_nothing() {
    let path = format!("{}/tests/files/short.ogg", env!("CARGO_MANIFEST_DIR"));
    let good = std::fs::read(path).unwrap();
    let mut seed = 7u32;
    for _ in 0..300 {
        let mut bad = good.clone();
        for _ in 0..3 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = seed as usize % bad.len();
            bad[at] = (seed >> 16) as u8;
        }
        bad.truncate(good.len() - seed as usize % 50);
        if let Ok(sound) = Sound::read(bad.into()) {
            play(sound, 0.0, false, 0.01);
        }
    }
}

#[test]
fn a_long_one_begins_exactly_where_it_is_told() {
    let all = play(read("long"), 0.0, true, 12.0);
    for from in [0.1, 3.0, 5.0, 6.0, 8.5, 11.0] {
        let own = play(read("long"), from, true, 0.3);
        // The mixer fades it in.
        let part = &own[8820..17640];
        let there = &all[(from * 44_100.0) as usize * 2 + 8820..][..part.len()];
        let far = part.iter().zip(there).map(|(a, b)| (a - b).abs());
        let far = far.fold(0.0, f32::max);
        assert!(far < 0.001, "{from}: {far}");
    }
}
