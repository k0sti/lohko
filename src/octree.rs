//! The world as a table of octree nodes. Equal nodes are stored once, whichever
//! way they are turned, and a node may contain itself, which makes slopes and
//! fractals that never end.

use std::{collections::HashMap, hash::Hash};

pub(crate) use crate::surface::Side;
use crate::{
    Address, Id, Symmetry, Transform,
    surface::{MOST_PIECES, Piece, Surface, unit},
};

/// A node in an [`Octree`], turned or flipped. Links from one octree are equal
/// if the nodes look the same, except that nodes which contain themselves may
/// be stored more than once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Link(u32);

const TURN_BITS: u32 = 6;

impl Link {
    pub const EMPTY: Self = Self(0);

    pub(crate) fn new(id: u32, turn: Transform) -> Self {
        assert!(
            id < 1 << (32 - TURN_BITS),
            "at most 2^26 nodes fit in an octree"
        );
        Self(id << TURN_BITS | turn.code() as u32)
    }

    /// Place in the octree's table.
    pub fn index(self) -> usize {
        (self.0 >> TURN_BITS) as usize
    }

    pub fn turn(self) -> Transform {
        Transform::from_code((self.0 & ((1 << TURN_BITS) - 1)) as u8).expect("made from a code")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Node {
    Empty,
    /// Index in the caller's material table.
    Solid(u16),
    /// Has finer cells that are not known, only how they look together.
    Cut(Surface),
    /// In octant order.
    Branch([Link; 8]),
    /// Shows a part of another node, or that node beside emptiness. Finer cells
    /// are worked out when asked for, see [`Octree::split`] and
    /// [`Octree::open`]. Until then it is a leaf with a surface.
    Placed(Placed),
    /// Stored elsewhere under this name, see [`crate::Names`]. `material` is
    /// what it looks made of.
    Remote {
        id: Id,
        material: u16,
    },
}

/// Another node over a cell, in units of which one at least is needed to place
/// it: the cell is `2^cell` units wide and the node `2^size`, never less than
/// the cell. Made by [`Octree::window`], which keeps it in simplest form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Placed {
    pub link: Link,
    /// Lowest corner of the node, seen from that of the cell.
    pub at: [i32; 3],
    pub size: u8,
    pub cell: u8,
}

/// How a node looks as a whole.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    /// None if there is no surface: all empty or all solid.
    pub surface: Option<Surface>,
    pub fill: f64,
    pub material: Option<u16>,
}

impl Look {
    pub const EMPTY: Self = Self {
        surface: None,
        fill: 0.0,
        material: None,
    };

    pub fn solid(material: u16) -> Self {
        Self {
            surface: None,
            fill: 1.0,
            material: Some(material),
        }
    }

    pub fn of(side: Side, material: u16) -> Self {
        match side {
            Side::Solid => Self::solid(material),
            Side::Empty => Self::EMPTY,
            Side::Cut(surface) => Self {
                surface: Some(surface),
                fill: surface.fill(),
                material: Some(surface.material),
            },
        }
    }
}

/// A child of a node that is being defined, see [`Octree::define`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Known(Link),
    /// One of the new nodes, by its place among them.
    New(usize, Transform),
}

/// A plane as `normal · x = distance`, solid where it is less.
pub type Plane = ([i32; 3], i32);

const EVERY_TURN: u64 = (1 << 48) - 1;

/// Finds nodes by their lowest turned form. Holds only links, as the nodes are
/// in the octree already.
#[derive(Default)]
struct Index {
    /// A power of two of them, `FREE` or the link that looks like the form.
    slots: Vec<u32>,
    used: usize,
}

const FREE: u32 = u32::MAX;

/// Boundary between persistent nodes and temporary edits in one octree.
pub struct Checkpoint {
    count: usize,
    swept: u64,
}

pub struct Octree {
    nodes: Vec<Node>,
    /// How branches look as a whole. None for those without empty parts and
    /// for other nodes.
    surfaces: Vec<Option<Surface>>,
    /// Per node, a place in `kinds`.
    symmetries: Vec<u8>,
    /// Sets of transforms that leave a node as it is, a bit for each. A cube
    /// has 98 such sets.
    kinds: Vec<u64>,
    group: Vec<Transform>,
    pub(crate) symmetry: Symmetry,
    index: Index,
    definitions: HashMap<(Vec<[Part; 8]>, u16), Vec<Link>>,
    convex: HashMap<(Vec<Plane>, u16), Link>,
    /// What placed nodes divide into, as far as asked for.
    pub(crate) opened: HashMap<usize, [Link; 8]>,
    /// Times that links changed.
    pub(crate) swept: u64,
}

/// Octant pairs that share a side, and the axis across it. The first is lower.
fn sides() -> impl Iterator<Item = (usize, usize, usize)> {
    (0..3).flat_map(|axis| {
        (0..8)
            .filter(move |i| i >> axis & 1 == 0)
            .map(move |i| (i, i | 1 << axis, axis))
    })
}

impl Octree {
    /// Nodes that differ only by a turn of `symmetry` are stored once.
    pub fn new(symmetry: Symmetry) -> Self {
        let mut tree = Self {
            nodes: vec![Node::Empty],
            surfaces: vec![None],
            symmetries: vec![0],
            kinds: vec![EVERY_TURN],
            group: symmetry.group(),
            symmetry,
            index: Index::default(),
            definitions: HashMap::new(),
            convex: HashMap::new(),
            opened: HashMap::new(),
            swept: 0,
        };
        tree.remember(&Node::Empty, Link::EMPTY);
        tree
    }

    /// The slot that holds a form, or else the free one where it belongs.
    fn slot(&self, form: &Node) -> usize {
        let mix = |hash: u64, word: u64| {
            (hash.rotate_left(23) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        };
        let hash = match form {
            Node::Empty => 0,
            Node::Solid(material) => mix(1, *material as u64),
            Node::Cut(surface) => surface.words().into_iter().fold(2, mix),
            Node::Branch(children) => children.chunks(2).fold(3, |hash, c| {
                mix(hash, (c[0].0 as u64) << 32 | c[1].0 as u64)
            }),
            Node::Placed(p) => {
                let [x, y, z] = p.at.map(|v| v as u32 as u64);
                let sizes = (p.size as u64) << 8 | p.cell as u64;
                [(p.link.0 as u64) << 32 | x, y << 32 | z, sizes]
                    .into_iter()
                    .fold(4, mix)
            }
            Node::Remote { id, .. } => id.chunks(8).fold(5, |hash, part| {
                mix(hash, u64::from_le_bytes(part.try_into().expect("8 bytes")))
            }),
        };
        let last = self.index.slots.len() - 1;
        let mut at = (hash >> 32) as usize & last;
        while self.index.slots[at] != FREE && self.node(Link(self.index.slots[at])) != *form {
            at = (at + 1) & last;
        }
        at
    }

    fn find(&self, form: &Node) -> Option<Link> {
        let link = self.index.slots[self.slot(form)];
        (link != FREE).then_some(Link(link))
    }

    /// Find `link` by `form` from now on, unless another node has that form.
    fn remember(&mut self, form: &Node, link: Link) {
        if (self.index.used + 1) * 3 > self.index.slots.len() * 2 {
            let size = (self.index.slots.len() * 2).max(16);
            let old = std::mem::replace(&mut self.index.slots, vec![FREE; size]);
            for link in old.into_iter().filter(|l| *l != FREE) {
                let at = self.slot(&self.node(Link(link)));
                self.index.slots[at] = link;
            }
        }
        let at = self.slot(form);
        if self.index.slots[at] == FREE {
            self.index.slots[at] = link.0;
            self.index.used += 1;
        }
    }

    /// The links a node holds, as stored.
    pub(crate) fn below(&self, id: usize) -> &[Link] {
        match &self.nodes[id] {
            Node::Branch(children) => children,
            Node::Placed(placed) => std::slice::from_ref(&placed.link),
            _ => &[],
        }
    }

    /// The transforms that count as equal, the identity first.
    pub(crate) fn group(&self) -> &[Transform] {
        &self.group
    }

    /// A bit for each transform that leaves a node as it is.
    pub(crate) fn symmetries(&self, id: usize) -> u64 {
        self.kinds[self.symmetries[id] as usize]
    }

    fn kind(&mut self, symmetries: u64) -> u8 {
        let known = self.kinds.iter().position(|k| *k == symmetries);
        known.unwrap_or_else(|| {
            self.kinds.push(symmetries);
            self.kinds.len() - 1
        }) as u8
    }

    /// Nodes stored.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Bytes of the nodes and of the table for finding equal ones.
    pub fn bytes(&self) -> usize {
        self.nodes.len() * (size_of::<Node>() + size_of::<Option<Surface>>() + 1)
            + size_of_val(&self.index.slots[..])
    }

    /// Mark the current end of the node table before temporary edits.
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            count: self.len(),
            swept: self.swept,
        }
    }

    /// Discard nodes allocated since a checkpoint on this tree. Earlier links
    /// retain their indices. Do not retain links from the discarded edits.
    /// A sweep or rewind invalidates other checkpoints.
    pub fn rewind(&mut self, mark: Checkpoint) {
        assert_eq!(self.swept, mark.swept);
        assert!(mark.count <= self.len());
        // Remove a slot and reinsert its following linear-probe cluster.
        // Simply clearing it would hide colliding entries after a resize.
        let mask = self.index.slots.len() - 1;
        for id in (mark.count..self.len()).rev() {
            let (form, _, _) = self.canonical(self.nodes[id]);
            let mut slot = self.slot(&form);
            let found = self.index.slots[slot];
            if found == FREE || Link(found).index() != id {
                continue;
            }
            self.index.slots[slot] = FREE;
            self.index.used -= 1;
            loop {
                slot = (slot + 1) & mask;
                let next = std::mem::replace(&mut self.index.slots[slot], FREE);
                if next == FREE {
                    break;
                }
                let dest = self.slot(&self.node(Link(next)));
                self.index.slots[dest] = next;
            }
        }
        self.nodes.truncate(mark.count);
        self.surfaces.truncate(mark.count);
        self.symmetries.truncate(mark.count);
        self.opened.clear();
        self.convex.retain(|_, l| l.index() < mark.count);
        self.definitions
            .retain(|_, links| links.iter().all(|l| l.index() < mark.count));
        self.swept += 1;
    }

    /// Forget every node that `roots` do not lead to. Links other than these
    /// are no longer valid.
    pub fn sweep(&mut self, roots: &mut [Link]) {
        const GONE: u32 = u32::MAX;
        let mut places = vec![GONE; self.nodes.len()];
        places[0] = 0;
        let mut open: Vec<usize> = roots.iter().map(|l| l.index()).collect();
        while let Some(id) = open.pop() {
            if places[id] == GONE {
                places[id] = 0;
                open.extend(self.below(id).iter().map(|c| c.index()));
            }
        }
        // Keeping the order keeps lowest forms lowest.
        let mut count = 0;
        for id in 0..places.len() {
            if places[id] != GONE {
                places[id] = count as u32;
                self.nodes[count] = self.nodes[id];
                self.surfaces[count] = self.surfaces[id];
                self.symmetries[count] = self.symmetries[id];
                count += 1;
            }
        }
        self.nodes.truncate(count);
        self.surfaces.truncate(count);
        self.symmetries.truncate(count);
        let kept = |link: Link| {
            let place = places[link.index()];
            (place != GONE).then(|| Link::new(place, link.turn()))
        };
        for node in &mut self.nodes {
            let below = match node {
                Node::Branch(children) => &mut children[..],
                Node::Placed(placed) => std::slice::from_mut(&mut placed.link),
                _ => &mut [],
            };
            for link in below {
                *link = kept(*link).expect("links of kept nodes");
            }
        }
        self.opened.clear();
        self.swept += 1;
        for root in roots {
            *root = kept(*root).expect("roots are kept");
        }
        let old = std::mem::take(&mut self.index);
        for link in old.slots.into_iter().filter(|l| *l != FREE) {
            if let Some(link) = kept(Link(link)) {
                self.remember(&self.node(link), link);
            }
        }
        self.convex = std::mem::take(&mut self.convex)
            .into_iter()
            .filter_map(|(key, link)| Some((key, kept(link)?)))
            .collect();
        self.definitions = std::mem::take(&mut self.definitions)
            .into_iter()
            .filter_map(|((mut nodes, material), links)| {
                for part in nodes.iter_mut().flatten() {
                    if let Part::Known(link) = part {
                        *link = kept(*link)?;
                    }
                }
                let links = links.into_iter().map(kept).collect::<Option<_>>()?;
                Some(((nodes, material), links))
            })
            .collect();
    }

    /// The node without what is more than `levels` below it. What was there
    /// remains as it looked.
    pub fn truncate(&mut self, link: Link, levels: u8) -> Link {
        let Some(children) = self.children(link) else {
            return link;
        };
        if levels > 0 {
            let children = children.map(|c| self.truncate(c, levels - 1));
            return self.branch(children);
        }
        match self.surface(link) {
            Some(surface) => self.intern(Node::Cut(surface)),
            None => {
                let material = self.side_material(link, 1, true);
                self.solid(material.unwrap_or(0))
            }
        }
    }

    /// The first of the links that look the same.
    fn simplest(&self, id: usize, turn: Transform) -> Link {
        let symmetries = self.symmetries(id);
        if symmetries == EVERY_TURN {
            return Link::new(id as u32, Transform::IDENTITY);
        }
        let mut simplest = turn;
        // The lowest bit is the identity.
        let mut rest = symmetries & !1;
        while rest != 0 {
            let same = Transform::from_code(rest.trailing_zeros() as u8).expect("48 bits");
            simplest = simplest.min(turn.after(same));
            rest &= rest - 1;
        }
        Link::new(id as u32, simplest)
    }

    /// The same node, turned further.
    pub fn turned(&self, link: Link, by: Transform) -> Link {
        self.simplest(link.index(), by.after(link.turn()))
    }

    /// The node as it looks after turning.
    pub fn node(&self, link: Link) -> Node {
        self.turned_node(self.nodes[link.index()], link.turn())
    }

    fn turned_node(&self, node: Node, by: Transform) -> Node {
        if by == Transform::IDENTITY {
            return node;
        }
        match node {
            Node::Cut(surface) => Node::Cut(surface.turned(by)),
            Node::Branch(children) => {
                let mut turned = children;
                for (from, child) in children.into_iter().enumerate() {
                    turned[by.octant(from as u8) as usize] = self.turned(child, by);
                }
                Node::Branch(turned)
            }
            Node::Placed(placed) => {
                let (axes, flips) = (by.axes(), by.flips());
                let mut at = [0; 3];
                for from in 0..3 {
                    let to = axes[from] as usize;
                    at[to] = if flips[to] {
                        let end = placed.at[from] as i64 + (1i64 << placed.size);
                        ((1i64 << placed.cell) - end) as i32
                    } else {
                        placed.at[from]
                    };
                }
                Node::Placed(Placed {
                    link: self.turned(placed.link, by),
                    at,
                    ..placed
                })
            }
            same => same,
        }
    }

    /// None for a leaf.
    pub fn children(&self, link: Link) -> Option<[Link; 8]> {
        match self.node(link) {
            Node::Branch(children) => Some(children),
            _ => None,
        }
    }

    /// How a node with both solid and empty parts looks as a whole.
    pub fn surface(&self, link: Link) -> Option<Surface> {
        let surface = match self.nodes[link.index()] {
            Node::Cut(surface) => Some(surface),
            _ => self.surfaces[link.index()],
        };
        surface.map(|s| s.turned(link.turn()))
    }

    /// What the node looks made of; None if it is empty. For a node with empty
    /// parts, the material with most surface.
    pub fn material(&self, link: Link) -> Option<u16> {
        match self.nodes[link.index()] {
            Node::Empty => None,
            Node::Solid(material) => Some(material),
            Node::Cut(surface) => Some(surface.material),
            Node::Branch(children) => match self.surfaces[link.index()] {
                Some(surface) => Some(surface.material),
                None => self.material(children[0]),
            },
            Node::Placed(placed) => match self.surfaces[link.index()] {
                Some(surface) => Some(surface.material),
                None => self.material(placed.link),
            },
            Node::Remote { material, .. } => Some(material),
        }
    }

    /// What a node looks made of from one side, up along `axis` or down. Differs
    /// from [`Self::material`] in solid nodes of several materials.
    pub fn side_material(&self, link: Link, axis: usize, up: bool) -> Option<u16> {
        let mut link = link;
        // Nodes that contain themselves have a surface, so this ends.
        while self.surface(link).is_none()
            && let Some(children) = self.children(link)
        {
            link = children[(up as usize) << axis];
        }
        self.material(link)
    }

    pub fn solid(&mut self, material: u16) -> Link {
        self.intern(Node::Solid(material))
    }

    /// A cell divided by a plane, with solid behind it. `point` is any point on
    /// the plane, where the cell spans 0 to 1. For generators that stop here.
    pub fn plane(&mut self, point: [f64; 3], normal: [f64; 3], material: u16) -> Link {
        let side = Surface::plane(point, normal, material);
        self.side(side, material)
    }

    pub(crate) fn side(&mut self, side: Side, material: u16) -> Link {
        match side {
            Side::Solid => self.solid(material),
            Side::Empty => Link::EMPTY,
            Side::Cut(surface) => self.intern(Node::Cut(surface)),
        }
    }

    /// Eight equal cells of one kind become one.
    pub fn branch(&mut self, children: [Link; 8]) -> Link {
        let first = children[0];
        if children.iter().all(|c| *c == first)
            && matches!(self.nodes[first.index()], Node::Empty | Node::Solid(_))
        {
            return first;
        }
        self.intern(Node::Branch(children))
    }

    /// A cube of cells that are all as wide, x first, with `2^n` of them a side.
    pub fn cube(&mut self, mut all: Vec<Link>) -> Link {
        let mut many = 1;
        while many * many * many < all.len() {
            many *= 2;
        }
        while many > 1 {
            let half = many / 2;
            let one = |i: usize| {
                let at = [i % half, i / half % half, i / half / half].map(|v| v * 2);
                self.branch(std::array::from_fn(|k| {
                    let [x, y, z] = [0, 1, 2].map(|a| at[a] + (k >> a & 1));
                    all[(z * many + y) * many + x]
                }))
            };
            all = (0..half * half * half).map(one).collect();
            many = half;
        }
        all[0]
    }

    /// Lowest turned form, and every transform that gives it.
    fn canonical(&self, node: Node) -> (Node, u64, Transform) {
        let mut best = (node, 1u64, Transform::IDENTITY);
        for &by in &self.group[1..] {
            let turned = self.turned_node(node, by);
            if turned < best.0 {
                best = (turned, 0, by);
            }
            if turned == best.0 {
                best.1 |= 1 << by.code();
            }
        }
        best
    }

    pub(crate) fn intern(&mut self, node: Node) -> Link {
        if matches!(node, Node::Empty | Node::Solid(_)) {
            if let Some(link) = self.find(&node) {
                return link;
            }
            let link = self.push(node, None, EVERY_TURN);
            self.remember(&node, link);
            return link;
        }
        let (canonical, ways, by) = self.canonical(node);
        let back = by.inverse();
        if let Some(link) = self.find(&canonical) {
            return self.turned(link, back);
        }
        // Ways to the form, seen from the form itself.
        let mut symmetries = 0;
        let mut rest = ways;
        while rest != 0 {
            let way = Transform::from_code(rest.trailing_zeros() as u8).expect("48 bits");
            symmetries |= 1 << way.after(back).code();
            rest &= rest - 1;
        }
        let surface = match node {
            Node::Branch(children) => Self::combined(&children.map(|c| self.look(c))).surface,
            Node::Placed(placed) => self.placed_surface(&placed),
            _ => None,
        };
        let link = self.push(canonical, surface.map(|s| s.turned(by)), symmetries);
        self.remember(&canonical, link);
        self.turned(link, back)
    }

    fn push(&mut self, node: Node, surface: Option<Surface>, symmetries: u64) -> Link {
        let link = Link::new(self.nodes.len() as u32, Transform::IDENTITY);
        self.nodes.push(node);
        self.surfaces.push(surface);
        let kind = self.kind(symmetries);
        self.symmetries.push(kind);
        link
    }

    /// A node that is stored elsewhere. `symmetries` has a bit for each
    /// transform that leaves it as it is.
    pub(crate) fn remote(&mut self, id: Id, look: Look, symmetries: u64) -> Link {
        let material = look.material.unwrap_or(0);
        let node = Node::Remote { id, material };
        self.find(&node).unwrap_or_else(|| {
            let link = self.push(node, look.surface, symmetries | 1);
            self.remember(&node, link);
            link
        })
    }

    /// How a placed node looks, when that is known better than by looking into it.
    pub(crate) fn look_placed(&mut self, link: Link, surface: Option<Surface>) {
        if matches!(self.nodes[link.index()], Node::Placed(_)) {
            let back = link.turn().inverse();
            self.surfaces[link.index()] = surface.map(|s| s.turned(back));
        }
    }

    pub(crate) fn look(&self, link: Link) -> Look {
        if link == Link::EMPTY {
            return Look::EMPTY;
        }
        Look {
            surface: self.surface(link),
            fill: self.fill(link),
            material: self.material(link),
        }
    }

    /// Solid part of a node.
    pub(crate) fn fill(&self, link: Link) -> f64 {
        match self.nodes[link.index()] {
            Node::Empty => 0.0,
            _ => self.surface(link).map_or(1.0, |s| s.fill()),
        }
    }

    /// How eight cells look as one.
    pub(crate) fn combined(cells: &[Look; 8]) -> Look {
        let material = cells.iter().find_map(|c| c.material);
        let plain_as = |fill: f64| cells.iter().all(|c| c.surface.is_none() && c.fill == fill);
        if plain_as(0.0) {
            return Look::EMPTY;
        }
        if plain_as(1.0) {
            return Look {
                surface: None,
                fill: 1.0,
                material,
            };
        }
        let surfaces = cells.map(|c| c.surface);
        let fills = cells.map(|c| c.fill);
        let fill = fills.iter().sum::<f64>() / 8.0;
        let mut pieces = [Piece {
            point: [0.0; 3],
            normal: [0.0; 3],
            area: 0.0,
            material: 0,
        }; MOST_PIECES];
        let mut count = 0;
        let mut add = |piece| {
            pieces[count] = piece;
            count += 1;
        };
        for (i, surface) in surfaces.iter().enumerate() {
            if let Some(piece) = surface.and_then(|s| s.piece()) {
                add(Piece {
                    point: [0, 1, 2].map(|a| (piece.point[a] + (i >> a & 1) as f64) / 2.0),
                    area: piece.area / 4.0,
                    ..piece
                });
            }
        }
        // Where a solid cell meets an empty one, their shared side is surface.
        let plain = |i: usize| surfaces[i].and_then(|s| s.normal()).is_none();
        for (low, high, axis) in sides().filter(|s| plain(s.0) && plain(s.1)) {
            let (a, b) = (fills[low] >= 0.5, fills[high] >= 0.5);
            if a == b {
                continue;
            }
            let mut normal = [0.0; 3];
            normal[axis] = if a { 1.0 } else { -1.0 };
            let mut point = [0, 1, 2].map(|a| 0.25 + (low >> a & 1) as f64 / 2.0);
            point[axis] = 0.5;
            let solid = cells[if a { low } else { high }];
            add(Piece {
                point,
                normal,
                area: 0.25,
                material: solid.material.unwrap_or(0),
            });
        }
        let surface = Surface::gather(&pieces[..count], fill, material.unwrap_or(0));
        Look {
            surface: Some(surface),
            fill: surface.fill(),
            material: Some(surface.material),
        }
    }

    /// Nodes that may contain themselves and each other. Those that end up
    /// without volume, such as the Sierpinski tetrahedron, look solid where
    /// they are not drawn deeper, of `material` if nothing else gives one.
    ///
    /// None if a part names a node that is not among them.
    pub fn define(&mut self, nodes: &[[Part; 8]], material: u16) -> Option<Vec<Link>> {
        let new = |part: &Part| matches!(part, Part::New(i, _) if *i >= nodes.len());
        if nodes.iter().flatten().any(new) {
            return None;
        }
        Some(self.defined(nodes, material, |tree| {
            tree.endless_surfaces(nodes, material)
        }))
    }

    /// Nodes that may contain themselves, unless they were defined before.
    pub(crate) fn defined(
        &mut self,
        nodes: &[[Part; 8]],
        material: u16,
        surfaces: impl FnOnce(&Self) -> Vec<Surface>,
    ) -> Vec<Link> {
        let key = (nodes.to_vec(), material);
        if let Some(links) = self.definitions.get(&key) {
            return links.clone();
        }
        let surfaces = surfaces(self);
        let links = self.add_endless(nodes, &surfaces);
        self.definitions.insert(key, links.clone());
        links
    }

    fn add_endless(&mut self, nodes: &[[Part; 8]], surfaces: &[Surface]) -> Vec<Link> {
        let first = self.nodes.len();
        let in_group = self.group.iter().fold(0, |all, t| all | 1u64 << t.code());
        for (node, surface) in nodes.iter().zip(surfaces) {
            let children = node.map(|part| match part {
                Part::Known(link) => link,
                Part::New(i, turn) => Link::new((first + i) as u32, turn),
            });
            self.push(Node::Branch(children), Some(*surface), in_group);
        }
        // Take away the symmetries that do not hold until all that are left do.
        // Each may depend on those of the other nodes, or on itself.
        loop {
            let mut changed = false;
            for id in first..self.nodes.len() {
                let Node::Branch(children) = self.nodes[id] else {
                    unreachable!("just added")
                };
                let holds = |by: Transform| {
                    (0..8).all(|from| {
                        let a = children[by.octant(from) as usize];
                        let b = children[from as usize];
                        let between = a.turn().inverse().after(by.after(b.turn()));
                        a.index() == b.index()
                            && self.symmetries(a.index()) >> between.code() & 1 == 1
                    })
                };
                let old = self.symmetries(id);
                let left = Transform::all()
                    .filter(|t| old >> t.code() & 1 == 1 && holds(*t))
                    .fold(0, |all, t| all | 1u64 << t.code());
                self.symmetries[id] = self.kind(left);
                changed |= left != old;
            }
            if !changed {
                break;
            }
        }
        for id in first..self.nodes.len() {
            if let Node::Branch(children) = self.nodes[id] {
                let children = children.map(|c| self.simplest(c.index(), c.turn()));
                self.nodes[id] = Node::Branch(children);
            }
        }
        // A branch of the children of such a node is that node.
        for id in first..self.nodes.len() {
            let (canonical, _, by) = self.canonical(self.nodes[id]);
            let link = self.simplest(id, by);
            self.remember(&canonical, link);
        }
        (first..self.nodes.len())
            .map(|id| self.simplest(id, Transform::IDENTITY))
            .collect()
    }

    /// Volume and first moment around the middle, for each of new nodes.
    fn moments(&self, nodes: &[[Part; 8]]) -> Vec<(f64, [f64; 3])> {
        let mut moments = vec![(0.0, [0.0; 3]); nodes.len()];
        // Every round halves what is still unknown, at least.
        for _ in 0..64 {
            moments = nodes
                .iter()
                .map(|node| {
                    let mut sum = (0.0, [0.0; 3]);
                    for (i, part) in node.iter().enumerate() {
                        let (volume, moment) = match *part {
                            Part::Known(link) => {
                                let fill = self.fill(link);
                                let lean = (1.0 - (2.0 * fill - 1.0).abs()) / 8.0;
                                let normal = self.surface(link).and_then(|s| s.normal());
                                (fill, normal.unwrap_or([0.0; 3]).map(|n| -n * lean))
                            }
                            Part::New(at, turn) => {
                                let (volume, moment) = moments[at];
                                (volume, turned_vector(moment, turn))
                            }
                        };
                        sum.0 += volume / 8.0;
                        for a in 0..3 {
                            let middle = if i >> a & 1 == 1 { 0.25 } else { -0.25 };
                            sum.1[a] += (volume * middle + moment[a] / 2.0) / 8.0;
                        }
                    }
                    sum
                })
                .collect();
        }
        moments
    }

    /// The solid's middle tells which way the surface faces, and its volume how
    /// far out it is.
    fn endless_surfaces(&self, nodes: &[[Part; 8]], material: u16) -> Vec<Surface> {
        let materials = nodes.iter().flatten().filter_map(|part| match part {
            Part::Known(link) => self.material(*link),
            Part::New(..) => None,
        });
        let material = materials.max().unwrap_or(material);
        self.moments(nodes)
            .into_iter()
            .map(|(volume, moment)| {
                if volume < 1e-6 {
                    return Surface::gather(&[], 1.0, material);
                }
                let length = moment.iter().map(|m| m * m).sum::<f64>().sqrt();
                let normal = unit(moment.map(|m| -m)).filter(|_| length > 0.01);
                let pieces = normal.map(|normal| {
                    let reach = normal.iter().map(|n| n.abs()).sum::<f64>();
                    Piece {
                        point: normal.map(|n| 0.5 + n * (volume - 0.5) * reach),
                        normal,
                        area: 1.0,
                        material,
                    }
                });
                Surface::gather(pieces.as_slice(), volume, material)
            })
            .collect()
    }

    /// The part of a cell that spans 0 to 1 which lies behind every plane, to
    /// any depth. A plane takes at most as many nodes as its normal's
    /// components add up to.
    pub fn convex(&mut self, planes: &[Plane], material: u16) -> Link {
        let solid = self.solid(material);
        let (start, pieces) = match clip(planes, material) {
            Clip::Empty => return Link::EMPTY,
            Clip::Full => return solid,
            Clip::Cut(planes, pieces) => (planes, pieces),
        };
        if let Some(&link) = self.convex.get(&(start.clone(), material)) {
            return link;
        }
        let mut places = HashMap::from([(start.clone(), 0)]);
        let mut found = vec![(start, pieces)];
        let mut nodes = Vec::new();
        while nodes.len() < found.len() {
            let planes = found[nodes.len()].0.clone();
            nodes.push(std::array::from_fn(|i| {
                let part: Vec<Plane> = planes
                    .iter()
                    .map(|(n, d)| {
                        let corner: i32 = (0..3).map(|a| n[a] * (i as i32 >> a & 1)).sum();
                        (*n, 2 * d - corner)
                    })
                    .collect();
                match clip(&part, material) {
                    Clip::Empty => Part::Known(Link::EMPTY),
                    Clip::Full => Part::Known(solid),
                    Clip::Cut(planes, pieces) => {
                        if let Some(&link) = self.convex.get(&(planes.clone(), material)) {
                            return Part::Known(link);
                        }
                        let next = found.len();
                        let at = *places.entry(planes.clone()).or_insert(next);
                        if at == next {
                            found.push((planes, pieces));
                        }
                        Part::New(at, Transform::IDENTITY)
                    }
                }
            }));
        }
        let volumes = self.moments(&nodes);
        let surfaces: Vec<_> = found
            .iter()
            .zip(&volumes)
            .map(|((_, pieces), (volume, _))| Surface::gather(pieces, *volume, material))
            .collect();
        let links = self.add_endless(&nodes, &surfaces);
        for ((planes, _), link) in found.into_iter().zip(&links) {
            self.convex.insert((planes, material), *link);
        }
        links[0]
    }

    /// The eight cells a node divides into. A leaf's look like the leaf. Those
    /// of placed and remote nodes are exact, but may be placed themselves.
    pub fn split(&mut self, link: Link) -> [Link; 8] {
        if matches!(
            self.nodes[link.index()],
            Node::Placed(_) | Node::Remote { .. }
        ) {
            return self.split_placed(link);
        }
        match self.node(link) {
            Node::Branch(children) => children,
            Node::Cut(surface) => {
                std::array::from_fn(|i| self.side(surface.part(i as u8), surface.material))
            }
            _ => [link; 8],
        }
    }

    /// A node of another octree with the same [`Symmetry`], and all below it. `known` keeps
    /// what was copied from there, for the next ones. None if a node contains itself.
    pub fn copy(
        &mut self,
        from: &Self,
        link: Link,
        known: &mut HashMap<usize, Option<Link>>,
    ) -> Option<Link> {
        debug_assert!(self.symmetry == from.symmetry);
        let id = link.index();
        let plain = match known.get(&id) {
            // None while it is being copied.
            Some(copied) => (*copied)?,
            None => {
                known.insert(id, None);
                let copied = match from.node(Link::new(id as u32, Transform::IDENTITY)) {
                    Node::Branch(mut children) => {
                        for child in &mut children {
                            *child = self.copy(from, *child, known)?;
                        }
                        self.branch(children)
                    }
                    Node::Placed(mut placed) => {
                        placed.link = self.copy(from, placed.link, known)?;
                        self.intern(Node::Placed(placed))
                    }
                    node => self.intern(node),
                };
                known.insert(id, Some(copied));
                copied
            }
        };
        Some(self.turned(plain, link.turn()))
    }

    /// `root` with another node at an address. `root` itself does not change.
    pub fn set(&mut self, root: Link, address: &Address, node: Link) -> Link {
        self.set_below(root, address.octants(), node)
    }

    fn set_below(&mut self, root: Link, path: &[u8], node: Link) -> Link {
        let Some((&octant, rest)) = path.split_first() else {
            return node;
        };
        let mut children = self.split(root);
        children[octant as usize] = self.set_below(children[octant as usize], rest, node);
        self.branch(children)
    }

    /// The node at an address, worked out if a placed one or a leaf holds it.
    pub fn reach(&mut self, root: Link, address: &Address) -> Link {
        let octants = address.octants().iter();
        octants.fold(root, |link, octant| self.split(link)[*octant as usize])
    }

    /// The node at an address, or the leaf that holds it. A placed node is a
    /// leaf here, see [`Self::reach`].
    pub fn get(&self, root: Link, address: &Address) -> Link {
        let mut link = root;
        for &octant in address.octants() {
            // Turning all eight children would cost several times as much.
            let Node::Branch(children) = &self.nodes[link.index()] else {
                break;
            };
            let turn = link.turn();
            let from = turn.inverse().octant(octant);
            link = self.turned(children[from as usize], turn);
        }
        link
    }
}

fn turned_vector(v: [f64; 3], by: Transform) -> [f64; 3] {
    let (axes, flips) = (by.axes(), by.flips());
    let mut turned = [0.0; 3];
    for from in 0..3 {
        let to = axes[from] as usize;
        turned[to] = if flips[to] { -v[from] } else { v[from] };
    }
    turned
}

enum Clip {
    Empty,
    Full,
    /// The planes that show in the cell, and what shows of them.
    Cut(Vec<Plane>, Vec<Piece>),
}

fn clip(planes: &[Plane], material: u16) -> Clip {
    let mut cutting = Vec::new();
    for &(n, d) in planes {
        let low: i32 = n.iter().filter(|v| **v < 0).sum();
        let high: i32 = n.iter().filter(|v| **v > 0).sum();
        if d <= low {
            return Clip::Empty;
        }
        if d < high {
            cutting.push((n, d));
        }
    }
    if cutting.is_empty() {
        return Clip::Full;
    }
    cutting.sort_unstable();
    cutting.dedup();
    let (mut shown, mut pieces) = (Vec::new(), Vec::new());
    for &plane in &cutting {
        if let Some(piece) = face(plane, &cutting, material) {
            shown.push(plane);
            pieces.push(piece);
        }
    }
    // Each plane passes through the cell, but they leave nothing between them.
    if shown.is_empty() {
        return Clip::Empty;
    }
    Clip::Cut(shown, pieces)
}

/// The part of a plane inside the cell and behind the other planes.
fn face(plane: Plane, planes: &[Plane], material: u16) -> Option<Piece> {
    let normal = unit(plane.0.map(f64::from))?;
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let length2: f64 = plane.0.iter().map(|&v| (v * v) as f64).sum();
    let foot = plane.0.map(|v| v as f64 * plane.1 as f64 / length2);
    // A large square on the plane, cut down by everything else.
    let axis = (0..3).min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))?;
    let mut other = [0.0; 3];
    other[axis] = 1.0;
    let u = unit(cross(normal, other))?;
    let v = cross(normal, u);
    let mut polygon: Vec<[f64; 3]> = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .iter()
        .map(|(s, t)| [0, 1, 2].map(|a| foot[a] + 4.0 * (s * u[a] + t * v[a])))
        .collect();
    let walls = (0..3).flat_map(|a| {
        let mut n = [0; 3];
        n[a] = 1;
        [(n, 1), (n.map(|v: i32| -v), 0)]
    });
    for (n, d) in planes.iter().copied().filter(|p| *p != plane).chain(walls) {
        let over = |p: &[f64; 3]| (0..3).map(|a| n[a] as f64 * p[a]).sum::<f64>() - d as f64;
        let mut kept = Vec::with_capacity(polygon.len() + 1);
        for (i, p) in polygon.iter().enumerate() {
            let q = &polygon[(i + 1) % polygon.len()];
            let (a, b) = (over(p), over(q));
            if a <= 0.0 {
                kept.push(*p);
            }
            if (a <= 0.0) != (b <= 0.0) {
                let t = a / (a - b);
                kept.push([0, 1, 2].map(|i| p[i] + t * (q[i] - p[i])));
            }
        }
        polygon = kept;
    }
    let (mut area, mut middle) = (0.0, [0.0; 3]);
    for i in 2..polygon.len() {
        let [a, b, c] = [polygon[0], polygon[i - 1], polygon[i]];
        let [ab, ac] = [b, c].map(|p| [0, 1, 2].map(|i| p[i] - a[i]));
        let part = cross(ab, ac).iter().map(|v| v * v).sum::<f64>().sqrt() / 2.0;
        area += part;
        for i in 0..3 {
            middle[i] += part * (a[i] + b[i] + c[i]) / 3.0;
        }
    }
    (area > 1e-6).then(|| Piece {
        point: middle.map(|m| m / area),
        normal,
        area,
        material,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rewind_preserves_interning_across_table_growth() {
        for symmetry in [Symmetry::None, Symmetry::All] {
            let mut t = Octree::new(symmetry);
            let build = |t: &mut Octree, m| {
                let mut children = [Link::EMPTY; 8];
                children[3] = t.solid(m);
                children[7] = t.plane([0.3; 3], [0., 1., 0.], m);
                t.branch(children)
            };
            let roots: Vec<_> = (0..100).map(|m| build(&mut t, m)).collect();
            let kept = t.len();
            for _ in 0..3 {
                let mark = t.checkpoint();
                for m in 100..2000 {
                    build(&mut t, m);
                }
                t.rewind(mark);
                for (m, &l) in roots.iter().enumerate() {
                    assert_eq!(build(&mut t, m as u16), l);
                }
                assert_eq!(t.len(), kept);
                assert_eq!(t.index.used, kept);
            }
        }
    }
}
