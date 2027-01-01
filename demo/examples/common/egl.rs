//! Offscreen OpenGL without a window.

use glutin::{
    api::egl::context::PossiblyCurrentContext,
    config::{ConfigSurfaceTypes, ConfigTemplateBuilder},
    context::{ContextApi, ContextAttributesBuilder, Version},
    prelude::*,
};
use std::{error::Error, fs, path::Path};

pub fn context() -> Result<(glow::Context, PossiblyCurrentContext), Box<dyn Error>> {
    use glutin::api::egl::{device::Device, display::Display};
    let mut last: Box<dyn Error> = "no EGL device".into();
    for device in Device::query_devices()? {
        let open = || -> Result<_, Box<dyn Error>> {
            // SAFETY: a display without a window.
            let display = unsafe { Display::with_device(&device, None)? };
            let template = ConfigTemplateBuilder::default()
                .with_surface_type(ConfigSurfaceTypes::empty())
                .build();
            // SAFETY: the template asks for nothing of a window.
            let config = unsafe { display.find_configs(template)? }
                .next()
                .ok_or("no config")?;
            let attributes = ContextAttributesBuilder::new()
                .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
                .build(None);
            // SAFETY: as above.
            let context = unsafe { display.create_context(&config, &attributes)? };
            let current = context.make_current_surfaceless()?;
            // SAFETY: the context is current.
            let gl = unsafe {
                glow::Context::from_loader_function_cstr(|name| display.get_proc_address(name))
            };
            Ok((gl, current))
        };
        match open() {
            Ok(made) => return Ok(made),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Return the same downsampled RGB bytes that were written to the PNG.
pub fn write(
    path: &Path,
    pixels: &[u8],
    (wide, high): (i32, i32),
) -> Result<Vec<u8>, Box<dyn Error>> {
    // Two by two into one, bottom row first.
    let (w, h) = (wide as usize / 2, high as usize / 2);
    let mut out = Vec::with_capacity(w * h * 3);
    for y in (0..h).rev() {
        for x in 0..w {
            for c in 0..3 {
                let at = |i, j| u32::from(pixels[((y * 2 + j) * w * 2 + x * 2 + i) * 4 + c]);
                out.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8);
            }
        }
    }
    let mut encoder = png::Encoder::new(fs::File::create(path)?, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&out)?;
    Ok(out)
}
