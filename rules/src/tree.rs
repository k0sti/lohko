//! The technology tree: materials, how they are refined, what is built of them, and what the
//! crew must have done before it knows how. All of it is data, `tree.json`, and [`Tree::read`]
//! refuses a tree in which something could never be reached.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use serde::Deserialize;

/// How many of each item. Items are materials and parts, by their names in the tree.
pub type Items = BTreeMap<String, i64>;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub name: String,
    pub tier: u32,
    /// It lies somewhere in the world. Others are made.
    #[serde(default)]
    pub found: bool,
    /// Kilograms per cubic metre.
    pub weight: f64,
    /// Wood has 1.
    pub strength: f64,
    #[serde(default)]
    pub conducts: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Technology {
    pub name: String,
    pub tier: u32,
    /// Those that must be known before.
    #[serde(default)]
    pub after: BTreeSet<String>,
    /// What the crew must have collected or made since the beginning. It is not used up.
    #[serde(default)]
    pub wants: Items,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    pub technology: String,
    /// The station that is needed. None for work by hand.
    #[serde(default)]
    pub at: Option<String>,
    pub takes: Items,
    pub gives: Items,
    pub seconds: f64,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Hull,
    /// Where a robot steers the ship.
    Panel,
    Wire,
    Battery,
    /// Gives power as long as it has wind, sun or someone who treads.
    Generator,
    Engine,
    Propeller,
    Thruster,
    Rudder,
    /// Recipes are made at it.
    Station,
    /// What a robot moves on.
    Chassis,
    Circuit,
    Computer,
    Sensor,
    Radio,
    /// Drills and pumps.
    Tool,
    /// Lamps and screens.
    Display,
    /// Only goes into other parts.
    Component,
}

impl Kind {
    /// Numbers that the rules need of it, all in SI units.
    fn needs(self) -> &'static [&'static str] {
        match self {
            Self::Battery => &["weight", "capacity", "power"],
            Self::Engine | Self::Generator => &["weight", "power"],
            Self::Propeller | Self::Thruster => &["weight", "thrust", "power"],
            _ => &["weight"],
        }
    }

    /// Does it go on the ship at a place of its own?
    pub fn stands(self) -> bool {
        !matches!(self, Self::Chassis | Self::Component)
    }
}

/// The same part of a certain material.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    /// If it takes more to know than the part itself.
    #[serde(default)]
    pub technology: Option<String>,
    /// Besides what the part takes.
    #[serde(default)]
    pub takes: Items,
    /// In place of those of the part.
    #[serde(default)]
    pub numbers: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub technology: String,
    pub kind: Kind,
    #[serde(default)]
    pub at: Option<String>,
    pub takes: Items,
    pub seconds: f64,
    /// In cells.
    pub size: [i32; 3],
    /// Power goes through it to what it touches.
    #[serde(default)]
    pub connects: bool,
    #[serde(default)]
    pub numbers: BTreeMap<String, f64>,
    /// By material. If there are any, one must be chosen.
    #[serde(default)]
    pub of: BTreeMap<String, Variant>,
    #[serde(default)]
    pub note: String,
}

/// A part, its material if it comes in several, and what is in it. Written `battery@copper`,
/// or `drone[battery@lithium,wire@optical-glass*2]`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Model {
    pub part: String,
    pub of: Option<String>,
    /// Where any material would have done, those that were used, unless they were the
    /// plainest. So parts that are alike have the same name.
    pub with: Items,
}

/// Parts are not within each other deeper than this.
const DEEP: usize = 16;

impl Model {
    /// What can not be read becomes a part that is in no tree.
    pub fn read(text: &str) -> Self {
        Self::within(text, DEEP).unwrap_or_else(|| Self {
            part: text.to_owned(),
            of: None,
            with: Items::new(),
        })
    }

    fn within(text: &str, deep: usize) -> Option<Self> {
        let (name, inside) = match text.split_once('[') {
            Some((name, rest)) => (name, Some(rest.strip_suffix(']')?)),
            None => (text, None),
        };
        let mut with = Items::new();
        if let Some(inside) = inside {
            let mut depth = 0i32;
            let items = inside.split(|c| {
                depth += i32::from(c == '[') - i32::from(c == ']');
                c == ',' && depth == 0
            });
            for item in items {
                // A count comes after the last bracket.
                let (item, n) = match item.rsplit_once('*') {
                    Some((item, n)) if !n.contains(']') => (item, n.parse().ok()?),
                    _ => (item, 1),
                };
                Self::within(item, deep.checked_sub(1)?)?;
                if n < 1 || with.insert(item.to_owned(), n).is_some() {
                    return None;
                }
            }
        }
        let (part, of) = match name.split_once('@') {
            Some((part, of)) => (part, Some(of.to_owned())),
            None => (name, None),
        };
        let part = part.to_owned();
        Some(Self { part, of, with })
    }

    /// The same, whatever is in it.
    pub fn bare(&self) -> Self {
        Self {
            with: Items::new(),
            ..self.clone()
        }
    }
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.part)?;
        if let Some(of) = &self.of {
            write!(f, "@{of}")?;
        }
        for (i, (item, n)) in self.with.iter().enumerate() {
            write!(f, "{}{item}", if i == 0 { '[' } else { ',' })?;
            if *n > 1 {
                write!(f, "*{n}")?;
            }
        }
        if self.with.is_empty() {
            Ok(())
        } else {
            write!(f, "]")
        }
    }
}

/// Will an item do where another is asked for? Any battery is a `battery`.
pub fn serves(item: &str, asked: &str) -> bool {
    let (item, asked) = (Model::read(item), Model::read(asked));
    item == asked
        || asked.with.is_empty()
            && item.part == asked.part
            && (asked.of.is_none() || item.of == asked.of)
}

/// How something is made, be it a material or a part.
#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub technologies: BTreeSet<String>,
    pub at: Option<String>,
    pub takes: Items,
    pub gives: Items,
    pub seconds: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    pub materials: BTreeMap<String, Material>,
    pub technologies: BTreeMap<String, Technology>,
    pub recipes: BTreeMap<String, Recipe>,
    pub parts: BTreeMap<String, Part>,
}

/// The tree of the game.
pub const TREE: &str = include_str!("../tree.json");

impl Default for Tree {
    /// # Panics
    /// If `tree.json` is broken, which a test looks for.
    fn default() -> Self {
        Self::read(TREE).unwrap_or_else(|wrongs| panic!("tree.json: {}", wrongs.join("\n")))
    }
}

impl Tree {
    /// Gives all that is wrong with it, if anything is.
    pub fn read(text: &str) -> Result<Self, Vec<String>> {
        let tree: Self = serde_json::from_str(text).map_err(|e| vec![e.to_string()])?;
        let wrongs = tree.wrongs();
        if wrongs.is_empty() {
            Ok(tree)
        } else {
            Err(wrongs)
        }
    }

    pub fn part(&self, model: &Model) -> Option<&Part> {
        let part = self.parts.get(&model.part)?;
        let fits = match &model.of {
            Some(of) => part.of.contains_key(of),
            None => part.of.is_empty(),
        };
        fits.then_some(part)
    }

    /// A number of a part, by its material.
    pub fn number(&self, model: &Model, name: &str) -> Option<f64> {
        let part = self.part(model)?;
        let variant = model.of.as_ref().and_then(|of| part.of.get(of));
        let own = variant.and_then(|v| v.numbers.get(name));
        own.or_else(|| part.numbers.get(name)).copied()
    }

    /// Does power go through it? A wire of glass only carries data.
    pub fn conducts(&self, model: &Model) -> bool {
        let part = self.part(model);
        part.is_some_and(|p| p.connects)
            && (part.is_some_and(|p| p.kind != Kind::Wire)
                || self.number(model, "power").is_none_or(|v| v > 0.0))
    }

    /// Does its material take more to know than the part itself? Where any material will do,
    /// others are used first.
    pub fn is_advanced(&self, item: &str) -> bool {
        let Model { part, of, .. } = Model::read(item);
        let variant = self
            .parts
            .get(&part)
            .zip(of)
            .and_then(|(p, of)| p.of.get(&of));
        variant.is_some_and(|v| v.technology.is_some())
    }

    /// Of all that serve as an item, the one that is used first, with nothing special in it.
    pub fn plainest(&self, item: &str) -> String {
        let Some(part) = self.parts.get(item).filter(|p| !p.of.is_empty()) else {
            return item.to_owned();
        };
        let models = part.of.keys().map(|of| format!("{item}@{of}"));
        let plainest = models.min_by_key(|m| self.is_advanced(m));
        plainest.expect("it has some")
    }

    /// What a part was built of, exactly.
    pub fn pieces(&self, model: &Model) -> Option<Items> {
        let mut with = model.with.clone();
        let mut pieces = Items::new();
        for (asked, n) in self.building(model)?.takes {
            let plainest = self.plainest(&asked);
            let mut left = n;
            for (item, there) in &mut with {
                if serves(item, &asked) && *item != plainest {
                    let some = left.min(*there);
                    *there -= some;
                    left -= some;
                    if some > 0 {
                        *pieces.entry(item.clone()).or_default() += some;
                    }
                }
            }
            if left > 0 {
                *pieces.entry(plainest).or_default() += left;
            }
        }
        Some(pieces)
    }

    /// All parts in all their materials.
    pub fn models(&self) -> impl Iterator<Item = Model> {
        self.parts.iter().flat_map(|(id, part)| {
            let model = |of: Option<&String>| Model {
                part: id.clone(),
                of: of.cloned(),
                with: Items::new(),
            };
            let plain = part.of.is_empty().then(|| model(None));
            let variants = part.of.keys().map(move |of| model(Some(of)));
            plain.into_iter().chain(variants)
        })
    }

    pub fn refining(&self, recipe: &str) -> Option<Work> {
        let recipe = self.recipes.get(recipe)?;
        Some(Work {
            technologies: BTreeSet::from([recipe.technology.clone()]),
            at: recipe.at.clone(),
            takes: recipe.takes.clone(),
            gives: recipe.gives.clone(),
            seconds: recipe.seconds,
        })
    }

    pub fn building(&self, model: &Model) -> Option<Work> {
        let part = self.part(model)?;
        let variant = model.of.as_ref().and_then(|of| part.of.get(of));
        let mut takes = part.takes.clone();
        for (item, n) in variant.iter().flat_map(|v| &v.takes) {
            *takes.entry(item.clone()).or_default() += n;
        }
        let more = variant.and_then(|v| v.technology.clone());
        Some(Work {
            technologies: [part.technology.clone()].into_iter().chain(more).collect(),
            at: part.at.clone(),
            takes,
            gives: Items::from([(model.to_string(), 1)]),
            seconds: part.seconds,
        })
    }

    fn wrongs(&self) -> Vec<String> {
        let mut wrongs = self.unknown();
        // Without all names, the rest would only repeat it.
        if wrongs.is_empty() {
            wrongs = self.odd();
            wrongs.extend(self.unreached());
        }
        wrongs
    }

    /// Names of what is not in the tree.
    fn unknown(&self) -> Vec<String> {
        let mut wrongs = Vec::new();
        let mut technology = |of: &str, id: &str| {
            if !self.technologies.contains_key(id) {
                wrongs.push(format!("{of}: there is no technology {id}"));
            }
        };
        for (id, t) in &self.technologies {
            t.after.iter().for_each(|a| technology(id, a));
        }
        for (id, recipe) in &self.recipes {
            technology(id, &recipe.technology);
        }
        for (id, part) in &self.parts {
            technology(id, &part.technology);
            let more = part.of.values().filter_map(|v| v.technology.as_ref());
            more.for_each(|t| technology(id, t));
        }

        let mut station = |of: &str, at: &Option<String>| {
            if let Some(at) = at
                && self.parts.get(at).is_none_or(|p| p.kind != Kind::Station)
            {
                wrongs.push(format!("{of}: there is no station {at}"));
            }
        };
        for (id, recipe) in &self.recipes {
            station(id, &recipe.at);
        }
        for (id, part) in &self.parts {
            station(id, &part.at);
        }

        let mut items = |of: &str, items: &Items| {
            for (item, n) in items {
                let model = || {
                    let model = Model::read(item);
                    model.with.is_empty() && self.part(&model).is_some()
                };
                let known = self.materials.contains_key(item) || self.parts.contains_key(item);
                if !known && !model() {
                    wrongs.push(format!("{of}: there is no item {item}"));
                }
                if *n <= 0 {
                    wrongs.push(format!("{of}: {n} of {item}"));
                }
            }
        };
        for (id, t) in &self.technologies {
            items(id, &t.wants);
        }
        for (id, recipe) in &self.recipes {
            items(id, &recipe.takes);
            items(id, &recipe.gives);
        }
        for (id, part) in &self.parts {
            items(id, &part.takes);
            part.of.values().for_each(|v| items(id, &v.takes));
        }
        for (id, part) in &self.parts {
            for of in part.of.keys().filter(|m| !self.materials.contains_key(*m)) {
                wrongs.push(format!("{id}: there is no material {of}"));
            }
        }
        wrongs
    }

    /// Names and numbers that can not be.
    fn odd(&self) -> Vec<String> {
        let mut wrongs = Vec::new();
        let ids = (self.materials.keys())
            .chain(self.technologies.keys())
            .chain(self.recipes.keys())
            .chain(self.parts.keys());
        let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        for id in ids.filter(|id| id.is_empty() || !id.chars().all(fits)) {
            wrongs.push(format!(
                "{id:?} is not lowercase letters, digits and hyphens"
            ));
        }
        for id in self.parts.keys() {
            if self.materials.contains_key(id) {
                wrongs.push(format!("{id} is both a material and a part"));
            }
        }
        for (id, m) in &self.materials {
            if m.weight <= 0.0 || m.strength <= 0.0 {
                wrongs.push(format!("{id}: weight and strength must be more than 0"));
            }
        }
        let waits = (self.recipes.iter().map(|(id, r)| (id, r.seconds)))
            .chain(self.parts.iter().map(|(id, p)| (id, p.seconds)));
        for (id, seconds) in waits.filter(|(_, s)| *s < 0.0) {
            wrongs.push(format!("{id}: takes {seconds} seconds"));
        }
        for (id, t) in &self.technologies {
            // The crew's memory does not tell materials apart.
            for item in t.wants.keys().filter(|i| i.contains('@')) {
                wrongs.push(format!("{id}: wants {item}, but any of that part counts"));
            }
        }
        for (id, recipe) in &self.recipes {
            if recipe.gives.is_empty() {
                wrongs.push(format!("{id} gives nothing"));
            }
            let part = |i: &&String| !self.materials.contains_key(*i);
            for item in recipe.gives.keys().filter(part) {
                wrongs.push(format!(
                    "{id} gives {item}, but parts are built, not refined"
                ));
            }
        }
        for (id, part) in &self.parts {
            if part.size.iter().any(|s| *s < 1) {
                wrongs.push(format!("{id}: its size is {:?}", part.size));
            }
        }
        for model in self.models() {
            // Else one could not tell which of them something in it was.
            for item in self.building(&model).iter().flat_map(|w| w.takes.keys()) {
                let Model { part, of, .. } = Model::read(item);
                if of.is_some()
                    && self
                        .building(&model)
                        .is_some_and(|w| w.takes.contains_key(&part))
                {
                    wrongs.push(format!("{model}: takes both {part} and {item}"));
                }
            }
            let kind = self.parts[&model.part].kind;
            for name in kind.needs() {
                if self.number(&model, name).is_none_or(|v| v <= 0.0) {
                    wrongs.push(format!("{model}: needs {name}, more than 0"));
                }
            }
        }
        wrongs
    }

    /// Play it through, with as much as one likes of all that can be had.
    fn unreached(&self) -> Vec<String> {
        let mut known = BTreeSet::new();
        let mut had: BTreeSet<String> = (self.materials.iter())
            .filter(|(_, m)| m.found)
            .map(|(id, _)| id.clone())
            .collect();
        let mut made = BTreeSet::new();
        let refining = self
            .recipes
            .keys()
            .map(|id| (id.clone(), self.refining(id)));
        let building = self.models().map(|m| (m.to_string(), self.building(&m)));
        let works: Vec<(String, Work)> = refining
            .map(|(id, w)| (format!("recipe {id}"), w))
            .chain(building.map(|(id, w)| (format!("part {id}"), w)))
            .filter_map(|(id, work)| Some((id, work?)))
            .collect();
        loop {
            let before = (known.len(), made.len());
            for (id, t) in &self.technologies {
                let items = t.wants.keys().all(|i| had.contains(i.as_str()));
                if items && t.after.iter().all(|a| known.contains(a.as_str())) {
                    known.insert(id.as_str());
                }
            }
            for (id, work) in &works {
                let can = work.technologies.iter().all(|t| known.contains(t.as_str()))
                    && work.at.iter().all(|at| had.contains(at.as_str()))
                    && work.takes.keys().all(|i| had.contains(i.as_str()));
                if can {
                    made.insert(id.as_str());
                    // A battery of copper is also just a battery.
                    let gives = work.gives.keys();
                    had.extend(gives.flat_map(|i| [i.clone(), Model::read(i).part]));
                }
            }
            if before == (known.len(), made.len()) {
                break;
            }
        }
        let technologies = self.technologies.keys().map(|id| ("technology", id));
        let technologies = technologies.filter(|(_, id)| !known.contains(id.as_str()));
        let materials = self.materials.keys().map(|id| ("material", id));
        let materials = materials.filter(|(_, id)| !had.contains(id.as_str()));
        let works = works.iter().filter(|(id, _)| !made.contains(id.as_str()));
        technologies
            .chain(materials)
            .map(|(what, id)| format!("{what} {id} can never be had"))
            .chain(works.map(|(id, _)| format!("{id} can never be made")))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrongs(change: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut tree = serde_json::from_str(TREE).unwrap();
        change(&mut tree);
        Tree::read(&tree.to_string())
            .expect_err("it is broken")
            .join("\n")
    }

    #[test]
    fn the_tree_of_the_game_is_whole() {
        if let Err(wrongs) = Tree::read(TREE) {
            panic!("{}", wrongs.join("\n"));
        }
    }

    #[test]
    fn broken_trees_are_refused() {
        let told = wrongs(|t| t["recipes"]["copper"]["takes"]["cheese"] = 1.into());
        assert!(told.contains("copper: there is no item cheese"), "{told}");
        let told = wrongs(|t| t["recipes"]["copper"]["at"] = "copper".into());
        assert!(told.contains("there is no station copper"), "{told}");
        let told = wrongs(|t| t["materials"]["copper-ore"]["found"] = false.into());
        assert!(
            told.contains("material copper-ore can never be had"),
            "{told}"
        );
        assert!(told.contains("recipe copper can never be made"), "{told}");
        let told = wrongs(|t| t["technologies"]["gather"]["after"] = vec!["furnace"].into());
        assert!(
            told.contains("technology gather can never be had"),
            "{told}"
        );
        let told = wrongs(|t| t["parts"]["engine"]["numbers"]["power"] = 0.into());
        assert!(told.contains("engine: needs power"), "{told}");
        let told = wrongs(|t| t["technologies"]["thrusters"]["wants"]["battery@copper"] = 1.into());
        assert!(told.contains("any of that part counts"), "{told}");
        let told = wrongs(|t| t["parts"]["engine"]["takes"]["battery@wood"] = 1.into());
        assert!(told.contains("there is no item battery@wood"), "{told}");
        let told = wrongs(|t| t["parts"]["drone"]["takes"]["battery@copper"] = 1.into());
        assert!(
            told.contains("takes both battery and battery@copper"),
            "{told}"
        );
        let told = wrongs(|t| t["parts"]["engine"]["colour"] = 0.into());
        assert!(told.contains("unknown field"), "{told}");
    }

    #[test]
    fn names_tell_what_is_inside() {
        let names = [
            "engine",
            "battery@copper",
            "drone[battery@lithium]",
            "a@b[c@d[e*3,f@g[h]]*2,i@j]",
        ];
        for name in names {
            assert_eq!(Model::read(name).to_string(), name);
        }
        let nested = Model::read(names[3]);
        assert_eq!(nested.with.get("c@d[e*3,f@g[h]]"), Some(&2));
        let deep = "a[".repeat(100_000) + &"]".repeat(100_000);
        for broken in [
            "a[b", "a[b]]", "a]", "a[b*0]", "a[b*x]", "a[b,b]", "a[]", &deep,
        ] {
            let tree = Tree::default();
            assert!(tree.part(&Model::read(broken)).is_none());
        }
        assert!(serves("battery@lithium", "battery"));
        assert!(serves("a@b[c]", "a@b") && !serves("a@b", "a@b[c]"));
        assert!(!serves("battery@copper", "battery@lithium"));
    }

    #[test]
    fn parts_can_take_a_part_of_one_material() {
        let mut tree: serde_json::Value = serde_json::from_str(TREE).unwrap();
        tree["parts"]["thruster"]["takes"]["battery@lithium"] = 1.into();
        tree["parts"]["thruster"]["takes"]["engine"] = 1.into();
        Tree::read(&tree.to_string()).unwrap();
        // It would have to be there before itself.
        tree["parts"]["battery"]["of"]["lithium"]["takes"]["battery@lithium"] = 1.into();
        let told = Tree::read(&tree.to_string()).unwrap_err().join("\n");
        assert!(told.contains("part thruster can never be made"), "{told}");
    }

    #[test]
    fn a_material_changes_the_part() {
        let tree = Tree::default();
        let [copper, lithium] = ["battery@copper", "battery@lithium"].map(Model::read);
        let number = |m, name| tree.number(m, name).unwrap();
        assert!(number(&lithium, "capacity") > number(&copper, "capacity"));
        assert!(number(&lithium, "weight") < number(&copper, "weight"));
        assert!(tree.building(&copper).unwrap().takes.contains_key("copper"));
        assert!(
            tree.building(&lithium)
                .unwrap()
                .takes
                .contains_key("lithium")
        );
        assert_eq!(
            tree.building(&Model::read("battery")),
            None,
            "one must choose"
        );
        assert_eq!(tree.building(&Model::read("battery@wood")), None);
    }
}
