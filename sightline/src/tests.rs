use super::*;

fn rough(size: i32, density: u32) -> World {
    let mut world = World::new(IVec3::splat(size));
    let mut n = 7u32;
    for i in 0..size.pow(3) {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        let p = IVec3::new(i % size, i / size % size, i / size / size);
        // Clumps, so there are empty and full parts of all sizes.
        let clump = (p >> 2i32).dot(IVec3::new(73, 179, 283)) as u32 % 7;
        if (n >> 16) % 100 < density * clump && p.distance_squared(IVec3::splat(size / 2)) > 30 {
            world.put(p, 1 + (n >> 24 & 3) as u8);
        }
    }
    world.finish();
    world
}

fn rays(n: u32) -> impl Iterator<Item = Vec3> {
    (0..n).map(move |i| {
        let y = 1. - 2. * (i as f32 + 0.5) / n as f32;
        let (s, c) = (i as f32 * 2.399963).sin_cos();
        let r = (1. - y * y).sqrt();
        Vec3::new(c * r, y, s * r)
    })
}

/// The plain way: small steps along the ray.
fn walk(world: &World, eye: Vec3, ray: Vec3) -> Option<IVec3> {
    (0..).map(|i| (eye + ray * (i as f32 * 0.002)).floor().as_ivec3())
        .take_while(|p| p.as_uvec3().cmplt(world.size.as_uvec3()).all())
        .find(|p| world.get(0, *p) != AIR)
}

fn camera(eye: Vec3, turn: f32, tilt: f32) -> [f32; 12] {
    let (s, c) = turn.sin_cos();
    let (t, u) = tilt.sin_cos();
    let (v, h) = (0.535, 0.535 * 16. / 9.);
    [eye.x, eye.y, eye.z, s * u, t, -c * u, c * h, 0., s * h, -s * t * v, u * v, c * t * v]
}

#[test]
fn rays_meet_the_first_cell() {
    let world = rough(64, 3);
    let eye = Vec3::new(32.3, 32.6, 31.7);
    let all = Detail { eye, reach: f32::INFINITY };
    let mut wrong = 0;
    for ray in rays(4000) {
        let hit = world.cast(eye, ray, &all);
        wrong += (hit.map(|h| h.cell) != walk(&world, eye, ray)) as u32;
        if let Some(hit) = hit {
            let out = IVec3::AXES[hit.side as usize / 2] * (2 * (hit.side as i32 & 1) - 1);
            assert_eq!(world.get(0, hit.cell + out), AIR);
        }
    }
    // Small steps can jump over a corner.
    assert!(wrong < 12, "{wrong} of 4000");
}

fn covers(q: Quad, place: Place, cell: IVec3, side: u8) -> bool {
    let (u, v) = ALONG[side as usize / 2];
    let (w, h) = mesh::extent(q);
    let p = IVec3::new(q[0].into(), q[1].into(), q[2].into());
    let d = cell - p;
    mesh::side(q) == side as usize && mesh::level(q) == place.level
        && d[side as usize / 2] == 0 && (0..w).contains(&d[u]) && (0..h).contains(&d[v])
}

/// Each rectangle lies on solid cells, or right behind some.
fn sound(view: &View) {
    for q in view.quad_list() {
        let axis = mesh::side(*q) / 2;
        let (u, v) = ALONG[axis];
        let (w, h) = mesh::extent(*q);
        let out = IVec3::AXES[axis] * (2 * (mesh::side(*q) as i32 & 1) - 1);
        for i in 0..w * h {
            let mut p = IVec3::new(q[0].into(), q[1].into(), q[2].into());
            p[u] += i % w;
            p[v] += i / w;
            let level = mesh::level(*q);
            assert!(view.world.get(level, p) != AIR || view.world.get(level, p + out) != AIR);
        }
    }
}

#[test]
fn what_rays_see_is_drawn_at_every_detail() {
    for pixels in [0.5, 12., 40.] {
        let mut view = View::new(rough(64, 2));
        view.configure(pixels, 0., 1000, 30000, 4, true, true);
        for turn in 0..4 {
            let camera = camera(Vec3::new(32.3, 32.6, 31.7), turn as f32 * 1.5708, 0.2);
            for _ in 0..40 {
                view.trace(&camera, 320, 180, 4000);
            }
            assert_eq!(view.missing_of(&camera, 320, 180, 1), 0.);
            let c = Camera::new(&camera);
            for i in 0..700 {
                let at = pixel(i * 37, 320, 180);
                if at.y > -1. && let Some(hit) = view.world.cast(c.eye, c.ray(at), &view.detail) {
                    assert!(view.quad_list().iter().any(|q| covers(*q, hit.place, hit.cell, hit.side)),
                        "{pixels} {hit:?}");
                }
            }
        }
        sound(&view);
    }
}

#[test]
fn moving_and_digging_leave_the_same_as_starting_there() {
    let mut view = View::new(rough(64, 2));
    view.configure(9., 0., 3, 30000, 4, true, true);
    for i in 0..60 {
        let eye = Vec3::new(30. + i as f32 * 0.07, 32.5, 32.5);
        view.trace(&camera(eye, i as f32 * 0.1, 0.), 320, 180, 3000);
        if i % 10 == 9 {
            assert!(view.edit(&camera(eye, i as f32 * 0.1, 0.), 2, (i % 20 > 10) as u8 * 3));
        }
    }
    sound(&view);
    let mut ids = 0;
    for id in 1..view.live.len() as u32 {
        if view.live[id as usize].used {
            view.remove(id);
            ids += 1;
        }
    }
    assert!(ids > 50);
    assert!(view.mesh.quads.is_empty());
    assert!(view.index.iter().all(|i| *i == 0));
}

#[test]
fn light_follows_changes() {
    let mut world = rough(64, 1);
    for i in 0..400 {
        world.set(IVec3::new(i * 7 % 64, i * 13 % 64, i * 29 % 64), (i % 3) as u8);
    }
    let (sky, sun) = (world.sky.clone(), world.sun.clone());
    world.sky.fill(0);
    world.sun.fill(0);
    world.finish();
    assert!(sky == world.sky && sun == world.sun);
}

#[test]
fn a_round_visits_each_pixel_once() {
    let mut seen = vec![0; 160 * 96];
    for i in 0..160 * 96 {
        let p = (pixel(i, 160, 96) * 0.5 + 0.5) * Vec2::new(160., 96.);
        seen[p.x as usize + 160 * p.y as usize] += 1;
    }
    assert!(seen.iter().all(|n| *n == 1));
}

#[test]
fn a_still_picture_never_loses_anything() {
    let mut view = View::new(rough(64, 2));
    view.configure(2., 0., 1, 30000, 4, true, true);
    let camera = camera(Vec3::new(32.3, 32.6, 31.7), 0.3, 0.1);
    for i in 0..400 {
        view.trace(&camera, 320, 180, 2000);
        if i > 120 {
            assert_eq!(view.missing_of(&camera, 320, 180, 1), 0., "{i}");
        }
    }
}
