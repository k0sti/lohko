//! One sparse quadtree per oriented grid plane. Only its maximal complete
//! squares are stored. That frontier is also the GPU's dense instance list.
use glam::IVec3;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Face {
    pub p: IVec3,
    pub side: u8,
}

impl Face {
    pub fn normal(self) -> IVec3 {
        IVec3::AXES[self.side as usize / 2] * if self.side & 1 == 0 { -1 } else { 1 }
    }

    fn children(self, level: u8) -> [Face; 4] {
        let a = self.side as usize / 2;
        let u = IVec3::AXES[(a + 1) % 3] * (1 << (level - 1));
        let v = IVec3::AXES[(a + 2) % 3] * (1 << (level - 1));
        [IVec3::ZERO, u, v, u + v].map(|d| Face { p: self.p + d, ..self })
    }

    fn ancestor(mut self, level: u8) -> Self {
        let axis = self.side as usize / 2;
        let plane = self.p[axis];
        self.p &= IVec3::splat(-1 << level);
        self.p[axis] = plane;
        self
    }
}

// level and material are packed with each instance, not part of the key.
// For a given minimum corner and normal only one size may be live.
#[derive(Default)]
pub struct Mesh {
    index: HashMap<Face, usize>,
    pub instances: Vec<[u8; 8]>,
    pub leaves: u32,
    pub depth: u8,
}

impl Mesh {
    fn insert(&mut self, f: Face, level: u8, material: u8) {
        let [x, y, z] = f.p.to_array().map(|n| n as u8);
        let old = self.index.insert(f, self.instances.len());
        debug_assert!(old.is_none());
        self.instances.push([x, y, z, f.side, level, material, 0, 0]);
    }

    fn remove(&mut self, f: Face) {
        let i = self.index.remove(&f).unwrap();
        self.instances.swap_remove(i);
        if let Some(&[x, y, z, side, ..]) = self.instances.get(i) {
            let p = IVec3::new(x.into(), y.into(), z.into());
            self.index.insert(Face { p, side }, i);
        }
    }

    /// The caller owns disjoint groups of leaves. Add one exactly once.
    pub fn add(&mut self, mut f: Face, material: u8) {
        self.leaves += 1;
        for level in 0..self.depth {
            let parent = f.ancestor(level + 1);
            let children = parent.children(level + 1);
            if !children.iter().all(|c| {
                *c == f || self.index.get(c).is_some_and(|&i| self.instances[i][4..6] == [level, material])
            }) {
                self.insert(f, level, material);
                return;
            }
            for child in children {
                if child != f {
                    self.remove(child);
                }
            }
            f = parent;
        }
        self.insert(f, self.depth, material);
    }

    /// Split only the containing square's path. Siblings remain merged.
    pub fn drop_leaf(&mut self, f: Face) {
        self.leaves -= 1;
        for level in 0..=self.depth {
            let root = f.ancestor(level);
            if let Some(&i) = self.index.get(&root) {
                let [_, _, _, _, size, material, ..] = self.instances[i];
                if size != level {
                    continue;
                }
                self.remove(root);
                for l in (1..=level).rev() {
                    for child in f.ancestor(l).children(l) {
                        if child != f.ancestor(l - 1) {
                            self.insert(child, l - 1, material);
                        }
                    }
                }
                return;
            }
        }
        unreachable!("expired face was absent");
    }
}

/// Each discovery has one place in the FIFO, even if thousands of rays
/// refresh it. The oldest last-seen frame is always at the front.
#[derive(Default)]
pub struct History {
    links: HashMap<Face, Seen>,
    first: Option<Face>,
    last: Option<Face>,
}

struct Seen {
    frame: u32,
    prev: Option<Face>,
    next: Option<Face>,
}

impl History {
    // Added for the comparison.
    pub fn has(&self, key: Face) -> bool {
        self.links.contains_key(&key)
    }

    pub fn keys(&self) -> impl Iterator<Item = Face> + '_ {
        self.links.keys().copied()
    }

    pub fn forget(&mut self, key: Face) -> bool {
        let Some(seen) = self.links.remove(&key) else { return false };
        if let Some(prev) = seen.prev {
            self.links.get_mut(&prev).unwrap().next = seen.next;
        } else {
            self.first = seen.next;
        }
        if let Some(next) = seen.next {
            self.links.get_mut(&next).unwrap().prev = seen.prev;
        } else {
            self.last = seen.prev;
        }
        true
    }

    pub fn touch(&mut self, key: Face, frame: u32) -> bool {
        if self.links.get(&key).is_some_and(|seen| seen.frame == frame) {
            return false;
        }
        let new = !self.forget(key);
        if let Some(last) = self.last {
            self.links.get_mut(&last).unwrap().next = Some(key);
        } else {
            self.first = Some(key);
        }
        self.links.insert(key, Seen { frame, prev: self.last, next: None });
        self.last = Some(key);
        new
    }

    pub fn expire(&mut self, frame: u32, lifetime: u32) -> Option<Face> {
        let key = self.first?;
        if frame.wrapping_sub(self.links[&key].frame) < lifetime {
            return None;
        }
        self.forget(key);
        Some(key)
    }
}
