//! Admins whom the server lets edit change the world itself over their connection: they write blocks, place things, take things
//! away, and take that back. The host decides about each edit, and asks the app too.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, SeqAccess, Visitor},
};

use crate::{
    app::{App, from_engine},
    editing::{Brick, Kept, Past},
    grid,
    host::World,
    models::VOXELS,
    tree::{Id, Tree},
    value::Value,
};

/// Of one edit.
pub const MOST_EDIT_BRICKS: usize = 20_000;
pub const MOST_EDIT_THINGS: usize = 50;
/// Cubes of 4 m that the blocks of one edit touch: a house, or a hole of 24 by 24 m. What stands on the
/// ground has to be looked at anew where that changes, and a larger edit would hold up everybody.
pub const MOST_EDIT_CUBES: usize = 48;
const MOST_EDIT_BLOCKS: usize = 256;
/// Seconds between two edits of one connection, refused ones too.
pub(crate) const REST: f64 = 1.0;
/// Edits that can be taken back. They are only in memory, and no save has them.
const MOST_KEPT: usize = 100;
/// The widest cells are such a cube.
const WIDEST: u8 = 7;
const MOST_NAME: usize = 64;
const MOST_STATES: usize = 1024;
/// Metres from the middle.
const FAR: f64 = 30_000.0;
/// Letters of a reason, and of a name in the log.
const MOST_WHY: usize = 300;

/// What an admin wants to change.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Edit {
    /// Blocks in a layer. Each brick is a level, the lowest corner in voxels, and which of `blocks` it
    /// is of, from 1. 0 takes away.
    Write {
        layer: Id,
        #[serde(deserialize_with = "few::<_, _, MOST_EDIT_BLOCKS>")]
        blocks: Vec<Block>,
        #[serde(deserialize_with = "few::<_, _, MOST_EDIT_BRICKS>")]
        bricks: Vec<(u8, [i32; 3], u16)>,
    },
    /// New nodes below a layer or the root.
    Plant {
        up: Id,
        #[serde(deserialize_with = "few::<_, _, MOST_EDIT_THINGS>")]
        things: Vec<Planted>,
    },
    /// Nodes go, with all below them.
    Pull(#[serde(deserialize_with = "few::<_, _, MOST_EDIT_THINGS>")] Vec<Id>),
    /// Takes back an edit of one's own, by the number that `Done` gave. What others have changed
    /// since stays.
    Undo(u64),
}

/// By its name, as numbers mean something only in one app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    /// A map as JSON, or nothing. That can't be too deep to read.
    pub states: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Planted {
    pub kind: String,
    /// In the node above it, in metres and degrees.
    pub at: [f64; 3],
    pub turn: [f64; 3],
}

/// What came of an edit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// By which it can be taken back.
    pub number: u64,
    /// The nodes that are new.
    pub made: Vec<Id>,
    /// How many places or things were left alone by an undo, as somebody has changed them since.
    pub left: u32,
}

/// A list that is refused before there is room for it if it is too long.
fn few<'a, D, T, const MOST: usize>(from: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'a>,
    T: Deserialize<'a>,
{
    struct Few<T, const MOST: usize>(std::marker::PhantomData<T>);
    impl<'a, T: Deserialize<'a>, const MOST: usize> Visitor<'a> for Few<T, MOST> {
        type Value = Vec<T>;

        fn expecting(&self, to: &mut fmt::Formatter) -> fmt::Result {
            write!(to, "at most {MOST}")
        }

        fn visit_seq<A: SeqAccess<'a>>(self, mut from: A) -> Result<Vec<T>, A::Error> {
            let count = from.size_hint().unwrap_or(0);
            if count > MOST {
                return Err(A::Error::invalid_length(count, &self));
            }
            let mut all = Vec::new();
            while let Some(one) = from.next_element()? {
                if all.len() == MOST {
                    return Err(A::Error::invalid_length(MOST + 1, &self));
                }
                all.push(one);
            }
            Ok(all)
        }
    }
    from.deserialize_seq(Few::<T, MOST>(std::marker::PhantomData))
}

/// Who edits.
pub(crate) struct By {
    /// Their account if the server tells it, or else the key of their machine. An edit is taken back
    /// by the same one only.
    pub who: String,
    pub person: i64,
    /// Does the server let them edit? Not every admin may.
    pub may: bool,
}

/// What it takes to take an edit back.
enum Way {
    Blocks(Past),
    Planted(Vec<(Id, Id)>),
    Pulled(Vec<Kept>),
}

struct Old {
    number: u64,
    who: String,
    way: Way,
}

/// The edits of a host.
#[derive(Default)]
pub(crate) struct Edits {
    last: u64,
    old: VecDeque<Old>,
    /// A line for each, for whoever runs the host.
    pub told: Vec<String>,
}

type Box3 = [[f64; 3]; 2];

fn plain(text: &str, most: usize) -> String {
    let all = text.chars().filter(|c| !c.is_control());
    all.take(most).collect()
}

fn around(points: impl IntoIterator<Item = [f64; 3]>) -> Option<Box3> {
    points.into_iter().map(|p| [p, p]).reduce(|[a, b], [c, d]| {
        [
            std::array::from_fn(|i| a[i].min(c[i])),
            std::array::from_fn(|i| b[i].max(d[i])),
        ]
    })
}

/// Is it a person, or something that only one has?
fn is_own(tree: &Tree, id: Id) -> bool {
    ["input.person", "node.for"]
        .iter()
        .any(|name| tree.get(id, name).is_some())
}

/// Is it that, or a part of such?
fn is_in_ones(tree: &Tree, id: Id) -> bool {
    std::iter::successors(Some(id), |id| tree.up(*id)).any(|id| is_own(tree, id))
}

/// The same, or is somebody in it?
fn is_someones(tree: &Tree, id: Id) -> bool {
    is_in_ones(tree, id) || any_below(tree, id, &|id| is_own(tree, id))
}

fn any_below(tree: &Tree, id: Id, is: &dyn Fn(Id) -> bool) -> bool {
    let mut next = vec![id];
    while let Some(id) = next.pop() {
        if is(id) {
            return true;
        }
        next.extend(tree.down(id));
    }
    false
}

fn is_thing(tree: &Tree, id: Id) -> bool {
    ["model.name", "body.kind"]
        .iter()
        .any(|name| tree.get(id, name).is_some())
}

fn is_layer(tree: &Tree, id: Id) -> bool {
    tree.get(id, "cells.size").is_some()
}

/// Can an admin take this away? Only things: what a world is made of stays.
fn can_go(world: &World, id: Id) -> Result<(), String> {
    let tree = &world.tree;
    if !tree.has(id) {
        return Err("there is no such thing any more".into());
    }
    let called = || plain(&world.called(id), MOST_NAME);
    if tree.up(id).is_none() || any_below(tree, id, &|id| is_layer(tree, id)) {
        return Err(format!("{} is a part of the world itself", called()));
    }
    if is_someones(tree, id) {
        return Err(format!("{} belongs to somebody", called()));
    }
    if !is_thing(tree, id) {
        return Err(format!("{} is not a thing that one sees", called()));
    }
    // A wheel stays at its cart.
    let mut up = std::iter::successors(tree.up(id), |id| tree.up(*id));
    if let Some(whole) = up.find(|up| is_thing(tree, *up) && !is_layer(tree, *up)) {
        let whole = plain(&world.called(whole), MOST_NAME);
        return Err(format!("{} is a part of {whole}", called()));
    }
    Ok(())
}

/// The box of cells of a layer in the world, in metres.
fn box_of(app: &App, layer: Id, cells: impl Iterator<Item = (u8, [i32; 3])>) -> Option<Box3> {
    let ends = cells.flat_map(|(level, at)| {
        let low = at.map(f64::from);
        [low, low.map(|v| v + f64::from(1u32 << level))]
    });
    let [low, high] = around(ends)?;
    let frame = app.place(layer);
    around((0..8).map(|n| {
        let end = |a: usize| if n >> a & 1 == 0 { low[a] } else { high[a] };
        frame.put(std::array::from_fn(|a| end(a) / VOXELS))
    }))
}

impl Edits {
    /// Does it, or says why not. Who may is asked anew for each, also for those that take back.
    pub fn take(&mut self, app: &mut App, by: &By, edit: Edit) -> Result<Done, String> {
        let done = match by.may {
            true => self.does(app, by, edit),
            false => Err(("edit".into(), "you may not change the world itself".into())),
        };
        let who = plain(&by.who, 128);
        let name = app.world().people.get(&by.person).map(|p| p.name.clone());
        let name = plain(&name.unwrap_or_default(), MOST_NAME);
        let begins = format!("edit by {who} \"{name}\": ");
        match done {
            Ok((what, done)) => {
                self.told
                    .push(format!("{begins}{what}, number {}", done.number));
                Ok(done)
            }
            Err((what, why)) => {
                let why = plain(&why, MOST_WHY);
                self.told.push(format!("{begins}{what} refused: {why}"));
                Err(why)
            }
        }
    }

    /// What it was, in words, and what came of it.
    fn does(
        &mut self,
        app: &mut App,
        by: &By,
        edit: Edit,
    ) -> Result<(String, Done), (String, String)> {
        let called = |id: &Id| plain(&app.world().called(*id), MOST_NAME);
        let what = match &edit {
            Edit::Write { layer, bricks, .. } => {
                format!("write {} blocks in {}", bricks.len(), called(layer))
            }
            Edit::Plant { things, .. } => {
                let kinds: Vec<String> = things.iter().map(|t| plain(&t.kind, MOST_NAME)).collect();
                format!("plant {}", kinds.join(" "))
            }
            Edit::Pull(all) => {
                let all: Vec<String> = all.iter().map(called).collect();
                format!("pull {}", all.join(", "))
            }
            Edit::Undo(number) => format!("undo {number}"),
        };
        let done = match edit {
            Edit::Write {
                layer,
                blocks,
                bricks,
            } => write(app, by, layer, &blocks, &bricks).map(|way| (way, Vec::new())),
            Edit::Plant { up, things } => plant(app, by, up, &things),
            Edit::Pull(all) => pull(app, by, &all).map(|way| (way, Vec::new())),
            Edit::Undo(number) => {
                let done = self.undo(app, by, number);
                return match done {
                    Ok(left) => Ok((
                        what,
                        Done {
                            number,
                            made: Vec::new(),
                            left,
                        },
                    )),
                    Err(why) => Err((what, why)),
                };
            }
        };
        let (way, made) = match done {
            Ok(done) => done,
            Err(why) => return Err((what, why)),
        };
        self.last += 1;
        self.old.push_back(Old {
            number: self.last,
            who: by.who.clone(),
            way,
        });
        if self.old.len() > MOST_KEPT {
            self.old.pop_front();
        }
        Ok((
            what,
            Done {
                number: self.last,
                made,
                left: 0,
            },
        ))
    }

    /// How much was left alone.
    fn undo(&mut self, app: &mut App, by: &By, number: u64) -> Result<u32, String> {
        let own = |old: &Old| old.number == number && old.who == by.who;
        let at = self.old.iter().position(own);
        let at = at.ok_or("you have no such edit that can be taken back")?;
        let left = match &self.old[at].way {
            Way::Blocks(past) => {
                let (layer, cells) = past.changed();
                asks(
                    app,
                    by,
                    "undo",
                    [layer],
                    box_of(app, layer, cells.into_iter()),
                )?;
                app.take_back(past)?.left.len()
            }
            Way::Planted(all) => {
                let first = can_be_taken(app, all);
                asks(app, by, "undo", first.iter().copied(), places(app, &first))?;
                // Somebody may have got into one when the app was asked.
                let there = can_be_taken(app, all);
                let gone = {
                    let tree = app.tree();
                    all.iter().filter(|(id, _)| !tree.has(*id)).count()
                };
                let left = all.len() - there.len() - gone;
                takes(app, &there)?;
                left
            }
            Way::Pulled(all) => {
                asks(app, by, "undo", [], None)?;
                let back = |kept: &&Kept| app.plant_again(kept).is_err();
                all.iter().rev().filter(back).count()
            }
        };
        self.old.remove(at);
        Ok(left as u32)
    }
}

/// Those of the things that were placed that are where they were, and nobody is in.
fn can_be_taken(app: &App, all: &[(Id, Id)]) -> Vec<Id> {
    let tree = app.tree();
    let stays = |(id, up): &&(Id, Id)| tree.up(*id) == Some(*up) && !is_someones(&tree, *id);
    all.iter().filter(stays).map(|(id, _)| *id).collect()
}

/// Asks the app before anything changes. One that has no `on_edit` agrees. Places are in the world.
fn asks(
    app: &mut App,
    by: &By,
    how: &str,
    nodes: impl IntoIterator<Item = Id>,
    bounds: Option<Box3>,
) -> Result<(), String> {
    let root = app.tree().root().ok_or("there is no world")?;
    let nodes = nodes.into_iter().map(Value::Node).collect();
    let end = |n: usize| bounds.map_or(Value::Null, |b| b[n].into());
    let with = [
        ("person", by.person.into()),
        ("how", how.into()),
        ("nodes", Value::List(nodes)),
        ("low", end(0)),
        ("high", end(1)),
    ];
    let before = app.world_mut().answers.replace(Vec::new());
    app.handle(from_engine(root, "edit", with));
    let answers = std::mem::replace(&mut app.world_mut().answers, before);
    match answers.and_then(|all| all.into_iter().next()) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Where nodes are.
fn places(app: &App, all: &[Id]) -> Option<Box3> {
    around(all.iter().map(|id| app.place(*id).at))
}

/// How many cubes of 4 m blocks touch.
pub fn cubes(bricks: &[Brick]) -> usize {
    let all = bricks.iter().map(|b| b.at.map(|v| v >> WIDEST));
    all.collect::<BTreeSet<_>>().len()
}

fn write(
    app: &mut App,
    by: &By,
    layer: Id,
    blocks: &[Block],
    bricks: &[(u8, [i32; 3], u16)],
) -> Result<Way, String> {
    if bricks.is_empty() {
        return Err("there is nothing in it".into());
    }
    if bricks.len() > MOST_EDIT_BRICKS || blocks.len() > MOST_EDIT_BLOCKS {
        return Err(format!("an edit has at most {MOST_EDIT_BRICKS} blocks"));
    }
    let own = app.layers().into_iter().find(|l| l.id == layer);
    let own = own.ok_or("there are no blocks in that")?;
    if is_in_ones(&app.tree(), layer) {
        return Err("that belongs to somebody".into());
    }
    let mut states = Vec::new();
    for block in blocks {
        if block.id.len() > MOST_NAME || block.states.len() > MOST_STATES {
            return Err("the name of a block is too long".into());
        }
        let all: BTreeMap<String, Value> = match block.states.as_str() {
            "" => BTreeMap::new(),
            text => serde_json::from_str(text).map_err(|_| "the states of a block are a map")?,
        };
        states.push(all);
    }
    let end = grid::FAR;
    let mut numbers: BTreeMap<(u8, u16), u16> = BTreeMap::new();
    let mut all = Vec::with_capacity(bricks.len());
    for &(level, at, block) in bricks {
        if level > WIDEST || level < own.level {
            return Err("a block has no such size".into());
        }
        if at.iter().any(|v| *v < -end || *v > end - (1 << level)) {
            return Err("that is outside of the world".into());
        }
        let number = match (numbers.get(&(level, block)), usize::from(block)) {
            (_, 0) => 0,
            (Some(number), _) => *number,
            (None, nth) => {
                let of = blocks.get(nth - 1).ok_or("a brick is of no block")?;
                let number = app.number(&own, &of.id, level, &states[nth - 1]);
                let number = number.ok_or_else(|| {
                    let id = plain(&of.id, MOST_NAME);
                    format!("there is no block `{id}` of that size and with these states")
                })?;
                numbers.insert((level, block), number);
                number
            }
        };
        let at = grid::corner(at, level);
        all.push(Brick { level, at, number });
    }
    if cubes(&all) > MOST_EDIT_CUBES {
        return Err(format!(
            "it reaches into more than {MOST_EDIT_CUBES} cubes of 4 m: build it in parts"
        ));
    }
    let bounds = box_of(app, layer, all.iter().map(|b| (b.level, b.at)));
    asks(app, by, "write", [layer], bounds)?;
    app.write(layer, &all).map(Way::Blocks)
}

fn plant(app: &mut App, by: &By, up: Id, things: &[Planted]) -> Result<(Way, Vec<Id>), String> {
    if things.is_empty() {
        return Err("there is nothing in it".into());
    }
    if things.len() > MOST_EDIT_THINGS {
        return Err(format!("an edit has at most {MOST_EDIT_THINGS} things"));
    }
    {
        let tree = app.tree();
        if !tree.has(up) || !(tree.up(up).is_none() || is_layer(&tree, up)) {
            return Err("things stand in the world or in a layer of it".into());
        }
        if is_in_ones(&tree, up) {
            return Err("that belongs to somebody".into());
        }
    }
    let known = app.kinds();
    for thing in things {
        if !known.contains(&thing.kind) {
            let kind = plain(&thing.kind, MOST_NAME);
            return Err(format!("there is no kind `{kind}`"));
        }
        let all = thing.at.iter().chain(&thing.turn);
        if !all.clone().all(|v| v.is_finite() && v.abs() <= FAR) {
            return Err("that is outside of the world".into());
        }
    }
    let frame = app.place(up);
    let bounds = around(things.iter().map(|t| frame.put(t.at)));
    asks(app, by, "plant", [up], bounds)?;
    let made = app.plant_all(up, things)?;
    let all = made.iter().map(|id| (*id, up)).collect();
    Ok((Way::Planted(all), made))
}

fn pull(app: &mut App, by: &By, all: &[Id]) -> Result<Way, String> {
    if all.is_empty() {
        return Err("there is nothing in it".into());
    }
    if all.len() > MOST_EDIT_THINGS {
        return Err(format!("an edit has at most {MOST_EDIT_THINGS} things"));
    }
    check_pull(app, all)?;
    asks(app, by, "pull", all.iter().copied(), places(app, all))?;
    // The app may have changed something when it was asked.
    check_pull(app, all)?;
    takes(app, all).map(Way::Pulled)
}

fn check_pull(app: &App, all: &[Id]) -> Result<(), String> {
    let world = app.world();
    for (n, id) in all.iter().enumerate() {
        can_go(&world, *id)?;
        let mut others = all.iter().enumerate().filter(|(m, _)| *m != n);
        if others.any(|(_, other)| world.tree.below(*id, *other)) {
            return Err("one of them is a part of another".into());
        }
    }
    Ok(())
}

/// All of them, or none.
fn takes(app: &mut App, all: &[Id]) -> Result<Vec<Kept>, String> {
    let mut kept = Vec::new();
    for id in all {
        match app.pull(*id) {
            Ok(one) => kept.push(one),
            Err(why) => {
                for one in kept.iter().rev() {
                    app.plant_again(one)?;
                }
                return Err(why);
            }
        }
    }
    Ok(kept)
}
