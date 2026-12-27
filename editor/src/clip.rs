//! Blocks that were copied, and what can be done with them before they are placed.

use std::collections::{BTreeMap, HashMap, HashSet};

use lohko_app::{App, Brick, Layer, Value};

use crate::shapes::{Voxel, corner};

pub type States = BTreeMap<String, Value>;

/// Blocks from 0 up to a size, in voxels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub bricks: Vec<Brick>,
    pub size: Voxel,
}

/// Something that turns or mirrors blocks: what happens to places and to directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// By a quarter around an axis. Around y it is clockwise, seen from above.
    Around(usize),
    /// Over along an axis.
    Flip(usize),
}

impl Turn {
    /// A cell of a side in a box of a size, after it.
    fn place(self, at: Voxel, wide: i32, size: Voxel) -> Voxel {
        match self {
            Self::Around(axis) => {
                let (a, b) = others(axis);
                let mut new = at;
                new[a] = size[b] - at[b] - wide;
                new[b] = at[a];
                new
            }
            Self::Flip(a) => {
                let mut new = at;
                new[a] = size[a] - at[a] - wide;
                new
            }
        }
    }

    fn size(self, size: Voxel) -> Voxel {
        match self {
            Self::Around(axis) => {
                let (a, b) = others(axis);
                let mut new = size;
                new.swap(a, b);
                new
            }
            Self::Flip(_) => size,
        }
    }

    /// The names of ways and axes that states often have. North is where -z goes.
    fn word(self, word: &str) -> Option<&'static str> {
        const WAYS: [&str; 4] = ["north", "east", "south", "west"];
        if let Some(at) = WAYS.iter().position(|w| *w == word) {
            let to = match self {
                Self::Around(1) => at + 1,
                Self::Flip(0) if at % 2 == 1 => at + 2,
                Self::Flip(2) if at % 2 == 0 => at + 2,
                _ => at,
            };
            return Some(WAYS[to % 4]);
        }
        const AXES: [&str; 3] = ["x", "y", "z"];
        let at = AXES.iter().position(|w| *w == word)?;
        Some(match self {
            Self::Around(axis) if axis != at => AXES[3 - axis - at],
            _ => AXES[at],
        })
    }

    /// The value of a state afterwards, as `stairs-north` or `x`.
    fn value(self, value: &Value) -> Option<Value> {
        let text = value.text()?;
        let new = match text.rsplit_once('-') {
            Some((first, way)) => format!("{first}-{}", self.word(way)?),
            None => self.word(text)?.to_owned(),
        };
        Some(new.as_str().into())
    }

    /// The number of a block that looks the way it does afterwards.
    pub fn number(self, app: &App, layer: &Layer, number: u16, level: u8) -> u16 {
        let turned = || {
            let (id, mut states) = app.named(number)?;
            let mut other = false;
            for value in states.values_mut() {
                if let Some(new) = self.value(value) {
                    other |= new != *value;
                    *value = new;
                }
            }
            if !other {
                return None;
            }
            app.number(layer, &id, level, &states)
        };
        // One that can't look that way stays as it is.
        turned().unwrap_or(number)
    }
}

/// The two axes beside one, so that a quarter goes from the second to the first.
fn others(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (1, 0),
    }
}

impl Clip {
    /// With its lowest corner at 0, on the cells of its largest block. Also where that was.
    pub fn of(mut bricks: Vec<Brick>) -> Option<(Self, Voxel)> {
        let level = bricks.iter().map(|b| b.level).max()?;
        let [low, high] = bounds(&bricks)?;
        let low = corner(low, level);
        let end = high.map(|v| corner([v + (1 << level) - 1; 3], level)[0]);
        bricks
            .iter_mut()
            .for_each(|b| b.at = std::array::from_fn(|a| b.at[a] - low[a]));
        let size = std::array::from_fn(|a| end[a] - low[a]);
        Some((Self { bricks, size }, low))
    }

    /// The level of its largest blocks. It is placed on cells of that.
    pub fn level(&self) -> u8 {
        self.bricks.iter().map(|b| b.level).max().unwrap_or(0)
    }

    pub fn placed(&self, at: Voxel) -> impl Iterator<Item = Brick> + '_ {
        self.bricks.iter().map(move |b| Brick {
            at: std::array::from_fn(|a| b.at[a] + at[a]),
            ..*b
        })
    }

    pub fn turned(&self, app: &App, layer: &Layer, turn: Turn) -> Self {
        let mut numbers = HashMap::new();
        let bricks = self.bricks.iter().map(|b| {
            let number = *numbers
                .entry(b.number)
                .or_insert_with(|| turn.number(app, layer, b.number, b.level));
            Brick {
                at: turn.place(b.at, 1 << b.level, self.size),
                number,
                ..*b
            }
        });
        Self {
            bricks: bricks.collect(),
            size: turn.size(self.size),
        }
    }

    /// As large as `to` in voxels. Blocks become larger or smaller ones if all sides change by the
    /// same power of two and they come in that size, and else more or fewer of the same.
    pub fn scaled(&self, app: &App, layer: &Layer, to: Voxel, most: usize) -> Result<Self, String> {
        let fine = self.bricks.iter().map(|b| b.level).min();
        let Some(fine) = fine else {
            return Ok(self.clone());
        };
        let to: Voxel = to.map(|v| (((v + (1 << fine) / 2) >> fine) << fine).max(1 << fine));
        if to == self.size {
            return Ok(self.clone());
        }
        let share: [f64; 3] = std::array::from_fn(|a| f64::from(to[a]) / f64::from(self.size[a]));
        let even = share[0] == share[1] && share[1] == share[2];
        let by = share[0].log2();
        if even && by.fract() == 0.0 {
            let whole = self.bricks.iter().map(|b| {
                let level = u8::try_from(i32::from(b.level) + by as i32).ok()?;
                Some(Brick {
                    level,
                    at: b.at.map(|v| (f64::from(v) * share[0]) as i32),
                    number: app.resized(layer, b.number, level)?,
                })
            });
            if let Some(bricks) = whole.collect() {
                return Ok(Self { bricks, size: to });
            }
        }
        // The nearest one for each cell of the smallest size.
        let count = to.map(|v| i64::from(v >> fine)).iter().product::<i64>();
        if count > most as i64 * 4 {
            return Err("that would be too large".into());
        }
        let levels: Vec<u8> = {
            let mut all: Vec<u8> = self.bricks.iter().map(|b| b.level).collect();
            all.sort_unstable();
            all.dedup();
            all
        };
        let there: HashMap<(u8, Voxel), u16> = self
            .bricks
            .iter()
            .map(|b| ((b.level, b.at), b.number))
            .collect();
        let mut sizes: HashMap<u16, Option<u16>> = HashMap::new();
        let mut taken = HashSet::new();
        let mut bricks = Vec::new();
        let half = f64::from(1 << fine) / 2.0;
        for y in 0..to[1] >> fine {
            for z in 0..to[2] >> fine {
                for x in 0..to[0] >> fine {
                    let at = [x, y, z].map(|v| v << fine);
                    let from: Voxel =
                        std::array::from_fn(|a| ((f64::from(at[a]) + half) / share[a]) as i32);
                    let found = levels.iter().find_map(|level| {
                        let number = there.get(&(*level, corner(from, *level)))?;
                        Some((*level, *number))
                    });
                    let Some((level, number)) = found else {
                        continue;
                    };
                    let small = sizes.entry(number).or_insert_with(|| match level == fine {
                        true => Some(number),
                        false => app.resized(layer, number, fine),
                    });
                    let brick = match *small {
                        Some(number) => Brick {
                            level: fine,
                            at,
                            number,
                        },
                        // It only comes as large as it is.
                        None => Brick {
                            level,
                            at: corner(at, level),
                            number,
                        },
                    };
                    if taken.insert((brick.level, brick.at)) {
                        bricks.push(brick);
                    }
                    if bricks.len() > most {
                        return Err("that would be too many blocks".into());
                    }
                }
            }
        }
        Ok(Self { bricks, size: to })
    }
}

/// The box around blocks.
pub fn bounds(bricks: &[Brick]) -> Option<[Voxel; 2]> {
    let mut all = bricks
        .iter()
        .map(|b| [b.at, b.at.map(|v| v + (1 << b.level))]);
    let first = all.next()?;
    Some(all.fold(first, |[low, high], [a, b]| {
        [
            std::array::from_fn(|i| low[i].min(a[i])),
            std::array::from_fn(|i| high[i].max(b[i])),
        ]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_quarters_are_nothing() {
        let size = [96, 32, 64];
        for turn in [Turn::Around(0), Turn::Around(1), Turn::Around(2)] {
            let (mut at, mut now) = ([64, 0, 32], size);
            for _ in 0..4 {
                at = turn.place(at, 32, now);
                now = turn.size(now);
                assert!((0..3).all(|a| at[a] >= 0 && at[a] + 32 <= now[a]));
            }
            assert_eq!((at, now), ([64, 0, 32], size));
        }
        for a in 0..3 {
            let turn = Turn::Flip(a);
            let there = turn.place([64, 0, 32], 32, size);
            assert_eq!(turn.place(there, 32, size), [64, 0, 32]);
        }
    }

    #[test]
    fn what_looks_north_looks_where_its_place_goes() {
        // What stands at the northern edge comes to the eastern one.
        let at = Turn::Around(1).place([32, 0, 0], 32, [96, 32, 96]);
        assert_eq!(at, [64, 0, 32]);
        let turned = |turn: Turn, text: &str| {
            let value = turn.value(&text.into());
            value.and_then(|v| v.text().map(str::to_owned))
        };
        assert_eq!(turned(Turn::Around(1), "north").as_deref(), Some("east"));
        let stairs = turned(Turn::Around(1), "stairs-west");
        assert_eq!(stairs.as_deref(), Some("stairs-north"));
        let stairs = turned(Turn::Flip(0), "stairs-west");
        assert_eq!(stairs.as_deref(), Some("stairs-east"));
        assert_eq!(turned(Turn::Flip(2), "east").as_deref(), Some("east"));
        assert_eq!(turned(Turn::Around(1), "x").as_deref(), Some("z"));
        assert_eq!(turned(Turn::Around(0), "y").as_deref(), Some("z"));
        assert_eq!(turned(Turn::Around(1), "full"), None);
    }
}
