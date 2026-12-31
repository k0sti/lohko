//! What the specification promises of the 2D tree.

use std::collections::BTreeMap;

use lohko_app::{App, Guest, Id, Key, Package, Point, Session, Value, open_files};

use crate::helpers::folder;

const SIZE: [f32; 2] = [900.0, 600.0];

fn faults(edit: impl Fn(&mut BTreeMap<String, String>)) -> Vec<String> {
    let (mut app, kits) = open_files(&folder("menu")).unwrap();
    edit(&mut app.texts);
    match Package::load(app, kits).and_then(|p| App::start(p, 7)) {
        Ok(_) => Vec::new(),
        Err(all) => all.iter().map(ToString::to_string).collect(),
    }
}

struct Menu {
    session: Session,
    keys: i64,
    clip: String,
}

impl Menu {
    fn new(edit: impl Fn(&mut BTreeMap<String, String>)) -> Self {
        let (mut app, kits) = open_files(&folder("menu")).unwrap();
        edit(&mut app.texts);
        let package = Package::load(app, kits).unwrap_or_else(|f| panic!("{f:?}"));
        let app = App::start(package, 7).unwrap_or_else(|f| panic!("{f:?}"));
        Self::of(Session::alone(app))
    }

    fn of(mut session: Session) -> Self {
        let keys = session.sit("keys", "Keyboard").unwrap();
        let clip = String::new();
        let mut menu = Self {
            session,
            keys,
            clip,
        };
        menu.steps(3);
        menu
    }

    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.session.step();
            self.session.lay(SIZE);
        }
    }

    fn key(&mut self, code: &str) -> bool {
        self.held(code, None, false, false)
    }

    fn ctrl(&mut self, code: &str) -> bool {
        self.held(code, None, false, true)
    }

    fn held(&mut self, code: &str, text: Option<&str>, shift: bool, ctrl: bool) -> bool {
        let key = Key {
            code,
            text,
            shift,
            ctrl,
        };
        let own = self.session.key(self.keys, &key, &mut self.clip, true);
        self.steps(1);
        own
    }

    fn write(&mut self, text: &str) {
        for c in text.chars() {
            assert!(self.held("KeyA", Some(&c.to_string()), false, false));
        }
    }

    /// The middle of what has these words.
    fn at(&mut self, words: &str) -> [f32; 2] {
        let all = self.session.screen().places();
        let found = all.iter().find(|(own, _)| own == words);
        let (_, [x, y, w, h]) = found.unwrap_or_else(|| panic!("no {words} in {all:?}"));
        [x + w / 2.0, y + h / 2.0]
    }

    fn click(&mut self, words: &str, touch: bool) {
        let at = self.at(words);
        assert!(self.session.point(at, Point::Down, touch), "{words}");
        self.steps(1);
        self.session.point(at, Point::Up, touch);
        self.steps(2);
    }

    fn get(&self, name: &str) -> Value {
        let app = self.session.app().unwrap();
        let tree = app.tree();
        tree.get(tree.root().unwrap(), name).cloned().unwrap()
    }

    fn find(&self, name: &str) -> Id {
        let app = self.session.app().unwrap();
        let tree = app.tree();
        tree.find(tree.root().unwrap(), name).unwrap()
    }

    fn of_node(&self, id: Id, name: &str) -> Option<Value> {
        self.session.app().unwrap().tree().get(id, name).cloned()
    }

    fn titles(&self) -> Vec<String> {
        let Value::List(all) = self.get("things") else {
            panic!("no list")
        };
        let title = |v: &Value| match v {
            Value::Map(map) => map["title"].text().unwrap().to_owned(),
            _ => panic!("no map"),
        };
        all.iter().map(title).collect()
    }

    fn log(&mut self) -> Vec<String> {
        self.session.app_mut().unwrap().take_log()
    }

    fn pad(&mut self, pad: i64, control: &str) {
        for far in [1.0, 0.0] {
            self.session.feel(pad, control, far);
            self.steps(1);
        }
    }
}

#[test]
fn keys_fill_a_field_and_choose_buttons() {
    let mut menu = Menu::new(|_| {});
    assert!(menu.key("Tab"));
    assert_eq!(menu.session.said(), Some("Something to do"));
    menu.write("Milk");
    menu.key("Enter");
    menu.steps(2);
    assert_eq!(menu.titles(), ["Milk"]);
    // The field is empty again and still has the focus.
    assert_eq!(
        menu.session.writing().map(|w| w.0.to_owned()),
        Some(String::new())
    );
    menu.write("Bread");
    menu.key("Tab");
    assert_eq!(menu.session.said(), Some("Add"));
    menu.key("Space");
    menu.steps(2);
    assert_eq!(menu.titles(), ["Milk", "Bread"]);
    // Down from the field is the list.
    menu.key("ArrowDown");
    assert_eq!(menu.session.said(), Some("Milk"));
    menu.key("Enter");
    menu.steps(2);
    assert_eq!(
        (menu.get("left"), menu.get("done")),
        (Value::Int(1), Value::Int(1))
    );
    let list = menu.find("list");
    let app = menu.session.app().unwrap();
    let tree = app.tree();
    assert_eq!(tree.down(list).len(), 2);
    let mark = tree.find(tree.down(list)[0], "in").unwrap();
    assert_eq!(tree.get(mark, "node.shown"), Some(&Value::Flag(true)));
    drop(tree);
    assert_eq!(menu.get("last"), "".into());
    assert!(menu.key("Escape"));
    assert!(!menu.key("Escape"));
    assert_eq!(menu.log(), [""; 0]);
}

#[test]
fn what_is_written_right_after_enter_stays() {
    let mut menu = Menu::new(|_| {});
    menu.key("Tab");
    menu.write("Milk");
    // All of this before the app hears of any of it.
    for (code, text) in [("Enter", None), ("KeyA", Some("B")), ("KeyA", Some("r"))] {
        let key = Key {
            code,
            text,
            ..Key::default()
        };
        menu.session.key(menu.keys, &key, &mut menu.clip, true);
    }
    menu.steps(1);
    menu.write("ead");
    menu.steps(3);
    assert_eq!(menu.session.writing().unwrap().0, "Bread");
    menu.key("Enter");
    menu.steps(3);
    assert_eq!(menu.titles(), ["Milk", "Bread"]);
}

#[test]
fn a_text_is_selected_copied_and_taken_back() {
    let mut menu = Menu::new(|_| {});
    menu.key("Tab");
    menu.write("one two");
    menu.held("ArrowLeft", None, true, true);
    menu.ctrl("KeyX");
    assert_eq!(menu.clip, "two");
    menu.key("Home");
    menu.ctrl("KeyV");
    let field = menu.find("field");
    let text = |menu: &Menu| menu.of_node(field, "field.text");
    assert_eq!(text(&menu), Some("twoone ".into()));
    menu.ctrl("KeyZ");
    menu.ctrl("KeyZ");
    assert_eq!(text(&menu), Some("one two".into()));
    menu.ctrl("KeyY");
    assert_eq!(text(&menu), Some("one ".into()));
    // A mouse selects from where it goes down to where it is.
    let [x, y] = menu.at("one ");
    menu.session.point([x - 1000.0, y], Point::Up, false);
    let left = [30.0, y];
    menu.session.point(left, Point::Down, false);
    menu.session.point([x, y], Point::Move, false);
    menu.session.point([x, y], Point::Up, false);
    menu.steps(1);
    let (_, from, to, _) = menu.session.writing().unwrap();
    assert_eq!((from, to), (0, 4));
    menu.key("Backspace");
    assert_eq!(text(&menu), Some("".into()));
}

#[test]
fn a_mouse_and_a_finger_choose() {
    for touch in [false, true] {
        let mut menu = Menu::new(|_| {});
        menu.session.screen().letters = true;
        menu.click("Something to do", touch);
        menu.write("Milk");
        menu.click("Add", touch);
        assert_eq!(menu.titles(), ["Milk"]);
        menu.click("Milk", touch);
        assert_eq!(menu.get("done"), Value::Int(1));
        menu.click("Clear all", touch);
        assert!(menu.titles().is_empty());
        // Nothing to clear: the button is there, and does nothing.
        menu.session.app_mut().unwrap().take_log();
        menu.click("Clear all", touch);
        assert_eq!(menu.log(), [""; 0]);
        // Beside all of it is nothing.
        assert!(!menu.session.point([890.0, 590.0], Point::Down, touch));
    }
}

#[test]
fn a_gamepad_writes_with_letters_on_the_screen() {
    let mut menu = Menu::new(|_| {});
    let pad = menu.session.sit("gamepad", "Pad").unwrap();
    menu.pad(pad, "down");
    assert_eq!(menu.session.said(), Some("Something to do"));
    menu.pad(pad, "south");
    // From q: one to the right is w, and two down from there is x.
    menu.pad(pad, "right");
    menu.pad(pad, "south");
    for way in ["down", "down", "south", "west", "south"] {
        menu.pad(pad, way);
    }
    let (text, ..) = menu.session.writing().unwrap();
    assert_eq!(text, "wx");
    menu.pad(pad, "menu");
    menu.steps(2);
    assert_eq!(menu.titles(), ["wx"]);
    // The stick goes on while it is held.
    menu.session.feel(pad, "left-stick-y", -1.0);
    menu.steps(2);
    assert_eq!(menu.session.said(), Some("wx"));
    menu.session.feel(pad, "left-stick-y", 0.0);
    menu.pad(pad, "south");
    menu.steps(2);
    assert_eq!(menu.get("done"), Value::Int(1));
    menu.pad(pad, "east");
    assert!(!menu.session.busy());
}

#[test]
fn a_long_list_scrolls_to_the_focus() {
    let mut menu = Menu::new(|_| {});
    menu.key("Tab");
    for i in 0..40 {
        menu.write(&format!("t{i}"));
        menu.key("Enter");
        menu.steps(2);
    }
    let scroll = menu.find("scroll");
    let at = |menu: &Menu| menu.of_node(scroll, "scroll.at").unwrap().number().unwrap();
    assert_eq!(at(&menu), 0.0);
    // Down through all of it.
    for _ in 0..40 {
        menu.key("ArrowDown");
    }
    assert_eq!(menu.session.said(), Some("t39"));
    menu.steps(2);
    assert!(at(&menu) > 500.0);
    let [_, y] = menu.at("t39");
    assert!((0.0..SIZE[1]).contains(&y));
    // The wheel goes back, as far as there is something.
    assert!(menu.session.wheel([100.0, 400.0], -1e6));
    menu.steps(2);
    assert_eq!(at(&menu), 0.0);
    // And a finger pushes it.
    menu.session.point([100.0, 400.0], Point::Down, true);
    menu.session.point([100.0, 300.0], Point::Move, true);
    menu.session.point([100.0, 300.0], Point::Up, true);
    menu.steps(2);
    assert_eq!(at(&menu), 100.0);
    assert_eq!(menu.get("done"), Value::Int(0));
}

#[test]
fn letters_are_for_the_world_unless_someone_writes() {
    // With a model there is a world too.
    let world = |texts: &mut BTreeMap<String, String>| {
        let app = texts.get_mut("screen/app.toml").unwrap();
        app.push_str("\n[child.thing.child.lamp.model]\nname = \"lamp\"\nmaterial = \"steel\"\naccent = \"green\"\n");
    };
    let mut menu = Menu::new(world);
    assert!(!menu.key("ArrowDown"));
    assert!(!menu.held("KeyW", Some("w"), false, false));
    menu.click("Clear all", false);
    assert!(!menu.session.busy());
    menu.click("Something to do", false);
    assert!(menu.held("KeyW", Some("w"), false, false));
    assert!(menu.key("ArrowDown"));
    // Beside the 2D tree, the world is what was meant.
    assert!(!menu.session.point([890.0, 590.0], Point::Down, false));
    // A gamepad goes there and back with a button of its own.
    let pad = menu.session.sit("gamepad", "Pad").unwrap();
    menu.pad(pad, "down");
    let was = menu.session.busy();
    menu.pad(pad, "view");
    assert_ne!(was, menu.session.busy());
}

#[test]
fn what_is_drawn_changes_nothing_in_the_app() {
    let mut seen = Menu::new(|_| {});
    let mut blind = Menu::new(|_| {});
    for menu in [&mut seen, &mut blind] {
        menu.key("Tab");
        menu.write("Milk");
        menu.key("Enter");
    }
    for _ in 0..30 {
        seen.steps(1);
        blind.session.step();
    }
    let save = |menu: &Menu| menu.session.app().unwrap().save();
    assert!(save(&seen) == save(&blind));
    // It goes on from there.
    let (app, kits) = open_files(&folder("menu")).unwrap();
    let app = App::open(Package::load(app, kits).unwrap(), &save(&seen)).unwrap();
    let mut again = Menu::of(Session::alone(app));
    again.click("Milk", false);
    assert_eq!(again.get("done"), Value::Int(1));
}

#[test]
fn a_guest_writes_and_chooses_at_the_host() {
    let (app, kits) = open_files(&folder("menu")).unwrap();
    let own = App::start(Package::load(app.clone(), kits.clone()).unwrap(), 7).unwrap();
    let mut host = Session::host(own, (app, kits), "come-in").unwrap();
    let guest = Guest::new("come-in", "Aino", "0123456789abcdef");
    let mut session = Session::guest(guest);
    let keys = session.sit("keys", "Keyboard").unwrap();
    {
        let (host, _) = host.as_host().unwrap();
        host.came(1);
    }
    session.as_guest().unwrap().connected();
    let mut clip = String::new();
    // Ten steps to the host, and ten back.
    let (mut to, mut back) = (Vec::new(), Vec::new());
    let mut time = 0;
    let mut pass = |session: &mut Session, host: &mut Session, steps: usize| {
        for _ in 0..steps {
            time += 1;
            let guest = session.as_guest().unwrap();
            to.extend(guest.take_out().into_iter().map(|b| (time + 10, b)));
            let (own, app) = host.as_host().unwrap();
            for (_, bytes) in to.extract_if(.., |(at, _)| *at <= time) {
                own.hear(app, 1, &bytes).unwrap();
            }
            host.step();
            let (own, _) = host.as_host().unwrap();
            back.extend(own.take_out().into_iter().map(|(_, b)| (time + 10, b)));
            for (_, bytes) in back.extract_if(.., |(at, _)| *at <= time) {
                session.as_guest().unwrap().hear(&bytes).unwrap();
            }
            session.step();
            session.lay(SIZE);
        }
    };
    pass(&mut session, &mut host, 60);
    let mut key = |session: &mut Session, code: &str, text: Option<&str>| {
        let key = Key {
            code,
            text,
            ..Key::default()
        };
        assert!(session.key(keys, &key, &mut clip, true));
    };
    key(&mut session, "Tab", None);
    for c in "Leipää".chars() {
        key(&mut session, "KeyA", Some(&c.to_string()));
        pass(&mut session, &mut host, 3);
    }
    // What was written stays, though the host doesn't know all of it yet.
    assert_eq!(session.writing().unwrap().0, "Leipää");
    pass(&mut session, &mut host, 60);
    assert_eq!(session.writing().unwrap().0, "Leipää");
    key(&mut session, "Enter", None);
    // On the way there and back, more is written.
    pass(&mut session, &mut host, 5);
    for c in "Maito".chars() {
        key(&mut session, "KeyA", Some(&c.to_string()));
        pass(&mut session, &mut host, 4);
    }
    pass(&mut session, &mut host, 60);
    assert_eq!(session.writing().unwrap().0, "Maito");
    let places = session.screen().places();
    assert!(
        places.iter().any(|(words, _)| words == "Leipää"),
        "{places:?}"
    );
}

#[test]
fn faults_of_the_screen_have_their_file() {
    let with = |path: &'static str, text: &'static str| {
        faults(move |texts| _ = texts.insert(path.into(), text.into()))
    };
    let all = [
        (
            "nodes/thing.toml",
            "",
            "screen/thing.toml: there is a nodes/thing.toml too",
        ),
        (
            "screen/a.toml",
            "text.colour = \"blueish\"",
            "`text.colour` is #rrggbb, a category or one of dark",
        ),
        (
            "screen/a.toml",
            "box.size = 3",
            "`box.size` is a list of two numbers",
        ),
        (
            "screen/a.toml",
            "box.form = \"ring\"",
            "`box.form` is column, row, stack, grid, not `ring`",
        ),
        (
            "screen/a.toml",
            "picture.file = \"a.png\"",
            "there is no picture `a.png`",
        ),
        ("screen/a.toml", "list.kind = \"b\"", "there is no kind `b`"),
        (
            "screen/a.toml",
            "view.model = \"b\"",
            "its model has a fault",
        ),
        (
            "screen/a.toml",
            "list.item = 1",
            "`list.item` is set by the engine",
        ),
        ("screen/style.json", "{", "screen/style.json:1:"),
        (
            "screen/style.json",
            "{\"live\": {\"on\": 1}}",
            "`live.on` is a colour as #rrggbb",
        ),
    ];
    for (path, text, wanted) in all {
        let found = with(path, text);
        assert!(
            found.iter().any(|f| f.contains(wanted)),
            "{text}: {found:?}"
        );
    }
}

#[test]
fn pictures_are_read() {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 2, 1);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
    }
    let load = |bytes: Vec<u8>| {
        let (mut app, _) = open_files(&folder("menu")).unwrap();
        let text = "picture.file = \"icons/a.png\"".to_owned();
        app.texts.insert("screen/a.toml".into(), text);
        let app = app.with_bytes([("screen/icons/a.png".to_owned(), bytes)]);
        Package::load(app.unwrap(), Vec::new())
    };
    assert!(load(png).is_ok());
    let odd = load(b"no picture".to_vec()).unwrap_err();
    assert!(
        odd.iter()
            .any(|f| f.to_string().contains("can't be read as a PNG")),
        "{odd:?}"
    );
}

#[test]
fn a_button_that_nobody_hears_is_in_the_log() {
    let mut menu = Menu::new(|texts| {
        let app = texts.get_mut("screen/app.toml").unwrap();
        *app = app.replace("sends = \"clear\"", "sends = \"nothing\"");
    });
    menu.click("Something to do", false);
    menu.write("a");
    menu.key("Enter");
    menu.steps(3);
    menu.click("Clear all", false);
    let log = menu.log();
    assert!(
        log.iter()
            .any(|l| l.contains("no script at it or above has on_nothing")),
        "{log:?}"
    );
}

#[test]
fn what_is_for_one_person_is_in_their_part_of_the_screen() {
    let menu = Menu::new(|texts| {
        texts.retain(|path, _| path == "app.toml");
        let root = "[script]\nfile = \"scripts/two.koto\"\n";
        texts.insert("nodes/app.toml".into(), root.into());
        let script = "
export on_start = |me, msg|
  for p in 1..=2
    eye = me.make 'node', {name: 'eye{p}', 'input.person': p}
    eye.set 'camera.fov', 60
    me.make 'own', {name: 'own{p}', 'node.for': p, 'text.text': 'Own {p}'}
  me.make 'own', {name: 'all', 'text.text': 'All'}
";
        texts.insert("scripts/two.koto".into(), script.into());
        texts.insert("nodes/node.toml".into(), "[camera]\n".into());
        let own = "[box]\nat = \"top-left\"\n[button]\n[text]\ntext = \"\"\n";
        texts.insert("screen/own.toml".into(), own.into());
    });
    let mut session = menu.session;
    // The first gamepad belongs to who has the keys, and the second brings someone.
    session.sit("gamepad", "One");
    session.sit("gamepad", "Two");
    session.step();
    session.lay(SIZE);
    let left: BTreeMap<String, f32> = session
        .screen()
        .places()
        .into_iter()
        .map(|(name, at)| (name, at[0]))
        .collect();
    assert!(left["Own 1"] < 100.0 && left["All"] < 100.0, "{left:?}");
    assert!(left["Own 2"] > SIZE[0] / 2.0, "{left:?}");
}

#[test]
fn an_app_brings_its_own_fonts() {
    let load = |bytes: &[u8], style: &str, node: &str| {
        let (mut app, _) = open_files(&folder("menu")).unwrap();
        for (path, text) in [("screen/style.json", style), ("screen/a.toml", node)] {
            app.texts.insert(path.into(), text.to_owned());
        }
        let app = app.with_bytes([("screen/own.ttf".to_owned(), bytes.to_vec())]);
        Package::load(app.unwrap(), Vec::new())
    };
    let own = epaint_default_fonts::HACK_REGULAR;
    let style = "{\"fonts\": {\"text\": \"own.ttf\", \"code\": \"own.ttf\"}}";
    let wide = |package| {
        let mut menu = Menu::of(Session::alone(App::start(package, 7).unwrap()));
        let places = menu.session.screen().places();
        places.iter().find(|(w, _)| w == "Add").unwrap().1[2]
    };
    let (menu, _) = open_files(&folder("menu")).unwrap();
    let before = wide(Package::load(menu, Vec::new()).unwrap());
    let after = wide(load(own, style, "text.font = \"code\"").unwrap());
    assert!(after > before, "Hack is wider: {after}, {before}");
    for (bytes, style, node, wanted) in [
        (
            &b"no font"[..],
            "{}",
            "",
            "can't be read as a TrueType font",
        ),
        (
            own,
            "{\"fonts\": {\"code\": \"other.ttf\"}}",
            "",
            "`fonts.code` is a file",
        ),
        (own, style, "text.font = \"big\"", "there is no font `big`"),
    ] {
        let found = load(bytes, style, node).unwrap_err();
        let found: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert!(found.iter().any(|f| f.contains(wanted)), "{found:?}");
    }
}

/// On a narrow screen the cells of a row get narrower, and what still has no room isn't there.
#[test]
fn a_row_fits_a_narrow_screen() {
    let row = "[box]\nat = \"bottom\"\nform = \"row\"\ngap = 10\n\
        [child.bar]\nbox.form = \"grid\"\nbox.columns = 4\nbox.gap = 10\nbox.size = [430, 60]\n\
        [child.bar.child.a]\nbutton.sends = \"start\"\nbox.size = [1, 1]\ntext.text = \"a\"\n\
        [child.bar.child.b]\nbutton.sends = \"start\"\nbox.size = [1, 1]\ntext.text = \"b\"\n\
        [child.side]\nbutton.sends = \"start\"\nbox.size = [90, 40]\ntext.text = \"side\"\n";
    let mut menu = Menu::new(|texts| {
        texts.insert("screen/app.toml".into(), row.into());
    });
    let mut at = |wide: f32| {
        menu.session.step();
        menu.session.lay([wide, 600.0]);
        let places = menu.session.screen().places();
        let of = |name: &str| {
            places
                .iter()
                .find(|(own, _)| own == name)
                .map(|(_, at)| *at)
        };
        for name in ["a", "b", "side"] {
            if let Some([x, _, w, _]) = of(name) {
                assert!(
                    x >= -0.5 && x + w <= wide + 0.5,
                    "{name} on {wide}: {x} {w}"
                );
            }
        }
        (of("a").unwrap()[2], of("side").map(|at| at[2]))
    };
    assert_eq!(at(800.0), (100.0, Some(90.0)));
    let (cell, side) = at(390.0);
    assert!((32.0..100.0).contains(&cell), "{cell}");
    assert_eq!(side, Some(90.0));
    assert_eq!(at(220.0).1, None);
}

/// So many beside each other, all of the same size, whatever is in them.
#[test]
fn a_grid_has_cells_of_one_size() {
    let mut grid = String::from(
        "[box]\nat = \"top-left\"\nform = \"grid\"\ncolumns = 3\ngap = 10\nsize = [320, 210]\n",
    );
    for i in 0..5 {
        grid += &format!(
            "[child.c{i}]\nbutton.sends = \"start\"\nbox.size = [1, 1]\ntext.text = \"cell {}\"\n",
            "x".repeat(i)
        );
    }
    let mut menu = Menu::new(|texts| {
        texts.insert("screen/app.toml".into(), grid.clone());
    });
    let places = menu.session.screen().places();
    let cell = |i: usize| {
        let words = format!("cell {}", "x".repeat(i));
        let place = places.iter().find(|(own, _)| own.trim() == words.trim());
        place.unwrap_or_else(|| panic!("no {words}: {places:?}")).1
    };
    let first = cell(0);
    for i in 0..5 {
        let (x, y) = ((i % 3) as f32 * 110.0, (i / 3) as f32 * 110.0);
        assert_eq!(
            cell(i),
            [first[0] + x, first[1] + y, 100.0, 100.0],
            "cell {i}"
        );
    }
    // Square ones are as large as fit: by the width, or by the height if there is less of that.
    for (size, side) in [("[320, 0]", 100.0), ("[320, 130]", 60.0)] {
        let square = grid.replace(
            "size = [320, 210]",
            &format!("size = {size}\nsquare = true"),
        );
        let mut menu = Menu::new(|texts| {
            texts.insert("screen/app.toml".into(), square.clone());
        });
        let places = menu.session.screen().places();
        let [x, y, w, h] = places.iter().find(|(own, _)| own == "cell xxxx").unwrap().1;
        assert_eq!([w, h], [side, side], "{size}");
        assert_eq!([x - first[0], y - first[1]], [side + 10.0, side + 10.0]);
    }
}

/// What is dragged tells onto what, and a short press still chooses.
#[test]
fn a_button_is_dragged_onto_another() {
    let screen = "[script]\nfile = \"scripts/app.koto\"\n[box]\nat = \"top-left\"\nform = \"grid\"\ncolumns = 3\nsize = [330, 100]\n\
        [child.a]\nbutton.sends = \"press\"\nbutton.drops = \"move\"\nbox.size = [1, 1]\ntext.text = \"apple\"\n\
        [child.b]\nbutton.drops = \"move\"\nbox.size = [1, 1]\ntext.text = \"basket\"\n\
        [child.c]\nbutton.sends = \"press\"\nbox.size = [1, 1]\ntext.text = \"wall\"\n";
    let script = "export on_move = |me, msg|\n  me.set 'heard', msg.node.get('node.name') + ' onto ' + msg.onto.get('node.name')\n\
        export on_press = |me, msg|\n  me.set 'heard', 'pressed ' + msg.node.get('node.name')\n";
    for touch in [false, true] {
        let mut menu = Menu::new(|texts| {
            texts.insert("screen/app.toml".into(), screen.into());
            texts.insert("scripts/app.koto".into(), script.into());
        });
        let root = |menu: &Menu| menu.session.app().unwrap().tree().root().unwrap();
        let heard = |menu: &Menu| menu.of_node(root(menu), "heard");
        let [apple, basket, wall] = ["apple", "basket", "wall"].map(|words| menu.at(words));
        let mut drag = |from, to| {
            menu.session.point(from, Point::Down, touch);
            menu.steps(1);
            menu.session.point(to, Point::Move, touch);
            menu.steps(1);
            menu.session.point(to, Point::Up, touch);
            menu.steps(2);
            heard(&menu)
        };
        // Onto what takes nothing, and beside all.
        assert_eq!(drag(apple, wall), None);
        assert_eq!(drag(apple, [800.0, 500.0]), None);
        assert_eq!(drag(wall, basket), None);
        assert_eq!(drag(apple, basket), Some("a onto b".into()));
        assert_eq!(drag(apple, apple), Some("pressed a".into()));
    }
}

/// A mark is at its place on a map, however large that is, and may stand over the edge.
#[test]
fn a_mark_has_its_middle_at_a_share_of_a_stack() {
    let chart = "
[box]
at = 'top-left'
form = 'stack'
size = [400, 200]
[child.there]
box.middle = [0.25, 0.5]
box.size = [40, 20]
button.sends = 'start'
button.says = 'there'
[child.edge]
box.middle = [1, 0]
box.size = [40, 20]
button.sends = 'start'
button.says = 'edge'
";
    let mut menu = Menu::new(|texts| {
        texts.insert("screen/app.toml".into(), chart.into());
    });
    let places = menu.session.screen().places();
    let at = |name: &str| {
        let found = places.iter().find(|(own, _)| own.trim() == name);
        found.unwrap_or_else(|| panic!("no {name}: {places:?}")).1
    };
    let ([x, y, w, h], edge) = (at("there"), at("edge"));
    assert_eq!([w, h], [40.0, 20.0]);
    assert_eq!([edge[0] - x, edge[1] - y], [300.0, -100.0]);
}

/// The picture of a map is as large as fits, and marks keep to it, not to the room beside it.
#[test]
fn marks_keep_to_the_picture_of_a_map() {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 2, 2);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[90; 12]).unwrap();
    }
    let chart = "
[box]
at = 'top-left'
form = 'stack'
size = [400, 200]
[picture]
file = 'land.png'
[child.start]
box.middle = [0, 0]
box.size = [20, 20]
button.sends = 'start'
button.says = 'start'
[properties]
corner = [1, 1]
[child.end]
bind.'box.middle' = 'corner'
box.size = [20, 20]
button.sends = 'start'
button.says = 'end'
";
    let (mut app, kits) = open_files(&folder("menu")).unwrap();
    app.texts.insert("screen/app.toml".into(), chart.into());
    let app = app.with_bytes([("screen/land.png".to_owned(), png)]);
    let package = Package::load(app.unwrap(), kits).unwrap();
    let mut menu = Menu::of(Session::alone(App::start(package, 7).unwrap()));
    let places = menu.session.screen().places();
    let at = |name: &str| places.iter().find(|(own, _)| own.trim() == name).unwrap().1;
    let (start, end) = (at("start"), at("end"));
    assert_eq!([end[0] - start[0], end[1] - start[1]], [200.0, 200.0]);
}

/// A sign says its words, a face follows a property, and what asks for all of the height gets what
/// the others leave.
#[test]
fn a_window_has_a_head_with_signs_and_the_rest_below() {
    let window = "
[box]
size = [400, 300]
pad = 20
gap = 10
face = 'glass'
[child.head]
box.form = 'stack'
box.size = [1, 30]
[child.head.child.shut]
box.at = 'right'
box.size = [30, 30]
box.face = 'raised'
button.sends = 'choose'
button.says = 'Close'
picture.icon = 'close'
[child.rest]
box.size = [1, 1]
bind.'box.face' = 'how'
bind.'picture.icon' = 'sign'
button.sends = 'choose'
button.says = 'Rest'
";
    let script = "
export on_start = |me, msg|
  me.make 'window', {name: 'window'}
export on_choose = |me, msg|
  me.set 'sign', 'nothing of the kind'
  me.set 'how', 'sunk'
";
    let nodes = "script.file = 'scripts/app.koto'\n[properties]\nhow = 'raised'\nsign = 'bag'\n";
    let files = crate::helpers::changed(
        "yard",
        &[
            ("nodes/app.toml", nodes),
            ("screen/window.toml", window),
            ("scripts/app.koto", script),
        ],
    );
    let package = Package::load(files, vec![]).unwrap_or_else(|f| panic!("{f:?}"));
    let app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    let mut menu = Menu::of(Session::alone(app));
    let places = menu.session.screen().places();
    let high = |words: &str| {
        let found = places.iter().find(|(w, _)| w == words);
        found.unwrap_or_else(|| panic!("{places:?}")).1
    };
    let (head, rest) = (high("Close"), high("Rest"));
    // 300 without two edges, the head and the gap.
    assert_eq!((head[3], rest[3]), (30.0, 220.0), "{places:?}");
    let of_rest = |menu: &Menu, name: &str| menu.of_node(menu.find("rest"), name);
    assert_eq!(of_rest(&menu, "box.face"), Some("raised".into()));
    assert_eq!(of_rest(&menu, "picture.icon"), Some("bag".into()));
    menu.click("Close", false);
    menu.steps(2);
    assert_eq!(of_rest(&menu, "box.face"), Some("sunk".into()));
    assert_eq!(of_rest(&menu, "picture.icon"), None);
    assert_eq!(menu.log(), Vec::<String>::new());
}

#[test]
fn a_panel_is_where_the_page_has_a_place_for_it() {
    let bag = "
node.shown = false
panel.title = 'Bag'
panel.sends = 'bag'
panel.page = 'sack'
[box]
at = 'middle'
form = 'column'
size = [300, 300]
face = 'glass'
[child.close]
panel.head = true
box.size = [0, 30]
button.sends = 'shut'
text.text = 'Close'
[child.rest]
box.size = [1, 1]
button.sends = 'rest'
text.text = 'Rest'
";
    let script = "
export on_start = |me, msg|
  me.make 'bag', {name: 'bag', 'node.for': 1}
  me.make 'bag', {name: 'of another', 'node.for': 2}
export on_bag = |me, msg|
  msg.node.set 'node.shown', msg.open
export on_rest = |me, msg|
  me.add 'rested', 1
";
    let nodes = "script.file = 'scripts/app.koto'\n[properties]\nrested = 0\n";
    let files = crate::helpers::changed(
        "yard",
        &[
            ("nodes/app.toml", nodes),
            ("screen/bag.toml", bag),
            ("scripts/app.koto", script),
        ],
    );
    let package = Package::load(files, vec![]).unwrap_or_else(|f| panic!("{f:?}"));
    let app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    let mut menu = Menu::of(Session::alone(app));
    let first = menu.session.first();
    let all = menu.session.panels();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!((all[0].title.as_str(), all[0].shown), ("Bag", false));
    let node = all[0].node;
    // A page can show something of its own there, from what the node has.
    assert_eq!(all[0].page.as_deref(), Some("sack"));
    let app = menu.session.app().unwrap();
    assert_eq!(app.property(node, "panel.sends"), Some("bag".into()));
    assert_eq!(app.property(node, "nothing"), None);
    let turn = |menu: &mut Menu, open| {
        menu.session.screen().turn(first, node, open);
        // What is done with the mouse next is told together with it.
        menu.session.point([1.0, 1.0], Point::Move, false);
        menu.steps(2);
    };
    turn(&mut menu, true);
    assert!(menu.session.panels()[0].shown);
    let words = |menu: &mut Menu| -> Vec<String> {
        let all = menu.session.screen().places();
        all.into_iter().map(|(words, _)| words).collect()
    };
    // Where the app has it, with its head.
    assert_eq!(words(&mut menu), ["Close", "Rest"]);
    let dock = [600.0, 40.0, 200.0, 500.0];
    menu.session.screen().dock(&[(node, Some(dock))]);
    menu.steps(1);
    assert_eq!(menu.session.screen().places(), [("Rest".into(), dock)]);
    menu.click("Rest", false);
    assert_eq!(menu.get("rested"), 1.into());
    // While people play it is only looked at, and nobody has the focus.
    menu.session.screen().rest(true);
    menu.steps(1);
    assert_eq!(menu.session.screen().places(), [("Rest".into(), dock)]);
    assert!(!menu.session.screen().has(first));
    menu.click("Rest", false);
    assert_eq!(menu.get("rested"), 2.into());
    assert!(!menu.session.screen().has(first));
    // Without tabs of the app the keys are for what it has open, whatever the page shows beside it.
    menu.session.screen().dock(&[]);
    menu.steps(1);
    menu.click("Rest", false);
    assert!(menu.session.screen().has(first));
    menu.session.screen().dock(&[(node, Some(dock))]);
    menu.session.screen().rest(false);
    menu.steps(1);
    // With an open tab it is there before the app says so.
    turn(&mut menu, false);
    assert!(!menu.session.panels()[0].shown);
    menu.steps(1);
    assert_eq!(menu.session.screen().places(), [("Rest".into(), dock)]);
    turn(&mut menu, true);
    // Behind another tab.
    menu.session.screen().dock(&[(node, None)]);
    menu.steps(1);
    assert_eq!(words(&mut menu), Vec::<String>::new());
    assert!(menu.session.panels()[0].shown);
    turn(&mut menu, false);
    assert!(!menu.session.panels()[0].shown);
    assert_eq!(menu.log(), Vec::<String>::new());
}
