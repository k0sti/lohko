//! What scripts can ask about the world as it was after the last step: what is in the way, and
//! what is near.

use std::{cell::RefCell, rc::Rc};

use koto::{
    prelude::*,
    runtime::{Result as Koto, charge},
};

use crate::{
    host::{self, Shared},
    physics::Physics,
    tree::Id,
    value::Value,
};

/// Metres.
const FAR: f64 = 10_000.0;

pub(crate) fn three(args: &[KValue], at: usize, of: &str) -> Koto<[f64; 3]> {
    match args.get(at).map(host::coordinates).transpose()?.flatten() {
        Some(three) if three.iter().all(|v| v.abs() < 1e9) => Ok(three),
        _ => runtime_error!("{of} was expected, as (0, 1, 0)"),
    }
}

pub(crate) fn number(args: &[KValue], at: usize) -> Option<f64> {
    match args.get(at) {
        Some(KValue::Number(n)) => Some(f64::from(*n)).filter(|n| n.is_finite()),
        _ => None,
    }
}

pub(crate) fn space(world: &Shared, physics: &Rc<RefCell<Physics>>) -> KMap {
    let all = KMap::with_type("space");
    let (shared, physics) = (world.clone(), physics.clone());
    all.add_fn("ray", move |ctx| {
        let args = ctx.args();
        let usage = "space.ray from, along, far, {without: node}";
        let from = three(args, 0, "where the ray begins")?;
        let along = three(args, 1, "which way it goes")?;
        let far = number(args, 2).unwrap_or(1000.0);
        let length = along.iter().map(|v| v * v).sum::<f64>().sqrt();
        if length < 1e-9 || !(0.0..=FAR).contains(&far) {
            return runtime_error!("{usage}: `along` is a direction, and `far` up to {FAR} metres");
        }
        let along = along.map(|v| v / length);
        let without = if let Some(options) = args.get(3) {
            // Read the one entry in place. Keep the usual checks on other values.
            if let KValue::Map(map) = options
                && map.len() == 1
                && let Some(value) = map.get("without")
            {
                let value = host::from_koto(&value)?;
                charge(1)?; // The map itself.
                let Value::Node(id) = value else {
                    return runtime_error!(usage);
                };
                Some(id)
            } else {
                host::from_koto(options)?;
                return runtime_error!(usage);
            }
        } else {
            None
        };
        let ground = shared.borrow().ground();
        let (hit, cost) = {
            let ray = match ground {
                Some(g) => (g.put(from), g.way(along), far * g.scale),
                None => (from, along, far),
            };
            let world = &mut *shared.borrow_mut();
            if world.doing.is_none() {
                return runtime_error!("`space` can be asked only while a message is handled");
            }
            physics.borrow_mut().ray(world, ray, without)
        };
        charge(cost)?;
        let Some(mut hit) = hit else {
            return Ok(KValue::Null);
        };
        if let Some(g) = ground {
            hit.far /= g.scale;
            hit.face = g.way_seen(hit.face);
            hit.middle = hit.middle.map(|at| g.seen(at));
            hit.wide = hit.wide.map(|wide| wide / g.scale);
        }
        let map = KMap::with_capacity(8);
        map.insert("node", host::to_koto(&shared, &Value::Node(hit.node)));
        map.insert("far", hit.far);
        let at: [f64; 3] = std::array::from_fn(|i| from[i] + along[i] * hit.far);
        map.insert("place", host::three(at));
        map.insert("face", host::three(hit.face));
        if hit.inside {
            map.insert("inside", true);
        }
        if let Some(block) = hit.block {
            map.insert("block", block.as_str());
        }
        if let Some(middle) = hit.middle {
            map.insert("middle", host::three(middle));
        }
        if let Some(wide) = hit.wide {
            map.insert("wide", wide);
        }
        Ok(map.into())
    });

    let shared = world.clone();
    all.add_fn("near", move |ctx| {
        let at = three(ctx.args(), 0, "a place")?;
        let Some(metres) = number(ctx.args(), 1).filter(|m| *m >= 0.0) else {
            return runtime_error!("space.near at, metres");
        };
        let found = {
            let world = shared.borrow();
            let (at, metres) = match world.ground() {
                Some(g) => (g.put(at), metres * g.scale),
                None => (at, metres),
            };
            let tree = &world.tree;
            charge(tree.len())?;
            // Things of the world, and not what only holds others together.
            let is_thing = |id: &Id| {
                tree.get(*id, "model.name").is_some() || tree.get(*id, "body.kind").is_some()
            };
            let mut found: Vec<(f64, Id)> = Vec::new();
            for id in tree.ids().filter(is_thing) {
                let own = world.frame(id).at;
                let far = (0..3).map(|i| (own[i] - at[i]).powi(2)).sum::<f64>().sqrt();
                if far <= metres {
                    found.push((far, id));
                }
            }
            found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            found
        };
        let node = |(_, id): &(f64, Id)| host::to_koto(&shared, &Value::Node(*id));
        let all: Vec<KValue> = found.iter().map(node).collect();
        Ok(KValue::Tuple(all.into()))
    });
    all
}
