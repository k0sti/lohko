//! Shapes have the size that geometry says, and stay within the limits.

use std::{collections::BTreeMap, f32::consts::PI, rc::Rc};

use glam::{DVec3, Vec3, vec3};
use lohko_models::{Axis, Hold, Maker, Mat, Material, Materials, Model, Motion, Work};

fn maker() -> (Maker, Mat) {
    let steel = BTreeMap::from([("steel".to_owned(), Material::default())]);
    let materials = Rc::new(Materials::new(steel));
    let steel = materials.find("steel").unwrap();
    (Maker::new(materials), steel)
}

fn made(draw: impl FnOnce(&mut Maker, Mat) -> Result<(), String>) -> Model {
    let (mut maker, steel) = maker();
    draw(&mut maker, steel).unwrap();
    maker.build().unwrap()
}

#[test]
fn a_model_made_in_parts_is_the_same() {
    let drawn = || {
        let (mut maker, steel) = maker();
        maker.ball(vec3(0.0, 40.0, 0.0), 30.0, steel).unwrap();
        maker
            .cuboid(vec3(50.0, 20.0, 0.0), vec3(40.0, 40.0, 60.0), steel)
            .unwrap();
        maker
    };
    let whole = drawn().build().unwrap();
    let mut work = Work::new(drawn().build_in_parts());
    let mut parts = 1;
    let model = loop {
        match work.go_on(|| false) {
            Some(model) => break model.unwrap(),
            None => parts += 1,
        }
    };
    assert!(parts > 100, "{parts}");
    assert_eq!(whole.voxels, model.voxels);
    assert_eq!(format!("{:?}", whole.pieces), format!("{:?}", model.pieces));
}

#[test]
fn shapes_have_their_volumes() {
    let at = vec3(0.0, 20.0, 0.0);
    type Draw = fn(&mut Maker, Mat, Vec3) -> Result<(), String>;
    let shapes: [(&str, f32, Draw); 9] = [
        ("box", 8.0 * 6.0 * 4.0, |m, s, at| {
            m.cuboid(at, vec3(8.0, 6.0, 4.0), s)
        }),
        ("taper", 20.0 / 3.0 * (576.0 + 384.0 + 256.0), |m, s, at| {
            m.taper(at, vec3(24.0, 20.0, 24.0), 16.0, s)
        }),
        ("rod", PI * 100.0 * 20.0, |m, s, at| {
            m.cone(Axis::Y, at, [10.0, 10.0, 20.0], s)
        }),
        ("cone", PI * 20.0 / 3.0 * 144.0, |m, s, at| {
            m.cone(Axis::Z, at, [12.0, 0.0, 20.0], s)
        }),
        ("ring", PI * (144.0 - 64.0) * 6.0, |m, s, at| {
            m.ring(Axis::X, at, [10.0, 4.0, 6.0], s)
        }),
        ("tube", 2.0 * PI * PI * 12.0 * 16.0, |m, s, at| {
            m.tube(Axis::Y, at, [12.0, 4.0], s)
        }),
        ("ball", 4.0 / 3.0 * PI * 1728.0, |m, s, at| {
            m.ball(at, 12.0, s)
        }),
        ("egg", 4.0 / 3.0 * PI * 12.0 * 8.0 * 6.0, |m, s, at| {
            m.egg(at, vec3(12.0, 8.0, 6.0), s)
        }),
        (
            "bar",
            PI * 16.0 * 20.0 + 4.0 / 3.0 * PI * 64.0,
            |m, s, at| m.bar(at, at + Vec3::Z * 20.0, 4.0, s),
        ),
    ];
    for (name, volume, draw) in shapes {
        let model = made(|m, s| draw(m, s, at));
        // Voxels that are cut by the surface count as whole, which is much for something thin.
        let off = model.voxels as f32 / volume;
        assert!(
            (0.97..1.35).contains(&off),
            "{name}: {} is not {volume}",
            model.voxels
        );
    }
}

#[test]
fn a_cut_takes_away_and_paint_adds_nothing() {
    let whole = |m: &mut Maker, s| m.cuboid(Vec3::ZERO, Vec3::splat(8.0), s);
    let within = |hold: Hold| {
        made(|m, s| {
            whole(m, s)?;
            let kept = m.open(hold)?;
            m.cuboid(Vec3::ZERO, vec3(4.0, 20.0, 4.0), s)?;
            m.close(kept);
            Ok(())
        })
    };
    assert_eq!(made(whole).voxels, 512);
    // Those in the corners of a cut stay, cut by a plane.
    let cut = within(Hold::Cut).voxels;
    assert!((512 - 4 * 4 * 8..450).contains(&cut), "{cut}");
    assert_eq!(within(Hold::Paint).voxels, 512);
}

#[test]
fn parts_and_movements_are_pieces() {
    let model = made(|m, s| {
        m.cuboid(Vec3::ZERO, Vec3::splat(4.0), s)?;
        let part = m.part("arm", DVec3::new(0.0, 4.0, 0.0))?;
        m.cuboid(vec3(0.0, 4.0, 0.0), Vec3::splat(2.0), s)?;
        let spin = m.open(Hold::Motion(Motion::Spin(Axis::Y, Vec3::ZERO, 1.0)))?;
        m.cuboid(vec3(8.0, 4.0, 0.0), Vec3::splat(2.0), s)?;
        m.close(spin);
        m.close(part);
        Ok(())
    });
    let names: Vec<&str> = model.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["", "arm"]);
    let pieces: Vec<_> = model.pieces.iter().map(|p| (p.part, p.moves())).collect();
    assert_eq!(pieces, [(0, false), (1, false), (1, true)]);
}

#[test]
fn what_is_too_large_is_refused() {
    let (mut maker, steel) = maker();
    let huge = maker.ball(Vec3::ZERO, 1e9, steel);
    assert!(huge.is_err());
    let bad = maker.ball(Vec3::splat(f32::NAN), 1.0, steel);
    assert!(bad.is_err());
    let mut result = Ok(());
    for _ in 0..100_000 {
        result = maker.ball(Vec3::ZERO, 1.0, steel);
        if result.is_err() {
            break;
        }
    }
    assert!(result.is_err(), "there is a most number of shapes");
}

#[test]
fn a_limb_is_round_and_as_thick_as_it_says() {
    let model = made(|m, s| m.limb(Vec3::ZERO, vec3(0.0, 24.0, 0.0), [8.0, 4.0], s));
    // Both ends are parts of balls, and between them is a cone.
    let volume = PI * 24.0 / 3.0 * (64.0 + 32.0 + 16.0) + 2.0 / 3.0 * PI * (512.0 + 64.0);
    let off = model.pieces[0].bulk.volume as f32 / volume;
    assert!((0.9..1.1).contains(&off), "{off}");
    let (lo, hi) = tall(&model);
    assert!(
        (lo + 8.0).abs() < 0.3 && (hi - 28.0).abs() < 0.3,
        "{lo} to {hi}"
    );

    let (mut maker, steel) = maker();
    let within = maker.limb(Vec3::ZERO, vec3(0.0, 2.0, 0.0), [8.0, 4.0], steel);
    assert!(within.is_err(), "one end is all in the other");
}

/// Between which heights it is.
fn tall(model: &Model) -> (f32, f32) {
    let all = model.pieces.iter().flat_map(|p| &p.vertices);
    all.fold((f32::MAX, f32::MIN), |(lo, hi), v| {
        (lo.min(v.position[1]), hi.max(v.position[1]))
    })
}

#[test]
fn blended_shapes_flow_together() {
    let two = |soft: Option<f32>| {
        made(|m, s| {
            let kept = soft.map(|soft| m.open(Hold::Blend(soft))).transpose()?;
            m.ball(vec3(-9.0, 0.0, 0.0), 8.0, s)?;
            m.ball(vec3(9.0, 0.0, 0.0), 8.0, s)?;
            if let Some(kept) = kept {
                m.close(kept);
            }
            Ok(())
        })
    };
    let volume = |model: Model| model.pieces[0].bulk.volume;
    let (apart, hard, soft) = (
        volume(two(None)),
        volume(two(Some(0.0))),
        volume(two(Some(12.0))),
    );
    assert!((hard / apart - 1.0).abs() < 0.03, "{hard} is not {apart}");
    assert!(
        soft > apart * 1.03,
        "nothing fills the gap: {soft} of {apart}"
    );
}

#[test]
fn fine_shapes_have_more_triangles_in_the_same_place() {
    let ball = |times: usize| {
        made(|m, s| {
            let kept = m.open(Hold::Fine(times))?;
            m.ball(vec3(3.0, 5.0, 0.0), 6.0, s)?;
            m.close(kept);
            Ok(())
        })
    };
    let (one, three) = (ball(1), ball(3));
    assert!(three.pieces[0].vertices.len() > one.pieces[0].vertices.len() * 5);
    let volume = 4.0 / 3.0 * std::f64::consts::PI * 216.0;
    let bulk = three.pieces[0].bulk;
    assert!((bulk.volume / volume - 1.0).abs() < 0.05, "{}", bulk.volume);
    assert!((bulk.centre - DVec3::new(3.0, 5.0, 0.0)).length() < 0.1);
    let (lo, hi) = tall(&three);
    assert!(
        (lo + 1.0).abs() < 0.2 && (hi - 11.0).abs() < 0.2,
        "{lo} to {hi}"
    );
}

#[test]
fn what_is_fine_moves_with_what_it_is_in() {
    let model = made(|m, s| {
        let part = m.part("head", DVec3::new(0.0, 4.0, 0.0))?;
        let spin = m.open(Hold::Motion(Motion::Spin(Axis::Y, Vec3::ZERO, 1.0)))?;
        let fine = m.open(Hold::Fine(2))?;
        m.ball(vec3(8.0, 4.0, 0.0), 2.0, s)?;
        m.close(fine);
        m.close(spin);
        m.close(part);
        Ok(())
    });
    let pieces: Vec<_> = model.pieces.iter().map(|p| (p.part, p.moves())).collect();
    assert_eq!(pieces, [(1, true)]);
}

#[test]
fn what_is_buried_in_another_is_left_out() {
    let eye = |deep: f32| {
        let model = made(|m, s| {
            m.ball(Vec3::ZERO, 16.0, s)?;
            let fine = m.open(Hold::Fine(2))?;
            m.ball(vec3(0.0, 0.0, deep), 4.0, s)?;
            m.close(fine);
            Ok(())
        });
        // One that nothing is left of may be no piece at all.
        model.pieces.get(1).map_or(0, |p| p.vertices.len())
    };
    let (out, half, inside) = (eye(30.0), eye(16.0), eye(0.0));
    assert_eq!(inside, 0);
    assert!(half > out / 4 && half < out * 3 / 4, "{half} of {out}");
}

#[test]
fn blend_and_fine_are_not_within_themselves() {
    let refused = |outer: Hold, inner: Hold| {
        let (mut maker, _) = maker();
        maker.open(outer).unwrap();
        maker.open(inner).is_err()
    };
    assert!(refused(Hold::Blend(2.0), Hold::Blend(2.0)));
    assert!(refused(Hold::Fine(2), Hold::Fine(2)));
    assert!(refused(Hold::Cut, Hold::Blend(2.0)));
    let spin = Hold::Motion(Motion::Spin(Axis::Y, Vec3::ZERO, 1.0));
    assert!(refused(Hold::Blend(2.0), spin));
    let (mut maker, _) = maker();
    assert!(maker.open(Hold::Fine(5)).is_err() && maker.open(Hold::Blend(-1.0)).is_err());
}

/// Cubes in steps, as a model that was made of cells.
fn steps(round: f32) -> Model {
    let clay = Material {
        round,
        bounce: 0.5,
        ..Material::default()
    };
    let materials = Rc::new(Materials::new(BTreeMap::from([("clay".to_owned(), clay)])));
    let clay = materials.find("clay").unwrap();
    let mut maker = Maker::new(materials);
    for i in 0..8 {
        let high = 16.0 - 2.0 * i as f32;
        let at = vec3(i as f32 * 2.0 + 1.0, 0.0, 0.0);
        maker.cuboid(at, vec3(2.0, high, 16.0), clay).unwrap();
    }
    maker.build().unwrap()
}

#[test]
fn round_materials_have_no_steps() {
    let (sharp, half, round) = (steps(0.0), steps(0.5), steps(1.0));
    let volume = |m: &Model| m.pieces[0].bulk.volume;
    assert_eq!(
        volume(&sharp),
        16.0 * (2.0 * (16 + 14 + 12 + 10 + 8 + 6 + 4 + 2) as f64)
    );
    // What the corners lose, the steps get back, nearly.
    assert!((volume(&round) / volume(&sharp) - 1.0).abs() < 0.08);
    // How much of its surface looks along an axis: less without steps.
    let straight = |m: &Model| {
        let (mut along, mut all) = (0.0, 0.0);
        for side in m.pieces[0].vertices.as_chunks::<3>().0 {
            let [a, b, c] = side.each_ref().map(|v| Vec3::from(v.position));
            let out = (b - a).cross(c - a);
            all += out.length();
            if out.abs().max_element() > out.length() * 0.999 {
                along += out.length();
            }
        }
        along / all
    };
    let [a, b, c] = [&sharp, &half, &round].map(straight);
    assert!(a > 0.999 && b < a && c < 0.85, "{a} {b} {c}");
    // Its flat sides are where they were.
    let low = |m: &Model| {
        m.pieces[0]
            .vertices
            .iter()
            .map(|v| v.position[1])
            .fold(9.0, f32::min)
    };
    for m in [&sharp, &half, &round] {
        assert!(low(m).abs() < 0.02, "{}", low(m));
    }
    assert!((sharp.pieces[0].bulk.touch[1] - 0.5).abs() < 1e-6);
}

#[test]
fn a_thin_thing_stays_though_it_is_round() {
    let thin = |round: f32| {
        let cloth = Material {
            round,
            ..Material::default()
        };
        let materials = Rc::new(Materials::new(BTreeMap::from([(
            "cloth".to_owned(),
            cloth,
        )])));
        let cloth = materials.find("cloth").unwrap();
        let mut maker = Maker::new(materials);
        maker
            .cuboid(vec3(0.0, 0.5, 0.0), vec3(20.0, 1.0, 20.0), cloth)
            .unwrap();
        maker.build().unwrap().pieces[0].bulk.volume
    };
    assert!(thin(1.0) > thin(0.0) * 0.9);
}

/// How much one sees of some triangles from the front, in squares of voxels.
fn front(vertices: &[lohko_render::mesh::Vertex]) -> f32 {
    let sides = vertices.as_chunks::<3>().0.iter();
    let area = |s: &[lohko_render::mesh::Vertex; 3]| {
        let [a, b, c] = s.map(|v| Vec3::from(v.position));
        ((b - a).cross(c - a).z / 2.0).max(0.0)
    };
    sides.map(area).sum()
}

#[test]
fn what_is_far_away_has_wider_cells_and_fewer_triangles() {
    let model = made(|m, s| m.ball(vec3(3.0, 40.0, -5.0), 36.0, s));
    let piece = &model.pieces[0];
    assert_eq!(piece.far.len(), 3);
    assert!((piece.reach - 76.0).abs() < 1.5, "{}", piece.reach);
    let mut before = piece.vertices.len();
    for (i, far) in piece.far.iter().enumerate() {
        assert_eq!(far.wide, (2 << i) as f32);
        assert!(far.vertices.len() * 3 <= before * 2);
        before = far.vertices.len();
        // It is in the same place, and as large.
        let (off, all) = (front(&far.vertices), PI * 36.0 * 36.0);
        assert!((off / all - 1.0).abs() < 0.15, "{off} of {all}");
        let inside = |v: &lohko_render::mesh::Vertex| {
            (Vec3::from(v.position) - vec3(3.0, 40.0, -5.0)).length() < 36.0 + far.wide * 1.5
        };
        assert!(far.vertices.iter().all(inside));
    }
}

#[test]
fn what_is_simple_is_the_same_far_away() {
    let model = made(|m, s| m.cuboid(Vec3::ZERO, vec3(4.0, 4.0, 4.0), s));
    assert!(model.pieces[0].far.is_empty());
}

#[test]
fn thin_things_are_not_gone_far_away() {
    // Many posts, each of which fills a quarter of the wider cells that it is in.
    let model = made(|m, s| {
        (0..400).try_for_each(|i| {
            let at = vec3((i % 20 * 6) as f32, 0.0, (i / 20 * 6) as f32);
            m.cuboid(at, vec3(2.0, 9.0 + (i % 3) as f32, 2.0), s)
        })
    });
    let piece = &model.pieces[0];
    assert!(piece.vertices.len() > 1200);
    for far in &piece.far {
        let off = front(&far.vertices) / front(&piece.vertices);
        assert!((off - 1.0).abs() < 0.3, "{off} in cells of {}", far.wide);
    }
}

#[test]
fn wider_cells_are_of_what_one_sees() {
    let named = ["core", "skin"].map(|n| (n.to_owned(), Material::default()));
    let [core, mut skin] = named;
    skin.1.colour = [200, 20, 20];
    let materials = Rc::new(Materials::new(BTreeMap::from([core, skin])));
    let [core, skin] = ["core", "skin"].map(|n| materials.find(n).unwrap());
    let mut maker = Maker::new(materials);
    maker.ball(vec3(0.0, 40.0, 0.0), 30.0, skin).unwrap();
    maker.ball(vec3(0.0, 40.0, 0.0), 28.0, core).unwrap();
    let model = maker.build().unwrap();
    let far = &model.pieces[0].far;
    assert!(!far.is_empty());
    for v in far[0].vertices.iter() {
        assert!(v.color[0] > 2 * v.color[1], "{:?}", v.color);
    }
}

#[test]
fn the_sides_of_a_cell_model_meet_across_paint_and_thin_parts() {
    let make = |cells| {
        let paint = |colour, round| Material {
            colour,
            round: 0.4,
            model_round: Some(round),
            cells,
            ..Material::default()
        };
        let materials = Rc::new(Materials::new(BTreeMap::from([
            ("red".to_owned(), paint([200, 0, 0], 1.0)),
            ("blue".to_owned(), paint([0, 0, 200], 0.7)),
        ])));
        let [red, blue] = ["red", "blue"].map(|name| materials.find(name).unwrap());
        let mut m = Maker::new(materials);
        m.cuboid(vec3(-5., 0., 0.), vec3(10., 8., 12.), red)
            .unwrap();
        m.cuboid(vec3(5., 0., 0.), vec3(10., 8., 12.), blue)
            .unwrap();
        for (x, w) in [(-5.5, 1.), (5., 2.)] {
            m.cuboid(vec3(x, 8., w / 2.), vec3(w, 14., w), red).unwrap();
        }
        m.cuboid(vec3(0., 22., 0.5), vec3(12., 1., 1.), blue)
            .unwrap();
        m.build().unwrap()
    };
    let (old, new) = (make(false), make(true));
    assert_eq!(old.voxels, new.voxels);
    let (a, b) = (&old.pieces[0], &new.pieces[0]);
    assert_eq!(a.bulk, b.bulk);
    assert_eq!(a.solid, b.solid);
    assert_ne!(a.vertices.len(), b.vertices.len());
    let mut edges = BTreeMap::new();
    for t in b.vertices.as_chunks::<3>().0 {
        for i in 0..3 {
            let [from, to] = [i, (i + 1) % 3].map(|j| t[j].position.map(f32::to_bits));
            assert_ne!(from, to);
            *edges.entry((from, to)).or_insert(0) += 1;
            *edges.entry((to, from)).or_insert(0) -= 1;
        }
    }
    assert!(edges.values().all(|n| *n == 0));
    // The handle crosses the top and the gap under it stays open.
    let mut across = b.vertices.iter().filter(|v| v.position[0].abs() < 2.);
    assert!(across.clone().any(|v| v.position[1] > 21.));
    assert!(across.all(|v| !(11.0..19.0).contains(&v.position[1])));
    // Both posts still have width halfway up.
    for (x, w) in [(-5.5, 1.), (5., 2.)] {
        let middle = b
            .vertices
            .iter()
            .map(|v| v.position)
            .filter(|p| (p[0] - x).abs() < 2. && (p[1] - 15.).abs() < 3.);
        let (lo, hi) = middle.fold((f32::MAX, f32::MIN), |(lo, hi), p| {
            (lo.min(p[0]), hi.max(p[0]))
        });
        assert!(hi - lo > w * 0.4, "{x} from {lo} to {hi}");
    }
}
