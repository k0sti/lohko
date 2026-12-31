//! What people do in the 2D tree, and lists that make nodes. Where things are on a screen is not
//! known here: `screen.rs` works that out on each machine, and says only what was done.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    App, Value,
    app::from_engine,
    components::{self, Owner},
    edit, follow,
    host::World,
    tree::{Id, Tree},
};

/// What a person has done with a node of the 2D tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Act {
    /// A button.
    Chosen,
    Focused,
    /// A field has this text now.
    Wrote(String),
    /// Enter was pressed in a field.
    Confirmed,
    /// Points from the top.
    Scrolled(f64),
    /// At the world, through a camera: from where, which way, where that is in the view, as shares
    /// from its left and top, and whether it is pressed, moved or let go.
    Pointed([f64; 3], [f64; 3], [f64; 2], How),
    /// The tab of a panel was opened or closed.
    Panel(bool),
    /// A button was dragged onto this one.
    Dropped(Id),
}

impl Act {
    pub(crate) fn is_finite(&self) -> bool {
        match self {
            Self::Scrolled(at) => at.is_finite(),
            Self::Pointed(from, along, at, _) => {
                let mut all = from.iter().chain(along).chain(at);
                all.all(|v| v.is_finite())
            }
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    Down,
    Move,
    Up,
}

pub(crate) type Done = (i64, Id, Act);

const MOST_ACTS: usize = 1000;
/// Nodes for the items of one list.
const MOST_ITEMS: usize = 1000;
const FLAT: [&str; 9] = [
    "bar", "box", "button", "field", "list", "picture", "scroll", "text", "view",
];

/// Has a node any property of this component?
pub(crate) fn has(tree: &Tree, id: Id, component: &str) -> bool {
    let own = |name: &str| name.split('.').next() == Some(component);
    tree.properties(id).any(|(name, _)| own(name))
}

/// Is a node one of the 2D tree?
pub(crate) fn is_flat(tree: &Tree, id: Id) -> bool {
    // An app may have a property of its own that is called `bar`.
    let own = |name: &str| {
        name.split_once('.')
            .is_some_and(|(first, _)| FLAT.contains(&first))
    };
    tree.properties(id).any(|(name, _)| own(name))
}

pub(crate) fn value(tree: &Tree, id: Id, name: &str) -> Option<Value> {
    tree.get(id, name)
        .cloned()
        .or_else(|| components::first(name))
}

/// Can this person see it?
fn is_there(tree: &Tree, id: Id, person: i64) -> bool {
    tree.get(id, "node.shown") != Some(&Value::Flag(false)) && could_be(tree, id, person)
}

/// Could this person see it, if it were shown itself?
pub(crate) fn could_be(tree: &Tree, id: Id, person: i64) -> bool {
    let hidden = |id: Id| tree.get(id, "node.shown") == Some(&Value::Flag(false));
    let others = |id: Id| {
        let whose = tree.get(id, "node.for");
        whose.is_some_and(|p| *p != Value::Int(person))
    };
    let mut above = std::iter::successors(tree.up(id), |id| tree.up(*id));
    tree.has(id) && !others(id) && above.all(|id| !hidden(id) && !others(id))
}

impl App {
    /// A person did something in the 2D tree. It counts in the next step, if it is still possible.
    pub fn act(&mut self, person: i64, node: Id, act: Act) {
        if !act.is_finite() {
            // It may come from another machine, and a save can't hold it.
            return;
        }
        let acts = &mut self.world_mut().acts;
        let full = acts.len() >= MOST_ACTS;
        match (acts.last_mut(), &act) {
            // Only the last of many matters.
            (Some((p, n, Act::Wrote(old))), Act::Wrote(new)) if (*p, *n) == (person, node) => {
                old.clone_from(new);
            }
            (Some((p, n, Act::Scrolled(old))), Act::Scrolled(new))
                if (*p, *n) == (person, node) =>
            {
                *old = *new;
            }
            (
                Some((p, n, Act::Pointed(from, along, at, How::Move))),
                Act::Pointed(f, a, t, How::Move),
            ) if (*p, *n) == (person, node) => {
                (*from, *along, *at) = (*f, *a, *t);
            }
            _ if full => {}
            _ => acts.push((person, node, act)),
        }
    }

    pub(crate) fn acts(&mut self, world: &mut World) {
        for (person, id, act) in std::mem::take(&mut world.acts) {
            let there = match act {
                // It may be what shows it.
                Act::Panel(_) => could_be(&world.tree, id, person),
                _ => is_there(&world.tree, id, person),
            };
            if !there {
                continue;
            }
            let (needs, mut what) = match &act {
                Act::Chosen => ("button", "chosen".to_owned()),
                Act::Focused => ("", "focused".into()),
                Act::Wrote(_) => ("field", "wrote".into()),
                Act::Confirmed => ("field", "confirmed".into()),
                Act::Scrolled(_) => ("scroll", String::new()),
                Act::Pointed(..) => ("camera", "pointed".into()),
                Act::Panel(_) => ("panel", String::new()),
                Act::Dropped(_) => ("button", String::new()),
            };
            if !needs.is_empty() && !has(&world.tree, id, needs) {
                continue;
            }
            let mut with = vec![("node", Value::Node(id)), ("person", person.into())];
            let mut asked = false;
            match act {
                Act::Chosen => {
                    if world.tree.get(id, "button.ready") == Some(&Value::Flag(false)) {
                        continue;
                    }
                    if let Some(Value::Text(name)) = world.tree.get(id, "button.sends") {
                        (what, asked) = (name.clone(), true);
                    }
                }
                Act::Wrote(text) => {
                    let text: String = text.chars().take(edit::MOST).collect();
                    let text = Value::Text(text);
                    if world.tree.get(id, "field.text") == Some(&text) {
                        continue;
                    }
                    world.tree.set(id, "field.text", Some(text.clone()));
                    with.push(("text", text));
                }
                Act::Confirmed => {
                    let text = value(&world.tree, id, "field.text");
                    with.push(("text", text.unwrap_or(Value::Null)));
                }
                Act::Scrolled(at) => {
                    let at = Value::Float(at.clamp(0.0, 1e9));
                    world.tree.set(id, "scroll.at", Some(at));
                    continue;
                }
                Act::Pointed(from, along, at, how) => {
                    let all = from.iter().chain(&along).chain(&at);
                    if !all.into_iter().all(|v| v.is_finite() && v.abs() < 1e9) {
                        continue;
                    }
                    let how = match how {
                        How::Down => "down",
                        How::Move => "move",
                        How::Up => "up",
                    };
                    let at = at.map(Value::Float).to_vec();
                    with.extend([
                        ("from", Value::Null),
                        ("start", from.into()),
                        ("along", along.into()),
                        ("at", Value::List(at)),
                        ("how", how.into()),
                    ]);
                    with.retain(|(name, _)| *name != "from");
                }
                Act::Panel(open) => {
                    let Some(Value::Text(name)) = world.tree.get(id, "panel.sends") else {
                        continue;
                    };
                    (what, asked) = (name.clone(), true);
                    with.push(("open", open.into()));
                }
                Act::Dropped(onto) => {
                    let ready =
                        |id| world.tree.get(id, "button.ready") != Some(&Value::Flag(false));
                    let Some(Value::Text(name)) = world.tree.get(id, "button.drops") else {
                        continue;
                    };
                    let takes = is_there(&world.tree, onto, person)
                        && world.tree.get(onto, "button.drops").and_then(Value::text) == Some(name);
                    if !takes || !ready(id) || !ready(onto) {
                        continue;
                    }
                    (what, asked) = (name.clone(), true);
                    with.push(("onto", Value::Node(onto)));
                }
                Act::Focused => {}
            }
            // The nearest that knows what to do.
            let handler = format!("on_{what}");
            let knows = |id: &Id| {
                let file = world.tree.get(*id, "script.file").and_then(Value::text);
                let script = file.and_then(|file| self.scripts.get(file));
                script.is_some_and(|s| s.get(handler.as_str()).is_some())
            };
            let to = std::iter::successors(Some(id), |id| world.tree.up(*id)).find(knows);
            if let Some(to) = to {
                // Where someone points is told as whoever hears of it counts places.
                if let Some(ground) = world.world_of(to).map(|id| world.frame(id)) {
                    for (name, value) in &mut with {
                        let Some(old) = value.three() else { continue };
                        match *name {
                            "start" => *value = ground.seen(old).into(),
                            "along" => *value = ground.way_seen(old).into(),
                            _ => {}
                        }
                    }
                }
                let mut message = from_engine(to, &what, []);
                message.with = with.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
                world.queue.push_back(message);
            } else if asked {
                let called = world.called(id);
                world.log(format!(
                    "{called} sends {what}, and no script at it or above has {handler}"
                ));
            }
        }
    }

    /// Makes the nodes of lists fit their items. Whether any has changed.
    pub(crate) fn lists(&mut self) -> bool {
        let world = &mut *self.world.borrow_mut();
        if world.tree.list_inputs.is_some() {
            return false;
        }
        let mut inputs = HashSet::from(["list.of".to_string(), "list.kind".to_string()]);
        let ids: Vec<Id> = world.tree.with("list.of").iter().copied().collect();
        let mut changed = false;
        world.listed.retain(|id, _| world.tree.has(*id));
        for id in ids {
            let text = |name| world.tree.get(id, name).and_then(Value::text);
            let (Some(of), Some(kind)) = (text("list.of"), text("list.kind")) else {
                continue;
            };
            // A dotted name can pass through another node. Keep the usual scan
            // for long paths, as the number of possible parts grows quadratically.
            if of.len() > 128 {
                inputs.clear();
            } else if !inputs.is_empty() {
                for (part, _) in follow::parts(of) {
                    let name = if part == "name" { "node.name" } else { part };
                    inputs.insert(name.to_owned());
                }
            }
            let value = follow::read(&world.tree, id, of);
            let items = match value.as_deref() {
                Some(Value::List(items)) => items.as_slice(),
                _ => &[],
            };
            if world
                .listed
                .get(&id)
                .is_some_and(|(was, old)| was == kind && old == items)
            {
                continue;
            }
            let now = (kind.to_owned(), items.to_vec());
            changed |= fill(world, id, &now.0, &now.1);
            world.listed.insert(id, now);
        }
        // Filling a list can itself change a list seen earlier.
        if !changed && !inputs.is_empty() {
            world.tree.list_inputs = Some(inputs);
        }
        changed
    }
}

/// By list: the kind and the items that its nodes were made for.
pub(crate) type Listed = BTreeMap<Id, (String, Vec<Value>)>;

fn fill(world: &mut World, id: Id, kind: &str, items: &[Value]) -> bool {
    let mark = world.tree.mark();
    let item = |world: &World, id: Id| match world.tree.get(id, "list.item") {
        Some(Value::Int(number)) => Some(*number),
        _ => None,
    };
    let made = world.tree.down(id).iter();
    let mut made: Vec<Id> = made
        .copied()
        .filter(|d| item(world, *d).is_some())
        .collect();
    // Those of another kind, and those that are too many.
    let count = items.len().min(MOST_ITEMS);
    let kinds = world.kinds.clone();
    let from = kinds.get(kind);
    made.retain(|d| {
        let stays = from.is_some_and(|k| world.tree.kind(*d) == k.name)
            && item(world, *d).is_some_and(|n| n >= 0 && (n as usize) < count);
        if !stays {
            world.tree.remove(*d);
        }
        stays
    });
    let made: BTreeMap<i64, Id> = made
        .into_iter()
        .filter_map(|d| Some((item(world, d)?, d)))
        .collect();
    for (number, value) in items.iter().enumerate().take(count) {
        let node = match (made.get(&(number as i64)), from) {
            (Some(node), _) => *node,
            (None, Some(from)) => {
                let (mut told, before) = (Vec::new(), world.tree.mark());
                match world.make(Some(id), from, &mut told) {
                    Ok(node) => {
                        for id in told {
                            world.queue.push_back(from_engine(id, "made", []));
                        }
                        node
                    }
                    Err(why) => {
                        world.tree.undo(before);
                        let called = world.called(id);
                        world.log(format!("the list {called}: {why}"));
                        break;
                    }
                }
            }
            _ => break,
        };
        let own = |name: &str, value: Value| (name.to_owned(), value);
        let mut all = vec![own("list.item", Value::Int(number as i64))];
        match value {
            Value::Map(map) => all.extend(map.iter().map(|(k, v)| own(k, v.clone()))),
            other => all.push(own("item", other.clone())),
        }
        for (name, value) in all {
            let fits = match components::owner(&name) {
                Ok(Owner::App) => Ok(()),
                Ok(Owner::Engine(_)) if name == "list.item" => Ok(()),
                _ => Err(format!("an item of a list can't have `{name}`")),
            };
            if let Err(why) = fits {
                world.log(why);
            } else if world.tree.get(node, &name) != Some(&value) {
                world.tree.set(node, &name, Some(value));
            }
        }
    }
    !world.tree.since(mark).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_property_of_the_app_makes_nothing_flat() {
        let mut tree = Tree::default();
        let id = tree.make(None, "player");
        tree.set(id, "bar", Some(1.into()));
        assert!(!is_flat(&tree, id));
        tree.set(id, "bar.part", Some(1.into()));
        assert!(is_flat(&tree, id));
    }
}
