//! What scripts see of an app: nodes, messages, chance and files. Koto calls this, and it changes
//! the `World`.

use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};

use koto::{
    derive::*,
    prelude::*,
    runtime,
    runtime::{Result as Koto, charge},
};
use serde::{Deserialize, Serialize};

use crate::{
    acts::{Done, Listed},
    blocks::{Blocks, Plan, Row, Sets, States},
    cells::{Field, MOST_CELLS, Shape, State, TOO_MANY, Work},
    clips::{self, Offset, Playing},
    components::{self, Owner, Who},
    input::{self, Input, Person},
    land::{self, Lay},
    models::{Look, Made, Models, VOXELS},
    outside::{Outside, Wish},
    package::{Kind, Package},
    paths::path,
    physics::{Physics, Push, Pushed},
    place::{self, Frame},
    sounds::{Fade, MOST_SHOTS, Shot, Sounds, Track},
    space::space,
    talk::Talk,
    tree::{self, Change, Id, Tree},
    value::Value,
};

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

/// All that an app is while it runs. What is saved is all that later steps depend on.
#[derive(Default, Serialize, Deserialize)]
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
    carried: usize,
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
        let own = Frame::own(&self.tree, id);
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
    fn change(&mut self, id: Id, name: &str, value: Value) -> Result<(), String> {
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

/// From Koto. What is in lists and maps is copied, so no two actors ever share something that
/// both can change.
pub(crate) fn from_koto(value: &KValue) -> Result<Value, String> {
    let copied = copy(value, 0, &mut 0)?;
    charge(copied.size()).map_err(|e| e.to_string())?;
    Ok(copied)
}

fn copy(value: &KValue, depth: usize, count: &mut usize) -> Result<Value, String> {
    *count += 1;
    if depth > DEEPEST || *count > MOST_VALUES {
        return Err("the value is too deep or too large, or is inside itself".into());
    }
    let mut list = |values: &[KValue]| {
        let all = values.iter().map(|v| copy(v, depth + 1, count));
        Ok(Value::List(all.collect::<Result<_, String>>()?))
    };
    match value {
        KValue::Null => Ok(Value::Null),
        KValue::Bool(flag) => Ok(Value::Flag(*flag)),
        KValue::Number(KNumber::I64(n)) => Ok(Value::Int(*n)),
        KValue::Number(KNumber::F64(n)) if n.is_finite() => Ok(Value::Float(*n)),
        KValue::Number(_) => Err("a number without a value, such as 0 / 0".into()),
        KValue::Str(text) => Ok(Value::Text(text.to_string())),
        KValue::List(values) => list(&values.data()),
        KValue::Tuple(values) => list(values.data()),
        KValue::Map(map) => {
            let mut all = BTreeMap::new();
            for (key, value) in map.data().iter() {
                let KValue::Str(key) = key.value() else {
                    return Err("the keys of a map must be text".into());
                };
                all.insert(key.to_string(), copy(value, depth + 1, count)?);
            }
            Ok(Value::Map(all))
        }
        KValue::Object(object) => match object.cast::<Node>() {
            Ok(node) => Ok(Value::Node(node.id)),
            Err(_) => Err(format!("{} can't be kept", value.type_as_string())),
        },
        _ => Err(format!("{} can't be kept", value.type_as_string())),
    }
}

/// A node that is gone becomes null.
pub(crate) fn to_koto(world: &Shared, value: &Value) -> KValue {
    match value {
        Value::Null => KValue::Null,
        Value::Flag(flag) => (*flag).into(),
        Value::Int(n) => (*n).into(),
        Value::Float(n) => (*n).into(),
        Value::Text(text) => text.as_str().into(),
        Value::Node(id) => {
            if world.borrow().tree.has(*id) {
                Node::value(world, *id)
            } else {
                KValue::Null
            }
        }
        // One that can't be changed in place, as that would not reach the property.
        Value::List(list) => {
            let all: Vec<KValue> = list.iter().map(|v| to_koto(world, v)).collect();
            KValue::Tuple(all.into())
        }
        Value::Map(map) => map_to_koto(world, map).into(),
    }
}

pub(crate) fn map_to_koto(world: &Shared, map: &BTreeMap<String, Value>) -> KMap {
    let all = KMap::with_capacity(map.len() + 2);
    for (key, value) in map {
        all.insert(key.as_str(), to_koto(world, value));
    }
    all
}

#[derive(Clone, KotoCopy, KotoType)]
#[koto(type_name = "Node")]
struct Node {
    id: Id,
    world: Shared,
}

fn text<'a>(args: &'a [KValue], at: usize, of: &str) -> Koto<&'a str> {
    match args.get(at) {
        Some(KValue::Str(text)) => Ok(text.as_str()),
        _ => runtime_error!("{of} was expected, as text"),
    }
}

fn values(args: &[KValue], at: usize) -> Koto<BTreeMap<String, Value>> {
    let Some(value) = args.get(at) else {
        return Ok(BTreeMap::new());
    };
    match from_koto(value).map_err(runtime::Error::from)? {
        Value::Map(map) => Ok(map),
        _ => runtime_error!("the values are a map, as {{count: 2}}"),
    }
}

fn node(args: &[KValue], at: usize) -> Koto<Id> {
    match args.get(at) {
        Some(KValue::Object(object)) => Ok(object.cast::<Node>()?.id),
        _ => runtime_error!("a node was expected"),
    }
}

impl Node {
    fn value(world: &Shared, id: Id) -> KValue {
        let world = world.clone();
        KObject::from(Self { id, world }).into()
    }

    fn maybe(&self, id: Option<Id>) -> KValue {
        id.map_or(KValue::Null, |id| Self::value(&self.world, id))
    }

    fn frame(&self) -> Koto<Frame> {
        let world = self.world.borrow();
        if !world.tree.has(self.id) {
            return runtime_error!("the node is gone");
        }
        Ok(world.frame(self.id))
    }
}

fn three(value: [f64; 3]) -> KValue {
    KValue::Tuple(value.map(KValue::from).to_vec().into())
}

#[koto_impl]
impl Node {
    #[koto_method]
    fn get(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        let value = self.world.borrow().get(self.id, name)?;
        if let Some(value) = value {
            charge(value.size())?;
            return Ok(to_koto(&self.world, &value));
        }
        if name == "body.mass"
            && let Some(mass) = self.world.borrow().masses.get(&self.id)
        {
            return Ok((*mass).into());
        }
        if let Some(other) = args.get(1) {
            return Ok(other.clone());
        }
        let first = match components::owner(name) {
            Ok(Owner::Engine(property)) => property.first(),
            _ => None,
        };
        Ok(first.map_or(KValue::Null, |v| to_koto(&self.world, &v)))
    }

    /// All properties of one of the app's own components, by what follows the dot: `me.all 'item'`.
    #[koto_method]
    fn all(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the first part of a name")?;
        let start = format!("{}.", name.trim_end_matches('.'));
        let world = self.world.borrow();
        world.get(self.id, &format!("{start}x")).or_else(|why| {
            // One of the engine has no property `x`, but may have others.
            if world.tree.has(self.id) {
                Ok(None)
            } else {
                Err(why)
            }
        })?;
        let all = KMap::new();
        let own = world.tree.properties(self.id);
        for (name, value) in own.filter_map(|(n, v)| Some((n.strip_prefix(&start)?, v))) {
            charge(1 + value.size())?;
            all.insert(name, to_koto(&self.world, value));
        }
        Ok(all.into())
    }

    #[koto_method]
    fn set(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        let Some(value) = args.get(1) else {
            return runtime_error!("a value for `{name}` was expected");
        };
        let value = from_koto(value)?;
        self.world.borrow_mut().change(self.id, name, value)?;
        Ok(KValue::Null)
    }

    #[koto_method]
    fn add(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        let Some(KValue::Number(by)) = args.get(1) else {
            return runtime_error!("a number to add to `{name}` was expected");
        };
        let sum = match self.get(&args[..1])? {
            KValue::Null => *by,
            KValue::Number(old) => old + *by,
            other => {
                let kind = other.type_as_string();
                return runtime_error!("`{name}` is {kind}, not a number");
            }
        };
        let value = from_koto(&KValue::Number(sum))?;
        self.world.borrow_mut().set(self.id, name, value)?;
        Ok(KValue::Null)
    }

    #[koto_method]
    fn make(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a kind")?;
        let values = values(args, 1)?;
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let kinds = world.kinds.clone();
        let Some(kind) = kinds.get(name) else {
            return runtime_error!("there is no nodes/{name}.toml");
        };
        if world.tree.depth(self.id) + kind.height() > tree::DEEPEST {
            let most = tree::DEEPEST;
            return runtime_error!("there can be {most} nodes below each other, not more");
        }
        let mark = world.tree.mark();
        let made = world.make_with(self.id, kind, values);
        if made.is_err() {
            // A script can catch this, and must not find one that is half made.
            world.tree.undo(mark);
        }
        drop(world);
        Ok(Self::value(&self.world, made?))
    }

    #[koto_method]
    fn remove(&self) -> Koto<KValue> {
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        if world.tree.up(self.id).is_none() {
            return runtime_error!("the root of an app stays");
        }
        world.tree.remove(self.id);
        Ok(KValue::Null)
    }

    /// It stays where it is in the world.
    #[koto_method]
    fn move_to(&self, args: &[KValue]) -> Koto<KValue> {
        let up = node(args, 0)?;
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        world.may(up)?;
        if world.tree.get(self.id, "model.part").is_some() {
            return runtime_error!("a part stays in its model");
        }
        let own = world.frame(self.id).within(&world.frame(up));
        let tree = &mut world.tree;
        let fits = own.at.iter().chain([&own.scale]).all(|n| n.is_finite());
        if !fits || !(1e-6..=1e6).contains(&own.scale) {
            return runtime_error!("the node would be too far, too large or too small there");
        }
        if land::is_land(tree, self.id) && (own.angles() != [0.0; 3] || own.scale != 1.0) {
            return runtime_error!("a node with `terrain` can't be turned or scaled there");
        }
        if tree.depth(up) + tree.height(self.id) > tree::DEEPEST {
            let most = tree::DEEPEST;
            return runtime_error!("there can be {most} nodes below each other, not more");
        }
        if !tree.move_to(self.id, up) {
            return runtime_error!("a node can't be moved below itself, and the root stays");
        }
        tree.set(self.id, "node.place", Some(own.at.into()));
        tree.set(self.id, "node.turn", Some(own.angles().into()));
        tree.set(self.id, "node.scale", Some(Value::Float(own.scale)));
        Ok(KValue::Null)
    }

    #[koto_method]
    fn find(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "a name")?;
        let found = self.world.borrow().tree.find(self.id, name);
        Ok(self.maybe(found))
    }

    #[koto_method]
    fn up(&self) -> KValue {
        let up = self.world.borrow().tree.up(self.id);
        self.maybe(up)
    }

    #[koto_method]
    fn down(&self) -> KValue {
        let down = self.world.borrow().tree.down(self.id).to_vec();
        let all: Vec<_> = down.iter().map(|d| Self::value(&self.world, *d)).collect();
        KValue::Tuple(all.into())
    }

    #[koto_method]
    fn root(&self) -> KValue {
        let root = self.world.borrow().tree.root();
        self.maybe(root)
    }

    #[koto_method]
    fn place(&self) -> Koto<KValue> {
        Ok(three(self.frame()?.at))
    }

    #[koto_method]
    fn ahead(&self) -> Koto<KValue> {
        Ok(three(self.frame()?.ahead()))
    }

    /// How it is turned in the world, as `node.turn` is on the node above it.
    #[koto_method]
    fn turn(&self) -> Koto<KValue> {
        Ok(three(self.frame()?.angles()))
    }

    /// A place in the node, as a place in the world. With `{way: true}` a direction, which only
    /// turns.
    #[koto_method]
    fn to_world(&self, args: &[KValue]) -> Koto<KValue> {
        let (at, way) = place_or_way(args)?;
        let frame = self.frame()?;
        Ok(three(if way { frame.way(at) } else { frame.put(at) }))
    }

    /// A place in the world, as a place in the node. The other way round.
    #[koto_method]
    #[allow(clippy::wrong_self_convention)]
    fn from_world(&self, args: &[KValue]) -> Koto<KValue> {
        let (at, way) = place_or_way(args)?;
        let frame = self.frame()?;
        let found = if way {
            frame.way_seen(at)
        } else {
            frame.seen(at)
        };
        Ok(three(found))
    }

    /// Turns it towards a node or a place, at most so many degrees. Gives how many are left.
    #[koto_method]
    fn aim(&self, args: &[KValue]) -> Koto<KValue> {
        let to = match args.first() {
            Some(KValue::Object(_)) => {
                let to = node(args, 0)?;
                let world = self.world.borrow();
                if !world.tree.has(to) {
                    return runtime_error!("the node is gone");
                }
                world.frame(to).at
            }
            Some(other) => match from_koto(other)?.three() {
                Some(at) => at,
                None => return runtime_error!("a node or a place was expected"),
            },
            None => return runtime_error!("a node or a place was expected"),
        };
        let mut options = Options::read(args, 1)?;
        let axes = match options.text("axis")?.as_deref() {
            None => [true, true],
            Some("x") => [true, false],
            Some("y") => [false, true],
            Some(other) => {
                return runtime_error!("`axis` is x, for up and down, or y, not {other}");
            }
        };
        let most = options.number("most", f64::INFINITY)?;
        options.end()?;
        if most < 0.0 {
            return runtime_error!("`most` can't be less than 0");
        }
        let left = self.world.borrow_mut().aim(self.id, to, axes, most)?;
        Ok(left.into())
    }

    /// Plays a clip of the node's model.
    #[koto_method]
    fn play(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a clip")?;
        let mut options = Options::read(args, 1)?;
        let speed = options.number("speed", 1.0)?;
        let blend = options.number("blend", 0.0)?;
        let looped = options.flag("repeat")?;
        options.end()?;
        if speed == 0.0 || speed.abs() > 1000.0 || !(0.0..=600.0).contains(&blend) {
            return runtime_error!("`speed` can't be 0 or over 1000, and `blend` is 0 to 600");
        }
        let mut world = self.world.borrow_mut();
        let by = world.may(self.id)?.actor;
        let Some(made) = world.made(self.id) else {
            return runtime_error!("{} has no model with clips", world.called(self.id));
        };
        if !made.clips.contains_key(name) {
            return runtime_error!("its model has no clip `{name}`");
        }
        let mut playing = Playing::all(world.tree.get(self.id, "model.clips"));
        playing.retain(|p| p.name != name);
        if playing.len() == MOST_CLIPS {
            playing.remove(0);
        }
        playing.push(Playing {
            name: name.to_owned(),
            by,
            since: world.now as i64,
            speed,
            looped,
            blend,
            stop: None,
            ended: false,
        });
        world.clips(self.id, &playing);
        Ok(KValue::Null)
    }

    /// Takes a clip away, at once or in `blend` seconds.
    #[koto_method]
    fn stop(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a clip")?;
        let mut options = Options::read(args, 1)?;
        let blend = options.number("blend", 0.0)?;
        options.end()?;
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let now = world.now as i64;
        let mut playing = Playing::all(world.tree.get(self.id, "model.clips"));
        if blend > 0.0 {
            let one = playing
                .iter_mut()
                .filter(|p| p.name == name && p.stop.is_none());
            one.for_each(|p| p.stop = Some((now, blend)));
        } else {
            playing.retain(|p| p.name != name);
        }
        world.clips(self.id, &playing);
        Ok(KValue::Null)
    }

    /// Pushes its body during this step, in newtons as the world sees it.
    #[koto_method]
    fn push(&self, args: &[KValue]) -> Koto<KValue> {
        self.pushes(args, Push::Force)
    }

    /// Pushes its body at once, in newton seconds.
    #[koto_method]
    fn kick(&self, args: &[KValue]) -> Koto<KValue> {
        self.pushes(args, Push::Kick)
    }

    /// Turns its body during this step, in newton metres around the axes of the world.
    #[koto_method]
    fn twist(&self, args: &[KValue]) -> Koto<KValue> {
        self.pushes(args, Push::Twist)
    }

    /// Puts a block where a place is, or takes the one there away with `empty`.
    #[koto_method]
    fn put(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let block = text(args, 1, "the id of a block")?;
        let states = values(args, 2)?;
        self.world.borrow_mut().put(self.id, at, block, &states)?;
        Ok(KValue::Null)
    }

    /// The block at a place: its id as `is`, and its states.
    #[koto_method]
    fn block(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let world = self.world.borrow();
        let found = world.block_at(self.id, at)?;
        let seen = |(number, (_, at))| world.blocks.seen_at(number, at);
        let (id, states) = world.blocks.named(found.map_or(0, seen));
        let all = KMap::with_capacity(states.len() + 1);
        all.insert("is", id);
        for (name, value) in &states {
            all.insert(name.as_str(), to_koto(&self.world, value));
        }
        Ok(all.into())
    }

    /// The material at a place, of a block or of the land, or null if nothing is there.
    #[koto_method]
    fn cell(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let world = self.world.borrow();
        charge(world.asks_in(self.id, at, at))?;
        let found = world.material_at(self.id, at)?;
        Ok(found.map_or(KValue::Null, |name| name.as_str().into()))
    }

    /// Fills a shape with a block, whatever was there.
    #[koto_method]
    fn fill(&self, args: &[KValue]) -> Koto<KValue> {
        self.fill_with(args, false)
    }

    /// Writes a model as cells of its materials: `me.paste 'house', (0, 0, 4), {turn: 90}`. The place
    /// is that of the model's 0. Gives how many cells it has.
    #[koto_method]
    fn paste(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a model")?.to_owned();
        let at = place_of(args.get(1))?;
        let mut options = Options::read(args, 2)?;
        let turn = options.number("turn", 0.0)?;
        let (material, accent) = (options.text("material")?, options.text("accent")?);
        options.end()?;
        if turn % 90.0 != 0.0 {
            return runtime_error!("`turn` is 0, 90, 180 or 270 degrees, not {turn}");
        }
        let quarters = (turn / 90.0).rem_euclid(4.0) as u8;
        let look = Look {
            name,
            material,
            accent,
        };
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let models = world.models.clone();
        let voxels = models.voxels(&look).map_err(|fault| fault.to_string())?;
        charge(voxels.len() / CELLS_A_STEP)?;
        let count = world.paste(self.id, &voxels, at, quarters)?;
        Ok((count as i64).into())
    }

    /// Changes the blocks in a shape to another one of the same size. Emptiness stays.
    #[koto_method]
    fn paint(&self, args: &[KValue]) -> Koto<KValue> {
        self.fill_with(args, true)
    }

    /// Takes the blocks in a shape away, and gives how many there were of each. With `size` it
    /// breaks them down to so many voxels, and takes only what is in the shape.
    #[koto_method]
    fn dig(&self, args: &[KValue]) -> Koto<KValue> {
        let (shape, size) = shape_and(args, Some("size"))?;
        let mut world = self.world.borrow_mut();
        world.block(self.id, "empty", &States::new(), 0)?;
        if let Some(level) = world.land_level(self.id) {
            // All of them are looked at, also where nothing is.
            charge(shape.cells(level).min(1e9) as usize / CELLS_A_STEP)?;
            let [low, high] = around(&shape);
            charge(world.asks_in(self.id, low, high))?;
        }
        let size = match size {
            Some(size) => Some(world.dig_size(self.id, &size)?),
            None => None,
        };
        let gone = world.shape(self.id, shape, Work::Dig(size), None)?;
        let mut counts = BTreeMap::<&str, usize>::new();
        for (number, count) in &gone {
            *counts.entry(world.blocks.named(*number).0).or_default() += count;
        }
        charge(counts.values().sum::<usize>() / CELLS_A_STEP)?;
        let all = KMap::with_capacity(counts.len());
        for (id, count) in counts {
            all.insert(id, count as i64);
        }
        Ok(all.into())
    }

    /// The actor gets `changed` when it changes.
    #[koto_method]
    fn watch(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        components::owner(name)?;
        let name = if name == "name" { "node.name" } else { name };
        let mut world = self.world.borrow_mut();
        if world.watches.len() >= MOST_WATCHES {
            return runtime_error!("too much is watched");
        }
        let doing = world.doing()?;
        let watch = (self.id, name.to_owned(), doing.actor);
        doing.watches.push(watch);
        Ok(KValue::Null)
    }

    /// The actor no longer gets `changed`.
    #[koto_method]
    fn unwatch(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        components::owner(name)?;
        let name = if name == "name" { "node.name" } else { name };
        let mut world = self.world.borrow_mut();
        let doing = world.doing()?;
        let watch = (self.id, name.to_owned(), doing.actor);
        doing.watches.retain(|w| *w != watch);
        doing.unwatches.push(watch);
        Ok(KValue::Null)
    }

    /// Once, from where the node is, with the settings of its `sound`. Its own file if none is said.
    #[koto_method]
    fn play_sound(&self, args: &[KValue]) -> Koto<KValue> {
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let file = match args.first() {
            None => world.tree.get(self.id, "sound.file").cloned(),
            Some(_) => Some(text(args, 0, "the path of a sound")?.into()),
        };
        let Some(file) = file.as_ref().and_then(Value::text) else {
            return runtime_error!("the path of a sound was expected, as 'sounds/bell.ogg'");
        };
        let at = world.frame(self.id).at;
        let shot = world.shot(Some(self.id), file, at)?;
        let shot = louder(shot, Options::read(args, 1)?)?;
        fire(&mut world, shot)?;
        Ok(KValue::Null)
    }

    /// Text to speech, from where the node is, with the settings of its `sound`.
    #[koto_method]
    fn say(&self, args: &[KValue]) -> Koto<KValue> {
        let text = text(args, 0, "what to say")?.to_owned();
        let mut options = Options::read(args, 1)?;
        let (voice, language) = (options.text("voice")?, options.text("language")?);
        options.end()?;
        let mut world = self.world.borrow_mut();
        if world.doing()?.actor != self.id {
            return runtime_error!("a node speaks only for itself: send it a message to say this");
        }
        world.ask(Wish::Say {
            text,
            voice,
            language,
        })?;
        Ok(KValue::Null)
    }

    /// How far the person of this node presses an action, −1 to 1.
    #[koto_method]
    fn action(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of an action")?;
        let world = self.world.borrow();
        if !world.actions.contains(name) {
            return runtime_error!("there is no action `{name}` in input/actions.toml");
        }
        let person = input::person(&world.tree, self.id);
        Ok(person.map_or(0.0, |p| world.input.action(p, name)).into())
    }

    #[koto_method]
    fn send(&self, args: &[KValue]) -> Koto<KValue> {
        let what = text(args, 0, "the name of a message")?;
        let with = values(args, 1)?;
        let mut world = self.world.borrow_mut();
        let message = world.message(self.id, what, with)?;
        world.doing()?.out.push(message);
        Ok(KValue::Null)
    }

    #[koto_method]
    fn after(&self, args: &[KValue]) -> Koto<KValue> {
        let seconds = match args.first() {
            Some(KValue::Number(n)) if f64::from(n) >= 0.0 => f64::from(n),
            _ => return runtime_error!("seconds were expected, not less than 0"),
        };
        let what = text(args, 1, "the name of a message")?;
        let with = values(args, 2)?;
        let mut world = self.world.borrow_mut();
        let message = world.message(self.id, what, with)?;
        // Never this step, and not a step late because 0.1 * 60 is a little more than 6.
        let steps = ((seconds * 60.0 - 1e-6).ceil() as u64).max(1);
        let due = world.now.saturating_add(steps);
        world.doing()?.later.push((due, message));
        Ok(KValue::Null)
    }

    /// Takes back what the actor has sent to this node with `after`, and what has not come yet.
    #[koto_method]
    fn cancel(&self, args: &[KValue]) -> Koto<KValue> {
        let what = text(args, 0, "the name of a message")?;
        let mut world = self.world.borrow_mut();
        let doing = world.doing()?;
        let to = self.id;
        doing.later.retain(|(_, m)| m.to != to || m.what != what);
        doing.cancels.push((to, what.to_owned()));
        Ok(KValue::Null)
    }
}

impl KotoObject for Node {
    fn display(&self, ctx: &mut DisplayContext) -> Koto<()> {
        ctx.append(self.world.borrow().called(self.id));
        Ok(())
    }

    fn equal(&self, other: &KValue) -> Koto<bool> {
        Ok(match other {
            KValue::Object(o) => o.cast::<Node>().is_ok_and(|o| o.id == self.id),
            _ => false,
        })
    }
}

/// A gamepad that scripts press.
#[derive(Clone, KotoCopy, KotoType)]
#[koto(type_name = "Device")]
struct Pad {
    id: i64,
    world: Shared,
}

impl Pad {
    fn feel(&self, control: &str, far: f64) -> Koto<()> {
        let mut world = self.world.borrow_mut();
        let hands = world.hands()?;
        match hands.devices.get(&self.id) {
            Some(device) if device.kind == input::VIRTUAL => {}
            Some(_) => return runtime_error!("only a virtual device can be pressed by a script"),
            None => return runtime_error!("the device is gone"),
        }
        hands.feel(self.id, control, far);
        Ok(())
    }
}

#[koto_impl]
impl Pad {
    /// A button of a gamepad, or a key. All the way, if not said how far.
    #[koto_method]
    fn press(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a button")?;
        let key = input::key(name);
        let name = if input::on_pad(name) { name } else { &key };
        if !input::on_pad(name) && !input::is_key(name) {
            let all = input::BUTTONS.join(", ");
            return runtime_error!(
                "there is no button `{name}`. There are {all}, and keys as KeyW."
            );
        }
        let far = match args.get(1) {
            None => 1.0,
            Some(KValue::Number(n)) => f64::from(n),
            Some(KValue::Bool(down)) => *down as u8 as f64,
            _ => return runtime_error!("how far is a number from 0 to 1"),
        };
        self.feel(name, far)?;
        Ok(KValue::Null)
    }

    /// `left` or `right`, and how far to the right and up.
    #[koto_method]
    fn stick(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "left or right")?;
        let name = name.trim_end_matches("-stick");
        let [Some(KValue::Number(x)), Some(KValue::Number(y))] = [args.get(1), args.get(2)] else {
            return runtime_error!("x and y were expected, each from -1 to 1");
        };
        if name != "left" && name != "right" {
            return runtime_error!("a stick is left or right, not `{name}`");
        }
        self.feel(&format!("{name}-stick-x"), x.into())?;
        self.feel(&format!("{name}-stick-y"), y.into())?;
        Ok(KValue::Null)
    }

    #[koto_method]
    fn remove(&self) -> Koto<KValue> {
        self.world.borrow_mut().hands()?.remove(self.id);
        Ok(KValue::Null)
    }
}

impl KotoObject for Pad {
    fn display(&self, ctx: &mut DisplayContext) -> Koto<()> {
        ctx.append(format!("device {}", self.id));
        Ok(())
    }
}

/// A device, or its number.
fn device(args: &[KValue], at: usize) -> Koto<i64> {
    match args.get(at) {
        Some(KValue::Object(object)) => Ok(object.cast::<Pad>()?.id),
        Some(KValue::Number(n)) => Ok(n.into()),
        _ => runtime_error!("a device or its number was expected"),
    }
}

/// `input` of scripts.
fn devices(world: &Shared) -> KMap {
    let all = KMap::with_type("input");
    let shared = world.clone();
    all.add_fn("devices", move |_| {
        let world = shared.borrow();
        let list = world.input.seen().map(|(id, device)| {
            let map = KMap::new();
            map.insert("device", id);
            map.insert("kind", device.kind.as_str());
            map.insert("name", device.name.as_str());
            map.insert("person", device.person.map_or(KValue::Null, KValue::from));
            KValue::from(map)
        });
        Ok(KValue::Tuple(list.collect::<Vec<_>>().into()))
    });
    let shared = world.clone();
    all.add_fn("read", move |ctx| {
        let id = device(ctx.args(), 0)?;
        let map = KMap::new();
        if let Some(device) = shared.borrow().input.devices.get(&id) {
            charge(device.held.len())?;
            for (name, far) in &device.held {
                map.insert(name.as_str(), *far);
            }
        }
        Ok(map.into())
    });
    let shared = world.clone();
    all.add_fn("virtual", move |ctx| {
        let name = text(ctx.args(), 0, "a name")?;
        let mut world = shared.borrow_mut();
        let own = |d: &input::Device| d.kind == input::VIRTUAL && d.name == name;
        let found = world.input.devices.iter().find(|(_, d)| own(d));
        let id = match found.map(|(id, _)| *id) {
            Some(id) => id,
            None => world.hands()?.add(input::VIRTUAL, name, None)?,
        };
        let world = shared.clone();
        Ok(KObject::from(Pad { id, world }).into())
    });
    let shared = world.clone();
    all.add_fn("mouse", move |ctx| {
        let person = match ctx.args().first() {
            Some(KValue::Number(n)) => n.into(),
            _ => return runtime_error!("a person was expected"),
        };
        let gone = shared.borrow().input.mouse(person);
        Ok(gone.map_or(KValue::Null, |[x, y]| {
            KValue::Tuple(vec![x.into(), y.into()].into())
        }))
    });
    let shared = world.clone();
    all.add_fn("give", move |ctx| {
        let id = device(ctx.args(), 0)?;
        let person = match ctx.args().get(1) {
            Some(KValue::Number(n)) => Some(n.into()),
            Some(KValue::Null) => None,
            _ => return runtime_error!("a person or null was expected"),
        };
        shared.borrow_mut().hands()?.give(id, person)?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    all.add_fn("rumble", move |ctx| {
        let numbers: Vec<f64> = ctx
            .args()
            .iter()
            .filter_map(|v| match v {
                KValue::Number(n) => Some(n.into()),
                _ => None,
            })
            .collect();
        let [person, low, high, seconds] = numbers[..] else {
            return runtime_error!("person, low, high and seconds were expected");
        };
        let mut world = shared.borrow_mut();
        let rumbles = &mut world.hands()?.rumbles;
        if rumbles.len() < 100 {
            let much = [low, high].map(|n| n.clamp(0.0, 1.0));
            rumbles.push((person as i64, much, seconds.clamp(0.0, 5.0)));
        }
        Ok(KValue::Null)
    });
    all
}

/// `machine` of scripts: what the computer of a person does, not the world.
fn machine(world: &Shared) -> KMap {
    let all = KMap::with_type("machine");
    let add = |name: &'static str, least: usize| {
        let shared = world.clone();
        all.add_fn(name, move |ctx| {
            let args = ctx.args();
            let Some(KValue::Number(person)) = args.first() else {
                return runtime_error!("a person was expected");
            };
            if args.len() <= least {
                return runtime_error!("`machine.{name}` needs more than that");
            }
            let rest = args[1..].iter().map(from_koto);
            let rest: Vec<Value> = rest.collect::<Result<_, _>>()?;
            let value = Value::List(rest);
            if value.size() > input::KEPT {
                return runtime_error!("that is too much for the computer of a person");
            }
            let mut world = shared.borrow_mut();
            let orders = &mut world.hands()?.orders;
            if orders.len() < 1000 {
                orders.push((person.into(), name.into(), value));
            }
            Ok(KValue::Null)
        });
    };
    for (name, least) in [
        ("copy", 1),
        ("full", 1),
        ("host", 0),
        ("join", 1),
        ("keep", 1),
        ("louder", 2),
        ("quit", 0),
        ("recall", 0),
    ] {
        add(name, least);
    }
    all
}

/// With its own `volume` and `pitch`, times those of the node.
fn louder(mut shot: Shot, mut options: Options) -> Koto<Shot> {
    shot.volume *= options.number("volume", 1.0)?;
    shot.pitch *= options.number("pitch", 1.0)?;
    shot.near = options.number("near", shot.near)?;
    shot.far = options.number("far", shot.far)?;
    shot.group = options.text("group")?.or(shot.group);
    options.end()?;
    let odd = !(0.0..=100.0).contains(&shot.volume) || !(0.01..=16.0).contains(&shot.pitch);
    if odd || shot.near <= 0.0 || shot.far <= 0.0 {
        return runtime_error!("`volume` is 0 to 100, `pitch` 0.01 to 16, and the others over 0");
    }
    Ok(shot)
}

fn fire(world: &mut World, shot: Shot) -> Koto<()> {
    if let Some(group) = &shot.group {
        world.sounds.check("sound.group", &group.as_str().into())?;
    }
    world.doing()?;
    // More at once is only noise.
    if world.shots.len() < MOST_SHOTS {
        world.shoot(shot);
    }
    Ok(())
}

/// `screen` of scripts.
fn screen(world: &Shared) -> KMap {
    let all = KMap::with_type("screen");
    let shared = world.clone();
    all.add_fn("focus", move |ctx| {
        let id = node(ctx.args(), 0)?;
        let person = match ctx.args().get(1) {
            None => None,
            Some(KValue::Number(n)) => Some(n.into()),
            _ => return runtime_error!("the person is a number"),
        };
        let mut world = shared.borrow_mut();
        let doing = world.doing()?;
        if doing.focus.len() < 16 {
            doing.focus.push((id, person));
        }
        Ok(KValue::Null)
    });
    all
}

/// `speech` of scripts.
fn speech(world: &Shared) -> KMap {
    let all = KMap::with_type("speech");
    let shared = world.clone();
    all.add_fn("hear", move |ctx| {
        let Some(KValue::Number(person)) = ctx.args().first() else {
            return runtime_error!("the number of a person was expected");
        };
        let person = i64::from(*person);
        shared.borrow_mut().ask(Wish::Hear { person })?;
        Ok(KValue::Null)
    });
    for (name, how) in [("can_say", "say"), ("can_hear", "hear")] {
        let shared = world.clone();
        all.add_fn(name, move |_| Ok(shared.borrow().can("speech", how).into()));
    }
    all
}

/// `mind` of scripts.
fn mind(world: &Shared) -> KMap {
    let all = KMap::with_type("mind");
    let shared = world.clone();
    all.add_fn("ask", move |ctx| {
        let asked = text(ctx.args(), 0, "what to ask")?;
        let mut options = Options::read(ctx.args(), 1)?;
        let about = options.text("about")?.unwrap_or_default();
        let keep = options.text("keep")?;
        let may = match options.0.remove("may") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(list)) => {
                let names = list
                    .iter()
                    .map(|v| Some((v.text()?.to_owned(), String::new())));
                names.collect::<Option<_>>().ok_or(MAY)?
            }
            Some(Value::Map(map)) => {
                let each = map
                    .iter()
                    .map(|(k, v)| Some((k.clone(), v.text()?.to_owned())));
                each.collect::<Option<_>>().ok_or(MAY)?
            }
            _ => return runtime_error!(MAY),
        };
        options.end()?;
        let odd = |(name, _): &(String, String)| {
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            name.is_empty() || name.len() > 40 || !name.chars().all(plain)
        };
        if may.len() > 16 || may.iter().any(odd) {
            return runtime_error!(MAY);
        }
        charge(asked.len() / 16)?;
        let mut world = shared.borrow_mut();
        let by = world.doing()?.actor;
        let talk = world.talk.with(by, keep.as_deref(), asked);
        world.ask(Wish::Ask {
            about,
            may,
            talk,
            keep,
        })?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    all.add_fn("can_ask", move |_| {
        Ok(shared.borrow().can("mind", "ask").into())
    });
    all
}

const MAY: &str = "`may` is up to 16 names of messages, as ['point_to'], or with what each does, as {point_to: 'Points at a place'}";

/// `sound` of scripts.
fn sound(world: &Shared) -> KMap {
    let all = KMap::with_type("sound");
    let shared = world.clone();
    all.add_fn("once", move |ctx| {
        let file = text(ctx.args(), 0, "the path of a sound")?;
        let at = place_of(ctx.args().get(1))?;
        let mut world = shared.borrow_mut();
        let shot = louder(world.shot(None, file, at)?, Options::read(ctx.args(), 2)?)?;
        fire(&mut world, shot)?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    all.add_fn("fade", move |ctx| {
        let name = text(
            ctx.args(),
            0,
            "a group and what to change, as 'music.volume',",
        )?;
        let [Some(KValue::Number(to)), seconds] = [ctx.args().get(1), ctx.args().get(2)] else {
            return runtime_error!("a number to fade to was expected");
        };
        let seconds = match seconds {
            Some(KValue::Number(n)) => n.into(),
            None => 0.0,
            _ => return runtime_error!("the seconds are a number"),
        };
        let mut world = shared.borrow_mut();
        let before = world.levels.clone();
        world.doing()?.levels.get_or_insert(before);
        world.fade(name, to.into(), seconds)?;
        Ok(KValue::Null)
    });
    all
}

impl Node {
    /// Without a place, a body is pushed in its middle, and through a node below it at that node.
    fn pushes(&self, args: &[KValue], how: Push) -> Koto<KValue> {
        let much = match args.first().map(from_koto).transpose()?.as_ref() {
            Some(value) => value.three(),
            None => None,
        };
        let Some(much) = much else {
            return runtime_error!("how much was expected, as (0, 100, 0)");
        };
        let mut at = match args.get(1) {
            Some(_) if matches!(how, Push::Twist) => {
                return runtime_error!("a twist has no place");
            }
            Some(at) => Some(place_of(Some(at))?),
            None => None,
        };
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let body = world.pushed(self.id)?;
        world.may(body)?;
        if body != self.id && at.is_none() {
            at = Some(world.frame(self.id).at);
        }
        world.pushes.push((body, how, much, at));
        Ok(KValue::Null)
    }

    fn fill_with(&self, args: &[KValue], paint: bool) -> Koto<KValue> {
        let shape = shape(args)?;
        let block = text(args, 1, "the id of a block")?;
        let states = values(args, 2)?;
        let mut world = self.world.borrow_mut();
        let number = world.block(self.id, block, &states, 0)?;
        if number == 0 {
            return runtime_error!("to take blocks away, use `dig`");
        }
        let level = world.blocks.level(number).unwrap_or(0);
        let cells = shape.cells(level);
        // One without a value is too much as well.
        if !matches!(
            cells.partial_cmp(&MOST_CELLS),
            Some(Ordering::Less | Ordering::Equal)
        ) {
            return runtime_error!(TOO_MANY);
        }
        charge(cells as usize / CELLS_A_STEP)?;
        let work = if paint {
            let [low, high] = around(&shape);
            charge(world.asks_in(self.id, low, high))?;
            Work::Paint(number, &states)
        } else {
            Work::Fill(number)
        };
        world.shape(self.id, shape, work, None)?;
        Ok(KValue::Null)
    }
}

/// The box around a shape, in metres.
fn around(shape: &Shape) -> [[f64; 3]; 2] {
    let [low, high] = match shape {
        Shape::Box(low, high) => [*low, *high],
        Shape::Ball(at, r) => [at.map(|v| v - r), at.map(|v| v + r)],
    };
    [low, high].map(|c| c.map(|v| v / VOXELS))
}

/// How many cells of a shape count as much as one instruction.
const CELLS_A_STEP: usize = 16;

fn place_or_way(args: &[KValue]) -> Koto<([f64; 3], bool)> {
    let at = place_of(args.first())?;
    let mut options = Options::read(args, 1)?;
    let way = options.flag("way")?;
    options.end()?;
    Ok((at, way))
}

fn place_of(value: Option<&KValue>) -> Koto<[f64; 3]> {
    let three = match value {
        Some(value) => from_koto(value)?.three(),
        None => None,
    };
    match three {
        Some(at) => Ok(at),
        None => runtime_error!("a place was expected, as (1, 0, 2)"),
    }
}

/// `{box: (x, y, z), at}` with `at` in the middle of its floor, or `{ball: radius, at}`. In metres,
/// where voxels are wanted.
fn shape(args: &[KValue]) -> Koto<Shape> {
    Ok(shape_and(args, None)?.0)
}

/// The same with one more key, which may be there.
fn shape_and(args: &[KValue], more: Option<&str>) -> Koto<(Shape, Option<Value>)> {
    let usage = "a shape is {box: (4, 1, 4), at: (0, 0, 0)} or {ball: 2, at: (0, 0, 0)}";
    let Some(value) = args.first() else {
        return runtime_error!(usage);
    };
    let Value::Map(mut map) = from_koto(value)? else {
        return runtime_error!(usage);
    };
    let more = more.and_then(|key| map.remove(key));
    let at = map.remove("at").as_ref().and_then(Value::three);
    let (size, radius) = (map.remove("box"), map.remove("ball"));
    let shape = match (at, size, radius) {
        (Some([x, y, z]), Some(size), None) => size.three().map(|[w, h, d]| {
            let low = [x - w / 2.0, y, z - d / 2.0];
            let high = [x + w / 2.0, y + h, z + d / 2.0];
            let fits = [w, h, d].iter().all(|v| *v > 0.0);
            fits.then(|| Shape::Box(low.map(|v| v * VOXELS), high.map(|v| v * VOXELS)))
        }),
        (Some(at), None, Some(radius)) => radius.number().map(|r| {
            let at = at.map(|v| v * VOXELS);
            (r > 0.0).then_some(Shape::Ball(at, r * VOXELS))
        }),
        _ => None,
    };
    match shape.flatten().filter(|_| map.is_empty()) {
        Some(shape) => Ok((shape, more)),
        None => runtime_error!(usage),
    }
}

/// What a call was given as a map, such as `{speed: 2}`.
struct Options(BTreeMap<String, Value>);

impl Options {
    fn read(args: &[KValue], at: usize) -> Koto<Self> {
        Ok(Self(values(args, at)?))
    }

    fn number(&mut self, name: &str, otherwise: f64) -> Koto<f64> {
        match self.0.remove(name) {
            None => Ok(otherwise),
            Some(value) => match value.number() {
                Some(n) => Ok(n),
                None => runtime_error!("`{name}` is a number, not {}", value.kind()),
            },
        }
    }

    fn flag(&mut self, name: &str) -> Koto<bool> {
        match self.0.remove(name) {
            None => Ok(false),
            Some(Value::Flag(flag)) => Ok(flag),
            Some(other) => runtime_error!("`{name}` is true or false, not {}", other.kind()),
        }
    }

    fn text(&mut self, name: &str) -> Koto<Option<String>> {
        match self.0.remove(name) {
            None => Ok(None),
            Some(Value::Text(text)) => Ok(Some(text)),
            Some(other) => runtime_error!("`{name}` is text, not {}", other.kind()),
        }
    }

    fn end(self) -> Koto<()> {
        match self.0.keys().next() {
            Some(name) => runtime_error!("there is no option `{name}`"),
            None => Ok(()),
        }
    }
}

impl World {
    fn clips(&mut self, id: Id, playing: &[Playing]) {
        let list: Vec<Value> = playing.iter().map(Playing::to_value).collect();
        let list = (!list.is_empty()).then_some(Value::List(list));
        self.tree.set(id, "model.clips", list);
    }

    /// A node with values of its own, which count before its parts are made.
    fn make_with(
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

/// Which model it is, and of what.
fn is_look(name: &str) -> bool {
    ["model.name", "model.material", "model.accent"].contains(&name)
}

/// The same for the model that is shown on a screen.
fn is_view(name: &str) -> bool {
    ["view.model", "view.material", "view.accent"].contains(&name)
}

pub(crate) const ITERATOR: &str = "holds an iterator, which can be used only once: add .to_list()";

/// Koto's own ways to files, programs and the clock are taken out.
fn closed(prelude: &KMap) {
    for name in ["io", "os"] {
        prelude.remove(name);
    }
    if let Some(KValue::Map(koto)) = prelude.get("koto") {
        for name in ["load", "run", "script_dir", "script_path"] {
            koto.remove(name);
        }
    }
}

/// For model files, which know nothing of the app: they can only write to a log.
pub(crate) fn bare(prelude: &KMap, log: &Rc<RefCell<Vec<String>>>) {
    closed(prelude);
    for name in ["log", "print"] {
        let log = log.clone();
        prelude.add_fn(name, move |ctx| {
            let line = line(ctx)?;
            let mut log = log.borrow_mut();
            if log.len() < MOST_LINES {
                log.push(line);
            }
            Ok(KValue::Null)
        });
    }
}

fn line(ctx: &mut CallContext) -> Koto<String> {
    let mut line = String::new();
    for value in ctx.args().to_vec() {
        if !line.is_empty() {
            line.push(' ');
        }
        line += &ctx.vm.value_to_string(&value)?;
    }
    Ok(line)
}

/// Runs a script, unless it has run, and gives what it exports.
pub(crate) fn exports(vm: &mut KotoVm, name: &str) -> Koto<KMap> {
    let text = format!("import '{name}'");
    let settings = CompilerSettings::default();
    let chunk = ModuleLoader::default().compile_script(&text, None, settings)?;
    match vm.run(chunk)? {
        KValue::Map(exports) => Ok(exports),
        _ => unreachable!("a module is a map"),
    }
}

/// All that scripts can call besides nodes.
pub(crate) fn prelude(
    prelude: &KMap,
    world: &Shared,
    package: &Rc<Package>,
    physics: &Rc<RefCell<Physics>>,
) {
    closed(prelude);
    let shared = world.clone();
    prelude.add_fn("refuse", move |ctx| {
        let why = text(ctx.args(), 0, "the reason")?.to_owned();
        if let Some(doing) = &mut shared.borrow_mut().doing {
            doing.refusal.get_or_insert(why.clone());
        }
        runtime_error!(why)
    });
    for name in ["log", "print"] {
        let shared = world.clone();
        prelude.add_fn(name, move |ctx| {
            let line = line(ctx)?;
            shared.borrow_mut().log(line);
            Ok(KValue::Null)
        });
    }

    let chance = KMap::with_type("chance");
    let shared = world.clone();
    chance.add_fn("roll", move |_| Ok(shared.borrow_mut().roll()?.into()));
    let shared = world.clone();
    chance.add_fn("pick", move |ctx| {
        let all: Vec<KValue> = match ctx.args() {
            [KValue::List(list)] => list.data().to_vec(),
            [KValue::Tuple(list)] => list.data().to_vec(),
            _ => return runtime_error!("a list to pick from was expected"),
        };
        let at = shared.borrow_mut().roll()? * all.len() as f64;
        Ok(all.get(at as usize).cloned().unwrap_or(KValue::Null))
    });
    prelude.insert("chance", chance);

    let people = KMap::with_type("people");
    let shared = world.clone();
    people.add_fn("here", move |_| {
        let world = shared.borrow();
        charge(world.people.len())?;
        let one = |(person, about): (&i64, &Person)| {
            let map = KMap::new();
            map.insert("person", *person);
            map.insert("name", about.name.as_str());
            map.insert("host", about.at_host());
            map.insert("away", about.away.is_some());
            KValue::from(map)
        };
        let all: Vec<KValue> = world.people.iter().map(one).collect();
        Ok(KValue::Tuple(all.into()))
    });
    prelude.insert("people", people);

    let save = KMap::with_type("save");
    let shared = world.clone();
    save.add_fn("now", move |_| {
        shared.borrow_mut().doing()?.save = true;
        Ok(KValue::Null)
    });
    prelude.insert("save", save);

    let docs = KMap::with_type("docs");
    let shared = world.clone();
    docs.add_fn("read", move |ctx| {
        let path = text(ctx.args(), 0, "the path of a file")?.to_owned();
        shared.borrow_mut().ask(Wish::Read { path })?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    docs.add_fn("write", move |ctx| {
        let args = ctx.args();
        let path = text(args, 0, "the path of a file")?.to_owned();
        let content = text(args, 1, "what to write")?.to_owned();
        let version = match args.get(2) {
            Some(KValue::Str(version)) => Some(version.to_string()),
            Some(KValue::Null) => None,
            _ => {
                return runtime_error!(
                    "the version that was read was expected, or null for a new file"
                );
            }
        };
        charge(content.len() / 16)?;
        shared.borrow_mut().ask(Wish::Write {
            path,
            text: content,
            version,
        })?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    docs.add_fn("list", move |ctx| {
        let folder = text(ctx.args(), 0, "the path of a folder")?.to_owned();
        shared.borrow_mut().ask(Wish::List { folder })?;
        Ok(KValue::Null)
    });
    prelude.insert("docs", docs);

    let asks = KMap::with_type("asks");
    let shared = world.clone();
    asks.add_fn("has", move |ctx| {
        let name = text(ctx.args(), 0, "what app.toml asks for")?;
        Ok(shared.borrow().outside.allowed.contains(name).into())
    });
    prelude.insert("asks", asks);

    prelude.insert("speech", speech(world));
    prelude.insert("mind", mind(world));

    let blocks = KMap::with_type("blocks");
    let shared = world.clone();
    blocks.add_fn("of", move |ctx| {
        let tag = text(ctx.args(), 0, "a tag")?;
        let world = shared.borrow();
        let all = world.blocks.tagged(tag.trim_start_matches('#'));
        let all: Vec<KValue> = all.into_iter().map(KValue::from).collect();
        Ok(KValue::Tuple(all.into()))
    });
    let shared = world.clone();
    blocks.add_fn("hash", move |ctx| {
        let (id, states) = (
            text(ctx.args(), 0, "the id of a block")?,
            values(ctx.args(), 1)?,
        );
        let world = shared.borrow();
        let number = world.blocks.number(id, &states, 0)?;
        Ok(world.blocks.hash(number).into())
    });
    let shared = world.clone();
    blocks.add_fn("rule", move |ctx| {
        let name = text(ctx.args(), 0, "the name of a rule")?.to_owned();
        let keys = values(ctx.args(), 1)?;
        let mut world = shared.borrow_mut();
        if world.doing.is_some() {
            return runtime_error!("rules are made only while the app is loaded, above `export`");
        }
        world.rows.push(Row {
            file: "a script".into(),
            line: None,
            name,
            keys: keys.into_iter().map(|(k, v)| (k, (None, v))).collect(),
        });
        Ok(KValue::Null)
    });
    prelude.insert("blocks", blocks);

    prelude.insert("input", devices(world));
    prelude.insert("machine", machine(world));
    prelude.insert("screen", screen(world));
    prelude.insert("sound", sound(world));
    prelude.insert("space", space(world, physics));
    prelude.insert("path", path(world));

    let files = KMap::with_type("files");
    let (package, shared) = (package.clone(), world.clone());
    files.add_fn("read", move |ctx| {
        let path = text(ctx.args(), 0, "a path")?;
        if shared.borrow().doing.is_some() {
            return runtime_error!("files are read only while the app is loaded, above `export`");
        }
        let found = path.starts_with("data/").then(|| package.files.get(path));
        let Some(Some((_, text))) = found else {
            return runtime_error!("there is no file `{path}`. Those in data/ can be read.");
        };
        // Both were checked when the app was read.
        let read = if path.ends_with(".json") {
            serde_json::from_str(text).map_err(|e| e.to_string())?
        } else {
            toml::from_str(text).map_err(|e| e.to_string())?
        };
        Ok(table(&read))
    });
    prelude.insert("files", files);
}

/// Keeps the order of the file, which `Value` doesn't.
fn table(value: &serde_json::Value) -> KValue {
    use serde_json::Value::*;
    match value {
        Null => KValue::Null,
        Bool(flag) => (*flag).into(),
        Number(n) => match n.as_i64() {
            Some(n) => n.into(),
            None => n.as_f64().unwrap_or_default().into(),
        },
        String(text) => text.as_str().into(),
        Array(list) => {
            let all: Vec<KValue> = list.iter().map(table).collect();
            KList::from_slice(&all).into()
        }
        Object(map) => {
            let all = KMap::with_capacity(map.len());
            for (key, value) in map {
                all.insert(key.as_str(), table(value));
            }
            all.into()
        }
    }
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
