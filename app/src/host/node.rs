//! What scripts do with a node, such as `me.set` and `me.dig`.

use std::{cmp::Ordering, collections::BTreeMap};

use koto::{
    derive::*,
    prelude::*,
    runtime::{Result as Koto, charge},
};

use super::{
    MOST_CLIPS, MOST_WATCHES, Shared,
    calls::{fire, louder},
    convert::{
        Options, from_koto, node, place_of, place_or_way, shape, shape_and, text, three, to_koto,
        values,
    },
};
use lohko_terrain::spots::Spot;

use crate::{
    blocks::States,
    cells::{MOST_CELLS, Shape, TOO_MANY, Work},
    clips::Playing,
    components::{self, Owner},
    input::{self},
    land::{self},
    models::{Look, VOXELS},
    outside::Wish,
    physics::Push,
    place::Frame,
    tree::{self, Id},
    value::Value,
};

#[derive(Clone, KotoCopy, KotoType)]
#[koto(type_name = "Node")]
pub(super) struct Node {
    pub id: Id,
    world: Shared,
}

impl Node {
    pub fn value(world: &Shared, id: Id) -> KValue {
        let world = world.clone();
        KObject::from(Self { id, world }).into()
    }

    fn maybe(&self, id: Option<Id>) -> KValue {
        id.map_or(KValue::Null, |id| Self::value(&self.world, id))
    }

    fn frame(&self) -> Koto<Frame> {
        let world = self.world.borrow();
        if !world.tree.has(self.id) {
            return runtime_error!("the node is gone");
        }
        let own = world.frame(self.id);
        Ok(match world.ground() {
            Some(ground) => own.within(&ground),
            None => own,
        })
    }
}

#[koto_impl]
impl Node {
    #[koto_method]
    fn get(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        let world = self.world.borrow();
        let Some(values) = world.tree.values(self.id) else {
            return runtime_error!("the node is gone");
        };
        let owner = components::owner(name)?;
        let name = match owner {
            Owner::Engine(property) => property.name,
            Owner::App => name,
        };
        if let Some(value) = values.get(name) {
            charge(value.size())?;
            return Ok(to_koto(&self.world, value));
        }
        if name == "body.mass"
            && let Some(mass) = world.masses.get(&self.id)
        {
            return Ok((*mass).into());
        }
        if let Some(other) = args.get(1) {
            return Ok(other.clone());
        }
        let first = match owner {
            Owner::Engine(property) => property.first(),
            _ => None,
        };
        Ok(first.map_or(KValue::Null, |v| to_koto(&self.world, &v)))
    }

    /// All properties of one of the app's own components, by what follows the dot: `me.all 'item'`.
    #[koto_method]
    fn all(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the first part of a name")?;
        let start = format!("{}.", name.trim_end_matches('.'));
        let world = self.world.borrow();
        if !world.tree.has(self.id) {
            return runtime_error!("the node is gone");
        }
        let all = KMap::new();
        let own = world.tree.properties(self.id);
        for (name, value) in own.filter_map(|(n, v)| Some((n.strip_prefix(&start)?, v))) {
            charge(1 + value.size())?;
            all.insert(name, to_koto(&self.world, value));
        }
        Ok(all.into())
    }

    #[koto_method]
    fn set(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        let Some(value) = args.get(1) else {
            return runtime_error!("a value for `{name}` was expected");
        };
        let value = from_koto(value)?;
        self.world.borrow_mut().change(self.id, name, value)?;
        Ok(KValue::Null)
    }

    #[koto_method]
    fn add(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        let Some(KValue::Number(by)) = args.get(1) else {
            return runtime_error!("a number to add to `{name}` was expected");
        };
        let sum = match self.get(&args[..1])? {
            KValue::Null => *by,
            KValue::Number(old) => old + *by,
            other => {
                let kind = other.type_as_string();
                return runtime_error!("`{name}` is {kind}, not a number");
            }
        };
        let value = from_koto(&KValue::Number(sum))?;
        self.world.borrow_mut().set(self.id, name, value)?;
        Ok(KValue::Null)
    }

    #[koto_method]
    fn make(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a kind")?;
        let values = values(args, 1)?;
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let kinds = world.kinds.clone();
        let Some(kind) = kinds.get(name) else {
            return runtime_error!("there is no nodes/{name}.toml");
        };
        if world.tree.depth(self.id) + kind.height() > tree::DEEPEST {
            let most = tree::DEEPEST;
            return runtime_error!("there can be {most} nodes below each other, not more");
        }
        let mark = world.tree.mark();
        let made = world.make_with(self.id, kind, values);
        if made.is_err() {
            // A script can catch this, and must not find one that is half made.
            world.tree.undo(mark);
        }
        drop(world);
        Ok(Self::value(&self.world, made?))
    }

    #[koto_method]
    fn remove(&self) -> Koto<KValue> {
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        if world.tree.up(self.id).is_none() {
            return runtime_error!("the root of an app stays");
        }
        world.tree.remove(self.id);
        Ok(KValue::Null)
    }

    /// It stays where it is in the world.
    #[koto_method]
    fn move_to(&self, args: &[KValue]) -> Koto<KValue> {
        let up = node(args, 0)?;
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        world.may(up)?;
        if world.tree.get(self.id, "model.part").is_some() {
            return runtime_error!("a part stays in its model");
        }
        let own = world.frame(self.id).within(&world.frame(up));
        let tree = &mut world.tree;
        let fits = own.at.iter().chain([&own.scale]).all(|n| n.is_finite());
        if !fits || !(1e-6..=1e6).contains(&own.scale) {
            return runtime_error!("the node would be too far, too large or too small there");
        }
        if land::is_land(tree, self.id) && (own.angles() != [0.0; 3] || own.scale != 1.0) {
            return runtime_error!("a node with `terrain` can't be turned or scaled there");
        }
        if tree.depth(up) + tree.height(self.id) > tree::DEEPEST {
            let most = tree::DEEPEST;
            return runtime_error!("there can be {most} nodes below each other, not more");
        }
        if !tree.move_to(self.id, up) {
            return runtime_error!("a node can't be moved below itself, and the root stays");
        }
        tree.set(self.id, "node.place", Some(own.at.into()));
        tree.set(self.id, "node.turn", Some(own.angles().into()));
        tree.set(self.id, "node.scale", Some(Value::Float(own.scale)));
        Ok(KValue::Null)
    }

    #[koto_method]
    fn find(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "a name")?;
        let found = self.world.borrow().tree.find(self.id, name);
        Ok(self.maybe(found))
    }

    #[koto_method]
    fn up(&self) -> KValue {
        let up = self.world.borrow().tree.up(self.id);
        self.maybe(up)
    }

    #[koto_method]
    fn down(&self) -> KValue {
        let down = self.world.borrow().tree.down(self.id).to_vec();
        let all: Vec<_> = down.iter().map(|d| Self::value(&self.world, *d)).collect();
        KValue::Tuple(all.into())
    }

    #[koto_method]
    fn root(&self) -> KValue {
        let world = self.world.borrow();
        let root = world.world_of(self.id).or_else(|| world.tree.root());
        drop(world);
        self.maybe(root)
    }

    #[koto_method]
    fn place(&self) -> Koto<KValue> {
        Ok(three(self.frame()?.at))
    }

    #[koto_method]
    fn ahead(&self) -> Koto<KValue> {
        Ok(three(self.frame()?.ahead()))
    }

    /// How it is turned in the world, as `node.turn` is on the node above it.
    #[koto_method]
    fn turn(&self) -> Koto<KValue> {
        Ok(three(self.frame()?.angles()))
    }

    /// A place in the node, as a place in the world. With `{way: true}` a direction, which only
    /// turns.
    #[koto_method]
    fn to_world(&self, args: &[KValue]) -> Koto<KValue> {
        let (at, way) = place_or_way(args)?;
        let frame = self.frame()?;
        Ok(three(if way { frame.way(at) } else { frame.put(at) }))
    }

    /// A place in the world, as a place in the node. The other way round.
    #[koto_method]
    #[allow(clippy::wrong_self_convention)]
    fn from_world(&self, args: &[KValue]) -> Koto<KValue> {
        let (at, way) = place_or_way(args)?;
        let frame = self.frame()?;
        let found = if way {
            frame.way_seen(at)
        } else {
            frame.seen(at)
        };
        Ok(three(found))
    }

    /// Turns it towards a node or a place, at most so many degrees. Gives how many are left.
    #[koto_method]
    fn aim(&self, args: &[KValue]) -> Koto<KValue> {
        let to = match args.first() {
            Some(KValue::Object(_)) => {
                let to = node(args, 0)?;
                let world = self.world.borrow();
                if !world.tree.has(to) {
                    return runtime_error!("the node is gone");
                }
                world.frame(to).at
            }
            Some(other) => match from_koto(other)?.three() {
                Some(at) => self.world.borrow().ground().map_or(at, |g| g.put(at)),
                None => return runtime_error!("a node or a place was expected"),
            },
            None => return runtime_error!("a node or a place was expected"),
        };
        let mut options = Options::read(args, 1)?;
        let axes = match options.text("axis")?.as_deref() {
            None => [true, true],
            Some("x") => [true, false],
            Some("y") => [false, true],
            Some(other) => {
                return runtime_error!("`axis` is x, for up and down, or y, not {other}");
            }
        };
        let most = options.number("most", f64::INFINITY)?;
        options.end()?;
        if most < 0.0 {
            return runtime_error!("`most` can't be less than 0");
        }
        let left = self.world.borrow_mut().aim(self.id, to, axes, most)?;
        Ok(left.into())
    }

    /// Plays a clip of the node's model.
    #[koto_method]
    fn play(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a clip")?;
        let mut options = Options::read(args, 1)?;
        let speed = options.number("speed", 1.0)?;
        let blend = options.number("blend", 0.0)?;
        let looped = options.flag("repeat")?;
        options.end()?;
        if speed == 0.0 || speed.abs() > 1000.0 || !(0.0..=600.0).contains(&blend) {
            return runtime_error!("`speed` can't be 0 or over 1000, and `blend` is 0 to 600");
        }
        let mut world = self.world.borrow_mut();
        let by = world.may(self.id)?.actor;
        let Some(made) = world.made(self.id) else {
            return runtime_error!("{} has no model with clips", world.called(self.id));
        };
        if !made.clips.contains_key(name) {
            return runtime_error!("its model has no clip `{name}`");
        }
        let mut playing = Playing::all(world.tree.get(self.id, "model.clips"));
        playing.retain(|p| p.name != name);
        if playing.len() == MOST_CLIPS {
            playing.remove(0);
        }
        playing.push(Playing {
            name: name.to_owned(),
            by,
            since: world.now as i64,
            speed,
            looped,
            blend,
            stop: None,
            ended: false,
        });
        world.clips(self.id, &playing);
        Ok(KValue::Null)
    }

    /// Takes a clip away, at once or in `blend` seconds.
    #[koto_method]
    fn stop(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a clip")?;
        let mut options = Options::read(args, 1)?;
        let blend = options.number("blend", 0.0)?;
        options.end()?;
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let now = world.now as i64;
        let mut playing = Playing::all(world.tree.get(self.id, "model.clips"));
        if blend > 0.0 {
            let one = playing
                .iter_mut()
                .filter(|p| p.name == name && p.stop.is_none());
            one.for_each(|p| p.stop = Some((now, blend)));
        } else {
            playing.retain(|p| p.name != name);
        }
        world.clips(self.id, &playing);
        Ok(KValue::Null)
    }

    /// Pushes its body during this step, in newtons as the world sees it.
    #[koto_method]
    fn push(&self, args: &[KValue]) -> Koto<KValue> {
        self.pushes(args, Push::Force)
    }

    /// Pushes its body at once, in newton seconds.
    #[koto_method]
    fn kick(&self, args: &[KValue]) -> Koto<KValue> {
        self.pushes(args, Push::Kick)
    }

    /// Turns its body during this step, in newton metres around the axes of the world.
    #[koto_method]
    fn twist(&self, args: &[KValue]) -> Koto<KValue> {
        self.pushes(args, Push::Twist)
    }

    /// Puts a block where a place is, or takes the one there away with `empty`.
    #[koto_method]
    fn put(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let block = text(args, 1, "the id of a block")?;
        let states = values(args, 2)?;
        self.world.borrow_mut().put(self.id, at, block, &states)?;
        Ok(KValue::Null)
    }

    /// The block at a place: its id as `is`, and its states.
    #[koto_method]
    fn block(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let world = self.world.borrow();
        let found = world.block_at(self.id, at)?;
        let seen = |(number, (_, at))| world.blocks.seen_at(number, at);
        let (id, states) = world.blocks.named(found.map_or(0, seen));
        let all = KMap::with_capacity(states.len() + 1);
        all.insert("is", id);
        for (name, value) in &states {
            all.insert(name.as_str(), to_koto(&self.world, value));
        }
        Ok(all.into())
    }

    /// The material at a place, of a block or of the land, or null if nothing is there.
    #[koto_method]
    fn cell(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let world = self.world.borrow();
        charge(world.asks_in(self.id, at, at))?;
        let found = world.material_at(self.id, at)?;
        Ok(found.map_or(KValue::Null, |name| name.as_str().into()))
    }

    /// How many people live at a place of the land, 0 to 1: nearly 0 in the open country, and most in
    /// the middle of a city. Null without land.
    #[koto_method]
    fn people(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let world = self.world.borrow();
        charge(world.asks_in(self.id, at, at))?;
        let many = world.land(self.id, |lay, _| lay.people(at));
        Ok(many.map_or(KValue::Null, Into::into))
    }

    /// How high the land is at or under a place, in metres from the node, or over it if the place is in the
    /// ground. What was dug or built there is not in it, and it is right to about half a metre. Null without land.
    #[koto_method]
    fn ground(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let world = self.world.borrow();
        charge(world.asks_in(self.id, at, at))?;
        let high = world.land(self.id, |lay, _| lay.ground(at));
        Ok(high.map_or(KValue::Null, Into::into))
    }

    /// What the climate of the land is at a place: `degrees` there at noon, less the higher it is,
    /// `moisture`, 0 to 1, and the `biome` by its key, such as `forest`. Null without land.
    #[koto_method]
    fn climate(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let world = self.world.borrow();
        charge(world.asks_in(self.id, at, at))?;
        let found = world.land(self.id, |lay, _| lay.climate(at));
        let Some((degrees, moisture, biome)) = found else {
            return Ok(KValue::Null);
        };
        let fields = [
            ("degrees", Value::Float(degrees)),
            ("moisture", Value::Float(moisture)),
            ("biome", Value::Text(biome.into())),
        ];
        let all = Value::Map(fields.map(|(k, v)| (k.to_owned(), v)).into());
        drop(world);
        Ok(to_koto(&self.world, &all))
    }

    /// Where things can stand in the towns of the land, within so many metres of a place, the nearest
    /// first: `me.spots at, 40`. Each is a map with `id`, `kind`, `by`, `at`, `turn`, `size`, `storey` and `room`,
    /// which all spots of one room share and which is empty outside.
    #[koto_method]
    fn spots(&self, args: &[KValue]) -> Koto<KValue> {
        let at = place_of(args.first())?;
        let within = match args.get(1) {
            Some(KValue::Number(n)) if (0.0..=land::MOST_AROUND).contains(&f64::from(n)) => {
                f64::from(n)
            }
            _ => {
                let most = land::MOST_AROUND;
                return runtime_error!("the second is how many metres around it, 0 to {most}");
            }
        };
        let world = self.world.borrow();
        let found = world.land(self.id, |lay, _| lay.spots(at, within));
        let found = found.unwrap_or_default();
        charge(land::SPOTS + 10 * found.len())?;
        let one = |(id, spot): (String, Spot)| {
            let list = |all: &[f64]| Value::List(all.iter().map(|v| Value::Float(*v)).collect());
            // As the name of a spot, with the number of the room and not of the spot.
            let block = id.rsplit_once('.').map_or("", |(block, _)| block);
            let room = spot.room.map(|n| format!("{block}.r{n}"));
            let fields = [
                ("room", Value::Text(room.unwrap_or_default())),
                ("id", Value::Text(id)),
                ("kind", Value::Text(spot.kind.name().into())),
                ("by", Value::Text(spot.by.name().into())),
                ("at", list(&spot.at)),
                ("turn", Value::Int(spot.turn.into())),
                ("size", list(&spot.size)),
                ("storey", Value::Int(spot.storey.into())),
            ];
            Value::Map(fields.map(|(k, v)| (k.to_owned(), v)).into())
        };
        let all = Value::List(found.into_iter().map(one).collect());
        drop(world);
        Ok(to_koto(&self.world, &all))
    }

    /// Fills a shape with a block, whatever was there.
    #[koto_method]
    fn fill(&self, args: &[KValue]) -> Koto<KValue> {
        self.fill_with(args, false)
    }

    /// Writes a model as cells of its materials: `me.paste 'house', (0, 0, 4), {turn: 90}`. The place
    /// is that of the model's 0. Gives how many cells it has.
    #[koto_method]
    fn paste(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a model")?.to_owned();
        let at = place_of(args.get(1))?;
        let mut options = Options::read(args, 2)?;
        let turn = options.number("turn", 0.0)?;
        let (material, accent) = (options.text("material")?, options.text("accent")?);
        options.end()?;
        if turn % 90.0 != 0.0 {
            return runtime_error!("`turn` is 0, 90, 180 or 270 degrees, not {turn}");
        }
        let quarters = (turn / 90.0).rem_euclid(4.0) as u8;
        let look = Look {
            name,
            material,
            accent,
            finish: [None; 2],
            seed: None,
        };
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let models = world.models.clone();
        let voxels = models.voxels(&look).map_err(|fault| fault.to_string())?;
        charge(voxels.len() / CELLS_A_STEP)?;
        let count = world.paste(self.id, &voxels, at, quarters)?;
        Ok((count as i64).into())
    }

    /// Changes the blocks in a shape to another one of the same size. Emptiness stays.
    #[koto_method]
    fn paint(&self, args: &[KValue]) -> Koto<KValue> {
        self.fill_with(args, true)
    }

    /// Takes the blocks in a shape away, and gives how many there were of each. With `size` it
    /// breaks them down to so many voxels, and takes only what is in the shape.
    #[koto_method]
    fn dig(&self, args: &[KValue]) -> Koto<KValue> {
        let (shape, size) = shape_and(args, Some("size"))?;
        let mut world = self.world.borrow_mut();
        world.block(self.id, "empty", &States::new(), 0)?;
        if let Some(level) = world.land_level(self.id) {
            // All of them are looked at, also where nothing is.
            charge(shape.cells(level).min(1e9) as usize / CELLS_A_STEP)?;
            let [low, high] = around(&shape);
            charge(world.asks_in(self.id, low, high))?;
        }
        let size = match size {
            Some(size) => Some(world.dig_size(self.id, &size)?),
            None => None,
        };
        let gone = world.shape(self.id, shape, Work::Dig(size), None)?;
        let mut counts = BTreeMap::<&str, usize>::new();
        for (number, count) in &gone {
            *counts.entry(world.blocks.named(*number).0).or_default() += count;
        }
        charge(counts.values().sum::<usize>() / CELLS_A_STEP)?;
        let all = KMap::with_capacity(counts.len());
        for (id, count) in counts {
            all.insert(id, count as i64);
        }
        Ok(all.into())
    }

    /// Makes land in a shape as it was before anything was dug or built there, or all of it without one.
    #[koto_method]
    fn restore(&self, args: &[KValue]) -> Koto<KValue> {
        if args.is_empty() {
            self.world.borrow_mut().restore_all(self.id)?;
            return Ok(KValue::Null);
        }
        let (shape, _) = shape_and(args, None)?;
        let mut world = self.world.borrow_mut();
        let level = world.land_level(self.id).unwrap_or(0);
        charge(shape.cells(level).min(1e9) as usize / CELLS_A_STEP)?;
        world.shape(self.id, shape, Work::Restore, None)?;
        Ok(KValue::Null)
    }

    /// How many cubic metres of each block are in a shape: `{stone: 0.5, soil: 0.5}`. Land that nobody
    /// has touched is counted only with `land: true`.
    #[koto_method]
    fn blocks(&self, args: &[KValue]) -> Koto<KValue> {
        let (shape, land) = shape_and(args, Some("land"))?;
        let world = self.world.borrow();
        let mut found = world.volumes(self.id, shape)?;
        match land {
            None | Some(Value::Flag(false)) => {}
            Some(Value::Flag(true)) => {
                if let Some(level) = world.land_level(self.id) {
                    charge(shape.cells(level).min(1e9) as usize / CELLS_A_STEP)?;
                    let [low, high] = around(&shape);
                    charge(world.asks_in(self.id, low, high))?;
                    for (number, (much, cells)) in world.untouched(self.id, shape)? {
                        let one = found.entry(number).or_default();
                        *one = (one.0 + much, one.1 + cells);
                    }
                }
            }
            Some(_) => return runtime_error!("`land` is true or false"),
        }
        let mut all = BTreeMap::<&str, f64>::new();
        let mut count = 0;
        for (number, (much, blocks)) in &found {
            *all.entry(world.blocks.named(*number).0).or_default() += much;
            count += blocks;
        }
        charge(count / CELLS_A_STEP)?;
        let map = KMap::with_capacity(all.len());
        for (id, much) in all {
            map.insert(id, much);
        }
        Ok(map.into())
    }

    /// The actor gets `changed` when it changes.
    #[koto_method]
    fn watch(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        components::owner(name)?;
        let name = if name == "name" { "node.name" } else { name };
        let mut world = self.world.borrow_mut();
        if world.watches.len() >= MOST_WATCHES {
            return runtime_error!("too much is watched");
        }
        let doing = world.doing()?;
        let watch = (self.id, name.to_owned(), doing.actor);
        doing.watches.push(watch);
        Ok(KValue::Null)
    }

    /// The actor no longer gets `changed`.
    #[koto_method]
    fn unwatch(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a property")?;
        components::owner(name)?;
        let name = if name == "name" { "node.name" } else { name };
        let mut world = self.world.borrow_mut();
        let doing = world.doing()?;
        let watch = (self.id, name.to_owned(), doing.actor);
        doing.watches.retain(|w| *w != watch);
        doing.unwatches.push(watch);
        Ok(KValue::Null)
    }

    /// Once, from where the node is, with the settings of its `sound`. Its own file if none is said.
    #[koto_method]
    fn play_sound(&self, args: &[KValue]) -> Koto<KValue> {
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let file = match args.first() {
            None => world.tree.get(self.id, "sound.file").cloned(),
            Some(_) => Some(text(args, 0, "the path of a sound")?.into()),
        };
        let Some(file) = file.as_ref().and_then(Value::text) else {
            return runtime_error!("the path of a sound was expected, as 'sounds/bell.ogg'");
        };
        let at = world.frame(self.id).at;
        let shot = world.shot(Some(self.id), file, at)?;
        let shot = louder(shot, Options::read(args, 1)?)?;
        fire(&mut world, shot)?;
        Ok(KValue::Null)
    }

    /// Text to speech, from where the node is, with the settings of its `sound`.
    #[koto_method]
    fn say(&self, args: &[KValue]) -> Koto<KValue> {
        let text = text(args, 0, "what to say")?.to_owned();
        let mut options = Options::read(args, 1)?;
        let (voice, language) = (options.text("voice")?, options.text("language")?);
        options.end()?;
        let mut world = self.world.borrow_mut();
        if world.doing()?.actor != self.id {
            return runtime_error!("a node speaks only for itself: send it a message to say this");
        }
        world.ask(Wish::Say {
            text,
            voice,
            language,
        })?;
        Ok(KValue::Null)
    }

    /// How far the person of this node presses an action, −1 to 1.
    #[koto_method]
    fn action(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of an action")?;
        let world = self.world.borrow();
        if !world.actions.contains(name) {
            return runtime_error!("there is no action `{name}` in input/actions.toml");
        }
        let person = input::person(&world.tree, self.id);
        Ok(person.map_or(0.0, |p| world.input.action(p, name)).into())
    }

    #[koto_method]
    fn send(&self, args: &[KValue]) -> Koto<KValue> {
        let what = text(args, 0, "the name of a message")?;
        let with = values(args, 1)?;
        let mut world = self.world.borrow_mut();
        let message = world.message(self.id, what, with)?;
        world.doing()?.out.push(message);
        Ok(KValue::Null)
    }

    #[koto_method]
    fn after(&self, args: &[KValue]) -> Koto<KValue> {
        let seconds = match args.first() {
            Some(KValue::Number(n)) if f64::from(n) >= 0.0 => f64::from(n),
            _ => return runtime_error!("seconds were expected, not less than 0"),
        };
        let what = text(args, 1, "the name of a message")?;
        let with = values(args, 2)?;
        let mut world = self.world.borrow_mut();
        let message = world.message(self.id, what, with)?;
        // Never this step, and not a step late because 0.1 * 60 is a little more than 6.
        let steps = ((seconds * 60.0 - 1e-6).ceil() as u64).max(1);
        let due = world.now.saturating_add(steps);
        world.doing()?.later.push((due, message));
        Ok(KValue::Null)
    }

    /// Takes back what the actor has sent to this node with `after`, and what has not come yet.
    #[koto_method]
    fn cancel(&self, args: &[KValue]) -> Koto<KValue> {
        let what = text(args, 0, "the name of a message")?;
        let mut world = self.world.borrow_mut();
        let doing = world.doing()?;
        let to = self.id;
        doing.later.retain(|(_, m)| m.to != to || m.what != what);
        doing.cancels.push((to, what.to_owned()));
        Ok(KValue::Null)
    }
}

impl Node {
    /// Without a place, a body is pushed in its middle, and through a node below it at that node.
    fn pushes(&self, args: &[KValue], how: Push) -> Koto<KValue> {
        let much = match args.first().map(from_koto).transpose()?.as_ref() {
            Some(value) => value.three(),
            None => None,
        };
        let Some(much) = much else {
            return runtime_error!("how much was expected, as (0, 100, 0)");
        };
        let mut at = match args.get(1) {
            Some(_) if matches!(how, Push::Twist) => {
                return runtime_error!("a twist has no place");
            }
            Some(at) => Some(place_of(Some(at))?),
            None => None,
        };
        let mut world = self.world.borrow_mut();
        world.may(self.id)?;
        let ground = world.ground();
        let much = ground.map_or(much, |g| g.way(much));
        at = at.map(|at| ground.map_or(at, |g| g.put(at)));
        let body = world.pushed(self.id)?;
        world.may(body)?;
        if body != self.id && at.is_none() {
            at = Some(world.frame(self.id).at);
        }
        world.pushes.push((body, how, much, at));
        Ok(KValue::Null)
    }

    fn fill_with(&self, args: &[KValue], paint: bool) -> Koto<KValue> {
        let shape = shape(args)?;
        let block = text(args, 1, "the id of a block")?;
        let states = values(args, 2)?;
        let mut world = self.world.borrow_mut();
        let number = world.block(self.id, block, &states, 0)?;
        if number == 0 {
            return runtime_error!("to take blocks away, use `dig`");
        }
        let level = world.blocks.level(number).unwrap_or(0);
        let cells = shape.cells(level);
        // One without a value is too much as well.
        if !matches!(
            cells.partial_cmp(&MOST_CELLS),
            Some(Ordering::Less | Ordering::Equal)
        ) {
            return runtime_error!(TOO_MANY);
        }
        charge(cells as usize / CELLS_A_STEP)?;
        let work = if paint {
            let [low, high] = around(&shape);
            charge(world.asks_in(self.id, low, high))?;
            Work::Paint(number, &states)
        } else {
            Work::Fill(number)
        };
        world.shape(self.id, shape, work, None)?;
        Ok(KValue::Null)
    }
}

impl KotoObject for Node {
    fn display(&self, ctx: &mut DisplayContext) -> Koto<()> {
        ctx.append(self.world.borrow().called(self.id));
        Ok(())
    }

    fn equal(&self, other: &KValue) -> Koto<bool> {
        Ok(match other {
            KValue::Object(o) => o.cast::<Node>().is_ok_and(|o| o.id == self.id),
            _ => false,
        })
    }
}

/// The box around a shape, in metres.
pub(super) fn around(shape: &Shape) -> [[f64; 3]; 2] {
    let [low, high] = match shape {
        Shape::Box(low, high) => [*low, *high],
        Shape::Ball(at, r) => [at.map(|v| v - r), at.map(|v| v + r)],
    };
    [low, high].map(|c| c.map(|v| v / VOXELS))
}

/// How many cells of a shape count as much as one instruction.
pub(super) const CELLS_A_STEP: usize = 16;
