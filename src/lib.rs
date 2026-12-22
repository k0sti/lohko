//! Advanced Terrain Optimized Model. Addresses descend from a single root cube.

use std::sync::Arc;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Payload {
    #[default]
    Empty,
    /// Index in the caller's material table.
    Voxel(u16),
    /// Shared, so that repeated and recursive models stay small.
    Model(Arc<PolygonModel>),
}

/// Simplified triangle soup. Each coordinate spans the cell from 0 to u16::MAX.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolygonModel {
    pub triangles: Vec<[[u16; 3]; 3]>,
    /// Index in the caller's material table.
    pub material: u16,
    /// Sides where solid neighbours meet the model without a gap, so that their
    /// faces there are hidden. Bits from low: -X, +X, -Y, +Y, -Z, +Z.
    pub filled_sides: u8,
    /// Opaque identifier resolved by the caller.
    pub generator: Option<String>,
}

/// The payload remains available as the coarse representation after subdivision.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub payload: Payload,
    children: Option<Box<[Cell; 8]>>,
}

impl Cell {
    pub fn new(payload: Payload) -> Self {
        Self {
            payload,
            children: None,
        }
    }

    pub fn children(&self) -> Option<&[Cell; 8]> {
        self.children.as_deref()
    }

    /// Initialize finer payloads once, in octant order. Repeated calls preserve edits.
    pub fn subdivide(&mut self, mut init: impl FnMut(u8) -> Payload) -> &mut [Cell; 8] {
        self.children
            .get_or_insert_with(|| Box::new(std::array::from_fn(|i| Self::new(init(i as u8)))))
    }

    pub fn children_mut(&mut self) -> Option<&mut [Cell; 8]> {
        self.children.as_deref_mut()
    }

    /// Drop all finer cells, leaving the coarse payload.
    pub fn prune(&mut self) {
        self.children = None;
    }

    /// Exact lookup returns None if the path crosses a leaf.
    pub fn get(&self, address: &Address) -> Option<&Self> {
        address
            .0
            .iter()
            .try_fold(self, |cell, &i| Some(&cell.children()?[i as usize]))
    }

    /// Return the finest available cell up to the requested LOD.
    pub fn sample(&self, address: &Address) -> &Self {
        let mut cell = self;
        for &i in &address.0 {
            let Some(children) = cell.children() else {
                break;
            };
            cell = &children[i as usize];
        }
        cell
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

    #[test]
    fn refinement_preserves_coarse_model_and_siblings() {
        let model = Payload::Model(Arc::new(PolygonModel {
            triangles: vec![[[0, 0, 0], [1, 0, 0], [0, 1, 0]]],
            material: 0,
            filled_sides: 0,
            generator: Some("hill".into()),
        }));
        let mut root = Cell::new(model.clone());
        root.subdivide(|_| Payload::Empty)[5].subdivide(|i| Payload::Voxel(i.into()));
        root.subdivide(|_| panic!("already split"));
        assert_eq!(root.sample(&Address::root()).payload, model);
        let path = Address::from_grid([2, 1, 2], 2).unwrap();
        assert_eq!(root.get(&path).unwrap().payload, Payload::Voxel(2));
        let sparse = Address::from_grid([0; 3], 2).unwrap();
        assert!(root.get(&sparse).is_none());
        assert_eq!(root.sample(&sparse).payload, Payload::Empty);
        root.children_mut().unwrap()[5].prune();
        assert!(root.get(&path).is_none());
        assert_eq!(root.sample(&path).payload, Payload::Empty);
        root.prune();
        assert_eq!(root, Cell::new(model));
    }
}
