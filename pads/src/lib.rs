//! Gamepads, for all that have a window or a page.

#[cfg(not(target_arch = "wasm32"))]
pub mod gamepads;
pub mod pad;
