//! The cells that a shape takes. All places are in voxels.

use std::collections::HashSet;

pub type Voxel = [i32; 3];

/// The lowest corner of a cell of a level.
pub fn corner(at: Voxel, level: u8) -> Voxel {
    at.map(|v| v >> level << level)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    #[default]
    Box,
    Ball,
    Cylinder,
    Cone,
    Pyramid,
    Line,
}

impl Form {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Box, "Box"),
        (Self::Ball, "Ball"),
        (Self::Cylinder, "Cylinder"),
        (Self::Cone, "Cone"),
        (Self::Pyramid, "Pyramid"),
        (Self::Line, "Line"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Filled,
    /// Only its outside.
    Hollow,
    /// Its outside without a floor and a ceiling.
    Walls,
    /// Only where two sides meet.
    Edges,
}

impl Style {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Filled, "Filled"),
        (Self::Hollow, "Hollow"),
        (Self::Walls, "Walls"),
        (Self::Edges, "Edges"),
    ];
}

/// Is the middle of a cell in a shape that fills a box? Each axis goes from -1 to 1.
fn has(form: Form, [x, y, z]: [f64; 3]) -> bool {
    if x.abs() > 1.0 || y.abs() > 1.0 || z.abs() > 1.0 {
        return false;
    }
    // From the tip down.
    let wide = (1.0 - y) / 2.0;
    match form {
        Form::Box | Form::Line => true,
        Form::Ball => x * x + y * y + z * z <= 1.0,
        Form::Cylinder => x * x + z * z <= 1.0,
        Form::Cone => x * x + z * z <= wide * wide,
        Form::Pyramid => x.abs() <= wide && z.abs() <= wide,
    }
}

/// The cells of a level that a shape between two corners takes, or none if there are more than so
/// many in its box. The corners are of cells, and the higher one is outside.
pub fn cells(
    form: Form,
    style: Style,
    [low, high]: [Voxel; 2],
    level: u8,
    most: usize,
) -> Option<Vec<Voxel>> {
    let count: [i32; 3] = std::array::from_fn(|a| ((high[a] - low[a]) >> level).max(1));
    let all: f64 = count.iter().map(|n| f64::from(*n)).product();
    // What is hollow is much less than its box.
    if all > most as f64 * if style == Style::Filled { 1.0 } else { 16.0 } {
        return None;
    }
    let within = |at: [i32; 3]| {
        let share = |a: usize| (f64::from(at[a]) + 0.5) * 2.0 / f64::from(count[a]) - 1.0;
        // The bottom row of what has a tip is as wide as its box.
        let slack = match form {
            Form::Cone | Form::Pyramid => 1.0 / f64::from(count[1]),
            _ => 0.0,
        };
        let [x, y, z] = [share(0), share(1), share(2)];
        (0..3).all(|a| (0..count[a]).contains(&at[a])) && has(form, [x, y - slack, z])
    };
    let mut found = Vec::new();
    for y in 0..count[1] {
        for z in 0..count[2] {
            for x in 0..count[0] {
                let at = [x, y, z];
                if !within(at) {
                    continue;
                }
                let open = |a: usize| {
                    [-1, 1].into_iter().any(|by| {
                        let mut next = at;
                        next[a] += by;
                        !within(next)
                    })
                };
                let takes = match style {
                    Style::Filled => true,
                    Style::Hollow => (0..3).any(open),
                    Style::Walls => open(0) || open(2),
                    Style::Edges => (0..3).filter(|a| open(*a)).count() >= 2,
                };
                if takes {
                    found.push(std::array::from_fn(|a| low[a] + (at[a] << level)));
                }
            }
        }
    }
    (found.len() <= most).then_some(found)
}

/// Cells of a level from one to another, each beside the next.
pub fn line(from: Voxel, to: Voxel, level: u8) -> Vec<Voxel> {
    let [from, to] = [from, to].map(|v| v.map(|v| v >> level));
    let way: [i32; 3] = std::array::from_fn(|a| to[a] - from[a]);
    let steps = way.iter().map(|v| v.abs()).max().unwrap_or(0).max(1);
    let mut all: Vec<Voxel> = Vec::new();
    for step in 0..=steps {
        let at = std::array::from_fn(|a| {
            let by = f64::from(way[a]) * f64::from(step) / f64::from(steps);
            (from[a] + by.round() as i32) << level
        });
        if all.last() != Some(&at) {
            all.push(at);
        }
    }
    all
}

/// The cells of a brush around one: so many cells to each side.
pub fn brush(form: Form, middle: Voxel, radius: i32, level: u8) -> Vec<Voxel> {
    let wide = f64::from(radius) + 0.5;
    let mut all = Vec::new();
    for y in -radius..=radius {
        for z in -radius..=radius {
            for x in -radius..=radius {
                let share = [x, y, z].map(|v| f64::from(v) / wide);
                if has(form, share) {
                    all.push(std::array::from_fn(|a| middle[a] + ([x, y, z][a] << level)));
                }
            }
        }
    }
    all
}

/// Each cell that touches the first by its sides, as long as `same` holds. None if they are more
/// than so many.
pub fn flood(
    from: Voxel,
    level: u8,
    most: usize,
    same: &mut dyn FnMut(Voxel) -> bool,
) -> Option<Vec<Voxel>> {
    let mut seen = HashSet::from([from]);
    let mut all = Vec::new();
    let mut next = vec![from];
    while let Some(at) = next.pop() {
        if !same(at) {
            continue;
        }
        if all.len() == most {
            return None;
        }
        all.push(at);
        for a in 0..3 {
            for by in [-1, 1] {
                let mut to = at;
                to[a] += by << level;
                if seen.insert(to) {
                    next.push(to);
                }
            }
        }
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: [Voxel; 2] = [[-32, 0, 64], [128, 96, 224]];

    fn count(form: Form, style: Style) -> usize {
        cells(form, style, BOUNDS, 5, 10_000).unwrap().len()
    }

    #[test]
    fn a_box_has_as_many_cells_as_it_should() {
        assert_eq!(count(Form::Box, Style::Filled), 5 * 3 * 5);
        assert_eq!(count(Form::Box, Style::Hollow), 5 * 3 * 5 - 3 * 3);
        assert_eq!(count(Form::Box, Style::Walls), 16 * 3);
        assert_eq!(count(Form::Box, Style::Edges), 16 * 2 + 4);
        assert_eq!(cells(Form::Box, Style::Filled, BOUNDS, 5, 74), None);
    }

    #[test]
    fn shapes_are_the_same_from_all_sides_and_stay_in_their_box() {
        for (form, name) in Form::ALL {
            let all = cells(form, Style::Filled, BOUNDS, 4, 10_000).unwrap();
            let set: HashSet<Voxel> = all.iter().copied().collect();
            assert_eq!(set.len(), all.len());
            assert!(!all.is_empty(), "{name}");
            for at in all {
                assert!((0..3).all(|a| at[a] >= BOUNDS[0][a] && at[a] < BOUNDS[1][a]));
                let other = [96 - 16 - at[0], at[1], at[2]];
                assert!(set.contains(&other), "{name}");
            }
        }
        // The lowest row of a pyramid is all of it, and its tip is one cell.
        let all = cells(
            Form::Pyramid,
            Style::Filled,
            [[0; 3], [160, 96, 160]],
            5,
            1000,
        );
        let all = all.unwrap();
        let row = |y: i32| all.iter().filter(|at| at[1] == y).count();
        assert_eq!([row(0), row(64)], [25, 1]);
    }

    #[test]
    fn a_line_has_no_gaps() {
        let all = line([0, 0, 0], [320, 64, -96], 5);
        assert_eq!(all.first(), Some(&[0, 0, 0]));
        assert_eq!(all.last(), Some(&[320, 64, -96]));
        for pair in all.windows(2) {
            assert!((0..3).all(|a| (pair[0][a] - pair[1][a]).abs() <= 32));
        }
        assert_eq!(line([5, 5, 5], [5, 5, 5], 3).len(), 1);
    }

    #[test]
    fn a_flood_stays_where_it_can_go() {
        let mut inside = |at: Voxel| at.iter().all(|v| (0..64).contains(v));
        assert_eq!(
            flood([0; 3], 4, 100, &mut inside).map(|a| a.len()),
            Some(64)
        );
        assert_eq!(flood([0; 3], 4, 63, &mut inside), None);
        assert_eq!(flood([-16; 3], 4, 63, &mut inside), Some(vec![]));
    }

    #[test]
    fn brushes_grow() {
        assert_eq!(brush(Form::Ball, [0; 3], 0, 5), [[0; 3]]);
        assert_eq!(brush(Form::Box, [0; 3], 1, 5).len(), 27);
        assert_eq!(brush(Form::Ball, [0; 3], 1, 5).len(), 19);
    }
}
