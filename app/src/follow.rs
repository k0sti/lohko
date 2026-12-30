//! Properties that follow others without a script: an action by `[links]`, or a sum by `[bind]`.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Bound,
    rc::Rc,
};

use crate::{
    components::{self, Holds, Owner, Who},
    host::World,
    input,
    tree::{Change, Id, Tree},
    value::Value,
};

/// Properties can follow each other this far in a step.
const ROUNDS: usize = 8;
const DEEPEST: usize = 32;

/// As `0.5 + car.revs / 6000`.
#[derive(Debug, PartialEq)]
pub(crate) enum Sum {
    Number(f64),
    /// The property of the node, or of the nearest above it that has one. With `ship.charge`, also
    /// that of the node that `ship` holds.
    Name(String),
    Two(char, Box<[Sum; 2]>),
    Call(&'static str, Vec<Sum>),
}

const CALLS: [(&str, usize); 5] = [("min", 2), ("max", 2), ("abs", 1), ("sqrt", 1), ("mix", 3)];

struct Words<'a> {
    left: &'a str,
    depth: usize,
}

impl<'a> Words<'a> {
    fn next(&mut self, wanted: &str) -> Option<char> {
        self.left = self.left.trim_start();
        let c = self.left.chars().next()?;
        wanted.contains(c).then(|| {
            self.left = &self.left[1..];
            c
        })
    }

    fn odd<T>(&self) -> Result<T, String> {
        let left = self.left.trim();
        Err(if left.is_empty() {
            "the sum ends too early".into()
        } else {
            format!("`{left}` does not fit in a sum")
        })
    }

    fn row(
        &mut self,
        signs: &str,
        inner: fn(&mut Self) -> Result<Sum, String>,
    ) -> Result<Sum, String> {
        let mut sum = inner(self)?;
        let mut count = 0;
        while let Some(sign) = self.next(signs) {
            count += 1;
            if count > DEEPEST {
                return Err("the sum is too long".into());
            }
            sum = Sum::Two(sign, Box::new([sum, inner(self)?]));
        }
        Ok(sum)
    }

    fn sum(&mut self) -> Result<Sum, String> {
        self.row("+-", |w| w.row("*/", Self::one))
    }

    fn one(&mut self) -> Result<Sum, String> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("the sum is too deep".into());
        }
        let one = self.inner();
        self.depth -= 1;
        one
    }

    fn inner(&mut self) -> Result<Sum, String> {
        if self.next("-").is_some() {
            return Ok(Sum::Two('-', Box::new([Sum::Number(0.0), self.one()?])));
        }
        if self.next("(").is_some() {
            let sum = self.sum()?;
            return if self.next(")").is_some() {
                Ok(sum)
            } else {
                self.odd()
            };
        }
        self.left = self.left.trim_start();
        let fits = |c: char| c.is_ascii_alphanumeric() || "_.".contains(c);
        let end = self.left.find(|c| !fits(c)).unwrap_or(self.left.len());
        let (word, left) = self.left.split_at(end);
        if word.is_empty() {
            return self.odd();
        }
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            let Some(number) = word.parse::<f64>().ok().filter(|n| n.is_finite()) else {
                return self.odd();
            };
            self.left = left;
            return Ok(Sum::Number(number));
        }
        self.left = left;
        if self.next("(").is_none() {
            // What comes after a node that a property holds is of another node.
            let of_node = |(at, _): (usize, &str)| holds_node(&word[..at]);
            if !word.match_indices('.').any(of_node) {
                components::owner(word)?;
            }
            return Ok(Sum::Name(word.to_owned()));
        }
        let Some((name, count)) = CALLS.iter().find(|(name, _)| *name == word) else {
            return Err(format!("a sum has no `{word}`"));
        };
        let mut all = vec![self.sum()?];
        while self.next(",").is_some() && all.len() < *count {
            all.push(self.sum()?);
        }
        if all.len() != *count || self.next(")").is_none() {
            return Err(format!("`{name}` takes {count}"));
        }
        Ok(Sum::Call(name, all))
    }
}

impl Sum {
    fn names<'a>(&'a self, all: &mut Vec<&'a str>) {
        match self {
            Self::Number(_) => {}
            Self::Name(name) => all.push(name),
            Self::Two(_, both) => both.iter().for_each(|s| s.names(all)),
            Self::Call(_, sums) => sums.iter().for_each(|s| s.names(all)),
        }
    }

    pub fn read(text: &str) -> Result<Self, String> {
        let mut words = Words {
            left: text,
            depth: 0,
        };
        let sum = words.sum()?;
        if words.left.trim().is_empty() {
            Ok(sum)
        } else {
            words.odd()
        }
    }

    /// As it is to be read.
    fn text(&self, tree: &Tree, id: Id) -> String {
        let number = |n: f64| {
            // Two digits are enough for people, and none for what is whole.
            let text = format!("{n:.2}");
            let text = text.trim_end_matches('0').trim_end_matches('.');
            if text == "-0" { "0" } else { text }.to_owned()
        };
        let Self::Name(name) = self else {
            return number(self.of(tree, id));
        };
        match found(tree, id, name) {
            Some(Value::Text(text)) => text,
            Some(Value::Flag(flag)) => flag.to_string(),
            other => other.and_then(|v| v.number()).map_or(String::new(), number),
        }
    }

    fn of(&self, tree: &Tree, id: Id) -> f64 {
        match self {
            Self::Number(n) => *n,
            Self::Name(name) => match found(tree, id, name) {
                Some(Value::Flag(flag)) => flag as u8 as f64,
                other => other.and_then(|v| v.number()).unwrap_or(0.0),
            },
            Self::Two(sign, both) => {
                let [a, b] = [&both[0], &both[1]].map(|s| s.of(tree, id));
                match sign {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    _ => a / b,
                }
            }
            Self::Call(name, all) => {
                let all: Vec<f64> = all.iter().map(|s| s.of(tree, id)).collect();
                match (*name, all.as_slice()) {
                    ("min", [a, b]) => a.min(*b),
                    ("max", [a, b]) => a.max(*b),
                    ("abs", [a]) => a.abs(),
                    ("sqrt", [a]) => a.max(0.0).sqrt(),
                    (_, [a, b, part]) => a + (b - a) * part,
                    _ => 0.0,
                }
            }
        }
    }
}

/// Can a property of the engine hold a node?
fn holds_node(name: &str) -> bool {
    matches!(components::owner(name), Ok(Owner::Engine(p)) if matches!(p.holds, Holds::Other))
}

/// A property of the node, or of the nearest above it that has one. If none has `ship.charge`, it
/// is `charge` as found from the node that `ship` holds.
pub(crate) fn found(tree: &Tree, id: Id, name: &str) -> Option<Value> {
    read(tree, id, name).map(Cow::into_owned)
}

/// Borrow what is already in the tree. Defaults have to be made here.
pub(crate) fn read<'a>(tree: &'a Tree, id: Id, name: &str) -> Option<Cow<'a, Value>> {
    let near = |name: &str| {
        let name = if name == "name" { "node.name" } else { name };
        let mut all = std::iter::successors(Some(id), |id| tree.up(*id));
        all.find_map(|id| tree.get(id, name))
    };
    if let Some(value) = near(name) {
        return Some(Cow::Borrowed(value));
    }
    name.match_indices('.')
        .find_map(|(at, _)| {
            let Some(Value::Node(other)) = near(&name[..at]) else {
                return None;
            };
            let left = &name[at + 1..];
            tree.has(*other).then(|| read(tree, *other, left))?
        })
        .or_else(|| components::first(name).map(Cow::Owned))
}

/// All properties that a name can lead to: `ship.charge`, `ship` and `charge`. Each with whether it
/// can be that of another node than those from the reader up.
pub(crate) fn parts(name: &str) -> impl Iterator<Item = (&str, bool)> {
    let starts = std::iter::once(0).chain(name.match_indices('.').map(|(at, _)| at + 1));
    starts.flat_map(move |from| {
        let left = &name[from..];
        let ends = left.match_indices('.').map(|(at, _)| at);
        ends.chain([left.len()])
            .map(move |to| (&left[..to], from > 0))
    })
}

/// Can a number or a text be put there by the engine, over and over?
pub(crate) fn can_follow(name: &str, bind: bool) -> Result<(), String> {
    match components::owner(name)? {
        Owner::App => Ok(()),
        Owner::Engine(p) if p.who != Who::Anyone => {
            Err(format!("`{name}` can't change while the app runs"))
        }
        Owner::Engine(p)
            if p.fit(0.0).is_none()
                && !(bind
                    && (components::holds_two(p.name)
                        || components::holds_text(p.name)
                        || components::words_of(p.name).is_some())) =>
        {
            Err(format!("`{name}` is not a number, and can't follow one"))
        }
        Owner::Engine(_) => Ok(()),
    }
}

type Readers = HashMap<String, BTreeSet<Id>>;

/// All that follows by `[bind]`. A sum is read once, and worked out only when a property with a name
/// that it reads has changed where it may see it, or when nodes have moved.
#[derive(Default)]
pub(crate) struct Sums {
    read: HashMap<String, Rc<Sum>>,
    /// What each node has that follows.
    nodes: BTreeMap<Id, Vec<(String, Rc<Sum>)>>,
    /// Who reads a property of a node from itself up, by its name.
    near: Readers,
    /// Who reads one of any node, as another property holds that.
    far: Readers,
    /// Those that are to be worked out.
    due: BTreeSet<Id>,
    /// How many changes of this step were looked at.
    seen: usize,
}

fn pairs(tree: &Tree, id: Id, name: &str) -> Vec<(String, String)> {
    let Some(Value::Map(map)) = tree.get(id, name) else {
        return Vec::new();
    };
    let all = map.iter();
    all.filter_map(|(k, v)| Some((k.clone(), v.text()?.to_owned())))
        .collect()
}

fn put(world: &mut World, id: Id, name: &str, number: f64) {
    let number = if number.is_finite() { number } else { 0.0 };
    let value = match components::owner(name) {
        Ok(Owner::Engine(property)) => property.fit(number),
        _ => Some(Value::Float(number)),
    };
    keep(world, id, name, value);
}

fn keep(world: &mut World, id: Id, name: &str, value: Option<Value>) {
    if value.is_some() {
        world.tree.set(id, name, value);
    }
}

/// What people press goes to properties, before scripts run.
pub(crate) fn link(world: &mut World) {
    let ids: Vec<Id> = world.tree.with("node.links").iter().copied().collect();
    for id in ids {
        for (name, action) in pairs(&world.tree, id, "node.links") {
            let far =
                input::person(&world.tree, id).map_or(0.0, |p| world.input.action(p, &action));
            put(world, id, &name, far);
        }
    }
}

impl Sums {
    /// Reads the sums of a node anew.
    fn learn(&mut self, tree: &Tree, id: Id) {
        self.forget(id);
        let mut all = Vec::new();
        for (name, text) in pairs(tree, id, "node.bind") {
            let sum = self.read.get(&text).cloned().or_else(|| {
                let sum = Rc::new(Sum::read(&text).ok()?);
                self.read.insert(text, sum.clone());
                Some(sum)
            });
            all.extend(sum.map(|sum| (name, sum)));
        }
        if all.is_empty() {
            return;
        }
        for (name, far) in names(&all) {
            let readers = if far { &mut self.far } else { &mut self.near };
            readers.entry(name).or_default().insert(id);
        }
        self.nodes.insert(id, all);
        self.due.insert(id);
    }

    fn forget(&mut self, id: Id) {
        self.due.remove(&id);
        let Some(old) = self.nodes.remove(&id) else {
            return;
        };
        for (name, far) in names(&old) {
            let all = if far { &mut self.far } else { &mut self.near };
            if let Some(readers) = all.get_mut(&name) {
                readers.remove(&id);
                if readers.is_empty() {
                    all.remove(&name);
                }
            }
        }
    }

    /// Finds out what is due after the changes that were not looked at yet.
    fn look(&mut self, tree: &Tree) {
        let new = tree.since(self.seen);
        self.seen += new.len();
        for change in new {
            match change {
                Change::Set { id, name, .. } if name == "node.bind" => self.learn(tree, *id),
                Change::Set { id, name, .. } => {
                    // What follows a sum can't be set by another for long.
                    let own = self.nodes.get(id).into_iter().flatten();
                    if own.into_iter().any(|(follows, _)| follows == name) {
                        self.due.insert(*id);
                    }
                    let near = self.near.get(name).into_iter().flatten();
                    self.due.extend(near.filter(|r| tree.below(**r, *id)));
                    self.due.extend(self.far.get(name).into_iter().flatten());
                }
                Change::Gone { id, .. } => {
                    self.forget(*id);
                    // It may have been held by a property.
                    self.due.extend(self.far.values().flatten());
                }
                Change::Moved { id, .. } => {
                    let below = self.nodes.keys().filter(|n| tree.below(**n, *id));
                    self.due.extend(below);
                    self.due.extend(self.far.values().flatten());
                }
                Change::Made { .. } | Change::Blocks { .. } => {}
            }
        }
    }

    /// The changes of the last step were taken away.
    pub fn next_step(&mut self) {
        self.seen = 0;
    }

    /// Sums are worked out when all else in a step is done.
    pub fn bind(&mut self, world: &mut World) {
        // After opening a save, no change tells of them.
        if self.nodes.is_empty() {
            for &id in world.tree.with("node.bind") {
                self.learn(&world.tree, id);
            }
        }
        self.look(&world.tree);
        for _ in 0..ROUNDS {
            // From the first to the last, so that what is below follows in the same round.
            let mut from = Bound::Unbounded;
            while let Some(&id) = self.due.range((from, Bound::Unbounded)).next() {
                from = Bound::Excluded(id);
                self.due.remove(&id);
                for (name, sum) in self.nodes.get(&id).into_iter().flatten() {
                    if components::holds_text(name) {
                        let text = sum.text(&world.tree, id);
                        keep(world, id, name, Some(Value::Text(text)));
                    } else if components::holds_two(name) {
                        // Two numbers are no sum, so they are only those of another property.
                        let other = match &**sum {
                            Sum::Name(other) => found(&world.tree, id, other),
                            _ => None,
                        };
                        let fits = |v: &Value| components::two(v).is_some();
                        world.tree.set(id, name, other.filter(fits));
                    } else if let Some(words) = components::words_of(name) {
                        // Any other word is as none.
                        let text = sum.text(&world.tree, id);
                        let known = words.contains(&text.as_str());
                        world.tree.set(id, name, known.then_some(Value::Text(text)));
                    } else {
                        let number = sum.of(&world.tree, id);
                        put(world, id, name, number);
                    }
                }
                self.look(&world.tree);
            }
            if self.due.is_empty() {
                break;
            }
        }
    }
}

/// The properties that sums read, and whether they can be those of any node.
fn names(sums: &[(String, Rc<Sum>)]) -> BTreeSet<(String, bool)> {
    let mut all = BTreeSet::new();
    for (_, sum) in sums {
        let mut read = Vec::new();
        sum.names(&mut read);
        let parts = read.into_iter().flat_map(parts);
        for (name, far) in parts {
            let name = if name == "name" { "node.name" } else { name };
            all.insert((name.to_owned(), far));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_borrowed_even_through_a_node_property() {
        let mut tree = Tree::default();
        let top = tree.make(None, "app");
        let list = tree.make(Some(top), "list");
        tree.set(top, "source", Some(Value::Node(top)));
        tree.set(top, "items", Some(Value::List(vec![1.into()])));
        assert!(matches!(
            read(&tree, list, "source.items"),
            Some(Cow::Borrowed(Value::List(_)))
        ));
        assert_eq!(found(&tree, list, "source.node.shown"), Some(true.into()));
        tree.set(list, "source.items", Some(3.into()));
        assert_eq!(found(&tree, list, "source.items"), Some(3.into()));
    }

    #[test]
    fn sums_are_worked_out() {
        let mut tree = Tree::default();
        let top = tree.make(None, "a");
        let id = tree.make(Some(top), "b");
        tree.set(top, "revs", Some(Value::Int(3000)));
        for (text, wanted) in [
            ("0.5 + revs / 6000", 1.0),
            ("2 - 3 - 4", -5.0),
            ("2 + 3 * -(1 + 1)", -4.0),
            ("min(revs, 7) * max(1, 2)", 14.0),
            ("abs(-3) + sqrt(16) + mix(1, 3, 0.5)", 9.0),
            ("missing + 1", 1.0),
        ] {
            assert_eq!(Sum::read(text).unwrap().of(&tree, id), wanted, "{text}");
        }
    }

    #[test]
    fn sums_are_written_out() {
        let mut tree = Tree::default();
        let id = tree.make(None, "a");
        tree.set(id, "note", Some("Hei".into()));
        tree.set(id, "part", Some(Value::Float(0.256)));
        let text = |sum: &str| Sum::read(sum).unwrap().text(&tree, id);
        let all = ["note", "part", "part * 100 - 5.6", "0 - 0.001", "missing"].map(text);
        assert_eq!(all, ["Hei", "0.26", "20", "0", ""]);
    }

    #[test]
    fn odd_sums_are_faults() {
        let deep = format!("{}1", "(".repeat(5000));
        let minus = "-".repeat(5000);
        for text in [
            "",
            "1 +",
            "1 2",
            "sin(1)",
            "min(1)",
            "1 $ 2",
            "(1",
            &deep,
            &minus,
            "node.nothing",
            "1é",
        ] {
            assert!(Sum::read(text).is_err(), "{text}");
        }
    }
}
