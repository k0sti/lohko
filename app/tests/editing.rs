//! What an editor does to an app, and takes back.

use lohko_app::{App, Brick, Layer, Value, open_folder};

use crate::helpers::{folder, root};

fn open(name: &str) -> (App, Layer) {
    let app = App::start(open_folder(&folder(name)).unwrap(), 1).unwrap();
    let layer = app.layers().remove(0);
    (app, layer)
}

/// Blocks of a swatch in a row along x, in the air.
fn row(app: &App, layer: &Layer, id: &str, count: i32) -> Vec<Brick> {
    let all = app.swatches(layer);
    let swatch = all.iter().find(|s| s.id == id).expect("it is there");
    let level = *swatch.levels.last().unwrap();
    let number = app.number(layer, id, level, &Default::default()).unwrap();
    let brick = |i| Brick {
        level,
        at: [i << level, 100 << level, 0],
        number,
    };
    (0..count).map(brick).collect()
}

fn first(app: &App, layer: &Layer) -> String {
    let all = app.swatches(layer);
    all.iter().find(|s| s.solid && !s.model).unwrap().id.clone()
}

#[test]
fn what_is_written_is_there_and_goes_back() {
    for name in ["garden", "masonry", "quarry"] {
        let (mut app, layer) = open(name);
        let before = app.blocks(layer.id);
        let id = first(&app, &layer);
        let all = row(&app, &layer, &id, 5);
        let past = app.write(layer.id, &all).unwrap();
        for brick in &all {
            assert_eq!(app.brick_at(layer.id, brick.at), Some(*brick), "{name}");
        }
        let end = 1 << all[0].level;
        let bounds = [all[0].at, all[4].at.map(|v| v + end)];
        assert_eq!(app.bricks(layer.id, bounds, 5), Some(all.clone()));
        assert_eq!(app.bricks(layer.id, bounds, 4), None);
        let after = app.blocks(layer.id);
        app.go(&past, true).unwrap();
        assert_eq!(app.blocks(layer.id), before);
        app.go(&past, false).unwrap();
        assert_eq!(app.blocks(layer.id), after);
    }
}

#[test]
fn taking_back_leaves_later_changes() {
    let (mut app, layer) = open("garden");
    let id = first(&app, &layer);
    let all = row(&app, &layer, &id, 2);
    let past = app.write(layer.id, &all[..1]).unwrap();
    app.write(layer.id, &all[1..]).unwrap();
    app.go(&past, true).unwrap();
    assert_eq!(app.brick_at(layer.id, all[0].at), None);
    assert_eq!(app.brick_at(layer.id, all[1].at), Some(all[1]));
}

#[test]
fn nothing_is_half_done() {
    let (mut app, layer) = open("garden");
    let id = first(&app, &layer);
    let before = app.blocks(layer.id);
    let mut all = row(&app, &layer, &id, 2);
    all[1].at[0] = 1 << 25;
    assert!(app.write(layer.id, &all).is_err());
    all[1].at[0] = 0;
    all[1].level += 1;
    assert!(app.write(layer.id, &all).is_err());
    assert!(app.write(root(&app), &all).is_err() || root(&app) == layer.id);
    assert_eq!(app.blocks(layer.id), before);
}

#[test]
fn a_ray_meets_what_was_built() {
    let (mut app, layer) = open("garden");
    let id = first(&app, &layer);
    let all = row(&app, &layer, &id, 1);
    app.write(layer.id, &all).unwrap();
    let side = f64::from(1 << all[0].level) / 32.0;
    let frame = app.place(layer.id);
    let at = |x: f64, y: f64, z: f64| frame.put([x, y, z].map(|v| v * side));
    let all_layers = app.layers();
    let from = at(0.5, 110.5, 0.5);
    let met = app
        .meet(&all_layers, from, [0.0, -1.0, 0.0], 1000.0)
        .unwrap();
    assert_eq!((met.brick, met.face), (Some(all[0]), [0, 1, 0]));
    assert!((met.far - 9.5 * side).abs() < 1e-6, "{}", met.far);
    // From the side, a little beside a corner of the cells of the octree.
    let met = app.meet(&all_layers, at(-7.3, 100.2, 0.7), [1.0, 0.0, 0.0], 1000.0);
    let met = met.unwrap();
    assert_eq!((met.brick, met.face), (Some(all[0]), [-1, 0, 0]));
    assert!(
        app.meet(&all_layers, from, [0.0, 1.0, 0.0], 1000.0)
            .is_none()
    );
    assert!(app.solid(&all_layers, at(0.5, 100.5, 0.5)));
    assert!(!app.solid(&all_layers, at(0.5, 101.5, 0.5)));
}

#[test]
fn ground_can_be_dug_and_comes_back() {
    let (mut app, layer) = open("quarry");
    assert!(layer.land);
    let met = app.meet(
        std::slice::from_ref(&layer),
        [0.5, 200.0, 0.5],
        [0.0, -1.0, 0.0],
        1000.0,
    );
    let met = met.expect("there is ground");
    assert_eq!(met.brick, None);
    assert!(app.filled(layer.id, met.voxel));
    let size = 1 << layer.level;
    let hole = Brick {
        level: layer.level,
        at: met.voxel.map(|v| v.div_euclid(size) * size),
        number: 0,
    };
    let past = app.write(layer.id, &[hole]).unwrap();
    assert!(!app.filled(layer.id, met.voxel));
    app.go(&past, true).unwrap();
    assert!(app.filled(layer.id, met.voxel));
}

#[test]
fn nodes_and_their_properties_come_back() {
    let (mut app, layer) = open("garden");
    let old = app.set(layer.id, "node.name", Some("Yard".into())).unwrap();
    assert_eq!(app.layers()[0].name, "Yard");
    app.set(layer.id, "node.name", old.clone()).unwrap();
    assert_eq!(app.tree().get(layer.id, "node.name").cloned(), old);
    let wrong = app.set(layer.id, "node.place", Some(Value::Flag(true)));
    assert!(wrong.is_err());

    let up = root(&app);
    let kind = app.kinds().into_iter().next();
    if let Some(kind) = kind {
        let count = app.tree().len();
        let id = app.plant(up, &kind, [1.0, 2.0, 3.0]).unwrap();
        let all = app.tree().len();
        let place = app.tree().get(id, "node.place").and_then(Value::three);
        assert_eq!(place, Some([1.0, 2.0, 3.0]));
        let kept = app.pull(id).unwrap();
        assert_eq!(app.tree().len(), count);
        app.plant_again(&kept).unwrap();
        assert_eq!(app.tree().len(), all);
        let place = app.tree().get(id, "node.place").and_then(Value::three);
        assert_eq!(place, Some([1.0, 2.0, 3.0]));
        app.step();
    }
    assert!(app.pull(up).is_err());
}
