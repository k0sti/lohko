//! The watch built from native volumes. Every limb is an octree root.
//! Only the workbench and torch are outside the Model.
mod build;
mod morph;
mod section;

use crate::{
    CLOSED, Pose, lifted,
    world::{Studio, instance, studio},
};
use build::{BURN, FINISHES, HOT, Ring, UNIT};
use glam::{Quat, Vec2, Vec3, vec3};
use lohko::{Frame, Instance, Link, Model, Octree, Symmetry, World};
use lohko_render::{
    draw::Renderer,
    mesh::Vertex,
    models::{Bend, Library, Loose},
    surface::{SurfaceMap, SurfaceStyle},
};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug)]
enum Role {
    Fixed,
    Wall,
    Front,
    Glass,
    Hand(f32),
    Gear(u32, f32, f32),
    Balance,
    Train,
    Dial,
}

impl Role {
    fn angle(self, seconds: f32, clock: f32) -> f32 {
        match self {
            Self::Hand(period) => -TAU * (clock % period) / period,
            Self::Gear(_, phase, speed) => phase + speed * seconds,
            Self::Balance => 0.92 * (seconds * TAU * 2.5).sin(),
            _ => 0.,
        }
    }

    fn front(self) -> bool {
        matches!(self, Self::Front | Self::Glass | Self::Hand(_) | Self::Dial)
    }
}

// Bake both settings once. A key press swaps only the chosen attribute
// and uploads the affected spans, including after a dial edit.
struct Adjustable {
    model: usize,
    range: std::ops::Range<usize>,
    normals: Vec<[i8; 3]>,
    finishes: Vec<[u8; 4]>,
}

impl Adjustable {
    fn swap_finish(&mut self, lib: &mut Library) {
        for (v, c) in lib.vertices[self.range.clone()]
            .iter_mut()
            .zip(&mut self.finishes)
        {
            std::mem::swap(&mut v.color, c);
        }
    }

    fn swap_normals(&mut self, lib: &mut Library) {
        let vertices = &mut lib.vertices[self.range.clone()];
        for (v, n) in vertices.iter_mut().zip(&mut self.normals) {
            v.normal[..3].swap_with_slice(n);
        }
    }
}

const FIT_ROUNDS: usize = 32;
const PLANE_DEGREES: f32 = 28.;

fn surface_style(name: &str, role: Role) -> Option<SurfaceStyle> {
    let axes = match role {
        Role::Gear(..) | Role::Balance | Role::Train => [true, true, false],
        Role::Wall if name == "crown" => [false, true, true],
        _ => return None,
    };
    Some(SurfaceStyle::smooth(axes, 40.))
}

pub struct Native {
    adjustable: Vec<Adjustable>,
    cubes: Vec<Adjustable>,
    pub voxels: bool,
    pub morph: bool,
    live: Option<morph::Live>,
    sections: section::Sections,
    alternate: bool,
    flat: bool,
    pub grid: bool,
    levels: Vec<u8>,
    tree: Octree,
    model: Model,
    roles: Vec<Role>,
    clean: Link,
    sweep_at: usize,
    dial: World,
    dirty: bool,
    hot: Option<f32>,
    heated: Vec<f32>,
    library: Library,
    studio: Studio,
    parts: Vec<Loose>,
}

// The wheels occupy unit cubes. Only move shared corners of the two
// finishes on the flat top. Leaving a quarter of the cell offset keeps
// the small triangles on the inside of a turn from folding over.
fn align_inlay(vertices: &mut [Vertex], materials: impl Iterator<Item = u16>, teeth: u32) {
    let line = crate::design::inlay_radius(teeth);
    let mut seams = std::collections::HashMap::<_, u8>::new();
    for (v, id) in vertices.iter().zip(materials) {
        let p = Vec3::from(v.position) - Vec3::splat(0.5);
        if p.z > 0.016 && (p.truncate().length() - line).abs() < 0.004 {
            let bit = match id {
                build::GOLD => 1,
                build::GILT => 2,
                _ => continue,
            };
            *seams.entry(v.position.map(f32::to_bits)).or_default() |= bit;
        }
    }
    for v in vertices {
        if v.position[2] > 0.516 && seams.get(&v.position.map(f32::to_bits)) == Some(&3) {
            let xy = Vec2::new(v.position[0], v.position[1]) - Vec2::splat(0.5);
            let r = xy.length();
            let target = line + 0.0015 * (r - line).signum();
            let adjusted = xy * (1. + 0.75 * (target - r) / r) + Vec2::splat(0.5);
            v.position[..2].copy_from_slice(&adjusted.to_array());
        }
    }
}

// Mesh the normalized cube. Model::poses supplies its actual size and placement.
fn contour(
    tree: &Octree,
    limb: &lohko::Limb,
    role: Role,
    lib: &mut Library,
    levels: &mut Vec<u8>,
    voxels: bool,
) -> Adjustable {
    let n = lib.vertices.len();
    let lod = (limb.level - UNIT) as u8;
    let world = World {
        frame: Frame::new(0, -(lod as i8), [0; 3]).unwrap(),
        root: limb.link,
    };
    let style = surface_style(&limb.name, role);
    let (model, cache) = if voxels {
        lib.add_voxel_world(tree, world, glam::DVec3::ZERO, lod, &FINISHES)
    } else {
        lib.add_fitted_world(tree, world, glam::DVec3::ZERO, lod, &FINISHES, FIT_ROUNDS)
    };
    levels.extend(cache.grid_levels());
    let range = n..lib.vertices.len();
    let vertices = &mut lib.vertices[range.clone()];
    // Capture normals before either neighbour averaging or analytic
    // shading. Preserve normal.w, which tags transparent glass.
    let mut adjustable = Adjustable {
        model,
        range,
        normals: Vec::new(),
        finishes: Vec::new(),
    };
    let ring = match limb.name.as_str() {
        "case" => Some(Ring::Case),
        "back" => Some(Ring::Back),
        "bezel" => Some(Ring::Bezel),
        _ => None,
    };
    if style.is_none()
        && ring.is_none()
        && limb.name != "strap"
        && !matches!(role, Role::Glass | Role::Dial)
    {
        return adjustable;
    }
    if style.is_some() {
        let mut alternate = FINISHES;
        alternate[build::GOLD as usize] = crate::design::STEEL;
        alternate[build::GILT as usize] = crate::design::POLISH;
        if limb.name == "crown" {
            alternate[build::STEEL as usize] = crate::design::GOLD;
            alternate[build::SILVER as usize] = crate::design::GILT;
        }
        adjustable.finishes = cache.materials().map(|id| alternate[id as usize]).collect();
    }
    if voxels {
        if matches!(role, Role::Glass) {
            for v in vertices {
                v.normal[3] = 126;
            }
        }
        return adjustable;
    }
    adjustable.normals = vertices
        .iter()
        .map(|v| {
            let [x, y, z, _] = v.normal;
            [x, y, z]
        })
        .collect();
    if let Some(style) = style {
        cache.shade_planes(vertices, &SurfaceMap::uniform(style), PLANE_DEGREES);
        if let Role::Gear(teeth, ..) = role {
            align_inlay(vertices, cache.materials(), teeth);
        }
    }
    let mut ids = cache.materials();
    let pack = |normal: Vec3| {
        normal
            .normalize_or_zero()
            .extend(0.)
            .to_array()
            .map(|x| (127. * x).round() as i8)
    };
    let size = 2_f32.powi(limb.level.into());
    for v in vertices {
        let material = ids.next();
        let p = Vec3::from(v.position) - Vec3::splat(0.5);
        let [x, y, z, _] = v.normal.map(f32::from);
        let face = vec3(x, y, z) / 127.;
        // Use the same tangent field as the octree's surface planes to
        // avoid faceted highlights across the contour triangulation.
        if let Some(ring) = ring {
            let (normal, color) = ring.shade(p * size, face);
            v.color = color;
            v.normal = pack(normal);
        }
        if let Role::Gear(teeth, ..) = role {
            v.normal = pack(build::wheel_normal(teeth, p * size, face));
        }
        if matches!(role, Role::Train) {
            let q = p * size;
            let r = q.truncate().length();
            if r > 0.79 && q.z > -0.275 {
                v.normal = pack(Ring::Collar.shade(q, face).0);
            }
        }
        if limb.name == "strap" && material == Some(build::STEEL) {
            let at = p * size;
            let end = ((at.y.abs() - 0.668) / 0.51).clamp(0., 1.);
            let [x, y, z, _] = v.normal.map(f32::from);
            let mut normal = if x.abs() > 109. {
                Vec3::X * x.signum()
            } else if y.abs() > 109. {
                Vec3::Y * y.signum()
            } else if z.abs() > 109. {
                Vec3::Z * z.signum()
            } else {
                vec3(x, y, z).normalize_or_zero()
            };
            normal.y += normal.z * at.y.signum() * 0.32 * end;
            v.normal = pack(normal);
        }
        if limb.name == "strap" && material == Some(build::STRAP) && v.normal[2] > 0 {
            let at = p * size;
            let t = (at.x / 0.48).clamp(-1., 1.);
            let fade = (0.55 + 3. * (at.y.abs() - 0.96) / 3.18).min(1.) * (1. - 0.45 * t.powi(8));
            for c in &mut v.color[..3] {
                *c = (*c as f32 * fade) as u8;
            }
            v.normal = pack(vec3(0.24 * t + 2.1 * t.powi(7), 0., 1.));
        }
        if matches!(role, Role::Glass) {
            v.normal[3] = 126;
            if v.normal[2] > 0 {
                v.normal = (Vec3::Z + p.truncate().extend(0.) * 0.27)
                    .normalize()
                    .extend(1.)
                    .to_array()
                    .map(|x| (x * 126.) as i8);
            }
        }
        if matches!(role, Role::Dial) && material == Some(build::FACE) && v.normal[2] > 100 {
            let tangent = vec3(-p.y, p.x, 0.).normalize_or_zero();
            let grain = (p.y.atan2(p.x).rem_euclid(TAU) * (12791. / TAU)).sin();
            let gain = (1. - 0.65 * (p.truncate().length() / 0.41).powi(8)) * (1. + 0.10 * grain);
            for c in &mut v.color[..3] {
                *c = (*c as f32 * gain) as u8;
            }
            v.normal = (Vec3::Z + tangent * (0.135 + 0.009 * grain))
                .normalize()
                .extend(0.)
                .to_array()
                .map(|x| (x * 127.) as i8);
        }
    }
    adjustable
}

impl Native {
    pub fn new(renderer: &mut Renderer) -> Self {
        let (tree, model, roles) = build::make();
        let mut library = Library::default();
        let studio = studio(renderer, &mut library);
        let mut adjustable = Vec::new();
        let mut levels = vec![0; library.vertices.len()];
        for (limb, &role) in model.limbs().iter().zip(&roles) {
            adjustable.push(contour(&tree, limb, role, &mut library, &mut levels, false));
        }
        let clean = model.limbs().last().unwrap().link;
        let dial = World {
            root: clean,
            frame: build::dial_frame(),
        };
        println!(
            "{} octree limbs, {} nodes, {} triangles",
            roles.len(),
            tree.len(),
            library.indices.len() / 3
        );
        renderer.set_things(library.clone());
        renderer.set_thing_grid(&levels, 0);
        renderer.set_still(&[instance(studio.floor)], &[1], Default::default());
        Self {
            adjustable,
            cubes: Vec::new(),
            voxels: false,
            morph: false,
            live: None,
            sections: section::Sections::default(),
            alternate: false,
            flat: false,
            grid: false,
            levels,
            sweep_at: tree.len() + 90_000,
            tree,
            model,
            roles,
            clean,
            dial,
            dirty: false,
            hot: None,
            heated: vec![f32::NEG_INFINITY; 256 * 256],
            library,
            studio,
            parts: Vec::new(),
        }
    }

    pub fn model(&self) -> (&Octree, &Model) {
        let model = self
            .live
            .as_ref()
            .filter(|_| self.morph)
            .map_or(&self.model, |m| &m.model);
        (
            &self.tree,
            if self.sections.active() {
                &self.sections.model
            } else {
                model
            },
        )
    }

    pub fn flat_shading(&self) -> bool {
        self.flat
    }

    /// Compare the entire watch with the original contour face normals.
    pub fn toggle_normals(&mut self, renderer: &mut Renderer) {
        self.flat = !self.flat;
        for part in self
            .adjustable
            .iter_mut()
            .chain(self.live.iter_mut().map(|m| &mut m.rim))
        {
            if part.normals.is_empty() {
                continue;
            }
            part.swap_normals(&mut self.library);
            renderer.update_thing_vertices(
                part.range.start,
                &self.library.vertices[part.range.clone()],
            );
        }
    }

    /// Swap steel and gold independently of the current normals.
    pub fn toggle_finish(&mut self, renderer: &mut Renderer) {
        self.alternate = !self.alternate;
        for part in self.adjustable.iter_mut().chain(&mut self.cubes).chain(
            self.live
                .iter_mut()
                .flat_map(|m| [&mut m.rim, &mut m.blocks]),
        ) {
            if part.finishes.is_empty() {
                continue;
            }
            part.swap_finish(&mut self.library);
            renderer.update_thing_vertices(
                part.range.start,
                &self.library.vertices[part.range.clone()],
            );
        }
    }

    pub fn fresh(&mut self) {
        self.dial.root = self.clean;
        self.dirty = true;
        self.hot = None;
        self.heated.fill(f32::NEG_INFINITY);
    }

    pub fn burn(&mut self, a: Vec2, b: Vec2, time: f32, cut: f32) {
        self.sections.release(&mut self.tree);
        let (a, b) = (a * 128., b * 128.);
        let delta = b - a;
        let inv = 1. / delta.length_squared().max(1e-8);
        let lo = (a.min(b) - Vec2::splat(4.)).floor().as_i64vec2();
        let hi = (a.max(b) + Vec2::splat(4.)).ceil().as_i64vec2();
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                if p.x > cut * 128. || p.length_squared() >= 104. * 104. {
                    continue;
                }
                let r = (p - a - delta * ((p - a).dot(delta) * inv).clamp(0., 1.)).length();
                if r > 3. {
                    continue;
                }
                let z = -3 - (3. - r).floor() as i64;
                self.dial
                    .fill(&mut self.tree, [x, y, z], [x + 1, y + 1, -2], Link::EMPTY);
                self.dial
                    .paint(&mut self.tree, [x, y, -10], [x + 1, y + 1, z], BURN);
                self.dirty = true;
                self.hot = Some(time);
                // Corners on either side of a cell may share the same stroke.
                let i = ((y + 128) * 256 + x + 128) as usize;
                for k in [i, i + 1, i + 256, i + 257] {
                    self.heated[k] = time;
                }
            }
        }
    }

    fn edit(&mut self, renderer: &mut Renderer, seconds: f32) {
        if self.dirty {
            self.model.set_link(self.roles.len() - 1, self.dial.root);
        }
        if self.tree.len() > self.sweep_at {
            // Persistent edits leave earlier paths behind. Preserve the
            // original dial for swaps when reclaiming unreachable nodes.
            let mut roots = [
                self.dial,
                World {
                    root: self.clean,
                    ..self.dial
                },
            ];
            let mut models = vec![self.model.clone()];
            if let Some(live) = &self.live {
                models.push(live.model.clone());
            }
            World::sweep(&mut self.tree, &mut roots, &mut models);
            if let Some(live) = &mut self.live {
                live.model = models.pop().unwrap();
            }
            self.model = models.pop().unwrap();
            self.sweep_at = self.tree.len() + 90_000;
            self.dial = roots[0];
            self.clean = roots[1].root;
        }
        // Keep both versions of the editable dial at the end of the library.
        // On first use insert the other cube meshes just before that tail.
        let build_cubes = self.voxels && self.cubes.is_empty();
        let build_live = self.morph && self.live.is_none();
        if self.dirty || build_cubes || build_live {
            self.sections = section::Sections::default();
            let previous = self.adjustable.last().unwrap();
            let (last, vertex) = (previous.model, previous.range.start);
            let start = self.library.ranges[last].0;
            self.library.ranges.truncate(last);
            self.library.indices.truncate(start as usize);
            self.library.vertices.truncate(vertex);
            self.levels.truncate(vertex);
            if build_cubes {
                for (limb, &role) in self
                    .model
                    .limbs()
                    .iter()
                    .zip(&self.roles)
                    .take(self.roles.len() - 1)
                {
                    let mut part = contour(
                        &self.tree,
                        limb,
                        role,
                        &mut self.library,
                        &mut self.levels,
                        true,
                    );
                    if self.alternate {
                        part.swap_finish(&mut self.library);
                    }
                    self.cubes.push(part);
                }
            }
            if build_live {
                self.live = Some(morph::Live::new(self));
            }
            let limb = self.model.limbs().last().unwrap();
            let mut dial = contour(
                &self.tree,
                limb,
                Role::Dial,
                &mut self.library,
                &mut self.levels,
                false,
            );
            if self.flat {
                dial.swap_normals(&mut self.library);
            }
            *self.adjustable.last_mut().unwrap() = dial;
            if !self.cubes.is_empty() {
                self.cubes.truncate(self.roles.len() - 1);
                self.cubes.push(contour(
                    &self.tree,
                    limb,
                    Role::Dial,
                    &mut self.library,
                    &mut self.levels,
                    true,
                ));
            }
            if let Some(live) = &mut self.live {
                live.model.set_link(self.roles.len() - 1, limb.link);
                live.tail = self.library.ranges.len();
                live.vertex = self.library.vertices.len();
                live.sample = None;
                self.library
                    .ranges
                    .push((self.library.indices.len() as u32, 0));
            }
            renderer.replace_thing_tail(&self.library, last, vertex);
            renderer.set_thing_grid(&self.levels, vertex);
            self.dirty = false;
        }
        if let Some(t) = self.hot {
            if seconds >= t + 1.1 {
                self.hot = None;
            }
            let vertex = self.adjustable.last().unwrap().range.start;
            let end = self
                .live
                .as_ref()
                .map_or(self.library.vertices.len(), |m| m.vertex);
            let end = self.sections.first_vertex().map_or(end, |v| v.min(end));
            let vertices = &mut self.library.vertices[vertex..end];
            for v in vertices
                .iter_mut()
                .filter(|v| v.color[3] == 0 || v.color == FINISHES[BURN as usize])
            {
                let [x, y, _] = v
                    .position
                    .map(|p| (256. * p).round().clamp(0., 255.) as usize);
                let heat = (1. - (seconds - self.heated[y * 256 + x]) / 1.1).clamp(0., 1.);
                v.color = if heat > 0. {
                    let mut colour = FINISHES[HOT as usize];
                    colour[0] = (44. + 211. * heat.sqrt()) as u8;
                    colour[1] = (18. + 111. * heat * heat) as u8;
                    colour
                } else {
                    FINISHES[BURN as usize]
                };
            }
            renderer.update_thing_vertices(vertex, vertices);
        }
    }

    /// The demo broadcast uses the same octrees and model edits as the bench.
    pub fn broadcast(
        &mut self,
        renderer: &mut Renderer,
        size: (i32, i32),
        seconds: f64,
        hour: f64,
    ) -> lohko_render::draw::Pass<'static> {
        let shot = crate::shot(seconds);
        self.assemble(
            renderer,
            seconds as f32,
            (hour.rem_euclid(12.) * 3600.) as f32,
            shot.pose,
        );
        self.studio.ident.place(
            &mut self.parts,
            &shot,
            size.0 as f32 / size.1 as f32,
            hour,
            self.studio.floor,
        );
        renderer.set_loose(&self.parts, Default::default(), None);
        crate::view(size, shot.eye, shot.aim, crate::UP)
    }

    pub fn tick(&mut self, renderer: &mut Renderer, seconds: f32, clock: f32, pose: Pose) {
        self.assemble(renderer, seconds, clock, pose);
        renderer.set_loose(&self.parts, Default::default(), None);
    }

    fn assemble(&mut self, renderer: &mut Renderer, seconds: f32, clock: f32, pose: Pose) {
        self.sections.release(&mut self.tree);
        self.edit(renderer, seconds);
        if self.morph {
            let mut live = self.live.take().unwrap();
            live.update(self, renderer, seconds);
            self.live = Some(live);
        }
        if self.grid && self.voxels {
            renderer.show_voxel_wires();
        } else {
            renderer.show_thing_grid(self.grid);
        }
        let inst = Instance {
            joints: self
                .roles
                .iter()
                .map(|role| {
                    let angle = if self.morph {
                        role.angle(0., 0.)
                    } else {
                        role.angle(seconds, clock)
                    };
                    Quat::from_rotation_z(angle).as_dquat().to_array()
                })
                .collect(),
            ..Instance::default()
        };
        self.parts.clear();
        let offset = lifted(pose.lift);
        let poses = self
            .live
            .as_ref()
            .filter(|_| self.morph)
            .map_or(&self.model, |m| &m.model)
            .poses(&inst);
        let mut sections = std::mem::take(&mut self.sections);
        // Keep axis-aligned cuts on the cell lattice.
        let cut = if pose.cut < CLOSED {
            (pose.cut * 128.).round() / 128.
        } else {
            CLOSED
        };
        sections.update(self, renderer, &poses, cut);
        self.sections = sections;
        let live = self.live.as_ref().filter(|_| self.morph);
        let geometry = if self.voxels {
            &self.cubes
        } else {
            &self.adjustable
        };
        for (i, (p, role)) in poses
            .into_iter()
            .zip(self.roles.iter().chain([&Role::Fixed]))
            .enumerate()
        {
            if pose.torch && matches!(role, Role::Hand(_) | Role::Glass) {
                continue;
            }
            if pose.cut >= CLOSED
                && pose.lift == 0.
                && (i == self.roles.len()
                    || matches!(role, Role::Gear(..) | Role::Balance | Role::Train))
            {
                continue;
            }
            let mesh = match live {
                Some(m) if i == self.roles.len() => m.tail,
                Some(m) if i == m.wheel => {
                    if self.voxels {
                        m.blocks.model
                    } else {
                        m.rim.model
                    }
                }
                _ => geometry[i].model,
            };
            let mut item = instance(mesh);
            let origin = glam::DVec3::from(p.position).as_vec3();
            let rot = glam::DQuat::from_array(p.rotation).as_quat();
            item.middle = (origin + if role.front() { offset } else { Vec3::ZERO }).to_array();
            item.turn = rot.to_array();
            item.size = [p.scale as f32; 3];
            self.sections.place(i, item, &mut self.parts);
        }
        if let Some(at) = pose.tip {
            let mut nozzle = self.studio.nozzle;
            nozzle.middle = (at.extend(-0.013) + offset).to_array();
            nozzle.turn =
                Quat::from_rotation_arc(Vec3::Z, vec3(0.72, 0.48, 0.60).normalize()).to_array();
            self.parts.push(nozzle);
        }
        for item in &mut self.parts {
            item.middle[0] += pose.shift;
        }
    }
}

/// Build the articulated model and its RGB/finish palette without a renderer.
pub fn model() -> (Octree, Model, &'static [[u8; 4]]) {
    let (tree, model, _) = build::make();
    (tree, model, &FINISHES)
}

/// Export the material roots as one native, multi-root LOHK pack. LOHK
/// contains geometry only, so keep the ordered rig and palette alongside it.
pub fn export(dir: &std::path::Path) -> std::io::Result<()> {
    use std::{fmt::Write, fs};
    let (tree, model, roles) = build::make();
    let roots: Vec<_> = model.limbs().iter().map(|l| l.link).collect();
    let pack = tree.save(&roots, 16, &mut lohko::Names::default(), &lohko::sha256);
    let mut rig = format!(
        "geometry = \"watch.lohk\"\nunit = {UNIT}\nfit_rounds = {FIT_ROUNDS}\nfinishes = {FINISHES:?}\n"
    );
    for (i, (limb, role)) in model.limbs().iter().zip(&roles).enumerate() {
        writeln!(
            rig,
            "\n[[limbs]]\nroot = {i}\nname = {:?}\nlevel = {}\ncorner = {:?}\npivot = {:?}",
            limb.name, limb.level, limb.corner, limb.pivot
        )
        .unwrap();
        if let Some(style) = surface_style(&limb.name, *role) {
            writeln!(rig,"smooth_axes = {:?}\ncrease_degrees = {}\nplane_degrees = {PLANE_DEGREES}\npreserve_planes = {}\npreserve_edges = {}",style.smooth_axes,style.crease_angle,style.preserve_planes,style.preserve_edges).unwrap();
        }
        if let Some(parent) = limb.parent {
            writeln!(rig, "parent = {parent}").unwrap();
        }
        match role {
            Role::Hand(period) => writeln!(rig, "hand_period_seconds = {period}").unwrap(),
            Role::Gear(teeth, angle, speed) => {
                writeln!(rig, "teeth = {teeth}").unwrap();
                writeln!(rig, "angle = {angle}\nradians_per_second = {speed}").unwrap()
            }
            Role::Balance => writeln!(rig, "amplitude = 0.92\nhertz = 2.5").unwrap(),
            Role::Glass => writeln!(rig, "clear = 126").unwrap(),
            _ => {}
        }
        if role.front() {
            writeln!(rig, "front = true").unwrap();
        }
    }
    fs::create_dir_all(dir)?;
    fs::write(dir.join("watch.lohk"), pack)?;
    fs::write(dir.join("watch.toml"), rig)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wheel_inlays_preserve_triangle_winding() {
        let mut tree = Octree::new(Symmetry::None);
        for teeth in crate::design::wheels().map(|w| w.0).chain([24]) {
            let world = build::wheel(&mut tree, teeth);
            let mut library = Library::default();
            let (_, cache) = library.add_fitted_world(
                &tree,
                world,
                glam::DVec3::splat(-0.5),
                world.frame.depth(),
                &FINISHES,
                FIT_ROUNDS,
            );
            let vertices = &mut library.vertices;
            let original: Vec<_> = vertices.iter().map(|v| Vec3::from(v.position)).collect();
            align_inlay(vertices, cache.materials(), teeth);
            let mut moved = 0;
            for tri in library.indices.chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|i| original[tri[i] as usize]);
                let [d, e, f] = [0, 1, 2].map(|i| Vec3::from(vertices[tri[i] as usize].position));
                if [a, b, c] != [d, e, f] {
                    moved += 1;
                    assert!(
                        (b - a).cross(c - a).dot((e - d).cross(f - d)) > 0.,
                        "folded inlay on wheel with {teeth} teeth"
                    );
                }
            }
            assert!(moved > 0);
        }
    }

    #[test]
    fn all_limbs_round_trip_and_rotate_around_their_pivots() {
        let (tree, model, roles) = build::make();
        let roots: Vec<_> = model.limbs().iter().map(|l| l.link).collect();
        assert_eq!(roots.len(), 21);
        assert!(roots.iter().all(|l| *l != Link::EMPTY));
        let hash = &lohko::sha256;
        let mut names = lohko::Names::default();
        let pack = tree.save(&roots, 16, &mut names, hash);
        let mut other = Octree::new(Symmetry::None);
        let loaded = other.load(&pack).unwrap();
        let mut other_names = lohko::Names::default();
        assert_eq!(roots.len(), loaded.len());
        for (a, b) in roots.into_iter().zip(loaded) {
            assert_eq!(
                names.name(&tree, a, hash),
                other_names.name(&other, b, hash)
            );
        }
        let inst = Instance {
            joints: roles
                .iter()
                .map(|r| glam::DQuat::from_rotation_z(r.angle(2.3, 658.) as f64).to_array())
                .collect(),
            ..Instance::default()
        };
        for (pose, limb) in model.poses(&inst).iter().zip(model.limbs()) {
            let local = std::array::from_fn(|i| (limb.pivot[i] - limb.corner[i]) / pose.scale);
            let pivot = glam::DVec3::from(pose.point(local));
            assert!(pivot.distance(limb.pivot.into()) < 1e-8);
        }
    }
}
