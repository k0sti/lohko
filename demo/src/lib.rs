//! Demo and benchmark for ATOM. Everything except the thin `web` module and
//! the native binary is shared, so both runtimes do the same work.

pub mod app;
pub mod bench;
pub mod flow;
#[cfg(not(target_arch = "wasm32"))]
pub mod gamepads;
pub mod grow;
pub mod inlay;
pub mod landscape;
pub mod pad;
pub mod params;
pub mod plants;
pub mod scene;
pub mod solid;
pub mod terrain;
pub mod testbed;
pub mod things;
#[cfg(target_arch = "wasm32")]
mod web;
pub mod world;

pub use atom_render::{
    camera, chunk, contour, draw as render, mesh, models, patch, stored, stream, whole,
};

/// Milliseconds from an arbitrary start.
#[cfg(not(target_arch = "wasm32"))]
pub fn now_ms() -> f64 {
    use std::{sync::LazyLock, time::Instant};
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_secs_f64() * 1e3
}

#[cfg(target_arch = "wasm32")]
pub fn now_ms() -> f64 {
    web_sys::window().unwrap().performance().unwrap().now()
}
