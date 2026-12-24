//! The home ship in the world: what is solid of it, what floats, how it looks, and how those
//! aboard steer it. What it can do is up to [`atom_rules`].

use std::collections::{BTreeSet, HashMap};

use atom_rules::{
    game::{
        Ask, CELL, CHARGE, Game as Rules, LEFT, LIVE, Moves, RIGHT, RUNS, Robot, THRUST,
        TREADWHEEL, UP,
    },
    power::Cells,
    store::Id,
    tree::{Kind, Model},
};
use glam::{Quat, Vec2, Vec3};

use crate::sim::{Build, RADIUS, Ride, STEP, Thrust};

/// So much of the lift goes ahead at most.
const LEANS: f32 = 0.12;
/// A robot reaches a panel or a wheel this far from its shell, in metres.
const REACH: f32 = 0.7;
/// Metres per second in the rim of a wheel that is trodden as well as can be.
const TREAD: f32 = 4.0;
/// Turns per second of a propeller at full thrust, times a whole turn.
const WHIRL: f32 = 14.0;
/// Metres between places on the deck where robots can go.
const GRID: f32 = 0.25;
/// The part of a doorway's sides that is frame, in metres.
const FRAME: f32 = 0.15;
/// Under a bow this far from where it should go, as an angle, the ship goes backwards.
const BACK: f32 = 2.7;

/// Where a robot is attached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Post {
    Helm,
    Wheel(Id),
}

/// A box to draw, in the ship's own metres.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub middle: Vec3,
    pub half: Vec3,
    pub turn: Quat,
    pub color: [u8; 3],
    /// It shines by itself.
    pub glows: bool,
}

pub struct Ship {
    pub rules: Rules,
    /// Metres over the sea that it wants to be, if it flies.
    pub climb: Option<f32>,
    /// How far wheels and propellers have turned.
    turned: HashMap<Id, f32>,
    /// Boxes over the deck, by their middles and halves.
    furniture: Vec<(Vec3, Vec3)>,
    /// Boxes of the deck itself.
    floors: Vec<(Vec3, Vec3)>,
    /// Lowest and highest corner of the hull's lowest layer, which is the deck.
    deck: [Vec3; 2],
}

fn metres(cells: [i32; 3]) -> Vec3 {
    Vec3::from_array(cells.map(|v| v as f32 * CELL as f32))
}

/// Middle and half of the sides.
fn block(at: [i32; 3], size: [i32; 3]) -> (Vec3, Vec3) {
    let half = metres(size) / 2.0;
    (metres(at) + half, half)
}

fn color(text: &str) -> Option<[u8; 3]> {
    let number = u32::from_str_radix(text.strip_prefix('#')?, 16).ok()?;
    let [_, r, g, b] = number.to_be_bytes();
    Some([r, g, b])
}

/// As few boxes as is simple to find: marbles would feel the seams between many.
fn merged(mut cells: BTreeSet<[i32; 3]>) -> Vec<(Vec3, Vec3)> {
    let mut boxes = Vec::new();
    while let Some(&at) = cells.first() {
        let mut size = [1; 3];
        // The floor first along its length, then its width.
        for axis in [2, 0, 1] {
            loop {
                let mut next = size;
                next[axis] = 1;
                let mut from = at;
                from[axis] += size[axis];
                if !all(from, next).all(|c| cells.contains(&c)) {
                    break;
                }
                size[axis] += 1;
            }
        }
        all(at, size).for_each(|c| _ = cells.remove(&c));
        boxes.push(block(at, size));
    }
    boxes
}

fn all(at: [i32; 3], size: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    let [x, y, z] = [0, 1, 2].map(|a| at[a]..at[a] + size[a]);
    x.flat_map(move |x| {
        let z = z.clone();
        y.clone()
            .flat_map(move |y| z.clone().map(move |z| [x, y, z]))
    })
}

/// Two posts and what they carry. The way through is along its thinnest side.
fn frame((middle, half): (Vec3, Vec3)) -> [(Vec3, Vec3); 3] {
    let across = if half.x < half.z { Vec3::Z } else { Vec3::X };
    let thin = Vec3::ONE - across;
    let post = half * thin + across * FRAME / 2.0;
    let aside = across * (half.dot(across) - FRAME / 2.0);
    let beam = Vec3::new(half.x, FRAME / 2.0, half.z);
    let up = Vec3::Y * (half.y - FRAME / 2.0);
    [
        (middle - aside, post),
        (middle + aside, post),
        (middle + up, beam),
    ]
}

/// Metres from a place to a box.
fn far(place: Vec3, (middle, half): (Vec3, Vec3)) -> f32 {
    ((place - middle).abs() - half).max(Vec3::ZERO).length()
}

impl Default for Ship {
    fn default() -> Self {
        let mut ship = Self {
            rules: Rules::default(),
            climb: None,
            turned: HashMap::new(),
            furniture: Vec::new(),
            floors: Vec::new(),
            deck: [Vec3::ZERO; 2],
        };
        ship.measure();
        ship
    }
}

impl Ship {
    /// The ship of a game that was saved.
    pub fn loaded(text: &str) -> Result<Self, String> {
        let new = Rules::default();
        let mut rules = Rules::load(new.tree, new.world, text)?;
        // Who played is not here now.
        (0..crate::play::MOST).for_each(|i| rules.leave(i));
        let mut ship = Self {
            rules,
            ..Self::default()
        };
        crate::remote::take_all_in(&mut ship);
        ship.measure();
        Ok(ship)
    }

    fn measure(&mut self) {
        let floor: Vec<(Vec3, Vec3)> = (self.boxes())
            .filter(|(_, kind, _, (middle, half))| {
                // Of the floor, which is a block high.
                *kind == Kind::Hull && middle.y < CELL as f32 && half.y < CELL as f32
            })
            .map(|(.., place)| place)
            .collect();
        self.deck = [
            floor.iter().map(|(m, h)| m - h).fold(Vec3::MAX, Vec3::min),
            floor.iter().map(|(m, h)| m + h).fold(Vec3::MIN, Vec3::max),
        ];
        // It may lie under others.
        self.deck[1].y = CELL as f32;
        self.floors = floor;
    }

    /// Newtons that all thrusters have together.
    pub fn thrust(&self) -> f32 {
        let all = self.rules.parts().filter(|(_, model, _)| {
            let part = self.rules.tree.part(model);
            part.is_some_and(|p| p.kind == Kind::Thruster)
        });
        let each = all.filter_map(|(_, model, _)| self.rules.tree.number(&model, "thrust"));
        each.sum::<f64>() as f32
    }

    /// Newtons that they gave in the last step.
    fn lifts(&self) -> f32 {
        let all = self.rules.pushes().map(|p| p.push[1]);
        all.sum::<f64>() as f32
    }

    /// Up or down by so many metres, if it has thrusters. Gives false if it has none.
    pub fn go_up(&mut self, by: f32, ride: &Ride, sea: f32) -> bool {
        if self.thrust() == 0.0 {
            return false;
        }
        // One that comes down already does so to the end.
        if by < 0.0 && self.climb.is_none() {
            return true;
        }
        let now = self.climb.unwrap_or(ride.place.y - sea);
        let wish = (now + by).clamp(0.0, 60.0);
        self.climb = (wish > 0.5).then_some(wish);
        true
    }

    /// Let the thrusters hold the height that is wished for. True if it is in the air.
    pub fn hover(&mut self, ride: &Ride, sea: f32) -> bool {
        let over = ride.place.y - sea;
        let thrust = self.thrust();
        let up = match self.climb {
            Some(climb) if thrust > 0.0 => {
                let weight = self.rules.weight().mass as f32 * 9.81;
                // Some may lack power. The others work harder then.
                let asked = self.rules.store().get(self.rules.ship(), &UP);
                let asked = asked.unwrap_or(0.0) as f32 * thrust;
                let part = if asked > 0.05 * thrust {
                    self.lifts() / asked
                } else {
                    1.0
                };
                let thrust = thrust * part.clamp(0.1, 1.0);
                let pull =
                    1.0 + (0.6 * (climb - over).clamp(-4.0, 4.0) - 1.1 * ride.speed.y) / 9.81;
                (weight * pull / thrust).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        if (self
            .rules
            .store()
            .get(self.rules.ship(), &UP)
            .unwrap_or(0.0)
            - f64::from(up))
        .abs()
            > 1e-6
        {
            self.rules.lift(f64::from(up));
        }
        let flies = over > 0.3;
        self.rules
            .moves(if flies { Moves::Lifts } else { Moves::Lands });
        flies || up > 0.0
    }

    /// All parts: their numbers, kinds, names and boxes.
    fn boxes(&self) -> impl Iterator<Item = (Id, Kind, String, (Vec3, Vec3))> {
        self.rules.parts().filter_map(|(id, model, cells)| {
            let kind = self.rules.tree.part(&model)?.kind;
            Some((id, kind, model.part, block(cells.at, cells.size)))
        })
    }

    /// For the physics.
    pub fn build(&mut self) -> Build {
        let mut build = Build::default();
        let mut hull = BTreeSet::new();
        self.furniture.clear();
        self.measure();
        for (_, model, cells) in self.rules.parts() {
            let Some(part) = self.rules.tree.part(&model) else {
                continue;
            };
            let number = |name| self.rules.tree.number(&model, name).unwrap_or(0.0) as f32;
            let place = block(cells.at, cells.size);
            build.weights.push((place.0, place.1, number("weight")));
            if number("floats") > 0.0 {
                build.floats.push((place.0, place.1, number("floats")));
            }
            match part.kind {
                Kind::Hull if model.part == "doorway" => build.solid.extend(frame(place)),
                Kind::Hull => hull.extend(all(cells.at, cells.size)),
                // One rolls over wires, and into the wheel.
                Kind::Wire => {}
                _ if model.part == TREADWHEEL => self.furniture.push(place),
                _ => build.solid.push(place),
            }
        }
        build.solid.extend(merged(hull));
        let deck = self.deck[1].y;
        let over = build.solid.iter().filter(|(m, h)| m.y + h.y > deck + 0.1);
        self.furniture.extend(over);
        build
    }

    /// Is a place, in the ship's own metres, on it or not far over it?
    pub fn is_over(&self, place: Vec3) -> bool {
        let [low, high] = self.deck;
        let inside = place.cmpge(low) & place.cmple(high + Vec3::Y * 4.0);
        inside.all()
    }

    /// Corners of the deck, in its own metres.
    pub fn corners(&self) -> [Vec3; 4] {
        let [low, high] = self.deck;
        [
            [low.x, low.z],
            [high.x, low.z],
            [low.x, high.z],
            [high.x, high.z],
        ]
        .map(|[x, z]| Vec3::new(x, high.y, z))
    }

    /// Places on the deck where a robot fits, from the bow on, row by row. Only those that can
    /// be reached from most others.
    pub(crate) fn free(&self) -> Vec<Vec3> {
        let [low, high] = self.deck;
        let y = high.y + RADIUS;
        let inner = RADIUS + 0.1;
        let steps = |low: f32, high: f32| {
            let count = ((high - low - 2.0 * inner) / GRID).max(0.0) as i32;
            (0..=count).map(move |i| low + inner + GRID * i as f32)
        };
        let mut left: Vec<Vec3> = steps(low.z, high.z)
            .flat_map(|z| steps(low.x, high.x).map(move |x| Vec3::new(x, y, z)))
            .filter(|p| self.furniture.iter().all(|b| far(*p, *b) > RADIUS + 0.02))
            .filter(|p| {
                let under = |(m, h): &(Vec3, Vec3)| ((*p - *m).abs() - *h).cmple(Vec3::ZERO);
                self.floors.iter().map(under).any(|u| u.x && u.z)
            })
            .collect();
        let mut most = Vec::new();
        while let Some(first) = left.pop() {
            let mut group = vec![first];
            let mut done = 0;
            while let Some(at) = group.get(done).copied() {
                let near = |p: &Vec3| p.distance(at) < 1.5 * GRID;
                group.extend(left.iter().copied().filter(near));
                left.retain(|p| !near(p));
                done += 1;
            }
            if group.len() > most.len() {
                most = group;
            }
        }
        most.sort_by(|a, b| a.z.total_cmp(&b.z).then(a.x.total_cmp(&b.x)));
        most
    }

    /// Where on the deck there is room for a robot beside others: from the stern on, so that the
    /// way out of the cabin stays free, and not where one steers.
    pub fn room(&self, others: &[Vec3]) -> Option<Vec3> {
        let level = |v: Vec3| Vec2::new(v.x, v.z);
        let apart = |p: Vec3| {
            let others = others.iter().map(|o| level(*o).distance(level(p)));
            others.fold(f32::MAX, f32::min)
        };
        let mut free = self.free().into_iter();
        let helm = self.helm().unwrap_or(Vec3::MAX);
        free.rfind(|p| apart(*p) > 2.1 * RADIUS && p.distance(helm) > 2.1 * RADIUS)
    }

    /// Where to roll now, to get from a place on the deck to another, around what is there.
    pub fn way(&self, from: Vec3, to: Vec3) -> Vec3 {
        let free = self.free();
        let nearest = |p: Vec3| {
            let near = free.iter().enumerate();
            near.min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p)))
        };
        let (Some((start, _)), Some((end, _))) = (nearest(from), nearest(to)) else {
            return to;
        };
        // From the end, so that each place knows the next one.
        let mut next: Vec<Option<usize>> = vec![None; free.len()];
        next[end] = Some(end);
        let mut edge = vec![end];
        while !edge.is_empty() && next[start].is_none() {
            let mut further = Vec::new();
            for at in edge {
                for (i, p) in free.iter().enumerate() {
                    if next[i].is_none() && p.distance(free[at]) < 1.5 * GRID {
                        next[i] = Some(at);
                        further.push(i);
                    }
                }
            }
            edge = further;
        }
        // A little ahead, so that it does not crawl.
        let mut at = start;
        for _ in 0..2 {
            at = next[at].unwrap_or(at);
        }
        if at == end { to } else { free[at] }
    }

    /// Attach a player's robot to what is near it, at a place in the ship's own metres. Gives
    /// where it then stays.
    pub fn attach(&mut self, player: usize, place: Vec3) -> Option<(Post, Vec3)> {
        for (id, kind, middle) in self.near(place) {
            let (ask, post, spot) = match kind {
                Kind::Panel => (Ask::TakeHelm { panel: id }, Post::Helm, place),
                _ => (Ask::TakeWheel { wheel: id }, Post::Wheel(id), middle),
            };
            if self.rules.ask(player, &ask).is_ok() {
                return Some((post, spot));
            }
        }
        None
    }

    pub fn let_go(&mut self, player: usize) {
        // Refused if it is free already, which is as well.
        _ = self.rules.ask(player, &Ask::LetGo);
    }

    /// Would a robot at this place attach to the panel?
    pub fn reaches_helm(&self, place: Vec3) -> bool {
        self.near(place).first().is_some_and(|n| n.1 == Kind::Panel)
    }

    /// What a robot can attach to from a place, nearest first: with its middle.
    fn near(&self, place: Vec3) -> Vec<(Id, Kind, Vec3)> {
        let mut near: Vec<_> = (self.boxes())
            .filter(|(_, kind, name, _)| *kind == Kind::Panel || name == TREADWHEEL)
            .map(|(id, kind, _, at)| (far(place, at), (id, kind, at.0)))
            .filter(|(far, _)| *far < RADIUS + REACH)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().map(|(_, what)| what).collect()
    }

    /// Where a robot can take the helm, for bots.
    pub fn helm(&self) -> Option<Vec3> {
        let (.., panel) = self.boxes().find(|(_, kind, ..)| *kind == Kind::Panel)?;
        let free = self.free().into_iter();
        let near = free.min_by(|a, b| far(*a, panel).total_cmp(&far(*b, panel)))?;
        (far(near, panel) < RADIUS + REACH).then_some(near)
    }

    /// Go where the stick points in the world: `go` is right and ahead. The propellers turn the
    /// bow there. Straight back is backwards.
    pub fn steer(&mut self, player: usize, go: Vec2, ride: &Ride) {
        let much = go.length().min(1.0);
        let wish = ride.turn.inverse() * Vec3::new(go.x, 0.0, -go.y);
        let off = wish.x.atan2(-wish.z);
        let (ahead, off) = if much < 0.1 {
            (0.0, 0.0)
        } else if off.abs() > BACK {
            // The stern goes there instead.
            (-much, off - off.signum() * std::f32::consts::PI)
        } else {
            (much * off.cos().max(0.0), off)
        };
        // Turning to the right is less than 0 around the axis up.
        let turn = match much < 0.1 {
            true => 0.0,
            false => (1.5 * off + 2.5 * ride.spin.y).clamp(-1.0, 1.0),
        };
        let most = (ahead.abs() + turn.abs()).max(1.0);
        let [left, right] = [ahead + turn, ahead - turn].map(|v| f64::from(v / most));
        let up = self.rules.store().get(self.rules.ship(), &UP);
        let ask = Ask::Steer {
            left,
            right,
            up: up.unwrap_or(0.0),
        };
        _ = self.rules.ask(player, &ask);
    }

    /// Roll in a wheel, as well as 0 to 1.
    pub fn tread(&mut self, wheel: Id, much: f32) {
        self.rules.drive(wheel, f64::from(much));
        *self.turned.entry(wheel).or_default() += much * TREAD * STEP / RADIUS;
    }

    /// Let a step pass. Gives the pushes on the ship.
    pub fn step(&mut self, flies: bool) -> Vec<Thrust> {
        self.weather();
        self.rules.step();
        // Nobody follows the changes yet, and they would pile up.
        self.rules.take_changes();
        let thrusts: Vec<(Id, f64, f64)> = (self.rules.parts())
            .filter_map(|(id, model, _)| {
                let thrust = self.rules.store().get(id, &THRUST)?;
                Some((id, thrust, self.rules.tree.number(&model, "thrust")?))
            })
            .collect();
        for (id, thrust, most) in thrusts {
            *self.turned.entry(id).or_default() += (thrust / most) as f32 * WHIRL * STEP;
        }
        let vec = |v: [f64; 3]| Vec3::from_array(v.map(|v| v as f32));
        let middle = vec(self.rules.weight().middle);
        // In the air the thrusters lean to where the helm points.
        let helm = |p| self.rules.store().get(self.rules.ship(), &p).unwrap_or(0.0) as f32;
        let ahead = match flies {
            true => Vec3::NEG_Z * LEANS * (helm(LEFT) + helm(RIGHT)) / 2.0,
            false => Vec3::ZERO,
        };
        let pushes = self.rules.pushes();
        pushes
            .map(|p| Thrust {
                // The stabilisers share the load, so that it does not tip over.
                place: if p.push[1] == 0.0 {
                    vec(p.place)
                } else {
                    middle
                },
                push: vec(p.push) + ahead * p.push[1] as f32,
                // Thrusters push air down, and propellers water back.
                in_water: p.push[1] == 0.0 && !flies,
            })
            .collect()
    }

    /// There is always some wind and sun.
    fn weather(&mut self) {
        let still: Vec<(Id, f64)> = (self.rules.parts())
            .filter(|(id, _, _)| self.rules.store().get(*id, &RUNS).is_none())
            .filter_map(|(id, model, _)| match model.part.as_str() {
                "wind-generator" => Some((id, 0.6)),
                "solar-panel" => Some((id, 0.9)),
                _ => None,
            })
            .collect();
        still
            .into_iter()
            .for_each(|(id, much)| _ = self.rules.drive(id, much));
    }

    /// Is this place, its own, not in anything solid? For a robot with its middle there.
    pub fn touches(cells: &Cells, place: Vec3) -> bool {
        far(place, block(cells.at, cells.size)) < 0.9 * RADIUS
    }

    /// Heights at which a part would hold on over or under a cell, from the deck up and then
    /// down. For taking off, those of the parts that are there.
    pub fn levels(&self, model: Option<&str>, [x, z]: [i32; 2]) -> Vec<i32> {
        let mut levels: Vec<i32> = match model {
            Some(model) => {
                let size = self.size(model);
                let at = |y| Cells {
                    at: [x, y, z],
                    size,
                };
                (-8..16).filter(|y| self.rules.fits(&at(*y))).collect()
            }
            None => (-8..24)
                .filter(|y| self.part_at([x, *y, z]).is_some())
                .collect(),
        };
        levels.sort_by_key(|y| if *y > 0 { *y } else { 100 - *y });
        if model.is_none() {
            // What lies on top first, and a part only once.
            levels.sort_by_key(|y| -*y);
            levels.dedup_by_key(|y| self.part_at([x, *y, z]));
        }
        levels
    }

    pub fn size(&self, model: &str) -> [i32; 3] {
        let part = self.rules.tree.part(&Model::read(model));
        part.map_or([1; 3], |p| p.size)
    }

    pub fn part_at(&self, cell: [i32; 3]) -> Option<Id> {
        let one = Cells {
            at: cell,
            size: [1; 3],
        };
        let mut parts = self.rules.parts();
        parts.find(|(_, _, c)| c.overlaps(&one)).map(|(id, ..)| id)
    }

    /// The box of a part, in its own metres.
    pub fn box_of(&self, part: Id) -> Option<(Vec3, Vec3)> {
        self.boxes().find(|(id, ..)| *id == part).map(|(.., b)| b)
    }

    pub fn box_for(&self, model: &str, at: [i32; 3]) -> (Vec3, Vec3) {
        block(at, self.size(model))
    }

    /// The color of a material.
    pub fn color(&self, material: &str) -> [u8; 3] {
        let look = self.rules.world.materials.get(material);
        look.and_then(|m| color(&m.colour)).unwrap_or([150; 3])
    }

    /// What is in its batteries, 0 to 1.
    pub fn charge(&self) -> f32 {
        let (mut charge, mut room) = (0.0, 0.0);
        for (id, model, _) in self.rules.parts() {
            if let Some(joules) = self.rules.store().get(id, &CHARGE) {
                charge += joules;
                room += self.rules.tree.number(&model, "capacity").unwrap_or(0.0);
            }
        }
        if room > 0.0 {
            (charge / room) as f32
        } else {
            0.0
        }
    }

    /// Is a player's robot attached to anything? For checks.
    pub fn is_attached(&self, player: usize) -> bool {
        let robot = self.rules.robot(player);
        let state = robot.map(|id| self.rules.store().state::<Robot>(id));
        matches!(state, Some(Robot::Steering | Robot::Treading))
    }

    /// All of it, as boxes. Parts without power are dark, and wires with power glow.
    pub fn looks(&self) -> Vec<Look> {
        let mut looks = Vec::new();
        for (id, model, cells) in self.rules.parts() {
            let Some(part) = self.rules.tree.part(&model) else {
                continue;
            };
            let place = block(cells.at, cells.size);
            let (middle, half) = place;
            let live = self.rules.store().get(id, &LIVE).unwrap_or(false);
            let turned = self.turned.get(&id).copied().unwrap_or(0.0);
            let material = model.of.as_ref().map(|of| &self.rules.world.materials[of]);
            let own = material.and_then(|m| color(&m.colour));
            let wood = color(&self.rules.world.materials["planks"].colour).unwrap_or([180; 3]);
            let shade = |c: [u8; 3], by: f32| c.map(|v| (f32::from(v) * by).min(255.0) as u8);
            let powered = |c| shade(c, if live { 1.0 } else { 0.4 });
            let mut add = |(middle, half): (Vec3, Vec3), color, glows| {
                looks.push(Look {
                    middle,
                    half,
                    turn: Quat::IDENTITY,
                    color,
                    glows,
                });
            };
            match part.kind {
                Kind::Hull if model.part == "doorway" => {
                    let boxes = frame(place).into_iter();
                    boxes.for_each(|b| add(b, shade(wood, 0.7), false));
                }
                Kind::Hull => {
                    // So that one can tell the blocks apart.
                    let odd = cells.at[0].div_euclid(2) + cells.at[1] + cells.at[2].div_euclid(2);
                    let by = if odd.rem_euclid(2) == 0 { 1.0 } else { 0.88 };
                    add(place, shade(own.unwrap_or(wood), by), false);
                }
                Kind::Wire => {
                    // Thin along its longest side, and on the floor if it lies on one.
                    let longest = half.max_element();
                    let thin = Vec3::from_array(
                        half.to_array().map(|v| if v == longest { v } else { 0.05 }),
                    );
                    let at = middle - Vec3::Y * (half.y - thin.y);
                    let color = own.unwrap_or([208, 122, 69]);
                    add(
                        (at, thin),
                        if live {
                            [255, 196, 92]
                        } else {
                            shade(color, 0.5)
                        },
                        live,
                    );
                }
                Kind::Panel => {
                    let foot = Vec3::new(half.x * 0.5, half.y * 0.7, half.z * 0.5);
                    add(
                        (middle - Vec3::Y * (half.y - foot.y), foot),
                        [96, 102, 116],
                        false,
                    );
                    let top = Vec3::new(half.x, half.y * 0.3, half.z);
                    let at = middle + Vec3::Y * (half.y - top.y);
                    add((at, top), [70, 76, 92], false);
                    let lamp = Vec3::new(half.x * 0.8, 0.03, half.z * 0.6);
                    let color = if live { [110, 232, 214] } else { [30, 40, 44] };
                    add((at + Vec3::Y * (top.y + 0.02), lamp), color, live);
                }
                Kind::Propeller => {
                    let gold = own.unwrap_or([190, 140, 70]);
                    add((middle, Vec3::new(0.1, 0.1, half.z)), [70, 74, 84], false);
                    let turn = Quat::from_rotation_z(turned);
                    for i in 0..3 {
                        let turn =
                            turn * Quat::from_rotation_z(i as f32 * std::f32::consts::TAU / 3.0);
                        let long = half.x * 0.5;
                        looks.push(Look {
                            middle: middle + turn * (Vec3::X * long),
                            half: Vec3::new(long * 0.95, 0.13, 0.04),
                            turn: turn * Quat::from_rotation_x(0.5),
                            color: gold,
                            glows: false,
                        });
                    }
                }
                _ if model.part == TREADWHEEL => {
                    // Boards around the axis, which is along z.
                    const BOARDS: usize = 14;
                    for i in 0..BOARDS {
                        let angle = turned + i as f32 / BOARDS as f32 * std::f32::consts::TAU;
                        let turn = Quat::from_rotation_z(angle);
                        looks.push(Look {
                            middle: middle + turn * (Vec3::X * (half.x - 0.04)),
                            half: Vec3::new(0.035, 0.12, half.z),
                            turn,
                            color: shade(wood, if i % 2 == 0 { 0.62 } else { 0.8 }),
                            glows: false,
                        });
                    }
                }
                Kind::Battery => {
                    add(place, powered(own.unwrap_or([208, 122, 69])), false);
                    let full = self.charge();
                    let high = (half.y * 0.8 * full).max(0.02);
                    let bar = Vec3::new(half.x + 0.02, high, half.z * 0.3);
                    let at = middle - Vec3::Y * (half.y * 0.8 - high);
                    let color = if full > 0.2 {
                        [112, 226, 112]
                    } else {
                        [236, 84, 62]
                    };
                    add((at, bar), color, true);
                }
                Kind::Engine => {
                    add(
                        (middle, half * Vec3::new(1.0, 0.8, 1.0)),
                        powered([120, 128, 146]),
                        false,
                    );
                    let cap = Vec3::new(half.x * 0.6, half.y, half.z * 0.6);
                    add((middle, cap), powered([172, 82, 62]), false);
                }
                Kind::Thruster => {
                    let rim = [120, 128, 146];
                    for sign in [-1.0, 1.0] {
                        let x = Vec3::X * sign * (half.x - 0.08);
                        let z = Vec3::Z * sign * (half.z - 0.08);
                        add(
                            (middle + x, Vec3::new(0.08, half.y * 0.6, half.z)),
                            powered(rim),
                            false,
                        );
                        add(
                            (middle + z, Vec3::new(half.x, half.y * 0.6, 0.08)),
                            powered(rim),
                            false,
                        );
                    }
                    let turn = Quat::from_rotation_y(turned * 2.0);
                    for i in 0..2 {
                        looks.push(Look {
                            middle,
                            half: Vec3::new(half.x * 0.85, 0.03, 0.1),
                            turn: turn
                                * Quat::from_rotation_y(i as f32 * std::f32::consts::FRAC_PI_2),
                            color: [212, 220, 232],
                            glows: false,
                        });
                    }
                }
                Kind::Station => add(place, shade(wood, 0.62), false),
                _ => add(place, powered([150, 156, 170]), false),
            }
        }
        looks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_floor_is_one_box() {
        let mut ship = Ship::default();
        let build = ship.build();
        let floor = Vec3::new(3.0, 0.25, 4.0);
        assert!(build.solid.iter().any(|(_, half)| *half == floor));
        let whole: f32 = build.floats.iter().map(|(.., lift)| lift).sum();
        let weight: f32 = build.weights.iter().map(|(.., weight)| weight).sum();
        assert!(whole > 3.0 * weight, "{whole} {weight}");
    }

    #[test]
    fn there_is_room_for_six() {
        let mut ship = Ship::default();
        ship.build();
        let mut taken = Vec::new();
        for _ in 0..6 {
            taken.push(ship.room(&taken).expect("there is room"));
        }
        // From the cabin out to the panel, and to all other places.
        let free = ship.free();
        let bow = free[0];
        let ends = free.iter().copied().chain(ship.helm());
        for end in ends {
            let mut at = bow;
            for _ in 0..200 {
                if at.distance(end) < 0.3 {
                    break;
                }
                at = ship.way(at, end);
            }
            assert!(at.distance(end) < 0.3, "no way to {end}");
        }
        let helm = ship.helm().unwrap();
        assert_eq!(ship.rules.join(0), ship.rules.robot(0).unwrap());
        assert_eq!(ship.attach(0, helm).unwrap().0, Post::Helm);
    }
}
