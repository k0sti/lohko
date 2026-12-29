//! Plays the tests of an app, tests/*.koto. A test is a function that an app is given to, in place
//! of people: it presses, waits and looks at the nodes.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

use koto::{
    derive::*,
    prelude::*,
    runtime,
    runtime::{Result as Koto, allow, left},
};

use crate::{
    App, Fault, Package, acts::Act, host, input::Person, outside::Others, tree::Id, value::Value,
};

/// Instructions for one test, besides those of the app.
const MOST: u64 = 4_000_000_000;
/// Steps at once: ten hours.
const LONGEST: f64 = 60.0 * 60.0 * 600.0;

/// Bytes, as much as a program itself has.
const STACK: usize = 8 << 20;

/// A test, and why it failed if it did.
pub struct Played {
    pub name: String,
    pub wrong: Option<String>,
}

#[derive(Clone, KotoCopy, KotoType)]
#[koto(type_name = "App")]
struct Play(Rc<RefCell<App>>, Rc<RefCell<Others>>);

fn whole(args: &[KValue], at: usize, of: &str) -> Koto<i64> {
    match args.get(at) {
        Some(KValue::Number(n)) => Ok(i64::from(*n)),
        _ => runtime_error!("{of} was expected, as a number"),
    }
}

fn text(args: &[KValue], at: usize, of: &str) -> Koto<String> {
    match args.get(at) {
        Some(KValue::Str(text)) => Ok(text.to_string()),
        _ => runtime_error!("{of} was expected, as text"),
    }
}

fn node(args: &[KValue], at: usize) -> Koto<Id> {
    match args.get(at).map(host::from_koto).transpose()? {
        Some(Value::Node(id)) => Ok(id),
        _ => runtime_error!("a node was expected"),
    }
}

impl Play {
    /// Scripts of the app count their own instructions, not those of the test.
    fn with<T>(&self, act: impl FnOnce(&mut App) -> T) -> T {
        let own = left();
        let result = act(&mut self.0.borrow_mut());
        allow(own);
        result
    }

    fn steps(&self, count: f64) {
        self.with(|app| {
            let mut left = count.clamp(0.0, LONGEST) as u64;
            while left > 0 {
                // Waiting for work to be done takes no time where nothing else happens.
                self.1.borrow_mut().tend(app);
                left -= app.doze(left - 1);
                app.step();
                left -= 1;
            }
        });
    }

    fn koto(&self, value: &Value) -> KValue {
        let world = self.0.borrow().world.clone();
        host::to_koto(&world, value)
    }
}

#[koto_impl]
impl Play {
    /// With a map, that says who comes: `name`, `card`, `visitor` and `admin`, as in `people.here()`.
    #[koto_method]
    fn join(&self, args: &[KValue]) -> Koto<KValue> {
        let person = whole(args, 0, "a person")?;
        let mut about = Person::default();
        if let Some(KValue::Map(map)) = args.get(1) {
            for (key, value) in map.data().iter() {
                match (key.to_string().as_str(), value) {
                    ("name", KValue::Str(name)) => about.name = name.to_string(),
                    ("card", KValue::Str(card)) => about.card = card.to_string(),
                    ("visitor", KValue::Bool(visitor)) => about.visitor = *visitor,
                    ("admin", KValue::Bool(admin)) => about.admin = *admin,
                    (key, _) => return runtime_error!("nobody can come with `{key}` like that"),
                }
            }
        }
        self.with(|app| app.join_as(person, about.clone()));
        self.steps(1.0);
        Ok(KValue::Null)
    }

    #[koto_method]
    fn leave(&self, args: &[KValue]) -> Koto<KValue> {
        let person = whole(args, 0, "a person")?;
        self.with(|app| app.leave(person));
        self.steps(1.0);
        Ok(KValue::Null)
    }

    /// Presses an action and lets go, or only one of these.
    #[koto_method]
    fn press(&self, args: &[KValue]) -> Koto<KValue> {
        let person = whole(args, 0, "a person")?;
        let action = text(args, 1, "an action")?;
        let ways = match args.get(2) {
            Some(KValue::Bool(down)) => vec![*down as u8 as f64],
            Some(KValue::Number(far)) => vec![f64::from(far).clamp(-1.0, 1.0)],
            _ => vec![1.0, 0.0],
        };
        for far in ways {
            self.with(|app| app.lean(person, &action, far));
            self.steps(1.0);
        }
        Ok(KValue::Null)
    }

    /// Chooses a button of the 2D tree.
    #[koto_method]
    fn choose(&self, args: &[KValue]) -> Koto<KValue> {
        let (person, node) = (whole(args, 0, "a person")?, node(args, 1)?);
        self.with(|app| app.act(person, node, Act::Chosen));
        self.steps(1.0);
        Ok(KValue::Null)
    }

    /// Writes a text into a field of the 2D tree, and Enter.
    #[koto_method]
    fn write(&self, args: &[KValue]) -> Koto<KValue> {
        let (person, node) = (whole(args, 0, "a person")?, node(args, 1)?);
        let text = text(args, 2, "a text")?;
        self.with(|app| {
            app.act(person, node, Act::Wrote(text));
            app.act(person, node, Act::Confirmed);
        });
        self.steps(1.0);
        Ok(KValue::Null)
    }

    /// The person allows something that app.toml asks for, or no longer.
    #[koto_method]
    fn allow(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "what app.toml asks for")?;
        let yes = !matches!(args.get(1), Some(KValue::Bool(false)));
        self.with(|app| app.allow(&name, yes));
        self.steps(1.0);
        Ok(KValue::Null)
    }

    /// The text of a file of the person's own, or null. With a text, writes it as they would.
    #[koto_method]
    fn doc(&self, args: &[KValue]) -> Koto<KValue> {
        let path = text(args, 0, "the path of a file")?;
        if args.len() > 1 {
            let new = text(args, 1, "a text")?;
            self.1.borrow_mut().docs.0.insert(path, new);
            return Ok(KValue::Null);
        }
        let others = self.1.borrow();
        Ok(others
            .docs
            .0
            .get(&path)
            .map_or(KValue::Null, |t| t.as_str().into()))
    }

    /// A person says something, to whoever listens to them now or next.
    #[koto_method]
    fn speak(&self, args: &[KValue]) -> Koto<KValue> {
        let spoken = (whole(args, 0, "a person")?, text(args, 1, "what they say")?);
        self.1.borrow_mut().spoken.push(spoken);
        self.steps(2.0);
        Ok(KValue::Null)
    }

    /// What the language model will answer, and what it sends, as {point_to: 'Pier'}.
    #[koto_method]
    fn think(&self, args: &[KValue]) -> Koto<KValue> {
        let answer = text(args, 0, "an answer")?;
        let sends = match args.get(1).map(host::from_koto).transpose()? {
            None => Vec::new(),
            Some(Value::Map(map)) => {
                let each = map
                    .iter()
                    .map(|(k, v)| Some((k.clone(), v.text()?.to_owned())));
                each.collect::<Option<_>>()
                    .ok_or("each message has a text")?
            }
            Some(_) => return runtime_error!("messages are a map, as {{point_to: 'Pier'}}"),
        };
        self.1.borrow_mut().thought.push((answer, sends));
        self.steps(2.0);
        Ok(KValue::Null)
    }

    /// All that was said aloud since this was last asked.
    #[koto_method]
    fn said(&self) -> KValue {
        let said = std::mem::take(&mut self.1.borrow_mut().said);
        let all: Vec<KValue> = said.iter().map(|text| text.as_str().into()).collect();
        KValue::Tuple(all.into())
    }

    /// So many steps of 1/60 s, or one.
    #[koto_method]
    fn step(&self, args: &[KValue]) -> Koto<KValue> {
        let count = match args.first() {
            None => 1,
            _ => whole(args, 0, "how many steps")?,
        };
        self.steps(count as f64);
        Ok(KValue::Null)
    }

    #[koto_method]
    fn wait(&self, args: &[KValue]) -> Koto<KValue> {
        let Some(KValue::Number(seconds)) = args.first() else {
            return runtime_error!("seconds were expected");
        };
        self.steps((f64::from(*seconds) * crate::app::STEPS_A_SECOND).ceil());
        Ok(KValue::Null)
    }

    #[koto_method]
    fn root(&self) -> KValue {
        let root = self.0.borrow().tree().root();
        self.koto(&root.map_or(Value::Null, Value::Node))
    }

    /// Sends a message as the engine would, and takes a step. Gives why it was refused, if it was.
    #[koto_method]
    fn send(&self, args: &[KValue]) -> Koto<KValue> {
        let (to, what) = (node(args, 0)?, text(args, 1, "the name of a message")?);
        let with = match args.get(2).map(host::from_koto).transpose()? {
            None => Default::default(),
            Some(Value::Map(map)) => map,
            Some(_) => return runtime_error!("the values are a map, as {{count: 2}}"),
        };
        self.with(|app| {
            app.world_mut().answers = Some(Vec::new());
            app.post(to, &what, with);
            app.step();
        });
        let answers = self.0.borrow().world_mut().answers.take();
        let why = answers.and_then(|all| all.into_iter().next());
        Ok(why.map_or(KValue::Null, |why| why.as_str().into()))
    }

    /// What was written to the log since this was last asked.
    #[koto_method]
    fn log(&self) -> KValue {
        let log = self.0.borrow_mut().take_log();
        let all: Vec<KValue> = log.iter().map(|line| line.as_str().into()).collect();
        KValue::Tuple(all.into())
    }

    /// Saves the app and opens it again from there.
    #[koto_method]
    fn reopen(&self) -> Koto<KValue> {
        let own = left();
        let new = {
            let app = self.0.borrow();
            App::open(app.package().clone(), &app.save())
        };
        allow(own);
        match new {
            Ok(new) => {
                // Nodes that the test holds are of this world.
                let mut app = self.0.borrow_mut();
                app.become_of(new);
                app.able(["say", "hear", "ask"]);
                Ok(KValue::Null)
            }
            Err(faults) => {
                let all: Vec<String> = faults.iter().map(Fault::to_string).collect();
                Err(runtime::Error::from(all.join("\n")))
            }
        }
    }
}

impl KotoObject for Play {}

/// Plays all tests of an app, each in a new one, some of them at the same time. `each` is told of
/// them in their order, as soon as those before them have ended too.
pub fn play(
    package: &Package,
    chance: u64,
    each: &mut dyn FnMut(&Played),
) -> Result<Vec<Played>, Vec<Fault>> {
    let mut tests = Vec::new();
    let files = package.files.iter();
    let files = files.filter(|(path, (from, _))| {
        // Those of kits are played with the apps that kits bring for it.
        path.starts_with("tests/") && path.ends_with(".koto") && from.is_empty()
    });
    for (path, _) in files {
        let app = App::start(package.clone(), chance)?;
        allow(MOST);
        let exports = host::exports(&mut vm(&app), path.trim_end_matches(".koto"));
        let exports = exports.map_err(|e| vec![app.package().fault(path, &e)])?;
        let exports = exports.data();
        let keys = exports.iter().map(|(key, _)| key.to_string());
        let names = keys.filter(|k| k.starts_with("test_"));
        tests.extend(names.map(|test| (path.as_str(), test)));
    }
    let next = AtomicUsize::new(0);
    let (done, ended) = mpsc::channel();
    let work = |done: mpsc::Sender<_>| {
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some((path, test)) = tests.get(at) else {
                return;
            };
            if done
                .send((at, play_one(package, chance, path, test)))
                .is_err()
            {
                return;
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..at_once().min(tests.len()) {
            let (work, done) = (&work, done.clone());
            let thread = thread::Builder::new().stack_size(STACK);
            let started = thread.spawn_scoped(scope, move || work(done));
            started.expect("a thread can be started");
        }
        drop(done);
        let mut all = Vec::new();
        let mut early = BTreeMap::new();
        for (at, played) in ended {
            early.insert(at, played);
            while let Some(played) = early.remove(&all.len()) {
                let played = played?;
                each(&played);
                all.push(played);
            }
        }
        Ok(all)
    })
}

/// How many tests are played at the same time. Other programs, and other apps' tests, run too.
fn at_once() -> usize {
    let threads = thread::available_parallelism().map_or(1, |n| n.get());
    (threads / 4).clamp(1, 8)
}

fn play_one(package: &Package, chance: u64, path: &str, test: &str) -> Result<Played, Vec<Fault>> {
    let name = path.trim_end_matches(".koto");
    let mut app = App::start(package.clone(), chance)?;
    app.able(["say", "hear", "ask"]);
    let (mut vm, package) = (vm(&app), app.package().clone());
    let app = Play(Rc::new(RefCell::new(app)), Rc::default());
    allow(MOST);
    let run = |vm: &mut KotoVm| {
        let exports = host::exports(vm, name)?;
        let function = exports.get(test).unwrap_or(KValue::Null);
        vm.call_function(function, &[KObject::from(app.clone()).into()])
    };
    let wrong = run(&mut vm).err().map(|e| {
        let log = app.0.borrow_mut().take_log();
        let log = log.iter().rev().take(10).rev();
        let log: String = log.map(|line| format!("\n  log: {line}")).collect();
        format!("{}{log}", package.fault(path, &e))
    });
    Ok(Played {
        name: format!("{name}: {test}"),
        wrong,
    })
}

/// Tests see the same nodes and files as the scripts of the app, which run apart from them.
fn vm(app: &App) -> KotoVm {
    let sources = app.package().clone();
    let vm = KotoVm::with_settings(KotoVmSettings {
        run_import_tests: false,
        sources: Some(Box::new(move |name| {
            let path = if name.starts_with("tests/") {
                format!("{name}.koto")
            } else {
                format!("scripts/{name}.koto")
            };
            let text = sources.files.get(&path)?.1.clone();
            Some((path, text))
        })),
        ..Default::default()
    });
    host::prelude(
        vm.prelude(),
        &app.world,
        &Rc::new(app.package().clone()),
        &app.physics,
    );
    vm
}
