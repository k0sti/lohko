//! Materials of the palette, the names that apps have for them, and saves from before.

use std::collections::BTreeMap;

use lohko_app::{App, Fault, Files, Id, Package};

const BEFORE: &str = "stone = { colour = \"#808080\" }\nplank = { colour = \"#805020\" }\n";
const AFTER: &str = "stone = \"stone-grey\"\nplank = \"wood-bare-dark\"\n";
const NODE: &str = "[child.floor.cells]\nsize = 1.0\n[child.box.model]\nname = \"box\"\nmaterial = \"plank\"\naccent = \"stone\"\n[script]\nfile = \"scripts/app.koto\"\n";
const BOX: &str = "export make = |m|\n  m.box (0, 0, 0), (8, 8, 8), m.material\n  m.box (0, 8, 0), (4, 4, 4), m.accent\n  m.box (0, 12, 0), (2, 2, 2), 'stone'\n";

fn load(materials: &str, script: &str) -> Result<Package, Vec<Fault>> {
    let files = [
        (
            "app.toml",
            "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\npeople = [1, 4]\n",
        ),
        ("data/materials.toml", materials),
        ("nodes/app.toml", NODE),
        ("models/box.koto", BOX),
        ("scripts/app.koto", script),
    ];
    let texts = files.map(|(path, text)| (path.to_string(), text.to_string()));
    Package::load(Files::from_texts("a", texts).unwrap(), vec![])
}

fn find(app: &App, name: &str) -> Id {
    let tree = app.tree();
    tree.find(tree.root().unwrap(), name).unwrap()
}

/// How many of each material the floor has, at points half a metre apart.
fn counts(app: &App) -> BTreeMap<String, usize> {
    let floor = find(app, "floor");
    let mut all = BTreeMap::new();
    for x in -8..8 {
        for y in -4..12 {
            for z in -8..8 {
                let at = [x, y, z].map(|a| f64::from(a) * 0.5 + 0.25);
                if let Some(name) = app.material(floor, at) {
                    *all.entry(name).or_default() += 1;
                }
            }
        }
    }
    all
}

const FILL: &str = "export on_start = |me, msg|
  floor = me.find 'floor'
  floor.fill {box: (4, 1, 4), at: (0, 0, 0)}, 'stone'
  floor.fill {box: (2, 1, 2), at: (0, 3, 0)}, 'plank'
";

#[test]
fn a_save_from_before_opens_with_names_for_the_palette() {
    let mut old = App::start(load(BEFORE, FILL).unwrap(), 7).unwrap();
    old.step();
    assert_eq!(old.take_log(), Vec::<String>::new());
    let saved = old.save();
    let mut new = App::open(load(AFTER, FILL).unwrap(), &saved).unwrap();
    let sum = |app: &App| counts(app).values().sum::<usize>();
    assert_eq!(sum(&new), sum(&old));
    assert!(sum(&old) > 0);
    new.step();
    assert_eq!(new.take_log(), Vec::<String>::new());
    // It is saved with the names of the palette, and opens again.
    let again = new.save();
    assert!(again.contains("stone-grey") && again.contains("wood-bare-dark"));
    let last = App::open(load(AFTER, FILL).unwrap(), &again).unwrap();
    assert_eq!(counts(&last), counts(&new));
}

#[test]
fn any_app_can_use_the_palette() {
    let script = FILL.replace("'plank'", "'metal-red-light'");
    let mut app = App::start(load(AFTER, &script).unwrap(), 7).unwrap();
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
    assert!(app.save().contains("metal-red-light"));
    // It isn't in the list of what there is to build of, and is found by its name.
    let layer = &app.layers()[0];
    let id = |name: &str| app.swatch(layer, name).map(|s| s.id);
    assert!(app.swatches(layer).iter().all(|s| s.id != "#metal-red"));
    for name in ["metal-red", "#metal-red"] {
        assert_eq!(id(name).unwrap(), "#metal-red");
    }
    assert_eq!(id("stone").unwrap(), "#stone-grey");
    assert_eq!(id("cheese"), None);
    // Those that the app has names for are in the list, by these names.
    let all = app.swatches(layer);
    let names = |id: &str| -> Vec<_> {
        all.iter()
            .filter(|s| s.id == id)
            .map(|s| s.name.as_str())
            .collect()
    };
    assert_eq!(names("#stone-grey"), ["stone"]);
    assert_eq!(names("#wood-bare-dark"), ["plank"]);
    let red = app.number(layer, "#metal-red", layer.level, &BTreeMap::new());
    assert!(red.is_some());
}

#[test]
fn an_app_has_its_own_until_it_names_one_of_the_palette() {
    // The same name as in the palette, with another look: the app's own goes first.
    let own = format!("{BEFORE}stone-grey = {{ colour = \"#00ff00\" }}\n");
    assert!(load(&own, FILL).is_ok());
}

#[test]
fn wrong_names_are_told() {
    for (more, expected) in [
        (
            "a = \"stone-pink\"",
            "there is no `stone-pink` in the palette",
        ),
        (
            "wood-red = \"stone-grey\"",
            "the palette has a `wood-red` of its own",
        ),
        (
            "a = 5",
            "a material is a table, or the name of one in the palette",
        ),
        // A name can't stand for another name.
        ("a = \"stone\"", "there is no `stone` in the palette"),
    ] {
        let faults = load(&format!("{AFTER}{more}\n"), FILL).unwrap_err();
        let got = faults.iter().map(Fault::to_string).collect::<Vec<_>>();
        assert!(got.iter().any(|f| f.contains(expected)), "{more}: {got:?}");
    }
}

#[test]
fn blocks_can_be_of_the_palette() {
    let blocks = "[wall]\nsize = 32\nmaterial = \"stone\"\n[pane]\nsize = 32\nmaterial = \"glass-clear\"\n[bad]\nsize = 32\nmaterial = \"cheese\"\n";
    let files = [
        (
            "app.toml",
            "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\npeople = [1, 4]\n",
        ),
        ("data/materials.toml", AFTER),
        ("data/blocks.toml", blocks),
        ("nodes/app.toml", "[cells]\nsize = 1.0\n"),
    ];
    let texts = files.map(|(path, text)| (path.to_string(), text.to_string()));
    let package = Package::load(Files::from_texts("a", texts).unwrap(), vec![]).unwrap();
    let faults = App::start(package, 7).err().unwrap();
    let texts: Vec<_> = faults.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(texts, ["bad: there is no material `cheese`"]);
}

/// The land has no palette of its own for the beds of its rivers and lakes.
#[test]
fn river_beds_have_the_colours_of_the_palette() {
    let all: toml::Table = include_str!("../src/palette.toml").parse().unwrap();
    for (name, [r, g, b]) in lohko_terrain::water::bed::NAMES {
        let mut parts = name.split('-');
        let [kind, colour] = [parts.next(), parts.next()].map(|p| p.expect("a kind and a colour"));
        let last = parts.next().unwrap_or_default();
        let step = ["darkest", "dark", "", "light", "lightest"]
            .iter()
            .position(|s| *s == last)
            .expect("a step");
        let is = all["kinds"][kind]["colours"][colour][step]
            .as_str()
            .unwrap();
        assert_eq!(is, format!("#{r:02x}{g:02x}{b:02x}"), "{name}");
    }
}

#[test]
fn material_lighting_settings_are_checked() {
    let read = |extra: &str| {
        load(
            &format!("{BEFORE}[trim]\ncolour = '#ac9065'\n{extra}"),
            FILL,
        )
    };
    read("crease = 35.5\nwettable = true").unwrap();
    read("metal = 1\ncrease = 0\nwettable = false").unwrap();
    for invalid in ["crease = -1", "crease = 181", "wettable = 1"] {
        let faults = read(invalid).err().unwrap();
        assert!(
            faults
                .iter()
                .any(|e| e.text.contains(invalid.split_once(' ').unwrap().0))
        );
    }
}
