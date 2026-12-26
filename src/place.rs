//! Nodes at any place and at any power of two of their size, and edits of whole
//! regions. All of it is exact: positions are whole numbers of units.

use crate::{
    Link, Node, Octree, Placed,
    octree::{Look, Part},
    surface::Surface,
};

/// Regions are at most `2^MOST` units wide.
pub const MOST: u8 = 60;
/// Placed nodes are at most `2^MOST_PLACED` units wide.
const MOST_PLACED: u8 = 31;
/// Levels looked into to tell how a placed node looks.
const LOOK: u8 = 2;

/// What happens to what is already where a node is pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paste {
    /// The node's whole cube is copied, with its empty parts.
    Replace,
    /// Only solid parts are copied. Where both have something in one unit, that
    /// is divided up to `detail` times more, and then the fuller one stays.
    Add { detail: u8 },
}

/// A node over a cell, as in [`Placed`] but of any sizes.
#[derive(Clone, Copy)]
struct Window {
    link: Link,
    at: [i64; 3],
    size: u8,
    cell: u8,
}

impl Window {
    fn part(mut self, octant: usize) -> Self {
        if self.cell == 0 {
            self.cell = 1;
            self.size += 1;
            self.at = self.at.map(|v| v * 2);
        }
        self.cell -= 1;
        for a in 0..3 {
            self.at[a] -= ((octant >> a & 1) as i64) << self.cell;
        }
        self
    }

    fn apart(&self) -> bool {
        let (cell, size) = (1i64 << self.cell, 1i64 << self.size);
        self.at.iter().any(|v| *v >= cell || v + size <= 0)
    }

    fn covers(&self) -> bool {
        let (cell, size) = (1i64 << self.cell, 1i64 << self.size);
        self.at.iter().all(|v| *v <= 0 && v + size >= cell)
    }

    /// The octant of the node that holds the cell, if one does.
    fn octant(&self) -> Option<usize> {
        if self.size == 0 || !self.covers() {
            return None;
        }
        let (cell, half) = (1i64 << self.cell, 1i64 << (self.size - 1));
        let mut octant = 0;
        for (a, at) in self.at.iter().enumerate() {
            if -at >= half {
                octant |= 1 << a;
            } else if cell - at > half {
                return None;
            }
        }
        Some(octant)
    }

    fn enter(&mut self, octant: usize, child: Link) {
        self.link = child;
        self.size -= 1;
        for a in 0..3 {
            self.at[a] += ((octant >> a & 1) as i64) << self.size;
        }
    }
}

impl From<Placed> for Window {
    fn from(p: Placed) -> Self {
        Self {
            link: p.link,
            at: p.at.map(i64::from),
            size: p.size,
            cell: p.cell,
        }
    }
}

impl Octree {
    /// A cell `2^cell` units wide with `link` in it, `2^size` units wide, its
    /// lowest corner at `at` from that of the cell. The node may reach outside
    /// the cell, and be larger. Around it the cell is empty.
    ///
    /// None if a size is over [`MOST`] or if the node, where the cell shows
    /// only a part, is over 2^31 units.
    pub fn window(&mut self, link: Link, size: u8, at: [i64; 3], cell: u8) -> Option<Link> {
        let far = 1 << (MOST + 1);
        if size > MOST || cell > MOST || at.iter().any(|v| *v <= -far || *v >= far) {
            return None;
        }
        self.show(Window {
            link,
            at,
            size,
            cell,
        })
    }

    /// Goes down into the node as long as one of its children holds the cell.
    /// None as for [`Self::window`].
    fn narrow(&mut self, w: &mut Window) -> Option<()> {
        while let Some(octant) = w.octant()
            && !matches!(
                self.node(w.link),
                Node::Empty | Node::Solid(_) | Node::Remote { .. }
            )
        {
            let children = match self.node(w.link) {
                Node::Placed(_) => self.placed_parts(w.link)?,
                _ => self.split(w.link),
            };
            w.enter(octant, children[octant]);
        }
        Some(())
    }

    fn show(&mut self, mut w: Window) -> Option<Link> {
        if w.apart() {
            return Some(Link::EMPTY);
        }
        self.narrow(&mut w)?;
        match self.node(w.link) {
            Node::Empty => return Some(Link::EMPTY),
            Node::Solid(_) if w.covers() => return Some(w.link),
            _ if w.size == w.cell && w.at == [0; 3] => return Some(w.link),
            _ => {}
        }
        if w.cell > w.size {
            let mut children = [Link::EMPTY; 8];
            for (i, child) in children.iter_mut().enumerate() {
                *child = self.show(w.part(i))?;
            }
            return Some(self.branch(children));
        }
        let all = w.at.iter().fold(0, |all, v| all | v);
        let coarser = all.trailing_zeros().min(w.cell.into()) as u8;
        let size = w.size - coarser;
        (size <= MOST_PLACED).then(|| {
            self.intern(Node::Placed(Placed {
                link: w.link,
                at: w.at.map(|v| (v >> coarser) as i32),
                size,
                cell: w.cell - coarser,
            }))
        })
    }

    /// The parts of a placed or remote node.
    pub(crate) fn split_placed(&mut self, link: Link) -> [Link; 8] {
        self.placed_parts(link)
            .expect("load what is stored elsewhere before going 31 levels into it")
    }

    fn placed_parts(&mut self, link: Link) -> Option<[Link; 8]> {
        let id = link.index();
        let stored = match self.opened.get(&id) {
            Some(children) => *children,
            None => {
                let plain = Link::new(id as u32, crate::Transform::IDENTITY);
                let window = match self.node(plain) {
                    Node::Placed(placed) => placed.into(),
                    _ => Window {
                        link: plain,
                        at: [0; 3],
                        size: 0,
                        cell: 0,
                    },
                };
                let mut children = [Link::EMPTY; 8];
                for (i, child) in children.iter_mut().enumerate() {
                    *child = self.show(window.part(i))?;
                }
                self.opened.insert(id, children);
                children
            }
        };
        let turn = link.turn();
        let mut children = stored;
        for (from, child) in stored.into_iter().enumerate() {
            children[turn.octant(from as u8) as usize] = self.turned(child, turn);
        }
        Some(children)
    }

    /// The node with placed nodes worked out, down to `levels` below it.
    pub fn open(&mut self, link: Link, levels: u8) -> Link {
        let mut known = std::collections::HashMap::new();
        self.open_below(link, levels, &mut known)
    }

    fn open_below(
        &mut self,
        link: Link,
        levels: u8,
        known: &mut std::collections::HashMap<(Link, u8), Link>,
    ) -> Link {
        if levels == 0 || !matches!(self.node(link), Node::Branch(_) | Node::Placed(_)) {
            return link;
        }
        if let Some(&open) = known.get(&(link, levels)) {
            return open;
        }
        let children = self.split(link);
        let opened = children.map(|c| self.open_below(c, levels - 1, known));
        let same = opened == children && matches!(self.node(link), Node::Branch(_));
        let open = if same { link } else { self.branch(opened) };
        known.insert((link, levels), open);
        open
    }

    /// How a part of a node looks: the unit at `place`, `levels` below it.
    fn peek(&self, link: Link, place: [i64; 3], levels: u8) -> Look {
        let mut link = link;
        for level in (0..levels).rev() {
            let octant = |l: u8| (0..3).map(|a| (place[a] >> l & 1) << a).sum::<i64>() as u8;
            if let Node::Branch(children) = self.node(link) {
                link = children[octant(level) as usize];
                continue;
            }
            let mut look = self.look(link);
            for level in (0..=level).rev() {
                let Some(surface) = look.surface else { break };
                look = Look::of(surface.part(octant(level)), surface.material);
            }
            return look;
        }
        self.look(link)
    }

    fn window_look(&self, w: Window, levels: u8) -> Look {
        if w.apart() {
            return Look::EMPTY;
        }
        if w.cell == 0 {
            return self.peek(w.link, w.at.map(|v| -v), w.size);
        }
        if levels > 0 {
            return Self::combined(&std::array::from_fn(|i| {
                self.window_look(w.part(i), levels - 1)
            }));
        }
        // All solid or all empty, as its middle is.
        let place = w.at.map(|v| (1 << (w.cell - 1)) - v);
        if place.iter().any(|p| *p < 0 || *p >= 1 << w.size) {
            return Look::EMPTY;
        }
        let look = self.peek(w.link, place, w.size);
        match look.material {
            Some(material) if look.fill >= 0.5 => Look::solid(material),
            _ => Look::EMPTY,
        }
    }

    pub(crate) fn placed_surface(&self, placed: &Placed) -> Option<Surface> {
        let look = self.window_look((*placed).into(), LOOK);
        if look.fill > 0.0 {
            return look.surface;
        }
        // Too little to be seen, but it is there.
        let material = self.material(placed.link).unwrap_or(0);
        Some(Surface::gather(&[], 0.0, material))
    }

    /// `root`, `2^depth` units wide, with a copy of a node `2^size` units wide
    /// whose lowest corner is at `at`. What reaches outside is left out. None
    /// as for [`Self::window`].
    pub fn paste(
        &mut self,
        root: Link,
        depth: u8,
        link: Link,
        size: u8,
        at: [i64; 3],
        how: Paste,
    ) -> Option<Link> {
        let far = 1 << (MOST + 1);
        if size > MOST || depth > MOST || at.iter().any(|v| *v <= -far || *v >= far) {
            return None;
        }
        let window = Window {
            link,
            at,
            size,
            cell: depth,
        };
        self.paste_below(root, window, how)
    }

    fn paste_below(&mut self, old: Link, mut w: Window, how: Paste) -> Option<Link> {
        if w.apart() {
            return Some(old);
        }
        if old == Link::EMPTY || (how == Paste::Replace && w.covers()) {
            return self.show(w);
        }
        if let Paste::Add { detail } = how {
            self.narrow(&mut w)?;
            match self.node(w.link) {
                Node::Empty => return Some(old),
                Node::Solid(_) if w.covers() => return Some(w.link),
                _ => {}
            }
            if w.cell == 0 {
                let new = self.show(w)?;
                return Some(self.merged(old, new, detail));
            }
        }
        let mut children = self.split(old);
        for (i, child) in children.iter_mut().enumerate() {
            *child = self.paste_below(*child, w.part(i), how)?;
        }
        Some(self.branch(children))
    }

    fn merged(&mut self, old: Link, new: Link, detail: u8) -> Link {
        if new == Link::EMPTY || new == old {
            return old;
        }
        if old == Link::EMPTY || matches!(self.node(new), Node::Solid(_)) {
            return new;
        }
        if detail == 0 {
            let fuller = self.fill(old) > self.fill(new);
            return if fuller { old } else { new };
        }
        let (a, b) = (self.split(old), self.split(new));
        let children = std::array::from_fn(|i| self.merged(a[i], b[i], detail - 1));
        self.branch(children)
    }

    /// `root`, `2^depth` units wide, with `with` in every unit from `low` up to
    /// but not including `high`. None if `depth` is over [`MOST`].
    pub fn fill_box(
        &mut self,
        root: Link,
        depth: u8,
        low: [i64; 3],
        high: [i64; 3],
        with: Link,
    ) -> Option<Link> {
        // By level: every unit in a cell of that level.
        let mut spread = vec![with];
        for level in 0..depth.min(MOST) as usize {
            spread.push(self.branch([spread[level]; 8]));
        }
        self.in_box(root, depth, low, high, &mut |_, _, level| {
            spread[level as usize]
        })
    }

    /// The same shapes, but all that is solid in the box is of `material`.
    /// Nodes that are stored elsewhere stay as they are.
    pub fn paint_box(
        &mut self,
        root: Link,
        depth: u8,
        low: [i64; 3],
        high: [i64; 3],
        material: u16,
    ) -> Option<Link> {
        self.in_box(root, depth, low, high, &mut |tree, old, _| {
            tree.repainted(old, &mut |_| material)
        })
    }

    fn in_box(
        &mut self,
        root: Link,
        depth: u8,
        low: [i64; 3],
        high: [i64; 3],
        edit: &mut dyn FnMut(&mut Self, Link, u8) -> Link,
    ) -> Option<Link> {
        if depth > MOST {
            return None;
        }
        let low = low.map(|v| v.max(0));
        let high = high.map(|v| v.min(1 << depth));
        if (0..3).any(|a| low[a] >= high[a]) {
            return Some(root);
        }
        Some(self.box_below(root, depth, low, high, edit))
    }

    /// `low` and `high` are inside the cell, and leave something between them.
    fn box_below(
        &mut self,
        old: Link,
        level: u8,
        low: [i64; 3],
        high: [i64; 3],
        edit: &mut dyn FnMut(&mut Self, Link, u8) -> Link,
    ) -> Link {
        if low == [0; 3] && high == [1 << level; 3] {
            return edit(self, old, level);
        }
        let half = 1i64 << (level - 1);
        let mut children = self.split(old);
        for (i, child) in children.iter_mut().enumerate() {
            let corner = [0, 1, 2].map(|a| (i >> a & 1) as i64 * half);
            let from = [0, 1, 2].map(|a| (low[a] - corner[a]).max(0));
            let to = [0, 1, 2].map(|a| (high[a] - corner[a]).min(half));
            if (0..3).all(|a| from[a] < to[a]) {
                *child = self.box_below(*child, level - 1, from, to, edit);
            }
        }
        self.branch(children)
    }

    /// The same shapes in other materials.
    pub fn repainted(&mut self, link: Link, to: &mut dyn FnMut(u16) -> u16) -> Link {
        // Nodes in cycles have their looks stored, the rest work them out.
        self.rebuilt(link, to, &mut |_, _| None)
    }

    /// `link` with nothing but these materials. A node that contains itself looks as
    /// before from afar.
    pub fn only(&mut self, link: Link, keep: &dyn Fn(u16) -> bool) -> Link {
        self.rebuilt(link, &mut |m| m, &mut |_, node| {
            let material = match node {
                Node::Solid(material) | Node::Remote { material, .. } => material,
                Node::Cut(surface) => surface.material,
                _ => return None,
            };
            (!keep(material)).then_some(Link::EMPTY)
        })
    }

    /// The nodes under `link` that are stored elsewhere, each once.
    pub fn missing(&self, link: Link) -> Vec<(crate::Id, Link)> {
        let groups = self.groups(link);
        let ids = groups.into_iter().flatten();
        ids.filter_map(|id| {
            let link = Link::new(id as u32, crate::Transform::IDENTITY);
            match self.node(link) {
                Node::Remote { id, .. } => Some((id, link)),
                _ => None,
            }
        })
        .collect()
    }

    /// `link` with nodes that were stored elsewhere put in. `found` gives the
    /// node with that name if it is there by now.
    pub fn completed(
        &mut self,
        link: Link,
        found: &mut dyn FnMut(crate::Id) -> Option<Link>,
    ) -> Link {
        self.rebuilt(link, &mut |m| m, &mut |_, node| match node {
            Node::Remote { id, .. } => found(id),
            _ => None,
        })
    }

    /// Everything `link` leads to: groups of nodes that lead to each other, or
    /// a single one, each after those it leads to.
    pub(crate) fn groups(&self, link: Link) -> Vec<Vec<usize>> {
        // Tarjan's algorithm without recursion.
        struct Seen {
            order: usize,
            low: usize,
            done: bool,
        }
        let mut seen = std::collections::HashMap::<usize, Seen>::new();
        let (mut stack, mut groups) = (Vec::new(), Vec::new());
        let mut path = vec![(link.index(), 0)];
        while let Some((id, next)) = path.last_mut() {
            let id = *id;
            if *next == 0 {
                let order = seen.len();
                seen.entry(id).or_insert_with(|| {
                    stack.push(id);
                    Seen {
                        order,
                        low: order,
                        done: false,
                    }
                });
            }
            if let Some(child) = self.below(id).get(*next).map(|c| c.index()) {
                *next += 1;
                match seen.get(&child) {
                    None => path.push((child, 0)),
                    Some(other) if !other.done => {
                        let order = other.order;
                        let this = seen.get_mut(&id).expect("on the path");
                        this.low = this.low.min(order);
                    }
                    _ => {}
                }
                continue;
            }
            path.pop();
            let (order, low) = (seen[&id].order, seen[&id].low);
            if let Some((parent, _)) = path.last() {
                let parent = seen.get_mut(parent).expect("on the path");
                parent.low = parent.low.min(low);
            }
            if order == low {
                let start = stack.iter().rposition(|s| *s == id).expect("on the stack");
                let group = stack.split_off(start);
                for id in &group {
                    seen.get_mut(id).expect("on the stack").done = true;
                }
                groups.push(group);
            }
        }
        groups
    }

    /// Does a node, alone in its group, contain itself?
    pub(crate) fn endless(&self, group: &[usize]) -> bool {
        group.len() > 1 || self.below(group[0]).iter().any(|c| c.index() == group[0])
    }

    /// The same structure with other leaves.
    fn rebuilt(
        &mut self,
        link: Link,
        paint: &mut dyn FnMut(u16) -> u16,
        leaf: &mut dyn FnMut(&mut Self, Node) -> Option<Link>,
    ) -> Link {
        let mut new = std::collections::HashMap::<usize, Link>::new();
        for group in self.groups(link) {
            if self.endless(&group) {
                let surface = |tree: &Self, id: usize| {
                    let plain = Link::new(id as u32, crate::Transform::IDENTITY);
                    tree.surface(plain).expect("nodes in cycles have one")
                };
                let mut same = true;
                let mut surfaces = Vec::new();
                for &id in &group {
                    let mut look = surface(self, id);
                    let material = paint(look.material);
                    same &= material == look.material;
                    look.material = material;
                    surfaces.push(look);
                }
                let nodes: Vec<[Part; 8]> = group
                    .iter()
                    .map(|&id| {
                        let below = self.below(id);
                        std::array::from_fn(|i| {
                            let child = below[i];
                            match group.iter().position(|g| *g == child.index()) {
                                Some(at) => Part::New(at, child.turn()),
                                None => {
                                    let to = self.turned(new[&child.index()], child.turn());
                                    same &= to == child;
                                    Part::Known(to)
                                }
                            }
                        })
                    })
                    .collect();
                if same {
                    for id in group {
                        new.insert(id, Link::new(id as u32, crate::Transform::IDENTITY));
                    }
                } else {
                    let links = self.defined(&nodes, surfaces[0].material, |_| surfaces);
                    new.extend(group.into_iter().zip(links));
                }
                continue;
            }
            let id = group[0];
            let plain = Link::new(id as u32, crate::Transform::IDENTITY);
            let node = self.node(plain);
            let to = match leaf(self, node) {
                Some(link) => link,
                None => match node {
                    Node::Solid(material) => self.solid(paint(material)),
                    Node::Cut(mut surface) => {
                        surface.material = paint(surface.material);
                        self.intern(Node::Cut(surface))
                    }
                    Node::Branch(children) => {
                        let to = children.map(|c| self.turned(new[&c.index()], c.turn()));
                        if to == children {
                            plain
                        } else {
                            self.branch(to)
                        }
                    }
                    Node::Placed(placed) => {
                        let link = self.turned(new[&placed.link.index()], placed.link.turn());
                        if link == placed.link {
                            plain
                        } else {
                            let window = Window {
                                link,
                                ..placed.into()
                            };
                            self.show(window).expect("of the same sizes")
                        }
                    }
                    Node::Empty | Node::Remote { .. } => plain,
                },
            };
            new.insert(id, to);
        }
        self.turned(new[&link.index()], link.turn())
    }
}
