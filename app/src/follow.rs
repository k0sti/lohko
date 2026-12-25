//! Properties that follow others without a script: an action by `[links]`, or a sum by `[bind]`.

use std::{collections::HashMap, rc::Rc};

use crate::{
    components::{self, Owner, Who},
    host::World,
    input,
    tree::{Id, Tree},
    value::Value,
};

/// Properties can follow each other this far in a step.
const ROUNDS: usize = 8;
const DEEPEST: usize = 32;

/// As `0.5 + car.revs / 6000`.
#[derive(Debug, PartialEq)]
pub(crate) enum Sum {
    Number(f64),
    /// The property of the node, or of the nearest above it that has one.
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
            components::owner(word)?;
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

/// A property of the node, or of the nearest above it that has one.
pub(crate) fn found(tree: &Tree, id: Id, name: &str) -> Option<Value> {
    let name = if name == "name" { "node.name" } else { name };
    let mut all = std::iter::successors(Some(id), |id| tree.up(*id));
    let found = all.find_map(|id| tree.get(id, name).cloned());
    found.or_else(|| components::first(name))
}

/// Can a number or a text be put there by the engine, over and over?
pub(crate) fn can_follow(name: &str, bind: bool) -> Result<(), String> {
    match components::owner(name)? {
        Owner::App => Ok(()),
        Owner::Engine(p) if p.who != Who::Anyone => {
            Err(format!("`{name}` can't change while the app runs"))
        }
        Owner::Engine(p) if p.fit(0.0).is_none() && !(bind && components::holds_text(p.name)) => {
            Err(format!("`{name}` is not a number, and can't follow one"))
        }
        Owner::Engine(_) => Ok(()),
    }
}

#[derive(Default)]
pub(crate) struct Sums(HashMap<String, Rc<Sum>>);

pub(crate) fn follows(tree: &Tree, id: Id) -> bool {
    ["node.links", "node.bind", "list.of"]
        .iter()
        .any(|n| tree.get(id, n).is_some())
}

fn pairs(tree: &Tree, id: Id, name: &str) -> Vec<(String, String)> {
    let Some(Value::Map(map)) = tree.get(id, name) else {
        return Vec::new();
    };
    let all = map.iter();
    all.filter_map(|(k, v)| Some((k.clone(), v.text()?.to_owned())))
        .collect()
}

fn put(world: &mut World, id: Id, name: &str, number: f64) -> bool {
    let number = if number.is_finite() { number } else { 0.0 };
    let value = match components::owner(name) {
        Ok(Owner::Engine(property)) => property.fit(number),
        _ => Some(Value::Float(number)),
    };
    keep(world, id, name, value)
}

fn keep(world: &mut World, id: Id, name: &str, value: Option<Value>) -> bool {
    let changes = value.is_some() && world.tree.get(id, name) != value.as_ref();
    if changes {
        world.tree.set(id, name, value);
    }
    changes
}

/// What people press goes to properties, before scripts run.
pub(crate) fn link<'a>(world: &mut World, ids: impl Iterator<Item = &'a Id>) {
    for &id in ids {
        for (name, action) in pairs(&world.tree, id, "node.links") {
            let far =
                input::person(&world.tree, id).map_or(0.0, |p| world.input.action(p, &action));
            put(world, id, &name, far);
        }
    }
}

impl Sums {
    /// Sums are worked out when all else in a step is done.
    pub fn bind<'a>(&mut self, world: &mut World, ids: impl Iterator<Item = &'a Id> + Clone) {
        for _ in 0..ROUNDS {
            let mut changed = false;
            for &id in ids.clone() {
                for (name, text) in pairs(&world.tree, id, "node.bind") {
                    let sum = self.0.get(&text).cloned().or_else(|| {
                        let sum = Rc::new(Sum::read(&text).ok()?);
                        self.0.insert(text, sum.clone());
                        Some(sum)
                    });
                    if let Some(sum) = sum {
                        changed |= if components::holds_text(&name) {
                            let text = sum.text(&world.tree, id);
                            keep(world, id, &name, Some(Value::Text(text)))
                        } else {
                            let number = sum.of(&world.tree, id);
                            put(world, id, &name, number)
                        };
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
