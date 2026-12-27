//! What `round` does to the ground: smooth hills to see, to stand on and for rays, and straight
//! walls beside them. Also pillars, and blocks that one sees through.

use lohko_app::{App, Fault, Package, Value};

use crate::helpers::{changed, get};

const BLOCKS: &str = "
[ground]
size = 32
material = 'earth'
round = 0.75
state = { laid = [false, true] }
look = [{ when = { laid = true }, round = 0 }]
[wall]
size = 32
material = 'earth'
[log]
size = 32
material = 'wood'
pillar = true
ends = 'earth'
[glass]
size = 32
material = 'glass'
[red]
size = 32
material = 'red'
";

const MATERIALS: &str = "
earth = { colour = '#806040' }
rubber = { colour = '#c04040' }
wood = { colour = '#a08050' }
steel = { colour = '#a0a0a8' }
glass = { colour = '#e0f0f0', clear = 0.9 }
red = { colour = '#e02020', clear = 0.8 }
";

fn start(blocks: &str, script: &str) -> Result<App, Vec<Fault>> {
    let nodes = "script.file = 'scripts/app.koto'\ncells.size = 0.25
[properties]
met = []
[child.ball]
node.place = [-3.5, 0.5, 0.5]
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.3
";
    let files = changed(
        "yard",
        &[
            ("nodes/app.toml", nodes),
            ("data/blocks.toml", blocks),
            ("data/materials.toml", MATERIALS),
            ("scripts/app.koto", script),
        ],
    );
    App::start(Package::load(files, vec![])?, 1)
}

/// Flat ground, and from x = 0 on a step of one block, of `is`. After a while the ball is thrown
/// at it.
fn step(is: &str) -> App {
    let script = format!(
        "
export on_start = |me, msg|
  me.fill {{box: (16, 4, 16), at: (0, -4, 0)}}, 'ground'
  me.fill {{box: (8, 1, 16), at: (4, 0, 0)}}, {is}

export on_look = |me, msg|
  met = space.ray msg.start, msg.along, 9, {{without: me.find('ball')}}
  me.set 'met', if met == null then [] else [met.place, met.face, met.middle, met.block]

export on_throw = |me, msg| me.find('ball').set 'body.speed', (7, 0, 0)
"
    );
    let mut app = start(BLOCKS, &script).unwrap_or_else(|f| panic!("{f:?}"));
    (0..60).for_each(|_| _ = app.step());
    assert_eq!(app.take_log(), Vec::<String>::new());
    app
}

/// Where a ray comes in, the side of the block, and its middle.
fn look(app: &mut App, from: [f64; 3], along: [f64; 3]) -> [[f64; 3]; 3] {
    let given = [("start", from), ("along", along)];
    let given = given.map(|(name, at)| (name.to_owned(), at.into()));
    let root = app.tree().root().unwrap();
    app.post(root, "look", given);
    app.step();
    let Value::List(met) = get(app, "", "met") else {
        panic!("no list");
    };
    [0, 1, 2].map(|i| met[i].three().expect("a ray that meets something"))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn a_step_of_ground_is_a_slope_and_one_that_is_laid_is_straight() {
    let down = [0.0, -1.0, 0.0];
    for (is, slopes) in [
        ("'ground'", true),
        ("'ground', {laid: true}", false),
        ("'wall'", false),
    ] {
        let mut app = step(is);
        let mut high = |x: f64| look(&mut app, [x, 3.0, 0.4], down);
        // Away from the step all is as flat as ever.
        assert!(near(high(-3.5)[0][1], 0.0) && near(high(3.5)[0][1], 1.0));
        let [low, [_, middle, _], top] = [-0.2, 0.0001, 0.2].map(|x| high(x)[0]);
        if slopes {
            assert!(low[1] > 0.2 && near(middle, 0.5) && top[1] < 0.8, "{is}");
        } else {
            assert!(
                near(low[1], 0.0) && near(middle, 1.0) && near(top[1], 1.0),
                "{is}"
            );
        }
        // The slope is the side of a block, however it looks, so one can build beside it.
        let [_, face, middle] = look(&mut app, [-3.0, 0.45, 0.4], [1.0, 0.0, 0.0]);
        assert_eq!((face, middle), ([-1.0, 0.0, 0.0], [0.5, 0.5, 0.5]), "{is}");
        let [at, _, middle] = look(&mut app, [-0.1, 3.0, 0.4], down);
        assert_eq!(
            middle,
            if slopes { [0.5; 3] } else { [-0.5, -0.5, 0.5] },
            "{at:?}"
        );
    }
}

#[test]
fn things_go_over_smooth_ground_and_stop_at_walls() {
    let end = |is: &str| {
        let mut app = step(is);
        let ball = |app: &App| get(app, "ball", "node.place").three().unwrap();
        assert!(
            near(ball(&app)[1], 0.3),
            "it lies on the ground: {:?}",
            ball(&app)
        );
        let root = app.tree().root().unwrap();
        app.post(root, "throw", []);
        let mut far = f64::MIN;
        for _ in 0..90 {
            app.step();
            let at = ball(&app);
            assert!(at[1] > 0.25, "it is in the ground: {at:?}");
            far = far.max(at[0]);
        }
        far
    };
    let (smooth, wall) = (end("'ground'"), end("'wall'"));
    assert!(smooth > 1.0 && wall < 0.0, "{smooth} {wall}");
}

/// A hill of whole blocks is smooth, and where a piece was broken off it is straight.
#[test]
fn pieces_of_round_ground_are_square() {
    let blocks = BLOCKS.replacen("size = 32", "size = [8, 16, 32]", 1);
    let script = "
export on_start = |me, msg|
  me.fill {box: (16, 4, 16), at: (0, -4, 0)}, 'ground'
  me.fill {box: (8, 1, 16), at: (4, 0, 0)}, 'ground'

export on_dig = |me, msg|
  me.set 'had', me.blocks {box: (1, 1, 1), at: (0.5, 0, 0.5)}
  me.dig {box: (0.5, 0.5, 0.5), at: (0.25, 0.5, 0.25), size: 16}
  me.set 'has', me.blocks {box: (1, 1, 1), at: (0.5, 0, 0.5)}
  me.set 'part', me.blocks {box: (0.5, 2, 1), at: (0.75, 0, 0.5)}
  me.set 'air', me.blocks({ball: 1, at: (0, 9, 0)}).is_empty()

export on_look = |me, msg|
  met = space.ray msg.start, msg.along, 9
  me.set 'met', [met.place, met.face, met.middle, met.wide]
";
    let mut app = start(&blocks, script).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    let down = [0.0, -1.0, 0.0];
    assert!(look(&mut app, [0.2, 3.0, 0.3], down)[0][1] < 0.8);
    let root = app.tree().root().unwrap();
    app.post(root, "dig", []);
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
    let ground = |name: &str| match get(&app, "", name) {
        Value::Map(map) => map["ground"].number().unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!(["had", "has", "part"].map(ground), [1.0, 0.875, 0.5]);
    assert_eq!(get(&app, "", "air"), true.into());
    // Down on what is left under the piece, and on the one beside it.
    assert!(near(look(&mut app, [0.2, 3.0, 0.3], down)[0][1], 0.5));
    let [at, _, middle] = look(&mut app, [0.7, 3.0, 0.3], down);
    assert!(near(at[1], 1.0), "{at:?}");
    assert_eq!(middle, [0.75, 0.75, 0.25]);
}

#[test]
fn only_whole_blocks_can_be_round() {
    for wrong in [
        "size = 64\nmaterial = 'earth'",
        "size = 4\nmaterial = 'earth'",
        "size = [16, 32]\npillar = true\nmaterial = 'earth'",
        "size = 32\nshapes = ['full', 'slope']\nmaterial = 'earth'",
        "size = 4\nfine = true\nmaterial = 'earth'",
    ] {
        let blocks = format!("[a]\nround = 0.5\n{wrong}");
        let faults = start(&blocks, "").err().unwrap_or_default();
        let told = faults.iter().any(|f| f.to_string().contains("`round`"));
        assert!(told, "{wrong}: {faults:?}");
    }
    assert!(start("[a]\nround = 2\nsize = 32\nmaterial = 'earth'", "").is_err());
}

#[test]
fn a_pillar_is_round_for_rays() {
    let mut app = step("'log'");
    // Between two in a row there is a gap, down to the ground.
    let mut high = |x: f64, z: f64| look(&mut app, [x, 3.0, z], [0.0, -1.0, 0.0])[0][1];
    assert!(near(high(1.5, 0.5), 1.0));
    assert!(near(high(1.02, 1.02), 0.0));
    let from_side = look(&mut app, [-3.0, 0.5, 0.5], [1.0, 0.0, 0.0]);
    assert!(
        (0.01..0.1).contains(&from_side[0][0]) && from_side[2] == [0.5; 3],
        "{from_side:?}"
    );
}

/// The same with `fine`: what is left is smooth too, for rays and for things that roll there.
#[test]
fn pieces_of_fine_ground_are_smooth() {
    let blocks = BLOCKS.replacen("size = 32", "size = [8, 16, 32]\nfine = true", 1);
    let script = "
export on_start = |me, msg|
  me.fill {box: (16, 4, 16), at: (0, -4, 0)}, 'ground'
  me.fill {box: (8, 0.5, 16), at: (4, 0, 0)}, 'ground', {size: 16}
  me.dig {box: (0.5, 0.5, 0.5), at: (5.25, 0, 5.25), size: 16}

export on_look = |me, msg|
  met = space.ray msg.start, msg.along, 9, {without: me.find('ball')}
  me.set 'met', [met.place, met.face, met.middle, met.block]

export on_throw = |me, msg| me.find('ball').set 'body.speed', (7, 0, 0)
";
    let mut app = start(&blocks, script).unwrap_or_else(|f| panic!("{f:?}"));
    (0..60).for_each(|_| _ = app.step());
    assert_eq!(app.take_log(), Vec::<String>::new());
    let mut high = |x: f64, z: f64| look(&mut app, [x, 3.0, z], [0.0, -1.0, 0.0]);
    assert!(near(high(-3.5, 0.4)[0][1], 0.0) && near(high(3.5, 0.4)[0][1], 0.5));
    // Half way up at the step, and a slope on both sides of it.
    let [low, middle, top] = [-0.1, 0.0001, 0.1].map(|x| high(x, 0.4)[0][1]);
    assert!(
        low > 0.05 && near(middle, 0.25) && top < 0.45,
        "{low} {middle} {top}"
    );
    // The hole is no longer square.
    let hole = high(5.05, 5.25)[0][1];
    assert!((0.05..0.45).contains(&hole), "{hole}");
    // What a ray meets is a block that is there.
    assert_eq!(high(3.6, 0.3)[2], [3.75, 0.25, 0.25]);
    let root = app.tree().root().unwrap();
    app.post(root, "throw", []);
    let ball = |app: &App| get(app, "ball", "node.place").three().unwrap();
    let mut far = f64::MIN;
    for _ in 0..90 {
        app.step();
        let at = ball(&app);
        assert!(at[1] > 0.25, "it is in the ground: {at:?}");
        far = far.max(at[0]);
    }
    assert!(far > 0.5, "{far}");
    assert_eq!(app.take_log(), Vec::<String>::new());
}

/// A box whose top slopes takes what is under it, in each size.
#[test]
fn a_box_can_have_a_sloping_top() {
    let blocks = BLOCKS.replacen("size = 32", "size = [8, 16, 32]\nfine = true", 1);
    let start = |line: &str| {
        let script = format!(
            "
export on_start = |me, msg|
  {line}
  me.set 'met', me.blocks({{box: (1, 1, 2), at: (0.5, 0, 0)}}).get 'ground'
"
        );
        start(&blocks, &script).unwrap_or_else(|f| panic!("{f:?}"))
    };
    let much = |fill: &str| {
        let mut app = start(&format!("me.fill {{{fill}}}, 'ground', {{size: 8}}"));
        app.step();
        assert_eq!(app.take_log(), Vec::<String>::new());
        get(&app, "", "met").number().unwrap()
    };
    // From nothing to a metre along x: half of it, less the cells whose middle is on the slope.
    let whole = "box: (1, 1, 2), at: (0.5, 0, 0), top";
    assert_eq!(much(&format!("{whole}: (0, 1, 0, 1)")), 0.75);
    assert_eq!(much(&format!("{whole}: (1, 0, 1, 0)")), 0.75);
    assert_eq!(much(&format!("{whole}: (0, 0, 1, 1)")), 1.0);
    assert_eq!(much(&format!("{whole}: (0.5, 0.5, 0.5, 0.5)")), 1.0);
    assert_eq!(much(&format!("{whole}: (3, 3, 3, 3)")), 2.0);
    for wrong in ["top: (1, 2, 3)", "top: 1", "top: ('a', 1, 1, 1)"] {
        let mut app = start(&format!(
            "me.fill {{box: (1, 1, 1), at: (0, 0, 0), {wrong}}}, 'ground'"
        ));
        app.step();
        assert!(
            app.take_log().iter().any(|l| l.contains("four heights")),
            "{wrong}"
        );
    }
}

/// How many sides are drawn of some blocks alone.
fn sides(fill: &str) -> usize {
    let mut app = start(BLOCKS, &format!("export on_start = |me, msg|\n  {fill}\n")).unwrap();
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
    app.things(0.0, 0.0).len()
}

#[test]
fn one_sees_through_glass_to_what_touches_it() {
    let put = |at: i32, is: &str| format!("me.put ({at}.5, 0.5, 0.5), '{is}'\n  ");
    let pair = |a: &str, b: &str| sides(&(put(0, a) + &put(1, b)));
    // Four sides are put together, and there is none between what is the same.
    let same = pair("glass", "glass");
    assert_eq!(pair("wall", "wall"), same);
    assert_eq!(pair("glass", "red"), 12);
    // Of the wall one sees all, but the glass has no side to it.
    assert_eq!(pair("wall", "glass"), 11);
}

#[test]
fn how_clear_a_material_is_has_limits() {
    for wrong in ["clear = 2", "clear = true", "waves = 1"] {
        let materials = format!("earth = {{ colour = '#806040', {wrong} }}");
        let files = changed("yard", &[("data/materials.toml", &materials)]);
        let faults = Package::load(files, vec![]).err().unwrap_or_default();
        let key = wrong.split(' ').next().unwrap();
        let told = faults.iter().any(|f| f.to_string().contains(key));
        assert!(told, "{wrong}: {faults:?}");
    }
    for wrong in [
        "pillar = true\nsize = 64",
        "pillar = 3\nsize = 32",
        "ends = 'none'\nsize = 32",
    ] {
        let blocks = format!("[a]\nmaterial = 'earth'\n{wrong}");
        assert!(start(&blocks, "").is_err(), "{wrong}");
    }
}
