//! What the crew of the ship does with its hands: menus, building on the ship, digging, and
//! what each kind of chassis can do.

use atom_rules::{
    game::{Ask, CHASSIS, Game as Rules, Refusal},
    tree::Model,
};
use glam::{Vec2, Vec3};

use crate::{
    lode::{self, BITE, CHEWS, NEAR},
    menu::{self, Act, Menu, Row, Tab},
    play::{Control, Game, MOST, Player, What},
    ship::Ship,
    sim::{Marble, STEP},
};

/// Seconds between steps through a menu, and over the cells of the ship, while a stick is held.
const STEPS: [f32; 2] = [0.17, 0.11];
/// Seconds that a note can be read.
const READ: f32 = 3.5;
/// A robot carries so many things.
const CARRIES: i64 = 60;
/// Metres that a drone rises at a time, and as high as it can go over the ground.
const RISE: f32 = 3.0;
const HIGHEST: f32 = 40.0;

/// What a player has open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Panel {
    Menu(Menu),
    /// Over a cell of the ship, at one of the heights that are possible there. For how long
    /// nothing moved is in `Player::pause`.
    Cursor {
        cell: [i32; 2],
        level: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Base {
    #[default]
    Ball,
    Wheels,
    Legs,
    Drone,
}

/// How a robot moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gait {
    pub base: Base,
    pub push: f32,
    pub drag: f32,
    pub hop: f32,
    /// Less than 2 sinks in soft sand.
    pub grip: f32,
    pub weight: f32,
}

impl Default for Gait {
    fn default() -> Self {
        Self {
            base: Base::Ball,
            push: 16.0,
            drag: 0.9,
            hop: 10.5,
            grip: 1.0,
            weight: 30.0,
        }
    }
}

impl Gait {
    pub fn of(ship: &Ship, player: usize) -> Self {
        let rules = &ship.rules;
        let robot = rules.robot(player);
        let model = robot.and_then(|r| rules.store().get(r, &CHASSIS));
        model.map_or(Self::default(), |m| Self::with(rules, &m))
    }

    /// On a chassis.
    pub fn with(rules: &Rules, chassis: &str) -> Self {
        let model = Model::read(chassis);
        let number = |name, or| rules.tree.number(&model, name).map_or(or, |v| v as f32);
        let (grip, weight) = (number("grip", 1.0), number("weight", 30.0));
        let (base, push, drag, hop) = match model.part.as_str() {
            "wheels" => (Base::Wheels, 28.0, 1.3, 9.0),
            "legs" => (Base::Legs, 24.0, 1.9, 14.0),
            "drone" => (Base::Drone, 22.0, 1.4, 0.0),
            _ if grip > 1.0 => (Base::Ball, 21.0, 1.1, 11.5),
            _ => (Base::Ball, 16.0, 0.9, 10.5),
        };
        Self {
            base,
            push,
            drag,
            hop,
            grip,
            weight,
        }
    }
}

/// Why something was not done, for the one who asked.
fn why(ship: &Ship, no: &Refusal) -> String {
    let name = |item: &str| menu::name(&ship.rules, item);
    match no {
        Refusal::Busy => "Finish or stop your work first".into(),
        Refusal::Lacks { item, count } => format!("{count} {} more needed", name(item)),
        Refusal::TooHard => "Too hard: wear a better drill, or a pump for oil".into(),
        Refusal::NoStation(at) => format!("Needs a {} on the ship", name(at)),
        Refusal::NoRoom => "No room there".into(),
        Refusal::Loose => "The ship would not hold together".into(),
        Refusal::Taken => "Someone uses it".into(),
        Refusal::TooFar(needs) => format!("Needs {needs}"),
        Refusal::Unknown { technology } => format!("Not known yet: {technology}"),
        Refusal::NoSuch(what) => format!("No {what}"),
        Refusal::NoSuchPlayer => "You have no robot".into(),
    }
}

impl Game {
    /// The rows of an open menu.
    pub fn rows(&self, i: usize, tab: Tab) -> Vec<Row> {
        match (&self.ship, tab) {
            (_, Tab::Radio) => self.radio(i),
            (Some(ship), _) => menu::rows(&ship.rules, i, tab),
            (None, _) => Vec::new(),
        }
    }

    /// Write something on a player's card for a while. For a robot, on that of who steers it.
    pub fn note(&mut self, i: usize, text: impl Into<String>) {
        let steers = |i| (0..MOST).find(|p| self.steers[*p] == Some(i));
        let Some(i) = Some(i).filter(|i| *i < MOST).or_else(|| steers(i)) else {
            return;
        };
        self.notes[i] = (text.into(), READ);
    }

    /// The menu or the cursor of a player, if one is open, uses all that they do.
    pub(crate) fn panel(
        &mut self,
        i: usize,
        player: &mut Player,
        does: Control,
        own: Vec3,
    ) -> Control {
        if self.ship.is_none() {
            return does;
        }
        player.pause = (player.pause - STEP).max(0.0);
        if does.menu {
            let over = self.ship.as_ref().is_some_and(|s| s.is_over(own));
            player.panel = match player.panel {
                Some(_) => None,
                None if over => Some(Panel::Menu(self.last_menu[i])),
                None => {
                    self.note(i, "The menu is on the ship");
                    None
                }
            };
            return Control::default();
        }
        match player.panel {
            None => return does,
            Some(Panel::Menu(menu)) => self.browse(i, player, does, menu, own),
            Some(Panel::Cursor { cell, level }) => self.build(i, player, does, cell, level),
        }
        Control::default()
    }

    /// Which way the stick is held, as steps, each time that one is due.
    fn steps(player: &mut Player, tilt: Vec2, seconds: f32) -> [i32; 2] {
        if tilt.length() < 0.5 {
            player.pause = 0.0;
            return [0; 2];
        }
        if player.pause > 0.0 {
            return [0; 2];
        }
        player.pause = seconds;
        match tilt.x.abs() > tilt.y.abs() {
            true => [tilt.x.signum() as i32, 0],
            false => [0, tilt.y.signum() as i32],
        }
    }

    fn browse(&mut self, i: usize, player: &mut Player, does: Control, menu: Menu, own: Vec3) {
        let [across, up] = Self::steps(player, does.tilt, STEPS[0]);
        let tabs = Tab::ALL.len();
        let mut menu = menu;
        if across != 0 {
            menu.tab = (menu.tab as i32 + across).rem_euclid(tabs as i32) as usize;
            menu.row = 0;
        }
        let rows = self.rows(i, Tab::ALL[menu.tab]);
        let count = rows.len().max(1);
        menu.row = (menu.row.min(count - 1) as i32 - up).rem_euclid(count as i32) as usize;
        self.last_menu[i] = menu;
        player.panel = (!does.take).then_some(Panel::Menu(menu));
        let Some(row) = rows.get(menu.row).filter(|_| does.hop) else {
            return;
        };
        if !row.ready {
            let more = row.more.clone();
            self.note(i, more);
            return;
        }
        if let Act::Radio(order) = &row.act {
            let steers = self.steers[i];
            let told = self.order(i, order);
            if self.steers[i] != steers {
                player.panel = None;
            }
            self.note(i, told.unwrap_or_else(|why| why));
            return;
        }
        let Some(ship) = &mut self.ship else { return };
        match &row.act {
            Act::Nothing | Act::Radio(_) => {}
            Act::Carry(model) => {
                self.carries[i] = model.clone();
                player.panel = Some(Panel::Cursor {
                    cell: [own.x, own.z].map(|v| (2.0 * v).floor() as i32),
                    level: 0,
                });
            }
            Act::Ask(ask) => match ship.rules.ask(i, ask) {
                Ok(()) => {
                    if let Ask::Sail { .. } = ask {
                        self.sails = true;
                        player.panel = None;
                    }
                    if let Ask::Mount { .. } = ask {
                        player.gait = Gait::of(ship, i);
                        player.climb = None;
                        player.weighs = true;
                    }
                    let text = row.text.clone();
                    self.note(i, text);
                    self.tell(What::Knocks, self.middle(), Some(i));
                }
                Err(no) => {
                    let text = why(ship, &no);
                    self.note(i, text);
                }
            },
        }
    }

    /// Where a part would go, or that would be taken off: its cell, and all heights.
    pub fn aim(&self, i: usize) -> Option<([i32; 3], bool)> {
        let Some(Panel::Cursor { cell, level }) = self.players[i]?.panel else {
            return None;
        };
        let ship = self.ship.as_ref()?;
        let levels = ship.levels(self.carries[i].as_deref(), cell);
        let y = levels.get(level % levels.len().max(1));
        Some(([cell[0], y.copied().unwrap_or(1), cell[1]], y.is_some()))
    }

    pub fn carries(&self, i: usize) -> Option<&str> {
        self.carries[i].as_deref()
    }

    fn build(
        &mut self,
        i: usize,
        player: &mut Player,
        does: Control,
        cell: [i32; 2],
        level: usize,
    ) {
        let Some(ride) = self.ride().copied() else {
            return;
        };
        // The stick points in the world, and the cells are the ship's.
        let own = ride.turn.inverse() * Vec3::new(does.go.x, 0.0, -does.go.y);
        let [x, z] = Self::steps(player, Vec2::new(own.x, own.z), STEPS[1]);
        let cell = [cell[0] + x, cell[1] + z].map(|v| v.clamp(-60, 60));
        let level = match does.dash {
            _ if x != 0 || z != 0 => 0,
            true => level + 1,
            false => level,
        };
        player.panel = Some(Panel::Cursor { cell, level });
        if does.take {
            player.panel = Some(Panel::Menu(self.last_menu[i]));
            return;
        }
        if !does.hop {
            return;
        }
        let model = self.carries[i].clone();
        let bodies: Vec<Vec3> = self.rolling().map(|(_, m)| ride.own(m.place)).collect();
        let Some(ship) = &mut self.ship else { return };
        let levels = ship.levels(model.as_deref(), cell);
        let Some(y) = levels.get(level % levels.len().max(1)) else {
            self.note(i, "It would hold on to nothing there");
            return;
        };
        let place = [cell[0], *y, cell[1]];
        let ask = match &model {
            Some(model) => {
                let size = ship.size(model);
                let cells = atom_rules::power::Cells { at: place, size };
                let through = model.starts_with("wire") || model.starts_with("treadwheel");
                if !through && bodies.iter().any(|b| Ship::touches(&cells, *b)) {
                    self.note(i, "Someone stands there");
                    return;
                }
                Ask::Attach {
                    model: model.clone(),
                    place,
                }
            }
            None => match ship.part_at(place) {
                Some(part) => Ask::Detach { part },
                None => return,
            },
        };
        match ship.rules.ask(i, &ask) {
            Ok(()) => {
                let last = model.is_some_and(|m| ship.rules.has(ship.rules.ship(), &m) == 0);
                let build = ship.build();
                self.sim.refit(build);
                self.tell(What::Knocks, ride.place, Some(i));
                if last {
                    player.panel = Some(Panel::Menu(self.last_menu[i]));
                }
            }
            Err(no) => {
                let text = why(ship, &no);
                self.note(i, text);
            }
        }
    }

    /// The lode that is near enough to dig.
    pub fn lode_at(&self, place: Vec3) -> Option<usize> {
        let near = self.lodes.iter().enumerate().filter(|(_, l)| l.left > 0);
        near.map(|(i, l)| (i, l.place.distance(place)))
            .filter(|(_, far)| *far < NEAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Dig on until it is empty, or the robot goes away. Whoever comes aboard unloads.
    pub(crate) fn dig(
        &mut self,
        i: usize,
        player: &mut Player,
        marble: &Marble,
        does: Control,
        beside: bool,
    ) {
        if marble.aboard.is_some() || beside {
            self.unload(i);
        }
        let lode = self.lode_at(marble.place);
        if does.take && player.post.is_none() {
            player.digs = lode.is_some() && !player.digs;
            if lode.is_none() {
                self.note(
                    i,
                    match marble.aboard {
                        Some(_) => "Nothing here to attach to",
                        None => "Nothing here to dig: go to a heap",
                    },
                );
            }
            player.pause = 0.0;
        }
        let Some(lode) = lode.filter(|_| player.digs && player.post.is_none()) else {
            player.digs = false;
            return;
        };
        player.pause -= STEP;
        if player.pause > 0.0 {
            return;
        }
        player.pause = CHEWS;
        let Some(ship) = &mut self.ship else { return };
        let carried: i64 = (ship.rules.robot(i))
            .map(|r| ship.rules.stock(r).iter().map(|(_, n)| n).sum())
            .unwrap_or(0);
        if carried + BITE > CARRIES {
            player.digs = false;
            self.note(i, "You carry all you can. Unload on the ship");
            return;
        }
        let material = self.lodes[lode].material.clone();
        let count = BITE.min(self.lodes[lode].left);
        let ask = Ask::Collect {
            material: material.clone(),
            count,
        };
        match ship.rules.ask(i, &ask) {
            Ok(()) => {
                let name = menu::name(&ship.rules, &material);
                let robot = ship.rules.robot(i).expect("it has just dug");
                let n = ship.rules.has(robot, &material);
                self.lodes[lode].left -= count;
                self.note(i, format!("{name} {n}, carries {}", carried + count));
                self.tell(What::Knocks, marble.place, Some(i).filter(|i| *i < MOST));
            }
            Err(no) => {
                player.digs = false;
                let text = why(ship, &no);
                self.note(i, text);
            }
        }
    }

    fn unload(&mut self, i: usize) {
        let Some(ship) = &mut self.ship else { return };
        let Some(robot) = ship.rules.robot(i) else {
            return;
        };
        let carried = ship.rules.stock(robot);
        if carried.is_empty() {
            return;
        }
        let mut told = Vec::new();
        for (item, count) in carried {
            let name = menu::name(&ship.rules, &item);
            let ask = Ask::Unload { item, count };
            if ship.rules.ask(i, &ask).is_ok() {
                told.push(format!("{name} +{count}"));
            }
        }
        if !told.is_empty() {
            self.note(i, told.join(", "));
        }
    }

    /// Tell who has finished their work, and let notes fade.
    pub(crate) fn look_after(&mut self) {
        for i in 0..MOST {
            self.notes[i].1 -= STEP;
            if self.notes[i].1 <= 0.0 {
                self.notes[i].0.clear();
            }
            let works = self.ship.as_ref().and_then(|s| s.rules.work(i));
            let works = works.map(|(what, _)| what);
            if let (Some(before), None, Some(ship)) = (&self.works[i], &works, &self.ship) {
                let text = format!("Finished: {}", menu::name(&ship.rules, before));
                self.note(i, text);
            }
            self.works[i] = works;
        }
    }

    /// Lay out what the place has.
    pub(crate) fn lay_lodes(&mut self) {
        for rock in std::mem::take(&mut self.rocks) {
            self.sim.remove(rock);
        }
        let (Some(ship), Some(site)) = (&self.ship, &self.land) else {
            self.lodes.clear();
            return;
        };
        let in_air = ship.rules.here() == "sky";
        self.sinks = ship.rules.here() == "desert";
        // To begin again does not fill them.
        let fresh = self.lodes.is_empty();
        if fresh {
            self.lodes = lode::lodes(site, &ship.rules.found_here(), in_air);
        }
        for lode in self.lodes.iter().filter(|l| l.floats) {
            let middle = lode.place - Vec3::Y * lode::ROCK.y;
            self.rocks.push(self.sim.gate(middle, lode::ROCK));
        }
        self.lay_rovers(fresh);
    }

    /// Let a drone rise or sink. Gives the push that holds it up.
    pub(crate) fn soar(&self, player: &mut Player, marble: &Marble, does: Control) -> Option<f32> {
        if player.gait.base != Base::Drone {
            return None;
        }
        let ground = self
            .under(marble.place)
            .map_or(marble.place.y - RISE, |u| u.0.y);
        let by = f32::from(i8::from(does.hop) - i8::from(does.dash)) * RISE;
        // One that comes down already does so to the end.
        if by > 0.0 || by < 0.0 && player.climb.is_some() {
            let wish = (player.climb.unwrap_or(marble.place.y) + by).min(ground + HIGHEST);
            player.climb = (wish > ground + 0.8).then_some(wish);
        }
        let climb = player.climb?;
        let pull = 7.0 * (climb - marble.place.y).clamp(-3.0, 3.0) - 5.0 * marble.speed.y;
        Some(crate::sim::GRAVITY + pull)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use atom_rules::{game::THRUST, power::Cells};

    use super::*;
    use crate::{place::Site, play::State, sim::RADIUS, split::Views};

    fn afloat(players: usize, rich: bool) -> Game {
        let mut game = Game::new();
        (0..players).for_each(|_| _ = game.join(false));
        if rich {
            let mut ship = Ship::default();
            ship.rules.grow_rich();
            game.ship = Some(ship);
        }
        game.roam(Arc::new(Site::shore(1, &[])));
        game.be_patient();
        wait(&mut game, 2.0);
        game
    }

    /// Do this for a step, and nothing in the next.
    fn press(game: &mut Game, i: usize, does: Control) {
        let mut all = [Control::default(); MOST];
        all[i] = does;
        game.step(&all);
        game.step(&[Control::default(); MOST]);
    }

    fn wait(game: &mut Game, seconds: f32) {
        let steps = (seconds / STEP) as u32;
        (0..steps).for_each(|_| game.step(&[Control::default(); MOST]));
    }

    const TAKE: Control = Control { take: true, ..NONE };
    const HOP: Control = Control { hop: true, ..NONE };
    const DASH: Control = Control { dash: true, ..NONE };
    const MENU: Control = Control { menu: true, ..NONE };
    const NONE: Control = Control {
        go: Vec2::ZERO,
        hop: false,
        dash: false,
        take: false,
        menu: false,
        tilt: Vec2::ZERO,
    };

    fn tilt(x: f32, y: f32) -> Control {
        Control {
            tilt: Vec2::new(x, y),
            ..NONE
        }
    }

    fn put(game: &mut Game, i: usize, place: Vec3) {
        let State::Rolling(id) = game.players[i].unwrap().state else {
            panic!("{i} is not there");
        };
        game.sim.put(id, place);
        wait(game, 0.1);
    }

    fn go_aboard(game: &mut Game, i: usize) {
        let ride = *game.ride().unwrap();
        let free = game.ship.as_ref().unwrap().free();
        let spot = free[free.len() / 2];
        put(game, i, ride.out(spot) + Vec3::Y * 0.1);
        wait(game, 0.5);
    }

    /// Choose a row of the menu as a player does, with the stick and a button.
    fn choose(game: &mut Game, i: usize, tab: Tab, text: &str) {
        if !matches!(game.players[i].unwrap().panel, Some(Panel::Menu(_))) {
            press(game, i, MENU);
        }
        for _ in 0..300 {
            let Some(Panel::Menu(menu)) = game.players[i].unwrap().panel else {
                panic!("no menu: {:?}", game.notes[i]);
            };
            if Tab::ALL[menu.tab] != tab {
                press(game, i, tilt(1.0, 0.0));
                continue;
            }
            let rows = menu::rows(&game.ship.as_ref().unwrap().rules, i, tab);
            let Some(row) = rows.iter().position(|r| r.text.starts_with(text)) else {
                let all: Vec<_> = rows.iter().map(|r| &r.text).collect();
                panic!("no {text} among {all:?}");
            };
            if menu.row != row {
                press(game, i, tilt(0.0, -1.0));
                continue;
            }
            press(game, i, HOP);
            return;
        }
        panic!("{text} was never reached");
    }

    /// Make something and wait for it.
    fn make(game: &mut Game, i: usize, text: &str) {
        choose(game, i, Tab::Make, text);
        let works = |game: &Game| game.ship.as_ref().unwrap().rules.work(i).is_some();
        assert!(works(game), "{text}: {:?}", game.notes[i]);
        while works(game) {
            wait(game, 0.5);
        }
    }

    /// Move the cursor to a cell and one of its heights, and press.
    fn at_cell(game: &mut Game, i: usize, to: [i32; 3]) {
        for _ in 0..400 {
            let (cell, _) = game.aim(i).expect("the cursor is there");
            let ride = *game.ride().unwrap();
            let by = [to[0] - cell[0], to[2] - cell[2]];
            if by != [0; 2] {
                let own = match by[0] {
                    0 => Vec3::Z * by[1] as f32,
                    x => Vec3::X * x as f32,
                };
                let out = (ride.turn * own).normalize();
                let go = Vec2::new(out.x, -out.z);
                press(
                    game,
                    i,
                    Control {
                        go,
                        tilt: go,
                        ..NONE
                    },
                );
            } else if cell[1] != to[1] {
                press(game, i, DASH);
            } else {
                press(game, i, HOP);
                return;
            }
        }
        panic!("the cursor stays at {:?}, not {to:?}", game.aim(i));
    }

    /// Dig at heaps of a material until so much is on the ship.
    fn gather(game: &mut Game, i: usize, material: &str, count: i64) {
        let has = |game: &Game| {
            let rules = &game.ship.as_ref().unwrap().rules;
            rules.has(rules.ship(), material)
        };
        let begin = has(game);
        for _ in 0..20 {
            let near = |l: &&lode::Lode| l.material == material && l.left > 0;
            let Some(lode) = game.lodes.iter().find(near) else {
                panic!("no more {material}");
            };
            let place = lode.place;
            put(game, i, place + Vec3::Y * (RADIUS + 0.9));
            press(game, i, TAKE);
            for _ in 0..40 {
                wait(game, 0.25);
                if !game.players[i].unwrap().digs {
                    break;
                }
            }
            go_aboard(game, i);
            if has(game) - begin >= count {
                return;
            }
        }
        panic!("only {} {material}: {:?}", has(game) - begin, game.notes[i]);
    }

    /// The first aim of the technology plan: ore from the land becomes a wire on the ship.
    #[test]
    fn copper_from_the_hills_becomes_a_wire_that_works() {
        let mut game = afloat(1, false);
        // Without a wire of its own the panel has no power.
        let cut = [-3, 1, 6];
        choose(&mut game, 0, Tab::Place, "Take a part off");
        at_cell(&mut game, 0, cut);
        let there = |game: &Game| game.ship.as_ref().unwrap().part_at(cut).is_some();
        assert!(!there(&game), "{:?}", game.notes[0]);
        press(&mut game, 0, MENU);

        for (material, count) in [("stone", 20), ("clay", 10), ("copper-ore", 4), ("wood", 4)] {
            gather(&mut game, 0, material, count);
        }
        make(&mut game, 0, "Kiln");
        choose(&mut game, 0, Tab::Place, "Kiln");
        let place = {
            let ship = game.ship.as_ref().unwrap();
            let spots = (-10..6).flat_map(|z| (-6..6).map(move |x| [x, z]));
            let mut spots = spots.filter(|c| ship.levels(Some("kiln"), *c).contains(&1));
            let [x, z] = spots.next().expect("there is room for a kiln");
            [x, 1, z]
        };
        at_cell(&mut game, 0, place);
        make(&mut game, 0, "Copper");
        make(&mut game, 0, "Copper");
        make(&mut game, 0, "Wire (copper)");
        choose(&mut game, 0, Tab::Place, "Wire (copper)");
        at_cell(&mut game, 0, cut);
        assert!(there(&game), "{:?}", game.notes[0]);
        wait(&mut game, 1.0);
        let ride = game.ride().unwrap();
        assert!(
            (ride.turn * Vec3::Y).y > 0.99,
            "the ship still floats level"
        );
    }

    /// Steer with everything ahead for a while. Gives how far the ship turned.
    fn sail_ahead(game: &mut Game, seconds: f32) -> f32 {
        let post = game
            .ship
            .as_ref()
            .unwrap()
            .helm()
            .expect("there is a panel");
        let at = game.ride().unwrap().out(post) + Vec3::Y * 0.05;
        put(game, 0, at);
        press(game, 0, TAKE);
        assert!(
            game.players[0].unwrap().post.is_some(),
            "{:?}",
            game.notes[0]
        );
        let ahead = |game: &Game| game.ride().unwrap().turn * Vec3::NEG_Z;
        let from = ahead(game);
        for _ in 0..(seconds / STEP) as u32 {
            let to = ahead(game);
            let go = Vec2::new(to.x, -to.z);
            let mut all = [NONE; MOST];
            all[0].go = go;
            game.step(&all);
        }
        let turned = from.angle_between(ahead(game));
        press(game, 0, TAKE);
        turned
    }

    #[test]
    fn a_cut_wire_stops_a_propeller_and_the_ship_turns() {
        let mut game = afloat(1, false);
        let straight = sail_ahead(&mut game, 6.0);
        choose(&mut game, 0, Tab::Place, "Take a part off");
        at_cell(&mut game, 0, [-3, 1, 6]);
        press(&mut game, 0, MENU);
        let turned = sail_ahead(&mut game, 6.0);
        println!("straight {straight}, with a cut wire {turned}");
        assert!(straight < 0.1 && turned > 0.3);
    }

    #[test]
    fn a_ship_with_thrusters_flies_and_lands_on_water() {
        let mut game = afloat(2, true);
        // Both on top of the walls, where there is room, and batteries for them.
        let ship = game.ship.as_mut().unwrap();
        let mut left = 4;
        for (x, z) in [(-6, -10), (3, -10), (-6, 5), (3, 5)] {
            let model = "thruster".to_owned();
            let near = (0..36).map(|i| [x + i % 6 - 3, z + i / 6 - 3]);
            let place = near.into_iter().find_map(|[x, z]| {
                let y = *ship.levels(Some(&model), [x, z]).iter().find(|y| **y > 0)?;
                Some([x, y, z])
            });
            let place = place.expect("a place for a thruster");
            ship.rules.ask(0, &Ask::Attach { model, place }).unwrap();
            left -= 1;
        }
        assert_eq!(left, 0);
        // The first battery is too weak for a thruster that touches its wires.
        let (part, _, old) = (ship.rules.parts())
            .find(|(_, m, _)| m.part == "battery")
            .expect("it has one");
        ship.rules.ask(0, &Ask::Detach { part }).unwrap();
        let (model, place) = ("battery@lithium".to_owned(), old.at);
        ship.rules.ask(0, &Ask::Attach { model, place }).unwrap();
        // A battery gives power to what touches it.
        let cells = |ship: &Ship, part: &str| -> Vec<Cells> {
            let all = ship.rules.parts().filter(|(_, m, _)| m.part == part);
            all.map(|(.., c)| c).collect()
        };
        for thruster in cells(ship, "thruster") {
            let model = "battery@lithium".to_owned();
            let size = ship.size(&model);
            let [x, y, z] = thruster.at;
            let near = (0..7 * 6 * 7).map(|i| [x + i % 7 - 2, y + i / 49 - 2, z + i / 7 % 7 - 3]);
            let near = near.filter(|at| {
                let battery = Cells { at: *at, size };
                battery.touches(&thruster) && ship.rules.fits(&battery)
            });
            // High up, where nobody has to stand.
            let place = near.max_by_key(|at| at[1]).expect("a place for a battery");
            ship.rules.ask(0, &Ask::Attach { model, place }).unwrap();
        }
        let build = ship.build();
        game.sim.refit(build);
        wait(&mut game, 1.0);
        let live = {
            let rules = &game.ship.as_ref().unwrap().rules;
            let parts = rules.parts().filter(|(_, m, _)| m.part == "thruster");
            parts.count()
        };
        assert_eq!(live, 4);
        let sea = game.sim.sea.unwrap();
        let post = game.ship.as_ref().unwrap().helm().unwrap();
        let at = game.ride().unwrap().out(post) + Vec3::Y * 0.05;
        put(&mut game, 0, at);
        press(&mut game, 0, TAKE);
        (0..3).for_each(|_| press(&mut game, 0, HOP));
        wait(&mut game, 14.0);
        let ride = *game.ride().unwrap();
        let up = ride.turn * Vec3::Y;
        let thrusts: Vec<_> = {
            let rules = &game.ship.as_ref().unwrap().rules;
            let all = rules.parts().filter(|(_, m, _)| m.part == "thruster");
            all.map(|(id, ..)| rules.store().get(id, &THRUST)).collect()
        };
        println!("{} m high, up {up}, {thrusts:?}", ride.place.y - sea);
        assert!((ride.place.y - sea - 12.0).abs() < 2.0 && up.y > 0.98);
        // Ahead in the air, with both aboard.
        let from = ride.place;
        for _ in 0..600 {
            let to = game.ride().unwrap().turn * Vec3::NEG_Z;
            let mut all = [NONE; MOST];
            all[0].go = Vec2::new(to.x, -to.z);
            game.step(&all);
        }
        let ride = *game.ride().unwrap();
        let far = (ride.place - from).length();
        println!("{far} m ahead, {} m high", ride.place.y - sea);
        assert!(far > 10.0);
        (0..5).for_each(|_| press(&mut game, 0, DASH));
        wait(&mut game, 25.0);
        let ride = *game.ride().unwrap();
        println!("{} m over the sea after landing", ride.place.y - sea);
        assert!((ride.place.y - sea).abs() < 0.3 && ride.speed.y.abs() < 0.1);
        for i in 0..2 {
            let marble = game.marble(i).expect("both are there");
            assert!(marble.aboard.is_some(), "{i} fell off");
        }
    }

    #[test]
    fn who_goes_far_gets_a_view_and_shares_it() {
        let mut game = afloat(3, false);
        let mut views = Views::new(&game, 1.6);
        let ride = *game.ride().unwrap();
        let count = |game: &Game, views: &mut Views| {
            views.follow(game, 1.6, STEP);
            views.eyes.len()
        };
        assert_eq!(count(&game, &mut views), 1);
        let away = |far: f32| {
            let out = Vec3::new(1.0, 0.0, 0.3).normalize() * far;
            ride.place + out + Vec3::Y * 60.0
        };
        // Up in the air, so that no land is in the way.
        let set = |game: &mut Game, i: usize, far: f32| {
            let State::Rolling(id) = game.players[i].unwrap().state else {
                panic!("{i} is not there");
            };
            game.sim.put(id, away(far));
            game.step(&[NONE; MOST]);
        };
        set(&mut game, 0, 125.0);
        assert_eq!(count(&game, &mut views), 2);
        assert_eq!((views.of(&game, 0), views.of(&game, 1)), (0, 1));
        // Two that are near each other share one.
        set(&mut game, 1, 135.0);
        set(&mut game, 0, 125.0);
        assert_eq!(count(&game, &mut views), 2);
        assert_eq!(
            (views.of(&game, 0), views.of(&game, 1), views.of(&game, 2)),
            (0, 0, 1)
        );
        // On the way back there is no flicker at the border.
        set(&mut game, 0, 80.0);
        set(&mut game, 1, 80.0);
        assert_eq!(count(&game, &mut views), 2, "it is higher than that");
        go_aboard(&mut game, 0);
        go_aboard(&mut game, 1);
        assert_eq!(count(&game, &mut views), 1);
    }

    #[test]
    fn a_hull_of_steel_lies_deeper_than_one_of_wood() {
        let mut deep = [0.0; 2];
        for (deep, of) in deep.iter_mut().zip(["planks", "steel"]) {
            let mut game = afloat(1, true);
            let ship = game.ship.as_mut().unwrap();
            // The outer blocks of the floor, one for one.
            let floor: Vec<_> = (ship.rules.parts())
                .filter(|(_, m, c)| m.part == "hull" && c.at[1] <= 0)
                .map(|(id, _, c)| (id, c.at))
                .collect();
            let mut changed = 0;
            for (part, place) in floor {
                if ship.rules.ask(0, &Ask::Detach { part }).is_ok() {
                    let model = format!("hull@{of}");
                    ship.rules.ask(0, &Ask::Attach { model, place }).unwrap();
                    changed += 1;
                }
            }
            assert!(changed > 10, "{changed}");
            let build = ship.build();
            game.sim.refit(build);
            wait(&mut game, 8.0);
            let up = game.ride().unwrap().turn * Vec3::Y;
            assert!(up.y > 0.98, "{of}: {up}");
            *deep = game.sim.sea.unwrap() - game.ride().unwrap().place.y;
        }
        println!("wood {} m, steel {} m", deep[0], deep[1]);
        assert!(deep[1] > deep[0] + 0.05);
    }

    #[test]
    fn the_camera_keeps_its_place_with_menus_open() {
        let mut game = afloat(3, false);
        let mut views = Views::new(&game, 1.6);
        // One is low in the picture, where the menu will be.
        let low = game.ride().unwrap().place + Vec3::new(0.0, 2.0, 40.0);
        put(&mut game, 2, low);
        (0..240).for_each(|_| views.follow(&game, 1.6, STEP));
        press(&mut game, 1, MENU);
        assert!(game.players[1].unwrap().panel.is_some());
        let mut does = [NONE; MOST];
        for i in 0..900 {
            // One goes overboard, in all directions.
            does[0].go = Vec2::from_angle(i as f32 / 60.0);
            does[0].hop = i % 60 == 0;
            game.step(&does);
            views.follow(&game, 1.6, STEP);
            for eye in &views.eyes {
                let far = eye.place().distance(game.ride().unwrap().place);
                assert!(far < 400.0, "{far} m away in step {i}");
            }
        }
    }

    #[test]
    fn each_chassis_goes_its_own_way() {
        let mut game = afloat(4, true);
        for (i, name) in ["Wheel chassis", "Leg chassis", "Drone chassis"]
            .iter()
            .enumerate()
        {
            let rows = menu::rows(&game.ship.as_ref().unwrap().rules, i, Tab::Wear);
            let word = name.split(' ').next().unwrap();
            let row = rows.iter().find(|r| r.text.starts_with(word));
            let row = row.unwrap_or_else(|| panic!("no {name} in {rows:?}"));
            choose(&mut game, i, Tab::Wear, &row.text.clone());
            press(&mut game, i, MENU);
        }
        let base = |game: &Game, i: usize| game.players[i].unwrap().gait.base;
        let all = [Base::Wheels, Base::Legs, Base::Drone, Base::Ball];
        assert_eq!(std::array::from_fn(|i| base(&game, i)), all);
        // A drone rises, stays there, and comes down.
        let above = game.ride().unwrap().place + Vec3::Y * 9.0;
        put(&mut game, 2, above);
        wait(&mut game, 3.0);
        let deck = game.marble(2).unwrap().place.y;
        (0..3).for_each(|_| press(&mut game, 2, HOP));
        wait(&mut game, 5.0);
        let high = game.marble(2).unwrap().place.y - deck;
        assert!((high - 9.0).abs() < 1.5, "{high} m");
        (0..5).for_each(|_| press(&mut game, 2, DASH));
        wait(&mut game, 6.0);
        let low = game.marble(2).unwrap().place.y - deck;
        assert!(low < 1.0, "{low} m");
    }

    #[test]
    fn the_ship_sails_to_another_land_and_is_kept() {
        let mut game = afloat(1, false);
        let rules = &game.ship.as_ref().unwrap().rules;
        let name = rules.world.places["mountains"].name.clone();
        choose(&mut game, 0, Tab::Sail, &name);
        assert!(std::mem::take(&mut game.sails), "{:?}", game.notes[0]);
        let here = game.ship.as_ref().unwrap().rules.here();
        assert_eq!(here, "mountains");
        let site = Site::shore(1, crate::place::biomes(&here));
        game.roam(Arc::new(site));
        game.be_patient();
        wait(&mut game, 2.0);
        assert!(game.lodes.iter().any(|l| l.material == "coal"));
        assert!(game.lodes.iter().all(|l| l.material != "copper-ore"));
        // The same ship after it was saved.
        let text = game.ship.as_ref().unwrap().rules.save();
        let again = Ship::loaded(&text).unwrap();
        assert_eq!(again.rules.here(), "mountains");
        let parts = |s: &Ship| s.rules.parts().count();
        assert_eq!(parts(&again), parts(game.ship.as_ref().unwrap()));
    }
}
