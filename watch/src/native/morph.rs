//! A changing solid on a stationary lattice. Only the six spokes change.
//! The high-resolution rim and hub remain a separate, fixed native limb.
use super::*;

const HZ: f32 = 60.;
const PERIOD: i32 = 240;
const UNIT: i8 = -7;
const HUB: f32 = 0.047;

pub(super) fn step(seconds: f32) -> i32 {
    // Fold one four-second oscillation onto a finite set of samples.
    // Repeated visits intern the same nodes, even after hours of playback.
    let phase = ((seconds * HZ).round() as i32).rem_euclid(PERIOD);
    PERIOD / 4
        - (phase - PERIOD / 4)
            .abs()
            .min(PERIOD - (phase - PERIOD / 4).abs())
}

const WIDTH: i32 = 1 << -UNIT;
const HALF: i32 = WIDTH / 2;
const THICK: i32 = 2;

// The side planes are vertical. Evaluate the field only once per XY
// column and share the resulting leaf across four layers of cells.
fn spokes(tree: &mut Octree, bore: f32, step: i32) -> World {
    let wave = (step as f32 * TAU / PERIOD as f32).sin();
    let inv = (bore - HUB).recip();
    let edge = |q: Vec2| {
        let r = q.length();
        let t = ((r - HUB) * inv).clamp(0., 1.);
        let bend = wave * 4. * t * (1. - t);
        let turned = Vec2::from_angle(-0.31 * bend).rotate(q);
        let a = turned.x.abs();
        let b = (0.5 * a - 0.8660254 * turned.y.abs()).abs();
        (a.min(b) - 0.013)
            .max(HUB - 0.009 - r)
            .max(r - bore - 0.009)
    };
    let cell = 1. / WIDTH as f32;
    let extent = ((bore + 0.009) / cell).ceil() as i32;
    let mut cols = Vec::with_capacity((4 * extent * extent) as usize);
    let gold = tree.solid(build::GOLD);
    for y in -extent..extent {
        for x in -extent..extent {
            let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * cell;
            let d = edge(at);
            let link = if d.abs() > 2. * cell {
                if d < 0. { gold } else { Link::EMPTY }
            } else {
                let h = 0.05 * cell;
                let gradient = Vec2::from(
                    [Vec2::X, Vec2::Y]
                        .map(|axis| (edge(at + h * axis) - edge(at - h * axis)) / (2. * h)),
                );
                if gradient.length_squared() < 1e-6 {
                    if d < 0. { gold } else { Link::EMPTY }
                } else {
                    let n = gradient.extend(0.);
                    let p = Vec3::splat(0.5) - n * (d / (cell * n.length_squared()));
                    tree.plane(
                        p.as_dvec3().to_array(),
                        n.normalize().as_dvec3().to_array(),
                        build::GOLD,
                    )
                }
            };
            cols.push(link);
        }
    }

    fn slab(tree: &mut Octree, cols: &[Link], extent: i32, [x, y, z]: [i32; 3], size: i32) -> Link {
        if x >= extent
            || y >= extent
            || x + size <= -extent
            || y + size <= -extent
            || z >= THICK
            || z + size <= -THICK
        {
            return Link::EMPTY;
        }
        if size == 1 {
            return cols[((y + extent) * 2 * extent + x + extent) as usize];
        }
        let half = size / 2;
        let children = std::array::from_fn(|i| {
            let low = [x, y, z];
            slab(
                tree,
                cols,
                extent,
                [0, 1, 2].map(|a| low[a] + ((i as i32 >> a) & 1) * half),
                half,
            )
        });
        tree.branch(children)
    }
    World {
        frame: Frame::centred(0, UNIT).unwrap(),
        root: slab(tree, &cols, extent, [-HALF; 3], WIDTH),
    }
}

pub(super) struct Live {
    pub wheel: usize,
    pub rim: Adjustable,
    pub blocks: Adjustable,
    pub model: Model,
    pub tail: usize,
    pub vertex: usize,
    pub sample: Option<(i32, bool, bool, bool)>,
}

impl Live {
    pub fn new(watch: &mut Native) -> Self {
        let wheel = watch
            .model
            .limbs()
            .iter()
            .position(|l| l.name == "wheel-0")
            .unwrap();
        let Role::Gear(teeth, ..) = watch.roles[wheel] else {
            unreachable!()
        };
        let mut limbs = watch.model.limbs().to_vec();
        let mut moving = limbs[wheel].clone();
        moving.name = "spokes".into();
        moving.link = Link::EMPTY;
        limbs.push(moving);
        limbs[wheel].link = build::wheel_body(&mut watch.tree, teeth, false).root;
        let mut part = |voxels| {
            let mut out = contour(
                &watch.tree,
                &limbs[wheel],
                watch.roles[wheel],
                &mut watch.library,
                &mut watch.levels,
                voxels,
            );
            if watch.flat {
                out.swap_normals(&mut watch.library);
            }
            if watch.alternate {
                out.swap_finish(&mut watch.library);
            }
            out
        };
        Self {
            wheel,
            rim: part(false),
            blocks: part(true),
            model: Model::new(limbs).unwrap(),
            tail: 0,
            vertex: 0,
            sample: None,
        }
    }

    pub fn update(&mut self, watch: &mut Native, renderer: &mut Renderer, seconds: f32) {
        let sample = (step(seconds), watch.voxels, watch.flat, watch.alternate);
        if self.sample == Some(sample) {
            return;
        }
        let Role::Gear(teeth, ..) = watch.roles[self.wheel] else {
            unreachable!()
        };
        let world = spokes(
            &mut watch.tree,
            crate::design::wheel_rim(teeth)[0].0,
            sample.0,
        );
        self.model.set_link(watch.roles.len(), world.root);

        watch.sections = section::Sections::default();
        let lib = &mut watch.library;
        let start = lib.ranges[self.tail].0;
        lib.indices.truncate(start as usize);
        lib.vertices.truncate(self.vertex);
        lib.ranges.truncate(self.tail);
        watch.levels.truncate(self.vertex);
        let local = World {
            frame: Frame::new(0, UNIT, [0; 3]).unwrap(),
            ..world
        };
        let mut palette = FINISHES;
        if watch.alternate {
            palette[build::GOLD as usize] = crate::design::STEEL;
        }
        let lod = local.frame.depth();
        let (_, cache) = if watch.voxels {
            lib.add_voxel_world(&watch.tree, local, glam::DVec3::ZERO, lod, &palette)
        } else {
            lib.add_editable_world(&watch.tree, local, glam::DVec3::ZERO, lod, &palette)
        };
        if !watch.voxels && !watch.flat {
            cache.shade_planes(
                &mut lib.vertices[self.vertex..],
                &SurfaceMap::uniform(SurfaceStyle::smooth([true, true, false], 40.)),
                PLANE_DEGREES,
            );
        }
        watch.levels.extend(cache.grid_levels());
        renderer.replace_thing_tail(lib, self.tail, self.vertex);
        renderer.set_thing_grid(&watch.levels, self.vertex);
        self.sample = Some(sample);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cells_change_in_both_directions_on_a_fixed_grid() {
        let mut tree = Octree::new(Symmetry::None);
        let bore = crate::design::wheel_rim(21)[0].0;
        let a = spokes(&mut tree, bore, step(0.));
        let b = spokes(&mut tree, bore, step(1.));
        assert_eq!(a.frame, b.frame);
        assert_ne!(a.root, b.root);
        assert_eq!(a, spokes(&mut tree, bore, step(4.)));
        let mut changed = [0; 2];
        for x in 44..84 {
            for y in 44..84 {
                let address = lohko::Address::from_grid([x, y, 64], a.frame.depth()).unwrap();
                let [before, after] = [a, b].map(|w| {
                    let link = tree.get(w.root, &address);
                    tree.surface(link)
                        .map_or(link != Link::EMPTY, |s| s.is_solid())
                });
                if before != after {
                    changed[usize::from(after)] += 4;
                }
            }
        }
        println!("vacated {} voxels, filled {}", changed[0], changed[1]);
        assert!(changed.iter().all(|n| *n > 100));
        for n in 0..PERIOD {
            spokes(&mut tree, bore, step(n as f32 / HZ));
        }
        let count = tree.len();
        for n in PERIOD..PERIOD * 2 {
            spokes(&mut tree, bore, step(n as f32 / HZ));
        }
        assert_eq!(count, tree.len());
    }
}
