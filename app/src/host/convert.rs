//! Values, places, shapes and options, as scripts write them.

use std::collections::BTreeMap;

use koto::{
    prelude::*,
    runtime,
    runtime::{Result as Koto, charge},
};

use super::{DEEPEST, MOST_VALUES, Shared, node::Node};
use crate::{cells::Shape, models::VOXELS, tree::Id, value::Value};

/// From Koto. What is in lists and maps is copied, so no two actors ever share something that
/// both can change.
pub(crate) fn from_koto(value: &KValue) -> Result<Value, String> {
    let copied = copy(value, 0, &mut 0)?;
    charge(copied.size()).map_err(|e| e.to_string())?;
    Ok(copied)
}

pub(super) fn copy(value: &KValue, depth: usize, count: &mut usize) -> Result<Value, String> {
    *count += 1;
    if depth > DEEPEST || *count > MOST_VALUES {
        return Err("the value is too deep or too large, or is inside itself".into());
    }
    let mut list = |values: &[KValue]| {
        let all = values.iter().map(|v| copy(v, depth + 1, count));
        Ok(Value::List(all.collect::<Result<_, String>>()?))
    };
    match value {
        KValue::Null => Ok(Value::Null),
        KValue::Bool(flag) => Ok(Value::Flag(*flag)),
        KValue::Number(KNumber::I64(n)) => Ok(Value::Int(*n)),
        KValue::Number(KNumber::F64(n)) if n.is_finite() => Ok(Value::Float(*n)),
        KValue::Number(_) => Err("a number without a value, such as 0 / 0".into()),
        KValue::Str(text) => Ok(Value::Text(text.to_string())),
        KValue::List(values) => list(&values.data()),
        KValue::Tuple(values) => list(values.data()),
        KValue::Map(map) => {
            let mut all = BTreeMap::new();
            for (key, value) in map.data().iter() {
                let KValue::Str(key) = key.value() else {
                    return Err("the keys of a map must be text".into());
                };
                all.insert(key.to_string(), copy(value, depth + 1, count)?);
            }
            Ok(Value::Map(all))
        }
        KValue::Object(object) => match object.cast::<Node>() {
            Ok(node) => Ok(Value::Node(node.id)),
            Err(_) => Err(format!("{} can't be kept", value.type_as_string())),
        },
        _ => Err(format!("{} can't be kept", value.type_as_string())),
    }
}

/// A node that is gone becomes null.
pub(crate) fn to_koto(world: &Shared, value: &Value) -> KValue {
    match value {
        Value::Null => KValue::Null,
        Value::Flag(flag) => (*flag).into(),
        Value::Int(n) => (*n).into(),
        Value::Float(n) => (*n).into(),
        Value::Text(text) => text.as_str().into(),
        Value::Node(id) => {
            if world.borrow().tree.has(*id) {
                Node::value(world, *id)
            } else {
                KValue::Null
            }
        }
        // One that can't be changed in place, as that would not reach the property.
        Value::List(list) => {
            let all: Vec<KValue> = list.iter().map(|v| to_koto(world, v)).collect();
            KValue::Tuple(all.into())
        }
        Value::Map(map) => map_to_koto(world, map).into(),
    }
}

pub(crate) fn map_to_koto(world: &Shared, map: &BTreeMap<String, Value>) -> KMap {
    let all = KMap::with_capacity(map.len() + 2);
    for (key, value) in map {
        all.insert(key.as_str(), to_koto(world, value));
    }
    all
}

pub(super) fn text<'a>(args: &'a [KValue], at: usize, of: &str) -> Koto<&'a str> {
    match args.get(at) {
        Some(KValue::Str(text)) => Ok(text.as_str()),
        _ => runtime_error!("{of} was expected, as text"),
    }
}

pub(super) fn values(args: &[KValue], at: usize) -> Koto<BTreeMap<String, Value>> {
    let Some(value) = args.get(at) else {
        return Ok(BTreeMap::new());
    };
    match from_koto(value).map_err(runtime::Error::from)? {
        Value::Map(map) => Ok(map),
        _ => runtime_error!("the values are a map, as {{count: 2}}"),
    }
}

pub(super) fn node(args: &[KValue], at: usize) -> Koto<Id> {
    match args.get(at) {
        Some(KValue::Object(object)) => Ok(object.cast::<Node>()?.id),
        _ => runtime_error!("a node was expected"),
    }
}

pub(super) fn three(value: [f64; 3]) -> KValue {
    KValue::Tuple(value.map(KValue::from).to_vec().into())
}

pub(super) fn place_or_way(args: &[KValue]) -> Koto<([f64; 3], bool)> {
    let at = place_of(args.first())?;
    let mut options = Options::read(args, 1)?;
    let way = options.flag("way")?;
    options.end()?;
    Ok((at, way))
}

pub(super) fn place_of(value: Option<&KValue>) -> Koto<[f64; 3]> {
    let three = match value {
        Some(value) => from_koto(value)?.three(),
        None => None,
    };
    match three {
        Some(at) => Ok(at),
        None => runtime_error!("a place was expected, as (1, 0, 2)"),
    }
}

/// `{box: (x, y, z), at}` with `at` in the middle of its floor, or `{ball: radius, at}`. In metres,
/// where voxels are wanted.
pub(super) fn shape(args: &[KValue]) -> Koto<Shape> {
    Ok(shape_and(args, None)?.0)
}

fn heights(value: &Value) -> Option<[f64; 4]> {
    let Value::List(all) = value else {
        return None;
    };
    let all: Option<Vec<f64>> = all.iter().map(Value::number).collect();
    all?.try_into().ok()
}

/// The same with one more key, which may be there.
pub(super) fn shape_and(args: &[KValue], more: Option<&str>) -> Koto<(Shape, Option<Value>)> {
    let usage = "a shape is {box: (4, 1, 4), at: (0, 0, 0)} or {ball: 2, at: (0, 0, 0)}";
    let Some(value) = args.first() else {
        return runtime_error!(usage);
    };
    let Value::Map(mut map) = from_koto(value)? else {
        return runtime_error!(usage);
    };
    let more = more.and_then(|key| map.remove(key));
    let at = map.remove("at").as_ref().and_then(Value::three);
    let (size, radius) = (map.remove("box"), map.remove("ball"));
    let tops = match map.remove("top") {
        Some(top) if size.is_some() => match heights(&top) {
            Some(tops) => Some(tops),
            None => {
                return runtime_error!("`top` is four heights over the floor of a box, in metres");
            }
        },
        Some(_) => return runtime_error!(usage),
        None => None,
    };
    let shape = match (at, size, radius) {
        (Some([x, y, z]), Some(size), None) => size.three().map(|[w, h, d]| {
            let low = [x - w / 2.0, y, z - d / 2.0];
            let high = [x + w / 2.0, y + h, z + d / 2.0];
            let fits = [w, h, d].iter().all(|v| *v > 0.0);
            let [low, high] = [low, high].map(|c| c.map(|v| v * VOXELS));
            fits.then(|| match tops {
                Some(tops) => Shape::Slope(low, high, tops.map(|v| low[1] + v * VOXELS)),
                None => Shape::Box(low, high),
            })
        }),
        (Some(at), None, Some(radius)) => radius.number().map(|r| {
            let at = at.map(|v| v * VOXELS);
            (r > 0.0).then_some(Shape::Ball(at, r * VOXELS))
        }),
        _ => None,
    };
    match shape.flatten().filter(|_| map.is_empty()) {
        Some(shape) => Ok((shape, more)),
        None => runtime_error!(usage),
    }
}

/// What a call was given as a map, such as `{speed: 2}`.
pub(super) struct Options(pub(super) BTreeMap<String, Value>);

impl Options {
    pub fn read(args: &[KValue], at: usize) -> Koto<Self> {
        Ok(Self(values(args, at)?))
    }

    pub fn number(&mut self, name: &str, otherwise: f64) -> Koto<f64> {
        match self.0.remove(name) {
            None => Ok(otherwise),
            Some(value) => match value.number() {
                Some(n) => Ok(n),
                None => runtime_error!("`{name}` is a number, not {}", value.kind()),
            },
        }
    }

    pub fn flag(&mut self, name: &str) -> Koto<bool> {
        match self.0.remove(name) {
            None => Ok(false),
            Some(Value::Flag(flag)) => Ok(flag),
            Some(other) => runtime_error!("`{name}` is true or false, not {}", other.kind()),
        }
    }

    pub fn text(&mut self, name: &str) -> Koto<Option<String>> {
        match self.0.remove(name) {
            None => Ok(None),
            Some(Value::Text(text)) => Ok(Some(text)),
            Some(other) => runtime_error!("`{name}` is text, not {}", other.kind()),
        }
    }

    pub fn end(self) -> Koto<()> {
        match self.0.keys().next() {
            Some(name) => runtime_error!("there is no option `{name}`"),
            None => Ok(()),
        }
    }
}

/// Keeps the order of the file, which `Value` doesn't.
pub(super) fn table(value: &serde_json::Value) -> KValue {
    use serde_json::Value::*;
    match value {
        Null => KValue::Null,
        Bool(flag) => (*flag).into(),
        Number(n) => match n.as_i64() {
            Some(n) => n.into(),
            None => n.as_f64().unwrap_or_default().into(),
        },
        String(text) => text.as_str().into(),
        Array(list) => {
            let all: Vec<KValue> = list.iter().map(table).collect();
            KList::from_slice(&all).into()
        }
        Object(map) => {
            let all = KMap::with_capacity(map.len());
            for (key, value) in map {
                all.insert(key.as_str(), table(value));
            }
            all.into()
        }
    }
}
