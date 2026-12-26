//! From the first ship to all technologies, by what players can ask for and nothing else.

use std::collections::BTreeSet;

use atom_rules::{
    game::{Ask, Game, RATE, TOOL},
    power::Cells,
    tree::{Kind, Model},
};

fn ask(game: &mut Game, ask: Ask) -> bool {
    game.ask(0, &ask).is_ok()
}

fn has(game: &Game, item: &str) -> i64 {
    game.has(game.ship(), item)
}

/// Put a part anywhere on the ship that it holds on to.
fn attach(game: &mut Game, model: &str) -> bool {
    let size = game.tree.part(&Model::read(model)).unwrap().size;
    for y in [1, 2, 3, 4, 5, 0, -1, 6, 8] {
        for x in -14..14 {
            for z in -14..14 {
                let place = [x, y, z];
                if game.fits(&Cells { at: place, size }) {
                    let model = model.to_owned();
                    return ask(game, Ask::Attach { model, place });
                }
            }
        }
    }
    false
}

/// Have so many of an item, making them and all that they take. False if it can not be yet.
fn get(game: &mut Game, item: &str, count: i64, trying: &mut Vec<String>) -> bool {
    let there = |game: &Game| {
        let stock = game.stock(game.ship()).into_iter();
        let fits = stock.filter(|(i, _)| atom_rules::tree::serves(i, item));
        fits.map(|(_, n)| n).sum::<i64>()
    };
    if there(game) >= count {
        return true;
    }
    if trying.iter().any(|t| t == item) {
        return false;
    }
    if game.found_here().iter().any(|m| m == item) {
        while there(game) < count {
            let material = item.to_owned();
            if !ask(
                game,
                Ask::Collect {
                    material,
                    count: 20,
                },
            ) {
                return false;
            }
            let item = item.to_owned();
            assert!(ask(game, Ask::Unload { item, count: 20 }));
        }
        return true;
    }
    trying.push(item.to_owned());
    let mut ways = Vec::new();
    for (id, recipe) in game.tree.recipes.clone() {
        if recipe.gives.contains_key(item) {
            let work = game.tree.refining(&id).unwrap();
            ways.push((work, Ask::Refine { recipe: id }));
        }
    }
    let wanted = Model::read(item);
    let models: Vec<Model> = game.tree.models().collect();
    for model in models {
        if model.part == wanted.part && (wanted.of.is_none() || wanted.of == model.of) {
            let work = game.tree.building(&model).unwrap();
            let (model, with) = (model.to_string(), Default::default());
            ways.push((work, Ask::Build { model, with }));
        }
    }
    let mut done = false;
    'ways: for (work, how) in ways {
        if !work.technologies.iter().all(|t| game.knows(t)) {
            continue;
        }
        if let Some(at) = &work.at
            && !game.parts().any(|(_, m, _)| m.part == *at)
            && !(get(game, at, 1, trying) && attach(game, at))
        {
            continue;
        }
        while there(game) < count {
            for _ in 0..3 {
                for (takes, n) in &work.takes {
                    if !get(game, takes, *n, trying) {
                        continue 'ways;
                    }
                }
            }
            if !ask(game, how.clone()) {
                continue 'ways;
            }
            for _ in 0..(work.seconds as u32 + 1) * RATE {
                game.step();
            }
        }
        done = true;
        break;
    }
    trying.pop();
    done
}

/// The best tool that can be had, and one that pumps where that is needed.
fn equip(game: &mut Game) {
    let robot = game.robot(0).unwrap();
    let models: Vec<String> = game.tree.models().map(|m| m.to_string()).collect();
    let digs = |game: &Game, m: &str| game.tree.number(&Model::read(m), "digs");
    let mut drills: Vec<String> = models
        .into_iter()
        .filter(|m| digs(game, m).is_some())
        .collect();
    drills.sort_by(|a, b| digs(game, b).partial_cmp(&digs(game, a)).unwrap());
    let now = |game: &Game| {
        let tool = game.store().get(robot, &TOOL);
        tool.and_then(|t| digs(game, &t)).unwrap_or(0.0)
    };
    for model in drills {
        if digs(game, &model).unwrap() > now(game) && get(game, &model, 1, &mut Vec::new()) {
            ask(game, Ask::Mount { model });
            return;
        }
    }
}

fn prepare(game: &mut Game, place: &str) {
    let Some(needs) = game.bars(place) else {
        return;
    };
    let part = match place {
        "sky" => "thruster",
        _ => ["hull@titanium", "hull@aluminium", "hull@steel"]
            .into_iter()
            .find(|h| get(game, h, 1, &mut Vec::new()))
            .unwrap_or("hull@steel"),
    };
    for _ in 0..24 {
        if game.bars(place).is_none() {
            return;
        }
        if !get(game, part, 1, &mut Vec::new()) || !attach(game, part) {
            println!("no {part} for {place}: {needs}");
            return;
        }
    }
}

#[test]
#[ignore = "slow, for `just check`"]
fn slow_everything_can_be_learned_from_the_first_ship_on() {
    let mut game = Game::default();
    game.join(0);
    let all: BTreeSet<String> = game.tree.technologies.keys().cloned().collect();
    let mut order = Vec::new();
    for round in 0..14 {
        let before = order.len();
        for harbour in game.harbours() {
            prepare(&mut game, &harbour);
            if game.here() != harbour
                && !ask(
                    &mut game,
                    Ask::Sail {
                        place: harbour.clone(),
                    },
                )
            {
                continue;
            }
            equip(&mut game);
            // Take along some of all that is here, for work elsewhere.
            for material in game.found_here() {
                let oil = game.world.materials[&material].hardness.is_none();
                if oil && get(&mut game, "pump", 1, &mut Vec::new()) {
                    ask(
                        &mut game,
                        Ask::Mount {
                            model: "pump".into(),
                        },
                    );
                }
                let have = has(&game, &material);
                get(&mut game, &material, have.max(400), &mut Vec::new());
                if oil {
                    equip_again(&mut game);
                }
            }
            for id in all.clone() {
                if game.knows(&id) {
                    continue;
                }
                for (item, n) in game.tree.technologies[&id].wants.clone() {
                    let short = n - game.ever(&item);
                    if short > 0 {
                        let have = has(&game, &item);
                        get(&mut game, &item, have + short, &mut Vec::new());
                    }
                }
            }
            for id in &all {
                if game.knows(id) && !order.contains(id) {
                    order.push(id.clone());
                }
            }
        }
        println!("round {round}: {}", order[before..].join(", "));
        if order.len() == all.len() {
            return;
        }
    }
    let missing: Vec<_> = all.iter().filter(|t| !order.contains(t)).collect();
    panic!("never learned: {missing:?}, bars: {:?}", {
        let all = game.harbours();
        all.iter().filter_map(|h| game.bars(h)).collect::<Vec<_>>()
    });
}

/// Back from the pump to a drill that is in the hold.
fn equip_again(game: &mut Game) {
    let digs = |m: &str| game.tree.number(&Model::read(m), "digs");
    let stock = game.stock(game.ship());
    let drills = stock.into_iter().map(|(m, _)| m).filter(|m| {
        let kind = game.tree.part(&Model::read(m)).map(|p| p.kind);
        kind == Some(Kind::Tool) && digs(m).is_some()
    });
    let best = drills.max_by(|a, b| digs(a).partial_cmp(&digs(b)).unwrap());
    if let Some(model) = best {
        ask(game, Ask::Mount { model });
    }
}
