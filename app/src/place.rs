//! Where nodes are. Up is +Y, ahead is -Z and right is +X. A turn is in degrees: first around z,
//! then x, then y. So y is the heading, x looks up or down, and z leans.

use crate::{
    tree::{Id, Tree},
    value::Value,
};

type Three = [f64; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub at: Three,
    /// Rows of a turn without a scale.
    pub turn: [Three; 3],
    pub scale: f64,
}

/// `libm` gives the same on every machine.
pub(crate) fn turn([x, y, z]: Three) -> [Three; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = [x, y, z].map(|a| libm::sincos(a.to_radians()));
    [
        [cy * cz + sy * sx * sz, sy * sx * cz - cy * sz, sy * cx],
        [cx * sz, cx * cz, -sx],
        [cy * sx * sz - sy * cz, sy * sz + cy * sx * cz, cy * cx],
    ]
}

impl Frame {
    /// The node in the frame of its parent.
    pub(crate) fn own(tree: &Tree, id: Id) -> Self {
        tree.local_frame(id)
    }

    /// The same from properties that come from anywhere.
    pub(crate) fn with<'a>(get: impl Fn(&str) -> Option<&'a Value>) -> Self {
        let three = |name| get(name).and_then(Value::three);
        let scale = get("node.scale").and_then(Value::number);
        Self {
            at: three("node.place").unwrap_or_default(),
            turn: turn(three("node.turn").unwrap_or_default()),
            scale: scale.unwrap_or(1.0),
        }
    }

    /// The node in the world.
    pub fn of(tree: &Tree, id: Id) -> Self {
        let mut frame = Self::own(tree, id);
        let mut up = tree.up(id);
        while let Some(id) = up {
            frame = Self::own(tree, id).of_inner(&frame);
            up = tree.up(id);
        }
        frame
    }

    /// One that is in this, as seen from where this is.
    pub fn of_inner(&self, inner: &Self) -> Self {
        Self {
            at: self.put(inner.at),
            turn: times(&self.turn, &inner.turn),
            scale: self.scale * inner.scale,
        }
    }

    /// From places and turns of a model file, whose front is +Z.
    pub(crate) fn of_model(at: Three, turn: [Three; 3], scale: f64) -> Self {
        let sign = [-1.0, 1.0, -1.0];
        Self {
            at: std::array::from_fn(|i| at[i] * sign[i]),
            turn: std::array::from_fn(|i| std::array::from_fn(|k| turn[i][k] * sign[i] * sign[k])),
            scale,
        }
    }

    /// A place of the one that this is in, as seen from here.
    pub fn seen(&self, at: Three) -> Three {
        let from: Three = std::array::from_fn(|i| at[i] - self.at[i]);
        transposed(&self.turn).map(|row| dot(row, from) / self.scale)
    }

    /// A place of this frame, in the one that this is in.
    pub fn put(&self, at: Three) -> Three {
        std::array::from_fn(|i| dot(self.turn[i], at) * self.scale + self.at[i])
    }

    /// A direction of this frame, in the one that this is in.
    pub fn way(&self, way: Three) -> Three {
        self.turn.map(|row| dot(row, way))
    }

    /// A direction of the one that this is in, as seen from here.
    pub fn way_seen(&self, way: Three) -> Three {
        transposed(&self.turn).map(|row| dot(row, way))
    }

    /// The same, as seen from another frame. Both are in the world.
    pub fn within(&self, parent: &Self) -> Self {
        let back = transposed(&parent.turn);
        let from: Three = std::array::from_fn(|i| self.at[i] - parent.at[i]);
        Self {
            at: back.map(|row| dot(row, from) / parent.scale),
            turn: times(&back, &self.turn),
            scale: self.scale / parent.scale,
        }
    }

    pub fn ahead(&self) -> Three {
        self.turn.map(|row| -row[2])
    }

    /// In degrees, as `node.turn` has them.
    pub fn angles(&self) -> Three {
        let m = &self.turn;
        let x = libm::asin((-m[1][2]).clamp(-1.0, 1.0));
        // Straight up or down, heading and lean are the same turn.
        let (y, z) = if m[1][2].abs() > 1.0 - 1e-12 {
            (libm::atan2(-m[2][0], m[0][0]), 0.0)
        } else {
            (libm::atan2(m[0][2], m[2][2]), libm::atan2(m[1][0], m[1][1]))
        };
        [x, y, z].map(f64::to_degrees)
    }
}

fn dot(a: Three, b: Three) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn transposed(m: &[Three; 3]) -> [Three; 3] {
    std::array::from_fn(|i| m.map(|row| row[i]))
}

fn times(a: &[Three; 3], b: &[Three; 3]) -> [Three; 3] {
    let b = transposed(b);
    a.map(|row| b.map(|column| dot(row, column)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Three, b: Three) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    #[test]
    fn a_frame_follows_edits_and_undo() {
        let mut tree = Tree::default();
        let id = tree.make(None, "room");
        let before = Frame::own(&tree, id);
        let mark = tree.mark();
        tree.set(id, "node.place", Some([1.0, 0.0, 2.0].into()));
        assert_eq!(Frame::own(&tree, id).at, [1.0, 0.0, 2.0]);
        tree.set(id, "node.turn", Some([0.0, 45.0, 0.0].into()));
        assert_ne!(Frame::own(&tree, id).turn, before.turn);
        tree.set(id, "node.scale", Some(Value::Float(3.0)));
        assert_eq!(Frame::own(&tree, id).scale, 3.0);
        tree.undo(mark);
        assert_eq!(Frame::own(&tree, id), before);
    }

    #[test]
    fn a_heading_turns_ahead_to_the_left() {
        let mut tree = Tree::default();
        let id = tree.make(None, "app");
        assert!(near(Frame::of(&tree, id).ahead(), [0.0, 0.0, -1.0]));
        tree.set(id, "node.turn", Some([0.0, 90.0, 0.0].into()));
        assert!(near(Frame::of(&tree, id).ahead(), [-1.0, 0.0, 0.0]));
        tree.set(id, "node.turn", Some([90.0, 0.0, 0.0].into()));
        assert!(near(Frame::of(&tree, id).ahead(), [0.0, 1.0, 0.0]));
    }

    #[test]
    fn seen_from_elsewhere_it_is_at_the_same_place() {
        let mut tree = Tree::default();
        let root = tree.make(None, "app");
        let put = |tree: &mut Tree, place: Three, turn: Three, scale: f64| {
            let id = tree.make(Some(root), "thing");
            tree.set(id, "node.place", Some(place.into()));
            tree.set(id, "node.turn", Some(turn.into()));
            tree.set(id, "node.scale", Some(Value::Float(scale)));
            id
        };
        let parent = put(&mut tree, [3.0, -1.0, 7.0], [20.0, 130.0, -40.0], 2.5);
        for turned in [[10.0, 20.0, 30.0], [90.0, 50.0, 0.0], [-90.0, 0.0, 15.0]] {
            let id = put(&mut tree, [1.0, 2.0, 3.0], turned, 0.5);
            let world = Frame::of(&tree, id);
            let own = world.within(&Frame::of(&tree, parent));
            tree.set(id, "node.place", Some(own.at.into()));
            tree.set(id, "node.turn", Some(own.angles().into()));
            tree.set(id, "node.scale", Some(Value::Float(own.scale)));
            assert!(tree.move_to(id, parent));
            let moved = Frame::of(&tree, id);
            assert!(near(moved.at, world.at) && (moved.scale - world.scale).abs() < 1e-9);
            for i in 0..3 {
                assert!(near(moved.turn[i], world.turn[i]), "{turned:?}");
            }
        }
    }
}
