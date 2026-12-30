//! The tree of all that is in an app. Every change is written down, so that it can be taken back
//! and others can follow.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    sync::OnceLock,
};

use serde::{Deserialize, Serialize};

use crate::{place::Frame, value::Value};

/// A node. No number is used twice in a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Id(pub(crate) u32);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Node {
    kind: String,
    up: Option<Id>,
    down: Vec<Id>,
    properties: BTreeMap<String, Value>,
    /// First child with each name, in sibling order. Built only where scripts search.
    #[serde(skip)]
    names: OnceLock<HashMap<String, Id>>,
    /// The node in its parent, before any animation.
    #[serde(skip)]
    frame: OnceLock<Frame>,
}

impl Node {
    fn forget_frame(&mut self, name: &str) {
        if matches!(name, "node.place" | "node.turn" | "node.scale") {
            self.frame.take();
        }
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.up == other.up
            && self.down == other.down
            && self.properties == other.properties
    }
}

/// Where a node hangs: its parent, and how many are before it there.
pub type Spot = (Id, usize);

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Made {
        id: Id,
        kind: String,
        up: Option<Id>,
    },
    /// After its properties and all below it are gone.
    Gone {
        id: Id,
        kind: String,
        from: Spot,
    },
    Moved {
        id: Id,
        from: Spot,
        to: Spot,
    },
    Set {
        id: Id,
        name: String,
        old: Option<Value>,
        new: Option<Value>,
    },
    /// Blocks of a node, from the first corner up to but not including the second, in voxels.
    Blocks {
        id: Id,
        low: [i32; 3],
        high: [i32; 3],
    },
}

/// Properties (or the whole camera component) that few nodes have, and that are looked for in each step.
const LISTED: [&str; 16] = [
    "body.kind",
    "camera",
    "node.for",
    "node.near",
    "input.mouse",
    "input.person",
    "input.split",
    "input.waits",
    "list.of",
    "node.bind",
    "node.links",
    "outline.size",
    "panel.title",
    "particles.kind",
    "sound.contacts",
    "area.liquid",
];

/// Which nodes have those.
#[derive(Clone, Debug, Default)]
struct Listed([BTreeSet<Id>; LISTED.len()]);

impl Listed {
    fn note(&mut self, id: Id, name: &str, there: bool, node: &Node) {
        // Any camera property makes a camera. On removal the others still count.
        let camera = |n: &str| n == "camera" || n.starts_with("camera.");
        let name = if camera(name) {
            if !there && node.properties.keys().any(|n| n != name && camera(n)) {
                return;
            }
            "camera"
        } else {
            name
        };
        if let Some(i) = LISTED.iter().position(|n| *n == name) {
            if there {
                self.0[i].insert(id);
            } else {
                self.0[i].remove(&id);
            }
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tree {
    nodes: BTreeMap<Id, Node>,
    next: u32,
    #[serde(skip)]
    changes: Vec<Change>,
    /// How much all properties hold.
    #[serde(skip)]
    size: usize,
    #[serde(skip)]
    listed: Listed,
    /// Names that the screen lists read. None until a pass leaves them unchanged.
    #[serde(skip)]
    pub(crate) list_inputs: Option<HashSet<String>>,
    /// Names anywhere in the tree. A unique name needs only a walk up to its ancestors.
    #[serde(skip)]
    named: OnceLock<HashMap<String, BTreeSet<Id>>>,
}

/// Most nodes below each other.
pub(crate) const DEEPEST: usize = 64;

/// Two trees are equal if the same is in them, whatever happened before.
impl PartialEq for Tree {
    fn eq(&self, other: &Self) -> bool {
        self.next == other.next && self.nodes == other.nodes
    }
}

impl Tree {
    /// A new node, the last below `up`. The first has nothing above it, and is the root.
    ///
    /// # Panics
    /// If `up` is not there, or there is a second root.
    pub fn make(&mut self, up: Option<Id>, kind: &str) -> Id {
        let id = Id(self.next);
        match up {
            Some(up) => self.nodes.get_mut(&up).expect("a parent").down.push(id),
            None => assert!(self.nodes.is_empty(), "a second root"),
        }
        self.next += 1;
        self.nodes.insert(
            id,
            Node {
                kind: kind.to_owned(),
                up,
                down: Vec::new(),
                properties: BTreeMap::new(),
                names: OnceLock::new(),
                frame: OnceLock::new(),
            },
        );
        self.changes.push(Change::Made {
            id,
            kind: kind.to_owned(),
            up,
        });
        id
    }

    /// Takes a node away with all below it. The root stays.
    pub fn remove(&mut self, id: Id) {
        if self.up(id).is_none() {
            return;
        }
        // The deepest first, without one call for each level.
        let mut order = vec![id];
        let mut seen = 0;
        while seen < order.len() {
            order.extend(self.down(order[seen]));
            seen += 1;
        }
        for id in order.into_iter().rev() {
            let Some(from) = self.spot(id) else { return };
            let names: Vec<String> = self.nodes[&id].properties.keys().cloned().collect();
            for name in names {
                self.set(id, &name, None);
            }
            let node = self.nodes.remove(&id).expect("it has a spot");
            self.unhang(from);
            self.changes.push(Change::Gone {
                id,
                kind: node.kind,
                from,
            });
        }
    }

    /// Hangs a node last below another. False if that is not there, or is below the node.
    pub fn move_to(&mut self, id: Id, up: Id) -> bool {
        let Some(from) = self.spot(id) else {
            return false;
        };
        if !self.has(up) || self.below(up, id) {
            return false;
        }
        self.unhang(from);
        let to = (up, self.nodes[&up].down.len());
        self.hang(id, to);
        self.changes.push(Change::Moved { id, from, to });
        true
    }

    fn spot(&self, id: Id) -> Option<Spot> {
        let up = self.nodes.get(&id)?.up?;
        let at = self.nodes[&up].down.iter().position(|d| *d == id)?;
        Some((up, at))
    }

    fn unhang(&mut self, (up, at): Spot) {
        self.list_inputs = None;
        if let Some(up) = self.nodes.get_mut(&up) {
            up.names.take();
            up.down.remove(at);
        }
    }

    fn hang(&mut self, id: Id, (up, at): Spot) {
        self.list_inputs = None;
        if let Some(node) = self.nodes.get_mut(&up) {
            node.names.take();
            node.down.insert(at, id);
        }
        if let Some(node) = self.nodes.get_mut(&id) {
            node.up = Some(up);
        }
    }

    pub fn has(&self, id: Id) -> bool {
        self.nodes.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn root(&self) -> Option<Id> {
        self.nodes.keys().next().copied()
    }

    /// All nodes, in the order they were made.
    pub fn ids(&self) -> impl Iterator<Item = Id> {
        self.nodes.keys().copied()
    }

    pub fn kind(&self, id: Id) -> &str {
        self.nodes.get(&id).map_or("", |n| &n.kind)
    }

    pub fn up(&self, id: Id) -> Option<Id> {
        self.nodes.get(&id)?.up
    }

    pub fn down(&self, id: Id) -> &[Id] {
        self.nodes.get(&id).map_or(&[], |n| &n.down)
    }

    /// Is a node the other one, or somewhere below it?
    pub fn below(&self, id: Id, above: Id) -> bool {
        let mut at = Some(id);
        while let Some(id) = at {
            if id == above {
                return self.has(id);
            }
            at = self.up(id);
        }
        false
    }

    /// The nearest below a node with a name. Of those equally near, the first.
    pub fn find(&self, id: Id, name: &str) -> Option<Id> {
        let mut next = VecDeque::new();
        let mut at = id;
        loop {
            let node = self.nodes.get(&at)?;
            if !node.down.is_empty() {
                let names = node.names.get_or_init(|| {
                    let mut names = HashMap::new();
                    for &child in &node.down {
                        if let Some(name) = self.get(child, "node.name").and_then(Value::text) {
                            names.entry(name.to_owned()).or_insert(child);
                        }
                    }
                    names
                });
                if let Some(found) = names.get(name) {
                    return Some(*found);
                }
                if at == id {
                    // A missing name would otherwise visit every descendant.
                    let all = self.named.get_or_init(|| {
                        let mut all = HashMap::<String, BTreeSet<Id>>::new();
                        for (&id, node) in &self.nodes {
                            if let Some(name) =
                                node.properties.get("node.name").and_then(Value::text)
                            {
                                all.entry(name.to_owned()).or_default().insert(id);
                            }
                        }
                        all
                    });
                    let matching = all.get(name)?;
                    if matching.len() == 1 {
                        let only = *matching.first()?;
                        return (only != id && self.below(only, id)).then_some(only);
                    }
                }
                next.extend(node.down.iter().copied());
            }
            at = next.pop_front()?;
        }
    }

    fn renamed(&mut self, id: Id, old: Option<&Value>, new: Option<&Value>) {
        if let Some(all) = self.named.get_mut() {
            if let Some(name) = old.and_then(Value::text)
                && let Some(ids) = all.get_mut(name)
            {
                ids.remove(&id);
                if ids.is_empty() {
                    all.remove(name);
                }
            }
            if let Some(name) = new.and_then(Value::text) {
                all.entry(name.to_owned()).or_default().insert(id);
            }
        }
        if let Some(up) = self.up(id).and_then(|up| self.nodes.get_mut(&up)) {
            up.names.take();
        }
    }

    pub fn get(&self, id: Id, name: &str) -> Option<&Value> {
        self.values(id)?.get(name)
    }

    pub(crate) fn local_frame(&self, id: Id) -> Frame {
        let Some(node) = self.nodes.get(&id) else {
            return Frame::with(|_| None);
        };
        *node
            .frame
            .get_or_init(|| Frame::with(|name| node.properties.get(name)))
    }

    /// Keep a single lookup when reading several properties from one node.
    pub(crate) fn values(&self, id: Id) -> Option<&BTreeMap<String, Value>> {
        self.nodes.get(&id).map(|node| &node.properties)
    }

    /// All nodes that have one of the properties in `LISTED`, in the order they were made.
    ///
    /// # Panics
    /// If it is another one.
    pub(crate) fn with(&self, name: &str) -> &BTreeSet<Id> {
        let at = LISTED.iter().position(|n| *n == name);
        &self.listed.0[at.expect("it is in the list")]
    }

    pub fn properties(&self, id: Id) -> impl Iterator<Item = (&str, &Value)> {
        let properties = self.values(id);
        properties
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.as_str(), v))
    }

    /// None takes the property away. Nothing happens if the node is gone.
    pub fn set(&mut self, id: Id, name: &str, new: Option<Value>) {
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
        let old = node.properties.get(name);
        if old == new.as_ref() {
            return;
        }
        if self
            .list_inputs
            .as_ref()
            .is_some_and(|names| names.contains(name))
        {
            self.list_inputs = None;
        }
        if old.is_some() != new.is_some() {
            self.listed.note(id, name, new.is_some(), node);
        }
        node.forget_frame(name);
        self.size += new.as_ref().map_or(0, Value::size);
        let old = match new.clone() {
            Some(value) => node.properties.insert(name.to_owned(), value),
            None => node.properties.remove(name),
        };
        self.size -= old.as_ref().map_or(0, Value::size);
        if name == "node.name" {
            self.renamed(id, old.as_ref(), new.as_ref());
        }
        self.changes.push(Change::Set {
            id,
            name: name.to_owned(),
            old,
            new,
        });
    }

    /// Writes down that blocks of a node have changed.
    pub(crate) fn blocks(&mut self, id: Id, [low, high]: [[i32; 3]; 2]) {
        self.changes.push(Change::Blocks { id, low, high });
    }

    /// A node that was there before, with the number it had. False if that can't be.
    pub(crate) fn again(&mut self, id: Id, kind: &str, up: Id) -> bool {
        if self.has(id) || !self.has(up) || id.0 >= self.next {
            return false;
        }
        self.put(id, kind);
        let last = self.nodes[&up].down.len();
        self.hang(id, (up, last));
        self.changes.push(Change::Made {
            id,
            kind: kind.to_owned(),
            up: Some(up),
        });
        true
    }

    pub(crate) fn next(&self) -> u32 {
        self.next
    }

    // For one who follows a tree somewhere else, and gives the numbers that nodes have there.

    pub(crate) fn set_next(&mut self, next: u32) {
        self.next = next;
    }

    /// A node that hangs nowhere yet.
    pub(crate) fn put(&mut self, id: Id, kind: &str) {
        self.nodes.entry(id).or_insert_with(|| Node {
            kind: kind.to_owned(),
            up: None,
            down: Vec::new(),
            properties: BTreeMap::new(),
            names: OnceLock::new(),
            frame: OnceLock::new(),
        });
    }

    /// Takes one node away. Those below it hang nowhere.
    pub(crate) fn cut(&mut self, id: Id) {
        if let Some(spot) = self.spot(id) {
            self.unhang(spot);
        }
        self.listed.0.iter_mut().for_each(|l| _ = l.remove(&id));
        if self.get(id, "node.name").is_some() {
            self.named.take();
        }
        for down in self.nodes.remove(&id).map_or(Vec::new(), |n| n.down) {
            if let Some(node) = self.nodes.get_mut(&down) {
                node.up = None;
            }
        }
    }

    /// Takes a node off the one above it, until it is hung again.
    pub(crate) fn unhook(&mut self, id: Id) {
        if let Some(spot) = self.spot(id) {
            self.unhang(spot);
            if let Some(node) = self.nodes.get_mut(&id) {
                node.up = None;
            }
        }
    }

    /// False if that can't be.
    pub(crate) fn hang_last(&mut self, id: Id, up: Option<Id>) -> bool {
        let Some(up) = up else {
            return self.root() == Some(id);
        };
        let deep = self.depth(up) + self.height(id) > DEEPEST;
        if !self.has(id) || !self.has(up) || self.below(up, id) || deep {
            return false;
        }
        if let Some(spot) = self.spot(id) {
            self.unhang(spot);
        }
        let last = self.nodes[&up].down.len();
        self.hang(id, (up, last));
        true
    }

    /// A moment to go back to with `undo`, until the changes are taken.
    pub fn mark(&self) -> usize {
        self.changes.len()
    }

    pub fn since(&self, mark: usize) -> &[Change] {
        &self.changes[mark..]
    }

    /// Takes back all that was changed since a mark.
    pub fn undo(&mut self, mark: usize) {
        self.list_inputs = None;
        for change in self.changes.split_off(mark).into_iter().rev() {
            match change {
                Change::Made { id, up, .. } => {
                    self.nodes.remove(&id);
                    if let Some(up) = up.and_then(|up| self.nodes.get_mut(&up)) {
                        up.down.pop();
                    }
                    self.next = id.0;
                }
                Change::Gone { id, kind, from } => {
                    let node = Node {
                        kind,
                        up: None,
                        down: Vec::new(),
                        properties: BTreeMap::new(),
                        names: OnceLock::new(),
                        frame: OnceLock::new(),
                    };
                    self.nodes.insert(id, node);
                    self.hang(id, from);
                }
                // They are kept elsewhere, and taken back there.
                Change::Blocks { .. } => {}
                Change::Moved { id, from, to } => {
                    self.unhang(to);
                    self.hang(id, from);
                }
                Change::Set { id, name, old, new } => {
                    if name == "node.name" {
                        self.renamed(id, new.as_ref(), old.as_ref());
                    }
                    if let Some(node) = self.nodes.get_mut(&id) {
                        if old.is_some() != new.is_some() {
                            self.listed.note(id, &name, old.is_some(), node);
                        }
                        node.forget_frame(&name);
                        self.size += old.as_ref().map_or(0, Value::size);
                        self.size -= new.as_ref().map_or(0, Value::size);
                        match old {
                            Some(value) => _ = node.properties.insert(name, value),
                            None => _ = node.properties.remove(&name),
                        }
                    }
                }
            }
        }
    }

    /// What has changed since this was last asked. Someone must ask, or they pile up.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// How many nodes are above one.
    pub(crate) fn depth(&self, id: Id) -> usize {
        std::iter::successors(self.up(id), |id| self.up(*id)).count()
    }

    /// How many are below each other, from this one down.
    pub(crate) fn height(&self, id: Id) -> usize {
        let below = self.down(id).iter().map(|d| self.height(*d));
        1 + below.max().unwrap_or(0)
    }

    /// Does it hold together? One read from a file may not.
    pub(crate) fn sound(&mut self) -> bool {
        let values = self.nodes.values().flat_map(|n| n.properties.values());
        self.size = values.map(Value::size).sum();
        self.listed = Listed::default();
        for (id, node) in &self.nodes {
            for name in node.properties.keys() {
                self.listed.note(*id, name, true, node);
            }
        }

        let Some(root) = self.root() else {
            return false;
        };
        let mut seen = 0;
        let mut next = vec![(root, None, 0)];
        while let Some((id, up, depth)) = next.pop() {
            seen += 1;
            let Some(node) = self.nodes.get(&id) else {
                return false;
            };
            // One that is reached twice, or by a ring, is counted too often.
            let whole = node.up == up && id.0 < self.next && seen <= self.nodes.len();
            if !whole || depth > DEEPEST {
                return false;
            }
            next.extend(node.down.iter().map(|d| (*d, Some(id), depth + 1)));
        }
        seen == self.nodes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(tree: &mut Tree, up: Id, name: &str) -> Id {
        let id = tree.make(Some(up), "thing");
        tree.set(id, "node.name", Some(name.into()));
        id
    }

    #[test]
    fn visibility_lists_follow_edits_undo_and_loading() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let eye = tree.make(Some(root), "eye");
        tree.set(eye, "camera.far", Some(40.into()));
        tree.set(eye, "camera.on", Some(false.into()));
        tree.set(eye, "node.near", Some(10.into()));
        tree.set(eye, "node.for", Some(1.into()));
        let lists = ["camera", "node.near", "node.for"];
        let mark = tree.mark();
        tree.set(eye, "camera.far", None);
        assert!(tree.with("camera").contains(&eye));
        tree.remove(eye);
        assert!(lists.iter().all(|n| tree.with(n).is_empty()));
        tree.undo(mark);
        assert!(lists.iter().all(|n| tree.with(n).contains(&eye)));
        let mut loaded: Tree =
            serde_json::from_str(&serde_json::to_string(&tree).unwrap()).unwrap();
        assert!(loaded.sound());
        assert!(lists.iter().all(|n| loaded.with(n).contains(&eye)));
        loaded.cut(eye);
        assert!(lists.iter().all(|n| loaded.with(n).is_empty()));
    }

    #[test]
    fn finding_follows_names_and_sibling_order_even_after_undo() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let a = named(&mut tree, root, "lamp");
        assert_eq!(tree.find(root, "lamp"), Some(a));
        let b = named(&mut tree, root, "lamp");
        let mark = tree.mark();
        assert_eq!(tree.find(root, "lamp"), Some(a));
        tree.move_to(a, root);
        assert_eq!(tree.find(root, "lamp"), Some(b));
        tree.set(b, "node.name", Some("desk".into()));
        assert_eq!(tree.find(root, "lamp"), Some(a));
        tree.remove(a);
        assert_eq!(tree.find(root, "lamp"), None);
        tree.undo(mark);
        assert_eq!(tree.find(root, "desk"), None);
        assert_eq!(tree.find(root, "lamp"), Some(a));
        tree.cut(a);
        assert_eq!(tree.find(root, "lamp"), Some(b));
    }

    #[test]
    fn deep_names_follow_moves_renames_and_removals() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let a = named(&mut tree, root, "a");
        let b = named(&mut tree, root, "b");
        assert_eq!(tree.find(root, "lamp"), None);
        let lamp = named(&mut tree, a, "lamp");
        assert_eq!(tree.find(root, "lamp"), Some(lamp));
        assert_eq!(tree.find(a, "a"), None);
        let at = tree.mark();
        tree.move_to(lamp, b);
        tree.set(lamp, "node.name", Some("desk".into()));
        assert_eq!(tree.find(root, "lamp"), None);
        assert_eq!(tree.find(root, "desk"), Some(lamp));
        tree.remove(lamp);
        assert_eq!(tree.find(root, "desk"), None);
        tree.undo(at);
        assert_eq!(tree.find(root, "lamp"), Some(lamp));
        tree.cut(lamp);
        assert_eq!(tree.find(root, "lamp"), None);
    }

    #[test]
    fn the_nearest_is_found() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let ship = named(&mut tree, root, "ship");
        let deck = named(&mut tree, ship, "deck");
        let far = named(&mut tree, deck, "lamp");
        let near = named(&mut tree, root, "lamp");
        assert_eq!(tree.find(root, "lamp"), Some(near));
        assert_eq!(tree.find(ship, "lamp"), Some(far));
        assert_eq!(tree.find(near, "lamp"), None, "only below, not itself");
        assert!(tree.below(far, ship) && tree.below(ship, ship) && !tree.below(near, ship));
    }

    #[test]
    fn what_is_undone_leaves_nothing() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let ship = named(&mut tree, root, "ship");
        let deck = named(&mut tree, ship, "deck");
        named(&mut tree, deck, "lamp");
        let hold = named(&mut tree, ship, "hold");
        let shore = named(&mut tree, root, "shore");
        tree.set(hold, "input.person", Some(Value::Int(1)));
        let (mark, before) = (tree.mark(), tree.clone());
        tree.set(hold, "input.person", None);
        tree.set(ship, "input.person", Some(Value::Int(1)));
        assert!(tree.with("input.person").iter().eq([&ship]));
        let crate_ = named(&mut tree, hold, "crate");
        assert!(tree.move_to(deck, shore));
        assert!(tree.move_to(hold, root));
        tree.set(crate_, "count", Some(3.into()));
        tree.set(shore, "node.name", Some("beach".into()));
        tree.remove(shore);
        tree.remove(ship);
        assert_eq!(tree.len(), 3);
        assert!(tree.sound());
        tree.undo(mark);
        assert_eq!(tree, before);
        assert!(tree.sound());
    }

    #[test]
    fn a_node_is_never_below_itself() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let ship = named(&mut tree, root, "ship");
        let deck = named(&mut tree, ship, "deck");
        assert!(!tree.move_to(ship, deck) && !tree.move_to(ship, ship));
        assert!(!tree.move_to(root, deck));
        tree.remove(root);
        assert_eq!(tree.len(), 3, "the root stays");
    }

    #[test]
    fn a_saved_tree_is_the_same_and_a_broken_one_is_seen() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let ship = named(&mut tree, root, "ship");
        tree.set(ship, "at", Some([0.1, 2.0, 1e-300].into()));
        let text = serde_json::to_string(&tree).unwrap();
        let other: Tree = serde_json::from_str(&text).unwrap();
        assert_eq!(tree, other);
        for (from, to) in [("\"up\":0", "\"up\":1"), ("[1]", "[1,1]"), ("[1]", "[7]")] {
            assert!(text.contains(from));
            let mut broken: Tree = serde_json::from_str(&text.replace(from, to)).unwrap();
            assert!(!broken.sound(), "{from} as {to}");
        }
    }
}
