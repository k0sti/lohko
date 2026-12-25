//! Movements that a model file gives: which part, what changes, and pairs of time and value. A
//! clip that plays is a line in the tree, and where it has parts follows from that alone.

use std::collections::BTreeMap;

use crate::{
    models::VOXELS,
    place::{self, Frame},
    tree::Id,
    value::Value,
};

type Three = [f64; 3];

/// Most seconds of a clip.
const LONGEST: f64 = 600.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum What {
    /// In voxels, from where the part is.
    Place,
    /// In degrees, as `node.turn`, but around the axes of the model file.
    Turn,
    Scale,
}

#[derive(Clone, Debug)]
pub(crate) struct Clip {
    pub seconds: f64,
    /// By the number of the part in the model.
    tracks: BTreeMap<(usize, What), Vec<(f64, Three)>>,
}

/// How far clips have moved a part from where it would be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Offset {
    pub place: Three,
    pub turn: Three,
    pub scale: f64,
}

impl Offset {
    pub const NONE: Self = Self {
        place: [0.0; 3],
        turn: [0.0; 3],
        scale: 1.0,
    };

    pub fn frame(&self) -> Frame {
        let place = self.place.map(|n| n / VOXELS);
        Frame::of_model(place, place::turn(self.turn), self.scale)
    }
}

/// A clip on a node, as `model.clips` has it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Playing {
    pub name: String,
    /// The actor that is told when it ends.
    pub by: Id,
    /// The step in which it began.
    pub since: i64,
    pub speed: f64,
    pub looped: bool,
    pub blend: f64,
    /// The step in which it was told to stop, and how long it takes.
    pub stop: Option<(i64, f64)>,
    /// `clip_ended` has been sent.
    pub ended: bool,
}

const A_SECOND: f64 = crate::app::STEPS_A_SECOND;

impl Clip {
    /// `parts` are the names of the parts of the model.
    pub fn read(value: &Value, parts: &[&str]) -> Result<Self, String> {
        let Value::Map(map) = value else {
            return Err("is a map, with `seconds` and parts".into());
        };
        let seconds = map.get("seconds").and_then(Value::number);
        let seconds = seconds.filter(|s| *s > 0.0 && *s <= LONGEST);
        let Some(seconds) = seconds else {
            return Err(format!(
                "needs `seconds`, more than 0 and at most {LONGEST}"
            ));
        };
        let mut tracks = BTreeMap::new();
        for (name, value) in map.iter().filter(|(name, _)| *name != "seconds") {
            let Some(part) = parts.iter().position(|p| p == name) else {
                return Err(format!("the model has no part `{name}`"));
            };
            let Value::Map(all) = value else {
                return Err(format!("`{name}` is a map with place, turn or scale"));
            };
            for (what, keys) in all {
                let kind = match what.as_str() {
                    "place" => What::Place,
                    "turn" => What::Turn,
                    "scale" => What::Scale,
                    _ => return Err(format!("`{name}` can change place, turn and scale")),
                };
                let keys = Self::keys(keys, kind, seconds).ok_or_else(|| {
                    format!("`{name}.{what}` is a list of [seconds, value], in order")
                })?;
                tracks.insert((part, kind), keys);
            }
        }
        Ok(Self { seconds, tracks })
    }

    fn keys(value: &Value, kind: What, seconds: f64) -> Option<Vec<(f64, Three)>> {
        let Value::List(list) = value else {
            return None;
        };
        let one = |key: &Value| {
            let Value::List(pair) = key else { return None };
            let [at, value] = pair.as_slice() else {
                return None;
            };
            let value = match kind {
                What::Scale => [value.number().filter(|s| (1e-3..=1e3).contains(s))?; 3],
                _ => value.three().filter(|v| v.iter().all(|n| n.abs() < 1e6))?,
            };
            Some((at.number()?, value))
        };
        let keys: Vec<_> = list.iter().map(one).collect::<Option<_>>()?;
        let ordered = keys.windows(2).all(|k| k[0].0 <= k[1].0);
        let within = keys.iter().all(|(at, _)| (0.0..=seconds).contains(at));
        (ordered && within && !keys.is_empty()).then_some(keys)
    }

    fn at(keys: &[(f64, Three)], seconds: f64) -> Three {
        let next = keys.partition_point(|(at, _)| *at <= seconds);
        let Some((from, old)) = next.checked_sub(1).map(|i| keys[i]) else {
            return keys[0].1;
        };
        let Some((to, new)) = keys.get(next) else {
            return old;
        };
        mix(old, *new, (seconds - from) / (to - from))
    }

    /// Does this one say all that another does?
    fn covers(&self, other: &Self) -> bool {
        other.tracks.keys().all(|k| self.tracks.contains_key(k))
    }
}

fn mix(a: Three, b: Three, by: f64) -> Three {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * by)
}

impl Playing {
    /// A clip that plays once, for a block. `by` is no one who is told.
    pub fn once(name: &str, by: Id, since: i64, back: bool) -> Self {
        Self {
            name: name.to_owned(),
            by,
            since,
            speed: if back { -1.0 } else { 1.0 },
            looped: false,
            blend: 0.0,
            stop: None,
            ended: false,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = [
            ("name", self.name.as_str().into()),
            ("by", Value::Node(self.by)),
            ("since", self.since.into()),
            ("speed", Value::Float(self.speed)),
            ("repeat", self.looped.into()),
            ("blend", Value::Float(self.blend)),
            ("ended", self.ended.into()),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .into();
        if let Some((at, blend)) = self.stop {
            map.insert("stop".into(), at.into());
            map.insert("stop_blend".into(), Value::Float(blend));
        }
        Value::Map(map)
    }

    fn read(value: &Value) -> Option<Self> {
        let Value::Map(map) = value else { return None };
        let int = |name| match map.get(name) {
            Some(Value::Int(n)) => Some(*n),
            _ => None,
        };
        let flag = |name| map.get(name) == Some(&Value::Flag(true));
        let number = |name| map.get(name).and_then(Value::number);
        Some(Self {
            name: map.get("name")?.text()?.to_owned(),
            by: match map.get("by")? {
                Value::Node(id) => *id,
                _ => return None,
            },
            since: int("since")?,
            speed: number("speed")?,
            looped: flag("repeat"),
            blend: number("blend")?,
            stop: int("stop").zip(number("stop_blend")),
            ended: flag("ended"),
        })
    }

    pub fn all(value: Option<&Value>) -> Vec<Self> {
        match value {
            Some(Value::List(list)) => list.iter().filter_map(Self::read).collect(),
            _ => Vec::new(),
        }
    }

    /// Where in the clip it is, in seconds.
    fn seconds(&self, clip: &Clip, now: f64) -> f64 {
        let gone = (now - self.since as f64) / A_SECOND * self.speed;
        if self.looped {
            gone.rem_euclid(clip.seconds)
        } else if self.speed < 0.0 {
            (clip.seconds + gone).max(0.0)
        } else {
            gone.min(clip.seconds)
        }
    }

    /// 0 to 1: how much of it is seen.
    fn weight(&self, now: f64) -> f64 {
        let part = |since: i64, blend: f64| {
            if blend > 0.0 {
                ((now - since as f64) / A_SECOND / blend).clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        let out = self.stop.map_or(0.0, |(at, blend)| part(at, blend));
        part(self.since, self.blend) * (1.0 - out)
    }

    fn over(&self, clip: &Clip, now: i64) -> bool {
        let gone = (now - self.since) as f64 / A_SECOND * self.speed.abs();
        !self.looped && gone >= clip.seconds - 1e-9
    }

    /// Does it still change anything by itself?
    pub fn goes_on(&self, now: i64) -> bool {
        !self.ended || self.stop.is_some() || self.weight(now as f64) < 1.0
    }
}

/// The offset of a part from all clips that play on its model, the last one on top. `now` can be
/// between two steps.
pub(crate) fn offset(
    clips: &BTreeMap<String, Clip>,
    playing: &[Playing],
    part: usize,
    now: f64,
) -> Offset {
    let mut all = Offset::NONE;
    for one in playing {
        let Some(clip) = clips.get(&one.name) else {
            continue;
        };
        let (seconds, weight) = (one.seconds(clip, now), one.weight(now));
        for what in [What::Place, What::Turn, What::Scale] {
            let Some(keys) = clip.tracks.get(&(part, what)) else {
                continue;
            };
            let value = Clip::at(keys, seconds);
            match what {
                What::Place => all.place = mix(all.place, value, weight),
                What::Turn => all.turn = mix(all.turn, value, weight),
                What::Scale => all.scale += (value[0] - all.scale) * weight,
            }
        }
    }
    all
}

/// Those that go on after this step, and the names of those that have just ended.
pub(crate) fn passed(
    clips: &BTreeMap<String, Clip>,
    mut playing: Vec<Playing>,
    now: i64,
) -> (Vec<Playing>, Vec<(Id, String)>) {
    let mut ended = Vec::new();
    playing.retain(|p| {
        clips.contains_key(&p.name) && (p.stop.is_none() || p.weight(now as f64) > 0.0)
    });
    for one in &mut playing {
        if !one.ended && one.over(&clips[&one.name], now) {
            one.ended = true;
            ended.push((one.by, one.name.clone()));
        }
    }
    // One that is wholly under another can't be seen any more.
    let hidden = |i: usize| {
        let clip = &clips[&playing[i].name];
        playing[i].ended
            && playing[i + 1..].iter().any(|over| {
                over.stop.is_none()
                    && over.weight(now as f64) >= 1.0
                    && clips[&over.name].covers(clip)
            })
    };
    let seen: Vec<bool> = (0..playing.len()).map(|i| !hidden(i)).collect();
    let mut seen = seen.into_iter();
    playing.retain(|_| seen.next().unwrap_or(true));
    (playing, ended)
}
