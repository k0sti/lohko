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

    /// Learns what there is now. Whether the renderer should get all anew: when much is new, when
    /// something of it moves or is `apart`, or when the eye is far from where it was.
    pub fn look(&mut self, far: &[Far], apart: &BTreeSet<Id>, eye: DVec3) -> bool {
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
        fresh > FRESH || is_far || !self.poses.iter().all(as_it_was)
    }

    /// Takes all that stands, after [`Self::look`]. Gives the groups in their order, all shown.
    pub fn take<'a>(
        &mut self,
        far: &'a [Far],
        apart: &BTreeSet<Id>,
        eye: DVec3,
    ) -> Vec<(DMat4, &'a [Plain])> {
        let stands = |f: &&Far| !apart.contains(&f.of) && self.nodes[&f.of].pictures >= STOOD;
        let own: Vec<&Far> = far.iter().filter(stands).collect();
        self.around = eye.round();
        self.poses = own.iter().map(|f| (f.of, f.pose)).collect();
        (self.groups, self.chunks, self.hidden) = Default::default();
        let mut all = Vec::new();
        for far in own {
            for (chunk, plain) in far.chunks.iter() {
                self.groups.insert(address(plain), self.chunks.len());
                self.chunks.push(plain.clone());
                all.push((at_chunk(far.pose, chunk), &plain[..]));
            }
        }
        for far in far {
            let (new, gone) = self.changes(far, None);
            let node = self.nodes.get_mut(&far.of).expect("it was looked at");
            (node.new, node.gone) = (new, gone);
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
            bend: side.bend,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    impl Screen {
        /// Draws a picture, and sees that each chunk that isn't near is there once, in its place.
        fn draw(&mut self, far: &[Far], apart: &BTreeSet<Id>, eye: DVec3, always: bool) {
            if self.kept.look(far, apart, eye) || always {
                let own = self.kept.take(far, apart, eye);
                let group =
                    |(pose, plain): (DMat4, &[Plain])| (pose, plain.as_ptr() as usize, true);
                self.groups = own.into_iter().map(group).collect();
                self.taken += 1;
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
}
