//! What `worker.js` beside this asks of the renderer: open a world file, tell what is in
//! it, and draw it as a camera sees it.
#![cfg(target_arch = "wasm32")]

use glam::{DVec3, Mat4};
use lohko_render::{
    draw::{Chunks, Pass, Renderer},
    patch::{CHUNK_LEVELS, Patch},
    stored::Stored,
    stream::Stream,
};
use wasm_bindgen::prelude::*;
use web_sys::WebGl2RenderingContext;

/// Cells split when nearer than this many times their size, in worlds that load in chunks.
const DETAIL: f64 = 480.0;
/// Time for loading chunks in each frame.
const LOAD_MS: f64 = 10.0;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance)]
    fn now() -> f64;
}

#[wasm_bindgen]
pub struct World {
    renderer: Renderer,
    stored: Stored,
    stream: Stream,
}

#[wasm_bindgen]
impl World {
    /// From an `IOWORLD1` file.
    #[wasm_bindgen(constructor)]
    pub fn new(gl: WebGl2RenderingContext, file: &[u8]) -> Result<World, JsValue> {
        let (stored, size) = Stored::from_io(file)?;
        Ok(World {
            renderer: Renderer::new(glow::Context::from_webgl2_context(gl))?,
            stored,
            stream: Stream::new(size),
        })
    }

    /// Metres per cell.
    pub fn cell(&self) -> f64 {
        self.stream.size() / (1u64 << (self.stored.finest + CHUNK_LEVELS)) as f64
    }

    /// Low and high corners of all there is, in cells: six numbers.
    pub fn bounds(&self) -> Vec<u32> {
        self.stored.bounds().concat()
    }

    pub fn nodes(&self) -> usize {
        self.stored.tree.len()
    }

    /// Rectangles on the GPU now.
    pub fn quads(&self) -> usize {
        self.renderer.chunk_bytes() / size_of::<Patch>()
    }

    /// Draw for an eye at a place in metres. The matrix, by columns, is for positions
    /// relative to it. True if there is more to load, so another frame shows more.
    pub fn draw(&mut self, width: i32, height: i32, matrix: &[f32], eye: &[f64]) -> bool {
        let eye = DVec3::from_slice(eye);
        let start = now();
        let late = |_| now() - start >= LOAD_MS;
        self.stream.update(
            &mut self.stored,
            eye,
            DETAIL,
            None,
            Some(&late),
            &mut self.renderer,
        );
        let pass = Pass {
            view_projection: Mat4::from_cols_slice(matrix),
            chunks: Some(Chunks {
                keys: &self.stream.drawn,
                size: self.stream.size(),
                borders: &self.stream.borders,
                eye,
                tint_lod: false,
                edges: false,
                smooth: 1.0,
                plants: false,
                walls: true,
                cut: None,
                haze: true,
            }),
        };
        self.renderer.draw(&pass, (width, height), 1.0);
        self.stream.stats.pending > 0
    }
}
