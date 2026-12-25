//! What scripts see of an app: nodes, messages, chance and files. Koto calls this, and it changes
//! the `World`.

use std::{
    cell::RefCell,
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
    components::{self, Owner},
    package::{Kind, Package},
    place::Frame,
    tree::{self, Change, Id, Tree},
    value::Value,
};

/// So that no script fills the memory.
const MOST_NODES: usize = 100_000;
const MOST_MESSAGES: usize = 100_000;
const MOST_LINES: usize = 1000;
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
    /// How much the messages held that waited when this step began.
    #[serde(skip)]
    carried: usize,
    #[serde(skip)]
    pub log: Vec<String>,
    #[serde(skip)]
    pub save: bool,
    #[serde(skip)]
    pub doing: Option<Doing>,
    #[serde(skip)]
    kinds: Rc<BTreeMap<String, Kind>>,
}

/// What one message has done so far, besides the tree. It counts only if all goes well.
pub(crate) struct Doing {
    pub actor: Id,
    pub round: u8,
    pub out: Vec<Message>,
    pub later: Vec<(u64, Message)>,
    pub watches: Vec<(Id, String, Id)>,
    pub save: bool,
    pub refusal: Option<String>,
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
    pub fn make(&mut self, up: Option<Id>, kind: &Kind, told: &mut Vec<Id>) -> Id {
        let id = self.tree.make(up, &kind.name);
        for (name, value) in &kind.properties {
            self.tree.set(id, name, Some(value.clone()));
        }
        if kind.properties.contains_key("script.file") {
            told.push(id);
        }
        for below in &kind.below {
            self.make(Some(id), below, told);
        }
        id
    }

    /// May the actor change this node?
    fn may(&self, id: Id) -> Result<&Doing, String> {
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

    fn set(&mut self, id: Id, name: &str, value: Value) -> Result<(), String> {
        self.may(id)?;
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
                if property.fixed {
                    let name = property.name;
                    return Err(format!("`{name}` can't change while the app runs"));
                }
                if let Some(value) = &new {
                    property.check(value)?;
                }
                self.tree.set(id, property.name, new);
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

    /// From 0 up to 1. Splitmix64.
    fn roll(&mut self) -> Result<f64, String> {
        self.doing()?;
        self.chance = self.chance.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.chance;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        Ok((z >> 11) as f64 / (1u64 << 53) as f64)
    }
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
        Ok(Frame::of(&world.tree, self.id))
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
        if let Some(other) = args.get(1) {
            return Ok(other.clone());
        }
        let first = match components::owner(name) {
            Ok(Owner::Engine(property)) => property.first(),
            _ => None,
        };
        Ok(first.map_or(KValue::Null, |v| to_koto(&self.world, &v)))
    }

    #[koto_method]
    fn set(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        let Some(value) = args.get(1) else {
            return runtime_error!("a value for `{name}` was expected");
        };
        let value = from_koto(value)?;
        self.world.borrow_mut().set(self.id, name, value)?;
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
        if world.tree.len() >= MOST_NODES {
            return runtime_error!("there are {MOST_NODES} nodes, and can't be more");
        }
        if world.tree.depth(self.id) + kind.height() > tree::DEEPEST {
            let most = tree::DEEPEST;
            return runtime_error!("there can be {most} nodes below each other, not more");
        }
        let mut told = Vec::new();
        let id = world.make(Some(self.id), kind, &mut told);
        for (name, value) in values {
            if let Err(error) = world.set(id, &name, value) {
                // A script can catch this, and must not find one that is half made.
                world.tree.remove(id);
                return runtime_error!(error);
            }
        }
        for id in told {
            let mut message = world.message(id, "made", BTreeMap::new())?;
            message.from = None;
            world.doing()?.out.push(message);
        }
        drop(world);
        Ok(Self::value(&self.world, id))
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
        let tree = &mut world.tree;
        let own = Frame::of(tree, self.id).within(&Frame::of(tree, up));
        let fits = own.at.iter().chain([&own.scale]).all(|n| n.is_finite());
        if !fits || !(1e-6..=1e6).contains(&own.scale) {
            return runtime_error!("the node would be too far, too large or too small there");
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

/// All that scripts can call besides nodes. Koto's own ways to files, programs and the clock are
/// taken out.
pub(crate) fn prelude(prelude: &KMap, world: &Shared, package: &Rc<Package>) {
    for name in ["io", "os"] {
        prelude.remove(name);
    }
    if let Some(KValue::Map(koto)) = prelude.get("koto") {
        for name in ["load", "run", "script_dir", "script_path"] {
            koto.remove(name);
        }
    }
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
            let mut line = String::new();
            for value in ctx.args().to_vec() {
                if !line.is_empty() {
                    line.push(' ');
                }
                line += &ctx.vm.value_to_string(&value)?;
            }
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

    let save = KMap::with_type("save");
    let shared = world.clone();
    save.add_fn("now", move |_| {
        shared.borrow_mut().doing()?.save = true;
        Ok(KValue::Null)
    });
    prelude.insert("save", save);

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
