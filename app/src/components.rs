//! The properties that the engine knows. A component is a group of them: `node.place` is one of
//! `node`. All other properties belong to the app.

use crate::value::Value;

pub(crate) enum Holds {
    Flag,
    Text,
    Three,
    Whole,
    /// From the first to the second.
    Number(f64, f64),
}

pub(crate) struct Property {
    pub name: &'static str,
    holds: Holds,
    /// Only the files say it: it can't change while the app runs.
    pub fixed: bool,
    /// What it is when nobody has said.
    first: fn() -> Option<Value>,
}

/// Most instructions for one message, if the script doesn't say.
pub(crate) const MESSAGE: i64 = 20_000;

const fn property(name: &'static str, holds: Holds, first: fn() -> Option<Value>) -> Property {
    Property {
        name,
        holds,
        fixed: false,
        first,
    }
}

static KNOWN: [Property; 9] = [
    property("node.name", Holds::Text, || Some("".into())),
    property("node.place", Holds::Three, || Some([0.0; 3].into())),
    property("node.turn", Holds::Three, || Some([0.0; 3].into())),
    property("node.scale", Holds::Number(1e-6, 1e6), || Some(1.into())),
    property("node.shown", Holds::Flag, || Some(true.into())),
    Property {
        fixed: true,
        ..property("script.file", Holds::Text, || None)
    },
    property("script.step", Holds::Number(0.0, 60.0), || Some(0.into())),
    property("script.limit", Holds::Number(1.0, 1e6), || {
        Some(MESSAGE.into())
    }),
    property("input.person", Holds::Whole, || None),
];

/// Those of the specification that nothing acts on yet. An app that needs one can't work.
const LATER: [&str; 26] = [
    "area", "bar", "body", "box", "button", "camera", "cells", "ear", "field", "follow", "group",
    "joint", "light", "list", "model", "path", "picture", "reach", "scroll", "shape", "sky",
    "sound", "terrain", "text", "view", "car",
];

pub(crate) enum Owner {
    Engine(&'static Property),
    App,
}

pub(crate) fn is_component(name: &str) -> bool {
    KNOWN.iter().any(|p| p.name.split('.').next() == Some(name))
}

pub(crate) fn no_component(name: &str) -> String {
    if LATER.contains(&name) {
        format!("`{name}` is not built yet in this version of the engine")
    } else {
        format!("there is no component `{name}`")
    }
}

/// Whose a property is. `name` is short for `node.name`.
pub(crate) fn owner(name: &str) -> Result<Owner, String> {
    let name = if name == "name" { "node.name" } else { name };
    if let Some(property) = KNOWN.iter().find(|p| p.name == name) {
        return Ok(Owner::Engine(property));
    }
    match name.split_once('.') {
        Some((component, _)) if is_component(component) => {
            Err(format!("there is no property `{name}`"))
        }
        Some((component, _)) if LATER.contains(&component) => Err(no_component(component)),
        _ if name.is_empty() => Err("a property needs a name".into()),
        _ => Ok(Owner::App),
    }
}

impl Property {
    pub fn first(&self) -> Option<Value> {
        (self.first)()
    }

    pub fn check(&self, value: &Value) -> Result<(), String> {
        let (fits, expected) = match self.holds {
            Holds::Flag => (matches!(value, Value::Flag(_)), "true or false".into()),
            Holds::Text => (matches!(value, Value::Text(_)), "text".into()),
            Holds::Three => (value.three().is_some(), "a list of three numbers".into()),
            Holds::Whole => (matches!(value, Value::Int(_)), "a whole number".into()),
            Holds::Number(least, most) => {
                let fits = value.number().is_some_and(|n| (least..=most).contains(&n));
                (fits, format!("a number from {least} to {most}"))
            }
        };
        if fits {
            return Ok(());
        }
        let got = match value.number() {
            Some(n) => n.to_string(),
            None => value.kind().into(),
        };
        Err(format!("`{}` is {expected}, not {got}", self.name))
    }
}
