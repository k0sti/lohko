//! Draws a world into a picture, on the graphics card but without a window.

#[cfg(not(target_os = "macos"))]
pub use card::Drawer;
#[cfg(target_os = "macos")]
pub use none::Drawer;

/// The largest picture, in pixels.
pub const LARGEST: [usize; 2] = [1280, 720];

#[cfg(not(target_os = "macos"))]
mod card {
    use glutin::{
        api::egl::{
            context::PossiblyCurrentContext, device::Device, display::Display, surface::Surface,
        },
        config::{Api, ConfigSurfaceTypes, ConfigTemplateBuilder},
        context::{ContextApi, ContextAttributesBuilder, Version},
        prelude::*,
        surface::{PbufferSurface, SurfaceAttributesBuilder},
    };
    use lohko_app::{App, Gaze, Look, Picture};
    use lohko_render::draw::Renderer;
    use std::{error::Error, num::NonZeroU32};

    use super::LARGEST;

    /// Plants and details come after the land that they are on.
    const TIMES: usize = 2;

    pub struct Drawer {
        // Dropped in this order: what is in the graphics card before what it was made with.
        picture: Picture,
        gl: glow::Context,
        _surface: Surface<PbufferSurface>,
        _context: PossiblyCurrentContext,
    }

    impl Drawer {
        /// With the first graphics card that can do it.
        pub fn new() -> Result<Self, String> {
            let mut last = "there is no graphics card".to_owned();
            for device in Device::query_devices().map_err(|e| e.to_string())? {
                match Self::on(&device) {
                    Ok(made) => return Ok(made),
                    Err(error) => last = error.to_string(),
                }
            }
            Err(last)
        }

        fn on(device: &Device) -> Result<Self, Box<dyn Error>> {
            // SAFETY: a display that belongs to no window system.
            let display = unsafe { Display::with_device(device, None)? };
            let template = ConfigTemplateBuilder::new()
                .with_surface_type(ConfigSurfaceTypes::PBUFFER)
                .with_depth_size(24)
                .with_api(Api::OPENGL)
                .build();
            // SAFETY: the template asks for nothing of a window.
            let config = unsafe { display.find_configs(template)? }
                .max_by_key(|c| Some(c.num_samples()).filter(|n| *n <= 4))
                .ok_or("it can't draw without a window")?;
            let attributes = ContextAttributesBuilder::new()
                .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
                .build(None);
            let [wide, high] = LARGEST.map(|v| NonZeroU32::new(v as u32).expect("it is not 0"));
            let size = SurfaceAttributesBuilder::<PbufferSurface>::new().build(wide, high);
            // SAFETY: both are of this display, and are kept as long as what is made with them.
            let (surface, context) = unsafe {
                let context = display.create_context(&config, &attributes)?;
                let surface = display.create_pbuffer_surface(&config, &size)?;
                let context = context.make_current(&surface)?;
                (surface, context)
            };
            // SAFETY: the context is current.
            let gl = || unsafe {
                glow::Context::from_loader_function_cstr(|name| display.get_proc_address(name))
            };
            let mut picture = Picture::new(Renderer::new(gl())?);
            // An eye sees one picture, and the next one may be elsewhere.
            (picture.whole, picture.in_sight) = (true, true);
            Ok(Self {
                picture,
                gl: gl(),
                _surface: surface,
                _context: context,
            })
        }

        /// For a world that was opened anew.
        pub fn clear(&mut self) {
            self.picture.clear();
        }

        /// What an eye sees: rows of red, green and blue, the highest first.
        pub fn draw(&mut self, app: &App, gaze: Gaze, [wide, high]: [usize; 2]) -> Vec<u8> {
            assert!(wide <= LARGEST[0] && high <= LARGEST[1]);
            let size = (wide as i32, high as i32);
            self.picture.gaze = Some(gaze);
            // Not used, as there is an eye.
            let look = Look {
                yaw: 0.0,
                pitch: 0.0,
                far: 1.0,
            };
            for _ in 0..TIMES {
                self.picture.draw(app, size, look, 0.0, 0.0);
            }
            let mut pixels = vec![0; wide * high * 4];
            // SAFETY: the buffer has room for all pixels.
            unsafe {
                use glow::HasContext;
                self.gl.read_pixels(
                    0,
                    0,
                    size.0,
                    size.1,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelPackData::Slice(Some(&mut pixels)),
                );
            }
            let rows = pixels.chunks_exact(wide * 4).rev();
            rows.flat_map(|row| {
                row.as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2]])
            })
            .collect()
        }
    }
}

/// EGL isn't there on a Mac.
#[cfg(target_os = "macos")]
mod none {
    use lohko_app::{App, Gaze};

    pub enum Drawer {}

    impl Drawer {
        pub fn new() -> Result<Self, String> {
            Err("it is a Mac, where that isn't built yet".into())
        }

        pub fn clear(&mut self) {
            match *self {}
        }

        pub fn draw(&mut self, _: &App, _: Gaze, _: [usize; 2]) -> Vec<u8> {
            match *self {}
        }
    }
}

/// Four pictures of one size as one: two above, and two below.
pub fn four(all: &[Vec<u8>; 4], [wide, high]: [usize; 2]) -> Vec<u8> {
    let mut out = Vec::with_capacity(wide * high * 12);
    for [left, right] in [[&all[0], &all[1]], [&all[2], &all[3]]] {
        for (l, r) in (left.chunks_exact(wide * 3)).zip(right.chunks_exact(wide * 3)) {
            out.extend_from_slice(l);
            out.extend_from_slice(r);
        }
    }
    out
}

pub fn png(rows: &[u8], [wide, high]: [usize; 2]) -> Result<Vec<u8>, String> {
    let write = || -> Result<Vec<u8>, png::EncodingError> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, wide as u32, high as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header()?.write_image_data(rows)?;
        Ok(out)
    };
    write().map_err(|e| e.to_string())
}
