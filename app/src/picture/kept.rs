//! Which flat sides of blocks the renderer keeps, so that most of a large world costs nothing in a
//! picture.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use glam::{DMat4, DVec3};
use lohko_render::models::Loose;

use crate::{grid::Corner as Voxel, models::VOXELS, tree::Id};

use super::{
    TOGETHER,
    walls::{Chunked, Far, Plain},
};
use crate::quick::Quickly;

/// A node that has moved is drawn piece by piece for so many pictures. It may move on.
const STOOD: u32 = 30;
/// Up to so many sides wait to be given to the renderer, as that takes a while.
const FRESH: usize = 6000;

#[derive(Default)]
pub(super) struct Kept {
    /// The place that all are around, near the first eye when they were taken.
    pub around: DVec3,
    /// The nodes that they are of, and where these were.
    poses: BTreeMap<Id, DMat4>,
    /// The groups of the renderer: a chunk each, by its address, which none can take over while it
    /// is in `chunks`.
    groups: Quickly<usize, usize>,
    chunks: Vec<Rc<Vec<Plain>>>,
    /// The number of the first group of each batch, and how many sides it has.
    batches: Vec<(usize, usize)>,
    hidden: BTreeSet<usize>,
    nodes: BTreeMap<Id, Stood>,
}

/// What a node had in the last picture.
struct Stood {
    pose: DMat4,
    /// How many pictures it has been there.
    pictures: u32,
    chunks: Rc<Chunked>,
    /// Places in `chunks` of those that the renderer doesn't have.
    new: Vec<usize>,
    /// Groups of the renderer that are no longer there.
    gone: Vec<usize>,
}

/// What the renderer should get.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Wants {
    Nothing,
    /// What is new, beside what it has.
    More,
    /// All of it anew.
    All,
}

/// Flat sides of a chunk that the renderer doesn't keep.
pub(super) struct Rest<'a> {
    pub of: Id,
    /// From metres around the corner of the chunk to metres in the world.
    pub pose: DMat4,
    pub plain: &'a Rc<Vec<Plain>>,
}

impl Rest<'_> {
    pub fn count(&self) -> usize {
        count(self.plain)
    }
}

fn count(plain: &[Plain]) -> usize {
    plain.iter().map(|p| p.all.len()).sum()
}

fn address(plain: &Rc<Vec<Plain>>) -> usize {
    Rc::as_ptr(plain) as usize
}

impl Kept {
    pub fn any(&self) -> bool {
        !self.chunks.is_empty()
    }

    /// Learns what there is now. The renderer should get more when much is new. It should get all
    /// anew when something of it moves or is `apart`, when the eye is far from where it was, or when
    /// much of it is no longer there.
    pub fn look(&mut self, far: &[Far], apart: &BTreeSet<Id>, eye: DVec3) -> Wants {
        let mut fresh = 0;
        let mut before = std::mem::take(&mut self.nodes);
        for far in far {
            let old = before.remove(&far.of);
            let pictures = match &old {
                Some(old) if old.pose == far.pose => old.pictures.saturating_add(1),
                Some(_) => 0,
                None => STOOD,
            };
            let (new, gone) = match old {
                Some(old) if Rc::ptr_eq(&old.chunks, &far.chunks) => (old.new, old.gone),
                old => self.changes(far, old.as_ref()),
            };
            if pictures >= STOOD && !apart.contains(&far.of) {
                let sides = new.iter().map(|i| count(&far.chunks[*i].1));
                fresh += sides.sum::<usize>();
            }
            let stood = Stood {
                pose: far.pose,
                pictures,
                chunks: far.chunks.clone(),
                new,
                gone,
            };
            self.nodes.insert(far.of, stood);
        }
        let as_it_was = |(id, pose): (&Id, &DMat4)| {
            self.nodes.get(id).is_some_and(|n| n.pose == *pose) && !apart.contains(id)
        };
        let is_far = self.any() && self.around.distance(eye) >= TOGETHER;
        if is_far || !self.poses.iter().all(as_it_was) {
            return Wants::All;
        }
        if fresh <= FRESH {
            return Wants::Nothing;
        }
        let gone = self.nodes.values().flat_map(|n| &n.gone);
        let gone: usize = gone.map(|g| count(&self.chunks[*g])).sum();
        let kept: usize = self.batches.iter().map(|(_, sides)| sides).sum();
        if self.batches.is_empty() || gone * 2 > kept {
            Wants::All
        } else {
            Wants::More
        }
    }

    /// Takes all that stands, after [`Self::look`]. Gives the groups in their order, all shown.
    pub fn take<'a>(
        &mut self,
        far: &'a [Far],
        apart: &BTreeSet<Id>,
        eye: DVec3,
    ) -> Vec<(DMat4, &'a [Plain])> {
        self.around = eye.round();
        self.poses.clear();
        self.batches.clear();
        self.add(far, apart, 0)
    }

    /// Takes what is new, with the last batches if they are not much larger, so that there are never
    /// many, and each side is only seldom taken again. Gives how many batches stay as they are, and
    /// the groups after those.
    pub fn take_more<'a>(
        &mut self,
        far: &'a [Far],
        apart: &BTreeSet<Id>,
    ) -> (usize, Vec<(DMat4, &'a [Plain])>) {
        let stood = far.iter().filter(|f| self.stands(f, apart));
        let new = stood.flat_map(|f| self.nodes[&f.of].new.iter().map(|i| &f.chunks[*i].1));
        let mut sides: usize = new.map(|plain| count(plain)).sum();
        let mut first = self.chunks.len();
        while let Some((begin, own)) = self.batches.pop_if(|(_, own)| *own <= 2 * sides) {
            (first, sides) = (begin, sides + own);
        }
        (self.batches.len(), self.add(far, apart, first))
    }

    fn stands(&self, far: &Far, apart: &BTreeSet<Id>) -> bool {
        !apart.contains(&far.of) && self.nodes[&far.of].pictures >= STOOD
    }

    /// A batch of all that stands and is not in the groups before `first`, which stay.
    fn add<'a>(
        &mut self,
        far: &'a [Far],
        apart: &BTreeSet<Id>,
        first: usize,
    ) -> Vec<(DMat4, &'a [Plain])> {
        self.groups.retain(|_, group| *group < first);
        self.chunks.truncate(first);
        self.hidden.retain(|group| *group < first);
        let (mut all, mut sides) = (Vec::new(), 0);
        for far in far
            .iter()
            .filter(|f| self.stands(f, apart))
            .collect::<Vec<_>>()
        {
            self.poses.insert(far.of, far.pose);
            for (chunk, plain) in far.chunks.iter() {
                if self.groups.contains_key(&address(plain)) {
                    continue;
                }
                self.groups.insert(address(plain), self.chunks.len());
                self.chunks.push(plain.clone());
                sides += count(plain);
                all.push((at_chunk(far.pose, chunk), &plain[..]));
            }
        }
        self.batches.push((first, sides));
        for far in far {
            let (new, _) = self.changes(far, None);
            let node = self.nodes.get_mut(&far.of).expect("it was looked at");
            node.new = new;
            node.gone.retain(|group| *group < first);
        }
        all
    }

    /// Groups that are to be hidden, or shown again, since the last time, and all that is in none.
    pub fn show<'a>(&mut self, far: &'a [Far]) -> (Vec<(usize, bool)>, Vec<Rest<'a>>) {
        let (mut hidden, mut rest) = (BTreeSet::new(), Vec::new());
        for far in far {
            let node = &self.nodes[&far.of];
            hidden.extend(&node.gone);
            for chunk in &far.near {
                let at = far.chunks.binary_search_by_key(chunk, |(c, _)| *c);
                let plain = at.ok().map(|i| address(&far.chunks[i].1));
                hidden.extend(plain.and_then(|p| self.groups.get(&p)));
            }
            for (chunk, plain) in node.new.iter().map(|i| &far.chunks[*i]) {
                if far.near.binary_search(chunk).is_err() {
                    rest.push(Rest {
                        of: far.of,
                        pose: at_chunk(far.pose, chunk),
                        plain,
                    });
                }
            }
        }
        let turned = hidden.symmetric_difference(&self.hidden);
        let turned = turned.map(|g| (*g, !hidden.contains(g))).collect();
        self.hidden = hidden;
        (turned, rest)
    }

    /// Chunks of a node that the renderer doesn't have, and groups of what it was that are gone.
    fn changes(&self, far: &Far, old: Option<&Stood>) -> (Vec<usize>, Vec<usize>) {
        let group = |plain: &Rc<Vec<Plain>>| self.groups.get(&address(plain)).copied();
        let (mut new, mut there) = (Vec::new(), BTreeSet::new());
        for (i, (_, plain)) in far.chunks.iter().enumerate() {
            match group(plain) {
                Some(group) => _ = there.insert(group),
                None => new.push(i),
            }
        }
        let Some(old) = old else {
            return (new, Vec::new());
        };
        let before = old.chunks.iter().filter_map(|(_, plain)| group(plain));
        let gone = before.chain(old.gone.iter().copied());
        (new, gone.filter(|g| !there.contains(g)).collect())
    }
}

/// From metres around the corner of a chunk to metres in the world.
pub(super) fn at_chunk(node: DMat4, chunk: &Voxel) -> DMat4 {
    node * DMat4::from_translation(DVec3::from(chunk.map(f64::from)) / VOXELS)
}

/// Flat sides of a chunk around a place, once it is known where their models are.
pub(super) fn loose_far(pose: DMat4, plain: &[Plain], middle: DVec3, all: &mut Vec<Loose>) {
    let from = DMat4::from_translation(-middle) * pose;
    let (scale, turn, at) = from.as_mat4().to_scale_rotation_translation();
    for plain in plain {
        let (_, [model, casts]) = plain.known.get();
        all.extend(plain.all.iter().map(|side| Loose {
            model,
            casts,
            middle: (at + turn * (side.at * scale)).to_array(),
            turn: turn.to_array(),
            size: (side.size * scale).to_array(),
            dark: 0.0,
            own: false,
            block: true,
            bend: side.bend,
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use glam::Vec3;
    use lohko_models::Model;
    use lohko_render::models::Bend;

    use super::{super::walls::Side, *};
    use crate::{models::Made, solids::Shapes};

    /// A chunk with no sides is enough, as only its address counts here.
    fn chunk(x: i32) -> (Voxel, Rc<Vec<Plain>>) {
        ([x, 0, 0], Rc::new(Vec::new()))
    }

    /// A renderer that only knows which of its groups are shown.
    #[derive(Default)]
    struct Screen {
        kept: Kept,
        groups: Vec<(DMat4, usize, bool)>,
        taken: usize,
        /// Sides that came in further batches.
        added: usize,
    }

    impl Screen {
        /// Draws a picture, and sees that each chunk that isn't near is there once, in its place.
        fn draw(&mut self, far: &[Far], apart: &BTreeSet<Id>, eye: DVec3, always: bool) {
            let wants = self.kept.look(far, apart, eye);
            let group = |(pose, plain): (DMat4, &[Plain])| (pose, plain.as_ptr() as usize, true);
            if wants == Wants::All || always {
                let own = self.kept.take(far, apart, eye);
                self.groups = own.into_iter().map(group).collect();
                self.taken += 1;
            } else if wants == Wants::More {
                let (batches, own) = self.kept.take_more(far, apart);
                assert_eq!(self.kept.batches.len(), batches + 1);
                self.groups.truncate(self.kept.batches[batches].0);
                self.groups.extend(own.into_iter().map(group));
                self.added += self.kept.batches[batches].1;
            }
            let count = self.kept.chunks.len();
            assert_eq!(self.groups.len(), count);
            let (turned, rest) = self.kept.show(far);
            for (group, shows) in turned {
                assert_ne!(self.groups[group].2, shows, "it was so already");
                self.groups[group].2 = shows;
            }
            let shown = (0..count).filter(|i| self.groups[*i].2);
            let shown = shown.map(|i| (self.groups[i].0, address(&self.kept.chunks[i])));
            let rest = rest.iter().map(|r| (r.pose, address(r.plain)));
            let mut seen: Vec<_> = shown.chain(rest).collect();
            let wanted = far.iter().flat_map(|f| {
                let own = f.chunks.iter().filter(|(c, _)| !f.near.contains(c));
                own.map(|(c, plain)| (at_chunk(f.pose, c), address(plain)))
            });
            let mut wanted: Vec<_> = wanted.collect();
            seen.sort_by_key(|(_, at)| *at);
            wanted.sort_by_key(|(_, at)| *at);
            assert_eq!(seen, wanted);
        }
    }

    #[test]
    fn each_chunk_is_drawn_once_whatever_changes() {
        let mut screen = Screen::default();
        let none = BTreeSet::new();
        let mut land: Chunked = (0..20).map(chunk).collect();
        let ship: Rc<Chunked> = Rc::new((0..5).map(chunk).collect());
        let node = |of, x: f64, chunks: &Rc<Chunked>, near: &[i32]| Far {
            of: Id(of),
            pose: DMat4::from_translation(DVec3::X * x),
            chunks: chunks.clone(),
            near: near.iter().map(|x| [*x, 0, 0]).collect(),
        };
        let mut now = Rc::new(land.clone());
        let mut far = vec![node(1, 0.0, &now, &[]), node(2, 0.0, &ship, &[])];
        screen.draw(&far, &none, DVec3::ZERO, true);
        assert_eq!(screen.kept.chunks.len(), 25);
        // One walks, and what is near changes.
        for near in [&[3, 4, 5][..], &[4, 5, 6], &[6], &[]] {
            far[0] = node(1, 0.0, &now, near);
            screen.draw(&far, &none, DVec3::ZERO, false);
        }
        // Blocks change, also near ones, and some chunks come and go.
        for i in 0..6 {
            land[i] = chunk(i as i32);
            land.remove(10);
            land.push(chunk(100 + i as i32));
            now = Rc::new(land.clone());
            far[0] = node(1, 0.0, &now, &[2, 3]);
            screen.draw(&far, &none, DVec3::ZERO, false);
        }
        assert_eq!(screen.taken, 1);
        // What moves is taken out once, and comes back when it has stood for a while.
        for i in 0..10 {
            far[1] = node(2, f64::from(i.min(4)), &ship, &[]);
            screen.draw(&far, &none, DVec3::ZERO, false);
        }
        assert_eq!((screen.taken, screen.kept.chunks.len()), (2, 20));
        for _ in 0..STOOD {
            screen.draw(&far, &none, DVec3::ZERO, false);
        }
        screen.draw(&far, &none, DVec3::ZERO, true);
        assert_eq!(screen.kept.chunks.len(), 25);
        // Not everyone sees the ship, and then it is gone, and the eye is elsewhere.
        screen.draw(&far, &BTreeSet::from([Id(2)]), DVec3::ZERO, false);
        assert_eq!(screen.kept.chunks.len(), 20);
        far.pop();
        screen.draw(&far, &none, DVec3::ZERO, false);
        let taken = screen.taken;
        screen.draw(&far, &none, DVec3::X * TOGETHER, false);
        assert_eq!(screen.taken, taken + 1);
        screen.draw(&[], &none, DVec3::ZERO, false);
        assert!(!screen.kept.any());
    }

    /// A chunk with so many sides.
    fn full(x: i32, sides: usize) -> (Voxel, Rc<Vec<Plain>>) {
        let model = Model {
            parts: Vec::new(),
            pieces: Vec::new(),
            voxels: 0,
        };
        let made = Rc::new(Made {
            number: 0,
            model,
            clips: BTreeMap::new(),
            shapes: Shapes::default(),
        });
        let side = Side {
            at: Vec3::ZERO,
            size: Vec3::ONE,
            bend: Bend::default(),
        };
        let plain = Plain {
            made: made.clone(),
            piece: 0,
            casts: made,
            known: Cell::default(),
            all: vec![side; sides],
        };
        ([x, 0, 0], Rc::new(vec![plain]))
    }

    #[test]
    fn what_comes_bit_by_bit_is_seldom_taken_again() {
        let mut screen = Screen::default();
        let none = BTreeSet::new();
        let mut land = Chunked::new();
        let draw = |screen: &mut Screen, land: &Chunked, near: Vec<Voxel>| {
            let far = [Far {
                of: Id(1),
                pose: DMat4::IDENTITY,
                chunks: Rc::new(land.clone()),
                near,
            }];
            screen.draw(&far, &none, DVec3::ZERO, false);
        };
        const TIMES: usize = 64;
        for i in 0..TIMES as i32 {
            land.extend([full(2 * i, FRESH), full(2 * i + 1, 1)]);
            // Someone walks after it.
            draw(&mut screen, &land, vec![[i, 0, 0]]);
            assert!(screen.kept.batches.len() < 8);
        }
        assert_eq!(screen.taken, 1);
        assert!(screen.added < 8 * TIMES * FRESH, "{}", screen.added);
        // Once most of it is others, nothing is left of what it was.
        for i in 0..TIMES {
            land[2 * i] = full(2 * i as i32, FRESH + 1);
            draw(&mut screen, &land, Vec::new());
        }
        let kept: usize = screen.kept.chunks.iter().map(|c| count(c)).sum();
        assert!(kept < 3 * TIMES * FRESH, "{kept}");
    }
}
