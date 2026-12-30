//! What the specification promises of sounds: which ones play, when they end, and how an app is
//! heard. The mixer has tests of its own in sound/.

use std::path::PathBuf;

use lohko_app::{App, Fault, Files, Hearing, Package, Value};
use lohko_sound::Mixer;

use crate::helpers::get;

const RATE: u32 = 48_000;

fn load(nodes: &str, script: &str, groups: &str) -> Result<Package, Vec<Fault>> {
    let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/yard"));
    let mut files = Files::from_folder(&folder).unwrap();
    let root = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
    for (path, text) in [
        ("nodes/app.toml", root.as_str()),
        ("scripts/app.koto", script),
        ("sounds/groups.toml", groups),
    ] {
        files.texts.insert(path.into(), text.into());
    }
    Package::load(files, vec![])
}

fn world(nodes: &str, script: &str) -> App {
    let package = load(nodes, script, GROUPS).unwrap_or_else(|f| panic!("{f:?}"));
    App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"))
}

const GROUPS: &str = "[inner]\nin = 'outer'\n[outer]\nvolume = 0.5";

/// Steps an app and gives how loud each ear hears it.
fn hear(app: &mut App, steps: usize) -> [f32; 2] {
    let (mut hearing, mut mixer) = (Hearing::default(), Mixer::new(RATE));
    let mut all = Vec::new();
    let mut part = vec![0.0; RATE as usize / 60 * 2];
    for _ in 0..steps {
        app.step();
        mixer.set(hearing.listen(app, None));
        mixer.fill(&mut part);
        all.extend_from_slice(&part);
    }
    assert_eq!(app.take_log(), Vec::<String>::new());
    [0, 1].map(|i| {
        let own = all.iter().skip(i).step_by(2);
        (own.map(|v| v * v).sum::<f32>() / steps as f32).sqrt()
    })
}

fn tell(app: &mut App, what: &str) {
    let root = app.tree().root().unwrap();
    app.post(root, what, []);
}

/// An ear at the origin that looks to `turn`, and a motor.
fn beside(turn: i32, more: &str) -> String {
    format!(
        "[child.ear]\near.on = true\nnode.turn = [0, {turn}, 0]
[child.motor]\nnode.place = [3, 0, 0]\nsound.file = 'sounds/motor.wav'\nsound.repeat = true\n{more}"
    )
}

#[test]
fn a_sound_is_heard_from_its_side_and_from_behind() {
    let [left, right] = hear(&mut world(&beside(0, ""), "0"), 30);
    assert!(right > 1.3 * left && left > 0.0, "{left} {right}");
    let [left, right] = hear(&mut world(&beside(180, ""), "0"), 30);
    assert!(left > 1.3 * right, "{left} {right}");
    let ahead = hear(&mut world(&beside(-90, ""), "0"), 30);
    let behind = hear(&mut world(&beside(90, ""), "0"), 30);
    assert!((ahead[0] - ahead[1]).abs() < 0.01 * ahead[0], "{ahead:?}");
    assert!(behind[0] < 0.95 * ahead[0], "{behind:?} {ahead:?}");
    // Nobody hears it, and it is too far away.
    assert_eq!(
        hear(&mut world(&beside(0, "sound.far = 2.5"), "0"), 9),
        [0.0; 2]
    );
}

#[test]
fn a_sound_moves_with_the_part_that_it_hangs_on() {
    let nodes = "
[child.ear]\near.on = true
[child.arm]\nnode.turn = [0, 90, 0]
[child.arm.child.horn]\nnode.place = [0, 0, -4]\nsound.file = 'sounds/motor.wav'\nsound.repeat = true";
    let script = "export on_turn = |me, msg| me.find('arm').set 'node.turn', (0, -90, 0)";
    let mut app = world(nodes, script);
    let [left, right] = hear(&mut app, 20);
    assert!(left > 1.3 * right);
    tell(&mut app, "turn");
    app.step();
    let [left, right] = hear(&mut app, 20);
    assert!(right > 1.3 * left);
}

const BELL: &str =
    "[child.bell]\nscript.file = 'scripts/ball.koto'\nsound.file = 'sounds/bump.wav'";

#[test]
fn an_ended_sound_is_told_in_the_same_step_everywhere() {
    let script = "
export on_ring = |me, msg|
  me.set 'sound.playing', true
  me.set 'sound.pitch', 0.5
export on_sound_ended = |me, msg| me.set 'ended', msg.file";
    let nodes = "[sound]\nfile = 'sounds/bump.wav'";
    let mut app = world(nodes, script);
    app.step();
    assert!(!app.awake());
    tell(&mut app, "ring");
    // A quarter of a second, at half the speed.
    (0..29).for_each(|_| _ = app.step());
    assert_eq!(get(&app, "", "ended"), Value::Null);
    let mut again = App::open(load(nodes, script, GROUPS).unwrap(), &app.save()).unwrap();
    for app in [&mut app, &mut again] {
        assert!(app.awake());
        (0..3).for_each(|_| _ = app.step());
        assert_eq!(get(app, "", "ended"), "sounds/bump.wav".into());
        assert_eq!(get(app, "", "sound.playing"), Value::Null);
        assert!(!app.awake());
    }
    assert_eq!(app.save(), again.save());
}

#[test]
fn one_that_repeats_plays_unless_it_is_told_not_to() {
    let mut app = world(
        &beside(0, "sound.playing = false"),
        "export on_go = |me, msg| me.find('motor').set 'sound.playing', true",
    );
    assert_eq!(hear(&mut app, 9), [0.0; 2]);
    tell(&mut app, "go");
    assert!(hear(&mut app, 9)[0] > 0.0);
    // It goes on without steps.
    assert!(!app.awake());
}

#[test]
fn sounds_play_once_and_not_at_all_if_refused() {
    let script = "
export on_bell = |me, msg| me.find('bell').play_sound()
export on_there = |me, msg| sound.once 'sounds/bell.ogg', (1, 0, 0), {pitch: 1.2}
export on_oops = |me, msg|
  sound.once 'sounds/bell.ogg', (1, 0, 0)
  sound.fade 'outer.volume', 0
  refuse 'no'";
    let mut app = world(&format!("[child.ear]\near.on = true\n{BELL}"), script);
    app.step();
    for (what, heard) in [("bell", true), ("there", true), ("oops", false)] {
        tell(&mut app, what);
        app.step();
        app.take_log();
        let mut hearing = Hearing::default();
        assert_eq!(
            hearing.listen(&mut app, None).shots.len(),
            usize::from(heard),
            "{what}"
        );
        let scene = hearing.listen(&mut app, None);
        assert!(scene.shots.is_empty());
        assert_eq!(scene.groups[0].volume, 0.5);
    }
}

#[test]
fn groups_fade_and_keep_what_they_were_set_to() {
    let script = "
export on_quiet = |me, msg| sound.fade 'inner.volume', 0, 1
export on_odd = |me, msg| sound.fade 'inner.colour', 0, 1";
    let nodes = beside(0, "sound.group = 'inner'");
    let mut app = world(&nodes, script);
    let loud = hear(&mut app, 30)[1];
    let plain = hear(&mut world(&beside(0, ""), "0"), 30)[1];
    assert!((loud - plain / 2.0).abs() < 0.05 * plain, "{loud} {plain}");
    tell(&mut app, "quiet");
    let mut hearing = Hearing::default();
    (0..31).for_each(|_| _ = app.step());
    let inner = |scene: lohko_sound::Scene| scene.groups[1].volume;
    assert!((inner(hearing.listen(&mut app, None)) - 0.5).abs() < 0.03);
    assert!(app.awake());
    (0..40).for_each(|_| _ = app.step());
    assert!(!app.awake());
    let mut again = App::open(load(&nodes, script, GROUPS).unwrap(), &app.save()).unwrap();
    assert_eq!(inner(hearing.listen(&mut again, None)), 0.0);
    tell(&mut app, "odd");
    app.step();
    assert!(app.take_log()[0].contains("inner.lowpass"));
}

#[test]
fn what_drives_by_changes_its_pitch() {
    let nodes = "
[child.ear]\near.on = true
[child.car]\nbody.kind = 'moving'\nbody.gravity = 0\nbody.mass = 1\nshape.form = 'ball'\nshape.size = 1
body.speed = [30, 0, 0]\nnode.place = [-20, 0, 0]\nsound.file = 'sounds/motor.wav'\nsound.repeat = true";
    let mut app = world(nodes, "0");
    let mut hearing = Hearing::default();
    hearing.listen(&mut app, None);
    (0..5).for_each(|_| _ = app.step());
    let scene = hearing.listen(&mut app, None);
    assert!(
        (scene.voices[0].1.speed.x - 30.0).abs() < 1.0,
        "{:?}",
        scene.voices[0].1.speed
    );
}

#[test]
fn faults_have_places() {
    let faults = |nodes, groups| -> Vec<String> {
        let faults = load(nodes, "0", groups).err().unwrap();
        faults.iter().map(Fault::to_string).collect()
    };
    let got = faults("[sound]\nfile = 'sounds/no.ogg'", GROUPS);
    assert_eq!(got, ["nodes/app.toml: there is no sound `sounds/no.ogg`"]);
    let got = faults("[sound]\ngroup = 'no'", GROUPS);
    assert_eq!(
        got,
        ["nodes/app.toml: there is no group `no` in sounds/groups.toml"]
    );
    let odd = "[a]\nin = 'b'\n[b]\nin = 'a'\n[c]\nvolume = 99\ncolour = 'red'";
    let got = faults("", odd).join("\n");
    for line in [":2: ", ":4: ", ":6: ", ":7: "] {
        assert!(got.contains(line), "{line} in\n{got}");
    }
    let files = Files::from_texts(
        "a",
        [
            (
                "app.toml".to_owned(),
                "api = 1\nid = 'a'\nname = 'A'\nversion = '1'".to_owned(),
            ),
            ("nodes/app.toml".to_owned(), String::new()),
        ],
    )
    .unwrap();
    let files = files
        .with_bytes([("sounds/a.ogg".to_owned(), b"OggS nothing".to_vec())])
        .unwrap();
    let got = Package::load(files, vec![]).err().unwrap();
    assert!(
        got[0].to_string().starts_with("sounds/a.ogg: is not Ogg"),
        "{got:?}"
    );
}

#[test]
fn rain_is_heard_and_less_so_under_a_roof() {
    let sky = "[cells]\nsize = 0.5\n[child.ear]\near.on = true\nnode.place = [0.5, 0.5, 0.5]
[child.sky]\nsky.form = 'air'\nsky.rain = ";
    let loud = |rain: &str, script: &str| {
        let script = format!("export on_start = |me, msg|\n  {script}\n");
        hear(&mut world(&format!("{sky}{rain}"), &script), 40)[0]
    };
    let open = loud("1", "0");
    assert!(open > 0.0);
    assert_eq!(loud("0", "0"), 0.0);
    let roof = "me.fill {box: (5, 1, 5), at: (0, 4, 0)}, 'floor'";
    let inside = loud("1", roof);
    assert!(inside > 0.0 && inside < 0.6 * open, "{inside} {open}");
    assert_eq!(loud("1\nsky.volume = 0", "0"), 0.0);
}

fn shots(app: &mut App, count: usize) -> Vec<lohko_sound::Voice> {
    let mut hearing = Hearing::default();
    let mut shots = Vec::new();
    for _ in 0..count {
        app.step();
        shots.extend(hearing.listen(app, None).shots);
        assert!(hearing.listen(app, None).shots.is_empty());
    }
    assert!(app.take_log().is_empty());
    shots
}

const DROP: &str = "
[child.ear]
ear.on = true
[child.floor]
shape.form = 'box'
shape.size = [40, 1, 40]
node.place = [0, -1, 0]
[child.box]
node.place = [3, 2, 0]
body.kind = 'moving'
body.mass = 4
shape.form = 'box'
shape.size = [0.5, 0.5, 0.5]";

#[test]
fn impacts_follow_the_contact_and_rest_is_quiet() {
    let drop = |height, mass, settings| {
        let nodes = DROP
            .replace("[3, 2, 0]", &format!("[3, {height}, 0]"))
            .replace("mass = 4", &format!("mass = {mass}"));
        shots(&mut world(&format!("{nodes}\n{settings}"), "0"), 160)
    };
    assert!(drop(2, 4, "").is_empty());
    let wood = "sound.contacts = true\nsound.material = 'wood'\nsound.group = 'inner'";
    let loud = drop(3, 4, wood);
    assert_eq!(loud.len(), 1);
    let voice = &loud[0];
    assert!(voice.place.x > 2.5 && voice.place.y.abs() < 0.1);
    assert_eq!(voice.group, Some(1));
    assert!(voice.sound.seconds() < 0.35);
    assert!(voice.volume > drop(1, 4, wood)[0].volume);
    assert!(voice.pitch > drop(3, 400, wood)[0].pitch);
    let metal = drop(3, 4, "sound.contacts = true\nsound.material = 'metal'");
    assert!(metal[0].sound.seconds() > 1.0);
    let custom = drop(
        3,
        4,
        "sound.contacts = true\nsound.impact = 'sounds/bump.wav'",
    );
    assert!((custom[0].sound.seconds() - 0.25).abs() < 0.001);
}

#[test]
fn scraping_and_steps_need_support_and_follow_distance() {
    let run = |speed, stride: &str| {
        let nodes = DROP
            .replace("[3, 2, 0]", "[0, 0, 0]")
            .replace("[child.floor]", "[child.floor]\nsound.material = 'wood'");
        let nodes = format!(
            "[sound]\ncontacts = true\n{nodes}\nbody.friction = 0\nbody.speed = [{speed}, 0, 0]\n{stride}"
        );
        shots(&mut world(&nodes, "0"), 60)
    };
    let stride = "sound.stride = 0.8";
    let steps = run(4, stride);
    assert!((4..=5).contains(&steps.len()), "{}", steps.len());
    assert!(
        steps
            .iter()
            .all(|v| v.sound.seconds() < 0.35 && v.volume > 0.2)
    );
    assert!(run(2, stride).len() < steps.len());
    assert!(run(0, stride).is_empty());
    let rub = run(4, "");
    assert!((5..=7).contains(&rub.len()), "{}", rub.len());
    assert!(rub.iter().all(|v| v.volume < 0.2));
    let air = format!(
        "{DROP}\nsound.contacts = true\n{stride}\nbody.gravity = 0\nbody.speed = [4, 0, 0]"
    );
    assert!(shots(&mut world(&air, "0"), 60).is_empty());
}

#[test]
fn crossing_the_surface_splashes_once() {
    let nodes = "[sound]\ncontacts = true
[child.pool]
shape.form = 'box'
shape.size = [10, 4, 10]
area.liquid = 1000
[child.rock]
node.place = [0, 6, 0]
body.kind = 'moving'
body.mass = 100
shape.form = 'ball'
shape.size = 0.2";
    let wet = shots(&mut world(nodes, "0"), 75);
    assert_eq!(wet.len(), 1);
    assert!(wet[0].sound.seconds() > 2.0);
    assert!((3.9..4.3).contains(&wet[0].place.y));
}

const AIR: &str = "
[child.ear]
ear.on = true
node.place = [0, 2, 0]
[child.sun]
light.form = 'sun'
node.turn = [-40, 0, 0]
[child.sky]
sky.form = 'air'
sky.nature = 1";

#[test]
fn wildlife_follows_the_sun_storms_and_shelter() {
    let listen = |nodes: &str| {
        let mut app = world(nodes, "0");
        app.step();
        Hearing::default().listen(&mut app, None).voices
    };
    let day = listen(AIR);
    assert_eq!(day.len(), 2);
    let night = listen(&AIR.replace("-40", "40"));
    assert_eq!(night.len(), 2);
    assert!(std::sync::Arc::ptr_eq(&day[0].1.sound, &night[0].1.sound));
    assert!(!std::sync::Arc::ptr_eq(&day[1].1.sound, &night[1].1.sound));
    let calm = listen(&format!("{AIR}\nsky.wind = [0, 0, 0]"));
    assert_eq!(calm.len(), 1);
    let storm = listen(&format!("{AIR}\nsky.rain = 1"));
    assert!(
        !storm
            .iter()
            .any(|(_, v)| std::sync::Arc::ptr_eq(&v.sound, &day[1].1.sound))
    );
    assert!(listen(&format!("{AIR}\nsky.volume = 0")).is_empty());
    let mut roof = world(
        &format!("[cells]\nsize = 0.5\n{AIR}"),
        "export on_start = |me, msg| me.fill {box: (5, 1, 5), at: (0, 4, 0)}, 'floor'",
    );
    roof.step();
    let covered = Hearing::default().listen(&mut roof, None);
    assert!(covered.voices[0].1.volume < day[0].1.volume * 0.5);
}

#[test]
fn the_pond_is_heard_up_close_and_the_air_fades_under_water() {
    let hear = |x, y| {
        let pond = format!(
            "{AIR}\n[child.pond]\narea.liquid = 1000\nshape.form = 'box'\nshape.size = [4, 1, 4]\nnode.place = [{x}, {y}, 0]"
        );
        let mut app = world(&pond, "0");
        Hearing::default().listen(&mut app, None).voices
    };
    let dry = hear(0, 0.0);
    let wet = hear(0, 1.5);
    assert_eq!(hear(30, 0.0).len(), 2);
    assert_eq!(dry.len(), 3);
    assert!(wet[0].1.volume < dry[0].1.volume * 0.2);
    assert!(wet[2].1.pitch < dry[2].1.pitch);
}

#[test]
fn builtins_work_for_nodes_and_scripts_and_bad_names_are_rejected() {
    let nodes =
        "[child.ear]\near.on = true\n[child.fire]\nsound.file = '@fire'\nsound.repeat = true";
    let mut app = world(
        nodes,
        "export on_start = |me, msg| sound.once '@wood', (2, 0, 0)",
    );
    app.step();
    let scene = Hearing::default().listen(&mut app, None);
    assert_eq!(scene.voices.len(), 1);
    assert_eq!(scene.shots.len(), 1);
    for key in ["file", "impact"] {
        assert!(load(&format!("[sound]\n{key} = '@missing'"), "0", GROUPS).is_err());
    }
}

#[test]
fn blocks_muffle_spatial_sources_and_keep_their_group() {
    let nodes = format!(
        "[cells]\nsize = 0.5\n[sound]\nocclusion = 1\n{}",
        beside(0, "sound.group = 'inner'")
    );
    let mut app = world(
        &nodes,
        "export on_wall = |me, msg| me.fill {box: (0.5, 3, 5), at: (1.5, -1, 0)}, 'floor'",
    );
    let mut hearing = Hearing::default();
    let open = hearing.listen(&mut app, None);
    tell(&mut app, "wall");
    app.step();
    assert!(app.take_log().is_empty());
    let closed = hearing.listen(&mut app, None);
    let voice = &closed.voices[0].1;
    assert!(voice.volume < open.voices[0].1.volume * 0.3);
    let bus = &closed.groups[voice.group.unwrap()];
    assert_eq!(bus.within, Some(1));
    assert!(bus.lowpass <= 1100.0);
}
