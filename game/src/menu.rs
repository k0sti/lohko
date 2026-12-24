//! What each player can choose on the ship: making things, putting parts on it, what to wear,
//! where to sail. The rows come from the rules, so they say what is missing.

use atom_rules::{
    game::{Ask, CHASSIS, Game as Rules, TOOL},
    tree::{Kind, Model, Work},
};

use crate::remote::Order;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Make,
    Place,
    Wear,
    Learn,
    Radio,
    Sail,
}

impl Tab {
    pub const ALL: [Self; 6] = [
        Self::Make,
        Self::Place,
        Self::Wear,
        Self::Learn,
        Self::Radio,
        Self::Sail,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Make => "Make",
            Self::Place => "Build",
            Self::Wear => "Wear",
            Self::Learn => "Learn",
            Self::Radio => "Radio",
            Self::Sail => "Sail",
        }
    }
}

/// What happens when a row is chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Ask(Ask),
    /// Go around the ship with a part, or with nothing to take one off.
    Carry(Option<String>),
    Radio(Order),
    Nothing,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub text: String,
    pub more: String,
    /// It can be done now.
    pub ready: bool,
    pub act: Act,
}

/// An open menu.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Menu {
    pub tab: usize,
    pub row: usize,
}

/// `battery@copper` as one would say it.
pub fn name(rules: &Rules, item: &str) -> String {
    let model = Model::read(item);
    let part = rules.tree.parts.get(&model.part).map(|p| &p.name);
    let material = |id: &str| rules.tree.materials.get(id).map(|m| m.name.clone());
    match (part, &model.of) {
        (Some(part), Some(of)) => {
            let of = material(of).unwrap_or_else(|| of.clone());
            format!("{part} ({})", of.to_lowercase())
        }
        (Some(part), None) => part.clone(),
        _ => material(item).unwrap_or_else(|| item.to_owned()),
    }
}

fn has(rules: &Rules, item: &str) -> i64 {
    let stock = rules.stock(rules.ship());
    let fits = stock
        .iter()
        .filter(|(i, _)| atom_rules::tree::serves(i, item));
    fits.map(|(_, n)| n).sum()
}

/// What something takes, with what there is of it.
fn made(rules: &Rules, text: String, work: &Work, ask: Ask) -> Option<Row> {
    if !work.technologies.iter().all(|t| rules.knows(t)) {
        return None;
    }
    let mut enough = true;
    let mut takes = Vec::new();
    for (item, n) in &work.takes {
        let there = has(rules, item);
        enough &= there >= *n;
        takes.push(format!("{} {}/{n}", name(rules, item), there.min(999)));
    }
    let station = work.at.as_ref().filter(|at| {
        let mut parts = rules.parts();
        !parts.any(|(_, model, _)| model.part == **at)
    });
    if let Some(at) = station {
        takes.insert(0, format!("needs a {} on the ship", name(rules, at)));
    }
    Some(Row {
        text,
        more: takes.join(", "),
        ready: enough && station.is_none(),
        act: Act::Ask(ask),
    })
}

/// All tabs but the radio, which knows where robots are and is in the game.
pub fn rows(rules: &Rules, player: usize, tab: Tab) -> Vec<Row> {
    let stock = rules.stock(rules.ship());
    let kind = |item: &str| rules.tree.part(&Model::read(item)).map(|p| p.kind);
    let mut rows = Vec::new();
    match tab {
        Tab::Make => {
            if let Some((what, left)) = rules.work(player) {
                rows.push(Row {
                    text: format!("Stop: {}", name(rules, &what)),
                    more: format!("{left:.0} seconds left"),
                    ready: true,
                    act: Act::Ask(Ask::LetGo),
                });
            }
            for id in rules.tree.recipes.keys() {
                let ask = Ask::Refine { recipe: id.clone() };
                let work = rules.tree.refining(id).expect("it is there");
                let gives = work.gives.iter().next();
                let text = gives.map(|(item, n)| format!("{} ×{n}", name(rules, item)));
                rows.extend(made(rules, text.unwrap_or_else(|| id.clone()), &work, ask));
            }
            for model in rules.tree.models() {
                let work = rules.tree.building(&model).expect("it is there");
                let model = model.to_string();
                let text = name(rules, &model);
                let with = Default::default();
                rows.extend(made(rules, text, &work, Ask::Build { model, with }));
            }
            // What can be made now comes first.
            rows.sort_by_key(|r| !r.ready);
        }
        Tab::Place => {
            rows.push(Row {
                text: "Take a part off".into(),
                more: "it goes to the hold".into(),
                ready: true,
                act: Act::Carry(None),
            });
            for (item, n) in &stock {
                if kind(item).is_some_and(Kind::stands) {
                    rows.push(Row {
                        text: format!("{} ×{n}", name(rules, item)),
                        more: "put it on the ship".into(),
                        ready: true,
                        act: Act::Carry(Some(item.clone())),
                    });
                }
            }
        }
        Tab::Wear => {
            for (item, n) in &stock {
                if matches!(kind(item), Some(Kind::Chassis | Kind::Tool)) {
                    let robot = rules.robot(player);
                    let wears = |p| robot.and_then(|r| rules.store().get(r, &p));
                    let old = match kind(item) {
                        Some(Kind::Chassis) => wears(CHASSIS),
                        _ => wears(TOOL),
                    };
                    let old = old.map_or("nothing".into(), |o| name(rules, &o));
                    rows.push(Row {
                        text: format!("{} ×{n}", name(rules, item)),
                        more: format!("instead of {old}"),
                        ready: true,
                        act: Act::Ask(Ask::Mount {
                            model: item.clone(),
                        }),
                    });
                }
            }
        }
        Tab::Learn => {
            for (id, technology) in &rules.tree.technologies {
                if rules.knows(id) || !technology.after.iter().all(|a| rules.knows(a)) {
                    continue;
                }
                let wants = technology.wants.iter().map(|(item, n)| {
                    let ever = rules.ever(item).min(*n);
                    format!("{} {ever}/{n}", name(rules, item))
                });
                rows.push(Row {
                    text: technology.name.clone(),
                    more: format!("get {}", wants.collect::<Vec<_>>().join(", ")),
                    ready: false,
                    act: Act::Nothing,
                });
            }
        }
        Tab::Radio => {}
        Tab::Sail => {
            let here = rules.here();
            for id in rules.harbours() {
                let place = &rules.world.places[&id];
                let bars = rules.bars(&id);
                let materials = rules.world.materials.iter();
                let near = |p: &String| *p == id || id == "shore" && p == "hills";
                let there = materials.filter(|(_, look)| look.places.iter().any(near));
                let there: Vec<String> = there.map(|(m, _)| name(rules, m)).collect();
                rows.push(Row {
                    text: place.name.clone(),
                    more: match &bars {
                        _ if id == here => "you are here".into(),
                        Some(needs) => format!("needs {needs}"),
                        None => there.join(", "),
                    },
                    ready: id != here && bars.is_none(),
                    act: Act::Ask(Ask::Sail { place: id }),
                });
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_say_what_is_missing() {
        let mut rules = Rules::default();
        rules.join(0);
        let planks = |rules: &Rules| {
            let rows = rows(rules, 0, Tab::Make);
            rows.into_iter().find(|r| r.text.starts_with("Planks"))
        };
        let row = planks(&rules).unwrap();
        assert!(!row.ready && row.more == "Wood 0/1", "{row:?}");
        let material = "wood".to_owned();
        rules.ask(0, &Ask::Collect { material, count: 1 }).unwrap();
        let item = "wood".to_owned();
        rules.ask(0, &Ask::Unload { item, count: 1 }).unwrap();
        assert!(planks(&rules).unwrap().ready);
        // Every row that is ready can be done.
        for tab in Tab::ALL {
            for row in super::rows(&rules, 0, tab) {
                if let (true, Act::Ask(ask)) = (row.ready, &row.act) {
                    rules
                        .ask(0, ask)
                        .unwrap_or_else(|no| panic!("{row:?}: {no:?}"));
                    _ = rules.ask(0, &Ask::LetGo);
                }
            }
        }
    }
}
