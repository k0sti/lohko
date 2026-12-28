//! Simpler forms of models, for shadows that are too coarse to show the difference.

use std::collections::HashMap;

use glam::Vec3;

use crate::{light::Ball, mesh::Vertex};

/// Cells across a model, for its simpler forms from the finest on.
pub(crate) const CELLS: [f32; 3] = [40.0, 16.0, 6.0];
/// Models of fewer triangles stay as they are.
const FEW: usize = 200;

/// How wide the cells of a form are, by how far the model reaches from its middle.
pub(crate) fn wide(form: usize) -> f32 {
    2.0 / CELLS[form]
}

/// The triangles of a model with all corners in a cell moved to one of them: a form for each of
/// [`CELLS`], none for a model that is simple already. A form that would not have much fewer
/// triangles than the one before is empty.
pub(crate) fn forms(vertices: &[Vertex], indices: &[u32], (middle, reach): Ball) -> [Vec<u32>; 3] {
    let mut before = indices.len();
    CELLS.map(|cells| {
        if before < FEW * 3 || reach <= 0.0 {
            return Vec::new();
        }
        let form = gathered(vertices, indices, (middle - reach, cells / (2.0 * reach)));
        if form.len() * 3 > before * 2 {
            return Vec::new();
        }
        before = form.len();
        form
    })
}

fn gathered(vertices: &[Vertex], indices: &[u32], (low, scale): (Vec3, f32)) -> Vec<u32> {
    let mut firsts: HashMap<[i32; 3], u32> = HashMap::new();
    let moved = |i: &u32| {
        let at = (Vec3::from(vertices[*i as usize].position) - low) * scale;
        let cell = at.to_array().map(|v| v.floor() as i32);
        *firsts.entry(cell).or_insert(*i)
    };
    let moved: Vec<u32> = indices.iter().map(moved).collect();
    let mut all: Vec<[u32; 3]> = Vec::new();
    for &[a, b, c] in moved.as_chunks::<3>().0 {
        if a != b && b != c && c != a {
            // Which way it looks doesn't matter for a shadow.
            let mut one = [a, b, c];
            one.sort_unstable();
            all.push(one);
        }
    }
    all.sort_unstable();
    all.dedup();
    all.into_flattened()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of `n` by `n` small ones.
    fn sheet(n: u32) -> (Vec<Vertex>, Vec<u32>) {
        let at = |x: u32, z: u32| Vertex {
            position: [x as f32 / n as f32, 0.0, z as f32 / n as f32],
            normal: [0, 127, 0, 0],
            color: [0; 4],
        };
        let vertices = (0..=n).flat_map(|z| (0..=n).map(move |x| at(x, z)));
        let squares = (0..n).flat_map(|z| (0..n).map(move |x| z * (n + 1) + x));
        let indices = squares.flat_map(|i| [i, i + n + 1, i + 1, i + 1, i + n + 1, i + n + 2]);
        (vertices.collect(), indices.collect())
    }

    #[test]
    fn simpler_forms_cover_the_same_with_fewer_triangles() {
        let (vertices, indices) = sheet(100);
        let ball = crate::light::ball(vertices.iter().map(|v| v.position));
        let forms = forms(&vertices, &indices, ball);
        let mut before = indices.len();
        for (i, form) in forms.iter().enumerate() {
            assert!(!form.is_empty() && form.len() * 3 <= before * 2);
            before = form.len();
            let corner = |i: u32| Vec3::from(vertices[i as usize].position);
            let area = |t: &[u32; 3]| {
                let [a, b, c] = t.map(corner);
                (b - a).cross(c - a).length() / 2.0
            };
            let whole: f32 = form.as_chunks::<3>().0.iter().map(area).sum();
            // Less than a cell is missing at each side.
            let least = (1.0 - 2.0 * wide(i) * ball.1).max(0.0).powi(2);
            assert!(whole > least && whole < 1.001, "{whole} with form {i}");
        }
    }

    #[test]
    fn what_is_simple_stays() {
        let (vertices, indices) = sheet(5);
        let ball = crate::light::ball(vertices.iter().map(|v| v.position));
        assert!(forms(&vertices, &indices, ball).iter().all(Vec::is_empty));
    }
}
