//! An app that runs: it hands messages to actors, one at a time and always in the same order.

use std::{
    cell::{Ref, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use koto::{
    prelude::*,
    runtime::{self, allow, fix, left},
};
use serde::{Deserialize, Serialize};

use crate::{
    components,
    files::Fault,
    host::{self, Doing, Message, Shared, World},
    package::Package,
    tree::{Change, Id, Tree},
    value::Value,
};

pub const STEPS_A_SECOND: f64 = 60.0;
/// Most instructions while an app is loaded, and for all scripts in a step.
const LOADING: u64 = 50_000_000;
const STEP: u64 = 100_000;
/// How far messages that lead to others go in one step.
const ROUNDS: u8 = 8;
/// The version of what `save` writes.
const FORMAT: u32 = 1;

pub struct App {
    package: Rc<Package>,
    world: Shared,
    vm: KotoVm,
    /// What each script exports, by its path.
    scripts: HashMap<String, KMap>,
    /// Those that want `step`, with how often a second. It follows from the tree.
    steppers: BTreeMap<Id, f64>,
}

#[derive(Serialize)]
struct Saving<'a> {
    format: u32,
    id: &'a str,
    version: &'a str,
    world: &'a World,
}

#[derive(Deserialize)]
struct Saved {
    format: u32,
    id: String,
    version: String,
    world: World,
}

impl App {
    /// Opens an app for the first time. `chance` decides all that is left to chance.
    pub fn start(package: Package, chance: u64) -> Result<Self, Vec<Fault>> {
        let mut app = Self::load(package)?;
        let kind = app.package.kinds[&app.package.manifest.root].clone();
        let mut world = app.world.borrow_mut();
        world.chance = chance;
        let mut told = Vec::new();
        let root = world.make(None, &kind, &mut told);
        let made = told.into_iter().map(|id| (id, "made"));
        for (to, what) in made.chain([(root, "start")]) {
            world.queue.push_back(from_engine(to, what, []));
        }
        drop(world);
        app.settle(0, 0);
        Ok(app)
    }

    /// Goes on from what `save` gave.
    pub fn open(package: Package, saved: &str) -> Result<Self, Vec<Fault>> {
        let fault = |text: String| vec![Fault::new("the save", text)];
        let saved: Saved = serde_json::from_str(saved).map_err(|e| fault(e.to_string()))?;
        let (id, version) = (&package.manifest.id, package.manifest.version.clone());
        if saved.format != FORMAT || saved.id != *id {
            let text = format!("is of {}, format {}", saved.id, saved.format);
            return Err(fault(text));
        }
        let mut world = saved.world;
        if !world.tree.sound() {
            return Err(fault("is broken".into()));
        }
        let mut app = Self::load(package)?;
        let kinds = Rc::new(app.package.kinds.clone());
        world.set_kinds(kinds);
        if saved.version != version {
            let root = world.tree.root().expect("a sound tree has one");
            let old = saved.version.as_str().into();
            let message = from_engine(root, "upgrade", [("version", old)]);
            world.queue.push_front(message);
        }
        for id in world.tree.ids() {
            app.steppers.extend(rate(&world.tree, id).map(|r| (id, r)));
        }
        world.log.append(&mut app.world.borrow_mut().log);
        *app.world.borrow_mut() = world;
        Ok(app)
    }

    /// Runs all scripts once and lets them check the app's files.
    fn load(package: Package) -> Result<Self, Vec<Fault>> {
        let package = Rc::new(package);
        let world: Shared = Rc::new(RefCell::new(World::default()));
        world.borrow_mut().set_kinds(Rc::new(package.kinds.clone()));
        let sources = package.clone();
        let vm = KotoVm::with_settings(KotoVmSettings {
            run_import_tests: false,
            sources: Some(Box::new(move |name| {
                let path = format!("scripts/{name}.koto");
                let text = sources.files.get(&path)?.1.clone();
                Some((path, text))
            })),
            ..Default::default()
        });
        host::prelude(vm.prelude(), &world, &package);
        let mut app = Self {
            package,
            world,
            vm,
            scripts: HashMap::new(),
            steppers: BTreeMap::new(),
        };
        allow(LOADING);
        let mut faults = Vec::new();
        let paths: Vec<String> = app.package.files.keys().cloned().collect();
        for path in paths {
            let name = path.strip_prefix("scripts/");
            let Some(name) = name.and_then(|n| n.strip_suffix(".koto")) else {
                continue;
            };
            match app.exports(name) {
                Ok(exports) => {
                    app.check(&path, &exports, &mut faults);
                    app.scripts.insert(path, exports);
                }
                Err(error) => faults.push(app.fault(&path, &error)),
            }
        }
        // From here on, what scripts hold is the same for all actors and in every save.
        for held in [app.vm.prelude(), app.vm.exports()] {
            fix(&held.clone().into());
        }
        for (path, exports) in &app.scripts {
            if !fix(&exports.clone().into()) {
                let text = "holds an iterator, which can be used only once: add .to_list()";
                faults.push(Fault::new(app.package.label(path), text));
            }
        }
        // The same one comes from each script that imports the one with the fault.
        faults.sort();
        faults.dedup();
        if faults.is_empty() {
            Ok(app)
        } else {
            Err(faults)
        }
    }

    fn exports(&mut self, name: &str) -> runtime::Result<KMap> {
        let text = format!("import '{name}'");
        let settings = CompilerSettings::default();
        let chunk = ModuleLoader::default().compile_script(&text, None, settings)?;
        match self.vm.run(chunk)? {
            KValue::Map(exports) => Ok(exports),
            _ => unreachable!("a module is a map"),
        }
    }

    fn check(&mut self, path: &str, exports: &KMap, faults: &mut Vec<Fault>) {
        let Some(check) = exports.get("on_check") else {
            return;
        };
        let label = self.package.label(path);
        let odd = || Fault::new(&label, "`on_check` must give a list of texts");
        match self.vm.call_function(check, &[]) {
            Ok(value) => match host::from_koto(&value) {
                Ok(Value::Null) => {}
                Ok(Value::List(list)) => {
                    let texts = list.iter().map(|v| match v.text() {
                        Some(text) => Fault::new(&label, text),
                        None => odd(),
                    });
                    faults.extend(texts);
                }
                _ => faults.push(odd()),
            },
            Err(error) => faults.push(self.fault(path, &error)),
        }
    }

    /// An error of Koto, with the file and the line where it came up.
    fn fault(&self, path: &str, error: &runtime::Error) -> Fault {
        let place = error.trace.iter().find_map(|frame| {
            let path = frame.chunk.path.as_ref()?;
            let span = frame.chunk.debug_info.get_source_span(frame.instruction)?;
            Some((path.to_string(), span.start.line + 1))
        });
        let text = error.error.to_string();
        let text: Vec<&str> = text.split_whitespace().collect();
        let (path, line) = match place {
            Some((path, line)) => (path, Some(line)),
            None => (path.to_owned(), None),
        };
        Fault {
            file: self.package.label(&path),
            line,
            text: text.join(" "),
        }
    }

    pub fn package(&self) -> &Package {
        &self.package
    }

    pub fn tree(&self) -> Ref<'_, Tree> {
        Ref::map(self.world.borrow(), |w| &w.tree)
    }

    /// What scripts have written, and their faults.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.world.borrow_mut().log)
    }

    /// Whether a script has asked to save since this was last asked.
    pub fn wants_save(&mut self) -> bool {
        std::mem::take(&mut self.world.borrow_mut().save)
    }

    /// All that the next steps depend on.
    pub fn save(&self) -> String {
        let saving = Saving {
            format: FORMAT,
            id: &self.package.manifest.id,
            version: &self.package.manifest.version,
            world: &self.world.borrow(),
        };
        serde_json::to_string(&saving).expect("all of it can be written")
    }

    /// Sends a message as the engine. It is handled in the next step.
    pub fn post(&mut self, to: Id, what: &str, with: impl IntoIterator<Item = (String, Value)>) {
        let mut message = from_engine(to, what, []);
        message.with = with.into_iter().collect();
        self.world.borrow_mut().queue.push_back(message);
    }

    fn tell_root(&mut self, what: &str, person: i64) {
        let root = self.tree().root().expect("an app has a root");
        self.post(root, what, [("person".into(), person.into())]);
    }

    pub fn join(&mut self, person: i64) {
        self.tell_root("join", person);
    }

    pub fn leave(&mut self, person: i64) {
        self.tell_root("leave", person);
    }

    /// A person presses a button or lets it go. All nodes with that `input.person` are told.
    pub fn press(&mut self, person: i64, action: &str, down: bool) {
        let what = if down { "pressed" } else { "released" };
        let wanted = Value::Int(person);
        let tree = self.tree();
        let of_person = |id: &Id| tree.get(*id, "input.person") == Some(&wanted);
        let to: Vec<Id> = tree.ids().filter(of_person).collect();
        drop(tree);
        for id in to {
            self.post(id, what, [("action".into(), action.into())]);
        }
    }

    /// Is there anything to do without someone pressing something? If not, no step is needed.
    pub fn awake(&self) -> bool {
        let world = self.world.borrow();
        !(world.queue.is_empty() && world.later.is_empty() && self.steppers.is_empty())
    }

    /// 1/60 s. Gives all that has changed in the tree.
    pub fn step(&mut self) -> Vec<Change> {
        self.gather();
        let mut spent = 0;
        while spent < STEP {
            let mut world = self.world.borrow_mut();
            // Those that wait are in the order of their rounds.
            if world.queue.front().is_none_or(|m| m.round >= ROUNDS) {
                break;
            }
            let message = world.queue.pop_front().expect("it was seen");
            drop(world);
            spent += self.handle(message);
        }
        self.world.borrow_mut().tree.take_changes()
    }

    /// What is to be done in this step: first what was left, then what is due, then `step`.
    fn gather(&mut self) {
        let mut world = self.world.borrow_mut();
        let world = &mut *world;
        world.now += 1;
        world.weigh();
        let mut behind = BTreeSet::new();
        for message in &mut world.queue {
            message.round = 0;
            if message.what == "step" && message.from.is_none() {
                behind.insert(message.to);
            }
        }
        let now = world.now;
        let mut due: Vec<_> = world.later.extract_if(.., |(at, _)| *at <= now).collect();
        due.sort_by_key(|(at, _)| *at);
        for (_, mut message) in due {
            message.round = 0;
            world.queue.push_back(message);
        }
        for (&id, &rate) in &self.steppers {
            let count = |step: u64| (step as f64 * rate / STEPS_A_SECOND).floor();
            // One that has not handled its last step gets no other: they would pile up.
            if count(now) > count(now - 1) && !behind.contains(&id) {
                let seconds = Value::Float(1.0 / rate);
                let message = from_engine(id, "step", [("seconds", seconds)]);
                world.queue.push_back(message);
            }
        }
    }

    /// Lets an actor handle a message, whole or not at all. Gives the instructions it took.
    fn handle(&mut self, message: Message) -> u64 {
        let world = self.world.borrow();
        let text = |name| world.tree.get(message.to, name).and_then(Value::text);
        let Some(path) = text("script.file").map(str::to_owned) else {
            let line = (message.from.is_some() && world.tree.has(message.to)).then(|| {
                format!(
                    "{} has no script for {}",
                    world.called(message.to),
                    message.what
                )
            });
            drop(world);
            if let Some(line) = line {
                self.world.borrow_mut().log(line);
            }
            return 0;
        };
        let limit = world.tree.get(message.to, "script.limit");
        let limit = limit.and_then(Value::number);
        drop(world);
        let limit = limit.map_or(components::MESSAGE as u64, |n| n as u64);
        let name = format!("on_{}", message.what);
        let Some(handler) = self.scripts.get(&path).and_then(|s| s.get(name.as_str())) else {
            // The engine tells much that no one needs. An actor that sends expects a listener.
            if message.from.is_some() {
                let mut world = self.world.borrow_mut();
                let called = world.called(message.to);
                world.log(format!("{path}: {called} has no {name}"));
            }
            return 0;
        };

        let with = host::map_to_koto(&self.world, &message.with);
        with.insert("what", message.what.as_str());
        let from = message.from.map_or(Value::Null, Value::Node);
        with.insert("from", host::to_koto(&self.world, &from));
        let me = host::to_koto(&self.world, &Value::Node(message.to));
        let mut world = self.world.borrow_mut();
        let (mark, chance) = (world.tree.mark(), world.chance);
        world.doing = Some(Doing {
            actor: message.to,
            round: message.round,
            out: Vec::new(),
            later: Vec::new(),
            watches: Vec::new(),
            save: false,
            refusal: None,
        });
        drop(world);

        allow(limit);
        let result = self.vm.call_function(handler, &[me, with.into()]);
        let spent = limit - left();

        let mut world = self.world.borrow_mut();
        let doing = world.doing.take().expect("it was put there");
        // A script that catches the error of `refuse` has refused all the same.
        let failed = match (doing.refusal, result) {
            (Some(why), _) => Some((Some(why), None)),
            (None, Err(error)) => Some((None, Some(error))),
            (None, Ok(_)) => None,
        };
        let Some((refusal, error)) = failed else {
            world.queue.extend(doing.out);
            world.later.extend(doing.later);
            world.save |= doing.save;
            drop(world);
            self.settle(mark, message.round);
            // They count from now on, not for what this message has changed.
            let world = &mut *self.world.borrow_mut();
            let here = |(of, _, by): &(Id, String, Id)| world.tree.has(*of) && world.tree.has(*by);
            let watches = doing.watches.into_iter().filter(here);
            world.watches.extend(watches);
            return spent;
        };
        world.tree.undo(mark);
        world.chance = chance;
        let called = world.called(message.to);
        if let Some(error) = error {
            drop(world);
            let fault = self.fault(&path, &error);
            let line = format!("{fault} ({name} of {called})");
            self.world.borrow_mut().log(line);
        } else if let Some(why) = refusal {
            match message.from {
                // No answer to an answer: two could go on refusing each other for ever.
                Some(from) if message.what != "refused" => {
                    let with = [
                        ("of", message.what.as_str().into()),
                        ("why", why.as_str().into()),
                    ];
                    let mut answer = from_engine(from, "refused", with);
                    answer.from = Some(message.to);
                    answer.round = message.round.saturating_add(1);
                    world.queue.push_back(answer);
                }
                _ => world.log(format!("{called} refused {}: {why}", message.what)),
            }
        }
        spent
    }

    /// What follows from changes that stay.
    fn settle(&mut self, mark: usize, round: u8) {
        let mut world = self.world.borrow_mut();
        let world = &mut *world;
        let seen = if world.watches.is_empty() {
            Vec::new()
        } else {
            host::seen(world, world.tree.since(mark), round)
        };
        world.queue.extend(seen);
        for change in world.tree.since(mark) {
            match change {
                Change::Set { id, name, .. } if name == "script.step" => {
                    match rate(&world.tree, *id) {
                        Some(rate) => _ = self.steppers.insert(*id, rate),
                        None => _ = self.steppers.remove(id),
                    }
                }
                Change::Gone { id, .. } => {
                    world.watches.retain(|(of, _, by)| of != id && by != id);
                }
                _ => {}
            }
        }
    }
}

fn rate(tree: &Tree, id: Id) -> Option<f64> {
    let rate = tree.get(id, "script.step")?.number()?;
    (rate > 0.0).then_some(rate)
}

fn from_engine<const N: usize>(to: Id, what: &str, with: [(&str, Value); N]) -> Message {
    Message {
        to,
        from: None,
        what: what.to_owned(),
        with: with.map(|(k, v)| (k.to_owned(), v)).into(),
        round: 0,
    }
}
