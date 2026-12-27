//! Hands on the editor: a mouse and keys, without a window.

use std::path::Path;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use glam::DVec3;
use lohko_app::{App, Brick, Gaze, open_folder};

use crate::{
    editor::{Editor, Errand, Lower, Mask, Question, Sculpt, Tab, Tool},
    shapes::{Form, Style, Voxel},
    view::Mode,
};

const SCREEN: egui::Vec2 = vec2(1600.0, 900.0);
/// Where the test builds, in voxels: high in the air, so that nothing is near.
const HIGH: i32 = 4096;

struct Hand {
    ctx: egui::Context,
    app: App,
    editor: Editor,
    time: f64,
    at: Pos2,
    with: Modifiers,
    errands: Vec<Errand>,
}

impl Hand {
    /// Above a floor of 16 by 16 blocks of a metre, looking down at its middle.
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../app/tests/apps")
            .join(name);
        let mut app = App::start(open_folder(&folder).unwrap(), 1).unwrap();
        let mut editor = Editor::new(&app, None, None);
        let ctx = egui::Context::default();
        Editor::set_style(&ctx);
        let layer = editor.active().unwrap().clone();
        let (level, number) = editor.held(&app, 5).unwrap();
        let wide = 1 << level;
        let floor = (0..256).map(|i| Brick {
            level,
            at: [(i % 16 - 8) * wide, HIGH - wide, (i / 16 - 8) * wide],
            number,
        });
        app.write(layer.id, &floor.collect::<Vec<_>>()).unwrap();
        editor.level = level;
        let side = f64::from(wide) / 32.0;
        let frame = app.place(layer.id);
        let to = |at: DVec3| DVec3::from(frame.put(at.to_array()));
        let middle = to(DVec3::new(0.0, f64::from(HIGH) / 32.0, 0.0));
        editor.fresh = None;
        editor.camera.gaze = Gaze {
            at: (middle + DVec3::new(0.0, 9.0, 9.0) * side).to_array(),
            yaw: 0.0,
            pitch: -std::f64::consts::FRAC_PI_4,
            fov: 1.0,
            near: 0.05,
            far: 1000.0,
            lit: false,
        };
        let mut hand = Self {
            ctx,
            app,
            editor,
            time: 0.0,
            at: pos2(700.0, 450.0),
            with: Modifiers::NONE,
            errands: Vec::new(),
        };
        hand.frame(Vec::new());
        hand.go(hand.at);
        hand
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            time: Some(self.time),
            modifiers: self.with,
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut errands = Vec::new();
        let _ = self.ctx.run(input, |ctx| {
            errands.extend(self.editor.show(ctx, &mut self.app))
        });
        self.errands.extend(errands);
    }

    fn go(&mut self, to: Pos2) {
        self.at = to;
        self.frame(vec![Event::PointerMoved(to)]);
        // What is found in one picture is used in the next.
        self.frame(Vec::new());
    }

    fn press(&mut self, button: PointerButton, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: self.at,
            button,
            pressed,
            modifiers: self.with,
        }]);
    }

    fn click(&mut self, at: Pos2) {
        self.go(at);
        self.press(PointerButton::Primary, true);
        self.press(PointerButton::Primary, false);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.go(from);
        self.press(PointerButton::Primary, true);
        for i in 1..=20 {
            self.go(from + (to - from) * i as f32 / 20.0);
        }
        self.press(PointerButton::Primary, false);
    }

    fn key_with(&mut self, key: Key, with: Modifiers) {
        self.with = with;
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: with,
            }]);
        }
        self.with = Modifiers::NONE;
        self.frame(Vec::new());
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::NONE);
    }

    fn ctrl(&mut self, key: Key) {
        self.key_with(key, Modifiers::COMMAND | Modifiers::CTRL);
    }

    /// Where the middle of the top of a cell of the floor is on the screen.
    fn on(&self, x: i32, z: i32) -> Pos2 {
        self.over([x, 0, z])
    }

    /// The middle of the lower side of a cell, counted in cells from the middle of the floor.
    fn over(&self, [x, y, z]: Voxel) -> Pos2 {
        let wide = f64::from(1 << self.editor.level) / 32.0;
        let at = [
            (f64::from(x) + 0.5) * wide,
            f64::from(HIGH) / 32.0 + f64::from(y) * wide,
            (f64::from(z) + 0.5) * wide,
        ];
        let frame = self.editor.frame(&self.app);
        self.editor.lens.unwrap().at(frame.put(at).into()).unwrap()
    }

    /// What was built on the floor, in cells from its middle.
    fn built(&self) -> Vec<Voxel> {
        let layer = self.editor.layer.unwrap();
        let far = 1 << 14;
        let bounds = [[-far, HIGH, -far], [far, HIGH + far, far]];
        let all = self.app.bricks(layer, bounds, 1_000_000).unwrap();
        let level = self.editor.level;
        all.iter()
            .map(|b| {
                [
                    b.at[0] >> level,
                    (b.at[1] - HIGH) >> level,
                    b.at[2] >> level,
                ]
            })
            .collect()
    }

    fn floor(&self) -> usize {
        let layer = self.editor.layer.unwrap();
        let bounds = [[-1024, HIGH - 1024, -1024], [1024, HIGH, 1024]];
        self.app.bricks(layer, bounds, 1_000_000).unwrap().len()
    }
}

#[test]
fn a_click_draws_and_goes_back() {
    let mut hand = Hand::new("garden");
    let at = hand.on(1, 1);
    hand.click(at);
    assert_eq!(hand.built(), [[1, 0, 1]]);
    assert!(hand.editor.changed());
    hand.ctrl(Key::Z);
    assert_eq!(hand.built(), Vec::<Voxel>::new());
    hand.key_with(
        Key::Z,
        Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT,
    );
    assert_eq!(hand.built(), [[1, 0, 1]]);
}

#[test]
fn a_stroke_stays_on_its_plane_and_is_one_step() {
    let mut hand = Hand::new("garden");
    let (from, to) = (hand.on(-3, 0), hand.on(3, 0));
    hand.drag(from, to);
    let built = hand.built();
    assert_eq!(built.len(), 7, "{built:?}");
    assert!(built.iter().all(|at| at[1] == 0 && at[2] == 0), "{built:?}");
    assert_eq!(hand.editor.history.entries.len(), 1);
    // Taken away the same way, the floor below stays.
    hand.key(Key::Num5);
    let (from, to) = (hand.over([-3, 1, 0]), hand.over([3, 1, 0]));
    hand.drag(from, to);
    assert_eq!(hand.built(), Vec::<Voxel>::new());
    assert_eq!(hand.floor(), 256);
    hand.ctrl(Key::Z);
    hand.ctrl(Key::Z);
    assert!(!hand.editor.changed() || hand.editor.history.at == 0);
}

#[test]
fn shapes_are_dragged_and_raised() {
    let mut hand = Hand::new("garden");
    hand.key(Key::Num7);
    hand.editor.style = Style::Hollow;
    let (from, to) = (hand.on(-2, -2), hand.on(2, 2));
    hand.drag(from, to);
    // Up by three cells from where the height began.
    let up = hand.over([2, 3, 2]) - hand.over([2, 0, 2]);
    hand.go(to);
    hand.click(to + up);
    let built = hand.built();
    assert_eq!(built.len(), 5 * 5 * 4 - 3 * 3 * 2, "{built:?}");
    hand.ctrl(Key::Z);
    assert!(hand.built().is_empty());
    // Enter does as a click.
    hand.editor.form = Form::Ball;
    hand.drag(from, to);
    hand.key(Key::Enter);
    assert!(!hand.built().is_empty());
}

#[test]
fn what_is_selected_is_copied_moved_and_scaled() {
    let mut hand = Hand::new("garden");
    for (x, z) in [(-4, 0), (-3, 0), (-3, 1)] {
        let at = hand.on(x, z);
        hand.click(at);
    }
    let mut three = hand.built();
    three.sort_unstable();
    assert_eq!(three.len(), 3, "{three:?}");

    // The wand takes what is connected: it stands on the floor, which is of the same block.
    hand.key(Key::Num1);
    let level = hand.editor.level;
    let layer = hand.editor.layer.unwrap();
    let wide = 1 << level;
    let bounds = [[-4 * wide, HIGH, 0], [-2 * wide, HIGH + wide, 2 * wide]];
    let region = crate::select::Region::Box(bounds);
    hand.editor
        .select(Some(crate::select::Selection::new(layer, region)));
    hand.frame(Vec::new());
    assert_eq!(hand.editor.stats.count, 3);

    hand.ctrl(Key::C);
    hand.ctrl(Key::V);
    let at = hand.on(3, 3);
    hand.go(at);
    let ghost = hand.editor.float.as_ref().unwrap();
    assert_eq!(ghost.at[1], HIGH);
    assert!(ghost.hangs);
    hand.click(at);
    assert_eq!(hand.built().len(), 3, "it hangs still");
    hand.key(Key::Enter);
    assert_eq!(hand.built().len(), 6);

    // Twice as large it has eight times the blocks, and Esc brings back what was there.
    let size = hand.editor.selection.as_ref().unwrap().bounds();
    hand.editor.scale_by(&mut hand.app, 2.0);
    assert_eq!(hand.built().len(), 3);
    assert_eq!(hand.editor.float.as_ref().unwrap().clip.bricks.len(), 24);
    hand.key(Key::Escape);
    assert_eq!(hand.built().len(), 6);

    // The arrow along x takes it with it.
    hand.key(Key::Num3);
    let old = hand.built();
    let middle: [f64; 3] = std::array::from_fn(|a| f64::from(size[0][a] + size[1][a]) / 64.0);
    let lens = hand.editor.lens.unwrap();
    let frame = hand.editor.frame(&hand.app);
    let middle = DVec3::from(frame.put(middle));
    let from = lens
        .at(middle + DVec3::X * lens.point(middle) * 45.0)
        .unwrap();
    let side = f64::from(wide) / 32.0;
    let by = lens.at(middle + DVec3::X * 2.0 * side).unwrap() - lens.at(middle).unwrap();
    hand.drag(from, from + by);
    hand.key(Key::Enter);
    let new = hand.built();
    let moved = old.iter().filter(|at| !new.contains(at)).count();
    assert_eq!((new.len(), moved), (6, 3), "{old:?} {new:?}");
    let steps = hand.editor.history.entries.len();
    hand.ctrl(Key::Z);
    assert_eq!(hand.built(), old, "one step of {steps}");

    hand.key(Key::Num1);
    hand.ctrl(Key::X);
    hand.ctrl(Key::Z);
    assert_eq!(hand.built(), old);
}

#[test]
fn a_box_is_selected_with_the_mouse() {
    let mut hand = Hand::new("garden");
    hand.key(Key::Num1);
    let (from, to) = (hand.on(-2, -1), hand.on(2, 1));
    hand.drag(from, to);
    let wide = 1 << hand.editor.level;
    hand.frame(Vec::new());
    let bounds = hand.editor.selection.as_ref().unwrap().bounds();
    assert_eq!(
        bounds,
        [[-2 * wide, HIGH - wide, -wide], [3 * wide, HIGH, 2 * wide]]
    );
    assert_eq!(hand.editor.stats.count, 15);
    hand.key(Key::Delete);
    assert_eq!(hand.floor(), 256 - 15);
    hand.ctrl(Key::F);
    assert_eq!(hand.floor(), 256);
    // Only holes are filled with the mask, and nothing out of the selection.
    hand.editor.mask = Mask::Empty;
    hand.ctrl(Key::F);
    assert_eq!(hand.editor.history.entries.len(), 2);
}

#[test]
fn mirrors_build_the_other_side() {
    let mut hand = Hand::new("garden");
    hand.editor.mirror = [true, false, true];
    hand.editor.centre = [0; 3];
    let at = hand.on(2, 1);
    hand.click(at);
    let mut built = hand.built();
    built.sort_unstable();
    assert_eq!(built, [[-3, 0, -2], [-3, 0, 1], [2, 0, -2], [2, 0, 1]]);
}

#[test]
fn sculpting_goes_up_and_down() {
    let mut hand = Hand::new("garden");
    hand.key(Key::Num9);
    hand.editor.radius = 1;
    let at = hand.on(0, 0);
    hand.click(at);
    let up = hand.built();
    assert!(up.len() >= 5 && up.iter().all(|at| at[1] == 0), "{up:?}");
    hand.editor.sculpt = Sculpt::Lower;
    let at = hand.over([0, 1, 0]);
    hand.click(at);
    assert!(hand.built().is_empty());
    assert_eq!(hand.floor(), 256);
}

#[test]
fn the_circle_opens_and_does_what_is_clicked() {
    let mut hand = Hand::new("garden");
    let at = hand.on(0, 0);
    hand.go(at);
    hand.press(PointerButton::Secondary, true);
    hand.press(PointerButton::Secondary, false);
    assert!(hand.editor.radial.is_some());
    hand.frame(Vec::new());
    // At the right: paint, erase below it.
    hand.click(at + vec2(65.0, 0.0));
    assert!(hand.editor.radial.is_none());
    assert_eq!(hand.editor.tool, Tool::Paint);
    assert!(hand.built().is_empty() && hand.floor() == 256);

    hand.go(at);
    hand.press(PointerButton::Secondary, true);
    hand.press(PointerButton::Secondary, false);
    hand.frame(Vec::new());
    hand.click(at);
    assert!(hand.editor.radial.is_none());
    // Dragged, the button looks around.
    let yaw = hand.editor.gaze().yaw;
    hand.go(at);
    hand.press(PointerButton::Secondary, true);
    hand.go(at + vec2(80.0, 0.0));
    assert!(hand.editor.looks_around());
    hand.press(PointerButton::Secondary, false);
    assert!(hand.editor.radial.is_none());
    assert!(hand.editor.gaze().yaw < yaw - 0.1);
}

#[test]
fn it_builds_from_words() {
    let mut hand = Hand::new("garden");
    hand.key(Key::T);
    assert!(hand.editor.talk.open);
    hand.frame(vec![Event::Text("A hut 1".into())]);
    assert_eq!(
        hand.editor.talk.text, "A hut 1",
        "digits are no tools while one writes"
    );
    assert_eq!(hand.editor.tool, Tool::Draw);
    hand.key(Key::Enter);
    let Some(Errand::Ask { about, talk }) = hand.errands.pop() else {
        panic!("it asks nobody");
    };
    let block = hand.editor.chosen.id.clone();
    assert!(about.contains(&format!("`{block}`")), "{about}");
    assert_eq!(talk, [(false, "A hut 1".to_owned())]);

    hand.editor
        .answered(&mut hand.app, Err("nobody is there".into()));
    assert_eq!(hand.editor.talk.error.as_deref(), Some("nobody is there"));
    assert_eq!(hand.editor.talk.text, "A hut 1");
    hand.editor.ask();
    let answer = format!(
        r#"Here it is: {{"name": "Hut", "parts": [
            {{"shape": "box", "from": [0, 0, 0], "to": [4, 3, 4], "block": "{block}", "style": "hollow"}},
            {{"shape": "box", "from": [2, 1, 4], "to": [2, 2, 4], "block": "empty"}},
            {{"shape": "box", "from": [0, 0, 0], "to": [4, 3, 4], "block": "no such thing"}}]}}"#
    );
    hand.editor.answered(&mut hand.app, Ok(answer));
    let float = hand.editor.float.as_ref().unwrap();
    assert_eq!(float.name, "Hut");
    assert_eq!(float.clip.bricks.len(), 5 * 5 * 4 - 3 * 3 * 2 - 2);
    hand.key(Key::Escape);
    hand.frame(Vec::new());
}

#[test]
fn every_panel_can_be_shown() {
    for name in ["garden", "masonry", "quarry"] {
        let mut hand = Hand::new(name);
        for tool in Tool::ALL {
            hand.editor.set_tool(&mut hand.app, tool.0);
            hand.frame(Vec::new());
        }
        for (tab, lower) in [
            (Tab::Palette, Lower::Selection),
            (Tab::Library, Lower::Scene),
            (Tab::Things, Lower::History),
        ] {
            (hand.editor.tab, hand.editor.lower) = (tab, lower);
            hand.editor.thing = hand.app.tree().ids().nth(1);
            hand.frame(Vec::new());
        }
        for mode in Mode::ALL {
            hand.editor.set_mode(mode.0);
            hand.frame(Vec::new());
        }
        for question in [
            Question::SaveAs,
            Question::Open,
            Question::Structure,
            Question::Lose(Errand::Quit),
        ] {
            hand.editor.asks = Some(question);
            hand.frame(Vec::new());
            hand.key(Key::Escape);
            assert_eq!(hand.editor.asks, None);
        }
        hand.key(Key::F1);
        hand.key(Key::H);
        assert!(hand.editor.hidden);
        assert_eq!(hand.errands, []);
    }
}

#[test]
fn someone_can_walk_there() {
    let mut hand = Hand::new("garden");
    let ahead = hand.editor.camera.middle();
    let high = hand.editor.gaze().at[1];
    hand.editor.camera.gaze.at = [ahead.x, high, ahead.z + 3.0];
    hand.editor.set_mode(Mode::Walk);
    for _ in 0..240 {
        hand.frame(Vec::new());
    }
    let frame = hand.editor.frame(&hand.app);
    let y = frame.seen(hand.editor.gaze().at)[1] * 32.0 - f64::from(HIGH);
    assert!((y / 32.0 - 1.62).abs() < 0.03, "{y}");
}
