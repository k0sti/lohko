//! Kinds of blocks, and the rules by which they change, from the files of an app. Every block has
//! a number for each of its states, and what a rule asks for is a set of numbers.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    files::Fault,
    grid::EMPTY,
    land::NATURAL,
    models::{Look, Models},
    package::Package,
    value::Value,
};

/// What a cell with several blocks counts as.
pub(crate) const MIXED: u16 = u16::MAX;
/// Of all blocks, each state counted.
const MOST_NUMBERS: usize = 60_000;
/// 256 voxels.
const LARGEST: u8 = 8;
const MOST_RULES: usize = 4096;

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
    /// It is `2^level` voxels wide.
    pub level: u8,
    /// The kind of the node that it has while it stands.
    pub node: Option<String>,
    tags: Vec<String>,
    /// What each state can be. The first is how it begins.
    states: Vec<(String, Vec<Value>)>,
    first: u16,
    count: u16,
}

/// What a block looks like in one of its states.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shown {
    /// Its place among the blocks.
    pub block: usize,
    /// Without a model, all of the block is of its material.
    pub model: Option<Look>,
    pub material: Option<String>,
    pub power: f32,
    /// The clip that begins with the state, and its seconds.
    pub clip: Option<(String, f64)>,
    pub solid: bool,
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
        if package.manifest.has("terrain") {
            for (name, material) in NATURAL.iter().filter(|(name, _)| *name != "water") {
                own.material(format!("land/{name}"), Some(*material));
            }
        }
        // Numbers of the ones before stay the same when there are too many of these.
        for name in package.materials.keys() {
            if own.shown.len() + 1 + usize::from(LARGEST) > MOST_NUMBERS {
                faults.push(Fault::new(
                    "data/materials",
                    format!("there can be {MOST_NUMBERS} blocks and sizes of materials"),
                ));
                break;
            }
            own.material(name.clone(), None);
        }
        own
    }

    /// Cells of a material in all sizes. Rules and tables can't name them.
    fn material(&mut self, name: String, natural: Option<u16>) {
        for level in 0..=LARGEST {
            self.shown.push(Shown {
                block: self.all.len(),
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
                level,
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

    pub fn read(&self, id: &str, level: u8, states: &States) -> Option<u16> {
        if let Some(name) = id.strip_prefix('#') {
            return self.materials.get(&(name.to_owned(), level)).copied();
        }
        let number = self.number(id, states, 0).ok()?;
        (self.level(number) == Some(level)).then_some(number)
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
        let level = keys.take("size", size, |v| match v {
            Value::Int(n) => (0..=LARGEST).find(|l| 1i64 << l == *n),
            _ => None,
        });
        if !row.keys.contains_key("size") {
            keys.odd(None, format!("needs `size`, {size}"));
        }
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
        let states = states.unwrap_or_default();
        let tags = keys
            .take("tags", "a list of texts", texts)
            .unwrap_or_default();
        let first = self.shown.len() + 1;
        let sizes = states.iter().map(|(_, values)| values.len());
        let count = sizes.fold(1usize, |all, n| all.saturating_mul(n));
        if first + count > MOST_NUMBERS + 1 {
            let text = format!("there can be {MOST_NUMBERS} blocks, each state counted");
            return keys.odd(None, text);
        }
        let block = Block {
            id: row.name.clone(),
            level: level.unwrap_or(0),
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
            keys: ["model", "material", "accent", "solid"]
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
            );
            if let Some(name) = look
                .1
                .as_ref()
                .filter(|m| !package.materials.contains_key(*m))
            {
                keys.odd(
                    part.keys["material"].0,
                    format!("there is no material `{name}`"),
                );
            }
            keys.end();
            read.push((when, look));
        }
        let mut bare = false;
        for at in 0..block.count {
            let states = block.states_of(block.first + at);
            let mut shown = Shown {
                block: self.all.len(),
                power: 1.0,
                solid: true,
                ..Shown::default()
            };
            let (mut model, mut accent) = (None, None);
            for (when, look) in &read {
                if when.iter().any(|(k, v)| states.get(k) != Some(v)) {
                    continue;
                }
                let (name, material, other, power, clip, solid) = look;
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
                if clip.is_some() {
                    shown.clip = clip.clone().map(|name| (name, 0.0));
                }
            }
            shown.model = model.map(|name| Look {
                name,
                material: shown.material.clone(),
                accent,
            });
            bare |= shown.model.is_none() && shown.material.is_none();
            if shown.model.is_none() && shown.clip.is_some() {
                keys.odd(line, "a `clip` needs a `model`");
            }
            self.shown.push(shown);
        }
        if bare {
            keys.odd(None, "needs a `material` or a `model`");
        }
        keys.end();
    }

    /// Makes the models that blocks show, so that their faults come now.
    pub fn models(&mut self, package: &Package, models: &Models, faults: &mut Vec<Fault>) {
        let mut seen = BTreeSet::new();
        for shown in &mut self.shown {
            let Some(look) = &shown.model else { continue };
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
        self.of(number).map(|b| b.level)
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
        Ok(block.first + number as u16)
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
struct Set(Vec<(u16, u16)>);

impl Set {
    fn has(&self, number: u16) -> bool {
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
    pub fn new(row: &Row, blocks: &Blocks, faults: &mut Vec<Fault>) -> Option<Self> {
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
        let mut to = BTreeMap::new();
        let mut level = 0;
        if let (Some((line, block)), Some((other, becomes))) = (block, becomes) {
            match blocks.set(block) {
                Ok(set) => match change(&set, becomes, blocks) {
                    Ok(found) => (to, level) = found,
                    Err(text) => keys.odd(*other, text),
                },
                Err(text) => keys.odd(*line, format!("`block` {text}")),
            }
        }
        keys.end();
        (faults.len() == before).then(|| Self {
            name: row.name.clone(),
            level,
            every: ((every.unwrap_or(0.1) * 60.0).round() as u32).max(1),
            chance: chance.filter(|c| *c < 1.0),
            tells,
            to,
            needs,
        })
    }

    /// What a cell with this number becomes, if all is as the rule says. `seen` tells what is
    /// beside it.
    pub fn fits(&self, number: u16, seen: &mut dyn FnMut([i32; 3]) -> u16) -> Option<u16> {
        let to = *self.to.get(&number)?;
        for need in &self.needs {
            let (mut found, mut left) = (0, need.places.len());
            for place in &need.places {
                left -= 1;
                found += usize::from(need.set.has(seen(*place)));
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
    if let ("around", Value::Map(map)) = (side, &mut value) {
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
    })
}

/// What each number of a set becomes, and the level of the cells.
fn change(set: &Set, becomes: &Value, blocks: &Blocks) -> Result<(BTreeMap<u16, u16>, u8), String> {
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
    let mut to = BTreeMap::new();
    let mut levels = BTreeSet::new();
    for number in set.numbers() {
        let new = blocks.number(&id, &states, number);
        let new = new.map_err(|text| format!("`becomes`: {text}"))?;
        levels.extend([number, new].into_iter().filter_map(|n| blocks.level(n)));
        to.insert(number, new);
    }
    match levels.len() {
        0 => Err("`empty` becomes `empty`: that changes nothing".into()),
        1 => Ok((to, levels.pop_first().expect("there is one"))),
        _ => Err("a block can only become one of its own size, or `empty`".into()),
    }
}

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
        let rules = rows.iter().filter_map(|row| Rule::new(row, blocks, faults));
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
