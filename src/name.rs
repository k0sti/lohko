//! Names that do not depend on the octree they were made in, for storing nodes
//! and finding them again.

use std::collections::HashMap;

use crate::{Link, Node, Octree, Transform};

/// What the caller's hash gives, such as SHA-256.
pub type Id = [u8; 32];

/// A node's name, and how it is turned from the way that was named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Name {
    pub id: Id,
    pub turn: Transform,
}

/// The names of an octree's nodes, kept so that only new nodes are hashed.
///
/// Equal nodes have equal names in any octree of the same [`crate::Symmetry`],
/// also when some of them are stored elsewhere. Two kinds may have several:
/// nodes that contain themselves, if they were defined in different ways, and
/// placed nodes, which are named as they are and not as they look when opened.
#[derive(Default)]
pub struct Names {
    /// The id, and the turn from how the node is stored to how it was named.
    known: HashMap<usize, (Id, Transform)>,
    swept: u64,
}

impl Names {
    /// `hash` must be the same function every time.
    pub fn name(&mut self, tree: &Octree, link: Link, hash: &dyn Fn(&[u8]) -> Id) -> Name {
        if self.swept != tree.swept {
            self.known.clear();
            self.swept = tree.swept;
        }
        if !self.known.contains_key(&link.index()) {
            for group in tree.groups(link) {
                if self.known.contains_key(&group[0]) {
                    continue;
                }
                let named: Vec<_> = if tree.endless(&group) {
                    let named = group.iter().map(|&id| self.endless(tree, &group, id));
                    named.collect()
                } else {
                    vec![self.single(tree, group[0])]
                };
                for (id, (bytes, turn)) in group.into_iter().zip(named) {
                    let name = match tree.node(Link::new(id as u32, Transform::IDENTITY)) {
                        Node::Remote { id, .. } => (id, Transform::IDENTITY),
                        _ => (hash(&bytes), turn),
                    };
                    self.known.insert(id, name);
                }
            }
        }
        let (id, named) = self.known[&link.index()];
        Name {
            id,
            turn: relative(tree, link, named),
        }
    }

    /// The symmetries of a node, seen from the way it was named.
    pub(crate) fn symmetries(&self, tree: &Octree, id: usize) -> u64 {
        let named = self.known[&id].1;
        each(tree.symmetries(id)).fold(0, |all, t| {
            all | 1 << named.after(t).after(named.inverse()).code()
        })
    }

    fn put(&self, tree: &Octree, link: Link, out: &mut Vec<u8>) {
        let (id, named) = self.known[&link.index()];
        out.extend(id);
        out.push(relative(tree, link, named).code());
    }

    /// The lowest of a node's turned forms in bytes.
    fn single(&self, tree: &Octree, id: usize) -> (Vec<u8>, Transform) {
        let form = |turn: Transform| {
            let mut out = Vec::new();
            match tree.node(Link::new(id as u32, turn)) {
                Node::Empty => out.push(0),
                Node::Solid(material) => {
                    out.push(1);
                    out.extend(material.to_le_bytes());
                }
                Node::Cut(surface) => {
                    out.push(2);
                    out.extend(surface.to_bytes());
                }
                Node::Branch(children) => {
                    out.push(3);
                    children.iter().for_each(|c| self.put(tree, *c, &mut out));
                }
                Node::Placed(placed) => {
                    out.extend([4, placed.size, placed.cell]);
                    placed.at.iter().for_each(|v| out.extend(v.to_le_bytes()));
                    self.put(tree, placed.link, &mut out);
                }
                Node::Remote { .. } => {}
            }
            (out, turn)
        };
        let forms = tree.group().iter().map(|t| form(*t));
        forms.min().expect("the identity at least")
    }

    /// A node that leads to itself: the way through its group from there, where
    /// nodes are numbered as they are met.
    fn endless(&self, tree: &Octree, group: &[usize], start: usize) -> (Vec<u8>, Transform) {
        let form = |turn: Transform| {
            let mut out = vec![5];
            let mut met = vec![(start, turn)];
            let mut next = 0;
            while let Some(&(id, turn)) = met.get(next) {
                next += 1;
                let children = tree.children(Link::new(id as u32, turn));
                for child in children.expect("a branch") {
                    if !group.contains(&child.index()) {
                        out.push(0);
                        self.put(tree, child, &mut out);
                        continue;
                    }
                    let at = met.iter().position(|m| m.0 == child.index());
                    let at = at.unwrap_or_else(|| {
                        met.push((child.index(), child.turn()));
                        met.len() - 1
                    });
                    out.push(1);
                    out.extend((at as u32).to_le_bytes());
                    out.push(relative(tree, child, met[at].1).code());
                }
            }
            (out, turn)
        };
        let forms = tree.group().iter().map(|t| form(*t));
        forms.min().expect("the identity at least")
    }
}

pub(crate) fn each(transforms: u64) -> impl Iterator<Item = Transform> {
    Transform::all().filter(move |t| transforms >> t.code() & 1 == 1)
}

/// The first turn that takes a node from the way `named` turns it to the way
/// `link` does.
fn relative(tree: &Octree, link: Link, named: Transform) -> Transform {
    let back = named.inverse();
    each(tree.symmetries(link.index()))
        .map(|same| link.turn().after(same).after(back))
        .min()
        .expect("the identity at least")
}
