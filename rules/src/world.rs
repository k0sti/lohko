//! What the world is to the game: where materials are and how hard, what the ground gives when
//! it is dug, and what the crew begins with. It is data, `world.json`, and goes with a [`Tree`].

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{
    power::{self, Cells},
    tree::{Items, Kind, Model, Tree},
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// `#rrggbb`.
    pub colour: String,
    /// 0 for sharp cells, 1 for natural forms.
    pub smoothing: f64,
    /// Its number in the demo, if it has one.
    #[serde(default)]
    pub palette: Option<u16>,
    /// None for what is not dug.
    #[serde(default)]
    pub hardness: Option<f64>,
    #[serde(default)]
    pub places: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub name: String,
    pub tier: u32,
    pub travel: String,
    #[serde(rename = "where")]
    pub site: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// How many of each part the ship has, as a check of the layout.
    pub ship: Items,
    /// Parts and their lowest cells.
    pub layout: Vec<(String, [i32; 3])>,
    /// Chassis for the first players.
    pub robots: Items,
    /// How hard a material a robot digs without a drill.
    pub digs: f64,
    #[serde(default)]
    pub rule: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct World {
    #[serde(default)]
    pub about: String,
    pub materials: BTreeMap<String, Look>,
    pub places: BTreeMap<String, Place>,
    /// What the ground of the generator gives, by its names there. None for nothing.
    pub dug: BTreeMap<String, Option<String>>,
    pub start: Start,
}

/// The world of the game.
pub const WORLD: &str = include_str!("../world.json");

impl World {
    /// Gives all that is wrong with it, if anything is.
    pub fn read(text: &str, tree: &Tree) -> Result<Self, Vec<String>> {
        let world: Self = serde_json::from_str(text).map_err(|e| vec![e.to_string()])?;
        let wrongs = world.wrongs(tree);
        if wrongs.is_empty() {
            Ok(world)
        } else {
            Err(wrongs)
        }
    }

    fn wrongs(&self, tree: &Tree) -> Vec<String> {
        let mut wrongs = Vec::new();
        for id in self.materials.keys() {
            if !tree.materials.contains_key(id) {
                wrongs.push(format!("there is no material {id}"));
            }
        }
        for (id, material) in &tree.materials {
            match self.materials.get(id) {
                None => wrongs.push(format!("nothing is told of {id}")),
                Some(look) if material.found && look.places.is_empty() => {
                    wrongs.push(format!("{id} is nowhere"));
                }
                _ => {}
            }
        }
        for (id, look) in &self.materials {
            for place in look.places.iter().filter(|p| !self.places.contains_key(*p)) {
                wrongs.push(format!("{id}: there is no place {place}"));
            }
        }
        for (ground, gives) in &self.dug {
            if let Some(gives) = gives
                && tree.materials.get(gives).is_none_or(|m| !m.found)
            {
                wrongs.push(format!("{ground} gives {gives}, which is not found"));
            }
        }
        wrongs.extend(self.start.wrongs(tree));
        wrongs
    }
}

impl Start {
    fn wrongs(&self, tree: &Tree) -> Vec<String> {
        let mut wrongs = Vec::new();
        for id in self.robots.keys() {
            if tree.part(&Model::read(id)).map(|p| p.kind) != Some(Kind::Chassis) {
                wrongs.push(format!("start: {id} is no chassis"));
            }
        }
        let mut count = Items::new();
        let mut cells = Vec::new();
        for (id, at) in &self.layout {
            *count.entry(id.clone()).or_default() += 1;
            match tree.part(&Model::read(id)).filter(|p| p.kind.stands()) {
                Some(part) => cells.push(Cells {
                    at: *at,
                    size: part.size,
                }),
                None => wrongs.push(format!("start: {id} can not be on the ship")),
            }
        }
        if count != self.ship {
            wrongs.push(format!("start: the layout has {count:?}"));
        }
        for (i, a) in cells.iter().enumerate() {
            if let Some(b) = cells[..i].iter().find(|b| b.overlaps(a)) {
                wrongs.push(format!("start: {:?} and {:?} overlap", b.at, a.at));
            }
        }
        if cells.is_empty() || !power::in_one_piece(&cells) {
            wrongs.push("start: the ship is not in one piece".to_owned());
        }
        wrongs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_of_the_game_is_whole() {
        if let Err(wrongs) = World::read(WORLD, &Tree::default()) {
            panic!("{}", wrongs.join("\n"));
        }
    }

    #[test]
    fn broken_worlds_are_refused() {
        let mut world: serde_json::Value = serde_json::from_str(WORLD).unwrap();
        world["materials"]["coal"]["places"] = vec!["moon"].into();
        world["dug"]["dirt"] = "steel".into();
        world["start"]["layout"][0][1] = vec![0, 0, 0].into();
        world["start"]["layout"][1][1] = vec![0, 50, 0].into();
        let told = World::read(&world.to_string(), &Tree::default()).unwrap_err();
        let told = told.join("\n");
        for part in ["no place moon", "dirt gives steel", "overlap", "one piece"] {
            assert!(told.contains(part), "{part}: {told}");
        }
    }
}
