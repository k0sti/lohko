//! An app that runs: it hands messages to actors, one at a time and always in the same order.

use std::{
    cell::{Ref, RefCell, RefMut},
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use koto::{
    prelude::*,
    runtime::{allow, fix, left},
};
use serde::Deserialize;

use crate::{
    blocks::{self, Blocks, States},
    cells::Field,
    clips::{self, Playing},
    components,
    files::Fault,
    follow::{self, Sums},
    host::{self, Doing, Message, Shared, World},
    kept::Copied,
    land::Draft,
    models::{Look, Models, VOXELS, whole},
    package::Package,
    physics::Physics,
    picture::Walls,
    place::Frame,
    smooth::Smooth,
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
pub(crate) const FORMAT: u32 = 1;

pub struct App {
    package: Rc<Package>,
    pub(crate) world: Shared,
    vm: KotoVm,
    /// What each script exports, by its path.
    pub(crate) scripts: HashMap<String, KMap>,
    /// Those that want `step`, with how often a second. It follows from the tree.
    steppers: BTreeMap<Id, f64>,
    /// Those whose clips still change something. It follows from the tree too.
    players: BTreeSet<Id>,
    sums: Sums,
    /// What is seen of the blocks of nodes. It follows from them.
    pub(crate) walls: Walls,
    /// Bodies and joints. They follow from the tree too.
    pub(crate) physics: Rc<RefCell<Physics>>,
    /// Whose machine this is, if there are others.
    pub(crate) here: Option<BTreeSet<i64>>,
    /// Where things are drawn, which is not only where they are.
    pub(crate) smooth: Smooth,
    /// Messages are handled ahead of the host, and count only for the tree. See ahead.rs.
    pub(crate) ahead: bool,
}

#[derive(Deserialize)]
struct Saved {
    format: u32,
    id: String,
    version: String,
    #[serde(default)]
    digest: u64,
    #[serde(default)]
    blocks: BTreeMap<u16, (u8, String, States)>,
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
        let root = world.make(None, &kind, &mut told).map_err(|text| {
            vec![Fault::new(
                app.package.home(&app.package.manifest.root),
                text,
            )]
        })?;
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
        {
            let new = app.world.borrow();
            world.models = new.models.clone();
            world.blocks = new.blocks.clone();
            world.sets = new.sets.clone();
            world.actions = new.actions.clone();
            world.sounds = new.sounds.clone();
            world.package = new.package.clone();
        }
        let mut numbers = BTreeMap::new();
        for (old, (level, id, states)) in &saved.blocks {
            match world.blocks.read(id, *level, states) {
                Some(new) => _ = numbers.insert(*old, new),
                None => world.log(format!(
                    "the block `{id}` of the save is not there any more"
                )),
            }
        }
        if !world.renumber(&numbers) {
            return Err(fault("is broken".into()));
        }
        let ids: Vec<Id> = world.tree.ids().collect();
        let looks = ids.iter().filter_map(|id| Look::of(&world.tree, *id));
        let faults = looks.filter_map(|look| world.models.get(&look).err());
        let mut faults: Vec<Fault> = faults.collect();
        if !faults.is_empty() {
            faults.sort();
            faults.dedup();
            return Err(faults);
        }
        // Towns and what is around them are as the files say, and no script can change them. What
        // was built in the land stays.
        let root = world.tree.root().expect("a sound tree has one");
        let kind = &app.package.kinds[&app.package.manifest.root];
        for name in ["terrain.towns", "terrain.clearings"] {
            let new = kind.properties.get(name).cloned();
            world.tree.set(root, name, new);
        }
        // Nor does an island stay that they no longer have, or no script could move the world to a map.
        if !kind.properties.contains_key("terrain.island") {
            for name in ["terrain.island", "terrain.island_x", "terrain.island_z"] {
                world.tree.set(root, name, None);
            }
        }
        let other = saved.version != version;
        if other || saved.digest != app.package.digest {
            // Its models may have other parts now.
            let mut told = Vec::new();
            for id in ids {
                // The owner fits all its parts. Fitting a part again would remove its children.
                if world.tree.has(id) && world.tree.get(id, "model.part").is_none() {
                    world.fit(id, &mut told).map_err(fault)?;
                }
            }
            world.refit(&mut told).map_err(fault)?;
            // And its lists other kinds of nodes.
            world.listed.clear();
            for id in told {
                world.queue.push_back(from_engine(id, "made", []));
            }
            if other {
                let root = world.tree.root().expect("a sound tree has one");
                let old = saved.version.as_str().into();
                let message = from_engine(root, "upgrade", [("version", old)]);
                world.queue.push_front(message);
            } else {
                world.log("the models have changed since the save".into());
            }
        }
        for id in world.tree.ids() {
            app.steppers.extend(rate(&world.tree, id).map(|r| (id, r)));
            if plays(&world, id) {
                app.players.insert(id);
            }
        }
        world.input.opened();
        world.log.append(&mut app.world.borrow_mut().log);
        *app.world.borrow_mut() = world;
        app.physics.borrow_mut().open(&mut app.world.borrow_mut());
        app.forget_wishes();
        Ok(app)
    }

    /// The land of the first node that has some, from above, as a picture (PNG) of `side` pixels to
    /// each side. `middle` is in metres from that node, and `wide` the metres along a side.
    pub fn chart(&self, middle: [f64; 2], wide: f64, side: usize) -> Result<Vec<u8>, String> {
        let world = self.world.borrow();
        let mut next: Vec<Id> = world.tree.root().into_iter().collect();
        let mut found = None;
        while let (None, Some(id)) = (&found, next.pop()) {
            found = world.land(id, |lay, _| lay.chart(middle, wide, side));
            next.extend(world.tree.down(id).iter().rev());
        }
        let pixels = found.ok_or("the app has no land")?;
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, side as u32, side as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::High);
        let written = encoder
            .write_header()
            .and_then(|mut w| w.write_image_data(&pixels));
        written.map_err(|e| e.to_string())?;
        Ok(file)
    }

    /// How the first land would be from above with another seed and settings. See [`Draft`].
    pub fn draft(
        &self,
        [seed, settings]: [Value; 2],
        middle: [f64; 2],
        wide: f64,
        side: usize,
    ) -> Result<Draft, String> {
        let world = self.world.borrow();
        world.draft(seed, settings, middle, (wide, side))
    }

    /// The voxels of a model as JSON, with its moving parts at rest: `metre`, how many of them are a
    /// metre, `materials` with their colours, and `runs`. Each run is x, y and z of its first
    /// voxel in the file of the model, how many there are along z, and the number of its material.
    pub fn cells(&self, model: &str) -> Result<String, String> {
        let world = self.world.borrow();
        let look = Look {
            name: model.into(),
            ..Look::default()
        };
        let voxels = world.models.voxels(&look).map_err(|f| f.to_string())?;
        let mut names: Vec<&str> = voxels.values().map(String::as_str).collect();
        names.sort_unstable();
        names.dedup();
        let mut runs: Vec<[i32; 5]> = Vec::new();
        for ([x, y, z], name) in &*voxels {
            let material = names.partition_point(|n| *n < name.as_str()) as i32;
            match runs.last_mut() {
                Some([a, b, c, long, m]) if [*a, *b, *c + *long, *m] == [*x, *y, *z, material] => {
                    *long += 1;
                }
                _ => runs.push([*x, *y, *z, 1, material]),
            }
        }
        let materials = names.iter().map(|name| {
            let of = world.models.material(Some(name));
            let [r, g, b] = of.colour;
            serde_json::json!({
                "name": name,
                "colour": format!("#{r:02x}{g:02x}{b:02x}"),
                "clear": of.clear,
                "glows": of.glows,
            })
        });
        let materials: Vec<_> = materials.collect();
        let all = serde_json::json!({
            "model": model,
            "metre": VOXELS,
            "voxels": voxels.len(),
            "materials": materials,
            "runs": runs,
        });
        Ok(all.to_string())
    }

    /// Becomes another one of the same app, for tests. Who holds nodes of this one finds those of
    /// the other.
    pub(crate) fn become_of(&mut self, new: Self) {
        let world = std::mem::take(&mut *new.world.borrow_mut());
        let physics = std::mem::take(&mut *new.physics.borrow_mut());
        *self.world.borrow_mut() = world;
        *self.physics.borrow_mut() = physics;
        self.steppers = new.steppers;
        self.players = new.players;
        self.walls = Walls::default();
        self.sums = Sums::default();
    }

    /// Runs all scripts once and lets them check the app's files.
    pub(crate) fn load(package: Package) -> Result<Self, Vec<Fault>> {
        Self::load_of(package, false)
    }

    /// For a guest: the host runs the same files, so that their models have no faults. Each is made when
    /// it is needed.
    pub(crate) fn load_for_guest(package: Package) -> Result<Self, Vec<Fault>> {
        Self::load_of(package, true)
    }

    fn load_of(package: Package, guest: bool) -> Result<Self, Vec<Fault>> {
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
        let physics = Rc::new(RefCell::new(Physics::default()));
        host::prelude(vm.prelude(), &world, &package, &physics);
        let names = package.actions.iter().map(|a| a.name.clone());
        world.borrow_mut().actions = Rc::new(names.collect());
        world.borrow_mut().sounds = Rc::new(package.sounds.clone());
        world.borrow_mut().package = Some(package.clone());
        let mut app = Self {
            package,
            world,
            vm,
            scripts: HashMap::new(),
            steppers: BTreeMap::new(),
            players: BTreeSet::new(),
            sums: Sums::default(),
            walls: Walls::default(),
            physics,
            here: None,
            smooth: Smooth::default(),
            ahead: false,
        };
        allow(LOADING);
        let mut faults = Vec::new();
        let mut blocks = Blocks::new(&app.package, &mut faults);
        app.world.borrow_mut().blocks = Rc::new(blocks.clone());
        let paths: Vec<String> = app.package.files.keys().cloned().collect();
        for path in paths {
            let name = path.strip_prefix("scripts/");
            let Some(name) = name.and_then(|n| n.strip_suffix(".koto")) else {
                continue;
            };
            match host::exports(&mut app.vm, name) {
                Ok(exports) => {
                    app.check(&path, &exports, &mut faults);
                    app.scripts.insert(path, exports);
                }
                Err(error) => faults.push(app.package.fault(&path, &error)),
            }
        }
        let mut models = Models::load(&app.package, &mut faults);
        models.waiting = guest;
        // From here on, what scripts hold is the same for all actors and in every save.
        for held in [app.vm.prelude(), app.vm.exports()] {
            fix(&held.clone().into());
        }
        for (path, exports) in &app.scripts {
            if !fix(&exports.clone().into()) {
                faults.push(Fault::new(app.package.label(path), host::ITERATOR));
            }
        }
        if !guest {
            app.looks(&models, &mut faults);
        }
        blocks.models(&app.package, &models, &mut faults);
        let rows = std::mem::take(&mut app.world.borrow_mut().rows);
        let sets = blocks::sets(&app.package, &rows, &blocks, &mut faults);
        app.rules(&sets, &mut faults);
        {
            let mut world = app.world.borrow_mut();
            world.models = Rc::new(models);
            world.blocks = Rc::new(blocks);
            world.sets = Rc::new(sets);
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

    /// Makes the models that the kinds of nodes name, so that their faults come now.
    fn looks(&self, models: &Models, faults: &mut Vec<Fault>) {
        for (file, kind) in &self.package.kinds {
            let label = self.package.home(file);
            for kind in kind.all() {
                let text = |name: &str| {
                    let value = kind.properties.get(name).and_then(Value::text);
                    value.map(str::to_owned)
                };
                if let Some(name) = text("view.model") {
                    let look = Look {
                        name,
                        material: text("view.material"),
                        accent: text("view.accent"),
                        finish: Look::finish(
                            kind.properties.get("view.rough"),
                            kind.properties.get("view.metal"),
                        ),
                        seed: whole(kind.properties.get("view.seed")),
                    };
                    if let Err(fault) = models.get(&look) {
                        let text = format!("its model has a fault: {fault}");
                        faults.push(Fault::new(&label, text));
                    }
                }
                let Some(name) = text("model.name") else {
                    continue;
                };
                let look = Look {
                    name,
                    material: text("model.material"),
                    accent: text("model.accent"),
                    finish: Look::finish(
                        kind.properties.get("model.rough"),
                        kind.properties.get("model.metal"),
                    ),
                    seed: whole(kind.properties.get("model.seed")),
                };
                match models.get(&look) {
                    Ok(made) => {
                        for (name, (line, _)) in &kind.parts {
                            if made.part(name).is_none() {
                                faults.push(Fault {
                                    file: label.clone(),
                                    line: *line,
                                    text: format!("the model {} has no part `{name}`", look.name),
                                });
                            }
                        }
                    }
                    Err(fault) => {
                        let text = format!("its model has a fault: {fault}");
                        faults.push(Fault::new(&label, text));
                    }
                }
            }
        }
    }

    /// Do nodes name only rules that are there?
    fn rules(&self, sets: &blocks::Sets, faults: &mut Vec<Fault>) {
        for (file, kind) in &self.package.kinds {
            for kind in kind.all() {
                let Some(Value::List(names)) = kind.properties.get("cells.rules") else {
                    continue;
                };
                for name in names {
                    let known = name.text().is_some_and(|n| sets.contains_key(n));
                    if !known {
                        let name = name.text().unwrap_or("?");
                        let text = format!(
                            "`cells.rules`: there is no rules/{name}.toml, and no script makes a rule `{name}`"
                        );
                        faults.push(Fault::new(self.package.home(file), text));
                    }
                }
            }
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
            Err(error) => faults.push(self.package.fault(path, &error)),
        }
    }

    pub fn package(&self) -> &Package {
        &self.package
    }

    /// The bytes of a picture in screen/ that was to come later.
    pub fn came(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let pictures = &self.package.style.pictures;
        let picture = pictures.get(name).ok_or("is not a picture of the app")?;
        picture.came(bytes)
    }

    pub(crate) fn world(&self) -> Ref<'_, World> {
        self.world.borrow()
    }

    pub(crate) fn world_mut(&self) -> RefMut<'_, World> {
        self.world.borrow_mut()
    }

    pub fn tree(&self) -> Ref<'_, Tree> {
        Ref::map(self.world.borrow(), |w| &w.tree)
    }

    /// Where a node is in the world.
    pub fn place(&self, id: Id) -> Frame {
        self.world().frame(id)
    }

    /// The block at a place in a node, in metres from it: its id, or `empty`, and its states.
    pub fn block(&self, id: Id, at: [f64; 3]) -> (String, BTreeMap<String, Value>) {
        let world = self.world();
        let found = world.block_at(id, at).ok().flatten();
        let seen = |(number, (_, at))| world.blocks.seen_at(number, at);
        let (name, states) = world.blocks.named(found.map_or(0, seen));
        (name.to_owned(), states)
    }

    /// The material at a place in a node, of a block or of its land. None where nothing is.
    pub fn material(&self, id: Id, at: [f64; 3]) -> Option<String> {
        self.world().material_at(id, at).ok().flatten()
    }

    /// How many blocks of each kind a node has.
    pub fn blocks(&self, id: Id) -> BTreeMap<String, usize> {
        self.world().count(id)
    }

    /// What scripts have written, and their faults.
    pub fn take_log(&mut self) -> Vec<String> {
        let world = &mut *self.world.borrow_mut();
        world.log.extend(world.models.take_log());
        std::mem::take(&mut world.log)
    }

    /// Whether a script has asked to save since this was last asked.
    pub fn wants_save(&mut self) -> bool {
        std::mem::take(&mut self.world.borrow_mut().save)
    }

    /// All that the next steps depend on.
    pub fn save(&self) -> String {
        self.copied().text()
    }

    /// The same, before its text is made. That can be done on another thread.
    pub fn copied(&self) -> Copied {
        Copied::of(&self.package, &self.world.borrow())
    }

    /// Sends a message as the engine. It is handled in the next step.
    pub fn post(&mut self, to: Id, what: &str, with: impl IntoIterator<Item = (String, Value)>) {
        let mut message = from_engine(to, what, []);
        message.with = with.into_iter().collect();
        self.world.borrow_mut().queue.push_back(message);
    }

    /// Tells the root the time of the machine, as `on_clock` with the seconds since 1970.
    pub fn tell_time(&mut self, now: SystemTime) {
        let Some(root) = self.tree().root() else {
            return;
        };
        let since = now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.post(root, "clock", [("seconds".into(), since.into())]);
    }

    /// Goes ahead, at most so many steps, to just before one in which there is something to do.
    /// Gives how many steps that was. Nothing would have happened in them.
    pub fn doze(&mut self, most: u64) -> u64 {
        let later = std::mem::take(&mut self.world.borrow_mut().later);
        let awake = self.awake();
        let mut world = self.world.borrow_mut();
        world.later = later;
        if awake {
            return 0;
        }
        let next = world.later.iter().map(|(at, _)| *at).min();
        let free = next.map_or(most, |at| at.saturating_sub(world.now + 1).min(most));
        world.now += free;
        free
    }

    /// Is there anything to do without someone pressing something? If not, no step is needed.
    pub fn awake(&self) -> bool {
        let world = self.world.borrow();
        if self.package.manifest.rests && world.people.is_empty() {
            return false;
        }
        if world.people.values().any(|p| p.away.is_some()) {
            return true;
        }
        let still = self.steppers.is_empty() && self.players.is_empty();
        let calm = !world.fields.values().any(Field::awake);
        let rests = !self.physics.borrow().awake(&world.tree);
        !(still
            && calm
            && rests
            && !world.input.awake()
            && !world.sounding()
            && !world.waits()
            && !world.talk.awake()
            && world.acts.is_empty()
            && world.queue.is_empty()
            && world.later.is_empty())
    }

    /// How many bodies move by themselves now. Each of them is work in every step.
    pub fn moving(&self) -> usize {
        self.physics.borrow().moving()
    }

    /// How many bodies there are. A guest makes those that are far away when someone comes near.
    pub fn bodies(&self) -> usize {
        self.physics.borrow().bodies()
    }

    /// What is solid within some metres of a place, apart from blocks and ground: each part's node and the two corners
    /// of the box around it.
    pub fn solids_near(&self, at: [f64; 3], far: f64) -> Vec<(Id, [[f64; 3]; 2])> {
        self.physics.borrow().solids_near(at, far)
    }

    /// How many nodes have a model that is not made yet. A guest makes those that are needed.
    pub fn waiting(&self) -> usize {
        let world = self.world.borrow();
        let looks = world.tree.ids().filter_map(|id| Look::of(&world.tree, id));
        looks.filter(|look| world.models.waits(look)).count()
    }

    /// 1/60 s. Gives all that has changed in the tree.
    pub fn step(&mut self) -> Vec<Change> {
        let mark = self.tree().mark();
        self.world.borrow_mut().focus.clear();
        self.gather();
        self.settle(mark, 0);
        lohko_terrain::timing::time(lohko_terrain::timing::Part::Scripts, || {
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
        });
        // Now rules change the blocks, and then bodies move. What that tells comes in the next step.
        let mark = self.tree().mark();
        {
            let world = &mut *self.world.borrow_mut();
            world.rounds();
            for message in self.physics.borrow_mut().step(world, &self.players) {
                if world.room() {
                    world.queue.push_back(message);
                }
            }
        }
        {
            let world = &mut *self.world.borrow_mut();
            self.sums.bind(world);
        }
        if self.lists() {
            self.settle(mark, 0);
            // What lists have made follows from the start.
            let mark = self.tree().mark();
            self.sums.bind(&mut self.world.borrow_mut());
            self.settle(mark, 0);
        } else {
            self.settle(mark, 0);
        }
        self.sums.next_step();
        self.world.borrow_mut().tree.take_changes()
    }

    /// What is to be done in this step: first what was left, then what is due, then `step`.
    fn gather(&mut self) {
        let shared = self.world.clone();
        let world = &mut *shared.borrow_mut();
        world.now += 1;
        world.weigh();
        for (person, name) in world.lost() {
            let root = world.tree.root().expect("an app has a root");
            let with = [("person", person.into()), ("name", name.as_str().into())];
            world.queue.push_back(from_engine(root, "leave", with));
        }
        for (person, action, down) in world.input.step(&self.package.actions) {
            let what = if down { "pressed" } else { "released" };
            let tree = &world.tree;
            let own = |id: &&Id| tree.get(**id, "input.person") == Some(&Value::Int(person));
            let to: Vec<Id> = tree
                .with("input.person")
                .iter()
                .filter(own)
                .copied()
                .collect();
            for id in to {
                let with = [("action", action.as_str().into())];
                world.queue.push_back(from_engine(id, what, with));
            }
        }
        self.acts(world);
        for (id, file) in world.tracks() {
            let with = [("file", file.as_str().into())];
            world.queue.push_back(from_engine(id, "sound_ended", with));
        }
        world.give_up();
        world.talks();
        follow::link(world);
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
        self.players.retain(|id| {
            let Some(made) = world.made(*id) else {
                return false;
            };
            let playing = Playing::all(world.tree.get(*id, "model.clips"));
            let (left, ended) = clips::passed(&made.clips, playing, now as i64);
            let list = left.iter().map(Playing::to_value).collect::<Vec<_>>();
            let list = (!list.is_empty()).then_some(Value::List(list));
            world.tree.set(*id, "model.clips", list);
            for (by, name) in ended {
                let with = [("clip", name.as_str().into()), ("node", Value::Node(*id))];
                world.queue.push_back(from_engine(by, "clip_ended", with));
            }
            left.iter().any(|p| p.goes_on(now as i64))
        });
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
    pub(crate) fn handle(&mut self, message: Message) -> u64 {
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
        world.doing = Some(Doing::of(message.to, message.round, &world));
        drop(world);

        allow(limit);
        let result = self.vm.call_function(handler, &[me, with.into()]);
        let spent = limit - left();

        let mut world = self.world.borrow_mut();
        let mut doing = world.doing.take().expect("it was put there");
        // A script that catches the error of `refuse` has refused all the same.
        let failed = match (doing.refusal.take(), result) {
            (Some(why), _) => Some((Some(why), None)),
            (None, Err(error)) => Some((None, Some(error))),
            (None, Ok(_)) => None,
        };
        if failed.is_none() && self.ahead {
            self.physics.borrow_mut().heard(&mut world, true);
            forget(&mut world, doing);
            return spent;
        }
        let Some((refusal, error)) = failed else {
            world.queue.extend(doing.out);
            // What it has sent after that is still to come.
            for (to, what) in doing.cancels {
                let by = Some(message.to);
                let own = |m: &Message| m.to == to && m.from == by && m.what == what;
                world.later.retain(|(_, m)| !own(m));
            }
            world.later.extend(doing.later);
            world.save |= doing.save;
            world.focus.extend(doing.focus);
            world.asked(message.to, doing.asks);
            self.physics.borrow_mut().heard(&mut world, true);
            drop(world);
            self.settle(mark, message.round);
            // They count from now on, not for what this message has changed.
            let world = &mut *self.world.borrow_mut();
            let here = |(of, _, by): &(Id, String, Id)| world.tree.has(*of) && world.tree.has(*by);
            doing
                .unwatches
                .iter()
                .for_each(|w| _ = world.watches.remove(w));
            let watches = doing.watches.into_iter().filter(here);
            world.watches.extend(watches);
            return spent;
        };
        world.tree.undo(mark);
        self.physics.borrow_mut().heard(&mut world, false);
        world.pushes.truncate(doing.pushes);
        world.chance = chance;
        forget(&mut world, doing);
        let called = world.called(message.to);
        if let Some(error) = error {
            drop(world);
            let fault = self.package.fault(&path, &error);
            if message.from.is_none()
                && let Some(answers) = &mut self.world.borrow_mut().answers
            {
                answers.push(fault.to_string());
            }
            let line = format!("{fault} ({name} of {called})");
            self.world.borrow_mut().log(line);
        } else if let Some(why) = refusal {
            if message.from.is_none()
                && let Some(answers) = &mut world.answers
            {
                answers.push(why);
                return spent;
            }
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
    pub(crate) fn settle(&mut self, mark: usize, round: u8) {
        let mut world = self.world.borrow_mut();
        let world = &mut *world;
        let seen = if world.watches.is_empty() {
            Vec::new()
        } else {
            host::seen(world, world.tree.since(mark), round)
        };
        world.queue.extend(seen);
        let mut heard = BTreeSet::new();
        for change in world.tree.since(mark) {
            match change {
                Change::Set { id, name, .. } if name.starts_with("sound.") => {
                    heard.insert(*id);
                }
                Change::Set { id, name, .. } if name == "script.step" => {
                    match rate(&world.tree, *id) {
                        Some(rate) => _ = self.steppers.insert(*id, rate),
                        None => _ = self.steppers.remove(id),
                    }
                }
                Change::Set { id, name, .. } if name == "model.clips" => {
                    if plays(world, *id) {
                        self.players.insert(*id);
                    }
                }
                Change::Gone { id, .. } => {
                    world.tracks.remove(id);
                    world.talk.forget(*id);
                    heard.remove(id);
                    world.fields.remove(id);
                    world.watches.retain(|(of, _, by)| of != id && by != id);
                }
                _ => {}
            }
        }
        for id in heard {
            world.tune(id);
        }
        world.wake();
    }
}

/// What a message has done besides the tree, and what it pushes, is taken back.
pub(crate) fn forget(world: &mut World, doing: Doing) {
    world.touched.clear();
    for (id, state) in doing.cells {
        if let Some(field) = world.fields.get_mut(&id) {
            field.state = state;
        }
        world.cells_restored(id);
    }
    if let Some(input) = doing.input {
        world.input = input;
    }
    world.fired -= world.shots.len().saturating_sub(doing.shots) as u64;
    world.shots.truncate(doing.shots);
    if let Some(levels) = doing.levels {
        world.levels = levels;
    }
}

pub(crate) fn rate(tree: &Tree, id: Id) -> Option<f64> {
    let rate = tree.get(id, "script.step")?.number()?;
    (rate > 0.0).then_some(rate)
}

/// Does a clip on it still change something?
fn plays(world: &World, id: Id) -> bool {
    let playing = Playing::all(world.tree.get(id, "model.clips"));
    playing.iter().any(|p| p.goes_on(world.now as i64))
}

pub(crate) fn from_engine<const N: usize>(to: Id, what: &str, with: [(&str, Value); N]) -> Message {
    Message {
        to,
        from: None,
        what: what.to_owned(),
        with: with.map(|(k, v)| (k.to_owned(), v)).into(),
        round: 0,
    }
}
