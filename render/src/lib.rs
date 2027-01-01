//! Draws octrees, whole or in chunks that load around the viewer.
//!
//! What there is to draw comes from a [`stream::Source`]: [`stored::Stored`] for
//! an octree in memory, or a generator. Nothing here depends on a window, a page or a
//! clock, so it runs in a worker too. The caller gives the GL context.

pub mod air;
mod beams;
pub mod camera;
pub mod chunk;
pub mod clouds;
pub mod contour;
pub mod draw;
pub mod effects;
pub mod field;
pub mod figures;
pub mod filter;
pub mod flat;
pub mod light;
pub mod mesh;
pub mod models;
pub mod panel;
pub mod particles;
pub mod patch;
pub mod section;
mod simple;
mod still;
pub mod stored;
pub mod stream;
pub mod surface;
pub mod whole;
pub mod wires;

use glow::HasContext;

/// A program from its two shaders, which both begin with `header`.
pub(crate) unsafe fn shader(
    gl: &glow::Context,
    header: &str,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        for (kind, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{header}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        Ok(program)
    }
}
