//! Things that stay where they are, such as the flat sides of very many blocks. They go to the
//! graphics card once, by cells, and each picture draws the cells that it sees.

use glam::{Mat4, Vec3, Vec4};

use crate::{draw::side_planes, light::Ball, models::Loose};

/// Metres along the side of a cell.
const CELL: f32 = 16.0;
/// So many that are not seen are drawn with those around them, as that costs less than to begin
/// again.
const GAP: usize = 200;

/// Things of a model in a cell, among all that are sorted by model.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    model: usize,
    cell: usize,
    first: usize,
    count: usize,
}

/// Some of a model, one after another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Run {
    pub model: usize,
    pub first: usize,
    pub count: usize,
}

/// Which things are where, with a ball around each cell and each thing. Groups of them can be hidden
/// and shown again, which costs as much as there is in the group.
#[derive(Default)]
pub(crate) struct Still {
    cells: Vec<(Ball, Vec<Ball>)>,
    /// As they are seen, and as what throws shadows.
    spans: [Vec<Span>; 2],
    /// Those of a group one after another, where each group ends, and where each thing is in the
    /// two orders.
    things: Vec<Loose>,
    ends: Vec<usize>,
    places: Vec<[u32; 2]>,
}

impl Still {
    /// Gives also the numbers of the things in both of their orders. Those without a ball are left
    /// out.
    pub fn new(
        things: &[Loose],
        ends: &[usize],
        ball: impl Fn(&Loose) -> Option<Ball>,
    ) -> (Self, [Vec<u32>; 2]) {
        let balls: Vec<Option<Ball>> = things.iter().map(ball).collect();
        let known = (0..things.len()).filter_map(|i| Some((cell(balls[i]?.0), i as u32)));
        let mut known: Vec<(u64, u32)> = known.collect();
        known.sort_unstable();
        let mut cells: Vec<(Ball, Vec<Ball>)> = Vec::new();
        // Each thing with the number of its cell.
        let mut numbered = Vec::with_capacity(known.len());
        for own in known.chunk_by(|a, b| a.0 == b.0) {
            let inside = own.iter().filter_map(|(_, i)| balls[*i as usize]);
            let inside: Vec<Ball> = inside.collect();
            numbered.extend(own.iter().map(|(_, i)| (cells.len() as u32, *i)));
            cells.push((around(&inside), inside));
        }
        let mut places = vec![[u32::MAX; 2]; things.len()];
        let mut order = |at: usize, of: fn(&Loose) -> usize| {
            let all = numbered.iter();
            let all = all.map(|&(cell, i)| (of(&things[i as usize]) as u32, cell, i));
            let mut all: Vec<(u32, u32, u32)> = all.collect();
            all.sort_unstable();
            let mut spans: Vec<Span> = Vec::new();
            for (first, (model, cell, i)) in all.iter().enumerate() {
                places[*i as usize][at] = first as u32;
                let (model, cell) = (*model as usize, *cell as usize);
                match spans.last_mut() {
                    Some(last) if (last.model, last.cell) == (model, cell) => last.count += 1,
                    _ => spans.push(Span {
                        model,
                        cell,
                        first,
                        count: 1,
                    }),
                }
            }
            (spans, all.into_iter().map(|(.., i)| i).collect())
        };
        let ((seen, seen_order), (casts, casts_order)) =
            (order(0, |t| t.model), order(1, |t| t.casts));
        let still = Self {
            cells,
            spans: [seen, casts],
            things: things.to_vec(),
            ends: ends.to_vec(),
            places,
        };
        (still, [seen_order, casts_order])
    }

    /// The things of a group, with their places in the two orders.
    pub fn group(&self, number: usize) -> impl Iterator<Item = (&Loose, [u32; 2])> {
        let end = |n: usize| self.ends.get(n).copied();
        let first = number.checked_sub(1).and_then(end).unwrap_or(0);
        let own = first..end(number).unwrap_or(first);
        let all = self.things[own.clone()].iter().zip(&self.places[own]);
        all.filter(|(_, at)| at[0] != u32::MAX)
            .map(|(t, at)| (t, *at))
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// What to draw of those that are seen.
    pub fn seen(&self, matrix: Mat4) -> Vec<Run> {
        self.runs(0, &side_planes(matrix))
    }

    /// What to draw for a light, which sees with `matrix`. What is nearer to the light than all of
    /// its picture still throws a shadow in there.
    pub fn casts(&self, matrix: Mat4) -> Vec<Run> {
        let [a, b, c, d, _] = side_planes(matrix);
        let far = matrix.row(3) - matrix.row(2);
        self.runs(1, &[a, b, c, d, far])
    }

    fn runs(&self, order: usize, planes: &[Vec4]) -> Vec<Run> {
        let inside = |((at, reach), _): &(Ball, _)| {
            let inside = |p: &Vec4| p.truncate().dot(*at) + p.w >= -reach * p.truncate().length();
            planes.iter().all(inside)
        };
        let seen: Vec<bool> = self.cells.iter().map(inside).collect();
        let mut runs: Vec<Run> = Vec::new();
        for span in self.spans[order].iter().filter(|s| seen[s.cell]) {
            let end = span.first + span.count;
            match runs.last_mut() {
                Some(r) if r.model == span.model && span.first <= r.first + r.count + GAP => {
                    r.count = end - r.first;
                }
                _ => runs.push(Run {
                    model: span.model,
                    first: span.first,
                    count: span.count,
                }),
            }
        }
        runs
    }

    /// The balls that reach farthest back and farthest on along a direction.
    pub fn ends(&self, along: Vec3) -> impl Iterator<Item = Ball> {
        let farthest = |along: Vec3| {
            let long = along.length();
            let deep = |(at, reach): &Ball| along.dot(*at) + reach * long;
            let mut most: Option<(f32, Ball)> = None;
            for (whole, balls) in &self.cells {
                // Most cells have none that could be it.
                if most.is_some_and(|(d, _)| deep(whole) <= d) {
                    continue;
                }
                for ball in balls {
                    let own = deep(ball);
                    if most.is_none_or(|(d, _)| own > d) {
                        most = Some((own, *ball));
                    }
                }
            }
            most.map(|(_, ball)| ball)
        };
        farthest(-along).into_iter().chain(farthest(along))
    }
}

/// The number of the cell around a place. Cells near each other have numbers near each other.
fn cell(at: Vec3) -> u64 {
    let spread = |v: f32| {
        // Far outside of what f32 places well, all share the last ones.
        let mut n = ((v / CELL).floor() as i64 + (1 << 20)).clamp(0, (1 << 21) - 1) as u64;
        // Two empty bits after each one.
        for (shift, mask) in [
            (32, 0x001f_0000_0000_ffff),
            (16, 0x001f_0000_ff00_00ff),
            (8, 0x100f_00f0_0f00_f00f),
            (4, 0x10c3_0c30_c30c_30c3),
            (2, 0x1249_2492_4924_9249),
        ] {
            n = (n | n << shift) & mask;
        }
        n
    };
    spread(at.x) | spread(at.y) << 1 | spread(at.z) << 2
}

/// A ball around all of these.
fn around(balls: &[Ball]) -> Ball {
    let none = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let (lo, hi) = balls.iter().fold(none, |(lo, hi), (at, reach)| {
        (lo.min(at - *reach), hi.max(at + *reach))
    });
    let middle = (lo + hi) / 2.0;
    let reach = balls.iter().map(|(at, r)| at.distance(middle) + r);
    (middle, reach.fold(0.0, f32::max))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many things of three models here and there, with balls of half a metre around them.
    fn many() -> Vec<Loose> {
        let part = |i: usize, by: f64| ((i as f64 * by).fract() * 200.0 - 100.0) as f32;
        let one = |i: usize| Loose {
            model: i % 3,
            casts: i % 2,
            middle: [part(i, 0.618), part(i, 0.414) / 10.0, part(i, 0.777)],
            turn: [0.0, 0.0, 0.0, 1.0],
            size: [1.0; 3],
            dark: 0.0,
            own: false,
            bend: Default::default(),
        };
        (0..20_000).map(one).collect()
    }

    fn ball(thing: &Loose) -> Option<Ball> {
        Some((thing.middle.into(), 0.5))
    }

    #[test]
    fn all_that_a_view_sees_is_drawn_and_much_else_is_not() {
        let things = many();
        let (still, orders) = Still::new(&things, &[things.len()], ball);
        let [seen, casts] =
            orders.map(|o| -> Vec<Loose> { o.into_iter().map(|i| things[i as usize]).collect() });
        assert_eq!((seen.len(), casts.len()), (things.len(), things.len()));
        let to = Mat4::look_to_rh(Vec3::new(30.0, 2.0, 10.0), Vec3::X, Vec3::Y);
        let view = Mat4::perspective_rh_gl(0.8, 1.6, 0.05, 500.0) * to;
        let light = Mat4::orthographic_rh_gl(-20.0, 20.0, -20.0, 20.0, -40.0, 20.0) * to;
        for (all, runs, matrix, of) in [
            (
                &seen,
                still.seen(view),
                view,
                (|t| t.model) as fn(&Loose) -> usize,
            ),
            (&casts, still.casts(light), light, |t| t.casts),
        ] {
            let mut drawn = vec![false; all.len()];
            for run in &runs {
                for i in run.first..run.first + run.count {
                    assert_eq!(of(&all[i]), run.model);
                    assert!(!std::mem::replace(&mut drawn[i], true), "drawn twice");
                }
            }
            for (thing, drawn) in all.iter().zip(&drawn) {
                let at = matrix.project_point3(thing.middle.into());
                let w = matrix.row(3).dot(Vec3::from(thing.middle).extend(1.0));
                let inside = w > 0.0 && at.abs().max_element() <= 1.0;
                assert!(*drawn || !inside, "{thing:?} is missing");
            }
            let count = drawn.iter().filter(|d| **d).count();
            assert!(count * 2 < all.len(), "{count} of {}", all.len());
        }
    }

    #[test]
    fn groups_know_where_their_things_are() {
        let things = many();
        // One of them is empty, and one thing has no ball.
        let ends = [5000, 5000, 12_345, things.len()];
        let missing = things[6000];
        let ball = |t: &Loose| ball(t).filter(|_| *t != missing);
        let (still, orders) = Still::new(&things, &ends, ball);
        let mut first = 0;
        for (number, end) in ends.into_iter().enumerate() {
            let own = things[first..end].iter().filter(|t| **t != missing);
            let found: Vec<&Loose> = still.group(number).map(|(t, _)| t).collect();
            assert_eq!(found, own.collect::<Vec<_>>());
            for (thing, at) in still.group(number) {
                for (order, at) in orders.iter().zip(at) {
                    assert_eq!(things[order[at as usize] as usize], *thing);
                }
            }
            first = end;
        }
        assert_eq!(still.group(ends.len()).count(), 0);
        assert_eq!(Still::default().group(0).count(), 0);
    }

    #[test]
    fn the_ends_are_those_of_all() {
        let things = many();
        let (still, _) = Still::new(&things, &[], ball);
        for along in [
            Vec3::X,
            Vec3::new(0.3, -2.0, 0.7),
            Vec3::new(-1.0, 0.1, 1.0),
        ] {
            let deep = |t: &Loose| along.dot(t.middle.into());
            let ends: Vec<f32> = still.ends(along).map(|(at, _)| along.dot(at)).collect();
            let low = things.iter().map(deep).fold(f32::MAX, f32::min);
            let high = things.iter().map(deep).fold(f32::MIN, f32::max);
            assert_eq!(ends, [low, high]);
        }
        assert_eq!(Still::default().ends(Vec3::X).count(), 0);
    }
}
