use std::sync::Arc;

use crate::Transform;

/// Simplified triangle soup, without material or orientation, so that one can
/// serve many cells.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PolygonModel {
    /// Counter-clockwise seen from outside. Each coordinate spans the cell from
    /// 0 to [`PolygonModel::SIZE`].
    pub triangles: Vec<[[u16; 3]; 3]>,
    /// Sides where solid neighbours meet the model without a gap, so that their
    /// faces there are hidden. Bits from low: -X, +X, -Y, +Y, -Z, +Z.
    pub filled_sides: u8,
    /// Opaque identifier resolved by the caller.
    pub generator: Option<String>,
}

impl PolygonModel {
    /// A power of two: halves are exact, and flips keep them so.
    pub const SIZE: u16 = 1 << 15;

    pub fn turned(&self, by: Transform) -> Self {
        Self {
            triangles: self.triangles.iter().map(turn(by)).collect(),
            filled_sides: (0..6)
                .map(|side| (self.filled_sides >> side & 1) << by.side(side))
                .sum(),
            generator: self.generator.clone(),
        }
    }

    /// Put triangles in a fixed order, each starting from its lowest corner.
    pub(crate) fn sort(&mut self) {
        for t in &mut self.triangles {
            let lowest = (0..3).min_by_key(|&i| t[i]).unwrap();
            t.rotate_left(lowest);
        }
        self.triangles.sort_unstable();
    }
}

fn turn(by: Transform) -> impl Fn(&[[u16; 3]; 3]) -> [[u16; 3]; 3] {
    let (point, mirrors) = (by.points(PolygonModel::SIZE), by.mirrors());
    move |triangle| {
        let [a, b, c] = triangle.map(&point);
        if mirrors { [a, c, b] } else { [a, b, c] }
    }
}

/// A shared shape as one cell shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub shape: Arc<PolygonModel>,
    /// Index in the caller's material table.
    pub material: u16,
    pub transform: Transform,
}

impl Model {
    pub fn new(shape: Arc<PolygonModel>, material: u16) -> Self {
        Self {
            shape,
            material,
            transform: Transform::IDENTITY,
        }
    }

    pub fn turned(&self, by: Transform) -> Self {
        Self {
            transform: by.after(self.transform),
            ..self.clone()
        }
    }

    /// The triangles as seen after a further turn.
    pub fn triangles(&self, by: Transform) -> impl Iterator<Item = [[u16; 3]; 3]> {
        self.shape
            .triangles
            .iter()
            .map(turn(by.after(self.transform)))
    }

    /// Is a side filled, as seen after a further turn?
    pub fn fills(&self, side: u8, by: Transform) -> bool {
        let side = by.after(self.transform).inverse().side(side);
        self.shape.filled_sides >> side & 1 == 1
    }
}
