//! Lines through the world, as a road or the way of a guard: `path.points` of a node, with a
//! smooth curve through them. Scripts ask where the nearest place on one is.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use holodeck_vehicle::path::{Channels, Path, PathPoint};
use koto::{prelude::*, runtime::charge};

use crate::{
    host::{self, Shared, World},
    place::Frame,
    space::{number, three},
    tree::Id,
    value::Value,
};

/// About how far one place that is known is from the next, in metres.
const APART: f32 = 0.5;
/// Points of one line.
const MOST: usize = 1000;

struct Line {
    points: Value,
    closed: bool,
    path: Path,
}

type Lines = Rc<RefCell<BTreeMap<Id, Line>>>;

/// What a node says of its line, if it has one.
fn known(world: &World, id: Id) -> Option<(&Value, bool)> {
    let points = world.tree.get(id, "path.points")?;
    let closed = world.tree.get(id, "path.closed") == Some(&Value::Flag(true));
    Some((points, closed))
}

pub(crate) fn points(value: &Value) -> Option<Vec<[f64; 3]>> {
    let Value::List(all) = value else {
        return None;
    };
    let all: Vec<_> = all.iter().map(Value::three).collect::<Option<_>>()?;
    let apart = |w: &[[f64; 3]]| (w[0][0] - w[1][0]).abs() + (w[0][2] - w[1][2]).abs() > 1e-3;
    let near = all.iter().flatten().all(|v| v.abs() < 1e5);
    ((2..=MOST).contains(&all.len()) && near && all.windows(2).all(apart)).then_some(all)
}

fn draw(world: &World, id: Id, lines: &Lines) -> Result<(), String> {
    let Some((value, closed)) = known(world, id) else {
        return Err(format!("{} has no path", world.called(id)));
    };
    let mut lines = lines.borrow_mut();
    let same = |l: &Line| l.closed == closed && l.points == *value;
    if lines.get(&id).is_some_and(same) {
        return Ok(());
    }
    let all = points(value).ok_or("a path has at least two points that are apart")?;
    let flat: Vec<[f32; 2]> = all.iter().map(|p| [p[0] as f32, p[2] as f32]).collect();
    let high: Vec<f32> = all.iter().map(|p| p[1] as f32).collect();
    let with = Channels {
        y: Some(&high),
        ..Channels::default()
    };
    // A short one needs more points, or none are left of it.
    let next = flat.iter().skip(1).chain(closed.then_some(&flat[0]));
    let pairs = flat.iter().zip(next);
    let round: f32 = pairs
        .map(|(a, b)| libm::hypotf(a[0] - b[0], a[1] - b[1]))
        .sum();
    if closed && round < 0.1 {
        return Err("a path that is closed is at least 0.1 metres long".into());
    }
    let apart = if closed {
        APART.min(round / 4.0)
    } else {
        APART
    };
    charge(all.len() * 80).map_err(|e| e.to_string())?;
    let line = Line {
        points: value.clone(),
        closed,
        path: Path::from_line(&flat, with, closed, apart),
    };
    lines.insert(id, line);
    Ok(())
}

fn told(world: &Shared, id: Id, point: PathPoint, path: &Path, [beside, far]: [f64; 2]) -> KMap {
    let frame = world.borrow().frame(id);
    let width = world
        .borrow()
        .tree
        .get(id, "path.width")
        .and_then(Value::number);
    let place = frame.put([point.x, point.y, point.z].map(f64::from));
    let (sin, cos) = (
        libm::sin(point.heading.into()),
        libm::cos(point.heading.into()),
    );
    let flat = (1.0 + f64::from(point.grade).powi(2)).sqrt();
    let ahead = [sin / flat, f64::from(point.grade) / flat, cos / flat];
    let turn = Frame {
        at: [0.0; 3],
        scale: 1.0,
        ..frame
    };
    let ahead = turn.put(ahead);
    let map = KMap::new();
    map.insert("node", host::to_koto(world, &Value::Node(id)));
    map.insert("place", host::to_koto(world, &place.into()));
    map.insert("ahead", host::to_koto(world, &ahead.into()));
    map.insert("along", f64::from(point.s) * frame.scale);
    map.insert("beside", beside * frame.scale);
    map.insert("far", far);
    map.insert("length", f64::from(path.length) * frame.scale);
    map.insert("width", width.unwrap_or(6.0) * frame.scale);
    map
}

pub(crate) fn path(world: &Shared) -> KMap {
    let all = KMap::with_type("path");
    let lines = Lines::default();
    let (shared, known_lines) = (world.clone(), lines.clone());
    all.add_fn("nearest", move |ctx| {
        let at = three(ctx.args(), 0, "a place")?;
        let mut best: Option<(f64, Id, PathPoint)> = None;
        {
            let world = shared.borrow();
            let ids = world.tree.ids().filter(|id| known(&world, *id).is_some());
            for id in ids {
                if let Err(text) = draw(&world, id, &known_lines) {
                    return runtime_error!(text);
                }
                let lines = known_lines.borrow();
                let path = &lines[&id].path;
                charge(path.pts.len() / 8)?;
                let frame = world.frame(id);
                let own = frame.seen(at);
                let [x, y, z] = own.map(|v| v as f32);
                let point = path.nearest3(x, y, z, None);
                let there = [point.x, point.y, point.z].map(f64::from);
                let far: f64 = (0..3).map(|i| (there[i] - own[i]).powi(2)).sum();
                let far = far.sqrt() * frame.scale;
                if best.as_ref().is_none_or(|b| far < b.0) {
                    best = Some((far, id, point));
                }
            }
            known_lines.borrow_mut().retain(|id, _| world.tree.has(*id));
        }
        let Some((far, id, point)) = best else {
            return Ok(KValue::Null);
        };
        let lines = known_lines.borrow();
        // To the right is more, as with a stick.
        let map = told(
            &shared,
            id,
            point,
            &lines[&id].path,
            [-f64::from(point.offset), far],
        );
        Ok(map.into())
    });
    let shared = world.clone();
    all.add_fn("at", move |ctx| {
        let node = ctx.args().first().map(host::from_koto).transpose()?;
        let (Some(Value::Node(id)), Some(along)) = (node, number(ctx.args(), 1)) else {
            return runtime_error!("path.at node, metres along it");
        };
        let scale = {
            let world = shared.borrow();
            if let Err(text) = draw(&world, id, &lines) {
                return runtime_error!(text);
            }
            world.frame(id).scale
        };
        let lines = lines.borrow();
        let path = &lines[&id].path;
        let along = (along / scale) as f32;
        if !along.is_finite() {
            return runtime_error!("that is too far along a path");
        }
        let point = path.at(along);
        Ok(told(&shared, id, point, path, [0.0; 2]).into())
    });
    all
}
