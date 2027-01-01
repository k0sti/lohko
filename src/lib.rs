//! Advanced Terrain Optimized Model. Addresses descend from a single root cube.

mod io;
mod name;
mod octree;
mod pack;
mod parts;
mod place;
mod ray;
mod sha;
mod space;
mod surface;
mod transform;

pub use io::IoWorld;
pub use name::{Id, Name, Names};
pub use octree::{Checkpoint, Link, Node, Octree, Part, Placed, Plane};
pub use pack::Broken;
pub use parts::{Work, finish, pause};
pub use place::{MOST, Paste};
pub use ray::{Hit, Ray};
pub use sha::sha256;
pub use space::{Frame, Instance, Limb, Model, Pose, World};
pub use surface::{SETTLE_ROUNDS, Surface, settle, settle_steps};
pub use transform::{Symmetry, Transform};

/// A root-relative path. Each octant uses bits 0, 1, 2 for high X, Y, Z.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Address(Vec<u8>);

impl Address {
    pub fn root() -> Self {
        Self::default()
    }

    /// Number of halvings from the root.
    pub fn lod(&self) -> usize {
        self.0.len()
    }

    /// Octants in order from the root to this cell.
    pub fn octants(&self) -> &[u8] {
        &self.0
    }

    pub fn child(&self, octant: u8) -> Option<Self> {
        if octant >= 8 {
            return None;
        }
        let mut path = self.clone();
        path.0.push(octant);
        Some(path)
    }

    pub fn parent(&self) -> Option<Self> {
        let mut path = self.clone();
        path.0.pop()?;
        Some(path)
    }

    /// The cell of the same size beside this one: -X, +X, -Y, +Y, -Z or +Z.
    /// None outside the root, or if there is no such side.
    pub fn neighbour(&self, side: u8) -> Option<Self> {
        if side >= 6 {
            return None;
        }
        let (bit, up) = (1 << (side / 2), side % 2 == 1);
        let mut path = self.clone();
        // Carry until an octant that has room on that side.
        for octant in path.0.iter_mut().rev() {
            let done = (*octant & bit == 0) == up;
            *octant ^= bit;
            if done {
                return Some(path);
            }
        }
        None
    }

    /// Convert a grid coordinate at the requested LOD, up to 64 bits per axis.
    pub fn from_grid([x, y, z]: [u64; 3], lod: u8) -> Option<Self> {
        if lod > 64 || (lod < 64 && (x | y | z) >> lod != 0) {
            return None;
        }
        Some(Self(
            (0..lod)
                .rev()
                .map(|bit| {
                    let b = |v: u64| ((v >> bit) & 1) as u8;
                    b(x) | b(y) << 1 | b(z) << 2
                })
                .collect(),
        ))
    }
}
