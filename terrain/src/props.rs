//! Dirt that holds up what noise in three dimensions leaves in the air.
//!
//! A piece of rock that touches nothing gets a mound under it, which begins inside the rock and goes out into
//! the ground in a curve. A crumb is left out instead. Whether it touches anything can't be seen in one column, so pieces are looked for in
//! squares of the land. Each square has those whose middle is in it, whoever asks first.

use crate::nature::in_parallel;
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, OnceLock, RwLock},
};

/// Metres along each side of a square.
const SIDE: i32 = 32;
/// Metres around it that are looked at too. What reaches farther counts as held.
const AROUND: i32 = 4;
/// Metres between samples.
pub(crate) const STEP: f64 = 0.5;
/// Metres from the middle of a mound to where it ends for sure.
const REACH: f64 = 6.0;
/// Cubic metres. Less is a crumb.
const CRUMB: f64 = 0.5;

/// A piece that touches nothing.
#[derive(Clone, Copy, Debug)]
struct Loose {
    at: [f64; 2],
    /// To its farthest part from there.
    reach: f64,
    /// Of a circle as large as it is.
    radius: f64,
    /// Metres over the bottom of the world, as all heights here.
    low: f64,
    high: f64,
    /// The lowest ground under it.
    ground: f64,
    is_crumb: bool,
}

impl Loose {
    /// How high the mound under it is at a place where the ground is at `ground`. It lies on that, so it ends evenly
    /// on a slope too.
    fn mound(&self, far: f64, ground: f64) -> Option<f64> {
        if self.is_crumb {
            return None;
        }
        let top = 0.5 * (self.low + self.high);
        let high = top - self.ground;
        let flat = 0.3 * self.radius;
        let wide = (0.7 * self.radius + 0.5 * high).min(REACH - flat);
        // Steep by the rock, and then more and more level.
        let left = 1.0 - ((far - flat) / wide).max(0.0);
        (left > 0.0 && ground < top).then(|| (ground + high * left * left).min(top))
    }
}

/// What is to be done at a place.
#[derive(Default)]
pub(crate) struct Mend {
    /// How high the dirt is there, if there is any.
    pub(crate) dirt: Option<f64>,
    /// From where up to where ground is left out.
    pub(crate) without: Vec<[f64; 2]>,
}

type Square = Arc<OnceLock<Vec<Loose>>>;

/// Those that were looked for, by their square.
#[derive(Default)]
pub(crate) struct Props(RwLock<HashMap<[i32; 2], Square>>);

impl Props {
    /// What to do at a place whose lowest ground is at `ground`. `column` gives where ground and air meet at a place, from the
    /// top down.
    pub(crate) fn mend(
        &self,
        at: [f64; 2],
        ground: f64,
        column: &(impl Fn([f64; 2]) -> Vec<f64> + Sync),
    ) -> Mend {
        let [xs, zs] = at.map(|v| {
            let of = |v: f64| (v / f64::from(SIDE)).floor() as i32;
            of(v - REACH)..=of(v + REACH)
        });
        let mut mend = Mend::default();
        for key in xs.flat_map(|x| zs.clone().map(move |z| [x, z])) {
            let square = self.square(key);
            for loose in square.get_or_init(|| find(key, column)) {
                let far = (at[0] - loose.at[0]).hypot(at[1] - loose.at[1]);
                if loose.is_crumb && far <= loose.reach + STEP {
                    mend.without.push([loose.low - STEP, loose.high + STEP]);
                }
                let dirt = loose.mound(far, ground);
                mend.dirt = [mend.dirt, dirt].into_iter().flatten().reduce(f64::max);
            }
        }
        mend
    }

    fn square(&self, key: [i32; 2]) -> Square {
        /// More than are near a place.
        const MOST: usize = 4096;
        let kept = |all: &HashMap<_, Square>| all.get(&key).cloned();
        if let Some(square) = kept(&self.0.read().expect("nobody panics with it")) {
            return square;
        }
        let mut all = self.0.write().expect("nobody panics with it");
        if all.len() >= MOST {
            all.clear();
        }
        all.entry(key).or_default().clone()
    }
}

/// Ground without air in it in one column: from where up to where, and in which.
struct Run {
    low: f64,
    high: f64,
    column: usize,
}

/// A piece of ground, from the runs that touch each other.
#[derive(Clone, Default)]
struct Piece {
    held: bool,
    columns: Vec<[f64; 2]>,
    size: f64,
    low: f64,
    high: f64,
    /// The ground under it.
    ground: f64,
}

fn find(key: [i32; 2], column: &(impl Fn([f64; 2]) -> Vec<f64> + Sync)) -> Vec<Loose> {
    let wide = (f64::from(SIDE + 2 * AROUND) / STEP) as usize;
    let corner = key.map(|v| f64::from(v * SIDE - AROUND));
    let place = |n: usize| {
        let [i, j] = [n % wide, n / wide].map(|v| v as f64 * STEP);
        [corner[0] + i, corner[1] + j]
    };
    let mut runs: Vec<Run> = Vec::new();
    // Whoever else needs this square waits for it.
    let columns: Vec<Range<usize>> = in_parallel(wide * wide, |n| column(place(n)))
        .into_iter()
        .enumerate()
        .map(|(n, surfaces)| {
            let from = runs.len();
            runs.extend(surfaces.chunks(2).map(|c| Run {
                high: c[0],
                low: c.get(1).copied().unwrap_or(f64::NEG_INFINITY),
                column: n,
            }));
            from..runs.len()
        })
        .collect();
    if runs.len() == columns.len() {
        return Vec::new();
    }
    let mut up: Vec<usize> = (0..runs.len()).collect();
    for n in 0..columns.len() {
        let beside = [
            (n % wide + 1 < wide, n + 1),
            (n / wide + 1 < wide, n + wide),
        ];
        for (_, m) in beside.into_iter().filter(|b| b.0) {
            for i in columns[n].clone() {
                for j in columns[m].clone() {
                    if runs[i].low < runs[j].high && runs[j].low < runs[i].high {
                        let [a, b] = [i, j].map(|v| root(&mut up, v));
                        up[a] = b;
                    }
                }
            }
        }
    }
    let mut pieces: HashMap<usize, Piece> = HashMap::new();
    for (i, run) in runs.iter().enumerate() {
        let piece = pieces.entry(root(&mut up, i)).or_insert(Piece {
            low: f64::INFINITY,
            high: f64::NEG_INFINITY,
            ground: f64::INFINITY,
            ..Piece::default()
        });
        let (x, z) = (run.column % wide, run.column / wide);
        let edge = [x, z].iter().any(|v| *v == 0 || *v + 1 == wide);
        piece.held |= edge || run.low == f64::NEG_INFINITY;
        if piece.held {
            continue;
        }
        piece.columns.push(place(run.column));
        piece.size += (run.high - run.low) * STEP * STEP;
        piece.low = piece.low.min(run.low);
        piece.high = piece.high.max(run.high);
        // Runs go from the top down, so the next is what lies under this one.
        piece.ground = piece.ground.min(runs[i + 1].high);
    }
    let mut props: Vec<Loose> = pieces
        .into_values()
        .filter(|p| !p.held)
        .filter_map(|p| {
            let count = p.columns.len() as f64;
            let at = [0, 1].map(|a| p.columns.iter().map(|c| c[a]).sum::<f64>() / count);
            let own = at.map(|v| (v / f64::from(SIDE)).floor() as i32) == key;
            let far = |c: &[f64; 2]| (c[0] - at[0]).hypot(c[1] - at[1]);
            own.then(|| Loose {
                at,
                reach: p.columns.iter().map(far).fold(0.0, f64::max),
                radius: (count * STEP * STEP / std::f64::consts::PI).sqrt(),
                low: p.low,
                high: p.high,
                ground: p.ground,
                is_crumb: p.size < CRUMB,
            })
        })
        .collect();
    // The same in every run, whatever the order in the map was.
    props.sort_by(|a, b| a.at.partial_cmp(&b.at).expect("they are numbers"));
    props
}

fn root(up: &mut [usize], mut i: usize) -> usize {
    while up[i] != i {
        up[i] = up[up[i]];
        i = up[i];
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Level ground 10 m high with a ball of rock over it, a crumb, and a ledge that a wall holds.
    fn column([x, z]: [f64; 2]) -> Vec<f64> {
        if x > 20.0 {
            return vec![20.0];
        }
        if x > 18.0 {
            return vec![16.0, 15.0, 10.0];
        }
        let ball = |at: f64, radius: f64| {
            let half = radius.powi(2) - (x - at).powi(2) - (z - 8.0).powi(2);
            (half > 0.0).then(|| half.sqrt())
        };
        match (ball(6.0, 1.5), ball(14.0, 0.4)) {
            (Some(h), _) | (_, Some(h)) => vec![14.0 + h, 14.0 - h, 10.0],
            _ => vec![10.0],
        }
    }

    #[test]
    fn what_floats_stands_on_dirt() {
        let props = Props::default();
        let high = |x: f64| props.mend([x, 8.0], 10.0, &column).dirt;
        assert!(high(6.0).is_some_and(|h| (13.0..15.0).contains(&h)));
        // It goes down in a curve, less and less steep.
        let line: Vec<f64> = (0..8)
            .map(|n| high(6.0 - 0.5 * f64::from(n)).unwrap_or(10.0))
            .collect();
        assert!(line.windows(2).all(|w| w[1] <= w[0]), "{line:?}");
        assert!(line[1] - line[2] > line[5] - line[6], "{line:?}");
        assert!(line[7] == 10.0, "{line:?}");
    }

    #[test]
    fn a_crumb_goes_and_a_ledge_stays_as_it_is() {
        let props = find([0, 0], &column);
        assert_eq!(props.len(), 2, "{props:?}");
        assert!(
            (props[0].at[0] - 6.0).abs() < 0.3 && !props[0].is_crumb,
            "{props:?}"
        );
        assert!(
            (props[1].at[0] - 14.0).abs() < 0.3 && props[1].is_crumb,
            "{props:?}"
        );
        let props = Props::default();
        let crumb = props.mend([14.0, 8.0], 10.0, &column);
        assert!(crumb.dirt.is_none() && crumb.without.len() == 1);
        let ledge = props.mend([19.0, 8.0], 10.0, &column);
        assert!(ledge.dirt.is_none() && ledge.without.is_empty());
    }
}
