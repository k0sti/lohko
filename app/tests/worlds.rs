//! What the specification promises of nodes that are a world of their own.

use lohko_app::{App, Package, Value};

use crate::helpers::{changed, get, root};

const PLACE: &str = "[node]
world = true
place = [100, 20, -40]

[cells]
size = 0.5

[script]
file = \"scripts/inner.koto\"

[properties]
told = 0
";
const BALL: &str = "[script]
file = \"scripts/ball.koto\"

[model]
name = \"ball\"
material = \"stone\"

[body]
kind = \"moving\"
";
/// On its own it would do the same: nothing in it knows where it is.
const INNER: &str = "export on_go = |me, msg|
  me.fill {box: (4, 1, 4), at: (0, 0, 0)}, 'crate'
  me.make 'ball', {name: 'ball', 'node.place': (1, 3, 0)}
export on_look = |me, msg|
  met = space.ray (0.3, 9, 0.3), (0, -1, 0), 20
  me.set 'met', met.place
  me.set 'middle', met.middle
  me.set 'near', size space.near((1, 1.5, 0), 3)
export on_hear = |me, msg|
  me.set 'heard', msg.at
  me.set 'told', 1
";
const OF_BALL: &str = "export on_made = |me, msg| me.set 'began', me.place()
export on_say = |me, msg|
  me.root().send 'hear', {at: me.place()}
export on_hit = |me, msg|
  if (me.get 'hit') == null
    me.set 'hit', msg.at
";

fn three(app: &App, name: &str, property: &str) -> [f64; 3] {
    let value = get(app, name, property);
    value
        .three()
        .unwrap_or_else(|| panic!("{name} {property}: {value:?}"))
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.1)
}

#[test]
fn a_world_of_its_own_counts_places_from_itself() {
    let outer = "export on_start = |me, msg|
  me.make 'place', {name: 'place'}
export on_ask = |me, msg|
  ball = me.find 'ball'
  me.set 'outside', ball.place()
  me.set 'above', ball.root() == me
";
    let files = changed(
        "quarry",
        &[
            ("nodes/place.toml", PLACE),
            ("nodes/ball.toml", BALL),
            ("scripts/inner.koto", INNER),
            ("scripts/ball.koto", OF_BALL),
            ("scripts/app.koto", outer),
        ],
    );
    let package = Package::load(files, vec![]).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    let find = |app: &App, name: &str| app.tree().find(root(app), name).unwrap();
    assert_eq!(app.take_log(), Vec::<String>::new());
    let place = find(&app, "place");
    app.post(place, "go", []);
    (0..120).for_each(|_| drop(app.step()));
    assert_eq!(app.take_log(), Vec::<String>::new());
    let ball = find(&app, "ball");
    app.post(place, "look", []);
    app.post(ball, "say", []);
    let top = root(&app);
    app.post(top, "ask", []);
    (0..3).for_each(|_| drop(app.step()));
    assert_eq!(app.take_log(), Vec::<String>::new());

    assert_eq!(three(&app, "ball", "began"), [1.0, 3.0, 0.0]);
    assert!(near(three(&app, "place", "met"), [0.3, 1.0, 0.3]));
    assert!(near(three(&app, "place", "middle"), [0.25, 0.75, 0.25]));
    assert_eq!(get(&app, "place", "near"), Value::Int(1));
    assert_eq!(get(&app, "place", "told"), Value::Int(1));
    let heard = three(&app, "place", "heard");
    assert!(heard.iter().all(|v| v.abs() < 3.0), "{heard:?}");
    assert!(near(three(&app, "ball", "hit"), [1.0, 1.0, 0.0]));
    // Whoever is outside of it counts from the whole world.
    let outside = three(&app, "", "outside");
    assert!(near(
        outside,
        [heard[0] + 100.0, heard[1] + 20.0, heard[2] - 40.0]
    ));
    assert_eq!(get(&app, "", "above"), Value::Flag(false));
}
