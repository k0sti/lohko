//! Bodies that bend: files that are read or refused, how one is made of a seed, and how it bends.

use lohko_app::{App, Fault, Files, Id, Package};

use crate::helpers::{changed, root};

/// The bytes of a small figure: a tetrahedron with a bone `arm` that holds its top.
fn small() -> Vec<u8> {
    fn text(out: &mut Vec<u8>, text: &str) {
        out.push(text.len() as u8);
        out.extend(text.as_bytes());
    }
    fn floats(out: &mut Vec<u8>, all: &[f32]) {
        out.extend(all.iter().flat_map(|n| n.to_le_bytes()));
    }
    fn shorts(out: &mut Vec<u8>, all: &[i16]) {
        out.extend(all.iter().flat_map(|n| n.to_le_bytes()));
    }
    let mut out = b"LOHKOFIG".to_vec();
    out.extend(1u32.to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend([2, 1, 2]);
    floats(&mut out, &[1.0]);
    text(&mut out, "");
    out.push(0);
    floats(&mut out, &[0.0; 3]);
    text(&mut out, "arm");
    out.push(0);
    floats(&mut out, &[0.0, 14.0, 0.0]);
    shorts(&mut out, &[-8, 4, -8, 8, 4, -8, 0, 4, 8, 0, 24, 0]);
    out.extend([[0; 4], [0; 4], [0; 4], [1, 0, 0, 0]].as_flattened());
    out.extend([[255, 0, 0, 0]; 4].as_flattened());
    // One makes it taller.
    text(&mut out, "tall");
    floats(&mut out, &[0.1]);
    out.extend([[0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 100, 0]].as_flattened());
    floats(&mut out, &[0.0, 0.0, 0.0, 0.0, 5.0, 0.0]);
    // The skin, and a hat over the top that hides nothing.
    let sides: [[i16; 3]; 4] = [[0, 1, 2], [0, 3, 1], [1, 3, 2], [2, 3, 0]];
    for (name, group, up) in [("skin", "main", 0), ("hat", "brim", 6)] {
        text(&mut out, name);
        out.push(1);
        text(&mut out, group);
        shorts(&mut out, &[4]);
        (0..4).for_each(|i| shorts(&mut out, &[i; 4]));
        out.extend([[255, 0, 0, 0]; 4].as_flattened());
        (0..4).for_each(|_| shorts(&mut out, &[0, up, 0]));
        out.extend([128; 4]);
        shorts(&mut out, &[4]);
        shorts(&mut out, sides.as_flattened());
        out.push(0);
    }
    out
}

fn files(lines: &str, figure: &[u8]) -> Files {
    let model = format!("export make = |m|\n{lines}");
    let nodes = "[child.one.model]\nname = \"one\"\nseed = 1\n\n[child.two.model]\nname = \"one\"\nseed = 2\n";
    let mut files = changed(
        "turret",
        &[
            ("models/one.koto", &model),
            ("nodes/app.toml", nodes),
            ("scripts/app.koto", ""),
        ],
    );
    files
        .bytes
        .insert("models/small.figure".into(), figure.into());
    files
}

fn start(lines: &str, figure: &[u8]) -> Result<App, String> {
    let all = |faults: Vec<Fault>| faults.iter().map(Fault::to_string).collect::<String>();
    let package = Package::load(files(lines, figure), vec![]).map_err(all)?;
    App::start(package, 1).map_err(all)
}

fn id(app: &App, name: &str) -> Id {
    app.tree().find(root(app), name).unwrap()
}

/// How high the skin of a node is, and how many triangles it has.
fn size(app: &App, name: &str) -> (f32, usize) {
    let node = id(app, name);
    let things = app.things(0.0, 0.0);
    let thing = things.iter().find(|t| t.of == node).unwrap();
    let skin = thing.made.model.pieces[thing.piece].skin.as_ref().unwrap();
    let high = skin.vertices.iter().map(|v| v.position[1]);
    (high.fold(0.0, f32::max), skin.indices.len() / 3)
}

const SKIN: &str = "  m.figure 'small', {wears: {skin: 'lithium'}}";

#[test]
fn a_figure_stands_on_the_ground_with_its_bones_as_parts() {
    let app = start(SKIN, &small()).unwrap();
    assert_eq!(size(&app, "one"), (20.0, 4));
    assert!(app.tree().find(id(&app, "one"), "arm").is_some());
}

#[test]
fn shapes_and_layers_change_it() {
    let lines = "  m.figure 'small', {shapes: {tall: 0.5}, wears: {skin: 'lithium', hat: {brim: 'lithium'}}}";
    let app = start(lines, &small()).unwrap();
    assert_eq!(size(&app, "one"), (31.0, 8));
}

#[test]
fn a_seed_is_always_the_same_and_another_differs() {
    let lines = "  m.figure 'small', {shapes: {tall: m.chance 'tall'}, wears: {skin: 'lithium'}}";
    let [a, b] = [0, 1].map(|_| start(lines, &small()).unwrap());
    assert_eq!(size(&a, "one"), size(&b, "one"));
    assert_ne!(size(&a, "one"), size(&a, "two"));
}

#[test]
fn a_bone_takes_along_what_it_holds() {
    let mut app = start(SKIN, &small()).unwrap();
    let node = id(&app, "one");
    let top = |app: &App| {
        let things = app.things(0.0, 0.0);
        let thing = things.iter().find(|t| t.of == node).unwrap();
        let skin = thing.made.model.pieces[0].skin.as_ref().unwrap();
        let top = skin.vertices.iter().position(|v| v.position[1] > 19.0);
        let top = top.unwrap();
        let bone = thing.bones[skin.holds[top][0] as usize];
        let at = glam::Vec3::from(skin.vertices[top].position).as_dvec3();
        (bone.transform_point3(at) - thing.bones[0].transform_point3(glam::DVec3::ZERO)) * 32.0
    };
    assert!((top(&app) - glam::DVec3::new(0.0, 20.0, 0.0)).length() < 1e-6);
    let arm = app.tree().find(node, "arm").unwrap();
    app.set(arm, "node.turn", Some([0.0, 0.0, 90.0].into()))
        .unwrap();
    // The bone is 10 high, and what was 10 above it is now 10 beside it.
    let at = top(&app);
    assert!(
        (at.y - 10.0).abs() < 1e-3 && (at.x.abs() - 10.0).abs() < 1e-3,
        "{at}"
    );
}

#[test]
fn what_is_asked_for_must_be_there() {
    for (lines, text) in [
        ("  m.figure 'none', {}", "there is no models/none.figure"),
        ("  m.figure 'small', {shapes: {wide: 1}}", "no shape `wide`"),
        ("  m.figure 'small', {shapes: {tall: 99}}", "can be up to 8"),
        (
            "  m.figure 'small', {wears: {coat: 'lithium'}}",
            "no layer `coat`",
        ),
        (
            "  m.figure 'small', {wears: {skin: 'none'}}",
            "no material `none`",
        ),
        (
            "  m.figure 'small', {wears: {hat: {top: 'lithium'}}}",
            "for `brim`",
        ),
        (
            "  m.figure 'small', {}\n  m.figure 'small', {}",
            "before all parts",
        ),
    ] {
        let fault = start(lines, &small()).err().unwrap_or_default();
        assert!(fault.contains(text), "{lines}: {fault}");
    }
}

/// Files come from other people too: a broken one is refused, and never ends the program.
#[test]
fn a_broken_file_is_refused() {
    let whole = small();
    for end in 0..whole.len() {
        assert!(start(SKIN, &whole[..end]).is_err(), "cut at {end}");
    }
    let longer = [&whole[..], &[0]].concat();
    assert!(start(SKIN, &longer).is_err());
    // Any byte can be anything: it is refused, or it is a body of another kind.
    for at in 0..whole.len() {
        for value in [0, 1, 127, 255] {
            let mut other = whole.clone();
            other[at] = value;
            _ = start(SKIN, &other);
        }
    }
}
