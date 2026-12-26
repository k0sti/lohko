//! Draws octrees, whole or in chunks that load around the viewer.
//!
//! What there is to draw comes from a [`stream::Source`]: [`stored::Stored`] for
//! an octree in memory, or a generator. Nothing here depends on a window, a page or a
//! clock, so it runs in a worker too. The caller gives the GL context.

pub mod camera;
pub mod chunk;
pub mod contour;
pub mod draw;
pub mod filter;
pub mod flat;
pub mod light;
pub mod mesh;
pub mod models;
pub mod patch;
pub mod stored;
pub mod stream;
pub mod whole;
