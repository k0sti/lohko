//! Demo and benchmark for ATOM. Everything except the thin `web` module and
//! the native binary is shared, so both runtimes do the same work.

pub mod app;
pub mod bench;
pub mod camera;
pub mod chunk;
pub mod contour;
pub mod flow;
pub mod landscape;
pub mod mesh;
pub mod params;
pub mod patch;
pub mod plants;
pub mod render;
pub mod scene;
pub mod terrain;
pub mod testbed;
#[cfg(target_arch = "wasm32")]
mod web;
pub mod world;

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
