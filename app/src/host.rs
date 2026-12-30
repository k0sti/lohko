//! What scripts see of an app: nodes, messages, chance and files. Koto calls this, and it changes
//! the `World`.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};

use koto::runtime::charge;
use serde::{Deserialize, Serialize};

use crate::{
    acts::{Done, Listed},
    blocks::{Blocks, Plan, Row, Sets},
    cells::{Field, State},
    clips::{self, Offset, Playing},
    components::{self, Owner, Who},
    input::{Input, Person},
    land::{self, Lay},
    models::{Look, Made, Models},
    outside::{Outside, Wish},
    package::{Kind, Package},
    physics::Pushed,
    place::{self, Frame},
    sounds::{Fade, Shot, Sounds, Track},
    talk::Talk,
    tree::{self, Change, Id, Tree},
    value::Value,
};
mod calls;
mod convert;
mod node;

pub(crate) use calls::{ITERATOR, bare, exports, prelude};
pub(crate) use convert::{from_koto, map_to_koto, to_koto};

/// So that no script fills the memory.
const MOST_NODES: usize = 100_000;
const MOST_MESSAGES: usize = 100_000;
const MOST_LINES: usize = 1000;
/// That go on at once on a node. The oldest gives way.
const MOST_CLIPS: usize = 32;
const MOST_VALUES: usize = 100_000;
const MOST_WATCHES: usize = 100_000;
/// As `Value::size` counts it: for all properties, and for all messages that wait.
const MOST_HELD: usize = 4_000_000;
pub(crate) const DEEPEST: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Message {
    pub to: Id,
    /// None if the engine sends it.
    pub from: Option<Id>,
    pub what: String,
    pub with: BTreeMap<String, Value>,
    /// How many messages of this step led to it.
    pub round: u8,
}

impl Message {
    fn size(&self) -> usize {
        1 + self.with.values().map(Value::size).sum::<usize>()
    }
}

/// All that an app is while it runs. What is saved is all that later steps depend on: see kept.rs.
#[derive(Default, Deserialize)]
pub(crate) struct World {
    pub tree: Tree,
    pub queue: VecDeque<Message>,
    /// Messages for a later step.
    pub later: Vec<(u64, Message)>,
    /// Which property of which node, and who wants to know.
    pub watches: BTreeSet<(Id, String, Id)>,
    pub chance: u64,
    /// In steps of 1/60 s.
    pub now: u64,
    /// The blocks of nodes with `cells`.
    #[serde(default)]
    pub fields: BTreeMap<Id, Field>,
    /// What bodies that move weigh, in kilograms.
    #[serde(default)]
    pub masses: BTreeMap<Id, f64>,
    #[serde(default)]
    pub input: Input,
    /// Those who are here, and those who may come back.
    #[serde(default)]
    pub people: BTreeMap<i64, Person>,
    /// The sounds that play on nodes.
    #[serde(default)]
    pub tracks: BTreeMap<Id, Track>,
    /// What scripts have changed of groups, as `music.volume`.
    #[serde(default)]
    pub levels: BTreeMap<String, Fade>,
    /// How loud groups are on this machine alone, beside that.
    #[serde(skip)]
    pub louder: BTreeMap<String, f64>,
    /// What sounds once, until the host listens.
    #[serde(skip)]
    pub shots: Vec<Shot>,
    /// How many there have been.
    #[serde(skip)]
    pub fired: u64,
    #[serde(skip)]
    pub sounds: Rc<Sounds>,
    #[serde(skip)]
    pub package: Option<Rc<Package>>,
    /// What people have done in the 2D tree since the last step.
    #[serde(default)]
    pub acts: Vec<Done>,
    /// What lists have made nodes for.
    #[serde(default)]
    pub listed: Listed,
    /// Where scripts want the focus in this step, and for whom. For all if nobody is said.
    #[serde(skip)]
    pub focus: Vec<(Id, Option<i64>)>,
    /// What scripts wait for from the world outside.
    #[serde(default)]
    pub outside: Outside,
    #[serde(default)]
    pub talk: Talk,
    /// What scripts push in this step.
    #[serde(skip)]
    pub pushes: Vec<Pushed>,
    /// How much the messages held that waited when this step began.
    #[serde(skip)]
    pub carried: usize,
    #[serde(skip)]
    pub log: Vec<String>,
    /// For tests: why messages of the engine were refused.
    #[serde(skip)]
    pub answers: Option<Vec<String>>,
    #[serde(skip)]
    pub save: bool,
    #[serde(skip)]
    pub doing: Option<Doing>,
    #[serde(skip)]
    pub kinds: Rc<BTreeMap<String, Kind>>,
    #[serde(skip)]
    pub models: Rc<Models>,
    #[serde(skip)]
    pub blocks: Rc<Blocks>,
    #[serde(skip)]
    pub sets: Rc<Sets>,
    /// Rules that scripts make while the app is loaded.
    #[serde(skip)]
    pub rows: Vec<Row>,
    /// By `cells.rules`.
    #[serde(skip)]
    pub plans: BTreeMap<Vec<String>, Rc<Plan>>,
    /// Where scripts have changed blocks, in voxels.
    #[serde(skip)]
    pub touched: Vec<(Id, [[i32; 3]; 2])>,
    #[serde(skip)]
    pub stamp: u64,
    /// Land under nodes, as far as it was made. It follows from their properties and cells.
    #[serde(skip)]
    pub lands: RefCell<BTreeMap<Id, Lay>>,
    #[serde(skip)]
    pub grids: RefCell<BTreeMap<Id, crate::outlines::Grid>>,
    /// The names of those in input/actions.toml.
    #[serde(skip)]
    pub actions: Rc<BTreeSet<String>>,
}

/// What one message has done so far, besides the tree. It counts only if all goes well.
pub(crate) struct Doing {
    pub actor: Id,
    pub round: u8,
    pub out: Vec<Message>,
    pub later: Vec<(u64, Message)>,
    pub watches: Vec<(Id, String, Id)>,
    /// What it no longer watches, and messages to itself that it no longer wants.
    pub unwatches: Vec<(Id, String, Id)>,
    pub cancels: Vec<(Id, String)>,
    pub save: bool,
    /// What the blocks of nodes were before.
    pub cells: BTreeMap<Id, State>,
    /// How many pushes there were before.
    pub pushes: usize,
    /// What was pressed before, if it has changed.
    pub input: Option<Input>,
    /// How many sounds there were before, and how groups were set.
    pub shots: usize,
    pub levels: Option<BTreeMap<String, Fade>>,
    pub refusal: Option<String>,
    pub asks: Vec<Wish>,
    pub focus: Vec<(Id, Option<i64>)>,
    /// The columns of land that it has asked about.
    pub columns: RefCell<BTreeSet<(Id, [u32; 2])>>,
}

pub(crate) type Shared = Rc<RefCell<World>>;

impl World {
    pub fn set_kinds(&mut self, kinds: Rc<BTreeMap<String, Kind>>) {
        self.kinds = kinds;
    }

    /// Counts what waits. Within a step, the limit on instructions keeps it from growing much.
    pub fn weigh(&mut self) {
        let later = self.later.iter().map(|(_, m)| m);
        self.carried = self.queue.iter().chain(later).map(Message::size).sum();
    }

    pub fn log(&mut self, line: String) {
        if self.log.len() == MOST_LINES {
            self.log.push("more was written, and is left out".into());
        } else if self.log.len() < MOST_LINES {
            self.log.push(line);
        }
    }

    /// How to call a node in texts for people.
    pub fn called(&self, id: Id) -> String {
        match self.tree.get(id, "node.name").and_then(Value::text) {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => format!("{}#{}", self.tree.kind(id), id.0),
        }
    }

    /// A node of a kind, with those below it. All that have a script are told, from the top.
    /// After an error, what is half made must be undone.
    pub fn make(&mut self, up: Option<Id>, kind: &Kind, told: &mut Vec<Id>) -> Result<Id, String> {
        let id = self.begin(up, kind, told)?;
        self.finish(id, kind, told)?;
        Ok(id)
    }

    /// The node itself. Its model may still change before the rest comes.
    fn begin(&mut self, up: Option<Id>, kind: &Kind, told: &mut Vec<Id>) -> Result<Id, String> {
        if self.tree.len() >= MOST_NODES {
            return Err(format!("there are {MOST_NODES} nodes, and can't be more"));
        }
        if up.is_some_and(|up| self.tree.depth(up) + 1 > tree::DEEPEST) {
            let most = tree::DEEPEST;
            return Err(format!(
                "there can be {most} nodes below each other, not more"
            ));
        }
        let id = self.tree.make(up, &kind.name);
        for (name, value) in &kind.properties {
            self.tree.set(id, name, Some(value.clone()));
        }
        if kind.properties.contains_key("script.file") {
            told.push(id);
        }
        Ok(id)
    }

    fn finish(&mut self, id: Id, kind: &Kind, told: &mut Vec<Id>) -> Result<(), String> {
        self.fit(id, told)?;
        for below in &kind.below {
            self.make(Some(id), below, told)?;
        }
        Ok(())
    }

    /// The model of a node, if it has one.
    pub fn made(&self, id: Id) -> Option<Rc<Made>> {
        self.models.known(&Look::of(&self.tree, id)?)
    }

    /// How hard the matter of a body is: that of its material, its model, or of the first model on it.
    pub fn hard(&self, id: Id) -> f64 {
        let own = |id: Id| {
            let name = self.tree.get(id, "model.material").and_then(Value::text);
            let named = name.map(|_| self.models.material(name).hard);
            named.or_else(|| Some(self.made(id)?.touch()?[2]))
        };
        let below = || self.tree.down(id).iter().find_map(|id| own(*id));
        let any = || self.models.material(None).hard;
        own(id).or_else(below).unwrap_or_else(any).into()
    }

    /// The nodes that are parts of a node's model, from the top.
    fn parts(&self, id: Id) -> Vec<(String, Id)> {
        let mut all: Vec<(String, Id)> = Vec::new();
        let mut next = VecDeque::from([id]);
        while let Some(at) = next.pop_front() {
            for &down in self.tree.down(at) {
                if let Some(name) = self.tree.get(down, "model.part").and_then(Value::text) {
                    all.push((name.to_owned(), down));
                    next.push_back(down);
                }
            }
        }
        all
    }

    /// Gives a node the parts of its model. Those that are there stay, with all below them.
    pub fn fit(&mut self, id: Id, told: &mut Vec<Id>) -> Result<(), String> {
        let made = match Look::of(&self.tree, id) {
            Some(look) => Some(self.models.get(&look).map_err(|fault| fault.to_string())?),
            None => None,
        };
        let parts = made.as_ref().map_or(&[][..], |m| &m.model.parts);
        let old = self.parts(id);
        if parts.len() <= 1 && old.is_empty() {
            return Ok(());
        }
        let mut nodes = BTreeMap::from([(String::new(), id)]);
        for (name, node) in old {
            if !self.tree.has(node) {
                continue;
            }
            let part = parts.iter().find(|p| p.name == name);
            let up = part.map(|p| nodes.get(&parts[p.up].name).copied());
            if up.is_some_and(|up| up == self.tree.up(node)) {
                nodes.insert(name, node);
            } else {
                self.tree.remove(node);
            }
        }
        let kinds = self.kinds.clone();
        let own = self.tree.kind(id).to_owned();
        let kind = kinds.values().flat_map(Kind::all).find(|k| k.name == own);
        for part in parts.iter().skip(1) {
            if nodes.contains_key(&part.name) {
                continue;
            }
            let up = nodes[&parts[part.up].name];
            let plain = Kind {
                name: format!("{own}/{}", part.name),
                ..Kind::default()
            };
            let more = kind.and_then(|k| k.parts.get(&part.name));
            let more = more.map_or(&plain, |(_, kind)| kind);
            let node = self.begin(Some(up), more, told)?;
            for name in ["node.name", "model.part"] {
                self.tree.set(node, name, Some(part.name.as_str().into()));
            }
            self.finish(node, more, told)?;
            nodes.insert(part.name.clone(), node);
        }
        Ok(())
    }

    /// Where a node is from the one above it. A part is where its model and clips have it, and its
    /// own place and turn count from there. `now` can be between two steps.
    pub fn own(&self, id: Id, now: f64) -> Frame {
        self.posed_at(id, Frame::own(&self.tree, id), now)
    }

    /// The same for a node whose own place is taken to be this.
    pub(crate) fn posed_at(&self, id: Id, own: Frame, now: f64) -> Frame {
        let Some((rest, offset)) = self.posed(id, now) else {
            return own;
        };
        if offset == Offset::NONE {
            return rest.of_inner(&own);
        }
        rest.of_inner(&own).of_inner(&offset.frame())
    }

    /// Where the model has a part, and how far clips have moved it.
    pub fn posed(&self, id: Id, now: f64) -> Option<(Frame, Offset)> {
        let name = self.tree.get(id, "model.part")?.text()?;
        let up = |id: &Id| self.tree.up(*id);
        let mut above = std::iter::successors(up(&id), up);
        let owner = above.find(|id| self.tree.get(*id, "model.part").is_none())?;
        let made = self.made(owner)?;
        let number = made.part(name)?;
        let rest = made.rest(number);
        let playing = Playing::all(self.tree.get(owner, "model.clips"));
        let offset = clips::offset(&made.clips, &playing, number, now);
        Some((rest, offset))
    }

    /// A node in the world, now.
    pub fn frame(&self, id: Id) -> Frame {
        let now = self.now as f64;
        let mut frame = self.own(id, now);
        let mut up = self.tree.up(id);
        while let Some(id) = up {
            frame = self.own(id, now).of_inner(&frame);
            up = self.tree.up(id);
        }
        frame
    }

    /// The nearest node, from this one up, that is a world of its own. None is the whole world.
    pub fn world_of(&self, id: Id) -> Option<Id> {
        let mut all = std::iter::successors(Some(id), |id| self.tree.up(*id));
        all.find(|id| self.tree.get(*id, "node.world") == Some(&Value::Flag(true)))
    }

    /// From where whoever acts now counts places, if that is not the whole world.
    pub fn ground(&self) -> Option<Frame> {
        let actor = self.doing.as_ref()?.actor;
        self.world_of(actor).map(|id| self.frame(id))
    }

    /// Turns a node so that its front is towards a place. Gives the degrees that are left.
    fn aim(&mut self, id: Id, to: [f64; 3], axes: [bool; 2], most: f64) -> Result<f64, String> {
        self.may(id)?;
        let mut from = Frame::own(&self.tree, id);
        from.turn = place::turn([0.0; 3]);
        if let Some((rest, _)) = self.posed(id, self.now as f64) {
            from = rest.of_inner(&from);
        }
        if let Some(up) = self.tree.up(id) {
            from = self.frame(up).of_inner(&from);
        }
        let [x, y, z] = from.seen(to);
        let flat = (x * x + z * z).sqrt();
        if !(flat + y.abs()).is_finite() || flat + y.abs() < 1e-9 {
            return Ok(0.0);
        }
        let old = self.tree.get(id, "node.turn").and_then(Value::three);
        let mut turn = old.unwrap_or_default();
        let heading = if flat < 1e-9 {
            turn[1].to_radians()
        } else {
            libm::atan2(-x, -z)
        };
        let wanted = [libm::atan2(y, flat), heading].map(f64::to_degrees);
        let mut left = 0.0f64;
        for i in (0..2).filter(|i| axes[*i]) {
            // The shorter way round.
            let far = (wanted[i] - turn[i] + 180.0).rem_euclid(360.0) - 180.0;
            let by = far.clamp(-most, most);
            turn[i] = if by == far { wanted[i] } else { turn[i] + by };
            left = left.max((far - by).abs());
        }
        self.set(id, "node.turn", turn.into())?;
        Ok(left)
    }

    /// May the actor change this node?
    pub fn may(&self, id: Id) -> Result<&Doing, String> {
        let Some(doing) = &self.doing else {
            return Err("nodes are there only while a message is handled".into());
        };
        if !self.tree.has(id) {
            return Err("the node is gone".into());
        }
        if !self.tree.below(id, doing.actor) {
            let (actor, other) = (self.called(doing.actor), self.called(id));
            return Err(format!("{actor} can't change {other}: send it a message"));
        }
        Ok(doing)
    }

    /// Sets a property. Another model brings its parts, and may need the messages for them.
    pub fn change(&mut self, id: Id, name: &str, value: Value) -> Result<(), String> {
        let mark = self.tree.mark();
        self.set(id, name, value)?;
        let mut told = Vec::new();
        let fitted = if is_look(name) {
            self.fit(id, &mut told)
        } else if is_view(name) {
            self.can_view(id)
        } else {
            Ok(())
        };
        let done = fitted.and_then(|()| self.tell_made(told));
        if done.is_err() {
            // A script can catch this, and must not find what is half made.
            self.tree.undo(mark);
        }
        done
    }

    /// Can the model that a node shows on a screen be made, of its materials?
    fn can_view(&self, id: Id) -> Result<(), String> {
        if let Some(look) = Look::viewed(&self.tree, id) {
            self.models.get(&look).map_err(|fault| fault.to_string())?;
        }
        Ok(())
    }

    pub fn tell_made(&mut self, told: Vec<Id>) -> Result<(), String> {
        for id in told {
            let mut message = self.message(id, "made", BTreeMap::new())?;
            message.from = None;
            self.doing()?.out.push(message);
        }
        Ok(())
    }

    fn set(&mut self, id: Id, name: &str, value: Value) -> Result<(), String> {
        if ["terrain.seed", "node.turn", "node.scale"].contains(&name) {
            let has = |n: &str| {
                if n == name {
                    Some(&value)
                } else {
                    self.tree.get(id, n)
                }
            };
            let package = self.package.as_ref();
            // Without the module, that is what is told.
            let can = package.is_none_or(|p| p.manifest.has("terrain"));
            if can && has("terrain.seed").is_some_and(|v| *v != Value::Null) {
                land::fits(has)?;
            }
        }
        self.set_one(id, name, value)
    }

    /// Without a look at the others that it has to fit.
    fn set_one(&mut self, id: Id, name: &str, value: Value) -> Result<(), String> {
        self.may(id)?;
        if is_look(name) && self.tree.get(id, "model.part").is_some() {
            return Err("a part has the shape of its model: use a node below it".into());
        }
        let size = value.size();
        if self.tree.size() + size > MOST_HELD {
            return Err("the properties of the app hold too much".into());
        }
        // Each that watches gets a copy.
        charge(size * self.watchers(id, name).count()).map_err(|e| e.to_string())?;
        let new = (value != Value::Null).then_some(value);
        match components::owner(name)? {
            Owner::App => self.tree.set(id, name, new),
            Owner::Engine(property) => {
                let name = property.name;
                match property.who {
                    Who::Anyone => {}
                    Who::Files => return Err(format!("`{name}` can't change while the app runs")),
                    Who::Engine => return Err(format!("`{name}` is set by the engine")),
                }
                if let Some(value) = &new {
                    property.check(value)?;
                    if let Some(package) = &self.package {
                        package.check(name, value)?;
                    }
                }
                self.tree.set(id, property.name, new);
                if let (true, Some(doing)) = (name.starts_with("terrain."), &self.doing) {
                    // Another land has to be made and paid for anew.
                    doing.columns.borrow_mut().clear();
                }
            }
        }
        Ok(())
    }

    fn get(&self, id: Id, name: &str) -> Result<Option<Value>, String> {
        if !self.tree.has(id) {
            return Err("the node is gone".into());
        }
        components::owner(name)?;
        let name = if name == "name" { "node.name" } else { name };
        Ok(self.tree.get(id, name).cloned())
    }

    /// The devices, to be changed by a script.
    fn hands(&mut self) -> Result<&mut Input, String> {
        if self.doing()?.input.is_none() {
            let before = self.input.clone();
            self.doing()?.input = Some(before);
        }
        Ok(&mut self.input)
    }

    fn doing(&mut self) -> Result<&mut Doing, String> {
        let why = "this can be used only while a message is handled";
        self.doing.as_mut().ok_or_else(|| why.into())
    }

    fn message(
        &mut self,
        to: Id,
        what: &str,
        with: BTreeMap<String, Value>,
    ) -> Result<Message, String> {
        for own in ["what", "from"] {
            if with.contains_key(own) {
                return Err(format!("`{own}` of a message is set by the engine"));
            }
        }
        let waiting = self.queue.len() + self.later.len();
        let full = self.carried > MOST_HELD;
        let doing = self.doing()?;
        if full || waiting + doing.out.len() + doing.later.len() >= MOST_MESSAGES {
            return Err("too many messages are waiting".into());
        }
        Ok(Message {
            to,
            from: Some(doing.actor),
            what: what.to_owned(),
            with,
            round: doing.round.saturating_add(1),
        })
    }

    fn roll(&mut self) -> Result<f64, String> {
        self.doing()?;
        Ok(chance(&mut self.chance))
    }

    /// Can one more message wait?
    pub fn room(&self) -> bool {
        self.queue.len() + self.later.len() < MOST_MESSAGES && self.carried <= MOST_HELD
    }
}

/// From 0 up to 1. Splitmix64.
pub(crate) fn chance(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

impl World {
    fn clips(&mut self, id: Id, playing: &[Playing]) {
        let list: Vec<Value> = playing.iter().map(Playing::to_value).collect();
        let list = (!list.is_empty()).then_some(Value::List(list));
        self.tree.set(id, "model.clips", list);
    }

    /// A node with values of its own, which count before its parts are made.
    pub fn make_with(
        &mut self,
        up: Id,
        kind: &Kind,
        values: BTreeMap<String, Value>,
    ) -> Result<Id, String> {
        let mut told = Vec::new();
        let id = self.begin(Some(up), kind, &mut told)?;
        for (name, value) in values {
            self.set_one(id, &name, value)?;
        }
        if land::is_land(&self.tree, id) {
            land::fits(|name| self.tree.get(id, name))?;
        }
        self.can_view(id)?;
        self.finish(id, kind, &mut told)?;
        self.tell_made(told)?;
        Ok(id)
    }
}

impl Doing {
    /// Of an actor that has done nothing yet.
    pub fn of(actor: Id, round: u8, world: &World) -> Self {
        Self {
            actor,
            round,
            out: Vec::new(),
            later: Vec::new(),
            watches: Vec::new(),
            unwatches: Vec::new(),
            cancels: Vec::new(),
            save: false,
            cells: BTreeMap::new(),
            pushes: world.pushes.len(),
            input: None,
            shots: world.shots.len(),
            levels: None,
            refusal: None,
            asks: Vec::new(),
            focus: Vec::new(),
            columns: RefCell::default(),
        }
    }
}

/// Which model it is, and of what.
fn is_look(name: &str) -> bool {
    ["model.name", "model.material", "model.accent", "model.seed"].contains(&name)
}

/// The same for the model that is shown on a screen.
fn is_view(name: &str) -> bool {
    ["view.model", "view.material", "view.accent", "view.seed"].contains(&name)
}

/// The messages to those who watch what was changed: one for each property.
pub(crate) fn seen(world: &World, changes: &[Change], round: u8) -> Vec<Message> {
    let mut all: Vec<(Id, &str, Value, Value)> = Vec::new();
    for change in changes {
        let Change::Set { id, name, old, new } = change else {
            continue;
        };
        let new = new.clone().unwrap_or(Value::Null);
        if let Some(known) = all.iter_mut().find(|(i, n, ..)| i == id && n == name) {
            known.3 = new;
        } else if world.watchers(*id, name).next().is_some() {
            all.push((*id, name, old.clone().unwrap_or(Value::Null), new));
        }
    }
    let mut messages = Vec::new();
    for (id, name, old, new) in all.into_iter().filter(|(.., old, new)| old != new) {
        for watcher in world.watchers(id, name) {
            let with = [
                ("node", Value::Node(id)),
                ("name", name.into()),
                ("old", old.clone()),
                ("new", new.clone()),
            ];
            messages.push(Message {
                to: watcher,
                from: None,
                what: "changed".into(),
                with: with.map(|(k, v)| (k.to_owned(), v)).into(),
                round: round.saturating_add(1),
            });
        }
    }
    messages
}

impl World {
    fn watchers(&self, id: Id, name: &str) -> impl Iterator<Item = Id> {
        let from = (id, name.to_owned(), Id(0));
        let to = (id, name.to_owned(), Id(u32::MAX));
        self.watches.range(from..=to).map(|(.., watcher)| *watcher)
    }
}
