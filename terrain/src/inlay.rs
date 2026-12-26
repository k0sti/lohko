//! Something that is set into the huge world, such as a road: cells of its own among those
//! of the terrain, in the same octree, and ground that makes room for it.

use lohko::{Link, Octree};

use crate::landscape::Climate;

/// Materials from this one up are those of an inlay.
pub const FIRST: u16 = 64;

/// Only for worlds without overhangs. Places and sizes of cells are in the finest cells of
/// the terrain.
pub trait Inlay: Send + Sync {
    /// Height of the ground over the sea at a place, in metres, given what it would be. May
    /// change what grows there.
    fn ground(&self, place: [f64; 2], height: f64, climate: &mut Climate) -> f64;

    /// Could anything be in this cube?
    fn meets(&self, low: [i32; 3], size: i32) -> bool;

    /// What is in a cell instead of ground, or [`Link::EMPTY`].
    fn cell(&self, tree: &mut Octree, low: [i32; 3], size: i32) -> Link;

    /// Nothing is higher than this over a square, if there is anything.
    fn top(&self, low: [i32; 2], size: i32) -> Option<i32>;

    fn color(&self, material: u16) -> [u8; 3];
}
