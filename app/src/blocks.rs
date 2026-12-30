//! Kinds of blocks, and the rules by which they change, from the files of an app. Every block has
//! a number for each of its states, and what a rule asks for is a set of numbers.

use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use lohko_catalogue::{Catalogue, FULL, Kind, Part, SHAPES};

use crate::{
    editing::Swatch,
    files::Fault,
    grid::{self, Corner, EMPTY},
    land::{self, NATURAL},
    models::{Look, Models},
    package::Package,
    palette,
    value::Value,
};

/// What a cell with several blocks counts as.
pub(crate) const MIXED: u16 = u16::MAX;
/// Of all blocks, each state counted.
const MOST_NUMBERS: usize = 60_000;
/// 256 voxels.
const LARGEST: u8 = 8;
const MOST_RULES: usize = 4096;
/// Of one kind.
const MOST_VARIANTS: i64 = 64;

/// A table of a file, or what a script gives instead.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    /// For faults.
    pub file: String,
    pub line: Option<u32>,
    pub name: String,
    pub keys: BTreeMap<String, (Option<u32>, Value)>,
}

impl Row {
    fn fault(&self, line: Option<u32>, text: impl std::fmt::Display) -> Fault {
        Fault {
            file: self.file.clone(),
            line: line.or(self.line),
            text: format!("{}: {text}", self.name),
        }
    }
}

/// Reads a row key by key, and collects what is wrong with it.
struct Keys<'a> {
    row: &'a Row,
    left: BTreeMap<&'a str, &'a (Option<u32>, Value)>,
    faults: &'a mut Vec<Fault>,
}

impl<'a> Keys<'a> {
    fn new(row: &'a Row, faults: &'a mut Vec<Fault>) -> Self {
        let left = row.keys.iter().map(|(k, v)| (k.as_str(), v)).collect();
        Self { row, left, faults }
    }

    fn odd(&mut self, line: Option<u32>, text: impl std::fmt::Display) {
        self.faults.push(self.row.fault(line, text));
    }

    /// What a key says, if `read` can make something of it.
    fn take<T>(
        &mut self,
        key: &str,
        expected: &str,
        read: impl Fn(&'a Value) -> Option<T>,
    ) -> Option<T> {
        let (line, value) = self.left.remove(key)?;
        let got = read(value);
        if got.is_none() {
            self.odd(*line, format!("`{key}` is {expected}"));
        }
        got
    }

    fn text(&mut self, key: &str) -> Option<String> {
        self.take(key, "text", |v| v.text().map(str::to_owned))
    }

    fn end(mut self) {
        for (key, (line, _)) in std::mem::take(&mut self.left) {
            self.odd(*line, format!("there is no key `{key}`"));
        }
    }
}

fn texts(value: &Value) -> Option<Vec<String>> {
    let Value::List(list) = value else {
        return None;
    };
    list.iter().map(|v| v.text().map(str::to_owned)).collect()
}

fn flag(value: &Value) -> Option<bool> {
    match value {
        Value::Flag(flag) => Some(*flag),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub id: String,
    /// The kind of the node that it has while it stands.
    pub node: Option<String>,
    tags: Vec<String>,
    /// What each state can be. The first is how it begins. If it says so in its file, its size and
    /// its shape are the first ones, and its variant the last.
    states: Vec<(String, Vec<Value>)>,
    first: u16,
    count: u16,
}

/// Slopes of this level are drawn as one. Larger ones are drawn by their parts.
const SLANTED: u8 = 5;

/// The levels of blocks whose corners can give way.
const ROUNDED: std::ops::RangeInclusive<u8> = 3..=5;

/// What a block looks like in one of its states.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shown {
    /// Its place among the blocks.
    pub block: usize,
    /// It is `2^level` voxels wide.
    pub level: u8,
    /// It is drawn and solid by itself, and not by its parts.
    pub whole: bool,
    /// It can be broken into its parts.
    pub breaks: bool,
    /// Which variant one sees follows from its place.
    by_place: bool,
    /// Nothing can be seen through it.
    pub dense: bool,
    /// The rule for its details, if it is not that of the material.
    pub detail: Option<String>,
    /// Where its slanted side looks, if it has one and is `whole`.
    pub slant: Option<[i8; 3]>,
    /// Without a model, all of the block is of its material.
    pub model: Option<Look>,
    pub material: Option<String>,
    pub power: f32,
    /// The clip that begins with the state, and its seconds.
    pub clip: Option<(String, f64)>,
    pub solid: bool,
    /// How much its corners give way where nothing is around them, 0 to 1.
    pub round: f32,
    /// It is a round pillar that stands in its cell, with a material for its ends if they have one
    /// of their own.
    pub pillar: bool,
    pub ends: Option<String>,
    /// One sees through it, and whether its surface moves as water does.
    pub clear: bool,
    pub waves: bool,
    /// It is a part of the land, of this material. The land draws it, and makes it solid.
    pub natural: Option<u16>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Blocks {
    all: Vec<Block>,
    ids: BTreeMap<String, usize>,
    /// By the numbers, which begin with 1.
    shown: Vec<Shown>,
    /// Cells of a material that are no blocks, by its name and their level. Those of land have
    /// names that begin with `land/`.
    materials: BTreeMap<(String, u8), u16>,
    /// Does any have a node?
    pub nodes: bool,
    /// What is made of what. Its kinds are in the order of `all`, and its numbers the same.
    catalogue: Catalogue,
    /// Which of `all` are the cells of the palette.
    palette: std::ops::Range<usize>,
    /// What the app calls some of those.
    called: BTreeMap<usize, String>,
    /// The parts that files name, until all kinds are known.
    named: Vec<Named>,
    /// Can any be broken?
    pub breaking: bool,
    /// Up to how many voxels those with `round` come out of their cells.
    pub bulge: i32,
    /// What saves call them. Made when one is first asked for, as all are there by then.
    names: OnceCell<Arc<Names>>,
}

/// By their numbers: size, id and states.
pub(crate) type Names = BTreeMap<u16, (u8, String, States)>;

/// The parts of a block in one of its states.
#[derive(Clone, Debug)]
struct Named {
    row: Row,
    line: Option<u32>,
    kind: usize,
    state: u16,
    parts: Vec<Value>,
}

pub(crate) type States = BTreeMap<String, Value>;

impl Blocks {
    pub fn new(package: &Package, faults: &mut Vec<Fault>) -> Self {
        let mut own = Self::default();
        for row in &package.blocks {
            let mut found = Vec::new();
            own.add(row, package, &mut found);
            faults.append(&mut found);
        }
        own.join(faults);
        if package.manifest.has("terrain") {
            for (name, material) in NATURAL.iter().filter(|(name, _)| *name != "water") {
                own.material(format!("land/{name}"), Some(*material));
            }
        }
        // Numbers of the ones before stay the same when there are too many of these.
        for (name, material) in &package.materials {
            if own.shown.len() + 1 + usize::from(LARGEST) > MOST_NUMBERS {
                faults.push(Fault::new(
                    "data/materials",
                    format!(
                        "there can be {MOST_NUMBERS} blocks and sizes of materials: {}",
                        own.largest(None)
                    ),
                ));
                break;
            }
            let first = own.shown.len();
            own.material(name.clone(), None);
            for shown in &mut own.shown[first..] {
                shown.clear = material.clear > 0.0;
                shown.waves = shown.clear && material.waves;
            }
        }
        own.palette(package, faults);
        own
    }

    /// Cells of the materials of the palette: first those that the app has names for, and the others
    /// if there is room for them all.
    fn palette(&mut self, package: &Package, faults: &mut Vec<Fault>) {
        let own = |name: &str| package.materials.contains_key(name);
        let wanted: BTreeSet<&String> = package.named.values().collect();
        let all = palette::all().iter().filter(|(name, _)| !own(name));
        let (first, others): (Vec<_>, Vec<_>) = all.partition(|(name, _)| wanted.contains(name));
        self.palette = self.all.len()..self.all.len();
        for (some, needed) in [(first, true), (others, false)] {
            if self.shown.len() + some.len() * (1 + usize::from(LARGEST)) > MOST_NUMBERS {
                if needed {
                    let text = format!(
                        "there can be {MOST_NUMBERS} blocks and sizes of materials, and the names for the palette don't fit: {}",
                        self.largest(None)
                    );
                    faults.push(Fault::new("data/materials", text));
                }
                break;
            }
            for (name, material) in some {
                let first = self.shown.len();
                self.material(name.clone(), None);
                for shown in &mut self.shown[first..] {
                    shown.clear = material.clear > 0.0;
                    shown.waves = shown.clear && material.waves;
                }
            }
        }
        self.palette.end = self.all.len();
        for (name, of) in &package.named {
            for level in 0..=LARGEST {
                if let Some(number) = self.materials.get(&(of.clone(), level)).copied() {
                    self.materials.insert((name.clone(), level), number);
                    let place = self.shown[usize::from(number) - 1].block;
                    self.called.entry(place).or_insert_with(|| name.clone());
                }
            }
        }
    }

    /// The three that take most numbers, with one that has none yet.
    fn largest(&self, more: Option<(&str, usize)>) -> String {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for shown in &self.shown {
            if let Some(block) = self.all.get(shown.block) {
                *counts.entry(&block.id).or_default() += 1;
            }
        }
        counts.extend(more);
        let mut counts: Vec<(&str, usize)> = counts.into_iter().collect();
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let say = |(id, count): &(&str, usize)| format!("`{id}` takes {count}");
        let most: Vec<String> = counts.iter().take(3).map(say).collect();
        most.join(", ")
    }

    /// Cells of a material in all sizes. Rules and tables can't name them.
    fn material(&mut self, name: String, natural: Option<u16>) {
        for level in 0..=LARGEST {
            let kind = Kind::new(&format!("#{name}"), vec![level], vec![FULL], 1, 0);
            if self.catalogue.add(kind).is_none() {
                return;
            }
            self.shown.push(Shown {
                block: self.all.len(),
                level,
                whole: true,
                material: natural.is_none().then(|| name.clone()),
                power: 1.0,
                solid: true,
                natural,
                ..Shown::default()
            });
            let first = self.shown.len() as u16;
            self.materials.insert((name.clone(), level), first);
            self.all.push(Block {
                id: format!("#{name}"),
                node: None,
                tags: Vec::new(),
                states: Vec::new(),
                first,
                count: 1,
            });
        }
    }

    /// The number of a cell of a material. On land, those of the app come before its own.
    pub fn cell(&self, name: &str, level: u8, on_land: bool) -> Option<u16> {
        let of = |name: String| self.materials.get(&(name, level)).copied();
        let own = of(name.to_owned()).filter(|_| !name.contains('/'));
        own.or_else(|| of(format!("land/{name}")).filter(|_| on_land))
    }

    /// The number of a cell of the land itself.
    pub fn of_land(&self, material: u16, level: u8) -> Option<u16> {
        let name = format!("land/{}", crate::land::name(material)?);
        self.materials.get(&(name, level)).copied()
    }

    /// Of which material of the land a cell is.
    pub fn natural(&self, number: u16) -> Option<u16> {
        self.shown(number)?.natural
    }

    /// What is written in a save for a number, so that it is found again.
    pub fn written(&self, number: u16) -> (&str, States) {
        match self.of(number) {
            Some(block) => (&block.id, block.states_of(number)),
            None => ("empty", States::new()),
        }
    }

    pub fn names(&self) -> Arc<Names> {
        let all = || {
            let all = (1..=u16::MAX).map_while(|n| Some((n, self.level(n)?)));
            let named = all.map(|(n, level)| {
                let (id, states) = self.written(n);
                (n, (level, id.to_owned(), states))
            });
            Arc::new(named.collect())
        };
        self.names.get_or_init(all).clone()
    }

    pub fn read(&self, id: &str, level: u8, states: &States) -> Option<u16> {
        if let Some(name) = id.strip_prefix('#') {
            return self.materials.get(&(name.to_owned(), level)).copied();
        }
        let block = self.known(id).ok()?;
        // The file may have got sizes since then, or lost variants.
        let mut states = states.clone();
        if block.can("size").is_some() {
            states.insert("size".into(), Value::Int(1 << level));
        }
        if let Some(variant) = states.get("variant")
            && !block
                .can("variant")
                .is_some_and(|all| all.contains(variant))
        {
            states.remove("variant");
        }
        let number = self.number(id, &states, 0).ok()?;
        (self.level(number) == Some(level)).then_some(number)
    }

    /// Finds the parts of all kinds, now that each is known.
    fn join(&mut self, faults: &mut Vec<Fault>) {
        for named in std::mem::take(&mut self.named) {
            match self.parts_of(&named) {
                Ok(parts) => self.catalogue.set_parts(named.kind, named.state, parts),
                Err(text) => faults.push(named.row.fault(named.line, format!("`parts`: {text}"))),
            }
        }
        for at in 0..self.shown.len() {
            let number = at as u16 + 1;
            let breaks = self.catalogue.parts(self.seen_as_first(number)).is_some();
            let key = self.catalogue.key(number);
            let by_place = |k: lohko_catalogue::Key| {
                k.variant == 0 && self.catalogue.kinds()[k.kind].variants > 0
            };
            self.shown[at].by_place = key.is_some_and(by_place);
            self.shown[at].breaks = breaks;
            self.breaking |= breaks;
        }
        // The small ones first, as the others are made of them. Then those that can be several.
        let mut order: Vec<usize> = (0..self.shown.len()).collect();
        order.sort_by_key(|at| (self.shown[*at].level, self.shown[*at].by_place));
        for at in order {
            let (own, number) = (&self.shown[at], at as u16 + 1);
            self.shown[at].dense = if own.whole {
                own.model.is_none() && own.slant.is_none() && !own.pillar && !own.clear
            } else if own.by_place {
                let variants = self.catalogue.kinds()[own.block].variants;
                (1..=u16::from(variants)).all(|v| self.is_dense(number + v))
            } else {
                let parts = self.catalogue.parts(number);
                parts.is_some_and(|all| all.into_iter().all(|n| self.is_dense(n)))
            };
        }
    }

    /// Is it one thing that fills its cell?
    pub fn is_full(&self, number: u16) -> bool {
        self.shown(number)
            .is_some_and(|s| s.whole && s.slant.is_none() && !s.pillar)
    }

    /// Is nothing seen through it?
    pub fn is_dense(&self, number: u16) -> bool {
        self.shown(number).is_some_and(|s| s.dense)
    }

    /// What is drawn and solid by itself in a block, down to its smallest parts, where they touch a
    /// box. Blocks by place come as the variant that one sees.
    pub fn leaves(
        &self,
        number: u16,
        (level, at): (u8, Corner),
        [low, high]: [Corner; 2],
        f: &mut dyn FnMut(u16, (u8, Corner)),
    ) {
        let size = 1 << level;
        if (0..3).any(|a| at[a] >= high[a] || at[a] + size <= low[a]) {
            return;
        }
        let number = self.seen_at(number, at);
        if self.shown(number).is_some_and(|s| s.whole) {
            return f(number, (level, at));
        }
        for (i, part) in self.parts_at(number, at).into_iter().flatten().enumerate() {
            if part != EMPTY {
                let at = grid::octant(at, level - 1, i);
                self.leaves(part, (level - 1, at), [low, high], f);
            }
        }
    }

    /// The part of a block that has a cell in it: the largest that is `whole`, or the one of that
    /// level. `EMPTY` where nothing is.
    pub fn part_with(
        &self,
        mut number: u16,
        (mut level, mut at): (u8, Corner),
        cell: (u8, Corner),
    ) -> u16 {
        let inside = |s: &Shown| !s.whole || s.slant.is_some() && s.breaks;
        while level > cell.0 && self.shown(number).is_some_and(inside) {
            level -= 1;
            let i = (0..3).fold(0, |i, a| i | ((cell.1[a] >> level & 1) as usize) << a);
            let Some(parts) = self.parts_at(number, at) else {
                return EMPTY;
            };
            (number, at) = (parts[i], grid::octant(at, level, i));
        }
        self.seen_at(number, at)
    }

    /// The first variant of a block by place.
    fn seen_as_first(&self, number: u16) -> u16 {
        match self.catalogue.key(number) {
            Some(key) if key.variant == 0 && self.catalogue.kinds()[key.kind].variants > 0 => {
                number + 1
            }
            _ => number,
        }
    }

    fn parts_of(&self, named: &Named) -> Result<lohko_catalogue::Parts, String> {
        let half = self.catalogue.kinds()[named.kind].levels[0]
            .checked_sub(1)
            .ok_or("a block of one voxel has none")?;
        let one = |value: &Value| {
            let (id, states) = match value {
                Value::Text(id) => (id.as_str(), States::new()),
                Value::Map(map) => {
                    let mut states = map.clone();
                    match states.remove("is") {
                        Some(Value::Text(id)) => return self.part(&id, &states, half),
                        _ => return Err("needs `is`, as { is = \"stone\", mossy = true }".into()),
                    }
                }
                _ => return Err("each one is an id, an id with states, or a list of them".into()),
            };
            self.part(id, &states, half)
        };
        let list = named.parts.iter().map(|value| match value {
            Value::List(list) if !list.is_empty() => list.iter().map(one).collect(),
            value => Ok(vec![one(value)?]),
        });
        let list: Vec<Vec<Part>> = list.collect::<Result<_, String>>()?;
        list.try_into()
            .map_err(|_| "there are eight of them".into())
    }

    fn part(&self, id: &str, states: &States, half: u8) -> Result<Part, String> {
        if id == "empty" {
            return Ok(Part::Empty);
        }
        let at = *self
            .ids
            .get(id)
            .ok_or(format!("there is no block `{id}`"))?;
        let own = ["size", "shape", "variant"];
        if let Some(name) = own.iter().find(|n| states.contains_key(**n)) {
            return Err(format!("`{name}` can't be chosen for a part"));
        }
        if !self.catalogue.kinds()[at].levels.contains(&half) {
            let size = 1 << half;
            return Err(format!(
                "`{id}` doesn't come in {size} voxels, half of this"
            ));
        }
        let key = self.catalogue.key(self.number(id, states, 0)?);
        Ok(Part::Of(at, key.map_or(0, |k| k.state)))
    }

    /// The block that one sees at a place, which is one of the variants if it is by place.
    pub fn seen_at(&self, number: u16, at: [i32; 3]) -> u16 {
        match self.shown(number) {
            Some(shown) if shown.by_place => self.catalogue.shown(number, at),
            _ => number,
        }
    }

    /// The variant of a block. None if its kind has none.
    pub fn variant(&self, number: u16) -> Option<u8> {
        let key = self.catalogue.key(number)?;
        (self.catalogue.kinds()[key.kind].variants > 0).then_some(key.variant)
    }

    /// What a block at a place is made of, in octant order. None if it can't be broken.
    pub fn parts_at(&self, number: u16, at: [i32; 3]) -> Option<[u16; 8]> {
        let breaks = self.shown(number)?.breaks;
        breaks.then(|| self.catalogue.parts(self.seen_at(number, at)))?
    }

    /// 16 digits: eight for the kind, then one for `n`, one for the shape, four for the state and
    /// two for the variant.
    pub fn hash(&self, number: u16) -> String {
        format!("{:016x}", self.catalogue.hash(number))
    }

    /// Is there such a block? A shape needs parts, which the smallest size may not have.
    fn is(&self, number: u16) -> bool {
        self.shown(number).is_none_or(|s| s.whole || s.breaks)
    }

    /// The number of a block that takes the place of an old one. If it is another kind, it keeps
    /// the size, the shape and the variant that the old one had.
    pub fn turned(&self, id: &str, states: &States, old: u16) -> Result<u16, String> {
        let (Some(before), Some(level)) = (self.of(old), self.level(old)) else {
            if id != "empty"
                && self.known(id)?.can("size").is_some_and(|all| all.len() > 1)
                && !states.contains_key("size")
            {
                return Err(format!("needs `size`, as `{id}` comes in several"));
            }
            return self.number(id, states, old);
        };
        if id == "empty" || before.id == id {
            return self.number(id, states, old);
        }
        let new = self.known(id)?;
        let mut all = states.clone();
        if new
            .can("size")
            .is_some_and(|all| all.contains(&Value::Int(1 << level)))
        {
            all.entry("size".into()).or_insert(Value::Int(1 << level));
        }
        let had = before.states_of(old);
        for name in ["variant", "shape"] {
            let had = had
                .get(name)
                .filter(|v| new.can(name).is_some_and(|all| all.contains(v)));
            if let (Some(had), false) = (had, all.contains_key(name)) {
                all.insert(name.into(), had.clone());
                if self.number(id, &all, 0).is_err() {
                    all.remove(name);
                }
            }
        }
        self.number(id, &all, old)
    }

    /// What a block in a painted shape becomes. None if the new kind doesn't come in its size.
    pub fn painted(&self, new: u16, states: &States, old: u16) -> Option<u16> {
        let (block, level) = (self.of(new)?, self.level(old)?);
        if block.can("size").is_none()
            && block.can("shape").is_none()
            && block.can("variant").is_none()
        {
            return (self.level(new) == Some(level)).then_some(new);
        }
        let number = self.turned(&block.id, states, old).ok()?;
        (self.level(number) == Some(level)).then_some(number)
    }

    /// The levels of all blocks of the kind of a number.
    pub fn levels(&self, number: u16) -> &[u8] {
        match self.shown(number) {
            Some(shown) => &self.catalogue.kinds()[shown.block].levels,
            None => &[],
        }
    }

    fn add(&mut self, row: &Row, package: &Package, faults: &mut Vec<Fault>) {
        let mut keys = Keys::new(row, faults);
        let taken = ["empty", "mixed"].contains(&row.name.as_str());
        if taken || row.name.is_empty() || row.name.starts_with('#') {
            keys.odd(None, "a block can't have this name");
        }
        if self.ids.contains_key(&row.name) {
            keys.odd(None, "there are two blocks with this name");
        }
        let size = "a power of two from 1 to 256, in voxels";
        let expected = format!("{size}, or a list of them");
        let level = |v: &Value| match v {
            Value::Int(n) => (0..=LARGEST).find(|l| 1i64 << l == *n),
            _ => None,
        };
        let sized = matches!(row.keys.get("size"), Some((_, Value::List(_))));
        let levels = keys.take("size", &expected, |v| match v {
            Value::List(list) => {
                let mut all = list.iter().map(level).collect::<Option<Vec<_>>>()?;
                all.sort_unstable_by(|a, b| b.cmp(a));
                all.dedup();
                (all.len() == list.len() && !all.is_empty()).then_some(all)
            }
            v => Some(vec![level(v)?]),
        });
        if !row.keys.contains_key("size") {
            keys.odd(None, format!("needs `size`, {size}"));
        }
        let levels = levels.unwrap_or_else(|| vec![0]);
        let expected =
            "a list of some of full, slab, stairs, slope and under, with full as the first";
        let shapes = keys.take("shapes", expected, |v| {
            let mut all = Vec::new();
            for name in texts(v)? {
                let found = SHAPES.iter().enumerate().filter(|(_, (shape, ..))| {
                    let group = shape.split_once('-').map(|(group, _)| group);
                    *shape == name || group == Some(name.as_str())
                });
                let before = all.len();
                all.extend(found.map(|(at, _)| at as u8));
                if all.len() == before {
                    return None;
                }
            }
            let twice = (1..all.len()).any(|i| all[..i].contains(&all[i]));
            (!twice && all.first() == Some(&FULL)).then_some(all)
        });
        let expected = format!("a whole number from 1 to {MOST_VARIANTS}");
        let variants = keys.take("variants", &expected, |v| match v {
            Value::Int(n) => (1..=MOST_VARIANTS).contains(n).then_some(*n),
            _ => None,
        });
        let node = keys.text("node");
        if let Some(name) = node.as_ref().filter(|n| !package.kinds.contains_key(*n)) {
            let line = row.keys["node"].0;
            keys.odd(line, format!("there is no nodes/{name}.toml"));
        }
        let expected = "a table of lists with all that the state can be, each one once";
        let states = keys.take("state", expected, |v| {
            let Value::Map(map) = v else { return None };
            let one = |(name, values): (&String, &Value)| {
                let Value::List(values) = values else {
                    return None;
                };
                let plain =
                    |v: &Value| matches!(v, Value::Flag(_) | Value::Int(_) | Value::Text(_));
                let fits = !values.is_empty() && values.iter().all(plain);
                let twice = (1..values.len()).any(|i| values[..i].contains(&values[i]));
                let own = ["is", "least", "most"].contains(&name.as_str());
                (fits && !twice && !own).then(|| (name.clone(), values.clone()))
            };
            map.iter().map(one).collect::<Option<Vec<_>>>()
        });
        let mut states = states.unwrap_or_default();
        let own: usize = states
            .iter()
            .fold(1, |all, (_, values)| all.saturating_mul(values.len()));
        // What the file gives in the new way counts as states, for rules, scripts and saves.
        let mut more = Vec::new();
        if sized {
            let sizes = levels.iter().map(|l| Value::Int(1 << l)).collect();
            more.push(("size".to_owned(), sizes));
        }
        if let Some(shapes) = &shapes {
            let names = shapes.iter().map(|s| SHAPES[usize::from(*s)].0.into());
            more.push(("shape".to_owned(), names.collect()));
        }
        let last = variants.map(|n| ("variant".to_owned(), (0..=n).map(Value::Int).collect()));
        if let Some((name, _)) = states
            .iter()
            .find(|(name, _)| more.iter().chain(&last).any(|(other, _)| other == name))
        {
            keys.odd(None, format!("`{name}` can't be a state too"));
        }
        states.splice(0..0, more);
        states.extend(last);
        let tags = keys
            .take("tags", "a list of texts", texts)
            .unwrap_or_default();
        let first = self.shown.len() + 1;
        let sizes = states.iter().map(|(_, values)| values.len());
        let count = sizes.fold(1usize, |all, n| all.saturating_mul(n));
        let shapes = shapes.unwrap_or_else(|| vec![FULL]);
        let kind = Kind::new(
            &row.name,
            levels,
            shapes,
            own.try_into().unwrap_or(u16::MAX),
            variants.unwrap_or(0) as u8,
        );
        if self.catalogue.kinds().iter().any(|k| k.hash == kind.hash) {
            keys.odd(None, "its name has the same hash as that of another block");
        }
        if first + count > MOST_NUMBERS + 1 || self.catalogue.add(kind).is_none() {
            let text = format!(
                "there can be {MOST_NUMBERS} blocks, each size, shape, state and variant counted: {}",
                self.largest(Some((&row.name, count)))
            );
            let most = self.all.iter().max_by_key(|b| b.count);
            let most = most.filter(|b| usize::from(b.count) > count);
            let (id, count) = most.map_or((&row.name, count), |b| (&b.id, b.count.into()));
            return keys.odd(None, format!("{text}. `{id}` takes most, {count}"));
        }
        let block = Block {
            id: row.name.clone(),
            node,
            tags,
            states,
            first: first as u16,
            count: count as u16,
        };
        self.nodes |= block.node.is_some();
        self.looks(keys, &block, package);
        self.ids.insert(block.id.clone(), self.all.len());
        self.all.push(block);
    }

    /// What it looks like in each state. Of `look`, all that fit count, the last one most.
    fn looks(&mut self, mut keys: Keys, block: &Block, package: &Package) {
        let row = keys.row;
        let line = row.keys.get("look").and_then(|(line, _)| *line);
        let base = Row {
            keys: [
                "model", "material", "accent", "solid", "round", "parts", "detail", "pillar",
                "ends",
            ]
            .iter()
            .filter_map(|k| Some((k.to_string(), keys.left.remove(k)?.clone())))
            .collect(),
            ..row.clone()
        };
        let looks = keys.take("look", "a list of tables", |v| match v {
            Value::List(list) => {
                let one = |v: &Value| match v {
                    Value::Map(map) => {
                        let keys = map.iter().map(|(k, v)| (k.clone(), (line, v.clone())));
                        Some(Row {
                            keys: keys.collect(),
                            line,
                            ..row.clone()
                        })
                    }
                    _ => None,
                };
                list.iter().map(one).collect::<Option<Vec<_>>>()
            }
            _ => None,
        });
        let mut parts = vec![(BTreeMap::new(), base)];
        for mut look in looks.unwrap_or_default() {
            let when = match look.keys.remove("when") {
                Some((_, Value::Map(when))) => when,
                _ => {
                    keys.odd(line, "each `look` needs `when`, as { open = true }");
                    continue;
                }
            };
            if let Err(text) = block.check(&when) {
                keys.odd(line, text);
            }
            parts.push((when, look));
        }
        let parts_of_look = parts.clone();
        let mut read = Vec::new();
        for (when, part) in &parts {
            let mut keys = Keys::new(part, keys.faults);
            let look = (
                keys.text("model"),
                keys.text("material"),
                keys.text("accent"),
                keys.take("power", "a number from 0 to 1", |v| {
                    v.number().filter(|n| (0.0..=1.0).contains(n))
                }),
                keys.text("clip"),
                keys.take("solid", "true or false", flag),
                keys.text("detail"),
                keys.take("parts", "a list of eight", |v| match v {
                    Value::List(list) if list.len() == 8 => Some(list.clone()),
                    _ => None,
                }),
                keys.take("round", "a number from 0 to 1", |v| {
                    v.number().filter(|n| (0.0..=1.0).contains(n))
                }),
                keys.take("pillar", "true or false", flag),
                keys.text("ends"),
            );
            if let Some(name) = &look.6
                && !package.details.contains_key(name)
            {
                keys.odd(
                    part.keys["detail"].0,
                    format!("there is no detail `{name}`"),
                );
            }
            if look.7.is_some() && self.catalogue.kinds()[self.all.len()].levels.len() > 1 {
                let text = "`parts` are for a block with one size: others are made of themselves";
                keys.odd(part.keys["parts"].0, text);
            }
            for (key, name) in [("material", &look.1), ("ends", &look.10)] {
                let name = name.as_ref();
                if let Some(name) = name.filter(|m| package.material(m).is_none()) {
                    keys.odd(part.keys[key].0, format!("there is no material `{name}`"));
                }
            }
            keys.end();
            read.push((when, look));
        }
        let (mut bare, mut formless, mut both, mut stepped) = (false, false, false, false);
        let mut uneven = false;
        for at in 0..block.count {
            let states = block.states_of(block.first + at);
            let key = self.catalogue.key(block.first + at);
            let key = key.expect("it was added");
            let kind = &self.catalogue.kinds()[key.kind];
            let level = kind.levels[key.size];
            let mut parts = None;
            let mut shown = Shown {
                block: self.all.len(),
                level,
                power: 1.0,
                solid: true,
                ..Shown::default()
            };
            let (mut model, mut accent) = (None, None);
            for ((when, look), (_, row)) in read.iter().zip(&parts_of_look) {
                if when.iter().any(|(k, v)| states.get(k) != Some(v)) {
                    continue;
                }
                let (name, material, other, power, clip, solid, detail, own, round, pillar, ends) =
                    look;
                for (to, from) in [
                    (&mut model, name),
                    (&mut shown.material, material),
                    (&mut accent, other),
                ] {
                    if from.is_some() {
                        *to = from.clone();
                    }
                }
                shown.power = power.map_or(shown.power, |p| p as f32);
                shown.solid = solid.unwrap_or(shown.solid);
                shown.round = round.map_or(shown.round, |r| r as f32);
                shown.pillar = pillar.unwrap_or(shown.pillar);
                if ends.is_some() {
                    shown.ends = ends.clone();
                }
                if detail.is_some() {
                    shown.detail = detail.clone();
                }
                if let Some(own) = own {
                    parts = Some((own, row.keys["parts"].0));
                }
                if clip.is_some() {
                    shown.clip = clip.clone().map(|name| (name, 0.0));
                }
            }
            shown.model = model.map(|name| Look {
                name,
                material: shown.material.clone(),
                accent,
                finish: [None; 2],
                seed: None,
            });
            let full = self.catalogue.is_full(key);
            let made = parts.is_some() || kind.levels.contains(&level.wrapping_sub(1));
            bare |= shown.model.is_none() && shown.material.is_none() && parts.is_none();
            let slant = self.catalogue.slant(key);
            stepped |= slant.is_some() && parts.is_some();
            shown.slant = slant.filter(|_| level <= SLANTED && shown.material.is_some());
            // The smallest size of several needs no shapes, as there it can't be chosen.
            formless |= !full && !made && shown.slant.is_none() && kind.levels.len() == 1;
            both |= shown.model.is_some() && (parts.is_some() || block.count_of_forms() > 1);
            let is_cube = shown.model.is_none() && parts.is_none() && kind.shapes.len() == 1;
            // What breaks off is square, so only whole ones can be round.
            if level != kind.levels[0] {
                shown.round = 0.0;
            }
            let fits =
                ROUNDED.contains(&level) && is_cube && (kind.levels.len() == 1 || !shown.pillar);
            uneven |= (shown.round > 0.0 || shown.pillar) && !fits;
            // No corner goes farther along an axis than where one block is alone.
            let most = (shown.round * 0.45 * (1u32 << level) as f32).ceil() as i32;
            self.bulge = self.bulge.max(most);
            shown.whole = shown.model.is_some()
                || shown.material.is_some() && (full || shown.slant.is_some());
            if let (Some((parts, line)), 0, 0) = (parts, key.variant, key.shape) {
                self.named.push(Named {
                    row: Row {
                        keys: BTreeMap::new(),
                        ..keys.row.clone()
                    },
                    line,
                    kind: key.kind,
                    state: key.state,
                    parts: parts.clone(),
                });
            }
            let material = shown.material.as_ref().filter(|_| shown.model.is_none());
            let material = material.and_then(|m| package.material(m));
            shown.clear = material.is_some_and(|m| m.clear > 0.0);
            shown.waves = shown.clear && material.is_some_and(|m| m.waves);
            if shown.model.is_none() && shown.clip.is_some() {
                keys.odd(line, "a `clip` needs a `model`");
            }
            self.shown.push(shown);
        }
        if bare {
            keys.odd(None, "needs a `material` or a `model`");
        }
        if formless {
            keys.odd(None, "`shapes` need `parts`, or the next smaller size too");
        }
        if uneven {
            let text = "only blocks of 8 to 32 voxels can be `round`, or a `pillar` if they have \
                        one size, and without a `model`, `parts` or `shapes`";
            keys.odd(None, text);
        }
        if stepped {
            let text = "a block with `parts` can't have the shapes `slope` and `under`";
            keys.odd(None, text);
        }
        if both {
            let text = "a block with a `model` has one size and no `parts`, `shapes` or `variants`";
            keys.odd(None, text);
        }
        keys.end();
    }

    /// Makes the models that blocks show, so that their faults come now.
    pub fn models(&mut self, package: &Package, models: &Models, faults: &mut Vec<Fault>) {
        let mut seen = BTreeSet::new();
        for shown in &mut self.shown {
            let Some(look) = &shown.model else { continue };
            // Only how long a clip is must be known at once.
            if models.waiting && shown.clip.is_none() {
                continue;
            }
            let id = &self.all[shown.block].id;
            let row = package.blocks.iter().find(|r| r.name == *id);
            let row = row.expect("the block is from there");
            match models.get(look) {
                Ok(made) => {
                    if let Some((name, seconds)) = &mut shown.clip {
                        match made.clips.get(name) {
                            Some(clip) => *seconds = clip.seconds,
                            None if seen.insert((id.clone(), name.clone())) => {
                                let line = row.keys.get("look").and_then(|(line, _)| *line);
                                let text = format!("the model {} has no clip `{name}`", look.name);
                                faults.push(row.fault(line, text));
                            }
                            None => {}
                        }
                    }
                }
                Err(fault) if seen.insert((id.clone(), look.name.clone())) => {
                    faults.push(row.fault(None, format!("its model has a fault: {fault}")));
                }
                Err(_) => {}
            }
        }
    }

    /// None for `EMPTY` and `MIXED`.
    pub fn shown(&self, number: u16) -> Option<&Shown> {
        self.shown.get(usize::from(number).checked_sub(1)?)
    }

    pub fn of(&self, number: u16) -> Option<&Block> {
        Some(&self.all[self.shown(number)?.block])
    }

    pub fn level(&self, number: u16) -> Option<u8> {
        self.shown(number).map(|s| s.level)
    }

    /// All that a layer with cells of a level can be built of: blocks, then materials. With a name,
    /// only what has it, and that can be of the palette.
    pub fn swatches(
        &self,
        finest: u8,
        on_land: bool,
        named: Option<&str>,
        material: &dyn Fn(&str) -> lohko_models::Material,
        colour_of: &dyn Fn(&Look) -> Option<[u8; 3]>,
    ) -> Vec<Swatch> {
        let mut all = Vec::new();
        // The palette would bury what the app has.
        let wanted = |place: &usize, block: &Block| match named {
            Some(name) => block.id == name || block.name() == name,
            None => !self.palette.contains(place) || self.called.contains_key(place),
        };
        let own = self.all.iter().enumerate();
        for (place, block) in own.filter(|(place, block)| wanted(place, block)) {
            let Some(shown) = self.shown(block.first) else {
                continue;
            };
            let is_material = block.id.starts_with('#');
            let mut levels: Vec<u8> = match is_material {
                true => vec![shown.level],
                false => self.levels(block.first).to_vec(),
            };
            levels.retain(|l| *l >= finest);
            levels.sort_unstable();
            let land = block.id.starts_with("#land/");
            // Cells of materials are there in the size of the layer alone.
            let fits = !is_material || (levels == [finest] && (on_land || !land));
            if levels.is_empty() || !fits {
                continue;
            }
            let name = shown.material.clone();
            let of_model = shown.model.as_ref().and_then(|l| l.material.clone());
            let name = name.or(of_model);
            // It has the colours that its file gives it.
            let bare = name.is_none();
            let name = name.unwrap_or_else(|| block.name().to_owned());
            let colour = shown.natural.and_then(land::colour);
            let colour = colour.or_else(|| colour_of(shown.model.as_ref().filter(|_| bare)?));
            let material = material(&name);
            let states = block.states.iter().filter(|(name, _)| name != "size");
            all.push(Swatch {
                id: block.id.clone(),
                name: self
                    .called
                    .get(&place)
                    .map_or(block.name(), |n| n)
                    .to_owned(),
                material: is_material,
                levels,
                colour: colour.unwrap_or(material.colour),
                spread: material.spread,
                clear: material.clear,
                glows: material.glows,
                model: shown.model.is_some(),
                solid: shown.solid,
                tags: block.tags.clone(),
                states: states.cloned().collect(),
            });
        }
        all
    }

    pub fn tagged(&self, tag: &str) -> Vec<&str> {
        let all = self.all.iter().filter(|b| b.tags.iter().any(|t| t == tag));
        all.map(|b| b.id.as_str()).collect()
    }

    pub fn known(&self, id: &str) -> Result<&Block, String> {
        let at = self.ids.get(id);
        at.map(|at| &self.all[*at])
            .ok_or_else(|| format!("there is no block `{id}`"))
    }

    /// The number of a block. States that are not named are as in `old`, if that is the same
    /// block, or else how they begin.
    pub fn number(&self, id: &str, states: &States, old: u16) -> Result<u16, String> {
        if id == "empty" {
            return match states.keys().next() {
                Some(name) => Err(format!("`empty` has no state `{name}`")),
                None => Ok(EMPTY),
            };
        }
        let block = self.known(id)?;
        block.check(states)?;
        let mut all = match self.of(old) {
            Some(other) if other.id == id => block.states_of(old),
            _ => block.states_of(block.first),
        };
        all.extend(states.clone());
        let mut number = 0;
        for (name, values) in &block.states {
            let at = values.iter().position(|v| *v == all[name]);
            number = number * values.len() + at.expect("it was checked");
        }
        let number = block.first + number as u16;
        if !self.is(number) {
            return Err(format!("the smallest `{id}` has no shape but `full`"));
        }
        Ok(number)
    }

    /// For scripts: the id or the name of the material, and the states.
    pub fn named(&self, number: u16) -> (&str, States) {
        match self.of(number) {
            Some(block) => (block.name(), block.states_of(number)),
            None => ("empty", States::new()),
        }
    }

    /// What a rule asks for: an id, `#tag`, `empty`, `mixed`, a list of them, or an id with states.
    fn set(&self, value: &Value) -> Result<Set, String> {
        let mut all = Set::default();
        match value {
            Value::Text(text) if text == "empty" => all.0.push((EMPTY, EMPTY)),
            Value::Text(text) if text == "mixed" => all.0.push((MIXED, MIXED)),
            Value::Text(text) => {
                let blocks = match text.strip_prefix('#') {
                    Some(tag) => self.tagged(tag),
                    None => vec![text.as_str()],
                };
                if blocks.is_empty() {
                    return Err(format!("no block has the tag `{text}`"));
                }
                for id in blocks {
                    let block = self.known(id)?;
                    all.0.push((block.first, block.first + (block.count - 1)));
                }
            }
            Value::List(list) if !list.is_empty() => {
                for value in list {
                    all.0.append(&mut self.set(value)?.0);
                }
            }
            Value::Map(map) if !map.contains_key("is") && map.contains_key("hash") => {
                let text = map["hash"].text().filter(|_| map.len() == 1);
                let digit = |c: char| c == '?' || c.is_ascii_digit() || ('a'..='f').contains(&c);
                let part = text.filter(|t| (1..=16).contains(&t.len()) && t.chars().all(digit));
                let Some(part) = part else {
                    let text = "`hash` alone, as its first digits: 0 to 9, a to f, or ? for any";
                    return Err(text.into());
                };
                let fits = |n: &u16| {
                    let own = self.hash(*n);
                    self.is(*n)
                        && own
                            .chars()
                            .zip(part.chars())
                            .all(|(a, b)| b == '?' || a == b)
                };
                let found = (1..=self.shown.len() as u16).filter(fits);
                all.0.extend(found.map(|n| (n, n)));
                if all.0.is_empty() {
                    return Err(format!("no block has a hash like `{part}`"));
                }
            }
            Value::Map(map) => {
                let mut states = map.clone();
                let Some(is) = states.remove("is") else {
                    return Err("needs `is`, as { is = \"lamp\", lit = true }".into());
                };
                for (from, to) in self.set(&is)?.0 {
                    if states.is_empty() {
                        all.0.push((from, to));
                        continue;
                    }
                    let Some(block) = self.of(from) else {
                        return Err("`empty` and `mixed` have no states".into());
                    };
                    block.check(&states)?;
                    if block.can("variant").is_some()
                        && states.get("variant") == Some(&Value::Int(0))
                    {
                        return Err("has a `variant` from 1 on".into());
                    }
                    let fits = |n: &u16| {
                        let own = block.states_of(*n);
                        states.iter().all(|(k, v)| own.get(k) == Some(v))
                    };
                    all.0.extend((from..=to).filter(fits).map(|n| (n, n)));
                }
            }
            _ => return Err("is an id, a list, a tag as \"#soil\", or an id with states".into()),
        }
        all.0.sort_unstable();
        all.0.dedup();
        Ok(all)
    }
}

impl Block {
    /// The id, or the name of the material.
    pub fn name(&self) -> &str {
        let name = self.id.strip_prefix('#').unwrap_or(&self.id);
        match self.id.strip_prefix("#land/") {
            Some(name) => name,
            None => name,
        }
    }

    /// What a state can be. None if it has no such state.
    fn can(&self, name: &str) -> Option<&[Value]> {
        let found = self.states.iter().find(|(n, _)| n == name);
        found.map(|(_, values)| &values[..])
    }

    fn count_of_forms(&self) -> usize {
        let own = ["size", "shape", "variant"].iter();
        own.filter_map(|name| self.can(name))
            .map(<[_]>::len)
            .product()
    }

    fn states_of(&self, number: u16) -> States {
        let mut left = usize::from(number - self.first);
        let mut all = States::new();
        for (name, values) in self.states.iter().rev() {
            all.insert(name.clone(), values[left % values.len()].clone());
            left /= values.len();
        }
        all
    }

    fn check(&self, states: &States) -> Result<(), String> {
        for (name, value) in states {
            let known = self.states.iter().find(|(n, _)| n == name);
            let Some((_, values)) = known else {
                return Err(format!("`{}` has no state `{name}`", self.id));
            };
            if !values.contains(value) {
                return Err(format!("`{name}` of `{}` can't be that", self.id));
            }
        }
        Ok(())
    }
}

/// Numbers, as ranges with both ends in them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Set(Vec<(u16, u16)>);

impl Set {
    pub fn has(&self, number: u16) -> bool {
        self.0.iter().any(|(a, b)| (*a..=*b).contains(&number))
    }

    fn numbers(&self) -> impl Iterator<Item = u16> {
        self.0.iter().flat_map(|(a, b)| *a..=*b)
    }
}

/// How many of some places have something of a set.
#[derive(Clone, Debug)]
struct Need {
    places: Vec<[i32; 3]>,
    set: Set,
    least: usize,
    most: usize,
    not: bool,
    /// How much of a cell must be of the set, from and to, if not all of it. In 512ths.
    share: Option<[u32; 2]>,
}

/// How large a cell is, for [`Around::share`].
pub(crate) const WHOLE: u32 = 512;

/// What a rule can see from the cell that it is about.
pub(crate) trait Around {
    /// The number of a cell beside it, or of itself. Blocks by place are the variant that one sees.
    fn seen(&mut self, by: [i32; 3]) -> u16;
    /// How much of a cell is of a set, up to [`WHOLE`].
    fn share(&mut self, by: [i32; 3], set: &Set) -> u32;
}

#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub name: String,
    /// Of the cells that it looks at.
    pub level: u8,
    /// In steps of 1/60 s.
    pub every: u32,
    /// None if it always holds.
    pub chance: Option<f64>,
    pub tells: Option<String>,
    /// What each number that it is about becomes.
    to: BTreeMap<u16, u16>,
    /// Which ones it is about, if it names variants: a block by place is one of them or not.
    own: Option<Set>,
    needs: Vec<Need>,
}

/// Up is +Y, north is ahead: -Z.
const SIDES: [(&str, [i32; 3]); 6] = [
    ("above", [0, 1, 0]),
    ("below", [0, -1, 0]),
    ("north", [0, 0, -1]),
    ("south", [0, 0, 1]),
    ("east", [1, 0, 0]),
    ("west", [-1, 0, 0]),
];

fn places(side: &str) -> Option<Vec<[i32; 3]>> {
    if let Some((_, at)) = SIDES.iter().find(|(name, _)| *name == side) {
        return Some(vec![*at]);
    }
    match side {
        "beside" => Some(SIDES[2..].iter().map(|(_, at)| *at).collect()),
        "around" => {
            let all = (0..27).map(|i| [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1]);
            Some(all.filter(|at| *at != [0; 3]).collect())
        }
        _ => None,
    }
}

impl Rule {
    pub fn new(row: &Row, blocks: &Blocks, faults: &mut Vec<Fault>) -> Vec<Self> {
        let before = faults.len();
        let mut keys = Keys::new(row, faults);
        let mut needs = Vec::new();
        for (key, (line, value)) in &row.keys {
            let not = key == "not";
            let one = BTreeMap::from([(key.clone(), value.clone())]);
            let sides = match value {
                _ if !not && places(key).is_none() => continue,
                Value::Map(map) if not => map,
                _ if not => {
                    keys.odd(*line, "`not` is a table, as { above = \"stone\" }");
                    &BTreeMap::new()
                }
                _ => &one,
            };
            keys.left.remove(key.as_str());
            for (side, value) in sides {
                match need(side, value, not, blocks) {
                    Ok(need) => needs.push(need),
                    Err(text) => keys.odd(*line, format!("`{side}` {text}")),
                }
            }
        }
        let mut wanted = |key: &'static str| {
            let found = keys.left.remove(key);
            if found.is_none() {
                keys.odd(None, format!("needs `{key}`"));
            }
            found
        };
        let (block, becomes) = (wanted("block"), wanted("becomes"));
        let every = keys.take("every", "seconds, from 0 to 86400", |v| {
            v.number().filter(|n| (0.0..=86_400.0).contains(n))
        });
        let chance = keys.take("chance", "a number from 0 to 1", |v| {
            v.number().filter(|n| (0.0..=1.0).contains(n))
        });
        let tells = keys.text("tells");
        let mut all = BTreeMap::new();
        let mut own = None;
        if let (Some((line, block)), Some((other, becomes))) = (block, becomes) {
            match blocks.set(block) {
                Ok(set) => match change(&set, becomes, blocks) {
                    Ok(found) => {
                        all = found;
                        let part = |n: u16| !set.has(n);
                        own = all
                            .values()
                            .any(|to| to.keys().any(|n| part(*n)))
                            .then_some(set);
                    }
                    Err(text) => keys.odd(*other, text),
                },
                Err(text) => keys.odd(*line, format!("`block` {text}")),
            }
        }
        keys.end();
        if faults.len() > before {
            return Vec::new();
        }
        let of_level = |(level, to)| Self {
            name: row.name.clone(),
            level,
            every: ((every.unwrap_or(0.1) * 60.0).round() as u32).max(1),
            chance: chance.filter(|c| *c < 1.0),
            tells: tells.clone(),
            to,
            own: own.clone(),
            needs: needs.clone(),
        };
        all.into_iter().map(of_level).collect()
    }

    /// What a cell with this number becomes, if all is as the rule says.
    pub fn fits(&self, number: u16, around: &mut dyn Around) -> Option<u16> {
        let to = *self.to.get(&number)?;
        if let Some(own) = &self.own
            && !own.has(around.seen([0; 3]))
        {
            return None;
        }
        for need in &self.needs {
            let (mut found, mut left) = (0, need.places.len());
            for place in &need.places {
                left -= 1;
                found += usize::from(match need.share {
                    None => need.set.has(around.seen(*place)),
                    Some([from, to]) => (from..=to).contains(&around.share(*place, &need.set)),
                });
                // More can't change the answer.
                if found > need.most || found + left < need.least {
                    break;
                }
                if found >= need.least && found + left <= need.most {
                    break;
                }
            }
            if (need.least..=need.most).contains(&found) == need.not {
                return None;
            }
        }
        (to != number).then_some(to)
    }
}

fn need(side: &str, value: &Value, not: bool, blocks: &Blocks) -> Result<Need, String> {
    let places = places(side).ok_or("is no side")?;
    let (mut least, mut most) = (1, places.len());
    let mut value = value.clone();
    let mut share = None;
    if let Value::Map(map) = &mut value
        && !map.contains_key("is")
        && let Some(within) = map.remove("within")
    {
        if side == "around" {
            return Err("can't have `within`: name a side".into());
        }
        let mut limits = [1, 8];
        for (name, to) in ["least", "most"].into_iter().zip(&mut limits) {
            match map.remove(name) {
                None => {}
                Some(Value::Int(n)) if (0..=8).contains(&n) => *to = n as u32,
                Some(_) => return Err(format!("has `{name}` from 0 to 8, in eighths")),
            }
        }
        if let Some(name) = map.keys().next() {
            return Err(format!(
                "has `{name}` beside `within`, where only `least` and `most` can be"
            ));
        }
        if limits[0] > limits[1] {
            return Err("has more as `least` than as `most`".into());
        }
        share = Some(limits.map(|n| n * WHOLE / 8));
        value = within;
    } else if let ("around", Value::Map(map)) = (side, &mut value) {
        if map.contains_key("most") {
            least = 0;
        }
        for (name, to) in [("least", &mut least), ("most", &mut most)] {
            match map.remove(name) {
                None => {}
                Some(Value::Int(n)) if (0..=26).contains(&n) => *to = n as usize,
                Some(_) => return Err(format!("has `{name}` from 0 to 26")),
            }
        }
        if least > most {
            return Err("has more as `least` than as `most`".into());
        }
    }
    Ok(Need {
        places,
        set: blocks.set(&value)?,
        least,
        most,
        not,
        share,
    })
}

/// What each number of a set becomes, by the level of the cells.
type Turns = BTreeMap<u8, BTreeMap<u16, u16>>;

fn change(set: &Set, becomes: &Value, blocks: &Blocks) -> Result<Turns, String> {
    if set.has(MIXED) {
        return Err("a rule can't change what is `mixed`".into());
    }
    let (id, states) = match becomes {
        Value::Text(id) => (id.clone(), States::new()),
        Value::Map(map) => {
            let mut states = map.clone();
            match states.remove("is") {
                Some(Value::Text(id)) => (id, states),
                _ => return Err("`becomes` needs `is`, as { is = \"lamp\", lit = true }".into()),
            }
        }
        _ => return Err("`becomes` is an id, or an id with states".into()),
    };
    // Those by place may be a variant that the set has.
    let mut numbers: BTreeSet<u16> = set.numbers().collect();
    let by_place = |n: &u16| {
        let key = blocks.catalogue.key(*n)?;
        Some(n - u16::from(key.variant))
    };
    numbers.extend(set.numbers().filter_map(|n| by_place(&n)));
    let mut all = Turns::new();
    let mut several = false;
    let mut nothing = true;
    for number in numbers.into_iter().filter(|n| blocks.is(*n)) {
        let new = blocks.turned(&id, &states, number);
        let new = new.map_err(|text| format!("`becomes`: {text}"))?;
        for n in [number, new] {
            several |= blocks.of(n).is_some_and(|b| b.can("size").is_some());
        }
        let level = match (blocks.level(number), blocks.level(new)) {
            (Some(a), Some(b)) if a != b => return Err(OWN_SIZE.into()),
            (Some(level), _) | (None, Some(level)) => level,
            (None, None) => continue,
        };
        nothing = false;
        all.entry(level).or_default().insert(number, new);
    }
    if nothing {
        return Err("`empty` becomes `empty`: that changes nothing".into());
    }
    if all.len() > 1 && !several {
        return Err(OWN_SIZE.into());
    }
    Ok(all)
}

const OWN_SIZE: &str = "a block can only become one of its own size, or `empty`";

/// All rules of an app: those of each file, and those of scripts under their own names.
pub(crate) type Sets = BTreeMap<String, Vec<Rule>>;

pub(crate) fn sets(
    package: &Package,
    made: &[Row],
    blocks: &Blocks,
    faults: &mut Vec<Fault>,
) -> Sets {
    let mut all = Sets::new();
    let mut count = 0;
    let files = package.rules.iter().map(|(name, rows)| (name, &rows[..]));
    let scripts = made
        .iter()
        .map(|row| (&row.name, std::slice::from_ref(row)));
    for (name, rows) in files.chain(scripts) {
        count += rows.len();
        if let Some(row) = rows.first().filter(|_| all.contains_key(name)) {
            faults.push(row.fault(None, "there are rules of this name already"));
        }
        let rules = rows.iter().flat_map(|row| Rule::new(row, blocks, faults));
        let rules = rules.collect();
        all.insert(name.clone(), rules);
    }
    if count > MOST_RULES {
        faults.push(Fault::new(
            "rules",
            format!("there can be {MOST_RULES} rules"),
        ));
    }
    all
}

/// The rules that hold in a node, and which of them are about a cell.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub rules: Vec<Rule>,
    /// By the level of the cells, and then by their number: which of `kinds`, and 0 for none.
    pub levels: BTreeMap<u8, Vec<u16>>,
    kinds: Vec<About>,
}

/// The rules about some numbers, in the order of the files.
#[derive(Debug, Default)]
pub(crate) struct About {
    rules: Vec<u16>,
    /// How often one of them holds, each once.
    pub every: Vec<u32>,
}

impl Plan {
    pub fn new(names: &[&str], sets: &Sets) -> Self {
        let mut plan = Self::default();
        let mut used = BTreeSet::new();
        for name in names.iter().filter(|n| used.insert(**n)) {
            let rules = sets.get(*name).into_iter().flatten().cloned();
            plan.rules.extend(rules);
        }
        let mut about = BTreeMap::<(u8, u16), Vec<u16>>::new();
        for (at, rule) in plan.rules.iter().enumerate() {
            for number in rule.to.keys() {
                about
                    .entry((rule.level, *number))
                    .or_default()
                    .push(at as u16);
            }
        }
        // Many states of a block have the same rules.
        let mut known = BTreeMap::from([(Vec::new(), 0)]);
        plan.kinds.push(About::default());
        for ((level, number), rules) in about {
            let kind = *known.entry(rules).or_insert_with_key(|rules| {
                let every = rules.iter().map(|at| plan.rules[usize::from(*at)].every);
                let every: BTreeSet<u32> = every.collect();
                plan.kinds.push(About {
                    rules: rules.clone(),
                    every: every.into_iter().collect(),
                });
                (plan.kinds.len() - 1) as u16
            });
            let numbers = plan.levels.entry(level).or_default();
            numbers.resize(usize::from(number) + 1, 0);
            numbers[usize::from(number)] = kind;
        }
        plan
    }

    /// None if no rule is about cells with this number.
    pub fn about(&self, level: u8, number: u16) -> Option<&About> {
        let kind = *self.levels.get(&level)?.get(usize::from(number))?;
        (kind > 0).then(|| &self.kinds[usize::from(kind)])
    }

    pub fn rules(&self, about: &About) -> impl Iterator<Item = &Rule> {
        about.rules.iter().map(|at| &self.rules[usize::from(*at)])
    }
}

#[cfg(test)]
mod palette_tests {
    use super::*;
    use crate::Files;

    /// With so many more materials of the app's own.
    fn blocks(materials: &str, blocks: &str, more: usize) -> (Blocks, Vec<Fault>) {
        let app = "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\npeople = [1, 4]\n";
        let files = [
            ("app.toml", app),
            ("data/materials.toml", materials),
            ("data/blocks.toml", blocks),
            ("nodes/app.toml", "[cells]\nsize = 1.0\n"),
        ];
        let mut texts = files
            .map(|(path, text)| (path.to_string(), text.to_string()))
            .to_vec();
        // A file has at most 64 KiB.
        for first in (0..more).step_by(1000) {
            let one = |i| format!("own-{i} = {{ colour = \"#808080\" }}\n");
            let text = (first..more.min(first + 1000)).map(one).collect();
            texts.push((format!("data/materials/{first}.toml"), text));
        }
        let package = Package::load(Files::from_texts("a", texts).unwrap(), vec![]).unwrap();
        let mut faults = Vec::new();
        (Blocks::new(&package, &mut faults), faults)
    }

    #[test]
    fn a_block_is_clear_and_has_waves_as_what_it_is_made_of() {
        let block = |name: &str, of: &str| format!("[{name}]\nsize = 32\nmaterial = \"{of}\"\n");
        let some = [
            ("pane", "window"),
            ("bare", "glass-clear"),
            ("pool", "sea"),
            ("wall", "stone"),
        ];
        let text: String = some.map(|(name, of)| block(name, of)).concat();
        let names = "window = \"glass-clear\"\nsea = \"water-blue\"\nstone = \"stone-grey\"\n";
        let (all, faults) = blocks(names, &text, 0);
        assert_eq!(faults, []);
        let look = |name: &str| {
            let block = all.all.iter().find(|b| b.id == name).unwrap();
            let shown = all.shown(block.first).unwrap();
            (shown.clear, shown.waves)
        };
        assert_eq!(
            some.map(|(name, _)| look(name)),
            [(true, false), (true, false), (true, true), (false, false)]
        );
    }

    #[test]
    fn names_for_the_palette_go_first_and_tell_when_there_is_no_room() {
        let each = 1 + usize::from(LARGEST);
        // Room for one more material and not for the whole palette.
        let fits = MOST_NUMBERS / each - 1;
        let (all, faults) = blocks("stone = \"stone-grey\"\n", "", fits);
        assert_eq!(faults, []);
        assert!(all.materials.contains_key(&("stone".into(), 0)));
        assert!(!all.materials.contains_key(&("metal-red".into(), 0)));
        let (_, faults) = blocks("stone = \"stone-grey\"\n", "", fits + 1);
        assert!(faults[0].text.contains("don't fit"), "{faults:?}");
    }
}
