//! Advanced Terrain Optimized Model. Addresses descend from a single root cube.

mod octree;
mod surface;
mod transform;

pub use octree::{Link, Node, Octree, Part, Plane};
pub use surface::{Surface, settle};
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

    pub(crate) fn octants(&self) -> &[u8] {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_uses_high_bits_first() {
        let first = Address::root().child(5).unwrap();
        let path = Address::from_grid([2, 1, 2], 2).unwrap();
        assert_eq!(path, first.child(2).unwrap());
        assert_eq!(path.parent(), Some(first));
        assert_eq!(path.lod(), 2);
        assert!(path.child(8).is_none());
        assert!(Address::from_grid([4, 0, 0], 2).is_none());
        assert!(Address::from_grid([u64::MAX; 3], 64).is_some());
        assert!(Address::from_grid([0; 3], 65).is_none());
    }
}
