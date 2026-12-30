//! The huge world: land, climate and plants from a seed, in the same octree at every size, and
//! what has been changed about it since.

pub mod changes;
pub mod city;
pub mod drawn;
pub mod grow;
pub mod inlay;
pub mod island;
pub mod landscape;
pub mod materials;
pub mod nature;
mod packed;
pub mod params;
pub mod plan;
pub mod plants;
pub mod spots;
pub mod terrain;
pub mod water;
pub mod world;

use lohko_render::mesh;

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
