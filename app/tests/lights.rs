//! What the specification promises of lights and the sky.

use std::{
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};

use glam::{DVec3, Vec3};
use lohko_app::{App, Fault, Files, Package, Value};
use lohko_render::light::{Lamp, Light, Sky};

fn package(nodes: &str, script: &str) -> Result<Package, Vec<Fault>> {
    let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/yard"));
    let mut files = Files::from_folder(&folder).unwrap();
    let root = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
    files.texts.insert("nodes/app.toml".into(), root);
    files.texts.insert("scripts/app.koto".into(), script.into());
    Package::load(files, vec![])
}

/// A world of these nodes, after its root did `script`.
fn world(nodes: &str, script: &str) -> App {
    let script = format!("export on_go = |me, msg|\n  {script}\n");
    let package = package(nodes, &script).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    let root = app.tree().root().unwrap();
    app.post(root, "go", []);
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
    app
}

fn sky(nodes: &str) -> Sky {
    world(nodes, "0").sky(0.0)
}

fn near(got: Vec3, wanted: [f32; 3]) {
    assert!(got.distance(wanted.into()) < 1e-5, "{got}, not {wanted:?}");
}

const SUN: &str = "
[child.sun]
light.form = 'sun'
";

#[test]
fn an_app_that_says_nothing_has_a_clear_day() {
    let sky = sky("");
    let plain = Sky::default();
    assert_eq!((sky.colour, sky.above), (plain.colour, plain.above));
    assert_eq!(sky.lights.len(), 1);
    assert!(sky.lights[0].shadows);
}

#[test]
fn a_sun_shines_the_way_its_node_looks() {
    let ahead = sky(SUN);
    near(ahead.lights[0].to, [0.0, 0.0, -1.0]);
    near(ahead.lights[0].colour, [0.55; 3]);
    assert!(ahead.lights[0].shadows);
    let down = sky(&format!("{SUN}node.turn = [-90, 0, 0]"));
    near(down.lights[0].to, [0.0, -1.0, 0.0]);
    // Also when it is what holds it that turns.
    let held = sky("
[child.arm]
node.turn = [0, 90, 0]
[child.arm.child.sun]
light.form = 'sun'
light.colour = '#ff0000'
light.strength = 2
light.shadows = false
");
    let Light {
        to,
        colour,
        shadows,
    } = held.lights[0];
    near(to, [-1.0, 0.0, 0.0]);
    near(colour, [1.1, 0.0, 0.0]);
    assert!(!shadows);
}

#[test]
fn a_hidden_light_is_off() {
    for nodes in [
        format!("{SUN}node.shown = false"),
        format!("{SUN}light.strength = 0"),
        "[child.arm]\nnode.shown = false\n[child.arm.child.sun]\nlight.form = 'sun'".into(),
    ] {
        // It is dark then, and no other day comes in its place.
        assert_eq!(sky(&nodes).lights, [], "{nodes}");
    }
}

#[test]
fn the_sky_gives_light_from_all_around() {
    let sky = sky("
[sky]
colour = '#ff0000'
light = '#0000ff'
strength = 0.5
fog = 80
");
    near(sky.colour, [1.0, 0.0, 0.0]);
    near(sky.above, [0.0, 0.0, 0.27]);
    near(sky.below, [0.0, 0.0, 0.15]);
    assert_eq!(sky.fog, 80.0);
    assert_eq!(sky.lights, []);
}

#[test]
fn scripts_change_the_time_of_day() {
    let script = "me.find('sun').set 'node.turn', [-90, 0, 0]\n  me.find('sun').set 'light.colour', '#00ff00'";
    let app = world(SUN, script);
    let light = app.sky(0.0).lights[0];
    near(light.to, [0.0, -1.0, 0.0]);
    near(light.colour, [0.0, 0.55, 0.0]);
}

#[test]
fn lamps_light_what_is_near() {
    let sky = sky("
[child.ship]
node.place = [10, 2, 0]
node.turn = [0, 90, 0]
[child.ship.child.lamp]
node.place = [0, 1, -3]
light.form = 'lamp'
light.colour = '#ff0000'
light.strength = 2
[child.ship.child.front]
light.form = 'cone'
light.reach = 25
light.cone = 60
");
    // They change nothing about the day.
    assert_eq!((sky.lights.len(), sky.above), (1, Sky::default().above));
    let [lamp, front] = sky.lamps[..] else {
        panic!("{:?}", sky.lamps);
    };
    // On what holds it.
    assert!(
        lamp.at.distance(DVec3::new(7.0, 3.0, 0.0)) < 1e-9,
        "{lamp:?}"
    );
    near(lamp.colour, [1.1, 0.0, 0.0]);
    assert_eq!((lamp.reach, lamp.cone), (10.0, None));
    let Lamp { reach, cone, .. } = front;
    let (to, wide) = cone.unwrap();
    near(to, [-1.0, 0.0, 0.0]);
    assert_eq!((reach, wide), (25.0, 60.0));
}

#[test]
fn a_hidden_lamp_is_off() {
    let lamp = "[child.arm]\n[child.arm.child.lamp]\nlight.form = 'lamp'\n";
    assert_eq!(world(lamp, "0").sky(0.0).lamps.len(), 1);
    for script in [
        "me.find('arm').set 'node.shown', false",
        "me.find('lamp').set 'light.strength', 0",
    ] {
        assert_eq!(world(lamp, script).sky(0.0).lamps, [], "{script}");
    }
    // With a sky and no sun, a lamp is all there is.
    let night = sky(&format!("{lamp}[sky]\nstrength = 0"));
    assert_eq!((night.lights.len(), night.lamps.len()), (0, 1));
}

#[test]
fn faults_have_places() {
    let faults = |nodes: &str| {
        let made = package(nodes, "export on_go = |me, msg| 0\n");
        let faults = made.err().unwrap_or_default();
        faults.iter().map(|f| format!("{f}\n")).collect::<String>()
    };
    let all = faults(
        "[light]\nform = 'fire'\ncolour = 'red'\nstrength = 11\nreach = 0\n[sky]\nfog = -1\nsun = 1",
    );
    for (line, about) in [
        (4, "sun"),
        (5, "#rrggbb"),
        (6, "10"),
        (7, "0.01"),
        (9, "0"),
        (10, "sky.sun"),
    ] {
        let told = |l: &str| l.contains(&format!("app.toml:{line}")) && l.contains(about);
        assert!(all.lines().any(told), "{line} {about} in\n{all}");
    }
}

/// A sun and a moon this high, in degrees, below a sky with air.
fn air(sun: i32, moon: i32, sky: &str) -> String {
    format!(
        "
[child.sun]
light.form = 'sun'
node.turn = [{}, 0, 0]
[child.moon]
light.form = 'moon'
node.turn = [{}, 0, 0]
[child.sky]
sky.form = 'air'
{sky}
",
        -sun, -moon
    )
}

#[test]
fn the_light_of_a_sky_with_air_follows_the_sun() {
    let [noon, evening, night] = [(60, -60), (4, -4), (-50, 50)].map(|(sun, moon)| {
        let sky = sky(&air(sun, moon, ""));
        assert_eq!(sky.lights.len(), 1, "{sun}");
        assert!(sky.air.is_some());
        sky
    });
    assert!(evening.lights[0].colour.x > evening.lights[0].colour.z * 2.0);
    assert!(night.lights[0].to.y < 0.0, "of the moon");
    assert!(night.lights[0].colour.max_element() < noon.lights[0].colour.max_element());
    assert!(night.colour.max_element() < noon.colour.max_element() / 3.0);
}

#[test]
fn a_sky_is_plain_unless_it_says_otherwise() {
    assert!(sky("[child.sky]\nsky.colour = '#ff0000'").air.is_none());
    let moon = sky("[child.moon]\nlight.form = 'moon'");
    near(moon.lights[0].colour, [0.55; 3]);
}

#[test]
fn rain_brings_clouds_and_hides_what_is_far() {
    let fair = sky(&air(50, -50, "sky.clouds = 0"));
    let rain = sky(&air(50, -50, "sky.clouds = 0\nsky.rain = 1"));
    let (clear, wet) = (fair.air.unwrap(), rain.air.unwrap());
    assert!(clear.clouds.is_none() && clear.rain.is_none());
    assert!(wet.clouds.unwrap().cover > 0.9);
    assert!(wet.rain.unwrap().speed.y < 0.0);
    assert!(rain.fog < fair.fog / 10.0);
    let snow = sky(&air(50, -50, "sky.snow = 0.6\nsky.rain = 0.2"));
    let flakes = snow.air.unwrap().rain.unwrap();
    assert!(flakes.snow && !wet.rain.unwrap().snow);
    assert!(flakes.speed.y > -3.0 && flakes.speed.y < 0.0);
    assert!(rain.lights[0].colour.x < fair.lights[0].colour.x / 2.0);
}

#[test]
fn drops_and_flakes_follow_the_wind_set_by_the_script() {
    for (kind, down) in [("rain", -11.0), ("snow", -1.5)] {
        let nodes = air(50, -50, &format!("sky.{kind} = 1"));
        let falls = |script: &str| world(&nodes, script).sky(0.0).air.unwrap().rain.unwrap();
        near(falls("0").speed, [5.0, down, 2.0]);
        for (x, y, z) in [(0, 0, 0), (3, 0, -4), (6, 0, -8), (-4, 20, 3)] {
            let rain = falls(&format!("me.find('sky').set 'sky.wind', ({x}, {y}, {z})"));
            near(rain.speed, [x as f32, down, z as f32]);
            assert!(rain.fallen.distance(rain.speed.as_dvec3() * rain.seconds) < 1e-8);
        }
    }
}

#[test]
fn northern_lights_come_with_the_night() {
    let power = |sun: i32, more: &str| {
        let sky = sky(&air(
            sun,
            -sun,
            &format!("sky.clouds = 0\nsky.aurora = 0.6{more}"),
        ));
        sky.air.unwrap().aurora()
    };
    assert_eq!([power(30, ""), power(-40, "")], [0.0, 0.6]);
    let dusk = power(-3, "");
    assert!(dusk > 0.0 && dusk < 0.6, "{dusk}");
    assert!(power(-40, "\nsky.rain = 1") < 0.1, "clouds are before them");
    let without = sky(&air(-40, 40, ""));
    assert!(without.air.unwrap().aurora.is_none());
}

#[test]
fn words_stand_over_whoever_says_them() {
    let nodes = "
[child.cart]
node.place = [10, 1, 0]
node.turn = [0, 90, 0]
[child.cart.child.ann]
node.place = [0, 0, 2]
input.person = 1
[child.ben]
node.place = [3, 0, 0]
input.person = 2
input.words = [0, 1.5, 0]
[child.cat]
input.person = 3
node.shown = false
";
    let app = world(nodes, "0");
    let at = |person| app.words_at(person, 0.0).map(DVec3::from);
    let ann = at(1).unwrap();
    assert!(ann.distance(DVec3::new(12.0, 3.0, 0.0)) < 1e-5, "{ann}");
    assert_eq!(at(2), Some(DVec3::new(3.0, 1.5, 0.0)));
    assert_eq!(at(3), None, "nobody sees that one");
    assert_eq!(at(4), None);
}

#[test]
fn an_app_hears_what_time_it_is() {
    let script = "export on_clock = |me, msg| me.set 'told', msg.seconds";
    let script = format!("0\n{script}");
    let nodes = "[properties]\ntold = 0\n";
    let mut app = world(nodes, &script);
    let at = UNIX_EPOCH + Duration::from_secs(1_798_754_400);
    app.tell_time(at);
    app.step();
    let root = app.tree().root().unwrap();
    let told = app.tree().get(root, "told").and_then(Value::number);
    assert_eq!(told, Some(1_798_754_400.0));
}

#[test]
fn lamps_can_come_on_at_dusk() {
    let count = |sun| {
        let lamp = "[child.post]\nlight.form = 'lamp'\nlight.night = true";
        sky(&air(sun, -sun, lamp)).lamps.len()
    };
    assert_eq!([count(50), count(3), count(-50)], [0, 1, 1]);
}
