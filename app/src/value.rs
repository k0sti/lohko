//! What a property or a message can hold.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::tree::Id;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    /// Never a property: setting one to this takes it away.
    Null,
    Flag(bool),
    Int(i64),
    /// Always finite, or it could not be saved.
    Float(f64),
    Text(String),
    Node(Id),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

impl Value {
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Int(n) => Some(*n as f64),
            Self::Float(n) => Some(*n),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn three(&self) -> Option<[f64; 3]> {
        match self {
            Self::List(list) => {
                let [x, y, z] = list.as_slice() else {
                    return None;
                };
                Some([x.number()?, y.number()?, z.number()?])
            }
            _ => None,
        }
    }

    /// How much it holds: one for each value in it, and for each 16 bytes of text.
    pub fn size(&self) -> usize {
        1 + match self {
            Self::Text(text) => text.len() / 16,
            Self::List(list) => list.iter().map(Self::size).sum(),
            Self::Map(map) => map.iter().map(|(k, v)| k.len() / 16 + v.size()).sum(),
            _ => 0,
        }
    }

    /// How many values are within each other. What the parsers let through is not very deep.
    pub fn depth(&self) -> usize {
        match self {
            Self::List(list) => 1 + list.iter().map(Self::depth).max().unwrap_or(0),
            Self::Map(map) => 1 + map.values().map(Self::depth).max().unwrap_or(0),
            _ => 0,
        }
    }

    /// What to call it when it is not what was expected.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Flag(_) => "true or false",
            Self::Int(_) | Self::Float(_) => "a number",
            Self::Text(_) => "text",
            Self::Node(_) => "a node",
            Self::List(_) => "a list",
            Self::Map(_) => "a map",
        }
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Flag(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<[f64; 3]> for Value {
    fn from(value: [f64; 3]) -> Self {
        Self::List(value.map(Value::Float).to_vec())
    }
}
