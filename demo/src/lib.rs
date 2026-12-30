//! Demo and benchmark for Lohko. Everything except the thin `web` module and
//! the native binary is shared, so both runtimes do the same work.

pub mod app;
pub mod bench;
pub mod flow;
pub mod scene;
pub mod solid;
pub mod testbed;
pub mod things;
#[cfg(target_arch = "wasm32")]
mod web;

pub use lohko_render::{
    camera, chunk, contour, draw as render, mesh, models, patch, stored, stream, whole,
};
pub use lohko_terrain::{
    city, drawn, grow, inlay, island, landscape, now_ms, params, plants, terrain, world,
};
