//! What a save holds. It is a copy, whose text can be made on another thread while the app goes on:
//! a large world takes many steps to write.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

use serde::Serialize;

use crate::{
    acts::{Done, Listed},
    app::FORMAT,
    blocks::{Names, States},
    cells::Field,
    host::{Message, World},
    input::{Input, Person},
    outside::Outside,
    package::Package,
    sounds::{Fade, Track},
    talk::Talk,
    tree::{Id, Tree},
};

/// All that the next steps depend on, as it was at one step.
pub struct Copied {
    id: String,
    version: String,
    digest: u64,
    /// Of all blocks that there can be.
    names: Arc<Names>,
    world: Kept,
}

#[derive(Serialize)]
struct Saving<'a> {
    format: u32,
    id: &'a str,
    version: &'a str,
    /// Of its models.
    digest: u64,
    /// What the numbers of blocks mean in it: size, id and states.
    blocks: BTreeMap<u16, &'a (u8, String, States)>,
    world: &'a Kept,
}

/// What stays of a [`World`], which is read again as one.
#[derive(Serialize)]
struct Kept {
    tree: Tree,
    queue: VecDeque<Message>,
    later: Vec<(u64, Message)>,
    watches: BTreeSet<(Id, String, Id)>,
    chance: u64,
    now: u64,
    /// Most of a large world. Their copies share what they hold until one changes.
    fields: BTreeMap<Id, Field>,
    masses: BTreeMap<Id, f64>,
    input: Input,
    people: BTreeMap<i64, Person>,
    tracks: BTreeMap<Id, Track>,
    levels: BTreeMap<String, Fade>,
    acts: Vec<Done>,
    listed: Listed,
    outside: Outside,
    talk: Talk,
}

impl Kept {
    fn of(world: &World) -> Self {
        // All are named, so that a new one can't be forgotten here.
        let World {
            tree,
            queue,
            later,
            watches,
            chance,
            now,
            fields,
            masses,
            input,
            people,
            tracks,
            levels,
            acts,
            listed,
            outside,
            talk,
            louder: _,
            shots: _,
            fired: _,
            sounds: _,
            package: _,
            focus: _,
            pushes: _,
            carried: _,
            log: _,
            answers: _,
            save: _,
            doing: _,
            kinds: _,
            models: _,
            blocks: _,
            sets: _,
            rows: _,
            plans: _,
            touched: _,
            stamp: _,
            lands: _,
            grids: _,
            actions: _,
        } = world;
        Self {
            tree: tree.clone(),
            queue: queue.clone(),
            later: later.clone(),
            watches: watches.clone(),
            chance: *chance,
            now: *now,
            fields: fields.clone(),
            masses: masses.clone(),
            input: input.clone(),
            people: people.clone(),
            tracks: tracks.clone(),
            levels: levels.clone(),
            acts: acts.clone(),
            listed: listed.clone(),
            outside: outside.clone(),
            talk: talk.clone(),
        }
    }
}

impl Copied {
    pub(crate) fn of(package: &Package, world: &World) -> Self {
        Self {
            id: package.manifest.id.clone(),
            version: package.manifest.version.clone(),
            digest: package.digest,
            names: world.blocks.names(),
            world: Kept::of(world),
        }
    }

    pub fn text(&self) -> String {
        let mut used = BTreeSet::new();
        let fields = self.world.fields.values();
        fields.for_each(|field| field.numbers(&mut used));
        let named = |n: u16| Some((n, self.names.get(&n)?));
        let saving = Saving {
            format: FORMAT,
            id: &self.id,
            version: &self.version,
            digest: self.digest,
            blocks: used.into_iter().filter_map(named).collect(),
            world: &self.world,
        };
        serde_json::to_string(&saving).expect("all of it can be written")
    }
}
