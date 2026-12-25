//! Demo and benchmark for ATOM. Everything except the thin `web` module and
//! the native binary is shared, so both runtimes do the same work.

pub mod app;
pub mod bench;
pub mod flow;
#[cfg(not(target_arch = "wasm32"))]
pub mod gamepads;
pub mod pad;
pub mod scene;
pub mod solid;
pub mod testbed;
pub mod things;
#[cfg(target_arch = "wasm32")]
mod web;

pub use atom_render::{
    camera, chunk, contour, draw as render, mesh, models, patch, stored, stream, whole,
};
pub use atom_terrain::{grow, inlay, landscape, now_ms, params, plants, terrain, world};
