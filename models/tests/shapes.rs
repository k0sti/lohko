//! Shapes have the size that geometry says, and stay within the limits.

use std::{collections::BTreeMap, f32::consts::PI, rc::Rc};

use glam::{DVec3, Vec3, vec3};
use lohko_models::{Axis, Hold, Maker, Mat, Material, Materials, Model, Motion};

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
