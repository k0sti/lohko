//! All that scripts can call besides nodes, such as `sound.once` and `chance.roll`.

use std::{cell::RefCell, rc::Rc};

use koto::{
    derive::*,
    prelude::*,
    runtime::{Result as Koto, charge},
};

use super::{
    MOST_LINES, Shared, World,
    convert::{Options, from_koto, node, place_of, table, text, values},
};
use crate::{
    blocks::Row,
    input::{self, Person},
    outside::Wish,
    package::Package,
    paths::path,
    physics::Physics,
    sounds::{MOST_SHOTS, Shot},
    space::space,
    value::Value,
};

pub(crate) const ITERATOR: &str = "holds an iterator, which can be used only once: add .to_list()";

/// A gamepad that scripts press.
#[derive(Clone, KotoCopy, KotoType)]
#[koto(type_name = "Device")]
pub(super) struct Pad {
    id: i64,
    world: Shared,
}

impl Pad {
    fn feel(&self, control: &str, far: f64) -> Koto<()> {
        let mut world = self.world.borrow_mut();
        let hands = world.hands()?;
        match hands.devices.get(&self.id) {
            Some(device) if device.kind == input::VIRTUAL => {}
            Some(_) => return runtime_error!("only a virtual device can be pressed by a script"),
            None => return runtime_error!("the device is gone"),
        }
        hands.feel(self.id, control, far);
        Ok(())
    }
}

#[koto_impl]
impl Pad {
    /// A button of a gamepad, or a key. All the way, if not said how far.
    #[koto_method]
    fn press(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "the name of a button")?;
        let key = input::key(name);
        let name = if input::on_pad(name) { name } else { &key };
        if !input::on_pad(name) && !input::is_key(name) {
            let all = input::BUTTONS.join(", ");
            return runtime_error!(
                "there is no button `{name}`. There are {all}, and keys as KeyW."
            );
        }
        let far = match args.get(1) {
            None => 1.0,
            Some(KValue::Number(n)) => f64::from(n),
            Some(KValue::Bool(down)) => *down as u8 as f64,
            _ => return runtime_error!("how far is a number from 0 to 1"),
        };
        self.feel(name, far)?;
        Ok(KValue::Null)
    }

    /// `left` or `right`, and how far to the right and up.
    #[koto_method]
    fn stick(&self, args: &[KValue]) -> Koto<KValue> {
        let name = text(args, 0, "left or right")?;
        let name = name.trim_end_matches("-stick");
        let [Some(KValue::Number(x)), Some(KValue::Number(y))] = [args.get(1), args.get(2)] else {
            return runtime_error!("x and y were expected, each from -1 to 1");
        };
        if name != "left" && name != "right" {
            return runtime_error!("a stick is left or right, not `{name}`");
        }
        self.feel(&format!("{name}-stick-x"), x.into())?;
        self.feel(&format!("{name}-stick-y"), y.into())?;
        Ok(KValue::Null)
    }

    #[koto_method]
    fn remove(&self) -> Koto<KValue> {
        self.world.borrow_mut().hands()?.remove(self.id);
        Ok(KValue::Null)
    }
}

impl KotoObject for Pad {
    fn display(&self, ctx: &mut DisplayContext) -> Koto<()> {
        ctx.append(format!("device {}", self.id));
        Ok(())
    }
}

/// A device, or its number.
pub(super) fn device(args: &[KValue], at: usize) -> Koto<i64> {
    match args.get(at) {
        Some(KValue::Object(object)) => Ok(object.cast::<Pad>()?.id),
        Some(KValue::Number(n)) => Ok(n.into()),
        _ => runtime_error!("a device or its number was expected"),
    }
}

/// `input` of scripts.
pub(super) fn devices(world: &Shared) -> KMap {
    let all = KMap::with_type("input");
    let shared = world.clone();
    all.add_fn("devices", move |_| {
        let world = shared.borrow();
        let list = world.input.seen().map(|(id, device)| {
            let map = KMap::new();
            map.insert("device", id);
            map.insert("kind", device.kind.as_str());
            map.insert("name", device.name.as_str());
            map.insert("person", device.person.map_or(KValue::Null, KValue::from));
            KValue::from(map)
        });
        Ok(KValue::Tuple(list.collect::<Vec<_>>().into()))
    });
    let shared = world.clone();
    all.add_fn("read", move |ctx| {
        let id = device(ctx.args(), 0)?;
        let map = KMap::new();
        if let Some(device) = shared.borrow().input.devices.get(&id) {
            charge(device.held.len())?;
            for (name, far) in &device.held {
                map.insert(name.as_str(), *far);
            }
        }
        Ok(map.into())
    });
    let shared = world.clone();
    all.add_fn("virtual", move |ctx| {
        let name = text(ctx.args(), 0, "a name")?;
        let mut world = shared.borrow_mut();
        let own = |d: &input::Device| d.kind == input::VIRTUAL && d.name == name;
        let found = world.input.devices.iter().find(|(_, d)| own(d));
        let id = match found.map(|(id, _)| *id) {
            Some(id) => id,
            None => world.hands()?.add(input::VIRTUAL, name, None)?,
        };
        let world = shared.clone();
        Ok(KObject::from(Pad { id, world }).into())
    });
    let shared = world.clone();
    all.add_fn("mouse", move |ctx| {
        let person = match ctx.args().first() {
            Some(KValue::Number(n)) => n.into(),
            _ => return runtime_error!("a person was expected"),
        };
        let gone = shared.borrow().input.mouse(person);
        Ok(gone.map_or(KValue::Null, |[x, y]| {
            KValue::Tuple(vec![x.into(), y.into()].into())
        }))
    });
    let shared = world.clone();
    all.add_fn("give", move |ctx| {
        let id = device(ctx.args(), 0)?;
        let person = match ctx.args().get(1) {
            Some(KValue::Number(n)) => Some(n.into()),
            Some(KValue::Null) => None,
            _ => return runtime_error!("a person or null was expected"),
        };
        shared.borrow_mut().hands()?.give(id, person)?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    all.add_fn("rumble", move |ctx| {
        let numbers: Vec<f64> = ctx
            .args()
            .iter()
            .filter_map(|v| match v {
                KValue::Number(n) => Some(n.into()),
                _ => None,
            })
            .collect();
        let [person, low, high, seconds] = numbers[..] else {
            return runtime_error!("person, low, high and seconds were expected");
        };
        let mut world = shared.borrow_mut();
        let rumbles = &mut world.hands()?.rumbles;
        if rumbles.len() < 100 {
            let much = [low, high].map(|n| n.clamp(0.0, 1.0));
            rumbles.push((person as i64, much, seconds.clamp(0.0, 5.0)));
        }
        Ok(KValue::Null)
    });
    all
}

/// `machine` of scripts: what the computer of a person does, not the world.
fn machine(world: &Shared) -> KMap {
    let all = KMap::with_type("machine");
    let add = |name: &'static str, least: usize| {
        let shared = world.clone();
        all.add_fn(name, move |ctx| {
            let args = ctx.args();
            let Some(KValue::Number(person)) = args.first() else {
                return runtime_error!("a person was expected");
            };
            if args.len() <= least {
                return runtime_error!("`machine.{name}` needs more than that");
            }
            let rest = args[1..].iter().map(from_koto);
            let rest: Vec<Value> = rest.collect::<Result<_, _>>()?;
            let value = Value::List(rest);
            if value.size() > input::KEPT {
                return runtime_error!("that is too much for the computer of a person");
            }
            let mut world = shared.borrow_mut();
            let orders = &mut world.hands()?.orders;
            if orders.len() < 1000 {
                orders.push((person.into(), name.into(), value));
            }
            Ok(KValue::Null)
        });
    };
    for (name, least) in [
        ("copy", 1),
        ("full", 1),
        ("host", 0),
        ("join", 1),
        ("keep", 1),
        ("louder", 2),
        ("quit", 0),
        ("recall", 0),
        ("server", 1),
    ] {
        add(name, least);
    }
    all
}

/// With its own `volume` and `pitch`, times those of the node.
pub(super) fn louder(mut shot: Shot, mut options: Options) -> Koto<Shot> {
    shot.volume *= options.number("volume", 1.0)?;
    shot.pitch *= options.number("pitch", 1.0)?;
    shot.near = options.number("near", shot.near)?;
    shot.far = options.number("far", shot.far)?;
    shot.group = options.text("group")?.or(shot.group);
    options.end()?;
    let odd = !(0.0..=100.0).contains(&shot.volume) || !(0.01..=16.0).contains(&shot.pitch);
    if odd || shot.near <= 0.0 || shot.far <= 0.0 {
        return runtime_error!("`volume` is 0 to 100, `pitch` 0.01 to 16, and the others over 0");
    }
    Ok(shot)
}

pub(super) fn fire(world: &mut World, shot: Shot) -> Koto<()> {
    if let Some(group) = &shot.group {
        world.sounds.check("sound.group", &group.as_str().into())?;
    }
    world.doing()?;
    // More at once is only noise.
    if world.shots.len() < MOST_SHOTS {
        world.shoot(shot);
    }
    Ok(())
}

/// `screen` of scripts.
pub(super) fn screen(world: &Shared) -> KMap {
    let all = KMap::with_type("screen");
    let shared = world.clone();
    all.add_fn("focus", move |ctx| {
        let id = node(ctx.args(), 0)?;
        let person = match ctx.args().get(1) {
            None => None,
            Some(KValue::Number(n)) => Some(n.into()),
            _ => return runtime_error!("the person is a number"),
        };
        let mut world = shared.borrow_mut();
        let doing = world.doing()?;
        if doing.focus.len() < 16 {
            doing.focus.push((id, person));
        }
        Ok(KValue::Null)
    });
    all
}

/// `speech` of scripts.
pub(super) fn speech(world: &Shared) -> KMap {
    let all = KMap::with_type("speech");
    let shared = world.clone();
    all.add_fn("hear", move |ctx| {
        let Some(KValue::Number(person)) = ctx.args().first() else {
            return runtime_error!("the number of a person was expected");
        };
        let person = i64::from(*person);
        shared.borrow_mut().ask(Wish::Hear { person })?;
        Ok(KValue::Null)
    });
    for (name, how) in [("can_say", "say"), ("can_hear", "hear")] {
        let shared = world.clone();
        all.add_fn(name, move |_| Ok(shared.borrow().can("speech", how).into()));
    }
    all
}

/// `mind` of scripts.
pub(super) fn mind(world: &Shared) -> KMap {
    let all = KMap::with_type("mind");
    let shared = world.clone();
    all.add_fn("ask", move |ctx| {
        let asked = text(ctx.args(), 0, "what to ask")?;
        let mut options = Options::read(ctx.args(), 1)?;
        let about = options.text("about")?.unwrap_or_default();
        let keep = options.text("keep")?;
        let may = match options.0.remove("may") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(list)) => {
                let names = list
                    .iter()
                    .map(|v| Some((v.text()?.to_owned(), String::new())));
                names.collect::<Option<_>>().ok_or(MAY)?
            }
            Some(Value::Map(map)) => {
                let each = map
                    .iter()
                    .map(|(k, v)| Some((k.clone(), v.text()?.to_owned())));
                each.collect::<Option<_>>().ok_or(MAY)?
            }
            _ => return runtime_error!(MAY),
        };
        options.end()?;
        let odd = |(name, _): &(String, String)| {
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            name.is_empty() || name.len() > 40 || !name.chars().all(plain)
        };
        if may.len() > 16 || may.iter().any(odd) {
            return runtime_error!(MAY);
        }
        charge(asked.len() / 16)?;
        let mut world = shared.borrow_mut();
        let by = world.doing()?.actor;
        let talk = world.talk.with(by, keep.as_deref(), asked);
        world.ask(Wish::Ask {
            about,
            may,
            talk,
            keep,
        })?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    all.add_fn("can_ask", move |_| {
        Ok(shared.borrow().can("mind", "ask").into())
    });
    all
}

pub(super) const MAY: &str = "`may` is up to 16 names of messages, as ['point_to'], or with what each does, as {point_to: 'Points at a place'}";

/// `sound` of scripts.
pub(super) fn sound(world: &Shared) -> KMap {
    let all = KMap::with_type("sound");
    let shared = world.clone();
    all.add_fn("once", move |ctx| {
        let file = text(ctx.args(), 0, "the path of a sound")?;
        let at = place_of(ctx.args().get(1))?;
        let mut world = shared.borrow_mut();
        let at = world.ground().map_or(at, |g| g.put(at));
        let shot = louder(world.shot(None, file, at)?, Options::read(ctx.args(), 2)?)?;
        fire(&mut world, shot)?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    all.add_fn("fade", move |ctx| {
        let name = text(
            ctx.args(),
            0,
            "a group and what to change, as 'music.volume',",
        )?;
        let [Some(KValue::Number(to)), seconds] = [ctx.args().get(1), ctx.args().get(2)] else {
            return runtime_error!("a number to fade to was expected");
        };
        let seconds = match seconds {
            Some(KValue::Number(n)) => n.into(),
            None => 0.0,
            _ => return runtime_error!("the seconds are a number"),
        };
        let mut world = shared.borrow_mut();
        let before = world.levels.clone();
        world.doing()?.levels.get_or_insert(before);
        world.fade(name, to.into(), seconds)?;
        Ok(KValue::Null)
    });
    all
}

/// Koto's own ways to files, programs and the clock are taken out.
pub(super) fn closed(prelude: &KMap) {
    for name in ["io", "os"] {
        prelude.remove(name);
    }
    if let Some(KValue::Map(koto)) = prelude.get("koto") {
        for name in ["load", "run", "script_dir", "script_path"] {
            koto.remove(name);
        }
    }
}

/// For model files, which know nothing of the app: they can only write to a log.
pub(crate) fn bare(prelude: &KMap, log: &Rc<RefCell<Vec<String>>>) {
    closed(prelude);
    for name in ["log", "print"] {
        let log = log.clone();
        prelude.add_fn(name, move |ctx| {
            let line = line(ctx)?;
            let mut log = log.borrow_mut();
            if log.len() < MOST_LINES {
                log.push(line);
            }
            Ok(KValue::Null)
        });
    }
}

pub(super) fn line(ctx: &mut CallContext) -> Koto<String> {
    let mut line = String::new();
    for value in ctx.args().to_vec() {
        if !line.is_empty() {
            line.push(' ');
        }
        line += &ctx.vm.value_to_string(&value)?;
    }
    Ok(line)
}

/// Runs a script, unless it has run, and gives what it exports.
pub(crate) fn exports(vm: &mut KotoVm, name: &str) -> Koto<KMap> {
    let text = format!("import '{name}'");
    let settings = CompilerSettings::default();
    let chunk = ModuleLoader::default().compile_script(&text, None, settings)?;
    match vm.run(chunk)? {
        KValue::Map(exports) => Ok(exports),
        _ => unreachable!("a module is a map"),
    }
}

/// All that scripts can call besides nodes.
pub(crate) fn prelude(
    prelude: &KMap,
    world: &Shared,
    package: &Rc<Package>,
    physics: &Rc<RefCell<Physics>>,
) {
    closed(prelude);
    let shared = world.clone();
    prelude.add_fn("refuse", move |ctx| {
        let why = text(ctx.args(), 0, "the reason")?.to_owned();
        if let Some(doing) = &mut shared.borrow_mut().doing {
            doing.refusal.get_or_insert(why.clone());
        }
        runtime_error!(why)
    });
    for name in ["log", "print"] {
        let shared = world.clone();
        prelude.add_fn(name, move |ctx| {
            let line = line(ctx)?;
            shared.borrow_mut().log(line);
            Ok(KValue::Null)
        });
    }

    let chance = KMap::with_type("chance");
    let shared = world.clone();
    chance.add_fn("roll", move |_| Ok(shared.borrow_mut().roll()?.into()));
    let shared = world.clone();
    chance.add_fn("pick", move |ctx| {
        let all: Vec<KValue> = match ctx.args() {
            [KValue::List(list)] => list.data().to_vec(),
            [KValue::Tuple(list)] => list.data().to_vec(),
            _ => return runtime_error!("a list to pick from was expected"),
        };
        let at = shared.borrow_mut().roll()? * all.len() as f64;
        Ok(all.get(at as usize).cloned().unwrap_or(KValue::Null))
    });
    prelude.insert("chance", chance);

    let people = KMap::with_type("people");
    let shared = world.clone();
    people.add_fn("here", move |_| {
        let world = shared.borrow();
        charge(world.people.len())?;
        let one = |(person, about): (&i64, &Person)| {
            let map = KMap::new();
            map.insert("person", *person);
            map.insert("name", about.name.as_str());
            map.insert("card", about.card.as_str());
            map.insert("visitor", about.visitor);
            map.insert("admin", about.admin);
            map.insert("host", about.at_host());
            map.insert("away", about.away.is_some());
            KValue::from(map)
        };
        let all: Vec<KValue> = world.people.iter().map(one).collect();
        Ok(KValue::Tuple(all.into()))
    });
    prelude.insert("people", people);

    let save = KMap::with_type("save");
    let shared = world.clone();
    save.add_fn("now", move |_| {
        shared.borrow_mut().doing()?.save = true;
        Ok(KValue::Null)
    });
    prelude.insert("save", save);

    let docs = KMap::with_type("docs");
    let shared = world.clone();
    docs.add_fn("read", move |ctx| {
        let path = text(ctx.args(), 0, "the path of a file")?.to_owned();
        shared.borrow_mut().ask(Wish::Read { path })?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    docs.add_fn("write", move |ctx| {
        let args = ctx.args();
        let path = text(args, 0, "the path of a file")?.to_owned();
        let content = text(args, 1, "what to write")?.to_owned();
        let version = match args.get(2) {
            Some(KValue::Str(version)) => Some(version.to_string()),
            Some(KValue::Null) => None,
            _ => {
                return runtime_error!(
                    "the version that was read was expected, or null for a new file"
                );
            }
        };
        charge(content.len() / 16)?;
        shared.borrow_mut().ask(Wish::Write {
            path,
            text: content,
            version,
        })?;
        Ok(KValue::Null)
    });
    let shared = world.clone();
    docs.add_fn("list", move |ctx| {
        let folder = text(ctx.args(), 0, "the path of a folder")?.to_owned();
        shared.borrow_mut().ask(Wish::List { folder })?;
        Ok(KValue::Null)
    });
    prelude.insert("docs", docs);

    let asks = KMap::with_type("asks");
    let shared = world.clone();
    asks.add_fn("has", move |ctx| {
        let name = text(ctx.args(), 0, "what app.toml asks for")?;
        Ok(shared.borrow().outside.allowed.contains(name).into())
    });
    prelude.insert("asks", asks);

    prelude.insert("speech", speech(world));
    prelude.insert("mind", mind(world));

    let blocks = KMap::with_type("blocks");
    let shared = world.clone();
    blocks.add_fn("of", move |ctx| {
        let tag = text(ctx.args(), 0, "a tag")?;
        let world = shared.borrow();
        let all = world.blocks.tagged(tag.trim_start_matches('#'));
        let all: Vec<KValue> = all.into_iter().map(KValue::from).collect();
        Ok(KValue::Tuple(all.into()))
    });
    let shared = world.clone();
    blocks.add_fn("hash", move |ctx| {
        let (id, states) = (
            text(ctx.args(), 0, "the id of a block")?,
            values(ctx.args(), 1)?,
        );
        let world = shared.borrow();
        let number = world.blocks.number(id, &states, 0)?;
        Ok(world.blocks.hash(number).into())
    });
    let shared = world.clone();
    blocks.add_fn("rule", move |ctx| {
        let name = text(ctx.args(), 0, "the name of a rule")?.to_owned();
        let keys = values(ctx.args(), 1)?;
        let mut world = shared.borrow_mut();
        if world.doing.is_some() {
            return runtime_error!("rules are made only while the app is loaded, above `export`");
        }
        world.rows.push(Row {
            file: "a script".into(),
            line: None,
            name,
            keys: keys.into_iter().map(|(k, v)| (k, (None, v))).collect(),
        });
        Ok(KValue::Null)
    });
    prelude.insert("blocks", blocks);

    prelude.insert("input", devices(world));
    prelude.insert("machine", machine(world));
    prelude.insert("screen", screen(world));
    prelude.insert("sound", sound(world));
    prelude.insert("space", space(world, physics));
    prelude.insert("path", path(world));

    let files = KMap::with_type("files");
    let (package, shared) = (package.clone(), world.clone());
    files.add_fn("read", move |ctx| {
        let path = text(ctx.args(), 0, "a path")?;
        if shared.borrow().doing.is_some() {
            return runtime_error!("files are read only while the app is loaded, above `export`");
        }
        let found = path.starts_with("data/").then(|| package.files.get(path));
        let Some(Some((_, text))) = found else {
            return runtime_error!("there is no file `{path}`. Those in data/ can be read.");
        };
        // Both were checked when the app was read.
        let read = if path.ends_with(".json") {
            serde_json::from_str(text).map_err(|e| e.to_string())?
        } else {
            toml::from_str(text).map_err(|e| e.to_string())?
        };
        Ok(table(&read))
    });
    prelude.insert("files", files);
}
