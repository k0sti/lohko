//! What people have changed about the land: it is asked for while a chunk is made, so the land
//! itself stays as its seed gives it.

/// What became of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The ground there is gone.
    Air,
    /// Something else stands there, which is drawn by others. The ground ends at it.
    Taken,
    /// Ground of a material.
    Of(u16),
}

/// Places and sizes are in the finest cells of the terrain.
pub trait Changes {
    /// Could anything in this cube be changed?
    fn meets(&self, low: [i32; 3], size: i32) -> bool;

    /// What became of a cell. Of a large one, its middle counts.
    fn at(&self, low: [i32; 3], size: i32) -> Option<Change>;
}
