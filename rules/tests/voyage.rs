//! Games played by the rules alone, as in the plan of the home ship.

use atom_rules::{
    game::{Ask, CHARGE, DONE, Game, LIVE, Moves, RATE, RUNS, Refusal, Robot, Ship},
    store::{Id, Store},
    tree::{Items, Kind, Model, Tree},
    world::{WORLD, World},
};

fn load(text: &str) -> Result<Game, String> {
    let tree = Tree::default();
    let world = World::read(WORLD, &tree).unwrap();
    Game::load(tree, world, text)
}

fn collect(game: &mut Game, material: &str, count: i64) {
    let material = material.to_owned();
    let item = material.clone();
    game.ask(0, &Ask::Collect { material, count }).unwrap();
    game.ask(0, &Ask::Unload { item, count }).unwrap();
}

/// Ask for work and wait until it is done.
fn work(game: &mut Game, ask: Ask) {
    game.ask(0, &ask)
        .unwrap_or_else(|no| panic!("{ask:?}: {no:?}"));
    let robot = game.robot(0).unwrap();
    while game.store().state::<Robot>(robot) == Robot::Working {
        game.step();
    }
}

fn refine(game: &mut Game, recipe: &str, times: usize) {
    for _ in 0..times {
        let recipe = recipe.to_owned();
        work(game, Ask::Refine { recipe });
    }
}

fn build(game: &mut Game, model: &str) {
    build_with(game, model, &[]);
}

fn build_with(game: &mut Game, model: &str, with: &[(&str, i64)]) {
    let model = model.to_owned();
    let with = with.iter().map(|(item, n)| ((*item).to_owned(), *n));
    let with = with.collect();
    work(game, Ask::Build { model, with });
}

fn attach(game: &mut Game, model: &str, place: [i32; 3]) -> Id {
    let model = model.to_owned();
    game.ask(0, &Ask::Attach { model, place }).unwrap();
    game.parts().find(|(_, _, c)| c.at == place).unwrap().0
}

fn part(game: &Game, kind: Kind) -> Id {
    let is = |model: &Model| game.tree.part(model).unwrap().kind == kind;
    game.parts().find(|(_, m, _)| is(m)).unwrap().0
}

/// The ship as it begins, with two players: its battery, propellers and the wire to the right one.
fn first_ship() -> (Game, [Id; 4]) {
    let mut game = Game::default();
    game.join(0);
    game.join(1);
    let at = |place| game.parts().find(|(_, _, c)| c.at == place).unwrap().0;
    let parts = [[1, 1, 4], [-5, -2, 7], [3, -2, 7], [3, 1, 8]].map(at);
    (game, parts)
}

fn take_helm(game: &mut Game) {
    let panel = part(game, Kind::Panel);
    game.ask(0, &Ask::TakeHelm { panel }).unwrap();
}

fn steer(left: f64, right: f64, up: f64) -> Ask {
    Ask::Steer { left, right, up }
}

/// The push ahead, and how much it turns to the left.
fn drive(game: &Game) -> (f64, f64) {
    let middle = game.weight().middle;
    game.pushes().fold((0.0, 0.0), |(ahead, turn), p| {
        let push = -p.push[2];
        (ahead + push, turn + push * (p.place[0] - middle[0]))
    })
}

#[test]
fn a_cut_wire_stops_one_propeller_and_the_ship_turns() {
    let (mut game, [battery, left, right, wire]) = first_ship();
    take_helm(&mut game);
    game.ask(0, &steer(1.0, 1.0, 0.0)).unwrap();
    let before = game.store().get(battery, &CHARGE).unwrap();
    game.step();
    let (ahead, _) = drive(&game);
    assert!((ahead - 1600.0).abs() < 1e-6, "{ahead}");
    let used = before - game.store().get(battery, &CHARGE).unwrap();
    assert!((used - 4000.0 / f64::from(RATE)).abs() < 1e-6, "{used}");

    // Only hands that are free can cut.
    let cut = Ask::Detach { part: wire };
    assert_eq!(game.ask(0, &cut), Err(Refusal::Busy));
    game.ask(1, &cut).unwrap();
    game.step();
    let (ahead, turn) = drive(&game);
    assert!((ahead - 800.0).abs() < 1e-6, "{ahead}");
    assert!(turn < -1000.0, "pushed on the left, it turns right: {turn}");
    assert_eq!(game.store().get(left, &LIVE), Some(true));
    assert_eq!(game.store().get(right, &LIVE), Some(false));

    // A new one of glass carries no power, and one of copper does.
    let wire = |model: &str| Ask::Attach {
        model: model.to_owned(),
        place: [3, 1, 8],
    };
    game.ask(1, &wire("wire@copper")).unwrap();
    game.step();
    assert!((drive(&game).0 - 1600.0).abs() < 1e-6);
    assert!(game.ask(1, &wire("wire@optical-glass")).is_err());
    let glass = Model::read("wire@optical-glass");
    assert!(!game.tree.conducts(&glass));
}

#[test]
fn letting_go_stops_the_ship() {
    let (mut game, _) = first_ship();
    assert_eq!(game.ask(0, &steer(1.0, 1.0, 0.0)), Err(Refusal::Busy));
    take_helm(&mut game);
    let panel = part(&game, Kind::Panel);
    assert_eq!(game.ask(1, &Ask::TakeHelm { panel }), Err(Refusal::Taken));
    assert_eq!(
        game.ask(1, &Ask::Detach { part: panel }),
        Err(Refusal::Taken)
    );
    let odd = steer(f64::NAN, 1.0, 0.0);
    assert!(game.ask(0, &odd).is_err());
    game.ask(0, &steer(1.0, 0.5, 0.0)).unwrap();
    game.step();
    assert!(drive(&game).0 > 0.0);
    game.leave(0);
    game.step();
    assert_eq!(drive(&game).0, 0.0);
    game.ask(1, &Ask::TakeHelm { panel }).unwrap();
}

/// Joules in all batteries of the ship.
fn charge(game: &Game) -> f64 {
    game.store().with(CHARGE).map(|(_, joules)| joules).sum()
}

#[test]
fn a_battery_runs_out_and_is_filled_only_by_a_generator() {
    let (mut game, [battery, ..]) = first_ship();
    take_helm(&mut game);
    game.ask(0, &steer(1.0, 1.0, 0.0)).unwrap();
    // 2.4 MJ at 4 kW.
    (0..601 * RATE).for_each(|_| game.step());
    assert!(charge(&game) < 1e-3);
    assert_eq!(drive(&game).0, 0.0);
    game.ask(0, &Ask::LetGo).unwrap();

    let model = || "battery@copper".to_owned();
    game.ask(0, &Ask::Detach { part: battery }).unwrap();
    attach(&mut game, &model(), [1, 1, 4]);
    assert!(charge(&game) < 1e-3, "moved");
    learn_power(&mut game);
    let battery = part(&game, Kind::Battery);
    game.ask(0, &Ask::Detach { part: battery }).unwrap();
    game.ask(0, &Ask::Dismantle { model: model() }).unwrap();
    build(&mut game, &model());
    attach(&mut game, &model(), [1, 1, 4]);
    assert!(charge(&game) < 1e-3, "made anew");

    let wheel = part(&game, Kind::Generator);
    (0..RATE).for_each(|_| game.step());
    assert!(charge(&game) < 1e-3, "nobody treads");
    let engine = part(&game, Kind::Engine);
    assert!(!game.drive(engine, 1.0) && !game.drive(wheel, f64::NAN));
    assert!(game.drive(wheel, 1.0));
    (0..RATE).for_each(|_| game.step());
    assert!((charge(&game) - 1000.0).abs() < 1.0);
    (0..2500 * RATE).for_each(|_| game.step());
    assert!((charge(&game) - 2_400_000.0).abs() < 1.0, "it is full");
}

#[test]
fn far_places_need_a_better_ship() {
    let (mut game, _) = first_ship();
    let sail = |place: &str| Ask::Sail {
        place: place.to_owned(),
    };
    assert!(game.found_here().contains(&"iron-ore".to_owned()));
    assert!(matches!(
        game.ask(0, &sail("volcano")),
        Err(Refusal::TooFar(_))
    ));
    assert!(matches!(game.ask(0, &sail("sky")), Err(Refusal::TooFar(_))));
    assert!(game.ask(0, &sail("nowhere")).is_err());
    game.ask(0, &sail("mountains")).unwrap();
    assert!(game.found_here().contains(&"coal".to_owned()));
    // All kinds of ground are found in some harbour.
    let harbours = game.harbours();
    for (id, look) in game.world.materials.clone() {
        let near = |p: &String| p == "hills" || harbours.contains(p);
        assert!(
            look.places.is_empty() || look.places.iter().any(near),
            "{id}"
        );
    }
    game.grow_rich();
    for z in [-10, -12] {
        for x in (-6..6).step_by(2) {
            let model = "hull@steel".to_owned();
            game.ask(
                0,
                &Ask::Attach {
                    model,
                    place: [x, 0, z],
                },
            )
            .unwrap();
        }
    }
    game.ask(0, &sail("volcano")).unwrap();
    game.ask(0, &sail("shore")).unwrap();
}

#[test]
fn a_robot_treads_a_wheel_until_it_lets_go() {
    let (mut game, _) = first_ship();
    let wheel = part(&game, Kind::Generator);
    let engine = part(&game, Kind::Engine);
    assert!(game.ask(0, &Ask::TakeWheel { wheel: engine }).is_err());
    game.ask(0, &Ask::TakeWheel { wheel }).unwrap();
    assert_eq!(game.ask(1, &Ask::TakeWheel { wheel }), Err(Refusal::Taken));
    assert_eq!(
        game.ask(1, &Ask::Detach { part: wheel }),
        Err(Refusal::Taken)
    );
    game.drive(wheel, 1.0);
    game.leave(0);
    assert_eq!(game.store().get(wheel, &RUNS), Some(0.0));
    game.ask(1, &Ask::TakeWheel { wheel }).unwrap();
}

/// Go the way of the tree to where batteries can be made.
fn learn_power(game: &mut Game) {
    for (material, count) in [
        ("wood", 60),
        ("stone", 20),
        ("clay", 10),
        ("copper-ore", 40),
        ("iron-ore", 40),
    ] {
        collect(game, material, count);
    }
    assert!(game.knows("kiln"));
    build(game, "kiln");
    attach(game, "kiln", [-6, 1, 4]);
    refine(game, "planks", 3);
    refine(game, "copper", 8);
    refine(game, "iron", 8);
    (0..4).for_each(|_| build(game, "wire@copper"));
    assert!(game.knows("simple-power"));
}

#[test]
fn work_that_is_stopped_gives_all_back() {
    let mut game = Game::default();
    game.join(0);
    collect(&mut game, "wood", 3);
    let ship = game.ship();
    let recipe = "planks".to_owned();
    game.ask(0, &Ask::Refine { recipe }).unwrap();
    assert_eq!(game.has(ship, "wood"), 2);
    let again = Ask::Refine {
        recipe: "planks".to_owned(),
    };
    assert_eq!(game.ask(0, &again), Err(Refusal::Busy));
    game.step();
    game.ask(0, &Ask::LetGo).unwrap();
    assert_eq!(game.has(ship, "wood"), 3);
    let robot = game.robot(0).unwrap();
    assert_eq!(game.store().get(robot, &DONE), None);
    for _ in 0..10 * RATE {
        game.step();
    }
    assert_eq!(game.has(ship, "planks"), 0);
}

#[test]
fn what_is_refused_changes_nothing() {
    let mut game = Game::default();
    game.join(0);
    collect(&mut game, "wood", 5);
    game.take_changes();
    let before: Store = game.store().clone();
    let name = |s: &str| s.to_owned();
    let part = part(&game, Kind::Hull);
    let refused = [
        Ask::Collect {
            material: name("copper"),
            count: 1,
        },
        Ask::Collect {
            material: name("wood"),
            count: -1,
        },
        Ask::Load {
            item: name("wood"),
            count: 6,
        },
        // It has the wood for it, and not the rest.
        Ask::Refine {
            recipe: name("iron"),
        },
        Ask::Build {
            model: name("battery"),
            with: Items::new(),
        },
        Ask::Build {
            model: name("kiln"),
            with: Items::new(),
        },
        Ask::Attach {
            model: name("panel"),
            place: [0, 1, 0],
        },
        Ask::Attach {
            model: name("panel"),
            place: [0, i32::MAX, 0],
        },
        Ask::Dismantle {
            model: name("panel"),
        },
        Ask::TakeHelm { panel: part },
        Ask::LetGo,
    ];
    for ask in &refused {
        assert!(game.ask(0, ask).is_err(), "{ask:?}");
        assert_eq!(game.store(), &before, "{ask:?}");
    }
    assert_eq!(game.take_changes(), []);
    assert_eq!(game.ask(3, &Ask::LetGo), Err(Refusal::NoSuchPlayer));
}

#[test]
fn parts_need_room_and_something_to_hold_on_to() {
    let (mut game, [.., wire]) = first_ship();
    game.ask(0, &Ask::Detach { part: wire }).unwrap();
    let wire = |place| Ask::Attach {
        model: "wire@copper".to_owned(),
        place,
    };
    assert_eq!(game.ask(0, &wire([0, 0, 0])), Err(Refusal::NoRoom));
    assert_eq!(game.ask(0, &wire([0, 9, 0])), Err(Refusal::Loose));
    // One that holds only on to another.
    game.ask(0, &wire([-3, 2, 6])).unwrap();
    let below = game.parts().find(|(_, _, c)| c.at == [-3, 1, 6]).unwrap().0;
    assert_eq!(
        game.ask(0, &Ask::Detach { part: below }),
        Err(Refusal::Loose)
    );
}

#[test]
fn hard_things_need_a_drill() {
    let (mut game, _) = first_ship();
    let dig = |material: &str| Ask::Collect {
        material: material.to_owned(),
        count: 4,
    };
    let coal = dig("coal");
    assert_eq!(game.ask(0, &coal), Err(Refusal::TooHard));
    learn_power(&mut game);
    build(&mut game, "drill@iron");
    let model = "drill@iron".to_owned();
    game.ask(0, &Ask::Mount { model }).unwrap();
    game.ask(0, &coal).unwrap();
    assert_eq!(
        game.ask(1, &coal),
        Err(Refusal::TooHard),
        "the other has none"
    );
    assert_eq!(game.ask(0, &dig("gold-ore")), Err(Refusal::TooHard));
    assert_eq!(game.ask(0, &dig("oil")), Err(Refusal::TooHard));
    game.leave(0);
    assert_eq!(game.has(game.ship(), "drill@iron"), 1);
}

#[test]
fn taken_to_pieces_a_part_gives_back_what_it_took() {
    let (mut game, _) = first_ship();
    learn_power(&mut game);
    let ship = game.ship();
    let before = game.stock(ship);
    build(&mut game, "drill@iron");
    assert_ne!(game.stock(ship), before);
    let model = "drill@iron".to_owned();
    game.ask(0, &Ask::Dismantle { model }).unwrap();
    assert_eq!(game.stock(ship), before);
}

#[test]
fn robots_come_and_go_with_their_chassis() {
    let mut game = Game::default();
    let ship = game.ship();
    for _ in 0..3 {
        (0..6).for_each(|player| _ = game.join(player));
        assert_eq!(game.has(ship, "ball@planks"), 0);
        (0..6).for_each(|player| game.leave(player));
        assert_eq!(game.has(ship, "ball@planks"), 6);
    }
}

#[test]
fn making_things_teaches_more() {
    let (mut game, _) = first_ship();
    let steel = Ask::Refine {
        recipe: "steel".to_owned(),
    };
    assert!(matches!(game.ask(0, &steel), Err(Refusal::Unknown { .. })));
    learn_power(&mut game);
    assert!(game.knows("iron-tools") && !game.knows("furnace"));
}

#[test]
fn a_saved_game_goes_on_the_same() {
    let (mut game, _) = first_ship();
    take_helm(&mut game);
    game.ask(0, &steer(0.7, 0.3, 0.0)).unwrap();
    game.step();
    let mut loaded = load(&game.save()).unwrap();
    for _ in 0..100 {
        game.step();
        loaded.step();
    }
    assert_eq!(game.store(), loaded.store());
    assert_eq!(game.save(), loaded.save());
    let broken = game.save().replace("engine", "ingine");
    assert!(load(&broken).is_err());
}

#[test]
fn the_ship_lifts_and_lands() {
    let mut game = Game::default();
    let ship = game.ship();
    assert!(!game.moves(Moves::Lands));
    assert!(game.moves(Moves::Lifts));
    assert_eq!(game.store().state::<Ship>(ship), Ship::Flying);
    assert!(game.moves(Moves::Lands));
    assert_eq!(game.store().state::<Ship>(ship), Ship::Afloat);
}

/// A game with a tree in which all of this can be made at once by hand.
fn small_game() -> Game {
    let tree = r#"{
        "materials": {
            "ore": {"name": "", "tier": 1, "found": true, "weight": 1, "strength": 1},
            "tin": {"name": "", "tier": 1, "weight": 1, "strength": 1}
        },
        "technologies": {"all": {"name": "", "tier": 1}, "more": {"name": "", "tier": 1}},
        "recipes": {"tin": {"name": "", "technology": "all", "takes": {"ore": 1},
            "gives": {"tin": 1}, "seconds": 0}},
        "parts": {
            "hull": {"name": "", "technology": "all", "kind": "hull", "takes": {"ore": 1},
                "seconds": 0, "size": [9, 1, 9], "numbers": {"weight": 1}},
            "battery": {"name": "", "technology": "all", "kind": "battery", "takes": {},
                "seconds": 0, "size": [1, 1, 1], "numbers": {"weight": 1, "power": 1}, "of": {
                "ore": {"technology": "more", "takes": {"ore": 5}, "numbers": {"capacity": 50}},
                "tin": {"takes": {"ore": 1}, "numbers": {"capacity": 10}}}},
            "drone": {"name": "", "technology": "all", "kind": "chassis", "seconds": 0,
                "takes": {"battery": 2}, "size": [1, 1, 1], "numbers": {"weight": 1}},
            "nest": {"name": "", "technology": "all", "kind": "computer", "seconds": 0,
                "takes": {"drone": 1, "battery": 1}, "size": [1, 1, 1], "numbers": {"weight": 1}}
        }
    }"#;
    let look = r##"{"colour": "#000000", "smoothing": 0, "hardness": 1, "places": ["here"]}"##;
    let world = format!(
        r#"{{"materials": {{"ore": {look}, "tin": {look}}}, "dug": {{}},
        "places": {{"here": {{"name": "", "tier": 1, "travel": "", "where": ""}}}},
        "start": {{"ship": {{"hull": 1}}, "layout": [["hull", [0, 0, 0]]], "robots": {{}},
        "digs": 1}}}}"#
    );
    let tree = Tree::read(tree).unwrap();
    let world = World::read(&world, &tree).unwrap();
    let mut game = Game::new(tree, world);
    game.join(0);
    collect(&mut game, "ore", 100);
    game
}

fn dismantle(game: &mut Game, model: &str) {
    let model = model.to_owned();
    game.ask(0, &Ask::Dismantle { model }).unwrap();
}

#[test]
fn what_was_built_in_comes_out_again() {
    let mut game = small_game();
    let ship = game.ship();
    (0..3).for_each(|_| build(&mut game, "battery@tin"));
    (0..2).for_each(|_| build(&mut game, "battery@ore"));
    let before = game.stock(ship);

    // The plainest, unless another is chosen.
    build(&mut game, "drone");
    assert_eq!(game.has(ship, "battery@tin"), 1);
    dismantle(&mut game, "drone");
    assert_eq!(game.stock(ship), before);

    build_with(&mut game, "drone", &[("battery@ore", 1)]);
    let drone = "drone[battery@ore]";
    assert_eq!([game.has(ship, drone), game.has(ship, "drone")], [1, 0]);
    // The other name is of something else.
    let plain = "drone".to_owned();
    assert!(game.ask(0, &Ask::Dismantle { model: plain }).is_err());

    // Within another part, on the ship, and in a file.
    build_with(&mut game, "nest", &[("battery@ore", 1)]);
    let nest = "nest[battery@ore,drone[battery@ore]]";
    let part = attach(&mut game, nest, [0, 1, 0]);
    let (tree, world) = (game.tree.clone(), game.world.clone());
    let mut game = Game::load(tree, world, &game.save()).unwrap();
    game.ask(0, &Ask::Detach { part }).unwrap();
    assert_eq!(game.has(ship, nest), 1);
    dismantle(&mut game, nest);
    dismantle(&mut game, drone);
    assert_eq!(game.stock(ship), before);
}

#[test]
fn only_what_fits_can_be_chosen() {
    let mut game = small_game();
    (0..3).for_each(|_| build(&mut game, "battery@tin"));
    let before = game.store().clone();
    for (item, n) in [
        ("battery@ore", 1),
        ("battery@tin", 3),
        ("battery@tin", -1),
        ("ore", 1),
        ("ore", -1),
    ] {
        let ask = Ask::Build {
            model: "drone".to_owned(),
            with: Items::from([(item.to_owned(), n)]),
        };
        assert!(game.ask(0, &ask).is_err(), "{n} {item}");
        assert_eq!(game.store(), &before);
    }
    // What was chosen for work that is stopped comes back as well.
    build(&mut game, "battery@ore");
    let stock = game.stock(game.ship());
    let ask = Ask::Build {
        model: "drone".to_owned(),
        with: Items::from([("battery@ore".to_owned(), 1)]),
    };
    game.ask(0, &ask).unwrap();
    game.ask(0, &Ask::LetGo).unwrap();
    assert_eq!(game.stock(game.ship()), stock);
}

#[test]
fn building_a_battery_in_does_not_fill_it() {
    let mut game = small_game();
    (0..2).for_each(|_| build(&mut game, "battery@tin"));
    build(&mut game, "drone");
    dismantle(&mut game, "drone");
    for place in [[0, 1, 0], [2, 1, 0]] {
        let battery = attach(&mut game, "battery@tin", place);
        assert_eq!(game.store().get(battery, &CHARGE), Some(0.0));
    }
}
