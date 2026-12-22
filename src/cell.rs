use std::sync::Arc;

use crate::{Address, Model, Transform};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Payload {
    #[default]
    Empty,
    /// Index in the caller's material table.
    Voxel(u16),
    Model(Model),
}

impl Payload {
    pub fn turned(&self, by: Transform) -> Self {
        match self {
            Self::Model(model) => Self::Model(model.turned(by)),
            other => other.clone(),
        }
    }
}

/// Stub: names a function that would make the finer cells on demand. Nothing
/// evaluates it yet, so such a cell shows its payload like a leaf.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Function {
    pub name: String,
    /// Saved worlds must not change when the function does.
    pub version: u32,
    /// Settings and place, in the function's own format.
    pub input: Vec<u8>,
}

/// What a cell holds below its payload, and how that is turned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Detail {
    #[default]
    None,
    Cells(Arc<[Cell; 8]>, Transform),
    Function(Arc<Function>, Transform),
}

impl Detail {
    fn turned(&self, by: Transform) -> Self {
        match self {
            Self::None => Self::None,
            Self::Cells(cells, turn) => Self::Cells(cells.clone(), by.after(*turn)),
            Self::Function(f, turn) => Self::Function(f.clone(), by.after(*turn)),
        }
    }
}

/// The payload remains available as the coarse representation after subdivision.
///
/// Finer cells may be shared with other cells, in another orientation. Changing
/// them first copies what is shared, so other cells never change. `==` compares
/// how cells are stored: cells that look the same can differ in orientation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub payload: Payload,
    pub(crate) detail: Detail,
}

impl Cell {
    pub fn new(payload: Payload) -> Self {
        Self {
            payload,
            ..Self::default()
        }
    }

    pub fn with_children(payload: Payload, children: [Cell; 8]) -> Self {
        Self {
            payload,
            detail: Detail::Cells(Arc::new(children), Transform::IDENTITY),
        }
    }

    /// Stub, see [`Function`].
    pub fn with_function(payload: Payload, function: Function) -> Self {
        Self {
            payload,
            detail: Detail::Function(Arc::new(function), Transform::IDENTITY),
        }
    }

    /// The same content turned or flipped. The finer cells stay shared.
    pub fn turned(&self, by: Transform) -> Self {
        Self {
            payload: self.payload.turned(by),
            detail: self.detail.turned(by),
        }
    }

    pub fn view(&self) -> CellRef<'_> {
        CellRef {
            cell: self,
            transform: Transform::IDENTITY,
        }
    }

    /// In octant order.
    pub fn children(&self) -> Option<[CellRef<'_>; 8]> {
        self.view().children()
    }

    /// Function and how it is turned.
    pub fn function(&self) -> Option<(&Function, Transform)> {
        self.view().function()
    }

    /// Initialize finer payloads once, in octant order. Repeated calls preserve
    /// edits. Stored cells replace a function.
    pub fn subdivide(&mut self, mut init: impl FnMut(u8) -> Payload) -> &mut [Cell; 8] {
        if !self.view().has_children() {
            let children = std::array::from_fn(|i| Self::new(init(i as u8)));
            self.detail = Detail::Cells(Arc::new(children), Transform::IDENTITY);
        }
        self.children_mut().expect("just made")
    }

    pub fn children_mut(&mut self) -> Option<&mut [Cell; 8]> {
        if let Detail::Cells(_, turn) = self.detail
            && turn != Transform::IDENTITY
        {
            // Hand the turn down one level, so that octants are where they seem.
            let turned = self.children()?.map(|child| child.to_cell());
            self.detail = Detail::Cells(Arc::new(turned), Transform::IDENTITY);
        }
        match &mut self.detail {
            Detail::Cells(cells, _) => Some(Arc::make_mut(cells)),
            _ => None,
        }
    }

    /// Drop all finer cells, leaving the coarse payload.
    pub fn prune(&mut self) {
        self.detail = Detail::None;
    }

    /// Exact lookup returns None if the path crosses a leaf.
    pub fn get(&self, address: &Address) -> Option<CellRef<'_>> {
        address
            .octants()
            .iter()
            .try_fold(self.view(), |cell, &i| cell.child(i))
    }

    /// Return the finest available cell up to the requested LOD.
    pub fn sample(&self, address: &Address) -> CellRef<'_> {
        let mut cell = self.view();
        for &i in address.octants() {
            let Some(child) = cell.child(i) else {
                break;
            };
            cell = child;
        }
        cell
    }
}

/// A cell as seen from above it, through every turn on the way.
#[derive(Clone, Copy, Debug)]
pub struct CellRef<'a> {
    cell: &'a Cell,
    transform: Transform,
}

impl<'a> CellRef<'a> {
    /// The payload as stored. A model must still turn by [`CellRef::transform`].
    pub fn stored_payload(&self) -> &'a Payload {
        &self.cell.payload
    }

    pub fn transform(&self) -> Transform {
        self.transform
    }

    pub fn payload(&self) -> Payload {
        self.cell.payload.turned(self.transform)
    }

    pub fn has_children(&self) -> bool {
        matches!(self.cell.detail, Detail::Cells(..))
    }

    pub fn child(&self, octant: u8) -> Option<Self> {
        let Detail::Cells(cells, turn) = &self.cell.detail else {
            return None;
        };
        let transform = self.transform.after(*turn);
        Some(Self {
            cell: &cells[transform.inverse().octant(octant) as usize % 8],
            transform,
        })
    }

    pub fn children(&self) -> Option<[Self; 8]> {
        let Detail::Cells(cells, turn) = &self.cell.detail else {
            return None;
        };
        let transform = self.transform.after(*turn);
        let inverse = transform.inverse();
        Some(std::array::from_fn(|i| Self {
            cell: &cells[inverse.octant(i as u8) as usize % 8],
            transform,
        }))
    }

    pub fn function(&self) -> Option<(&'a Function, Transform)> {
        match &self.cell.detail {
            Detail::Function(f, turn) => Some((f, self.transform.after(*turn))),
            _ => None,
        }
    }

    pub fn to_cell(&self) -> Cell {
        self.cell.turned(self.transform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_stay_small() {
        assert_eq!(size_of::<Payload>(), 16);
        assert_eq!(size_of::<Cell>(), 32);
    }
}
