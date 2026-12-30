//! What the specification promises of worlds with people on several machines.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use lohko_app::{
    Act, Answer, App, Block, Done, Door, Edit, Errand, Files, Guest, Hearing, Here, Id, Line,
    MOST_EDIT_BRICKS, MOST_EDIT_CUBES, MOST_EDIT_THINGS, Package, Planted, Seats, Session, Value,
    Wish, open_files, read_link,
};
use lohko_sound::{Live, Sound};

use crate::helpers::folder;

const CODE: &str = "come-in";

struct Far {
    link: Option<u32>,
    session: Session,
}

/// A host and guests, with nothing between them that could be slow.
struct World {
    host: Session,
    guests: Vec<Far>,
    links: u32,
    bytes: usize,
}

fn open(name: &str, edit: impl Fn(&mut std::collections::BTreeMap<String, String>)) -> World {
    let (mut app, kits) = open_files(&folder(name)).unwrap();
    edit(&mut app.texts);
    let package = Package::load(app.clone(), kits.clone()).unwrap_or_else(|f| panic!("{f:?}"));
    let own = App::start(package, 7).unwrap_or_else(|f| panic!("{f:?}"));
    let host = Session::host(own, (app, kits), CODE).unwrap();
    World {
        host,
        guests: Vec::new(),
        links: 0,
        bytes: 0,
    }
}

fn plaza() -> World {
    open("plaza", |_| {})
}

impl World {
    fn guest(&mut self, name: &str) -> usize {
        let guest = Guest::new(CODE, name, &format!("{name}-0123456789abcdef"));
        self.guests.push(Far {
            link: None,
            session: Session::guest(guest),
        });
        let at = self.guests.len() - 1;
        self.connect(at);
        self.guests[at].session.sit("keys", "Keyboard");
        self.steps(4);
        at
    }

    fn connect(&mut self, at: usize) {
        self.links += 1;
        let (host, _) = self.host.as_host().unwrap();
        assert!(host.came(self.links));
        let far = &mut self.guests[at];
        far.link = Some(self.links);
        far.session.as_guest().unwrap().connected();
    }

    fn cut(&mut self, at: usize) {
        let link = self.guests[at].link.take().unwrap();
        let (host, app) = self.host.as_host().unwrap();
        host.left(app, link);
    }

    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            for far in &mut self.guests {
                let all = far.session.as_guest().unwrap().take_out();
                let Some(link) = far.link else { continue };
                let (host, app) = self.host.as_host().unwrap();
                for bytes in all {
                    host.hear(app, link, &bytes).unwrap();
                }
            }
            self.host.step();
            let (host, _) = self.host.as_host().unwrap();
            for (link, bytes) in host.take_out() {
                self.bytes += bytes.len();
                if let Some(far) = self.guests.iter_mut().find(|f| f.link == Some(link)) {
                    far.session.as_guest().unwrap().hear(&bytes).unwrap();
                }
            }
            for far in &mut self.guests {
                far.session.step();
            }
        }
        assert_eq!(self.app().take_log(), Vec::<String>::new());
    }

    fn app(&mut self) -> &mut App {
        self.host.app_mut().unwrap()
    }

    /// Steps until the last packet has all, and then compares all trees.
    fn same(&mut self) {
        for _ in 0..3 {
            self.steps(1);
            let own = self.host.app().unwrap();
            let same = |f: &Far| {
                let app = f.session.app().unwrap();
                *app.tree() == *own.tree() && app.shown() == own.shown()
            };
            if self.guests.iter().filter(|f| f.link.is_some()).all(same) {
                return;
            }
        }
        panic!("a guest has another tree");
    }
}

fn place(app: &App, name: &str) -> [f64; 3] {
    let tree = app.tree();
    let id = tree.find(tree.root().unwrap(), name).unwrap();
    tree.get(id, "node.place").unwrap().three().unwrap()
}

/// Without cards, all have the same tree.
fn open_cards() -> World {
    open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        *script = script.replace("'node.for': msg.person, ", "");
    })
}

#[test]
fn all_see_what_one_does() {
    let mut world = open_cards();
    world.host.sit("keys", "Keyboard");
    let (ann, ben) = (world.guest("Ann"), world.guest("Ben"));
    world.same();
    let before = place(world.app(), "walker2");
    world.guests[ann].session.feel(1, "KeyD", 1.0);
    world.steps(60);
    world.guests[ann].session.feel(1, "KeyD", 0.0);
    world.same();
    let after = place(world.guests[ben].session.app().unwrap(), "walker2");
    let far = after[0] - before[0];
    assert!((2.8..3.2).contains(&far), "{far}");

    // And the host as well.
    world.host.feel(1, "KeyW", 1.0);
    world.steps(30);
    world.guests[ben].session.feel(1, "Space", 1.0);
    world.steps(2);
    world.same();
    let shown = world.guests[ann].session.app().unwrap().shown();
    assert_eq!(shown["blocks"]["crate"], 1);
    let walkers = shown["down"].as_array().unwrap();
    let names = walkers.iter().map(|w| &w["properties"]["called"]);
    let names: Vec<&str> = names.filter_map(|n| n.as_str()).collect();
    assert_eq!(names, ["", "Ann", "Ben"]);
}

#[test]
fn one_that_comes_late_or_back_has_the_same() {
    let mut world = open_cards();
    let ann = world.guest("Ann");
    world.guests[ann].session.feel(1, "KeyA", 1.0);
    world.guests[ann].session.feel(1, "Space", 1.0);
    world.steps(100);
    let ben = world.guest("Ben");
    world.same();

    // Ann is away for five seconds, and still holds the key when the connection is back.
    world.cut(ann);
    world.guests[ben].session.feel(1, "Space", 1.0);
    let before = place(world.app(), "walker1");
    world.steps(300);
    assert_eq!(place(world.app(), "walker1"), before, "it was let go");
    world.connect(ann);
    world.steps(20);
    world.same();
    assert_eq!(world.guests[ann].session.person_of(1), Some(1));
    assert!(place(world.app(), "walker1")[0] < before[0], "still held");

    // And then for too long.
    world.cut(ann);
    world.steps(620);
    let tree = world.app().tree();
    assert!(tree.find(tree.root().unwrap(), "walker1").is_none());
    drop(tree);
    world.connect(ann);
    world.steps(10);
    world.same();
}

#[test]
fn what_is_for_one_is_sent_to_nobody_else() {
    let mut world = plaza();
    world.host.sit("keys", "Keyboard");
    let (ann, ben) = (world.guest("Ann"), world.guest("Ben"));
    let cards = |world: &World, at: usize| {
        let app = world.guests[at].session.app().unwrap();
        let tree = app.tree();
        let cards = tree.ids().filter(|id| tree.kind(*id) == "card");
        cards
            .map(|id| tree.get(id, "node.for").cloned())
            .collect::<Vec<_>>()
    };
    assert_eq!(cards(&world, ann), [Some(Value::Int(2))]);
    assert_eq!(cards(&world, ben), [Some(Value::Int(3))]);
    world.guests[ann].session.feel(1, "KeyC", 1.0);
    world.steps(5);
    assert_eq!(cards(&world, ann), [None]);
    assert_eq!(cards(&world, ben), [None, Some(Value::Int(3))]);

    // Hidden again, from those who have seen it too.
    world.guests[ann].session.feel(1, "KeyC", 0.0);
    world.steps(2);
    world.guests[ann].session.feel(1, "KeyC", 1.0);
    world.steps(5);
    assert_eq!(cards(&world, ann), [Some(Value::Int(2))]);
    assert_eq!(cards(&world, ben), [Some(Value::Int(3))]);
}

#[test]
fn sounds_are_heard_by_all_once() {
    let mut world = plaza();
    let (ann, ben) = (world.guest("Ann"), world.guest("Ben"));
    world.guests[ann].session.feel(1, "KeyB", 1.0);
    let mut heard = [0, 0];
    let mut ears = [Hearing::default(), Hearing::default()];
    for _ in 0..12 {
        world.steps(1);
        for (at, ears) in [ann, ben].into_iter().zip(&mut ears) {
            let app = world.guests[at].session.app_mut().unwrap();
            heard[at] += ears.listen(app, None).shots.len();
        }
    }
    assert_eq!(heard, [1, 1]);
}

#[test]
fn a_guest_moves_on_smoothly() {
    let mut world = plaza();
    let ann = world.guest("Ann");
    world.guests[ann].session.feel(1, "KeyD", 1.0);
    world.steps(30);
    let at = |world: &World| {
        let session = &world.guests[ann].session;
        let app = session.app().unwrap();
        let tree = app.tree();
        let id = tree.find(tree.root().unwrap(), "walker1").unwrap();
        let things = app.things(session.between(0.0), 0.0);
        things.iter().find(|t| t.of == id).unwrap().pose.w_axis.x
    };
    let mut old = at(&world);
    for _ in 0..30 {
        world.steps(1);
        let new = at(&world);
        assert!((0.03..0.07).contains(&(new - old)), "{}", new - old);
        old = new;
    }
}

#[test]
fn time_rests_while_nobody_is_there() {
    let mut world = plaza();
    world.steps(1);
    assert!(!world.host.awake());
    let ann = world.guest("Ann");
    assert!(world.host.awake());
    let was = place(world.app(), "ball");
    world.steps(10);
    assert_ne!(place(world.app(), "ball"), was);
    world.cut(ann);
    world.steps(610);
    assert!(!world.host.awake());
}

#[test]
fn only_those_who_may_come_in() {
    let mut world = plaza();
    let mut say = |code: &str, name: &str| {
        let key = format!("{name}-0123456789abcdef");
        let mut guest = Guest::new(code, name, &key);
        guest.connected();
        world.links += 1;
        let (host, app) = world.host.as_host().unwrap();
        host.came(world.links);
        for bytes in guest.take_out() {
            if let Err(why) = host.hear(app, world.links, &bytes) {
                let out = host.take_out();
                let last = &out.last().unwrap().1;
                assert!(guest.hear(last).is_err());
                return why;
            }
        }
        String::new()
    };
    assert_eq!(say("wrong", "Eve"), "The invitation is not right.");
    for name in ["Ann", "Ben", "Cid", "Dan"] {
        assert_eq!(say(CODE, name), "");
    }
    assert_eq!(say(CODE, "Eli"), "The world is full.");

    // What makes no sense ends the connection, and nothing else.
    let (host, app) = world.host.as_host().unwrap();
    for bytes in [&[][..], &[0, 200, 1, 2], &[1, 9, 9, 9], &[0, 3, 0]] {
        assert!(host.came(99));
        assert!(host.hear(app, 99, bytes).is_err());
    }
}

#[test]
fn a_host_knows_what_people_say_of_themselves_and_who_only_visits() {
    let mut world = open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        let hears = "log 'join {msg.name} {msg.card} {msg.visitor}'";
        *script = script.replace(
            "on_join = |me, msg|
",
            &format!(
                "on_join = |me, msg|
  {hears}
"
            ),
        );
        script.push_str(
            "
export on_changed = |me, msg|
  one = people.here()[0]
  log 'changed {one.name} {one.card} {one.visitor} {msg.visitor}'
",
        );
    });
    let mut come = |card: &str, visitor: bool| {
        let mut guest = Guest::new(CODE, "Ann", "Ann-0123456789abcdef");
        guest.introduce("Ann", card);
        guest.connected();
        world.links += 1;
        let (host, app) = world.host.as_host().unwrap();
        host.came(world.links);
        if visitor {
            host.visits(world.links);
        }
        let all = guest.take_out();
        let done = all.iter().try_for_each(|b| host.hear(app, world.links, b));
        world.host.step();
        done.map(|()| world.host.app_mut().unwrap().take_log())
    };
    assert_eq!(come("red", true).unwrap(), ["join Ann red true"]);
    // The same person comes back, first as before and then signed in.
    assert_eq!(come("red", true).unwrap(), [""; 0]);
    let changed = ["changed Ann blue false false"];
    assert_eq!(come("blue", false).unwrap(), changed);
    let long = "x".repeat(300);
    assert!(come(&long, false).unwrap_err().contains("too long"));
}

#[test]
fn one_can_be_called_something_else_in_the_middle_of_it() {
    let mut world = open("plaza", |texts| {
        texts.get_mut("scripts/app.koto").unwrap().push_str(
            "
export on_changed = |me, msg|
  names = people.here().each(|p| '{p.name} {p.card}').to_tuple()
  me.set 'said', '{msg.person} {msg.name} {msg.card} of {names}'
  me.add 'times', 1
",
        );
    });
    let said = |world: &mut World| {
        let tree = world.app().tree();
        let said = tree.get(tree.root().unwrap(), "said");
        said.and_then(Value::text).unwrap_or_default().to_owned()
    };
    let ann = world.guest("Ann");
    // Nothing is new, so nothing is told.
    world.guests[ann].session.introduce("Ann", "");
    world.steps(2);
    assert_eq!(said(&mut world), "");
    world.guests[ann].session.introduce("Aada", "blue");
    world.steps(2);
    let now = said(&mut world);
    assert!(now.contains("Aada blue of ('Aada blue')"), "{now}");
    // It stays with the next connection, and is not told again.
    world.cut(ann);
    world.connect(ann);
    world.steps(4);
    let tree = world.app().tree();
    let times = tree.get(tree.root().unwrap(), "times").cloned();
    assert_eq!(times, Some(Value::Int(1)));
    drop(tree);
    // Whoever is at the machine that runs it is told of, too.
    world.host.sit("keys", "Keyboard");
    world.steps(2);
    world.host.introduce("Ben", "red");
    world.steps(2);
    let now = said(&mut world);
    assert!(now.contains("Ben red of"), "{now}");
    let far = &mut world.guests[ann].session;
    far.introduce(&"x".repeat(300), "");
    let bytes = far.as_guest().unwrap().take_out();
    let (host, app) = world.host.as_host().unwrap();
    assert!(host.hear(app, world.links, &bytes[0]).is_err());
}

#[test]
fn an_app_must_want_to_be_shared() {
    let files = open_files(&folder("yard")).unwrap();
    let package = Package::load(files.0.clone(), files.1.clone()).unwrap();
    let app = App::start(package, 1).unwrap();
    let why = Session::host(app, files, CODE).err().unwrap();
    assert!(why.contains("shared = true"), "{why}");
}

#[test]
fn people_in_a_save_come_back_or_leave() {
    let (app, kits) = open_files(&folder("plaza")).unwrap();
    let load = || Package::load(app.clone(), kits.clone()).unwrap();
    let mut own = App::start(load(), 1).unwrap();
    Seats::default().sit(&mut own, "keys", "Keyboard");
    own.step();
    let mut again = App::open(load(), &own.save()).unwrap();
    assert_eq!(*again.tree(), *own.tree());
    let mut seats = Seats::default();
    seats.sit(&mut again, "keys", "Keyboard");
    again.step();
    let walkers = |app: &App| {
        let tree = app.tree();
        tree.ids().filter(|id| tree.kind(*id) == "walker").count()
    };
    assert_eq!(walkers(&again), 1, "it is the same person");
    let mut host = Session::host(again, (app.clone(), kits.clone()), CODE).unwrap();
    (0..610).for_each(|_| _ = host.step());
    assert_eq!(walkers(host.app().unwrap()), 0);
}

/// Steps both sides until something is so.
fn until(host: &mut (Session, Door), guests: &mut [(Session, Line)], so: impl Fn(&App) -> bool) {
    let begun = Instant::now();
    loop {
        host.1.tend(&mut host.0);
        host.0.step();
        host.1.tend(&mut host.0);
        for (guest, line) in guests.iter_mut() {
            line.tend(guest).unwrap();
            guest.step();
        }
        if guests.iter().all(|(g, _)| g.app().is_some_and(&so)) {
            return;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "it takes long");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn two_come_in_through_the_network() {
    let world = open_cards();
    let mut host = (world.host, Door::open("127.0.0.1:0").unwrap());
    let link = format!("ws://{}/#{CODE}", host.1.at());
    let mut guests: Vec<(Session, Line)> = ["Ann", "Ben"]
        .map(|name| {
            let (address, code) = read_link(&link).unwrap();
            let guest = Guest::new(&code, name, &format!("{name}-0123456789abcdef"));
            let mut session = Session::guest(guest);
            session.sit("keys", "Keyboard");
            (session, Line::to(&address).unwrap())
        })
        .into();
    let walkers = |app: &App| {
        let tree = app.tree();
        tree.ids().filter(|id| tree.kind(*id) == "walker").count()
    };
    until(&mut host, &mut guests, |app| walkers(app) == 2);
    guests[0].0.feel(1, "Space", 1.0);
    let crates = |app: &App| app.shown()["blocks"]["crate"].as_i64();
    until(&mut host, &mut guests, |app| crates(app) == Some(1));

    // One closes, and the other goes on.
    guests.remove(0);
    until(&mut host, &mut guests, |app| walkers(app) == 1);

    // Who has the wrong letters hears why.
    let mut wrong = Session::guest(Guest::new("no", "Eve", "Eve-0123456789abcdef"));
    let mut line = Line::to(&read_link(&link).unwrap().0).unwrap();
    let begun = Instant::now();
    let why = loop {
        host.1.tend(&mut host.0);
        if let Err(why) = line.tend(&mut wrong) {
            break why;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "it takes long");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(why, "The invitation is not right.");
}

/// Prints how much is sent. Run with `--nocapture`.
#[test]
fn it_takes_little() {
    let mut world = plaza();
    let ann = world.guest("Ann");
    println!("to come in: {} bytes", world.bytes);
    world.guests[ann].session.feel(1, "KeyD", 1.0);
    world.bytes = 0;
    world.steps(600);
    println!("a second: {} bytes", world.bytes / 10);
    assert!(world.bytes / 10 < 10_000);
}

/// A harbour where the host and one guest are, and everything is allowed at both.
fn harbour(guest_allows: &[&str]) -> World {
    let mut world = open("guide", |_| {});
    world.host.sit("keys", "Keyboard");
    let app = world.app();
    app.able(["say", "hear", "ask"]);
    for name in ["voice", "speech", "mind"] {
        app.allow(name, true);
    }
    world.guest("Aino");
    let own = world.guests[0].session.app_mut().unwrap();
    guest_allows.iter().for_each(|name| own.allow(name, true));
    world.steps(2);
    world
}

/// So many seconds of silence.
fn wav(seconds: f64) -> Vec<u8> {
    lohko_sound::mono(16_000, &vec![0; (seconds * 16_000.0) as usize])
}

fn words(app: &App) -> String {
    let tree = app.tree();
    let robot = tree.find(tree.root().unwrap(), "robot").unwrap();
    tree.get(robot, "words").unwrap().text().unwrap().to_owned()
}

fn talk(world: &mut World, person: i64) {
    let app = world.app();
    let robot = app
        .tree()
        .find(app.tree().root().unwrap(), "robot")
        .unwrap();
    app.post(robot, "talk", [("person".into(), person.into())]);
    world.steps(3);
}

/// What the host is asked for after all have heard of it.
fn wanted(world: &mut World) -> Vec<Errand> {
    let mut all = world.host.errands();
    world.steps(2);
    all.append(&mut world.host.errands());
    all
}

#[test]
fn a_guest_is_heard_only_as_they_allow() {
    let mut world = harbour(&["speech"]);
    talk(&mut world, 2);
    assert!(wanted(&mut world).is_empty());
    let errands = world.guests[0].session.errands();
    let [Errand::Listen(number, 2)] = errands[..] else {
        panic!("{errands:?}");
    };
    world.guests[0].session.listened(number, Ok(wav(1.0)));
    world.steps(2);
    let errands = world.host.errands();
    let [Errand::Transcribe(same, bytes)] = &errands[..] else {
        panic!("{errands:?}");
    };
    assert_eq!((*same, bytes.len()), (number, wav(1.0).len()));
    // What was not asked for is nothing.
    world.guests[0].session.listened(number, Ok(wav(1.0)));
    world.steps(2);
    assert!(world.host.errands().is_empty());
    let heard = Answer::Heard {
        text: "Hello".into(),
        language: None,
    };
    world.host.answer(number, heard);
    world.steps(2);
    assert_eq!(words(world.app()), "I am thinking …");

    let mut world = harbour(&[]);
    talk(&mut world, 2);
    let errands = wanted(&mut world);
    assert!(matches!(errands[..], [Errand::Wish(_, Wish::Say { .. })]));
    assert!(world.guests[0].session.errands().is_empty());
    assert!(words(world.app()).contains("did not hear"));
}

#[test]
fn the_host_is_listened_to_at_the_host() {
    let mut world = harbour(&["speech"]);
    talk(&mut world, 1);
    let errands = world.host.errands();
    assert!(matches!(errands[..], [Errand::Listen(_, 1)]), "{errands:?}");
    assert!(world.guests[0].session.errands().is_empty());
}

#[test]
fn what_is_said_reaches_all_and_those_who_come_later() {
    let mut world = harbour(&[]);
    talk(&mut world, 9);
    let errands = wanted(&mut world);
    let [Errand::Wish(number, Wish::Say { text, .. })] = &errands[..] else {
        panic!("{errands:?}");
    };
    assert!(text.contains("did not hear"));
    world.host.answer(*number, Answer::Said(wav(2.0).into()));
    world.steps(3);
    world.guest("Eino");
    let voices = |session: &mut Session| {
        let app = session.app_mut().unwrap();
        Hearing::default().listen(app, None).voices.len()
    };
    assert_eq!(voices(&mut world.host), 1);
    for far in &mut world.guests {
        assert_eq!(voices(&mut far.session), 1);
        assert_eq!(far.session.app().unwrap().speaking().len(), 1);
    }
    // It ends for all, though nobody says so.
    world.steps(120);
    assert_eq!(voices(&mut world.host), 0);
    assert!(
        world
            .guests
            .iter_mut()
            .all(|far| voices(&mut far.session) == 0)
    );
}

#[test]
fn a_broken_speech_is_only_not_said() {
    let mut world = harbour(&[]);
    for bytes in [&b"RIFF"[..], b"", b"<html>"] {
        talk(&mut world, 9);
        let errands = wanted(&mut world);
        let [Errand::Wish(number, _)] = errands[..] else {
            panic!("{errands:?}");
        };
        world.host.answer(number, Answer::Said(bytes.into()));
        world.steps(2);
        assert!(world.app().speaking().is_empty());
    }
}

#[test]
fn one_sees_who_speaks_and_hears_them_from_their_mouth() {
    let mut world = harbour(&["voice"]);
    let loud = |app: &App, person: i64| {
        let tree = app.tree();
        let root = tree.root().unwrap();
        let person = tree.find(root, &format!("person{person}")).unwrap();
        let mouth = tree.find(person, "mouth").unwrap();
        tree.get(mouth, "voice.loudness").and_then(Value::number)
    };
    world.guests[0].session.loud(0.6);
    world.steps(3);
    assert_eq!(loud(world.app(), 2), Some(0.5));
    assert_eq!(loud(world.app(), 1), None);
    assert_eq!(loud(world.guests[0].session.app().unwrap(), 2), Some(0.5));
    world.guests[0].session.loud(0.01);
    world.steps(3);
    assert_eq!(loud(world.app(), 2), None);

    // Their voice comes from where they are, at 1 as at 2.
    let live = Arc::new(Sound::live(48_000, Live::new(48_000)));
    world.app().voice(2, Some(live.clone()));
    let app = world.app();
    let scene = Hearing::default().listen(app, None);
    assert_eq!(scene.voices.len(), 1);
    assert_eq!((scene.voices[0].1.near, scene.voices[0].1.far), (2.0, 40.0));
    // One stands two metres to the right of the other.
    let at = scene.voices[0].1.place[0];
    assert!((f64::from(at) - 2.0).abs() < 0.01, "{at}");
    world.app().voice(2, None);
    let app = world.app();
    assert!(Hearing::default().listen(app, None).voices.is_empty());
}

#[test]
fn only_those_who_allow_voice_come_to_the_room() {
    for (allows, comes) in [(&["voice"][..], true), (&[], false)] {
        let mut world = harbour(allows);
        assert!(world.guests[0].session.as_guest().unwrap().enter());
        world.steps(2);
        let errands = world.host.errands();
        let [Errand::Enter(link, 2)] = errands[..] else {
            panic!("{errands:?}");
        };
        let (host, _) = world.host.as_host().unwrap();
        host.room(link, "ws://127.0.0.1:1", "a.b.c");
        world.steps(2);
        let errands = world.guests[0].session.errands();
        let came = matches!(&errands[..], [Errand::Room { token, .. }] if token == "a.b.c");
        assert_eq!(came, comes, "{errands:?}");
    }
}

#[test]
fn a_new_host_lets_them_in_too() {
    let mut old = harbour(&["voice"]);
    old.guests[0].session.as_guest().unwrap().lost();
    assert!(matches!(
        old.guests[0].session.errands()[..],
        [Errand::Leave]
    ));
    let mut world = open("guide", |_| {});
    world.app().allow("voice", true);
    world.guests = old.guests;
    world.connect(0);
    world.steps(4);
    let far = &mut world.guests[0].session;
    assert!(far.app().unwrap().allows("voice"));
    assert!(far.as_guest().unwrap().enter());
    world.steps(2);
    let errands = world.host.errands();
    let [Errand::Enter(link, 1)] = errands[..] else {
        panic!("{errands:?}");
    };
    let (host, _) = world.host.as_host().unwrap();
    host.room(link, "ws://127.0.0.1:1", "a.b.c");
    world.steps(2);
    let errands = world.guests[0].session.errands();
    assert!(matches!(errands[..], [Errand::Room { .. }]), "{errands:?}");
}

/// What a node of the guide's root has, at the host.
fn post(world: &mut World, what: &str) {
    let app = world.app();
    let root = app.tree().root().unwrap();
    app.post(root, what, []);
    world.steps(4);
}

/// Voices that sound at a guest, and what is said there in words.
fn hears(world: &mut World) -> (usize, usize) {
    let app = world.guests[0].session.app_mut().unwrap();
    let voices = Hearing::default().listen(app, None).voices.len();
    (voices, app.speaking().len())
}

#[test]
fn one_hears_only_those_whom_one_sees() {
    let mut world = open("guide", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        script.push_str("\n\nexport on_hide = |me, msg| me.find('robot').set 'node.for', 1\n");
        script.push_str("\nexport on_show = |me, msg| me.find('robot').set 'node.for', null\n");
    });
    world.host.sit("keys", "Keyboard");
    world.app().able(["say"]);
    world.app().allow("speech", true);
    world.guest("Aino");
    talk(&mut world, 9);
    let errands = wanted(&mut world);
    let [Errand::Wish(number, _)] = errands[..] else {
        panic!("{errands:?}");
    };
    world.host.answer(number, Answer::Said(wav(5.0).into()));
    world.steps(4);
    assert_eq!(hears(&mut world), (1, 1));
    // It goes away while it speaks, and comes back before it has said all.
    for _ in 0..2 {
        post(&mut world, "hide");
        assert_eq!(hears(&mut world), (0, 0));
        post(&mut world, "show");
        assert_eq!(hears(&mut world), (1, 1));
    }
    world.steps(300);
    assert_eq!(hears(&mut world), (0, 0));
}

#[test]
fn a_new_look_is_seen_by_guests() {
    let mut world = open("guide", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        script.push_str(
            "\n\nexport on_paint = |me, msg| me.find('robot').set 'model.material', 'coat'\n",
        );
    });
    world.host.sit("keys", "Keyboard");
    world.guest("Aino");
    world.steps(4);
    let seen = |app: &App| app.things(0.0, 0.0).len();
    let count = seen(world.app());
    assert!(count > 0);
    post(&mut world, "paint");
    assert_eq!(seen(world.app()), count);
    assert_eq!(seen(world.guests[0].session.app().unwrap()), count);
}

#[test]
fn a_guest_makes_models_only_when_they_are_needed() {
    let mut world = plaza();
    world.guest("Aino");
    world.steps(4);
    // All that the host shows is there as soon as it is asked for, also in what guests run ahead.
    let host = world.app().things(0.0, 0.0).len();
    let guest = world.guests[0].session.app().unwrap();
    assert!(host > 0);
    assert!(guest.has_things());
    assert_eq!(guest.things(0.0, 0.0).len(), host);
}

#[test]
fn files_that_were_kept_are_not_sent_again() {
    let mut world = open_cards();
    let ann = world.guest("Ann");
    let first = world.bytes;
    let guest = world.guests[ann].session.as_guest().unwrap();
    let files = guest.take_files().unwrap();
    assert!(guest.take_files().is_none());

    let come = |world: &mut World, files: &[u8]| {
        let mut guest = Guest::new(CODE, "Ben", "ben-0123456789abcdef");
        assert!(guest.remember(files));
        assert!(guest.app().is_none());
        let session = Session::guest(guest);
        world.guests.push(Far {
            link: None,
            session,
        });
        let at = world.guests.len() - 1;
        world.bytes = 0;
        world.connect(at);
        world.steps(4);
        world.same();
        world.guests[at].session.as_guest().unwrap().take_files()
    };
    assert!(come(&mut world, &files).is_none());
    assert!(
        world.bytes + files.len() / 2 < first,
        "{} {first}",
        world.bytes
    );

    // Those of a host that has changed since come anew.
    let mut other = open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        *script = script.replace("'node.for': msg.person, ", "") + "\n# New\n";
    });
    assert!(come(&mut other, &files).is_some_and(|new| new != files));

    let mut guest = Guest::new(CODE, "Cat", "cat-0123456789abcdef");
    assert!(!guest.remember(&files[..files.len() / 2]));
    assert!(!guest.remember(&[]));
}

#[test]
fn what_nobody_waits_for_is_not_written_down() {
    // The guest, and then the host itself.
    for person in [2, 1] {
        let mut world = harbour(&["speech"]);
        talk(&mut world, person);
        let mut errands = world.host.errands();
        world.steps(2);
        errands.append(&mut world.guests[0].session.errands());
        let [Errand::Listen(number, _)] = errands[..] else {
            panic!("{errands:?}");
        };
        world.steps(61 * 60);
        assert!(words(world.app()).contains("did not hear"));
        world.host.errands();
        let session = match person {
            1 => &mut world.host,
            _ => &mut world.guests[0].session,
        };
        session.listened(number, Ok(wav(1.0)));
        world.steps(2);
        assert!(world.host.errands().is_empty());
    }
}

#[test]
fn who_is_gone_is_silent_and_asks_for_a_room_again() {
    let mut world = harbour(&["voice"]);
    let loud = |world: &mut World| {
        let tree = world.app().tree();
        let person = tree.find(tree.root().unwrap(), "person2").unwrap();
        let mouth = tree.find(person, "mouth").unwrap();
        tree.get(mouth, "voice.loudness").and_then(Value::number)
    };
    let guest = |world: &mut World, level| {
        world.guests[0].session.loud(level);
        world.steps(4);
    };
    guest(&mut world, 1.0);
    assert_eq!(loud(&mut world), Some(1.0));
    let own = world.guests[0].session.as_guest().unwrap();
    assert!(own.enter());

    world.cut(0);
    world.guests[0].session.as_guest().unwrap().lost();
    world.steps(4);
    assert_eq!(loud(&mut world), None);
    let far = &mut world.guests[0].session;
    assert!(matches!(far.errands()[..], [Errand::Leave]));
    assert!(!far.as_guest().unwrap().enter());
    // The world is still shown, and what is said now reaches nobody.
    assert!(far.app().is_some());
    guest(&mut world, 1.0);

    world.connect(0);
    // Nobody knows yet who is who, and that must not end the connection.
    guest(&mut world, 1.0);
    world.steps(4);
    assert!(world.guests[0].session.errands().is_empty());
    guest(&mut world, 1.0);
    assert_eq!(loud(&mut world), Some(1.0));
    guest(&mut world, 0.0);
    assert_eq!(loud(&mut world), None);
    assert!(world.guests[0].session.as_guest().unwrap().enter());
    world.steps(2);
    let errands = world.host.errands();
    assert!(
        errands.iter().any(|e| matches!(e, Errand::Enter(2, 2))),
        "{errands:?}"
    );

    // A new connection says the same if nobody has seen the old one break.
    world.cut(0);
    world.connect(0);
    assert!(matches!(
        world.guests[0].session.errands()[..],
        [Errand::Leave]
    ));
}

#[test]
fn nobody_is_on_a_host_until_someone_sits_down() {
    let mut world = plaza();
    world.guest("Aino");
    // Else it would take the place of the first person where voices are.
    assert_eq!(world.host.someone(), None);
    let keys = world.host.sit("keys", "Keyboard");
    assert!(keys.is_some() && world.host.someone().is_some());
    assert_ne!(world.host.someone(), world.guests[0].session.someone());
}

#[test]
fn several_dig_in_one_land() {
    let mut world = open("quarry", |_| {});
    let (ann, ben) = (world.guest("Ann"), world.guest("Ben"));
    let tap = |world: &mut World, who: usize, key: &str| {
        world.guests[who].session.feel(1, key, 1.0);
        world.steps(2);
        world.guests[who].session.feel(1, key, 0.0);
        world.steps(2);
    };
    // Both at once, and each what the other did.
    for who in [ann, ben] {
        world.guests[who].session.feel(1, "Space", 1.0);
    }
    world.steps(2);
    for who in [ann, ben] {
        world.guests[who].session.feel(1, "Space", 0.0);
    }
    world.steps(2);
    tap(&mut world, ann, "KeyP");
    tap(&mut world, ben, "KeyH");
    let bytes = world.bytes;
    let cam = world.guest("Cam");
    // Only what was changed is sent, and not the land.
    let sent = world.bytes - bytes;
    assert!(sent < 20_000, "{sent}");
    world.same();
    let all = |app: &App| {
        let root = app.tree().root().unwrap();
        let mut all = Vec::new();
        for i in 0..40 * 24 * 24 {
            let [x, y, z] = [i % 40, i / 40 % 24, i / 960].map(|v| f64::from(v) * 0.5);
            all.push(app.material(root, [x - 9.75, y + 20.25, z - 8.75]));
        }
        all
    };
    let own = all(world.app());
    for name in ["brick", "sand", "grass"] {
        assert!(own.iter().any(|m| m.as_deref() == Some(name)), "{name}");
    }
    for who in [ann, ben, cam] {
        assert!(
            all(world.guests[who].session.app().unwrap()) == own,
            "{who}"
        );
    }
}

/// The map is one of the files, so a guest has it before anything is made of the land.
#[test]
fn guests_have_the_land_of_a_map() {
    let (app, kits) = open_files(&folder("quarry")).unwrap();
    let mut app = app
        .with_bytes([("data/plain.land".to_owned(), crate::terrain::plain())])
        .unwrap();
    let node = app.texts.get_mut("nodes/app.toml").unwrap();
    *node = node.replace("seed = 6", "seed = 6\nmap = 'plain'");
    let script = app.texts.get_mut("scripts/app.koto").unwrap();
    script.push_str("\nexport on_map = |me, msg| me.set 'terrain.map', msg.name\n");
    let package = Package::load(app.clone(), kits.clone()).unwrap_or_else(|f| panic!("{f:?}"));
    let own = App::start(package, 7).unwrap_or_else(|f| panic!("{f:?}"));
    let mut world = World {
        host: Session::host(own, (app, kits), CODE).unwrap(),
        guests: Vec::new(),
        links: 0,
        bytes: 0,
    };
    let ann = world.guest("Ann");
    let all = |app: &App| {
        let root = app.tree().root().unwrap();
        let at = |i: i32| [i % 20 * 40 - 400, i / 400 * 2 + 280, i / 20 % 20 * 40 - 400];
        let at = |i: i32| at(i).map(|v| f64::from(v) + 0.25);
        (0..20 * 400)
            .map(|i| app.material(root, at(i)))
            .collect::<Vec<_>>()
    };
    let own = all(world.app());
    let ground = own.iter().filter(|m| m.is_some()).count();
    assert!((1000..7000).contains(&ground), "{ground}");
    assert!(all(world.guests[ann].session.app().unwrap()) == own);
    // It can go, and come back to a world that was saved without it.
    for (name, same) in [(Value::Null, false), ("plain".into(), true)] {
        let app = world.app();
        let root = app.tree().root().unwrap();
        app.post(root, "map", [("name".to_owned(), name)]);
        world.steps(30);
        let now = all(world.app());
        assert_eq!(now == own, same);
        assert!(all(world.guests[ann].session.app().unwrap()) == now);
    }
}

/// Guests have the same pieces, also of blocks that broke before they came.
#[test]
fn broken_blocks_are_the_same_for_guests() {
    let mut world = open("masonry", |_| {});
    world.guest("anna");
    let hole = |world: &mut World, at: [f64; 3]| {
        let app = world.app();
        let root = app.tree().root().unwrap();
        app.post(root, "hole", [("at".to_owned(), at.into())]);
        world.steps(6);
    };
    hole(&mut world, [0.25, 0.75, -0.75]);
    world.guest("bert");
    hole(&mut world, [-1.25, 0.75, -0.75]);
    world.same();
    let own = world.host.app().unwrap();
    let root = own.tree().root().unwrap();
    for guest in &world.guests {
        let app = guest.session.app().unwrap();
        assert_eq!(app.blocks(root), own.blocks(root));
        for x in -20..20 {
            for y in 0..16 {
                let at = [f64::from(x) / 8.0 + 0.01, f64::from(y) / 8.0 + 0.01, -0.7];
                assert_eq!(app.block(root, at), own.block(root, at), "{at:?}");
            }
        }
    }
}

/// The app of a world, opened again from its save.
fn again(world: &mut World, name: &str) -> App {
    let (files, kits) = open_files(&folder(name)).unwrap();
    let package = Package::load(files, kits).unwrap();
    App::open(package, &world.app().save()).unwrap_or_else(|f| panic!("{f:?}"))
}

#[test]
fn numbers_without_a_value_never_come_into_a_save() {
    let mut world = plaza();
    let ann = world.guest("Ann");
    // Person 1 scrolls the root to a place that is no number.
    let mut bytes = vec![0u8, 5, 2, 0, 4];
    bytes.extend(f64::NAN.to_le_bytes());
    let link = world.guests[ann].link.unwrap();
    let (host, app) = world.host.as_host().unwrap();
    host.hear(app, link, &bytes).unwrap();
    again(&mut world, "plaza");

    let mut world = open("menu", |_| {});
    let id = {
        let tree = world.app().tree();
        tree.find(tree.root().unwrap(), "scroll").unwrap()
    };
    for far in [f64::NAN, f64::INFINITY] {
        world.app().act(1, id, Act::Scrolled(far));
        world.app().step();
        again(&mut world, "menu");
    }
}

#[test]
fn nodes_can_change_places_within_a_packet() {
    let mut world = open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        script.push_str(
            "\n\nexport on_swap = |me, msg|\n  a = me.find 'walker1'\n  b = a.find 'card'\n  b.move_to me\n  a.move_to b\n  b.move_to me\n",
        );
    });
    world.guest("Ann");
    post(&mut world, "swap");
    world.same();
}

#[test]
fn all_people_of_a_machine_come_back_to_what_is_theirs() {
    let mut world = plaza();
    let ann = world.guest("Ann");
    let pads = ["A", "B"].map(|name| world.guests[ann].session.sit("gamepad", name));
    world.steps(6);
    let cards = |world: &World| {
        let app = world.guests[ann].session.app().unwrap();
        let tree = app.tree();
        tree.ids().filter(|id| tree.kind(*id) == "card").count()
    };
    assert_eq!(cards(&world), 2);
    world.cut(ann);
    world.steps(10);
    world.connect(ann);
    world.steps(20);
    assert_eq!(
        world.guests[ann].session.person_of(pads[1].unwrap()),
        Some(2)
    );
    assert_eq!(cards(&world), 2);
}

#[test]
fn what_is_shown_again_is_where_it_was() {
    let mut world = open("guide", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        script.push_str("\n\nexport on_hide = |me, msg| me.find('robot').set 'node.for', 1\n");
        script.push_str("\nexport on_own = |me, msg| me.find('robot').set 'node.for', 2\n");
        script.push_str("\nexport on_show = |me, msg| me.find('robot').set 'node.for', null\n");
    });
    world.host.sit("keys", "Keyboard");
    world.guest("Aino");
    world.same();
    let order = |app: &App| {
        let tree = app.tree();
        tree.down(tree.root().unwrap()).to_vec()
    };
    for what in ["hide", "show", "own", "show"] {
        post(&mut world, what);
        let (mut own, there) = (
            order(world.app()),
            order(world.guests[0].session.app().unwrap()),
        );
        if what == "hide" {
            own.retain(|id| there.contains(id));
        }
        assert_eq!(there, own, "{what}");
    }
}

#[test]
fn a_sound_of_a_hidden_node_is_heard_by_its_person_only() {
    // It is gone at once, and still heard.
    let mut world = open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        script.push_str(
            "\n\nexport on_secret = |me, msg|\n  card = me.find('walker1').find('card')\n  card.play_sound 'sounds/bell.ogg'\n  card.remove()\n",
        );
    });
    let all = [world.guest("Ann"), world.guest("Ben")];
    let shots = |world: &mut World| {
        all.map(|at| {
            let app = world.guests[at].session.app_mut().unwrap();
            Hearing::default().listen(app, None).shots.len()
        })
    };
    shots(&mut world);
    post(&mut world, "secret");
    assert_eq!(shots(&mut world), [1, 0]);
}

#[test]
fn a_device_holds_only_so_many_controls() {
    let mut world = plaza();
    let ann = world.guest("Ann");
    let before = world.app().save().len();
    for step in 0..5 {
        for key in 0..900 {
            let key = format!("K{step}x{key}");
            world.guests[ann].session.feel(1, &key, 1.0);
        }
        world.steps(1);
    }
    let after = world.app().save().len();
    assert!(after < before + 10_000, "{before}, then {after}");
}

#[test]
fn large_files_come_in_parts() {
    let (mut app, kits) = open_files(&folder("plaza")).unwrap();
    // Noise, which can't be packed.
    let mut chance = 1u64;
    let noise: Vec<u8> = (0..1_500_000)
        .map(|_| {
            chance = chance
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (chance >> 56) as u8
        })
        .collect();
    let mut bell = app.bytes["sounds/bell.ogg"].to_vec();
    bell.extend(noise);
    app.bytes.insert("sounds/bell.ogg".into(), bell.into());
    let package = Package::load(app.clone(), kits.clone()).unwrap_or_else(|f| panic!("{f:?}"));
    let own = App::start(package, 7).unwrap();
    let mut world = World {
        host: Session::host(own, (app, kits), CODE).unwrap(),
        guests: Vec::new(),
        links: 0,
        bytes: 0,
    };
    let (host, _) = world.host.as_host().unwrap();
    assert!(host.came(1));
    let mut guest = Guest::new(CODE, "Ann", "Ann-0123456789abcdef");
    guest.connected();
    let (host, app) = world.host.as_host().unwrap();
    for bytes in guest.take_out() {
        host.hear(app, 1, &bytes).unwrap();
    }
    let out = host.take_out();
    assert!(out.len() > 5, "{}", out.len());
    // A line that breaks within one begins again.
    guest.hear(&out[0].1).unwrap();
    guest.connected();
    for (_, bytes) in out {
        assert!(bytes.len() <= (256 << 10) + 1);
        guest.hear(&bytes).unwrap();
    }
    assert!(guest.app().is_some());
}

#[test]
fn a_node_can_lose_its_last_block_or_be_one_cube() {
    let mut world = open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        script
            .push_str("\nexport on_clear = |me, msg| me.dig {box: (20, 20, 20), at: (0, -5, 0)}\n");
    });
    world.guest("Ann");
    post(&mut world, "clear");
    world.same();

    let mut world = open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        let old = "me.fill {box: (14, 0.5, 14), at: (0, 0, 0)}, 'floor'";
        assert!(script.contains(old));
        let new = "me.fill {box: (16, 16, 16), at: (0, -8, 0)}, 'floor'";
        *script = script.replace(old, new);
    });
    world.guest("Ann");
    world.same();
}

#[test]
fn a_guest_gets_the_fonts_of_a_new_version_of_the_app() {
    let host = |style: &str, node: &str| {
        let texts = [
            (
                "app.toml",
                "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\npeople = [1, 4]\nshared = true\n",
            ),
            ("screen/app.toml", node),
            ("screen/style.json", style),
        ];
        let texts = texts.map(|(path, text)| (path.to_owned(), text.to_owned()));
        let files = Files::from_texts("a", texts).unwrap();
        let font = epaint_default_fonts::HACK_REGULAR.to_vec();
        let files = files.with_bytes([("screen/own.ttf".to_owned(), font)]);
        let files = files.unwrap();
        let package = Package::load(files.clone(), vec![]).unwrap_or_else(|f| panic!("{f:?}"));
        let app = App::start(package, 7).unwrap_or_else(|f| panic!("{f:?}"));
        Session::host(app, (files, vec![]), CODE).unwrap()
    };
    let mut world = World {
        host: host("{}", "[text]\ntext = 'Words'\n"),
        guests: Vec::new(),
        links: 0,
        bytes: 0,
    };
    let ann = world.guest("Ann");
    world.guests[ann].session.lay([900.0, 600.0]);

    // The host ends, and opens the app again with a font.
    let style = "{\"fonts\": {\"code\": \"own.ttf\"}}";
    world.host = host(style, "[text]\ntext = 'Words'\nfont = 'code'\n");
    world.connect(ann);
    world.steps(4);
    world.guests[ann].session.lay([900.0, 600.0]);
}

#[test]
fn a_keyboard_far_away_is_two_gamepads_too() {
    let mut world = open("plaza", |texts| {
        let root = texts.get_mut("nodes/app.toml").unwrap();
        *root = format!("input.split = true\n{root}");
    });
    let at = world.guest("Aino");
    world.steps(12);
    // Its keys came first, and then the two halves.
    let guest = &world.guests[at].session;
    let [keys, left, right] = [1, 2, 3].map(|device| guest.person_of(device));
    assert!(keys.is_some() && keys == left, "{keys:?} {left:?}");
    assert!(right.is_some() && right != left, "{right:?}");
}

#[test]
fn a_mouse_far_away_goes_as_far_here() {
    let mut world = open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        *script += "\nexport on_gone = |me, msg| me.set 'gone', input.mouse(msg.person)[0]\n";
    });
    let at = world.guest("Aino");
    let mouse = world.guests[at].session.sit("mouse", "Mouse").unwrap();
    world.steps(6);
    for _ in 0..50 {
        world.guests[at].session.feel(mouse, "mouse-x", 3.0);
        world.steps(1);
    }
    world.steps(6);
    let person = world.guests[at].session.first();
    let app = world.host.app_mut().unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "gone", [("person".into(), person.into())]);
    world.steps(1);
    let app = world.host.app().unwrap();
    let gone = app.tree().get(root, "gone").and_then(Value::number);
    assert_eq!(gone, Some(150.0));
}

const MACHINE: &str = "
export on_ask = |me, msg|
  machine.recall msg.person
  machine.quit msg.person
  machine.keep msg.person, {speed: 3}
export on_never = |me, msg|
  machine.quit msg.person
  refuse 'no'
";

/// What the machine of one person was asked for, and what their node got back.
#[test]
fn an_app_asks_the_machine_of_a_person() {
    let mut world = open("plaza", |texts| {
        *texts.get_mut("scripts/app.koto").unwrap() += MACHINE;
        *texts.get_mut("scripts/walker.koto").unwrap() += "\nexport on_machine = |me, msg| me.set 'got', '{msg.about} {msg.value.role} {msg.value.kept.speed}'\n";
    });
    let far = world.guest("Aino");
    let near = world.guest("Eero");
    let person = world.guests[far].session.first();
    let ask = |world: &mut World, what: &str| {
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, what, [("person".into(), person.into())]);
        if what == "never" {
            // It is refused, which is told in the log.
            world.host.step();
            assert_eq!(world.host.app_mut().unwrap().take_log().len(), 1);
        }
        world.steps(8);
        let all = world.guests[far].session.orders();
        all.into_iter().map(|(_, what, _)| what).collect::<Vec<_>>()
    };
    world.steps(400);
    // Nobody has pressed anything, so the app can't end by itself.
    assert_eq!(ask(&mut world, "ask"), ["recall", "keep"]);
    world.guests[far].session.feel(1, "KeyW", 1.0);
    assert_eq!(ask(&mut world, "ask"), ["recall", "quit", "keep"]);
    assert_eq!(ask(&mut world, "never"), Vec::<String>::new());
    assert!(world.guests[near].session.orders().is_empty());
    assert!(world.host.orders().is_empty());
    let kept = Value::Map([("speed".to_owned(), 3.into())].into());
    let here = Here {
        kept: Some(kept),
        ..Here::default()
    };
    world.guests[far].session.tell_here(person, here);
    world.steps(8);
    let app = world.host.app().unwrap();
    let tree = app.tree();
    let own = tree
        .ids()
        .find(|id| tree.get(*id, "input.person") == Some(&person.into()))
        .unwrap();
    assert_eq!(
        tree.get(own, "got").and_then(Value::text),
        Some("here guest 3")
    );
}

#[test]
fn what_is_for_someone_who_left_takes_no_room() {
    let mut world = open("plaza", |texts| {
        *texts.get_mut("scripts/app.koto").unwrap() += "
export on_many = |me, msg|
  for _ in 0..100
    machine.recall 99
    input.rumble 99, 1, 1, 1
export on_one = |me, msg|
  machine.recall msg.person
  input.rumble msg.person, 1, 1, 1
";
    });
    let at = world.guest("Aino");
    world.steps(12);
    let person = world.guests[at].session.first();
    let ask = |world: &mut World, what: &str| {
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, what, [("person".into(), person.into())]);
        world.steps(1);
        let app = world.host.app_mut().unwrap();
        assert_eq!(app.take_log(), Vec::<String>::new());
    };
    // More than there is room for. A host without a window never takes any of it.
    for _ in 0..11 {
        ask(&mut world, "many");
    }
    ask(&mut world, "one");
    world.steps(8);
    let guest = &mut world.guests[at].session;
    assert_eq!(guest.orders().len(), 1);
    assert_eq!(guest.app_mut().unwrap().take_rumbles().len(), 1);
}

#[test]
fn a_world_opens_to_others_while_one_plays() {
    let files = open_files(&folder("plaza")).unwrap();
    let package = Package::load(files.0.clone(), files.1.clone()).unwrap();
    let mut host = Session::alone(App::start(package, 7).unwrap());
    host.sit("keys", "Keyboard").unwrap();
    for _ in 0..30 {
        host.step();
    }
    host.share(files.clone(), CODE).unwrap();
    assert!(host.share(files, CODE).is_err());
    let mut world = World {
        host,
        guests: Vec::new(),
        links: 0,
        bytes: 0,
    };
    let at = world.guest("Aino");
    world.steps(700);
    // Whoever was there stays, and is not someone who has to come back.
    assert_eq!(world.host.first(), 1);
    assert_eq!(world.guests[at].session.first(), 2);
    assert!(
        world
            .host
            .app()
            .unwrap()
            .tree()
            .find(world.host.app().unwrap().tree().root().unwrap(), "walker1")
            .is_some()
    );
}

#[test]
fn whoever_never_says_who_they_are_is_sent_away() {
    let mut world = open("plaza", |_| {});
    let near = world.guest("Aino");
    let (host, _) = world.host.as_host().unwrap();
    assert!(host.came(999));
    world.steps(590);
    assert!(world.host.as_host().unwrap().0.take_dropped().is_empty());
    world.steps(20);
    assert_eq!(world.host.as_host().unwrap().0.take_dropped(), [999]);
    assert!(world.guests[near].session.app().is_some());
}

#[test]
fn a_world_that_was_closed_to_others_opens_again() {
    let mut world = open("plaza", |_| {});
    let first = world.guest("Aino");
    world.steps(4);
    assert!(world.guests[first].session.app().is_some());
    world.host.shut();
    assert_eq!(world.host.as_host().unwrap().0.guests(), 0);
    let files = || open_files(&folder("plaza")).unwrap();
    world.host.share(files(), CODE).unwrap();
    assert!(world.host.share(files(), "another").is_err());
    // The numbers of connections begin anew.
    world.guests.clear();
    world.links = 0;
    let again = world.guest("Eero");
    assert!(world.guests[again].session.app().is_some());
}

/// `web/rooms.page.ts` runs this against a server of its own, and does what the page asks for.
#[test]
#[ignore = "it needs a server with rooms"]
fn a_game_is_open_to_others_through_a_server() {
    let server = std::env::var("LOHKO_TEST_ROOMS").unwrap();
    let files = open_files(&folder("plaza")).unwrap();
    let mut app = App::start(Package::load(files.0.clone(), files.1.clone()).unwrap(), 1).unwrap();
    let mut asked = lohko_app::ask_room(&server, &app.package().manifest).unwrap();
    let wait = |asked: &lohko_app::Asking| asked.recv_timeout(Duration::from_secs(60)).unwrap();
    let lohko_app::Asked::Open(page, _) = wait(&asked) else {
        panic!("there is no page");
    };
    println!("open {page}");
    let lohko_app::Asked::Invite(link, places) = wait(&asked) else {
        panic!("there is no room");
    };
    // It has gone on for a while before anybody comes.
    (0..500).for_each(|_| _ = app.step());
    let mut session = Session::alone(app);
    session.sit("keys", "Keyboard");
    session.app_mut().unwrap().limit_room(places).unwrap();
    session.share(files, &read_link(&link).unwrap().1).unwrap();
    let mut door = asked.door().unwrap();
    println!("link {link}");
    let (begun, mut most) = (std::time::Instant::now(), 0);
    let why = loop {
        assert!(
            begun.elapsed() < Duration::from_secs(60),
            "nobody closed it"
        );
        door.tend(&mut session);
        session.step();
        door.tend(&mut session);
        asked.tell(session.app().unwrap());
        let guests = session.as_host().unwrap().0.guests();
        if guests > most {
            most = guests;
            println!("guests {guests}");
        }
        match asked.try_recv() {
            Ok(lohko_app::Asked::Invite(link, _)) => println!("link {link}"),
            Ok(lohko_app::Asked::Failed(why)) => break why,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(16));
    };
    assert_eq!(why, "The room is closed.");
    // The world goes on without them, and can be opened again.
    session.shut();
    assert_eq!(session.as_host().unwrap().0.guests(), 0);
    println!("closed");
}

#[test]
fn room_limits_count_pads_and_keep_returning_seats() {
    let mut world = open("plaza", |texts| {
        let config = texts.get_mut("app.toml").unwrap();
        *config = config.replace("people = [1, 4]", "people = [1, 64]");
    });
    world.app().limit_room(9).unwrap();
    let ann = world.guest("Ann");
    let pads = (0..9)
        .map(|_| world.guests[ann].session.sit("gamepad", "pad").unwrap())
        .collect::<Vec<_>>();
    world.steps(6);
    let at = |w: &World, i| w.guests[ann].session.person_of(pads[i]);
    assert_eq!(at(&world, 7), Some(8));
    assert_eq!(at(&world, 8), Some(1)); // A spare pad shares the first seat.
    let ben = world.guest("Ben");
    world.cut(ann);
    world.guests[ben].session.sit("gamepad", "pad");
    let spare = world.guests[ben].session.sit("gamepad", "pad").unwrap();
    world.steps(6);
    assert_eq!(world.guests[ben].session.person_of(spare), Some(9));
    world.connect(ann);
    world.steps(10);
    assert_eq!(at(&world, 7), Some(8));
}

/// Walkers, and a stone, that only those near them get.
fn meadow() -> World {
    open("plaza", |texts| {
        let script = texts.get_mut("scripts/app.koto").unwrap();
        *script = script.replace("called: msg.name}", "called: msg.name, 'node.near': 20}");
        script.push_str(
            "\n\nexport on_far = |me, msg| me.find('walker3').set 'node.place', (24, 0.25, 1)\n",
        );
        script.push_str(
            "\nexport on_farther = |me, msg| me.find('walker3').set 'node.place', (40, 0.25, 1)\n",
        );
        script.push_str(
            "\nexport on_back = |me, msg| me.find('walker3').set 'node.place', (15, 0.25, 1)\n",
        );
        script.push_str("\nexport on_drop = |me, msg| me.make 'card', {name: 'stone', 'node.place': (40, 1, 1)}\n");
        script.push_str("\nexport on_mark = |me, msg| me.find('stone').set 'node.near', 5\n");
        script.push_str("\nexport on_all = |me, msg| me.find('stone').set 'node.near', null\n");
    })
}

#[test]
fn what_is_far_away_is_not_sent() {
    let mut world = meadow();
    world.host.sit("keys", "Keyboard");
    let (ann, ben) = (world.guest("Ann"), world.guest("Ben"));
    let sees = |world: &World, at: usize| {
        let tree = world.guests[at].session.app().unwrap().tree();
        let all = ["walker2", "walker3", "stone"].into_iter();
        let all = all.filter(|name| tree.find(tree.root().unwrap(), name).is_some());
        all.collect::<Vec<_>>()
    };
    assert_eq!(sees(&world, ann), ["walker2", "walker3"]);
    // A little farther than it says, so that nothing flickers at the edge.
    post(&mut world, "far");
    assert_eq!(sees(&world, ann), ["walker2", "walker3"]);
    post(&mut world, "farther");
    assert_eq!(sees(&world, ann), ["walker2"]);
    assert_eq!(sees(&world, ben), ["walker3"]);
    post(&mut world, "far");
    assert_eq!(sees(&world, ann), ["walker2"]);
    // What happens there is not sent, and is known when they are near again.
    let before = world.bytes;
    world.guests[ben].session.feel(1, "KeyD", 1.0);
    world.steps(60);
    world.guests[ben].session.feel(1, "KeyD", 0.0);
    let both = world.bytes - before;
    post(&mut world, "back");
    assert_eq!(sees(&world, ann), ["walker2", "walker3"]);
    let app = world.guests[ann].session.app().unwrap();
    assert_eq!(place(app, "walker3"), [15.0, 0.25, 1.0]);
    let before = world.bytes;
    world.guests[ben].session.feel(1, "KeyA", 1.0);
    world.steps(60);
    world.guests[ben].session.feel(1, "KeyA", 0.0);
    assert!(both * 5 < (world.bytes - before) * 4, "{both}");

    // It may begin and end at any time, and who comes later gets only what is near, too.
    post(&mut world, "farther");
    post(&mut world, "drop");
    assert_eq!(sees(&world, ann), ["walker2", "stone"]);
    post(&mut world, "mark");
    assert_eq!(sees(&world, ann), ["walker2"]);
    assert_eq!(sees(&world, ben), ["walker3", "stone"]);
    let cat = world.guest("Cat");
    assert_eq!(sees(&world, cat), ["walker2"]);
    post(&mut world, "all");
    assert_eq!(sees(&world, ann), ["walker2", "stone"]);
    world.cut(ben);
    world.connect(ben);
    world.steps(4);
    assert_eq!(sees(&world, ben), ["walker3", "stone"]);
    post(&mut world, "back");
    world.steps(4);
    let order = |app: &App| app.tree().down(app.tree().root().unwrap()).to_vec();
    let own = order(world.app());
    for far in &world.guests {
        assert_eq!(order(far.session.app().unwrap()), own);
    }
}

/// A guest whose messages take a while, there and back. Each takes `slow` steps, and some more by
/// chance, but they keep their order.
struct Slow {
    host: Session,
    guest: Session,
    slow: usize,
    shakes: usize,
    /// Nothing comes to the guest.
    held: bool,
    now: usize,
    there: std::collections::VecDeque<(usize, Vec<u8>)>,
    back: std::collections::VecDeque<(usize, Vec<u8>)>,
    chance: usize,
}

impl Slow {
    fn new(name: &str, ahead: bool, slow: (usize, usize)) -> Self {
        Self::with(name, ahead, slow, &|_| {})
    }

    fn with(
        name: &str,
        ahead: bool,
        (slow, shakes): (usize, usize),
        edit: &dyn Fn(&mut std::collections::BTreeMap<String, String>),
    ) -> Self {
        let world = open(name, |texts| {
            edit(texts);
            let app = texts.get_mut("scripts/app.koto").unwrap();
            app.push_str("\n\nexport on_push = |me, msg| me.find('walker1').set 'node.place', (5, 0.25, 5)\n");
            for script in texts.values_mut() {
                *script = script.replace(
                    "'input.person': msg.person",
                    &format!("'input.person': msg.person, 'input.ahead': {ahead}"),
                );
            }
        });
        let mut guest = Session::guest(Guest::new(CODE, "Far", "far-0123456789abcdef"));
        let mut host = world.host;
        assert!(host.as_host().unwrap().0.came(1));
        guest.as_guest().unwrap().connected();
        guest.sit("keys", "Keyboard");
        let mut all = Self {
            host,
            guest,
            slow,
            shakes,
            now: 0,
            held: false,
            there: Default::default(),
            back: Default::default(),
            chance: 7,
        };
        all.steps(slow * 6 + 60);
        all
    }

    fn due(&mut self, last: Option<usize>) -> usize {
        self.chance = (self.chance * 1_103_515_245 + 12_345) % (1 << 31);
        let more = (self.chance >> 16) % (self.shakes + 1);
        (self.now + self.slow + more).max(last.unwrap_or(0))
    }

    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.now += 1;
            for bytes in self.guest.as_guest().unwrap().take_out() {
                let due = self.due(self.there.back().map(|b| b.0));
                self.there.push_back((due, bytes.to_vec()));
            }
            while self.there.front().is_some_and(|b| b.0 <= self.now) {
                let (host, app) = self.host.as_host().unwrap();
                let bytes = self.there.pop_front().unwrap().1;
                host.hear(app, 1, &bytes).unwrap();
            }
            self.host.step();
            for (_, bytes) in self.host.as_host().unwrap().0.take_out() {
                let due = self.due(self.back.back().map(|b| b.0));
                self.back.push_back((due, bytes.to_vec()));
            }
            while !self.held && self.back.front().is_some_and(|b| b.0 <= self.now) {
                let bytes = self.back.pop_front().unwrap().1;
                self.guest.as_guest().unwrap().hear(&bytes).unwrap();
            }
            self.guest.step();
            assert_eq!(
                self.host.app_mut().unwrap().take_log(),
                Vec::<String>::new()
            );
        }
    }

    fn places(&self, name: &str) -> [[f64; 3]; 2] {
        [&self.host, &self.guest].map(|s| place(s.app().unwrap(), name))
    }

    fn far(&self, name: &str) -> f64 {
        let [a, b] = self.places(name);
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
    }
}

#[test]
fn one_moves_at_once_though_the_host_is_far() {
    let name = "walker1";
    for (slow, shakes) in [(1, 0), (6, 0), (9, 4)] {
        // Without it one waits until the answer has come.
        let mut world = Slow::new("plaza", false, (slow, shakes));
        let before = world.places(name)[1];
        world.guest.feel(1, "KeyD", 1.0);
        world.steps(slow * 2);
        assert_eq!(world.places(name)[1], before);

        let mut world = Slow::new("plaza", true, (slow, shakes));
        let before = world.places(name)[1];
        world.guest.feel(1, "KeyD", 1.0);
        world.steps(1);
        let [host, guest] = world.places(name);
        assert_eq!(host, before);
        assert!((guest[0] - before[0] - 0.05).abs() < 1e-9, "{guest:?}");
        // It goes on evenly while the answers come.
        let mut last = guest[0];
        for _ in 0..60 {
            world.steps(1);
            let now = world.places(name)[1][0];
            let went = now - last;
            let most = 0.05 * (shakes + 1) as f64 + 1e-9;
            assert!((-most..=most + 0.05).contains(&went), "{went}");
            if shakes == 0 {
                assert!((went - 0.05).abs() < 1e-9, "{went}");
            }
            last = now;
        }
        // It is there where it will be at the host.
        world.guest.feel(1, "KeyD", 0.0);
        world.steps(1);
        let stopped = world.places(name)[1];
        world.steps(slow * 4 + 60);
        assert!(world.far(name) < 1e-9);
        if shakes == 0 {
            assert_eq!(world.places(name)[0], stopped);
        }
    }
}

/// Packets that waited come at once. The steps after them are run again once, and all is as if each
/// packet had come alone.
#[test]
fn packets_that_come_at_once_are_taken_in_together() {
    let run = |together: bool| {
        let mut world = Slow::with("plaza", true, (6, 0), &|texts| {
            *texts.get_mut("scripts/walker.koto").unwrap() = BODY.into();
            texts.get_mut("nodes/walker.toml").unwrap().push_str(
                "\n[body]\nkind = \"moving\"\nmass = 70\n\n[shape]\nform = \"capsule\"\nsize = [0.6, 1.8]\n",
            );
        });
        let name = "walker1";
        world.guest.feel(1, "KeyD", 1.0);
        world.steps(10);
        let mut all = Vec::new();
        for _ in 0..4 {
            // For so long nothing comes.
            world.held = true;
            world.steps(12);
            world.held = false;
            let before = world.places(name)[1];
            let count = world.back.iter().filter(|b| b.0 <= world.now).count();
            let bunch: Vec<_> = world.back.drain(..count).map(|b| b.1).collect();
            assert!(bunch.len() > 3, "{}", bunch.len());
            let guest = world.guest.as_guest().unwrap();
            if together {
                bunch.iter().for_each(|b| guest.take_in(b).unwrap());
                // What it ran ahead is taken back.
                let back = place(guest.app().unwrap(), name);
                assert!(before[0] - back[0] > 0.1, "{before:?} {back:?}");
                guest.settle();
            } else {
                bunch.iter().for_each(|b| guest.hear(b).unwrap());
            }
            let now = world.places(name)[1];
            assert!((now[0] - before[0]).abs() < 0.05, "{before:?} {now:?}");
            all.push(now);
            world.steps(3);
            all.push(world.places(name)[1]);
        }
        world.guest.feel(1, "KeyD", 0.0);
        world.steps(120);
        assert!(world.far(name) < 0.01, "{:?}", world.places(name));
        all
    };
    for (one, other) in run(true).into_iter().zip(run(false)) {
        let far = (0..3).map(|i| (one[i] - other[i]).abs());
        assert!(far.fold(0.0, f64::max) < 0.01, "{one:?} {other:?}");
    }
}

/// A body that walks as in the games, on a floor with a crate.
const BODY: &str = "
nears = |from_what, to, by| from_what + (to - from_what).clamp(-by, by)

export on_step = |me, msg|
  at = me.place()
  met = space.ray (at[0], at[1] + 0.3, at[2]), (0, -1, 0), 1.5, {without: me}
  stands = met != null and met.far < 1.2
  v = me.get 'body.speed'
  by = msg.seconds * if stands then 40 else 10
  up = if stands and me.action('put') > 0 and v[1] < 1 then 5 else v[1]
  me.set 'body.speed', (nears(v[0], me.action('right') * 5, by), up, nears(v[2], -me.action('ahead') * 5, by))
  me.set 'body.spin', (0, 0, 0)
  me.set 'node.turn', (0, 0, 0)
";

#[test]
fn a_body_runs_ahead_and_meets_what_is_there() {
    for (slow, shakes, most) in [(3, 0, 0.02), (6, 0, 0.02), (6, 3, 0.35)] {
        let mut world = Slow::with("plaza", true, (slow, shakes), &|texts| {
            *texts.get_mut("scripts/walker.koto").unwrap() = BODY.into();
            texts.get_mut("nodes/walker.toml").unwrap().push_str(
                "\n[body]\nkind = \"moving\"\nmass = 70\n\n[shape]\nform = \"capsule\"\nsize = [0.6, 1.8]\n",
            );
            // The wall is built when the guest is there already.
            texts.get_mut("scripts/app.koto").unwrap().push_str(
                "\n\nexport on_wall = |me, msg| me.fill {box: (1, 2, 14), at: (-1, 1, 0)}, 'floor'\n",
            );
        });
        let name = "walker1";
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, "wall", []);
        world.steps(60);
        let begins = world.places(name)[1];
        // It walks against the wall, jumps there, and comes back.
        let (mut worst, mut highest): (f64, f64) = (0.0, 0.0);
        let mut trail = Vec::new();
        let presses = [("KeyD", 100), ("Space", 50), ("KeyA", 50), ("KeyW", 40)];
        for (key, count) in presses {
            world.guest.feel(1, key, 1.0);
            for _ in 0..count {
                world.steps(1);
                let [host, guest] = world.places(name);
                trail.push((host, guest));
                highest = highest.max(guest[1]);
            }
            world.guest.feel(1, key, 0.0);
        }
        // The host is there so many steps later.
        let whole = trail.len() - slow - shakes - 4;
        for (n, (_, guest)) in trail.iter().enumerate().take(whole) {
            let late = trail[n..].iter().skip(slow).take(shakes + 4);
            let far = |(host, _): &([f64; 3], _)| {
                (0..3)
                    .map(|i| (host[i] - guest[i]).powi(2))
                    .sum::<f64>()
                    .sqrt()
            };
            if let Some(least) = late.map(far).min_by(f64::total_cmp) {
                worst = worst.max(least);
            }
        }
        println!("{slow} {shakes}: {worst:.4} m, up to {highest:.2} m");
        assert!(worst < most, "{slow} {shakes}: {worst}");
        assert!(highest > begins[1] + 0.5, "it jumps: {highest}");
        let right = trail.iter().take(100).map(|(_, guest)| guest[0]);
        let right = right.fold(-9.0, f64::max);
        assert!(right < -1.4, "it stops at the wall: {right}");
        world.steps(120);
        assert!(world.far(name) < 1e-6, "{:?}", world.places(name));
    }
}

#[test]
fn what_runs_ahead_does_nothing_else() {
    let mut world = Slow::new("plaza", true, (6, 2));
    // It sends, and plays a sound. Both come once, from the host.
    world.guest.feel(1, "Space", 1.0);
    world.guest.feel(1, "KeyB", 1.0);
    world.steps(3);
    let blocks = |s: &Session| {
        let app = s.app().unwrap();
        app.blocks(app.tree().root().unwrap())
    };
    let before = blocks(&world.guest);
    assert_eq!(before, blocks(&world.host));
    world.guest.feel(1, "Space", 0.0);
    world.steps(80);
    assert_ne!(blocks(&world.guest), before);
    assert_eq!(blocks(&world.guest), blocks(&world.host));
    // The host puts them somewhere else, against what they do themselves.
    let app = world.host.app_mut().unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "push", []);
    world.steps(60);
    assert_eq!(world.places("walker1"), [[5.0, 0.25, 5.0]; 2]);
    // The ball goes on bouncing, and is where the host has had it a little earlier.
    let ball = |s: &Session| place(s.app().unwrap(), "ball");
    let mut trail = Vec::new();
    for _ in 0..60 {
        world.steps(1);
        trail.push(ball(&world.host));
    }
    assert!(trail.contains(&ball(&world.guest)));
}

/// Where a guest sees something, as often as given in each step, and how far it goes each time.
fn seen(world: &mut Slow, name: &str, steps: usize, often: usize) -> Vec<[f64; 3]> {
    let mut all = Vec::new();
    for _ in 0..steps {
        world.steps(1);
        for n in 1..=often {
            let between = world.guest.between(n as f64 / often as f64);
            let app = world.guest.app().unwrap();
            let tree = app.tree();
            let id = tree.find(tree.root().unwrap(), name).unwrap();
            let things = app.things(between, 0.0);
            let at = things.iter().find(|t| t.of == id).unwrap().pose.w_axis;
            all.push([at.x, at.y, at.z].map(f64::from));
        }
    }
    all
}

fn went(all: &[[f64; 3]]) -> Vec<f64> {
    let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
    all.windows(2).map(|w| far(w[0], w[1])).collect()
}

/// Something goes evenly at the host: 3 metres a second.
fn cart(texts: &mut std::collections::BTreeMap<String, String>) {
    texts.get_mut("scripts/app.koto").unwrap().push_str(
        "\n\nexport on_cart = |me, msg| me.make 'cart', {name: 'cart', 'node.place': (0, 3, 0)}\n",
    );
    texts.insert(
        "nodes/cart.toml".into(),
        "[script]\nfile = \"scripts/cart.koto\"\nstep = 60\n\n[model]\nname = \"ball\"\nmaterial = \"stone\"\n".into(),
    );
    texts.insert(
        "scripts/cart.koto".into(),
        "export on_step = |me, msg|\n  p = me.get 'node.place'\n  me.set 'node.place', (p[0] + 0.05, p[1], p[2])\n".into(),
    );
}

#[test]
fn others_move_evenly_though_packets_do_not_come_so() {
    for (slow, shakes) in [(3, 0), (6, 3), (6, 8)] {
        let mut world = Slow::with("plaza", true, (slow, shakes), &cart);
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, "cart", []);
        // Until it is known how unevenly they come.
        world.steps(240);
        let went = went(&seen(&mut world, "cart", 240, 3));
        let least = went.iter().copied().fold(9.0, f64::min) * 3.0;
        let most = went.iter().copied().fold(0.0, f64::max) * 3.0;
        let measures = world.guest.measures().unwrap();
        println!("{slow} {shakes}: {least:.3} to {most:.3} m a step, {measures:?}");
        assert!(
            least > 0.04 && most < 0.06,
            "{slow} {shakes}: {least} to {most}"
        );
    }
}

#[test]
fn a_world_of_ones_own_is_drawn_between_its_steps() {
    let (app, kits) = open_files(&folder("plaza")).unwrap();
    let mut app = app;
    cart(&mut app.texts);
    let own = App::start(Package::load(app, kits).unwrap(), 7).unwrap();
    let mut session = Session::alone(own);
    session.sit("keys", "Keyboard");
    let app = session.app_mut().unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "cart", []);
    (0..10).for_each(|_| _ = session.step());
    let at = |part: f64| {
        let between = session.between(part);
        let app = session.app().unwrap();
        let id = app.tree().find(root, "cart").unwrap();
        let things = app.things(between, 0.0);
        things.iter().find(|t| t.of == id).unwrap().pose.w_axis.x
    };
    assert!((at(1.0) - at(0.0) - 0.05).abs() < 1e-5);
    assert!((at(0.5) - at(0.0) - 0.025).abs() < 1e-5);
}

/// Someone walks into a ball. It rolls away on their own screen at once, and there is where the
/// host will have it.
#[test]
fn a_ball_is_pushed_at_once() {
    let edit = |texts: &mut std::collections::BTreeMap<String, String>| {
        *texts.get_mut("scripts/walker.koto").unwrap() = BODY.into();
        texts.get_mut("nodes/walker.toml").unwrap().push_str(
            "\n[body]\nkind = \"moving\"\nmass = 60\nfriction = 0\n\n[shape]\nform = \"capsule\"\nsize = [0.6, 1.8]\n",
        );
        texts.get_mut("scripts/app.koto").unwrap().push_str(
            "\n\nexport on_kit = |me, msg|\n  me.make 'football', {name: 'football', 'node.place': (-1, 0.8, 1)}\n  me.fill {box: (14, 2, 1), at: (0, 0.5, -1)}, 'floor'\n  me.fill {box: (14, 2, 1), at: (0, 0.5, 3)}, 'floor'\n  me.fill {box: (1, 2, 5), at: (6, 0.5, 1)}, 'floor'\n",
        );
        texts.insert("nodes/football.toml".into(), "[model]\nname = \"ball\"\nmaterial = \"stone\"\n\n[body]\nkind = \"moving\"\nmass = 0.5\nbounce = 0.6\nfriction = 0.6\ndrag = 0.5\nturn_drag = 0.8\n\n[shape]\nform = \"ball\"\nsize = 0.25\n".into());
    };
    for loose in [false, true] {
        let mut world = Slow::with("plaza", true, (6, 3), &edit);
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, "kit", []);
        world.guest.tune(lohko_app::Tuning {
            loose,
            ..world.guest.tuning()
        });
        world.steps(120);
        world.guest.feel(1, "KeyD", 1.0);
        let (mut walker, mut ball) = (Vec::new(), Vec::new());
        let mut worst: f64 = 0.0;
        for _ in 0..40 {
            walker.extend(seen(&mut world, "walker1", 1, 1));
            let app = world.guest.app().unwrap();
            let id = app
                .tree()
                .find(app.tree().root().unwrap(), "football")
                .unwrap();
            let things = app.things(0.0, 0.0);
            let at = things.iter().find(|t| t.of == id).unwrap().pose.w_axis;
            ball.push([at.x, at.y, at.z].map(f64::from));
            let (w, b) = (walker.last().unwrap(), ball.last().unwrap());
            let gap = ((w[0] - b[0]).powi(2) + (w[2] - b[2]).powi(2)).sqrt();
            worst = worst.max(0.55 - gap);
        }
        // How unevenly the walker goes at full speed.
        let steps = went(&walker);
        let shakes = steps[12..]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f64::max);
        println!(
            "loose {loose}: {worst:.3} m into the ball, the walker shakes by {shakes:.3} m a step, ball {:?} {:?}",
            ball[0],
            ball.last().unwrap()
        );
        if loose {
            assert!(worst < 0.1, "{worst}");
            assert!(shakes < 0.03, "{shakes}");
            world.guest.feel(1, "KeyD", 0.0);
            world.steps(400);
            assert!(
                world.far("football") < 0.01,
                "{:?}",
                world.places("football")
            );
        }
    }
}

/// How well a game from elsewhere runs ahead, and what that costs: `LOHKO_GAME` is its folder.
/// Its people must have `input.ahead`.
#[test]
#[ignore = "needs a game"]
fn a_game_runs_ahead() {
    let game = std::env::var("LOHKO_GAME").unwrap();
    let mut world = Slow::new(&game, false, (6, 2));
    let find = |world: &Slow| {
        let app = world.guest.app().unwrap();
        let tree = app.tree();
        let id = tree
            .ids()
            .find(|id| tree.get(*id, "input.person").is_some());
        id.expect("someone is there")
    };
    let id = find(&world);
    let at = |s: &Session| s.app().unwrap().place(id).at;
    let (mut trail, mut times) = (Vec::new(), Vec::new());
    for (n, key) in ["KeyW", "KeyD", "KeyS", "KeyA"]
        .iter()
        .cycle()
        .take(12)
        .enumerate()
    {
        world.guest.feel(1, key, 1.0);
        for step in 0..45 {
            world
                .guest
                .feel(1, "Space", (step == 20 && n % 2 == 0) as u8 as f64);
            let begun = std::time::Instant::now();
            world.host.app().unwrap().place(id);
            world.steps(1);
            times.push(begun.elapsed().as_secs_f64() * 1000.0);
            trail.push((at(&world.host), at(&world.guest)));
        }
        world.guest.feel(1, key, 0.0);
    }
    let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
    let mut wrong: Vec<f64> = (0..trail.len() - 13)
        .map(|n| {
            let late = trail[n + 6..n + 13].iter();
            late.map(|(host, _)| far(*host, trail[n].1))
                .fold(9.0, f64::min)
        })
        .collect();
    let went: f64 = trail.windows(2).map(|w| far(w[0].1, w[1].1)).sum();
    wrong.sort_by(f64::total_cmp);
    times.sort_by(f64::total_cmp);
    let part = |all: &[f64], p: f64| all[((all.len() - 1) as f64 * p) as usize];
    println!(
        "went {went:.1} m; wrong by {:.4} m half the time, {:.4} m at 95 %, {:.4} m at most; both sides take {:.2} ms a step, {:.2} ms at 95 %, {:.2} ms at most",
        part(&wrong, 0.5),
        part(&wrong, 0.95),
        part(&wrong, 1.0),
        part(&times, 0.5),
        part(&times, 0.95),
        part(&times, 1.0),
    );
}

/// Who drives is the car: its body, engine and tyres are run ahead, and taken back with the tree.
#[test]
fn a_car_is_driven_at_once() {
    let sheet = include_str!("apps/road/data/cars/coupe.toml");
    let mut wrong = false;
    for (slow, shakes, most) in [(3, 0, 0.02), (6, 0, 0.02), (6, 3, 0.02)] {
        let mut world = Slow::with("plaza", true, (slow, shakes), &|texts| {
            let app = texts.get_mut("app.toml").unwrap();
            *app = app.replacen("api = 1\n", "api = 1\nmodules = [\"cars\"]\n", 1);
            texts.insert("data/cars/coupe.toml".into(), sheet.into());
            *texts.get_mut("scripts/walker.koto").unwrap() = "
export on_step = |me, msg|
  gas = me.action 'ahead'
  me.set 'car.throttle', gas.max 0
  me.set 'car.steer', me.action('right') * 0.3
  me.set 'car.clutch', if gas <= 0 then 1 else (if me.get('car.in_gear', 1) < 2 then ((4000 - me.get('car.revs', 0)) / 3600).clamp(0, 0.8) else 0)
  me.set 'car.gear', if me.get('car.speed', 0) > 11 then 2 else 1
".into();
            texts.get_mut("nodes/walker.toml").unwrap().push_str(
                "\n[body]\nkind = \"moving\"\n\n[car]\nname = \"coupe\"\n\n[child.hull]\nnode.place = [0, 0.4, 0]\nshape.form = \"box\"\nshape.size = [1.7, 0.8, 4]\n",
            );
            texts.get_mut("scripts/app.koto").unwrap().push_str(
                "\n\nexport on_wide = |me, msg|\n  me.make 'plate', {'node.place': (0, 20, 0)}\n  me.find('walker1').set 'node.place', (0, 21.2, 0)\n",
            );
            texts.insert(
                "nodes/plate.toml".into(),
                "[body]\nkind = \"fixed\"\n\n[shape]\nform = \"box\"\nsize = [600, 1, 600]\n"
                    .into(),
            );
        });
        let name = "walker1";
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, "wide", []);
        world.steps(120);
        let begins = world.places(name)[1];
        let mut trail = Vec::new();
        for (key, count) in [("KeyW", 240), ("KeyD", 60)] {
            world.guest.feel(1, key, 1.0);
            for _ in 0..count {
                world.steps(1);
                let [host, guest] = world.places(name);
                trail.push((host, guest));
            }
        }
        let far =
            |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
        // The host is there so many steps later.
        let mut worst: f64 = 0.0;
        for (n, (_, guest)) in trail
            .iter()
            .enumerate()
            .take(trail.len() - slow - shakes - 4)
        {
            let late = trail[n..].iter().skip(slow).take(shakes + 4);
            let least = late
                .map(|(host, _)| far(*host, *guest))
                .fold(f64::MAX, f64::min);
            worst = worst.max(least);
        }
        let went = far(begins, trail.last().unwrap().1);
        println!("{slow} {shakes}: {worst:.4} m off, it went {went:.1} m");
        wrong |= went < 20.0 || worst > most;
        assert!(
            slow < 6 || shakes == 0 || !wrong,
            "it drives, and is where the host has it"
        );
        assert!(worst < 9.0, "{slow} {shakes}: {worst}");
        for key in ["KeyW", "KeyD"] {
            world.guest.feel(1, key, 0.0);
        }
        world.steps(200);
    }
}

/// What stands still sleeps with a guest too, though it is put back after each step run ahead.
#[test]
fn a_guest_does_not_simulate_all_that_stands_about() {
    let sheet = include_str!("apps/road/data/cars/coupe.toml");
    let mut world = Slow::with("plaza", true, (4, 2), &|texts| {
        let app = texts.get_mut("app.toml").unwrap();
        *app = app.replacen("api = 1\n", "api = 1\nmodules = [\"cars\"]\n", 1);
        texts.insert("data/cars/coupe.toml".into(), sheet.into());
        *texts.get_mut("scripts/walker.koto").unwrap() = BODY.into();
        texts.get_mut("nodes/walker.toml").unwrap().push_str(
            "\n[body]\nkind = \"moving\"\nmass = 60\nfriction = 0\n\n[shape]\nform = \"capsule\"\nsize = [0.6, 1.8]\n",
        );
        texts.get_mut("scripts/app.koto").unwrap().push_str(
            "\n\nexport on_kit = |me, msg|\n  me.make 'plate', {'node.place': (0, 20, 0)}\n  for i in 0..60\n    me.make 'crate', {'node.place': (30 + i % 10 * 3, 21, i / 10 * 3)}\n  for i in 0..20\n    me.make 'parked', {'node.place': (-5 - i % 5 * 5, 21.1, i / 5 * 8)}\n  me.find('walker1').set 'node.place', (0, 21.2, 0)\n",
        );
        for (name, text) in [
            (
                "plate",
                "[body]\nkind = \"fixed\"\n\n[shape]\nform = \"box\"\nsize = [600, 1, 600]\n",
            ),
            (
                "crate",
                "[body]\nkind = \"moving\"\n\n[shape]\nform = \"box\"\nsize = [1, 1, 1]\n",
            ),
            (
                "parked",
                "[body]\nkind = \"moving\"\n\n[car]\nname = \"coupe\"\nhandbrake = 1\n\n[child.hull]\nnode.place = [0, 0.4, 0]\nshape.form = \"box\"\nshape.size = [1.7, 0.8, 4]\n",
            ),
        ] {
            texts.insert(format!("nodes/{name}.toml"), text.into());
        }
    });
    let app = world.host.app_mut().unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "kit", []);
    world.steps(400);
    world.guest.feel(1, "KeyD", 1.0);
    world.steps(60);
    let moving = [&world.host, &world.guest].map(|s| s.app().unwrap().moving());
    println!("{moving:?} of 81 move");
    assert!(moving.iter().all(|m| *m <= 3), "{moving:?}");
}

/// A walker with a body on a wide plate, and then what `kit` makes with these nodes.
fn plate(kit: &str, nodes: &[(&str, &str)]) -> Slow {
    let mut world = Slow::with("plaza", true, (4, 0), &|texts| {
        *texts.get_mut("scripts/walker.koto").unwrap() = BODY.into();
        texts.get_mut("nodes/walker.toml").unwrap().push_str(
            "\n[body]\nkind = \"moving\"\nmass = 60\nfriction = 0\n\n[shape]\nform = \"capsule\"\nsize = [0.6, 1.8]\n",
        );
        let app = texts.get_mut("scripts/app.koto").unwrap();
        *app += "\n\nexport on_kit = |me, msg|\n  me.make 'plate', {'node.place': (0, 20, 0)}\n  me.find('walker1').set 'node.place', (0, 21.5, 0)\n";
        *app += kit;
        let plate = "[body]\nkind = \"fixed\"\n\n[shape]\nform = \"box\"\nsize = [100, 1, 100]\n";
        texts.insert("nodes/plate.toml".into(), plate.into());
        for (name, text) in nodes {
            texts.insert((*name).into(), (*text).into());
        }
    });
    let app = world.host.app_mut().unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "kit", []);
    world.steps(60);
    world
}

/// What moves far away is where the host has it. To simulate it here too would only make ground
/// under it.
#[test]
fn a_guest_does_not_simulate_what_moves_far_away() {
    let ball = "[body]\nkind = \"moving\"\n\n[shape]\nform = \"ball\"\nsize = 0.5\n";
    let kit = "
  for i in 0..20
    me.make 'round', {name: 'round{i}', 'node.place': (i % 5 * 2 + 3, 22, i / 5 * 2)}

export on_away = |me, msg|
  for i in 0..20
    me.find('round{i}').set 'node.place', (400 + i * 3, 3000, 0)

export on_back = |me, msg|
  me.find('round0').set 'node.place', (2, 40, 0)
";
    let mut world = plate(kit, &[("nodes/round.toml", ball)]);
    world.steps(300);
    let post = |world: &mut Slow, what: &str| {
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, what, []);
    };
    let moving = |world: &Slow| [&world.host, &world.guest].map(|s| s.app().unwrap().moving());
    post(&mut world, "away");
    world.steps(30);
    let [host, guest] = moving(&world);
    assert!(
        host >= 20 && guest <= 1,
        "{host} move, {guest} with the guest"
    );
    // They fall there as the host says.
    let [_, high] = world.places("round3");
    assert!(high[1] < 2999.5, "{high:?}");

    // One that comes is simulated again, and falls on.
    post(&mut world, "back");
    world.steps(40);
    let [_, guest] = moving(&world);
    assert!((1..=3).contains(&guest), "{guest}");
    world.steps(200);
    let [there, here] = world.places("round0");
    assert!(
        (there[1] - 21.5).abs() < 0.1 && world.far("round0") < 0.1,
        "{there:?} {here:?}"
    );
}

/// To know when a body is needed must not make its model.
#[test]
fn a_guest_makes_no_models_of_what_waits() {
    let tower = "
export make = |m|
  m.rod 'y', (0, 8, 0), 14, 16, m.accent
  m.part 'top', (0, 16, 0), || m.box (0, 20, 0), (8, 8, 8), m.accent
";
    let node = "[model]\nname = \"tower\"\naccent = \"stone\"\n\n[body]\nkind = \"fixed\"\n\n[shape]\nform = \"model\"\n\n[part.top]\nnode.turn = [0, 45, 0]\n";
    let kit = "
  for i in 0..12
    me.make 'tower', {name: 'tower{i}', 'node.place': (300 + i * 20, 21, 0), 'model.seed': i}

export on_go = |me, msg|
  me.make 'plate', {'node.place': (300, 20, 0)}
  me.find('walker1').set 'node.place', (297, 21.5, 0)
";
    let files = [("models/tower.koto", tower), ("nodes/tower.toml", node)];
    let mut world = plate(kit, &files);
    let before = world.guest.app().unwrap().waiting();
    assert!(before >= 12, "{before} wait");

    let app = world.host.app_mut().unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "go", []);
    world.steps(20);
    let after = world.guest.app().unwrap().waiting();
    assert!(
        after < before && after >= 8,
        "only what is near has its model: {after} wait"
    );
    // It walks against the first one, and would be past 299.5 if nothing was there.
    world.guest.feel(1, "KeyD", 1.0);
    world.steps(40);
    let [there, here] = world.places("walker1");
    assert!(
        (298.8..299.2).contains(&here[0]),
        "it stops there: {here:?}"
    );
    assert!((there[0] - here[0]).abs() < 0.05, "{there:?} {here:?}");
}

/// A guest makes what is far away solid when someone comes near it, or a ray does.
#[test]
fn a_guest_makes_bodies_when_they_are_needed() {
    let mut world = Slow::with("plaza", true, (4, 0), &|texts| {
        let look = "
  met = space.ray (at[0], at[1] + 1, at[2]), (0, 0, -1), 500, {without: me}
  me.set 'sees', if met then met.far else -1
";
        *texts.get_mut("scripts/walker.koto").unwrap() = format!("{BODY}{look}");
        texts.get_mut("nodes/walker.toml").unwrap().push_str(
            "\n[body]\nkind = \"moving\"\nmass = 60\nfriction = 0\n\n[shape]\nform = \"capsule\"\nsize = [0.6, 1.8]\n",
        );
        texts.get_mut("scripts/app.koto").unwrap().push_str(
            "

export on_kit = |me, msg|
  me.make 'plate', {'node.place': (0, 20, 0)}
  for i in 0..30
    me.make 'wall', {name: 'wall{i}', 'node.place': (300, 21, i * 15)}
  me.make 'door', {name: 'door', 'node.place': (299, 21, -9)}
  me.make 'wall', {name: 'seen', 'node.place': (0, 21, -400)}
  me.find('walker1').set 'node.place', (0, 21.5, 0)

export on_go = |me, msg|
  me.find('walker1').set 'node.place', (296, 21.5, 0)

export on_bring = |me, msg|
  me.find('wall29').set 'node.place', (292, 21, 0)
",
        );
        for (name, text) in [
            (
                "plate",
                "[body]\nkind = \"fixed\"\n\n[shape]\nform = \"box\"\nsize = [1200, 1, 1200]\n",
            ),
            (
                "wall",
                "[child.stone]\nshape.form = \"box\"\nshape.size = [1, 3, 14]\n\n[body]\nkind = \"fixed\"\n",
            ),
            (
                "door",
                "[body]\nkind = \"moving\"\n\n[shape]\nform = \"box\"\nsize = [0.2, 2, 1]\n\n[joint]\nform = \"hinge\"\nwith = \"wall0\"\n",
            ),
        ] {
            texts.insert(format!("nodes/{name}.toml"), text.into());
        }
    });
    let post = |world: &mut Slow, what: &str| {
        let app = world.host.app_mut().unwrap();
        let root = app.tree().root().unwrap();
        app.post(root, what, []);
    };
    let bodies = |world: &Slow| [&world.host, &world.guest].map(|s| s.app().unwrap().bodies());
    let sees = |s: &Session| {
        let app = s.app().unwrap();
        let tree = app.tree();
        let id = tree.find(tree.root().unwrap(), "walker1").unwrap();
        tree.get(id, "sees").and_then(Value::number).unwrap()
    };
    post(&mut world, "kit");
    world.steps(120);
    let [host, guest] = bodies(&world);
    println!("{host} bodies, {guest} with the guest");
    assert!(host >= 34 && guest <= 5, "{host} {guest}");
    for side in [&world.host, &world.guest] {
        let far = sees(side);
        assert!((far - 393.0).abs() < 0.1, "a ray meets what is far: {far}");
    }

    // It walks against a wall there, and then against one that has just come.
    let wrong = |world: &mut Slow, key: &str| {
        world.guest.feel(1, key, 1.0);
        for _ in 0..90 {
            world.steps(1);
        }
        let [_, guest] = world.places("walker1");
        let far = world.far("walker1");
        world.guest.feel(1, key, 0.0);
        world.steps(60);
        (guest[0], far)
    };
    post(&mut world, "go");
    world.steps(30);
    let (at, far) = wrong(&mut world, "KeyD");
    assert!((at - 298.9).abs() < 0.05 && far < 0.02, "{at} {far}");
    let [_, guest] = bodies(&world);
    assert!(guest > 7, "the door hangs there, too: {guest}");
    assert!(world.far("door") < 0.01, "{:?}", world.places("door"));
    post(&mut world, "bring");
    world.steps(30);
    let (at, far) = wrong(&mut world, "KeyA");
    assert!((at - 293.1).abs() < 0.05 && far < 0.02, "{at} {far}");
}

#[test]
fn a_private_collision_is_sent_once_to_the_right_guest() {
    let mut world = open("plaza", |texts| {
        let nodes = texts.get_mut("nodes/app.toml").unwrap();
        *nodes = nodes.replace(
            "body.bounce = 0.8",
            "body.bounce = 0\nsound.contacts = true\nnode.for = 1",
        );
    });
    let guests = [world.guest("Ann"), world.guest("Ben")];
    let mut hearings = [Hearing::default(), Hearing::default()];
    let mut count = [0; 2];
    for _ in 0..90 {
        world.steps(1);
        for at in guests {
            let app = world.guests[at].session.app_mut().unwrap();
            count[at] += hearings[at].listen(app, None).shots.len();
        }
    }
    assert_eq!(count, [1, 0]);
}

/// What came of an edit, a second after the one before it.
fn edit(world: &mut World, at: usize, edit: Edit) -> Result<Done, String> {
    world.steps(61);
    edit_now(world, at, edit)
}

fn edit_now(world: &mut World, at: usize, edit: Edit) -> Result<Done, String> {
    let number = world.guests[at].session.as_guest().unwrap().edit(edit);
    world.steps(2);
    let done = world.guests[at].session.as_guest().unwrap().edited(number);
    done.expect("it was answered")
}

fn admit(world: &mut World, at: usize, account: &str) {
    world.cut(at);
    world.connect(at);
    let (host, _) = world.host.as_host().unwrap();
    host.admits_editor(world.links, account);
    world.steps(4);
}

/// A row of crates on the floor, from a place on to the east, each half a metre wide.
fn crates(layer: Id, from: i32, count: i32) -> Edit {
    let block = Block {
        id: "crate".into(),
        states: String::new(),
    };
    Edit::Write {
        layer,
        blocks: vec![block],
        bricks: (0..count).map(|n| (4, [from + n * 16, 16, 0], 1)).collect(),
    }
}

fn block_at(world: &World, layer: Id, x: i32) -> Option<String> {
    let app = world.host.app().unwrap();
    let brick = app.brick_at(layer, [x, 16, 0])?;
    Some(app.named(brick.number)?.0)
}

fn ball(up: Id) -> Edit {
    let one = |x: f64| Planted {
        kind: "ball".into(),
        at: [x, 1.0, 2.0],
        turn: [0.0, 90.0, 0.0],
    };
    Edit::Plant {
        up,
        things: vec![one(1.0), one(2.0)],
    }
}

/// The plaza, with a kind of thing that one can place.
fn site(script: &str) -> (World, Id) {
    let world = open("plaza", |texts| {
        let ball = "[model]\nname = \"ball\"\nmaterial = \"stone\"\n";
        texts.insert("nodes/ball.toml".into(), ball.into());
        let cart = "\n[child.cart]\nmodel.name = \"ball\"\nmodel.material = \"wood\"\n\n[child.cart.child.wheel]\nmodel.name = \"ball\"\nmodel.material = \"wood\"\n";
        texts.get_mut("nodes/app.toml").unwrap().push_str(cart);
        texts
            .get_mut("scripts/app.koto")
            .unwrap()
            .push_str(&format!("\n{script}"));
    });
    let root = world.host.app().unwrap().tree().root().unwrap();
    (world, root)
}

#[test]
fn an_admin_changes_the_world_and_takes_that_back() {
    let (mut world, root) = site("");
    let [ann, ben] = [world.guest("Ann"), world.guest("Ben")];
    assert!(!world.guests[ann].session.as_guest().unwrap().may_edit());
    admit(&mut world, ann, "ann-key");
    assert!(world.guests[ann].session.as_guest().unwrap().may_edit());
    assert!(!world.guests[ben].session.as_guest().unwrap().may_edit());

    let wrote = edit(&mut world, ann, crates(root, 0, 3)).unwrap();
    assert_eq!(block_at(&world, root, 32).as_deref(), Some("crate"));
    let planted = edit(&mut world, ann, ball(root)).unwrap();
    assert_eq!(planted.made.len(), 2);
    let gone = edit(&mut world, ann, Edit::Pull(vec![planted.made[0]])).unwrap();
    assert!(!world.app().tree().has(planted.made[0]));
    edit(&mut world, ann, Edit::Undo(gone.number)).unwrap();
    let turn = world
        .app()
        .tree()
        .get(planted.made[0], "node.turn")
        .cloned();
    assert_eq!(turn, Some([0.0, 90.0, 0.0].into()));

    // Somebody else builds where a crate was: that stays, and the rest goes.
    let other = Edit::Write {
        layer: root,
        blocks: vec![Block {
            id: "floor".into(),
            states: String::new(),
        }],
        bricks: vec![(4, [16, 16, 0], 1)],
    };
    admit(&mut world, ben, "ben-key");
    edit(&mut world, ben, other).unwrap();
    let why = edit(&mut world, ben, Edit::Undo(wrote.number)).unwrap_err();
    assert!(why.contains("no such edit"), "{why}");
    // It is known by its account, also when it comes back.
    admit(&mut world, ann, "ann-key");
    let undone = edit(&mut world, ann, Edit::Undo(wrote.number)).unwrap();
    assert_eq!((undone.number, undone.left), (wrote.number, 1));
    let row = [0, 16, 32].map(|x| block_at(&world, root, x));
    assert_eq!(row, [None, Some("floor".into()), None]);
    assert!(edit(&mut world, ann, Edit::Undo(wrote.number)).is_err());
    edit(&mut world, ann, Edit::Undo(planted.number)).unwrap();
    assert!(!world.app().tree().has(planted.made[1]));

    let (host, _) = world.host.as_host().unwrap();
    let told = host.take_edits();
    assert_eq!(told.len(), 9, "{told:?}");
    assert!(told[0].starts_with("edit by ann-key \"Ann\": write 3 blocks"));
    assert!(
        told[5].contains("ben-key \"Ben\": undo 1 refused"),
        "{told:?}"
    );
    // Each sees all but the card of the other.
    world.steps(10);
    for at in [ann, ben] {
        assert_eq!(
            world.guests[at].session.app().unwrap().tree().len(),
            world.host.app().unwrap().tree().len() - 1
        );
    }
}

#[test]
fn nobody_else_changes_the_world() {
    let (mut world, root) = site("");
    let [ann, ben] = [world.guest("Ann"), world.guest("Ben")];
    // One whom the server doesn't know is no more than a guest.
    world.cut(ben);
    world.connect(ben);
    let link = world.links;
    world.host.as_host().unwrap().0.visits(link);
    world.steps(4);
    for at in [ann, ben] {
        let why = edit(&mut world, at, crates(root, 0, 1)).unwrap_err();
        assert!(why.contains("you may not"), "{why}");
    }
    assert_eq!(block_at(&world, root, 0), None);

    // An admin may not either, unless the server says so. Who had the right has no way back without it.
    admit(&mut world, ann, "ann-key");
    let wrote = edit(&mut world, ann, crates(root, 0, 1)).unwrap();
    world.cut(ann);
    world.connect(ann);
    let link = world.links;
    world
        .host
        .as_host()
        .unwrap()
        .0
        .admits_admin(link, "ann-key");
    world.steps(4);
    assert!(!world.guests[ann].session.as_guest().unwrap().may_edit());
    for one in [Edit::Undo(wrote.number), crates(root, 64, 1)] {
        let why = edit(&mut world, ann, one).unwrap_err();
        assert!(why.contains("you may not"), "{why}");
    }
    assert!(block_at(&world, root, 0).is_some());
}

#[test]
fn who_gets_into_a_thing_while_the_app_is_asked_stays() {
    let (mut world, root) = site(
        "export on_edit = |me, msg|
  if msg.how == 'undo'
    me.find('card').move_to msg.nodes[0]
",
    );
    let ann = world.guest("Ann");
    admit(&mut world, ann, "ann-key");
    let planted = edit(&mut world, ann, ball(root)).unwrap();
    let undone = edit(&mut world, ann, Edit::Undo(planted.number)).unwrap();
    assert_eq!(undone.left, 1);
    let app = world.host.app().unwrap();
    let there = planted.made.iter().map(|id| app.tree().has(*id));
    assert_eq!(there.collect::<Vec<_>>(), [true, false]);
}

#[test]
fn edits_have_limits() {
    let (mut world, root) = site("");
    let ann = world.guest("Ann");
    admit(&mut world, ann, "");
    let floor = |level: u8, at: [i32; 3], block: u16| Edit::Write {
        layer: root,
        blocks: vec![Block {
            id: "floor".into(),
            states: String::new(),
        }],
        bricks: vec![(level, at, block)],
    };
    let thing = |kind: &str, at: [f64; 3]| Edit::Plant {
        up: root,
        things: vec![Planted {
            kind: kind.into(),
            at,
            turn: [0.0; 3],
        }],
    };
    let find = |world: &World, name: &str| {
        let app = world.host.app().unwrap();
        let tree = app.tree();
        tree.find(root, name).unwrap()
    };
    let (walker, sun) = (find(&world, "walker1"), find(&world, "sun"));
    let wheel = {
        let app = world.host.app().unwrap();
        let cart = app.tree().find(root, "cart").unwrap();
        app.tree().find(cart, "wheel").unwrap()
    };
    let refused = [
        (floor(20, [0; 3], 0), "size"),
        (floor(255, [0; 3], 0), "size"),
        (floor(4, [i32::MAX, 0, 0], 1), "outside"),
        (floor(4, [i32::MIN, 0, 0], 0), "outside"),
        (floor(4, [0; 3], 2), "no block"),
        (floor(5, [0; 3], 1), "no block"),
        (thing("nothing", [0.0; 3]), "no kind"),
        (thing("app", [0.0; 3]), "no kind"),
        (thing("ball", [f64::NAN, 0.0, 0.0]), "outside"),
        (thing("ball", [0.0, 1e9, 0.0]), "outside"),
        (Edit::Pull(vec![root]), "the world itself"),
        (Edit::Pull(vec![walker]), "belongs to somebody"),
        (Edit::Pull(vec![sun]), "not a thing"),
        (Edit::Pull(vec![wheel]), "is a part of cart"),
        (Edit::Pull(Vec::new()), "nothing"),
    ];
    let before = world.app().save();
    for (one, words) in refused {
        let why = edit(&mut world, ann, one).unwrap_err();
        assert!(why.contains(words), "{why}");
    }
    let nodes = |save: &str| save.matches("walker").count();
    assert_eq!(nodes(&world.app().save()), nodes(&before));

    // One a second, and those that were refused count too.
    edit(&mut world, ann, floor(4, [0, 16, 0], 9)).unwrap_err();
    let why = edit_now(&mut world, ann, floor(4, [0, 16, 0], 1)).unwrap_err();
    assert!(why.contains("a second"), "{why}");
    let wrote = edit(&mut world, ann, floor(4, [0, 16, 0], 1)).unwrap();
    let why = edit_now(&mut world, ann, Edit::Undo(wrote.number)).unwrap_err();
    assert!(why.contains("a second"), "{why}");

    // Not too wide, however few they are.
    let row = |count: i32| Edit::Write {
        layer: root,
        blocks: Vec::new(),
        bricks: (0..count).map(|n| (4, [n * 128, 1024, 0], 0)).collect(),
    };
    let most = MOST_EDIT_CUBES as i32;
    edit(&mut world, ann, row(most)).unwrap();
    let why = edit(&mut world, ann, row(most + 1)).unwrap_err();
    assert!(why.contains("cubes"), "{why}");

    // As many as there can be, and then one more: who sends that is no guest of this kind.
    let many = |count: usize| Edit::Write {
        layer: root,
        blocks: vec![Block {
            id: "floor".into(),
            states: String::new(),
        }],
        bricks: vec![(4, [0, 16, 0], 1); count],
    };
    edit(&mut world, ann, many(MOST_EDIT_BRICKS)).unwrap();
    let too_many = [
        many(MOST_EDIT_BRICKS + 1),
        Edit::Pull(vec![sun; MOST_EDIT_THINGS + 1]),
    ];
    for one in too_many {
        world.steps(61);
        let guest = world.guests[ann].session.as_guest().unwrap();
        guest.take_out();
        guest.edit(one);
        let all = guest.take_out();
        let link = world.links;
        let (host, app) = world.host.as_host().unwrap();
        let heard = all.iter().try_for_each(|b| host.hear(app, link, b));
        assert!(heard.unwrap_err().contains("not a message"));
    }
}

#[test]
fn an_app_can_refuse_an_edit() {
    let (mut world, root) = site(
        "export on_edit = |me, msg|
  if msg.how == 'write' and msg.high[0] > 2
    refuse 'the east is for {people.here()[0].name}'
  if msg.how == 'pull' and msg.nodes[0].get('node.turn')[1] == 90
    refuse 'no'
",
    );
    let ann = world.guest("Ann");
    admit(&mut world, ann, "ann-key");
    edit(&mut world, ann, crates(root, 0, 4)).unwrap();
    let why = edit(&mut world, ann, crates(root, 0, 5)).unwrap_err();
    assert_eq!(why, "the east is for Ann");
    assert_eq!(block_at(&world, root, 64), None);
    let made = edit(&mut world, ann, ball(root)).unwrap().made;
    assert_eq!(edit(&mut world, ann, Edit::Pull(made)).unwrap_err(), "no");
}

#[test]
fn another_version_is_told_so() {
    let mut world = plaza();
    let mut guest = Guest::new(CODE, "Ann", "Ann-0123456789abcdef");
    guest.connected();
    let mut hello = guest.take_out().remove(0).to_vec();
    // Not packed, the first message there is, and then the version.
    assert_eq!(hello[..2], [0, 0]);
    hello[2] -= 1;
    let (host, app) = world.host.as_host().unwrap();
    host.came(1);
    let why = host.hear(app, 1, &hello).unwrap_err();
    assert!(why.contains("another version"), "{why}");
}
