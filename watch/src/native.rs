//! A second, independently authored watch. Every limb is an octree root.
//! Only the workbench, torch and section highlights are outside the Model.
mod build;

use crate::{
    CLOSED, Pose, lifted,
    world::{Studio, instance, studio},
};
use build::{BURN, FINISHES, HOT};
use glam::{Quat, Vec2, Vec3, vec3};
use lohko::{Frame, Instance, Link, Model, Octree, Symmetry, World};
use lohko_render::{
    draw::Renderer,
    models::{Bend, Library, Loose},
};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug)]
enum Role {
    Fixed,
    Wall,
    Front,
    Glass,
    Hand(f32),
    Gear(f32, f32),
    Balance,
    Train,
    Dial,
}

impl Role {
    fn angle(self, seconds: f32, clock: f32) -> f32 {
        match self {
            Self::Hand(period) => -TAU * (clock % period) / period,
            Self::Gear(phase, speed) => phase + speed * seconds,
            Self::Balance => 0.92 * (seconds * TAU * 2.5).sin(),
            _ => 0.,
        }
    }

    fn front(self) -> bool {
        matches!(self, Self::Front | Self::Glass | Self::Hand(_) | Self::Dial)
    }
}

pub struct Native {
    tree: Octree,
    model: Model,
    roles: Vec<Role>,
    clean: Link,
    dial: World,
    dirty: bool,
    hot: Option<f32>,
    heated: Vec<f32>,
    library: Library,
    studio: Studio,
    first: usize,
    vertex: usize,
    parts: Vec<Loose>,
}

// Mesh the normalized cube. Model::poses supplies its actual size and placement.
fn contour(tree: &Octree, limb: &lohko::Limb, role: Role, lib: &mut Library) {
    let n = lib.vertices.len();
    let lod = (limb.level + 7) as u8;
    let world = World {
        frame: Frame::new(0, -(lod as i8), [0; 3]).unwrap(),
        root: limb.link,
    };
    lib.add_world(tree, world, glam::DVec3::ZERO, lod, &FINISHES);
    for v in &mut lib.vertices[n..] {
        let p = Vec3::from(v.position) - Vec3::splat(0.5);
        // Use the same tangent field as the octree's surface planes to
        // avoid faceted highlights across the contour triangulation.
        if matches!(limb.name.as_str(), "bezel" | "case") {
            let profile = build::profile(limb.name == "bezel");
            let mut normal = build::gradient(&profile, p * 256.);
            if normal.z > 0.95 {
                normal += p.truncate().extend(0.) * 0.12;
            }
            v.normal = normal
                .normalize_or_zero()
                .extend(0.)
                .to_array()
                .map(|x| (127. * x).round() as i8);
        }
        if matches!(role, Role::Glass) {
            v.normal[3] = 126;
            if v.normal[2] > 100 {
                v.normal = (Vec3::Z + p.truncate().extend(0.) * 0.28)
                    .normalize()
                    .extend(1.)
                    .to_array()
                    .map(|x| (x * 126.) as i8);
            }
        }
        if matches!(role, Role::Dial) && v.color == FINISHES[10] && v.normal[2] > 100 {
            let tangent = vec3(-p.y, p.x, 0.).normalize_or_zero();
            v.normal = (Vec3::Z + tangent * 0.14)
                .normalize()
                .extend(0.)
                .to_array()
                .map(|x| (x * 127.) as i8);
        }
    }
}

impl Native {
    pub fn new(renderer: &mut Renderer) -> Self {
        let (tree, model, roles) = build::make();
        let mut library = Library::default();
        let studio = studio(renderer, &mut library);
        let first = library.ranges.len();
        let mut vertex = 0;
        for (limb, &role) in model.limbs().iter().zip(&roles) {
            vertex = library.vertices.len();
            contour(&tree, limb, role, &mut library);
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
        renderer.set_still(&[instance(studio.floor)], &[1], Default::default());
        Self {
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
            first,
            vertex,
            parts: Vec::new(),
        }
    }

    pub fn model(&self) -> (&Octree, &Model) {
        (&self.tree, &self.model)
    }

    pub fn fresh(&mut self) {
        self.dial.root = self.clean;
        self.dirty = true;
        self.hot = None;
        self.heated.fill(f32::NEG_INFINITY);
    }

    pub fn burn(&mut self, a: Vec2, b: Vec2, time: f32, cut: f32) {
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
        let last = self.first + self.roles.len() - 1;
        if self.dirty {
            let mut limbs = self.model.limbs().to_vec();
            limbs.last_mut().unwrap().link = self.dial.root;
            self.model = Model::new(limbs).unwrap();
            // Persistent edits leave earlier paths behind. Preserve the
            // original dial for swaps when reclaiming unreachable nodes.
            if self.tree.len() > 120_000 {
                let mut roots = [
                    self.dial,
                    World {
                        root: self.clean,
                        ..self.dial
                    },
                ];
                World::sweep(
                    &mut self.tree,
                    &mut roots,
                    std::slice::from_mut(&mut self.model),
                );
                self.dial = roots[0];
                self.clean = roots[1].root;
            }
            let start = self.library.ranges[last].0;
            self.library.ranges.truncate(last);
            self.library.indices.truncate(start as usize);
            self.library.vertices.truncate(self.vertex);
            contour(
                &self.tree,
                self.model.limbs().last().unwrap(),
                Role::Dial,
                &mut self.library,
            );
            renderer.replace_thing_tail(&self.library, last, self.vertex);
            self.dirty = false;
        }
        if let Some(t) = self.hot {
            if seconds >= t + 1.1 {
                self.hot = None;
            }
            let vertices = &mut self.library.vertices[self.vertex..];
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
            renderer.update_thing_vertices(self.vertex, vertices);
        }
    }

    pub fn tick(&mut self, renderer: &mut Renderer, seconds: f32, clock: f32, pose: Pose) {
        self.edit(renderer, seconds);
        let inst = Instance {
            joints: self
                .roles
                .iter()
                .map(|role| {
                    Quat::from_rotation_z(role.angle(seconds, clock))
                        .as_dquat()
                        .to_array()
                })
                .collect(),
            ..Instance::default()
        };
        self.parts.clear();
        let offset = lifted(pose.lift);
        for (i, (p, role)) in self
            .model
            .poses(&inst)
            .into_iter()
            .zip(&self.roles)
            .enumerate()
        {
            if pose.torch && matches!(role, Role::Hand(_) | Role::Glass) {
                continue;
            }
            if pose.cut >= CLOSED
                && pose.lift == 0.
                && matches!(role, Role::Gear(..) | Role::Balance | Role::Train)
            {
                continue;
            }
            let mut item = instance(self.first + i);
            let origin = glam::DVec3::from(p.position).as_vec3();
            let rot = glam::DQuat::from_array(p.rotation).as_quat();
            item.middle = (origin + if role.front() { offset } else { Vec3::ZERO }).to_array();
            item.turn = rot.to_array();
            item.size = [p.scale as f32; 3];
            if pose.cut < CLOSED && (role.front() || matches!(role, Role::Wall)) {
                item.bend = Bend::section(
                    rot.inverse() * Vec3::X,
                    (pose.cut - origin.x) / p.scale as f32,
                );
            }
            self.parts.push(item);
        }
        if let Some(at) = pose.tip {
            let mut nozzle = self.studio.nozzle;
            nozzle.middle = (at.extend(-0.013) + offset).to_array();
            nozzle.turn =
                Quat::from_rotation_arc(Vec3::Z, vec3(0.72, 0.48, 0.60).normalize()).to_array();
            self.parts.push(nozzle);
        }
        if pose.cut < CLOSED {
            for (shift, radii, z) in [
                (Vec3::ZERO, [107., 127.], [-44., -10.]),
                (offset, [103., 126.], [-6., 8.]),
                (offset, [0., 104.], [-10., -2.]),
            ] {
                let [inner, outer] =
                    radii.map(|r: f32| ((r / 128.).powi(2) - pose.cut.powi(2)).max(0.).sqrt());
                if outer <= inner {
                    continue;
                }
                for y in [-outer, inner] {
                    let mut cap = self.studio.cap;
                    cap.middle = (shift + vec3(pose.cut, y, z[0] / 128.)).to_array();
                    cap.size = [1., outer - inner, (z[1] - z[0]) / 128.];
                    self.parts.push(cap);
                }
            }
        }
        for item in &mut self.parts {
            item.middle[0] += pose.shift;
        }
        renderer.set_loose(&self.parts, Default::default(), None);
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
    let mut rig = format!("geometry = \"watch.lohk\"\nunit = -7\nfinishes = {FINISHES:?}\n");
    for (i, (limb, role)) in model.limbs().iter().zip(&roles).enumerate() {
        writeln!(
            rig,
            "\n[[limbs]]\nroot = {i}\nname = {:?}\nlevel = {}\ncorner = {:?}\npivot = {:?}",
            limb.name, limb.level, limb.corner, limb.pivot
        )
        .unwrap();
        if let Some(parent) = limb.parent {
            writeln!(rig, "parent = {parent}").unwrap();
        }
        match role {
            Role::Hand(period) => writeln!(rig, "hand_period_seconds = {period}").unwrap(),
            Role::Gear(angle, speed) => {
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
