//! Nodes as bytes. A pack may leave out what is far below: what it leaves out
//! is named, with how it looks, and can be put in later.

use std::collections::{HashMap, HashSet};

use crate::{
    Id, Link, Names, Node, Octree, Part, Symmetry, Transform,
    name::each,
    octree::{Look, Side},
    surface::Surface,
};

const MAGIC: &[u8; 5] = b"LOHK\x01";
const SOLID: u8 = 1;
const CUT: u8 = 2;
const BRANCH: u8 = 3;
const PLACED: u8 = 4;
const ENDLESS: u8 = 5;
const REMOTE: u8 = 6;

/// These bytes are not a pack, or one for another [`Symmetry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken;

fn put_number(out: &mut Vec<u8>, mut v: u64) {
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

pub(crate) struct Bytes<'a>(pub &'a [u8]);

impl Bytes<'_> {
    pub fn take<const N: usize>(&mut self) -> Result<[u8; N], Broken> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(Broken)?;
        self.0 = rest;
        Ok(*taken)
    }

    fn byte(&mut self) -> Result<u8, Broken> {
        Ok(self.take::<1>()?[0])
    }

    fn number(&mut self) -> Result<u64, Broken> {
        let mut v = 0;
        for shift in (0..63).step_by(7) {
            let byte = self.byte()?;
            v |= ((byte & 127) as u64) << shift;
            if byte < 128 {
                return Ok(v);
            }
        }
        Err(Broken)
    }

    /// A place among the nodes so far, and a turn.
    fn link(&mut self) -> Result<(usize, Transform), Broken> {
        let v = self.number()?;
        let turn = Transform::from_code((v & 63) as u8).ok_or(Broken)?;
        Ok(((v >> 6) as usize, turn))
    }

    fn surface(&mut self) -> Result<Surface, Broken> {
        Surface::from_bytes(self.take()?).ok_or(Broken)
    }
}

fn code(symmetry: Symmetry) -> u8 {
    match symmetry {
        Symmetry::None => 0,
        Symmetry::Upright => 1,
        Symmetry::All => 2,
    }
}

impl Octree {
    /// `roots` and what is up to `levels` below them. Nodes further down are
    /// named instead, except leaves. Nodes that lead to each other stay
    /// together. `hash` as for [`Names::name`].
    pub fn save(
        &self,
        roots: &[Link],
        levels: usize,
        names: &mut Names,
        hash: &dyn Fn(&[u8]) -> Id,
    ) -> Vec<u8> {
        let mut near: HashSet<usize> = roots.iter().map(|r| r.index()).collect();
        let mut last: Vec<usize> = near.iter().copied().collect();
        for _ in 0..levels {
            let mut next = Vec::new();
            for id in last {
                let below = self.below(id).iter().map(|c| c.index());
                next.extend(below.filter(|c| near.insert(*c)));
            }
            last = next;
        }
        let (mut groups, mut listed) = (Vec::new(), HashSet::new());
        for root in roots {
            names.name(self, *root, hash);
            let new = self.groups(*root).into_iter();
            groups.extend(new.filter(|g| listed.insert(g[0])));
        }
        let plain = |id: usize| Link::new(id as u32, Transform::IDENTITY);
        let leaf = |id: usize| self.below(id).is_empty();
        groups.retain(|group| leaf(group[0]) || group.iter().any(|id| near.contains(id)));
        let whole: HashSet<usize> = groups.iter().flatten().copied().collect();

        let mut out = MAGIC.to_vec();
        out.push(code(self.symmetry));
        // Place of a node, and if it is named, the turn to the named way.
        let mut places = HashMap::from([(0, 0)]);
        let mut body = Vec::new();
        let mut entries = 0;
        for group in groups {
            if group[0] == 0 {
                continue;
            }
            for child in group.iter().flat_map(|id| self.below(*id)) {
                let id = child.index();
                if whole.contains(&id) || places.contains_key(&id) {
                    continue;
                }
                let name = names.name(self, plain(id), hash);
                body.push(REMOTE);
                body.extend(name.id);
                body.extend(&names.symmetries(self, id).to_le_bytes()[..6]);
                // The way it was named is `name.turn` back from here.
                let look = self.look(self.turned(plain(id), name.turn.inverse()));
                body.extend(look.material.unwrap_or(0).to_le_bytes());
                body.push(look.surface.is_some() as u8);
                look.surface.iter().for_each(|s| body.extend(s.to_bytes()));
                places.insert(id, places.len() as u64);
                entries += 1;
            }
            for id in &group {
                places.insert(*id, places.len() as u64);
            }
            let mut put = |body: &mut Vec<u8>, link: Link| {
                let id = link.index();
                let turn = if whole.contains(&id) {
                    link.turn()
                } else {
                    names.name(self, link, hash).turn
                };
                put_number(body, places[&id] << 6 | turn.code() as u64);
            };
            entries += 1;
            if self.endless(&group) {
                body.push(ENDLESS);
                put_number(&mut body, group.len() as u64);
                for &id in &group {
                    self.below(id).iter().for_each(|c| put(&mut body, *c));
                    let surface = self.surface(plain(id)).expect("nodes in cycles have one");
                    body.extend(surface.to_bytes());
                }
                continue;
            }
            match self.node(plain(group[0])) {
                Node::Empty => {}
                Node::Solid(material) => {
                    body.push(SOLID);
                    body.extend(material.to_le_bytes());
                }
                Node::Cut(surface) => {
                    body.push(CUT);
                    body.extend(surface.to_bytes());
                }
                Node::Branch(children) => {
                    body.push(BRANCH);
                    children.iter().for_each(|c| put(&mut body, *c));
                }
                Node::Placed(placed) => {
                    body.extend([PLACED, placed.size, placed.cell]);
                    placed.at.iter().for_each(|v| body.extend(v.to_le_bytes()));
                    put(&mut body, placed.link);
                    // What it shows may be left out.
                    let surface = self.surface(plain(group[0]));
                    body.push(surface.is_some() as u8);
                    surface.iter().for_each(|s| body.extend(s.to_bytes()));
                }
                Node::Remote { id, .. } => {
                    body.push(REMOTE);
                    body.extend(id);
                    body.extend(&self.symmetries(group[0]).to_le_bytes()[..6]);
                    let look = self.look(plain(group[0]));
                    body.extend(look.material.unwrap_or(0).to_le_bytes());
                    body.push(look.surface.is_some() as u8);
                    look.surface.iter().for_each(|s| body.extend(s.to_bytes()));
                }
            }
        }
        put_number(&mut out, entries);
        out.extend(body);
        put_number(&mut out, roots.len() as u64);
        for root in roots {
            put_number(
                &mut out,
                places[&root.index()] << 6 | root.turn().code() as u64,
            );
        }
        out
    }

    /// The roots of a pack. Names are not checked: compare those of the roots
    /// with what was asked for. How left out nodes look, and which turns leave
    /// them as they are, is as the pack says. Surfaces are worked out again, and
    /// may differ from the saved node's by a rounding step.
    pub fn load(&mut self, pack: &[u8]) -> Result<Vec<Link>, Broken> {
        let mut bytes = Bytes(pack);
        let roots = self.load_from(&mut bytes)?;
        if bytes.0.is_empty() {
            Ok(roots)
        } else {
            Err(Broken)
        }
    }

    /// Can these be all the turns that leave a node as it is?
    fn is_group(&self, turns: u64) -> bool {
        let has = |t: Transform| turns >> t.code() & 1 == 1;
        let allowed = self.group().iter().fold(0, |all, t| all | 1u64 << t.code());
        has(Transform::IDENTITY)
            && turns & !allowed == 0
            && each(turns).all(|a| each(turns).all(|b| has(a.after(b))))
    }

    pub(crate) fn load_from(&mut self, bytes: &mut Bytes) -> Result<Vec<Link>, Broken> {
        if bytes.take()? != *MAGIC || bytes.byte()? != code(self.symmetry) {
            return Err(Broken);
        }
        let mut links = vec![Link::EMPTY];
        for _ in 0..bytes.number()? {
            let known = |tree: &Self, links: &[Link], (at, turn): (usize, Transform)| {
                let link = links.get(at).ok_or(Broken)?;
                Ok(tree.turned(*link, turn))
            };
            let link = match bytes.byte()? {
                SOLID => self.solid(u16::from_le_bytes(bytes.take()?)),
                CUT => {
                    let surface = bytes.surface()?;
                    self.side(Side::Cut(surface), surface.material)
                }
                BRANCH => {
                    let mut children = [Link::EMPTY; 8];
                    for child in &mut children {
                        *child = known(self, &links, bytes.link()?)?;
                    }
                    self.branch(children)
                }
                PLACED => {
                    let [size, cell] = bytes.take()?;
                    let mut at = [0; 3];
                    for v in &mut at {
                        *v = i32::from_le_bytes(bytes.take()?).into();
                    }
                    let link = known(self, &links, bytes.link()?)?;
                    if cell > size {
                        return Err(Broken);
                    }
                    let surface = match bytes.byte()? {
                        0 => None,
                        1 => Some(bytes.surface()?),
                        _ => return Err(Broken),
                    };
                    let known = self.len();
                    let link = self.window(link, size, at, cell).ok_or(Broken)?;
                    if link.index() >= known {
                        self.look_placed(link, surface);
                    }
                    link
                }
                ENDLESS => {
                    let count = bytes.number()?;
                    // Each takes more bytes than this.
                    if count == 0 || count > bytes.0.len() as u64 / 18 {
                        return Err(Broken);
                    }
                    let count = count as usize;
                    let (mut nodes, mut surfaces) = (Vec::new(), Vec::new());
                    for _ in 0..count {
                        let mut parts = [Part::Known(Link::EMPTY); 8];
                        for part in &mut parts {
                            let (at, turn) = bytes.link()?;
                            *part = match at.checked_sub(links.len()) {
                                Some(new) if new < count => Part::New(new, turn),
                                _ => Part::Known(known(self, &links, (at, turn))?),
                            };
                        }
                        nodes.push(parts);
                        surfaces.push(bytes.surface()?);
                    }
                    let material = surfaces[0].material;
                    links.extend(self.defined(&nodes, material, |_| surfaces));
                    continue;
                }
                REMOTE => {
                    let id = bytes.take()?;
                    let [a, b, c, d, e, f] = bytes.take()?;
                    let symmetries = u64::from_le_bytes([a, b, c, d, e, f, 0, 0]);
                    if !self.is_group(symmetries) {
                        return Err(Broken);
                    }
                    let material = u16::from_le_bytes(bytes.take()?);
                    let look = match bytes.byte()? {
                        0 => Look::solid(material),
                        1 => Look {
                            material: Some(material),
                            ..Look::of(Side::Cut(bytes.surface()?), material)
                        },
                        _ => return Err(Broken),
                    };
                    self.remote(id, look, symmetries)
                }
                _ => return Err(Broken),
            };
            links.push(link);
        }
        let count = bytes.number()?;
        let mut roots = Vec::new();
        for _ in 0..count {
            let (at, turn) = bytes.link()?;
            roots.push(self.turned(*links.get(at).ok_or(Broken)?, turn));
        }
        Ok(roots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Octree, Symmetry};

    #[test]
    fn placed_nodes_too_deep_in_each_other_are_refused() {
        let mut pack = b"LOHK\x01\x00\x03".to_vec();
        // One that is elsewhere, a part of it 31 levels up, and a part of that.
        pack.push(REMOTE);
        pack.extend([7; 32]);
        pack.extend([1, 0, 0, 0, 0, 0, 1, 0, 0]);
        pack.extend([PLACED, 31, 0]);
        pack.extend([255; 12]);
        pack.extend([64, 0]);
        pack.extend([PLACED, 1, 0]);
        pack.extend([0; 12]);
        pack.extend([0x80, 1, 0]);
        pack.extend([1, 64]);
        assert_eq!(Octree::new(Symmetry::None).load(&pack).err(), Some(Broken));
    }
}
