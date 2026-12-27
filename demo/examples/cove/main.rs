//! Cuts one cove into polygons in several ways and draws it, to find how voxels look like natural
//! ground: `cove FOLDER`. After Jakob Strobl's https://www.youtube.com/shorts/XRalmRAS1DM

mod cut;
mod land;

use std::{error::Error, fs, path::Path, time::Instant};

use cut::{Corners, Known, Samples, Surface, Triangle, dual, today};
use glam::{DVec2, DVec3, Mat4, Vec3, dvec3, vec3};
use glutin::{
    api::egl::context::PossiblyCurrentContext,
    config::{ConfigSurfaceTypes, ConfigTemplateBuilder},
    context::{ContextApi, ContextAttributesBuilder, Version},
    prelude::*,
};
use land::{Land, Material, SEA, waves};
use lohko_render::{
    draw::{Chunks, Pass, Renderer},
    light::{Light, Sky},
    mesh::Vertex,
};

#[derive(Clone, Copy, PartialEq)]
enum Shade {
    /// Every triangle by itself.
    Flat,
    /// As if nothing had an edge.
    Smooth,
    /// Rock has edges where it bends much, and the rest has none.
    ByMaterial,
    /// Each triangle in a colour of its own, to see them.
    Count,
}

/// Cosine of the angle from which on rock has an edge.
const EDGE: f32 = 0.86;

/// Its own colour.
fn colour(material: Material, normal: Vec3, at: Vec3) -> Vec3 {
    let p = at.as_dvec3();
    let flat = DVec2::new(p.x, p.z);
    let mix = |v: f64| v as f32 * 0.5 + 0.5;
    let step = |v: f32, from: f32, to: f32| ((v - from) / (to - from)).clamp(0.0, 1.0);
    let spots = mix(waves(flat / 1.3, 11) * 0.6 + waves(flat / 0.5, 12) * 0.4);
    match material {
        Material::Sand => {
            let wet = 1.0 - step(at.y, 0.45, 0.8);
            vec3(0.86, 0.70, 0.43).lerp(vec3(0.58, 0.44, 0.27), wet) * (0.96 + 0.08 * spots)
        }
        Material::Soil => {
            let bare = vec3(0.66, 0.39, 0.17).lerp(vec3(0.50, 0.29, 0.13), spots);
            let grass = vec3(0.25, 0.36, 0.11).lerp(vec3(0.38, 0.46, 0.16), spots);
            let patch = mix(waves(flat / 2.4, 13)) - 0.3;
            bare.lerp(grass, step(normal.y, 0.72, 0.88) * step(patch, 0.0, 0.15))
        }
        Material::Rock => {
            // Beds are darker and lighter.
            let bed = mix(waves(DVec2::new(p.y * 2.3, p.x * 0.05), 14));
            let front = vec3(0.24, 0.23, 0.24).lerp(vec3(0.36, 0.34, 0.33), bed);
            let top = vec3(0.60, 0.55, 0.49) * (0.92 + 0.12 * spots);
            front.lerp(top, step(normal.y, 0.35, 0.8))
        }
    }
}

/// Triangles with the light and colour of each corner.
fn shade(surface: &Surface, shade: Shade) -> Vec<Vertex> {
    let mut of_corner = vec![Vec::new(); surface.places.len()];
    let crosses: Vec<Vec3> = (surface.triangles.iter())
        .map(|t| {
            let [a, b, c] = t.corners.map(|n| surface.places[n as usize]);
            (b - a).cross(c - a)
        })
        .collect();
    for (n, t) in surface.triangles.iter().enumerate() {
        t.corners
            .iter()
            .for_each(|c| of_corner[*c as usize].push(n));
    }
    let mut out = Vec::with_capacity(crosses.len() * 3);
    for (n, t) in surface.triangles.iter().enumerate() {
        let own = crosses[n].normalize_or_zero();
        if own == Vec3::ZERO {
            continue;
        }
        for corner in t.corners {
            let at = surface.places[corner as usize];
            let around = &of_corner[corner as usize];
            let is_rock = |n: &usize| surface.triangles[*n].material == Material::Rock;
            let hard = shade == Shade::ByMaterial && around.iter().any(is_rock);
            // Those that go on from this one without an edge.
            let group = around.iter().filter(|m| match shade {
                Shade::Smooth | Shade::ByMaterial if !hard => true,
                Shade::Flat | Shade::Count => **m == n,
                _ => own.dot(crosses[**m].normalize_or_zero()) > EDGE,
            });
            let group: Vec<usize> = group.copied().collect();
            let normal = group
                .iter()
                .map(|m| crosses[*m])
                .sum::<Vec3>()
                .normalize_or(own);
            let sum = (group.iter())
                .map(|m| colour(surface.triangles[*m].material, normal, at))
                .sum::<Vec3>();
            let mut colour = sum / group.len() as f32;
            if shade == Shade::Count {
                let light = 0.75 + 0.25 * land::chance(n as i32, 1, 1) as f32;
                let two = [vec3(0.72, 0.42, 0.78), vec3(0.42, 0.47, 0.88)];
                colour = two[n % 2] * light;
            }
            let [r, g, b] = (colour * 255.0).to_array().map(|v| v as u8);
            let [x, y, z] = (normal * 127.0).to_array().map(|v| v as i8);
            out.push(Vertex {
                position: at.to_array(),
                normal: [x, y, z, 0],
                color: [r, g, b, 255],
            });
        }
    }
    out
}

/// The sea, lighter where it is shallow.
fn sea(land: &Land, into: &mut Vec<Vertex>) {
    let mut square = |x: f64, z: f64, wide: f64| {
        let corner = |i: f64, j: f64| {
            let at = dvec3(x + i * wide, SEA, z + j * wide);
            let near = at.x.abs() < 32.0 && at.z > -39.0 && at.z < 16.0;
            let depth = if near { -land.depth(at) } else { 2.0 };
            let deep = (depth / 0.8).clamp(0.0, 1.0) as f32;
            let colour = vec3(0.45, 0.55, 0.50).lerp(vec3(0.20, 0.36, 0.46), deep) * 255.0;
            Vertex {
                position: at.as_vec3().to_array(),
                normal: [0, 127, 0, 0],
                color: [colour.x as u8, colour.y as u8, colour.z as u8, 255],
            }
        };
        let [a, b, c, d] = [
            corner(0., 0.),
            corner(0., 1.),
            corner(1., 1.),
            corner(1., 0.),
        ];
        into.extend([a, b, c, a, c, d]);
    };
    for i in -32..32 {
        for j in 0..24 {
            square(f64::from(i), f64::from(j), 1.0);
        }
    }
    for i in -10..10 {
        for j in -10..4 {
            let (x, z) = (f64::from(i) * 64.0, f64::from(j) * 64.0);
            if !((-1..1).contains(&i) && (-1..1).contains(&j)) {
                square(x, z, 64.0);
            }
        }
    }
}

/// How far the middles of triangles are from the land, in millimetres: the mean, and what one
/// in twenty is over.
fn error(land: &Land, surface: &Surface, rock: bool) -> [f64; 2] {
    let of = |t: &&Triangle| (t.material == Material::Rock) == rock;
    let middles = surface.triangles.iter().filter(of).map(|t| {
        let sum: Vec3 = t.corners.iter().map(|c| surface.places[*c as usize]).sum();
        sum.as_dvec3() / 3.0
    });
    // Where the samples end is no land.
    let inside = |p: &DVec3| p.x.abs() < 31.0 && p.z > -39.0 && p.z < 15.0 && p.y > -1.5;
    let mut all: Vec<f64> = middles
        .filter(inside)
        .map(|p| land.depth(p).abs() * 1000.0)
        .collect();
    all.sort_by(f64::total_cmp);
    [
        all.iter().sum::<f64>() / all.len() as f64,
        all[all.len() * 19 / 20],
    ]
}

fn context() -> Result<(glow::Context, PossiblyCurrentContext), Box<dyn Error>> {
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

fn write(path: &Path, pixels: &[u8], (wide, high): (i32, i32)) -> Result<(), Box<dyn Error>> {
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
    Ok(())
}

/// Each with its eye and where it looks.
const VIEWS: [(&str, DVec3, DVec3); 4] = [
    ("cove", dvec3(-1.0, 9.0, 17.0), dvec3(0.5, 2.0, -10.0)),
    ("ledge", dvec3(4.0, 9.6, -16.5), dvec3(-1.0, 6.0, -24.0)),
    ("bank", dvec3(-4.0, 3.4, -9.0), dvec3(-9.0, 4.2, -22.0)),
    ("boulders", dvec3(4.0, 2.9, 13.0), dvec3(8.6, 0.9, 5.5)),
];

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).ok_or("cove FOLDER")?;
    let folder = Path::new(&folder);
    fs::create_dir_all(folder)?;
    let land = Land::new();
    let timed = |name: &str, make: &dyn Fn() -> Surface| {
        let start = Instant::now();
        let made = make();
        let ms = start.elapsed().as_millis();
        println!(
            "{name}: {} corners, {} triangles, {ms} ms",
            made.places.len(),
            made.triangles.len()
        );
        for (name, rock) in [("rock", true), ("soft", false)] {
            let [mean, most] = error(&land, &made, rock);
            println!("  {name}: {mean:.0} mm from the land, 1 in 20 over {most:.0}");
        }
        made
    };
    let samples = Samples::new(&land);
    let blocks = timed("blocks", &|| today(&land, 0.0));
    let engine = timed("engine", &|| today(&land, 1.0));
    let soft = timed("soft", &|| {
        dual(&samples, &land, Corners::Middle, Known::Planes)
    });
    let both = timed("both", &|| {
        dual(&samples, &land, Corners::ByMaterial, Known::Planes)
    });
    let depths = timed("depths", &|| {
        dual(&samples, &land, Corners::ByMaterial, Known::Depths)
    });
    let ways = [
        ("1-blocks", &blocks, Shade::Flat),
        ("2-today", &engine, Shade::Flat),
        ("3-today-shaded", &engine, Shade::ByMaterial),
        ("4-all-soft", &soft, Shade::Smooth),
        ("5-by-material", &both, Shade::ByMaterial),
        ("6-from-depths", &depths, Shade::ByMaterial),
        ("7-triangles", &both, Shade::Count),
        ("8-triangles-today", &engine, Shade::Count),
    ];
    let (gl, _current) = context()?;
    let mut renderer = Renderer::new(gl)?;
    println!("{}", renderer.description());
    let sun = Light {
        to: vec3(0.55, -0.75, -0.42).normalize(),
        colour: vec3(0.78, 0.72, 0.62),
        shadows: true,
    };
    renderer.set_sky(Sky {
        above: vec3(0.42, 0.46, 0.52),
        below: vec3(0.26, 0.23, 0.20),
        fog: 900.0,
        lights: vec![sun],
        ..Sky::default()
    });
    let size = (2000, 1600);
    renderer.prepare_offscreen(size)?;
    for (name, surface, how) in ways {
        let mut triangles = shade(surface, how);
        sea(&land, &mut triangles);
        renderer.set_loose_triangles(&triangles, DVec3::ZERO);
        for (view, eye, to) in VIEWS {
            let look = Mat4::look_at_rh(Vec3::ZERO, (to - eye).as_vec3(), Vec3::Y);
            let lens = Mat4::perspective_rh_gl(0.95, size.0 as f32 / size.1 as f32, 0.1, 2000.0);
            let pass = Pass {
                view_projection: lens * look,
                chunks: Some(Chunks {
                    keys: &[],
                    size: 1024.0,
                    borders: &[],
                    eye,
                    haze: false,
                    tint_lod: false,
                    edges: false,
                    smooth: 1.0,
                    plants: false,
                    walls: false,
                    holes: &[],
                }),
            };
            let (pixels, _) = renderer.draw_offscreen(&pass, size);
            write(&folder.join(format!("{view}-{name}.png")), &pixels, size)?;
        }
    }
    Ok(())
}
