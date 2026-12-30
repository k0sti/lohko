//! Models from shapes: boxes, rods, cones and others that add, cut and paint. They become voxels,
//! full or cut by a plane, and then meshes. A model has parts that can move, and small movements of
//! its own. Nothing here knows of any model.

pub mod detail;
pub mod figure;
mod maker;
mod material;
mod mesh;

pub use lohko::Work;
pub use maker::{Axis, Hold, Kept, MOST_WIDE, Maker, Model, Motion, Part, Piece};
pub use material::{Mat, Material, Materials, Pattern};
pub use mesh::{Bulk, Far};
