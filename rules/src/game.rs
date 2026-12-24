//! The rules of the home ship. Robots collect materials, refine them, build parts and put them
//! on the ship, and one of them can steer it.
//!
//! [`Game::ask`] is the only way in for players: it does all of what is asked, or nothing and
//! tells why. [`Game::step`] lets time pass. What moves and where is up to the physics, which
//! gets the weight and pushes of the ship from here.

use serde::{Deserialize, Serialize};

use crate::{
    power::{self, Cells, Role},
    radio::{Band, Sender},
    states::States,
    store::{Id, Property, Store},
    tree::{Items, Kind, Model, Tree, Work, serves},
    world::{WORLD, World},
};

/// Steps in a second.
pub const RATE: u32 = 60;
/// Side of a cell of the ship, in metres.
pub const CELL: f64 = 0.5;
/// Nothing is farther than this from the first cell of the ship, in cells.
pub const REACH: i32 = 256;
/// Hull blocks of metal that it takes to cross the open sea.
pub const BOW: usize = 12;

/// Of a robot: the number of its player.
pub const PLAYER: Property<i64> = Property::new("player");
/// Of a robot: what it moves on, and what it digs with if it has a tool.
pub const CHASSIS: Property<String> = Property::new("chassis");
pub const TOOL: Property<String> = Property::new("tool");
/// Of a robot that steers: the panel.
pub const HELM: Property<Id> = Property::new("helm");
/// Of a robot that treads: the wheel.
pub const WHEEL: Property<Id> = Property::new("wheel");
/// The part that a robot can tread. Other generators need wind or sun.
pub const TREADWHEEL: &str = "treadwheel";
/// Of a robot that works: `refine/` or `build/` and what, and the step when it is done.
pub const WORK: Property<String> = Property::new("work");
pub const DONE: Property<i64> = Property::new("done");
/// Of a part: what it is, as [`Model`] writes it, and its lowest cell on the ship.
pub const MODEL: Property<String> = Property::new("model");
pub const PLACE: Property<[i32; 3]> = Property::new("place");
/// Of a robot: what is built into it, by item.
const FITTED: &str = "fitted";
/// What a robot must have to be steered from afar.
pub const RECEIVER: &str = "receiver";
/// Of the ship: the place it lies at, if it is not home.
pub const AT: Property<String> = Property::new("at");
pub const HOME: &str = "shore";
/// Of a battery, in joules.
pub const CHARGE: Property<f64> = Property::new("charge");
/// Of a generator: how much of its power it gives now, 0 to 1. Nothing until it is told.
pub const RUNS: Property<f64> = Property::new("runs");
/// Of a part, unless it is of the hull: does it have power?
pub const LIVE: Property<bool> = Property::new("live");
/// Of a propeller or thruster, in newtons. Less than 0 is backwards.
pub const THRUST: Property<f64> = Property::new("thrust");
/// Of the ship: what the one who steers wants. Left and right -1 to 1, up 0 to 1.
pub const LEFT: Property<f64> = Property::new("left");
pub const RIGHT: Property<f64> = Property::new("right");
pub const UP: Property<f64> = Property::new("up");

/// Of a robot or the ship: how many it has of each item.
pub const STOCK: &str = "stock";
/// Of the ship: how many of each item were ever collected or made, whatever the material.
pub const EVER: &str = "ever";
/// Of the ship: the technologies that are known.
pub const KNOWN: &str = "known";
/// Of the ship: joules that are missing from the batteries in its stock.
const MISSING: &str = "missing";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Robot {
    Free,
    /// Attached to a panel.
    Steering,
    /// In a treadwheel.
    Treading,
    /// Refines or builds something.
    Working,
}

#[derive(Clone, Copy, Debug)]
pub enum Does {
    TakesHelm,
    TakesWheel,
    Begins,
    /// Leaves the panel or the wheel, or ends the work.
    LetsGo,
}

impl States for Robot {
    const NAME: &'static str = "robot";
    const ALL: &'static [(Self, &'static str)] = &[
        (Self::Free, "free"),
        (Self::Steering, "steering"),
        (Self::Treading, "treading"),
        (Self::Working, "working"),
    ];
    type Event = Does;

    fn after(self, event: Does) -> Option<Self> {
        match (self, event) {
            (Self::Free, Does::TakesHelm) => Some(Self::Steering),
            (Self::Free, Does::TakesWheel) => Some(Self::Treading),
            (Self::Free, Does::Begins) => Some(Self::Working),
            (Self::Steering | Self::Treading | Self::Working, Does::LetsGo) => Some(Self::Free),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ship {
    Afloat,
    Flying,
}

#[derive(Clone, Copy, Debug)]
pub enum Moves {
    Lifts,
    Lands,
}

impl States for Ship {
    const NAME: &'static str = "ship";
    const ALL: &'static [(Self, &'static str)] =
        &[(Self::Afloat, "afloat"), (Self::Flying, "flying")];
    type Event = Moves;

    fn after(self, event: Moves) -> Option<Self> {
        match (self, event) {
            (Self::Afloat, Moves::Lifts) => Some(Self::Flying),
            (Self::Flying, Moves::Lands) => Some(Self::Afloat),
            _ => None,
        }
    }
}

/// What a robot can be asked to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// Pick up what was found in the world. Whether it is there is up to the caller.
    Collect {
        material: String,
        count: i64,
    },
    /// Give what it carries to the ship, or take from there.
    Unload {
        item: String,
        count: i64,
    },
    Load {
        item: String,
        count: i64,
    },
    /// These take from the ship and give to it.
    Refine {
        recipe: String,
    },
    Build {
        model: String,
        /// What to use where any material will do. Else it is the plainest there is.
        #[serde(default)]
        with: Items,
    },
    /// Put a part from the ship's stock on it.
    Attach {
        model: String,
        place: [i32; 3],
    },
    /// Take a part off the ship. This is also how a wire is cut.
    Detach {
        part: Id,
    },
    /// Take a part in the ship's stock to pieces, which gives back all that it took.
    Dismantle {
        model: String,
    },
    /// Take a chassis or a tool from the ship's stock in place of the one it has.
    Mount {
        model: String,
    },
    TakeHelm {
        panel: Id,
    },
    Steer {
        left: f64,
        right: f64,
        up: f64,
    },
    /// Go into a treadwheel. [`Game::drive`] tells how well it is trodden.
    TakeWheel {
        wheel: Id,
    },
    /// Build something from the ship's stock into the robot, as a receiver or a computer.
    Fit {
        item: String,
    },
    /// Take the ship and all aboard to another place, by its name in the world.
    Sail {
        place: String,
    },
    /// Leave the panel or the wheel, or stop working and give back what was taken for it.
    LetGo,
}

/// Why something was not done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    NoSuchPlayer,
    /// There is nothing of this name or number, or it can not be used so.
    NoSuch(String),
    /// The robot steers, works, or does neither.
    Busy,
    /// So many are missing.
    Lacks {
        item: String,
        count: i64,
    },
    Unknown {
        technology: String,
    },
    /// The robot has no tool that can dig it.
    TooHard,
    /// There is no such station on the ship.
    NoStation(String),
    /// Something else is there.
    NoRoom,
    /// It would not touch the ship, or the rest would come apart.
    Loose,
    /// Another robot uses it.
    Taken,
    /// The ship can not go there without this.
    TooFar(String),
}

/// A place on the ship and a push there, in metres and newtons. Up is Y, and ahead is -Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub place: [f64; 3],
    pub push: [f64; 3],
}

/// Kilograms, and where their middle is on the ship, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weight {
    pub mass: f64,
    pub middle: [f64; 3],
}

/// A game as it is kept in a file.
#[derive(Serialize, Deserialize)]
struct Saved {
    store: Store,
    ship: Id,
    time: i64,
}

pub struct Game {
    pub tree: Tree,
    pub world: World,
    store: Store,
    ship: Id,
    /// Steps since the beginning.
    time: i64,
}

fn count(items: &Items) -> impl Iterator<Item = (&str, i64)> {
    items.iter().map(|(item, n)| (item.as_str(), *n))
}

fn positive(count: i64) -> Result<(), Refusal> {
    match count {
        1..=1_000_000 => Ok(()),
        _ => Err(Refusal::NoSuch(format!("{count} of something"))),
    }
}

impl Default for Game {
    fn default() -> Self {
        let tree = Tree::default();
        let world = World::read(WORLD, &tree);
        let world = world.unwrap_or_else(|wrongs| panic!("world.json: {}", wrongs.join("\n")));
        Self::new(tree, world)
    }
}

impl Game {
    /// With the ship that the world begins with. The world must have been read with this tree.
    pub fn new(tree: Tree, world: World) -> Self {
        let mut store = Store::default();
        let ship = store.make();
        let mut game = Self {
            tree,
            world,
            store,
            ship,
            time: 0,
        };
        for (model, place) in game.world.start.layout.clone() {
            game.put(&Model::read(&model), place);
        }
        for (chassis, n) in game.world.start.robots.clone() {
            game.add(ship, &chassis, n);
        }
        game.learn();
        game
    }

    pub fn save(&self) -> String {
        let saved = Saved {
            store: self.store.clone(),
            ship: self.ship,
            time: self.time,
        };
        serde_json::to_string(&saved).expect("names and finite numbers")
    }

    /// Go on from what [`Game::save`] gave. Parts that the tree no longer has are an error.
    pub fn load(tree: Tree, world: World, text: &str) -> Result<Self, String> {
        let saved: Saved = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let game = Self {
            tree,
            world,
            store: saved.store,
            ship: saved.ship,
            time: saved.time,
        };
        if !game.store.has(game.ship) {
            return Err("there is no ship".to_owned());
        }
        for (part, model) in game.store.with(MODEL) {
            let model = Model::read(&model);
            let known = game.tree.part(&model).ok_or(format!("no part {model}"))?;
            if known.kind.stands() && game.store.get(part, &PLACE).is_none() {
                return Err(format!("{model} is nowhere"));
            }
        }
        Ok(game)
    }

    /// All things, to look at. To change them, ask.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// See [`Store::take_changes`].
    pub fn take_changes(&mut self) -> Vec<crate::store::Change> {
        self.store.take_changes()
    }

    pub fn ship(&self) -> Id {
        self.ship
    }

    pub fn robot(&self, player: usize) -> Option<Id> {
        let robots = self.store.with(PLAYER);
        let mut robots = robots.filter(|(_, p)| usize::try_from(*p) == Ok(player));
        robots.next().map(|(id, _)| id)
    }

    pub fn has(&self, thing: Id, item: &str) -> i64 {
        let count = self.store.get(thing, &Property::of(STOCK, item));
        count.unwrap_or(0)
    }

    pub fn knows(&self, technology: &str) -> bool {
        let known = self.store.get(self.ship, &Property::of(KNOWN, technology));
        known.unwrap_or(false)
    }

    /// The parts on the ship.
    pub fn parts(&self) -> impl Iterator<Item = (Id, Model, Cells)> {
        self.store.with(PLACE).filter_map(|(id, at)| {
            let (model, part) = self.part(id)?;
            Some((
                id,
                model,
                Cells {
                    at,
                    size: part.size,
                },
            ))
        })
    }

    fn part(&self, thing: Id) -> Option<(Model, &crate::tree::Part)> {
        let model = Model::read(&self.store.get(thing, &MODEL)?);
        let part = self.tree.part(&model)?;
        Some((model, part))
    }

    fn number(&self, model: &Model, name: &str) -> f64 {
        self.tree.number(model, name).unwrap_or(0.0)
    }

    /// Give a player a robot, if there is none yet, with a chassis if the ship has one left.
    pub fn join(&mut self, player: usize) -> Id {
        if let Some(robot) = self.robot(player) {
            return robot;
        }
        let robot = self.store.make();
        self.store.set(robot, &PLAYER, player as i64);
        let is_chassis = |item: &str| self.kind(item) == Some(Kind::Chassis);
        let mut there = self.stock(self.ship);
        there.sort_by_key(|(item, _)| self.tree.is_advanced(item));
        if let Some((chassis, _)) = there.into_iter().find(|(item, _)| is_chassis(item)) {
            self.add(self.ship, &chassis, -1);
            self.store.set(robot, &CHASSIS, chassis);
        }
        robot
    }

    /// A robot of others now obeys, under this number, with the chassis and receiver it had.
    pub fn adopt(&mut self, player: usize, chassis: &str) {
        self.leave(player);
        let robot = self.store.make();
        self.store.set(robot, &PLAYER, player as i64);
        self.store.set(robot, &CHASSIS, chassis.to_owned());
        self.store.set(robot, &Property::of(FITTED, RECEIVER), 1i64);
    }

    pub fn fitted(&self, robot: Id, item: &str) -> bool {
        let there = self.store.get(robot, &Property::<i64>::of(FITTED, item));
        there.is_some_and(|n| n > 0)
    }

    /// Does the ship have this part, with power?
    pub fn works(&self, part: &str) -> bool {
        let live = |id| self.store.get(id, &LIVE) == Some(true);
        self.parts()
            .any(|(id, model, _)| model.part == part && live(id))
    }

    /// All that the ship can send with now: a transmitter with power, and its antennas, which
    /// may stand anywhere on it.
    pub fn senders(&self) -> Vec<Sender> {
        let transmits = self.works("transmitter");
        let sender = |model: &Model| {
            let number = |name| self.tree.number(model, name);
            Some(Sender {
                range: number("range")?,
                band: Band::of(number("data")?),
            })
        };
        let radio = |model: &Model| self.kind(&model.to_string()) == Some(Kind::Radio);
        self.parts()
            .filter(|(id, model, _)| match self.number(model, "power") > 0.0 {
                true => self.store.get(*id, &LIVE) == Some(true),
                false => transmits,
            })
            .filter(|(_, model, _)| radio(model))
            .filter_map(|(_, model, _)| sender(&model))
            .collect()
    }

    /// Take a player's robot away. The ship keeps what it had.
    pub fn leave(&mut self, player: usize) {
        let Some(robot) = self.robot(player) else {
            return;
        };
        _ = self.let_go(robot);
        for (item, n) in self.stock(robot) {
            self.add(self.ship, &item, n);
        }
        for held in [CHASSIS, TOOL] {
            if let Some(model) = self.store.get(robot, &held) {
                self.add(self.ship, &model, 1);
            }
        }
        let fitted = self.store.family::<i64>(robot, FITTED);
        let fitted: Vec<String> = fitted.map(|(item, _)| item.to_owned()).collect();
        for item in fitted {
            self.add(self.ship, &item, 1);
        }
        self.store.remove(robot);
    }

    /// How many of an item the crew ever had.
    pub fn ever(&self, item: &str) -> i64 {
        let ever = self.store.get(self.ship, &Property::of(EVER, item));
        ever.unwrap_or(0)
    }

    /// The place where the ship lies.
    pub fn here(&self) -> String {
        self.store.get(self.ship, &AT).unwrap_or(HOME.to_owned())
    }

    /// Where the ship can lie. The hills are a walk from home.
    pub fn harbours(&self) -> Vec<String> {
        let mut all: Vec<(u32, String)> = (self.world.places.iter())
            .filter(|(id, _)| *id != "hills")
            .map(|(id, place)| (place.tier, id.clone()))
            .collect();
        all.sort();
        all.into_iter().map(|(_, id)| id).collect()
    }

    /// What can be found where the ship lies.
    pub fn found_here(&self) -> Vec<String> {
        let here = self.here();
        let near = |place: &String| *place == here || here == HOME && place == "hills";
        let all = self.world.materials.iter();
        all.filter(|(_, look)| look.places.iter().any(near))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// What the ship lacks to reach a place, if it lacks anything.
    pub fn bars(&self, place: &str) -> Option<String> {
        let kinds = |kind: Kind| {
            let parts = self.parts();
            parts.filter(move |(_, model, _)| self.kind(&model.to_string()) == Some(kind))
        };
        let thrust = |kind: Kind| -> f64 {
            let all = kinds(kind);
            all.map(|(_, model, _)| self.number(&model, "thrust")).sum()
        };
        // Out on the open sea, ice and waves break planks.
        let strong = |model: &Model| model.of.as_deref().is_some_and(|of| of != "planks");
        let hard = kinds(Kind::Hull).filter(|(_, m, _)| strong(m)).count();
        let need = match place {
            HOME => return None,
            "saltflat" | "volcano" if hard < BOW => {
                format!("{BOW} hull blocks of metal, now {hard}")
            }
            "sky" if thrust(Kind::Thruster) <= self.weight().mass * 9.81 => {
                "thrusters that lift the ship".to_owned()
            }
            _ if thrust(Kind::Propeller) <= 0.0 => "a propeller".to_owned(),
            _ => return None,
        };
        Some(need)
    }

    /// How hard the thrusters push, 0 to 1. Their stabilisers do this, whoever steers.
    pub fn lift(&mut self, up: f64) {
        if up.is_finite() {
            self.store.set(self.ship, &UP, up.clamp(0.0, 1.0));
        }
    }

    /// Would a part have room here, and hold on to the ship?
    pub fn fits(&self, cells: &Cells) -> bool {
        let mut holds = false;
        for (_, _, other) in self.parts() {
            if other.overlaps(cells) {
                return false;
            }
            holds |= other.touches(cells);
        }
        holds
    }

    /// What a player's robot works at, and for how many seconds more.
    pub fn work(&self, player: usize) -> Option<(String, f64)> {
        let robot = self.robot(player)?;
        let what = self.store.get(robot, &WORK)?;
        let left = self.store.get(robot, &DONE)? - self.time;
        let name = what
            .split_once('/')
            .map_or(what.clone(), |w| w.1.to_owned());
        Some((name, left.max(0) as f64 / f64::from(RATE)))
    }

    /// Everything is known, and there is much of all. For trying things out.
    pub fn grow_rich(&mut self) {
        let materials: Vec<String> = self.tree.materials.keys().cloned().collect();
        let technologies: Vec<String> = self.tree.technologies.keys().cloned().collect();
        for id in technologies {
            self.store.set(self.ship, &Property::of(KNOWN, &id), true);
        }
        for id in materials {
            self.add(self.ship, &id, 500);
        }
        let models: Vec<Model> = self.tree.models().collect();
        for model in models {
            self.add(self.ship, &model.to_string(), 60);
        }
    }

    pub fn stock(&self, thing: Id) -> Vec<(String, i64)> {
        let stock = self.store.family(thing, STOCK);
        stock.map(|(item, n)| (item.to_owned(), n)).collect()
    }

    fn add(&mut self, thing: Id, item: &str, n: i64) {
        let left = self.has(thing, item) + n;
        let property = Property::of(STOCK, item);
        match left {
            0 => self.store.unset(thing, &property),
            _ => self.store.set(thing, &property, left),
        }
    }

    /// Take items away and tell which, the plainest first of all that will do.
    fn take(&mut self, thing: Id, item: &str, n: i64) -> Result<Items, Refusal> {
        let mut left = n;
        let mut taken = Items::new();
        let mut stock = self.stock(thing);
        stock.retain(|(has, _)| serves(has, item));
        stock.sort_by_cached_key(|(has, _)| {
            let special = !Model::read(has).with.is_empty();
            (has != item, self.tree.is_advanced(has), special)
        });
        for (has, there) in stock {
            let some = there.min(left);
            if some > 0 {
                self.add(thing, &has, -some);
                taken.insert(has, some);
                left -= some;
            }
        }
        match left {
            0 => Ok(taken),
            _ => Err(Refusal::Lacks {
                item: item.to_owned(),
                count: left,
            }),
        }
    }

    /// Take these and nothing that is only like them.
    fn take_exactly(&mut self, thing: Id, item: &str, n: i64) -> Result<(), Refusal> {
        let lacks = n - self.has(thing, item);
        if lacks > 0 {
            return Err(Refusal::Lacks {
                item: item.to_owned(),
                count: lacks,
            });
        }
        self.add(thing, item, -n);
        Ok(())
    }

    /// The crew has had these now, and may know more for it.
    fn note(&mut self, item: &str, n: i64) {
        let ever = Property::<i64>::of(EVER, &Model::read(item).part);
        let before = self.store.get(self.ship, &ever).unwrap_or(0);
        self.store.set(self.ship, &ever, before + n);
        self.learn();
    }

    /// Find the technologies that have all they need.
    fn learn(&mut self) {
        loop {
            let ever = |item: &str| self.store.get(self.ship, &Property::of(EVER, item));
            let next = self.tree.technologies.iter().find(|(id, t)| {
                !self.knows(id)
                    && t.after.iter().all(|a| self.knows(a))
                    && count(&t.wants).all(|(item, n)| ever(item).unwrap_or(0) >= n)
            });
            let Some((id, _)) = next else { return };
            let known = Property::of(KNOWN, id);
            self.store.set(self.ship, &known, true);
        }
    }

    /// Do what a player wants, or nothing of it.
    pub fn ask(&mut self, player: usize, ask: &Ask) -> Result<(), Refusal> {
        let robot = self.robot(player).ok_or(Refusal::NoSuchPlayer)?;
        // The store takes itself back if the rules refuse.
        let mut store = std::mem::take(&mut self.store);
        let result = store.attempt(|store| {
            std::mem::swap(&mut self.store, store);
            let result = self.act(robot, ask);
            std::mem::swap(&mut self.store, store);
            result
        });
        self.store = store;
        result
    }

    fn act(&mut self, robot: Id, ask: &Ask) -> Result<(), Refusal> {
        let no = |what: &str| Refusal::NoSuch(what.to_owned());
        match ask {
            Ask::Collect { material, count } => {
                positive(*count)?;
                let found = self.tree.materials.get(material);
                found.filter(|m| m.found).ok_or(no(material))?;
                self.free(robot)?;
                if !self.can_dig(robot, material) {
                    return Err(Refusal::TooHard);
                }
                self.add(robot, material, *count);
                self.note(material, *count);
            }
            Ask::Unload { item, count } => self.hand(robot, self.ship, item, *count)?,
            Ask::Load { item, count } => self.hand(self.ship, robot, item, *count)?,
            Ask::Refine { recipe } => {
                let work = self.tree.refining(recipe).ok_or(no(recipe))?;
                self.begin(robot, &work, &Items::new())?;
                self.store.set(robot, &WORK, format!("refine/{recipe}"));
            }
            Ask::Build { model, with } => {
                let mut read = Model::read(model);
                let work = self.tree.building(&read).ok_or(no(model))?;
                if !read.with.is_empty() {
                    return Err(no(model));
                }
                read.with = self.begin(robot, &work, with)?;
                self.store.set(robot, &WORK, format!("build/{read}"));
            }
            Ask::Attach { model, place } => {
                self.free(robot)?;
                let read = Model::read(model);
                let part = self.tree.part(&read).filter(|p| p.kind.stands());
                let size = part.ok_or(no(model))?.size;
                if place.iter().any(|v| !(-REACH..=REACH).contains(v)) {
                    return Err(Refusal::Loose);
                }
                let cells = Cells { at: *place, size };
                if self.parts().any(|(_, _, c)| c.overlaps(&cells)) {
                    return Err(Refusal::NoRoom);
                }
                if !self.parts().any(|(_, _, c)| c.touches(&cells)) {
                    return Err(Refusal::Loose);
                }
                self.put(&read, *place);
                self.take_exactly(self.ship, model, 1)?;
            }
            Ask::Detach { part } => self.detach(robot, *part)?,
            Ask::Dismantle { model } => {
                self.free(robot)?;
                let read = Model::read(model);
                let pieces = self.tree.pieces(&read).ok_or(no(model))?;
                self.take_exactly(self.ship, model, 1)?;
                for (item, n) in count(&pieces) {
                    self.add(self.ship, item, n);
                }
                if self.kind(model) == Some(Kind::Battery) {
                    // It was the emptiest.
                    self.unmiss(&read);
                }
            }
            Ask::Mount { model } => {
                self.free(robot)?;
                let held = match self.kind(model) {
                    Some(Kind::Chassis) => CHASSIS,
                    Some(Kind::Tool) => TOOL,
                    _ => return Err(no(model)),
                };
                self.take_exactly(self.ship, model, 1)?;
                if let Some(old) = self.store.get(robot, &held) {
                    self.add(self.ship, &old, 1);
                }
                self.store.set(robot, &held, model.clone());
            }
            Ask::TakeHelm { panel } => {
                let part = self.part(*panel).map(|(_, part)| part.kind);
                if part != Some(Kind::Panel) {
                    return Err(no("panel"));
                }
                // The ship has one will, however many panels.
                if self.store.with(HELM).next().is_some() {
                    return Err(Refusal::Taken);
                }
                self.happen(robot, Does::TakesHelm)?;
                self.store.set(robot, &HELM, *panel);
            }
            Ask::TakeWheel { wheel } => {
                let part = self.part(*wheel).map(|(model, _)| model.part);
                if part.as_deref() != Some(TREADWHEEL) {
                    return Err(no("treadwheel"));
                }
                if self.store.with(WHEEL).any(|(_, taken)| taken == *wheel) {
                    return Err(Refusal::Taken);
                }
                self.happen(robot, Does::TakesWheel)?;
                self.store.set(robot, &WHEEL, *wheel);
            }
            Ask::Steer { left, right, up } => {
                if self.store.state::<Robot>(robot) != Robot::Steering {
                    return Err(Refusal::Busy);
                }
                if ![left, right, up].iter().all(|v| v.is_finite()) {
                    return Err(no("such steering"));
                }
                self.steer(
                    left.clamp(-1.0, 1.0),
                    right.clamp(-1.0, 1.0),
                    up.clamp(0.0, 1.0),
                );
            }
            Ask::Fit { item } => {
                self.free(robot)?;
                let kinds = [Kind::Radio, Kind::Computer, Kind::Sensor];
                if !self.kind(item).is_some_and(|k| kinds.contains(&k)) {
                    return Err(no(item));
                }
                if self.fitted(robot, item) {
                    return Err(Refusal::NoRoom);
                }
                self.take_exactly(self.ship, item, 1)?;
                self.store.set(robot, &Property::of(FITTED, item), 1i64);
            }
            Ask::Sail { place } => {
                if !self.world.places.contains_key(place) || *place == self.here() {
                    return Err(no(place));
                }
                if let Some(needs) = self.bars(place) {
                    return Err(Refusal::TooFar(needs));
                }
                self.store.set(self.ship, &AT, place.clone());
            }
            Ask::LetGo => self.let_go(robot)?,
        }
        Ok(())
    }

    /// Hard things need a drill that is good enough, and what has no hardness, like oil, a
    /// tool that does not drill.
    pub fn can_dig(&self, robot: Id, material: &str) -> bool {
        let tool = self.store.get(robot, &TOOL).map(|m| Model::read(&m));
        let digs = tool.as_ref().map(|t| self.tree.number(t, "digs"));
        match self.world.materials.get(material).and_then(|m| m.hardness) {
            Some(hardness) => {
                let digs = digs.flatten().unwrap_or(0.0);
                hardness <= digs.max(self.world.start.digs)
            }
            None => digs == Some(None),
        }
    }

    /// Batteries that are not on the ship are alike, and only what all of them lack together is
    /// kept. That counts those that are in other things too, so it stays when one is built in
    /// or comes out again.
    fn miss(&mut self, battery: &Model, joules: f64) {
        let missing = Property::of(MISSING, &battery.bare().to_string());
        let before = self.store.get(self.ship, &missing).unwrap_or(0.0);
        self.store.set(self.ship, &missing, before + joules);
    }

    /// One of these batteries, the emptiest, is no longer among them. Gives what it lacks.
    fn unmiss(&mut self, battery: &Model) -> f64 {
        let missing = Property::of(MISSING, &battery.bare().to_string());
        let all = self.store.get(self.ship, &missing).unwrap_or(0.0);
        let one = all.min(self.number(battery, "capacity"));
        self.store.set(self.ship, &missing, all - one);
        one
    }

    fn kind(&self, model: &str) -> Option<Kind> {
        Some(self.tree.part(&Model::read(model))?.kind)
    }

    fn free(&self, robot: Id) -> Result<(), Refusal> {
        match self.store.state(robot) {
            Robot::Free => Ok(()),
            _ => Err(Refusal::Busy),
        }
    }

    fn happen(&mut self, robot: Id, does: Does) -> Result<Robot, Refusal> {
        self.store.happen(robot, does).map_err(|_| Refusal::Busy)
    }

    fn hand(&mut self, from: Id, to: Id, item: &str, count: i64) -> Result<(), Refusal> {
        positive(count)?;
        for (item, n) in self.take(from, item, count)? {
            self.add(to, &item, n);
        }
        Ok(())
    }

    fn steer(&mut self, left: f64, right: f64, up: f64) {
        for (property, value) in [(LEFT, left), (RIGHT, right), (UP, up)] {
            self.store.set(self.ship, &property, value);
        }
    }

    /// Take what is needed, of that what was chosen first. Gives what is not the plainest.
    fn begin(&mut self, robot: Id, work: &Work, chosen: &Items) -> Result<Items, Refusal> {
        if let Some(technology) = work.technologies.iter().find(|t| !self.knows(t)) {
            return Err(Refusal::Unknown {
                technology: technology.clone(),
            });
        }
        if let Some(at) = &work.at
            && !self.parts().any(|(_, model, _)| model.part == *at)
        {
            return Err(Refusal::NoStation(at.clone()));
        }
        self.happen(robot, Does::Begins)?;
        let mut chosen = chosen.clone();
        let mut uses = Items::new();
        let mut special = Items::new();
        for (asked, n) in count(&work.takes) {
            let mut left = n;
            let mut taken = Items::new();
            for (item, wanted) in chosen.iter_mut().filter(|(item, _)| serves(item, asked)) {
                positive(*wanted)?;
                let some = left.min(*wanted);
                if some > 0 {
                    self.take_exactly(self.ship, item, some)?;
                    taken.insert(item.clone(), some);
                    *wanted -= some;
                    left -= some;
                }
            }
            for (item, n) in self.take(self.ship, asked, left)? {
                *taken.entry(item).or_default() += n;
            }
            let plainest = self.tree.plainest(asked);
            for (item, n) in taken {
                if item != plainest {
                    *special.entry(item.clone()).or_default() += n;
                }
                *uses.entry(item).or_default() += n;
            }
        }
        // More than it takes, or something else.
        if let Some((item, _)) = chosen.iter().find(|(_, left)| **left != 0) {
            return Err(Refusal::NoSuch(item.clone()));
        }
        for (item, n) in uses {
            self.store.set(robot, &Property::of("uses", &item), n);
        }
        let steps = (work.seconds * f64::from(RATE)).ceil() as i64;
        self.store.set(robot, &DONE, self.time + steps.max(1));
        Ok(special)
    }

    /// The robot is free again. Gives what it had taken for its work.
    fn end(&mut self, robot: Id) -> Result<Vec<(String, i64)>, Refusal> {
        self.happen(robot, Does::LetsGo)?;
        self.store.unset(robot, &WORK);
        self.store.unset(robot, &DONE);
        let uses = self.store.family(robot, "uses");
        let uses: Vec<(String, i64)> = uses.map(|(item, n)| (item.to_owned(), n)).collect();
        for (item, _) in &uses {
            self.store.unset(robot, &Property::<i64>::of("uses", item));
        }
        Ok(uses)
    }

    fn let_go(&mut self, robot: Id) -> Result<(), Refusal> {
        for (item, n) in self.end(robot)? {
            self.add(self.ship, &item, n);
        }
        if self.store.get(robot, &HELM).is_some() {
            self.store.unset(robot, &HELM);
            self.steer(0.0, 0.0, 0.0);
        }
        if let Some(wheel) = self.store.get(robot, &WHEEL) {
            self.store.unset(robot, &WHEEL);
            self.drive(wheel, 0.0);
        }
        Ok(())
    }

    fn put(&mut self, model: &Model, place: [i32; 3]) {
        let id = self.store.make();
        self.store.set(id, &MODEL, model.to_string());
        self.store.set(id, &PLACE, place);
        if self.kind(&model.to_string()) == Some(Kind::Battery) {
            let charge = self.number(model, "capacity") - self.unmiss(model);
            self.store.set(id, &CHARGE, charge);
        }
    }

    fn detach(&mut self, robot: Id, part: Id) -> Result<(), Refusal> {
        self.free(robot)?;
        let there = self.store.get(part, &PLACE).and(self.part(part));
        let (model, _) = there.ok_or(Refusal::NoSuch("part".to_owned()))?;
        let used = |by: Property<Id>| self.store.with(by).any(|(_, used)| used == part);
        if used(HELM) || used(WHEEL) {
            return Err(Refusal::Taken);
        }
        let rest: Vec<Cells> = (self.parts())
            .filter(|(id, _, _)| *id != part)
            .map(|(_, _, cells)| cells)
            .collect();
        if rest.is_empty() || !power::in_one_piece(&rest) {
            return Err(Refusal::Loose);
        }
        if let Some(charge) = self.store.get(part, &CHARGE) {
            let capacity = self.number(&model, "capacity");
            self.miss(&model, capacity - charge);
        }
        self.add(self.ship, &model.to_string(), 1);
        self.store.remove(part);
        Ok(())
    }

    /// The ship left the water, or came back to it. Gives false if it was there already.
    pub fn moves(&mut self, what: Moves) -> bool {
        self.store.happen::<Ship>(self.ship, what).is_ok()
    }

    /// The wind, the sun or who treads makes a generator give this part of its power, 0 to 1.
    /// Gives false if it is not a generator on the ship, or that is no number.
    pub fn drive(&mut self, generator: Id, part: f64) -> bool {
        let kind = self.part(generator).map(|(_, part)| part.kind);
        let can = kind == Some(Kind::Generator) && part.is_finite();
        if can {
            self.store.set(generator, &RUNS, part.clamp(0.0, 1.0));
        }
        can
    }

    /// Let a step of 1 / [`RATE`] seconds pass.
    pub fn step(&mut self) {
        self.time += 1;
        self.finish();
        self.run();
    }

    fn finish(&mut self) {
        let done = self.store.with(DONE).filter(|(_, at)| *at <= self.time);
        let done: Vec<Id> = done.map(|(robot, _)| robot).collect();
        for robot in done {
            let name = self.store.get(robot, &WORK).unwrap_or_default();
            let work = match name.split_once('/') {
                Some(("refine", recipe)) => self.tree.refining(recipe),
                Some(("build", model)) => self.tree.building(&Model::read(model)),
                _ => None,
            };
            let uses = self.end(robot).unwrap_or_default();
            match work {
                Some(work) => {
                    for (item, n) in count(&work.gives) {
                        self.add(self.ship, item, n);
                        self.note(item, n);
                        // New batteries are empty.
                        if self.kind(item) == Some(Kind::Battery) {
                            let battery = Model::read(item);
                            self.miss(&battery, self.number(&battery, "capacity"));
                        }
                    }
                }
                // A game from a file, with a tree that no longer has it.
                None => uses
                    .iter()
                    .for_each(|(item, n)| self.add(self.ship, item, *n)),
            }
        }
    }

    /// Let power flow through all that can have it.
    fn run(&mut self) {
        let parts: Vec<(Id, Model, Cells, Kind)> = (self.parts())
            .filter_map(|(id, model, cells)| {
                let part = self.tree.part(&model)?;
                (part.kind != Kind::Hull).then_some((id, model, cells, part.kind))
            })
            .collect();
        let middle = self.weight().middle[0];
        let wish = |property| self.store.get(self.ship, &property).unwrap_or(0.0);
        let (left, right, up) = (wish(LEFT), wish(RIGHT), wish(UP));
        let wishes: Vec<f64> = (parts.iter())
            .map(|(_, _, cells, kind)| {
                let aside = cells.middle()[0] * CELL - middle;
                match kind {
                    Kind::Propeller if aside.abs() < 1e-6 => (left + right) / 2.0,
                    Kind::Propeller if aside < 0.0 => left,
                    Kind::Propeller => right,
                    Kind::Thruster => up,
                    _ => 0.0,
                }
            })
            .collect();
        let roles: Vec<Role> = (parts.iter().zip(&wishes))
            .map(|((id, model, _, kind), wish)| {
                let power = self.number(model, "power");
                let wants = power * wish.abs();
                match kind {
                    Kind::Battery => {
                        let charge = self.store.get(*id, &CHARGE).unwrap_or(0.0);
                        let room = (self.number(model, "capacity") - charge).max(0.0);
                        Role::Battery {
                            charge,
                            room,
                            power,
                        }
                    }
                    Kind::Generator => Role::Generator {
                        power: power * self.store.get(*id, &RUNS).unwrap_or(0.0),
                    },
                    Kind::Engine => Role::Engine { power },
                    Kind::Propeller => Role::Propeller { wants },
                    Kind::Thruster => Role::Thruster { wants },
                    // These are always on. They need power and no engine either.
                    Kind::Radio | Kind::Computer | Kind::Sensor | Kind::Display => {
                        Role::Thruster { wants: power }
                    }
                    _ => Role::None,
                }
            })
            .collect();

        let cells: Vec<Cells> = parts.iter().map(|(_, _, cells, _)| *cells).collect();
        let conducts = parts.iter().map(|(_, model, ..)| self.tree.conducts(model));
        let network = power::networks(&cells, &conducts.collect::<Vec<_>>());
        let did = power::flow(&roles, &network, 1.0 / f64::from(RATE));
        for (((id, model, _, kind), did), wish) in parts.iter().zip(did).zip(wishes) {
            self.store.set(*id, &LIVE, did.live);
            match kind {
                Kind::Battery => {
                    let charge = self.store.get(*id, &CHARGE).unwrap_or(0.0);
                    self.store.set(*id, &CHARGE, charge - did.spent);
                }
                Kind::Propeller | Kind::Thruster => {
                    let thrust = self.number(model, "thrust") * wish * did.got;
                    self.store.set(*id, &THRUST, thrust);
                }
                _ => {}
            }
        }
    }

    /// Of all that stands on the ship. Its stock weighs nothing.
    pub fn weight(&self) -> Weight {
        let mut weight = Weight {
            mass: 0.0,
            middle: [0.0; 3],
        };
        for (_, model, cells) in self.parts() {
            let mass = self.number(&model, "weight");
            weight.mass += mass;
            for (sum, at) in weight.middle.iter_mut().zip(cells.middle()) {
                *sum += mass * at * CELL;
            }
        }
        if weight.mass > 0.0 {
            weight.middle = weight.middle.map(|v| v / weight.mass);
        }
        weight
    }

    /// What propellers and thrusters did in the last step.
    pub fn pushes(&self) -> impl Iterator<Item = Push> {
        self.parts().filter_map(|(id, model, cells)| {
            let thrust = self.store.get(id, &THRUST)?;
            let push = match self.tree.part(&model)?.kind {
                Kind::Thruster => [0.0, thrust, 0.0],
                _ => [0.0, 0.0, -thrust],
            };
            Some(Push {
                place: cells.middle().map(|v| v * CELL),
                push,
            })
        })
    }
}
