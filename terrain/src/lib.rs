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
mod props;
pub mod real;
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

/// Exclusive page timings are computed by the browser from these nested totals.
pub mod timing {
    #[derive(Clone, Copy)]
    pub enum Part {
        Scripts,
        Land,
        Mesh,
        Upload,
        Models,
    }

    #[cfg(target_arch = "wasm32")]
    thread_local! {
        static TOTALS: std::cell::Cell<[f64; 5]> = const { std::cell::Cell::new([0.; 5]) };
    }

    #[cfg(target_arch = "wasm32")]
    pub fn take() -> Vec<f64> {
        TOTALS.take().to_vec()
    }

    #[inline]
    pub fn time<T>(_part: Part, work: impl FnOnce() -> T) -> T {
        #[cfg(target_arch = "wasm32")]
        let Some(window) = web_sys::window() else {
            return work();
        };
        #[cfg(target_arch = "wasm32")]
        let start = window.performance().unwrap().now();
        let result = work();
        #[cfg(target_arch = "wasm32")]
        {
            let mut totals = TOTALS.get();
            totals[_part as usize] += super::now_ms() - start;
            TOTALS.set(totals);
        }
        result
    }
}
