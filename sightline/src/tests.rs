use super::*;
use source::Block;
use world::inside;

fn rough(size: i32, density: u32) -> Block {
    let mut block = Block::new(IVec3::splat(size));
    let mut n = 7u32;
    for i in 0..size.pow(3) {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        let p = IVec3::new(i % size, i / size % size, i / size / size);
        // Clumps, so there are empty and full parts of all sizes.
        let clump = (p >> 2i32).dot(IVec3::new(73, 179, 283)) as u32 % 7;
        if (n >> 16) % 100 < density * clump && p.distance_squared(IVec3::splat(size / 2)) > 30 {
            block.put(p, 1 + (n >> 24 & 3) as u8);
        }
    }
    block
}

fn view(source: Source, pixels: f32, life: u32, holes: f32) -> View {
    let mut view = View::new(source, 512);
    view.configure(pixels, 0., holes, life, 16000, true, true, 256);
    view
}

fn camera(eye: DVec3, turn: f64, tilt: f64) -> [f64; 12] {
    let ((s, c), (t, u)) = (turn.sin_cos(), tilt.sin_cos());
    let (v, h) = (0.535, 0.535 * 16. / 9.);
    [eye.x, eye.y, eye.z, s * u, t, -c * u, c * h, 0., s * h, -s * t * v, u * v, c * t * v]
}

const MIDDLE: DVec3 = DVec3::new(32.3, 32.6, 31.7);

fn look(view: &mut View, camera: &[f64], frames: u32, rays: u32) {
    for _ in 0..frames {
        view.trace(camera, 320, 180, rays);
        view.make_wanted(1000);
    }
}

fn hits(view: &View, c: &Camera, n: u32) -> Vec<Hit> {
    (0..n).map(|i| pixel(i * 37, 320, 180)).filter(|p| p.y > -1.)
        .filter_map(|p| view.world.cast(c.eye, c.ray(p), c.near(c.ray(p)), 512. / c.ray(p).length(), |_| ()))
        .collect()
}

/// Each face that a ray meets is there.
fn drawn(view: &View, camera: &[f64]) {
    let mut of: Vec<Vec<Quad>> = vec![vec![]; MOST + 1];
    for q in view.quad_list() {
        of[(q & 0x3fff) as usize].push(*q);
    }
    let mut grazed = 0;
    for hit in hits(view, &Camera::new(camera), 1500) {
        let out = IVec3::AXES[hit.side as usize / 2] * (2 * (hit.side as i32 & 1) - 1);
        let level = hit.place.level as i32;
        let front = ((hit.cell + out) << level) + ((1 << level) >> 1);
        let same = view.world.brick_at(front).is_some_and(|(_, p)| p.level == hit.place.level);
        if same && view.world.is_solid(front) {
            // Right along an edge, where rounding decides which side it is.
            grazed += 1;
            continue;
        }
        let c = hit.cell & 7;
        let axis = hit.side as usize / 2;
        let (u, v) = ALONG[axis];
        let found = of[view.number(hit.place) as usize].iter().any(|q| {
            let (p, w, h) = mesh::extent(*q);
            let d = c - p;
            mesh::side(*q) == hit.side as usize && d[axis] == 0 && (0..w).contains(&d[u]) && (0..h).contains(&d[v])
        });
        assert!(found, "{hit:?}");
        assert_ne!(view.cells[view.number(hit.place) as usize * 512 + inside(c)][0], AIR, "{hit:?}");
    }
    assert!(grazed < 4, "{grazed}");
}

#[test]
fn rays_meet_the_first_cell() {
    let block = rough(64, 3);
    let mut view = view(Source::Block(rough(64, 3)), 1., 100, 0.);
    look(&mut view, &camera(MIDDLE, 0., 0.), 3, 500);
    let mut wrong = 0;
    for i in 0..4000 {
        let y = 1. - 2. * (i as f32 + 0.5) / 4000.;
        let (s, c) = (i as f32 * 2.399963).sin_cos();
        let ray = Vec3::new(c * (1. - y * y).sqrt(), y, s * (1. - y * y).sqrt());
        // The plain way: small steps along the ray.
        let first = (0..40000).map(|i| (MIDDLE + ray.as_dvec3() * (i as f64 * 0.002)).floor().as_ivec3())
            .find(|p| block.get(*p) != AIR);
        let hit = view.world.cast(MIDDLE, ray, 0., 100., |_| ());
        wrong += (hit.map(|h| h.cell) != first) as u32;
    }
    // Small steps can jump over a corner.
    assert!(wrong < 12, "{wrong} of 4000");
}

#[test]
fn what_rays_see_is_drawn_at_every_detail() {
    for pixels in [0.5, 12., 40.] {
        let mut view = view(Source::Block(rough(64, 2)), pixels, 1000, 0.3);
        for turn in 0..4 {
            let camera = camera(MIDDLE, turn as f64 * std::f64::consts::FRAC_PI_2, 0.2);
            look(&mut view, &camera, 45, 4000);
            assert_eq!(view.check(&camera, 320, 180, 1), [0., 0.]);
            drawn(&view, &camera);
        }
    }
}

#[test]
fn endless_land_is_drawn_where_sizes_meet_and_far_from_the_middle() {
    for (x, z) in [(0., 0.), (-7_654_321., 1_234_567.)] {
        let mut view = view(Source::Land(land::Land { seed: 3 }), 6., 1000, 0.3);
        let high = view.high(x, z) as f64;
        let camera = camera(DVec3::new(x + 0.5, high + 30., z + 0.5), 0.7, -0.2);
        look(&mut view, &camera, 80, 4000);
        assert_eq!(view.check(&camera, 320, 180, 1), [0., 0.]);
        drawn(&view, &camera);
        let levels = view.live.iter().filter(|l| l.used).fold(0, |all, l| all | 1 << l.place.level);
        assert!(levels & (levels - 1) != 0, "only one size");
    }
}

#[test]
fn neighbouring_tiles_agree() {
    let land = land::Land { seed: 9 };
    for level in 0..=TOP {
        let (a, b) = (land.tile((level, -1, 4)), land.tile((level, 0, 4)));
        let again = Tile::from_bytes(&a.bytes()).unwrap();
        assert!(again.bytes() == a.bytes());
        // Together in one world, each face between them is open only where the other has air.
        let mut world = World::new(Source::Land(land::Land { seed: 9 }), 512);
        world.add(a);
        world.add(b);
        // What is at the edge has a material wherever it can be seen, which was decided in only one of them.
        for (tile, x, side) in [(-1, 7, 1u8), (0, 0, 0)] {
            let t = world.tile(world.number((level, tile, 4)).unwrap());
            let other = world.tile(world.number((level, -1 - tile, 4)).unwrap());
            for i in 0..8 * (HEIGHT >> level) / 8 {
                let at = IVec3::new(tile * 8 + x, i / 8, 32 + i % 8);
                let place = Place { level, at };
                let next = Place { level, at: at.with_x(at.x + side as i32 * 2 - 1) };
                if !t.brick(place.index()) {
                    continue;
                }
                let front = mesh::front(t.solid(place.index()), other.solid(next.index()), side);
                for (z, front) in front.iter().enumerate() {
                    let open = t.solid(place.index())[z] & !front;
                    for bit in (0..64).filter(|b| open >> b & 1 == 1) {
                        assert_ne!(t.cells(place.index())[bit + 64 * z], AIR);
                    }
                }
            }
        }
    }
}

#[test]
fn moving_and_digging_leave_nothing_behind() {
    let mut view = view(Source::Block(rough(64, 2)), 9., 3, 0.3);
    for i in 0..60 {
        let camera = camera(DVec3::new(30. + i as f64 * 0.07, 32.5, 32.5), i as f64 * 0.1, 0.);
        look(&mut view, &camera, 1, 3000);
        if i > 5 && i % 10 == 9 {
            assert!(view.edit(&camera, 2, (i % 20 > 10) as u8 * 3));
            drawn_near(&view, &camera);
        }
    }
    assert!(view.count > 50);
    view.clear();
    assert!(view.mesh.quads.is_empty() && view.count == 0);
    assert!((0..TOP + 1).flat_map(|l| [(l, 0, 0), (l, -1, 0)]).filter_map(|k| view.world.number(k))
        .all(|t| view.world.tile(t).live.iter().all(|l| *l == 0)));
}

/// What a hole shows is there at once.
fn drawn_near(view: &View, c: &[f64]) {
    let c = Camera::new(c);
    let hit = view.world.cast(c.eye, c.forward, 0., 1000., |_| ());
    assert!(hit.is_none_or(|hit| view.is_live(&hit)));
}

#[test]
fn changes_stay_when_tiles_come_again() {
    let mut view = view(Source::Land(land::Land { seed: 3 }), 2., 30, 0.3);
    let high = view.high(0., 0.);
    let cell = IVec3::new(4, high + 9, 4);
    look(&mut view, &camera(DVec3::new(0.5, high as f64 + 8., 30.5), 0., 0.), 20, 2000);
    view.change(cell, 2, 13);
    assert!(view.world.is_solid(cell));
    view.clear();
    view.frame += 100;
    assert!(view.world.shrink(0, view.frame));
    assert!(view.world.number((0, 0, 0)).is_none());
    let tile = view.world.source.tile((0, 0, 0));
    view.give(tile);
    view.world.arrange(view.from, view.reach);
    assert!(view.world.is_solid(cell));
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
    let mut view = view(Source::Block(rough(64, 2)), 2., 1, 0.3);
    let camera = camera(MIDDLE, 0.3, 0.1);
    for i in 0..300 {
        look(&mut view, &camera, 1, 2000);
        if i > 150 && i % 3 == 0 {
            assert_eq!(view.check(&camera, 320, 180, 1), [0., 0.], "{i}");
        }
    }
}

/// Tiles come some frames after they were wanted, and in another order, as from workers. Here
/// the eye is right on a tree, whose face is too near to be drawn. Rays must not end there.
#[test]
fn nothing_is_lost_as_tiles_come_late() {
    let mut view = View::endless(1, 2048);
    let high = view.high(0.5, 0.5) as f64;
    let camera = camera(DVec3::new(0.5, high + 16., 0.5), 0.008, -0.095);
    let mut away: Vec<(u32, Key)> = vec![];
    for i in 0..400 {
        view.trace(&camera, 1280, 720, 8192);
        for key in view.take_wanted(6) {
            if away.len() < 6 && !away.iter().any(|a| a.1 == key) {
                away.push((i + 1 + (view.chance() * 4.) as u32, key));
            }
        }
        let (come, rest) = away.into_iter().partition(|a| a.0 <= i);
        away = rest;
        for (_, key) in come {
            let tile = Tile::from_bytes(&make_tile(1, key.0, key.1, key.2)).unwrap();
            view.give(tile);
        }
    }
    assert!(!view.free_at(camera[0], camera[1] - 0.01, camera[2]), "not on a tree");
    assert!(view.check(&camera, 1280, 720, 8)[0] < 0.0005);
    drawn(&view, &camera);
    assert!(view.count > 1000, "{}", view.count);
}
