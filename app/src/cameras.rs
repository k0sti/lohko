//! Who sees what. Each node with `camera` is a view of the world for its person, and those of one
//! machine share its screen.

use std::collections::BTreeMap;

use lohko_render::{
    draw::Cut,
    filter::{Filter, Style},
};

use crate::{
    App,
    acts::has,
    components::{self, four},
    host::World,
    lights::seen,
    place::Frame,
    tree::{Id, Tree},
    value::Value,
};

/// How high over the feet of a person one looks to see them, in metres.
const MIDDLE: f64 = 1.1;
/// Views on one screen: as many as an app can have people.
const MOST: usize = 64;

pub(crate) struct View {
    pub node: Id,
    pub frame: Frame,
    /// From top to bottom, in radians.
    pub fov: f64,
    /// Metres from the camera, from where to where it sees.
    pub near: f64,
    pub far: f64,
    /// Metres up to which blocks have all details, and up to which they have voxels.
    pub sharp: [f64; 2],
    pub filter: Filter,
    /// It doesn't show this node and what is below it. Their shadows stay.
    pub without: Option<Id>,
    /// What it leaves out to see its person.
    pub cut: Option<Cut>,
    /// Whose it is.
    pub person: Option<i64>,
    /// Left, top, width and height, as shares of the screen.
    pub part: [f64; 4],
}

/// Whose camera it is: the person it says, or that of the nearest node at or above it.
pub(crate) fn person(tree: &Tree, id: Id) -> Option<i64> {
    let whole = |id, name| match tree.get(id, name) {
        Some(Value::Int(person)) => Some(*person),
        _ => None,
    };
    let mut up = std::iter::successors(Some(id), |id| tree.up(*id));
    whole(id, "camera.of").or_else(|| up.find_map(|id| whole(id, "input.person")))
}

/// The nearest node with the name in `camera.without`, looked for from the camera up. Beyond its
/// person only children count, as other people have nodes of the same names.
fn without(tree: &Tree, id: Id) -> Option<Id> {
    let name = tree.get(id, "camera.without").and_then(Value::text)?;
    let is_person = |id| tree.get(id, "input.person").is_some();
    let mut own = !is_person(id);
    let mut up = std::iter::successors(tree.up(id), |id| tree.up(*id));
    up.find_map(|id| {
        let found = if own {
            tree.find(id, name)
        } else {
            let mut below = tree.down(id).iter().copied();
            below.find(|n| tree.get(*n, "node.name").and_then(Value::text) == Some(name))
        };
        own &= !is_person(id);
        found
    })
}

/// What `camera.clear` and `camera.roof` leave out around the person that the camera is below of.
fn cut(app: &App, world: &World, id: Id, between: f64) -> Option<Cut> {
    let tree = &world.tree;
    let number = |name| tree.get(id, name).and_then(Value::number);
    let (clear, roof) = (number("camera.clear"), number("camera.roof"));
    if clear.is_none_or(|c| c <= 0.0) && roof.is_none() {
        return None;
    }
    let mut up = std::iter::successors(Some(id), |id| tree.up(*id));
    let person = up.find(|id| tree.get(*id, "input.person").is_some())?;
    let frame = seen(app, world, person, between)?;
    let around = number("camera.around").or_else(|| components::first("camera.around")?.number());
    let metres = |v: f64| (v * frame.scale) as f32;
    Some(Cut {
        feet: frame.at.into(),
        middle: MIDDLE * frame.scale,
        clear: metres(clear.unwrap_or(0.0)),
        roof: roof.map(|high| (metres(high), metres(around.unwrap_or_default()))),
    })
}

/// Parts of a screen for so many views: rows of about as many as there are columns.
fn share(count: usize) -> Vec<[f64; 4]> {
    let columns = (1..).find(|c| c * c >= count).unwrap_or(1);
    let rows = count.div_ceil(columns.max(1));
    let high = 1.0 / rows.max(1) as f64;
    let part = |i: usize| {
        let row = i / columns;
        // The last ones share what is left of their row.
        let wide = 1.0 / columns.min(count - row * columns) as f64;
        [(i % columns) as f64 * wide, row as f64 * high, wide, high]
    };
    (0..count).map(part).collect()
}

impl App {
    /// The part of the screen that each person looks through.
    pub(crate) fn parts(&self) -> BTreeMap<i64, [f64; 4]> {
        let views = self.views(0.0);
        let world = self.world();
        let own = |v: View| Some((person(&world.tree, v.node)?, v.part));
        // Someone may have more, as a mirror, and the first is what they look through.
        views.into_iter().rev().filter_map(own).collect()
    }

    /// What is seen on this machine, `between` this step and the next. Nothing if no camera is for
    /// anyone here.
    pub(crate) fn views(&self, between: f64) -> Vec<View> {
        let world = self.world();
        let tree = &world.tree;
        let mut all: Vec<(Option<i64>, View, bool)> = Vec::new();
        for id in tree.ids().filter(|id| has(tree, *id, "camera")) {
            let person = person(tree, id);
            let here = |p: i64| self.here.as_ref().is_none_or(|h| h.contains(&p));
            let on = tree.get(id, "camera.on") != Some(&Value::Flag(false));
            if !on || !person.is_none_or(here) {
                continue;
            }
            let Some(frame) = seen(self, &world, id, between) else {
                continue;
            };
            let number = |name| {
                let own = tree.get(id, name).cloned();
                let value = own.or_else(|| components::first(name));
                value.and_then(|v| v.number()).unwrap_or(1.0)
            };
            let part = tree.get(id, "camera.part").and_then(four);
            let near = number("camera.near");
            let style = match tree.get(id, "camera.style").and_then(Value::text) {
                Some("cartoon") => Style::Cartoon,
                Some("woodcut") => Style::Woodcut,
                _ => Style::Plain,
            };
            let view = View {
                node: id,
                frame,
                fov: number("camera.fov").to_radians(),
                near,
                far: number("camera.far").max(near * 2.0),
                sharp: [number("camera.fine"), number("camera.voxels")],
                filter: Filter {
                    style,
                    corners: number("camera.corners") as f32,
                },
                without: without(tree, id),
                cut: cut(self, &world, id, between),
                person,
                part: part.unwrap_or_default(),
            };
            if part.is_none() {
                // The one made last is the one that a person looks through.
                all.retain(|(p, _, own)| *own || *p != person);
            }
            all.push((person, view, part.is_some()));
        }
        // Someone has a view of their own: what is for all is not needed.
        if all.iter().any(|(p, _, own)| p.is_some() && !own) {
            all.retain(|(p, _, own)| *own || p.is_some());
        }
        all.sort_by_key(|(person, view, own)| (*own, *person, view.node));
        all.truncate(MOST);
        let free = all.iter().filter(|(.., own)| !own).count();
        let parts = share(free);
        for ((_, view, _), part) in all.iter_mut().zip(parts) {
            view.part = part;
        }
        all.into_iter().map(|(_, view, _)| view).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody of whom this is asked has a window: the parts of the screen, and whose they are.
    fn seen_by(app: &mut App, here: &[i64]) -> Vec<(String, [f64; 4])> {
        app.here = Some(here.iter().copied().collect());
        let views = app.views(0.0);
        let world = app.world();
        let name = |v: &View| {
            let up = world.tree.up(v.node).map(|u| world.called(u));
            (up.unwrap_or_default(), v.part)
        };
        views.iter().map(name).collect()
    }

    #[test]
    fn each_person_sees_through_their_own_camera() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/range");
        let package = crate::open_folder(folder.as_ref()).unwrap();
        let mut app = App::start(package, 1).unwrap();
        app.step();
        let whole = [0.0, 0.0, 1.0, 1.0];
        // Before anyone has come, there is the one for all.
        let all = seen_by(&mut app, &[1]);
        assert_eq!(all.len(), 1);
        assert!(!all[0].0.contains("person"), "{all:?}");
        for person in 1..=3 {
            app.join(person);
        }
        app.step();
        let one = seen_by(&mut app, &[2]);
        assert_eq!(one.len(), 1);
        assert!(one[0].0.contains("person2") && one[0].1 == whole, "{one:?}");
        let two = seen_by(&mut app, &[1, 3]);
        assert_eq!(two.len(), 2);
        assert!(two[0].0.contains("person1") && two[1].0.contains("person3"));
        assert_eq!(two[1].1, [0.5, 0.0, 0.5, 1.0]);
    }

    #[test]
    fn an_app_says_how_its_picture_is_drawn() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/range");
        let mut app = App::start(crate::open_folder(folder.as_ref()).unwrap(), 1).unwrap();
        app.join(1);
        app.step();
        assert!(app.views(0.0)[0].filter.is_none());
        let eye = app.views(0.0)[0].node;
        let mut world = app.world_mut();
        let style = Value::Text("woodcut".into());
        world.tree.set(eye, "camera.style", Some(style));
        world
            .tree
            .set(eye, "camera.corners", Some(Value::Float(0.5)));
        drop(world);
        let wanted = Filter {
            style: Style::Woodcut,
            corners: 0.5,
        };
        assert_eq!(app.views(0.0)[0].filter, wanted);
    }

    #[test]
    fn a_view_can_be_anywhere() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/range");
        let mut app = App::start(crate::open_folder(folder.as_ref()).unwrap(), 1).unwrap();
        app.join(1);
        app.step();
        app.here = Some([1].into());
        assert_eq!(app.parts()[&1], [0.0, 0.0, 1.0, 1.0]);
        // What is on the glass for one person is in their view, also if there is no other.
        let part = [0.25, 0.1, 0.5, 0.3];
        let eye = app.views(0.0)[0].node;
        let all = part.map(Value::Float).to_vec();
        app.world_mut()
            .tree
            .set(eye, "camera.part", Some(Value::List(all)));
        // The camera for all is behind it then, on the whole screen.
        let views: Vec<_> = app.views(0.0).iter().map(|v| v.part).collect();
        assert_eq!(views, [[0.0, 0.0, 1.0, 1.0], part]);
        assert_eq!(app.parts()[&1], part);
    }

    #[test]
    fn views_fill_the_screen() {
        for count in 1..=MOST {
            let all = share(count);
            let sum: f64 = all.iter().map(|[_, _, w, h]| w * h).sum();
            assert_eq!(all.len(), count);
            assert!((sum - 1.0).abs() < 1e-9, "{count}: {all:?}");
        }
        assert_eq!(share(2), [[0.0, 0.0, 0.5, 1.0], [0.5, 0.0, 0.5, 1.0]]);
    }

    #[test]
    fn an_app_says_how_far_blocks_have_voxels() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/range");
        let mut app = App::start(crate::open_folder(folder.as_ref()).unwrap(), 1).unwrap();
        app.join(1);
        app.step();
        let sharp = |app: &App| app.views(0.0)[0].sharp;
        assert_eq!(sharp(&app), [6.0, 64.0]);
        let eye = app.views(0.0)[0].node;
        app.world_mut()
            .tree
            .set(eye, "camera.voxels", Some(Value::Int(20)));
        assert_eq!(sharp(&app), [6.0, 20.0]);

        // It may leave out what it looks out of, but nothing of others.
        let world = app.world();
        let up = world.tree.up(eye).unwrap();
        let name = world.tree.get(eye, "node.name").cloned();
        drop(world);
        for (name, without) in [(name, Some(eye)), (Some("nothing".into()), None)] {
            app.world_mut().tree.set(eye, "camera.without", name);
            assert_eq!(app.views(0.0)[0].without, without, "of {up:?}");
        }
    }
}
