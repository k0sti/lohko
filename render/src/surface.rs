//! Surface continuity is a property of a location on a model. It can change
//! without editing its geometry, material IDs, or the shared octree nodes.
use std::collections::HashMap;

use glam::Vec3;
use lohko::Address;

use crate::{contour::Quick, mesh::Vertex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceStyle {
    /// Allow changes in these model-local normal components.
    pub smooth_axes: [bool; 3],
    /// Maximum angle in degrees between adjacent facets when preserving edges.
    pub crease_angle: f32,
    /// Keep uncut sides and axis-aligned contour facets flat beside a curve.
    pub preserve_planes: bool,
    /// Enforce the crease angle in addition to the axis mask.
    pub preserve_edges: bool,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self::FLAT
    }
}

impl SurfaceStyle {
    pub const FLAT: Self = Self {
        smooth_axes: [false; 3],
        crease_angle: 0.,
        preserve_planes: true,
        preserve_edges: true,
    };

    pub const fn smooth(smooth_axes: [bool; 3], crease_angle: f32) -> Self {
        Self {
            smooth_axes,
            crease_angle,
            preserve_planes: false,
            preserve_edges: true,
        }
    }

    pub(crate) fn rule(self, plain: bool) -> Rule {
        let axes = if plain && self.preserve_planes {
            [false; 3]
        } else {
            self.smooth_axes
        };
        let limit = if self.preserve_edges {
            self.crease_angle.clamp(0., 180.).to_radians().cos()
        } else {
            -1.
        };
        Rule { axes, limit }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Rule {
    axes: [bool; 3],
    limit: f32,
}

impl Rule {
    pub(crate) fn active(self) -> bool {
        self.axes != [false; 3] && self.limit < 1.
    }

    // Both sides must allow a blend. Allow for quantization of packed normals.
    pub(crate) fn joins(self, n: Vec3, other: Self, m: Vec3) -> bool {
        other.active()
            && n.dot(m) >= self.limit.max(other.limit)
            && (0..3).all(|a| (self.axes[a] && other.axes[a]) || (n[a] - m[a]).abs() <= 2. / 127.)
    }
}

#[derive(Clone, Debug, Default)]
struct Node {
    style: Option<SurfaceStyle>,
    sides: [Option<SurfaceStyle>; 6],
    children: [Option<Box<Node>>; 8],
}

/// Sparse overrides in root-relative octree coordinates. The deepest setting
/// wins. A directional override wins over the node at the same depth.
/// Unspecified regions use an optional material default, otherwise flat shading.
#[derive(Clone, Debug, Default)]
pub struct SurfaceMap {
    root: Node,
    defaults: HashMap<u16, SurfaceStyle>,
}

impl SurfaceMap {
    pub fn uniform(style: SurfaceStyle) -> Self {
        let mut map = Self::default();
        map.root.style = Some(style);
        map
    }

    fn node(&mut self, at: &Address) -> &mut Node {
        let mut node = &mut self.root;
        for &octant in at.octants() {
            node = node.children[octant as usize].get_or_insert_default();
        }
        node
    }

    /// Set a subtree's style. Pass None to resume inheritance.
    pub fn set(&mut self, at: &Address, style: Option<SurfaceStyle>) {
        self.node(at).style = style;
    }

    /// Override a side, inherited by finer faces of that orientation.
    /// Uses the same -X, +X, -Y, +Y, -Z, +Z order as [`Address::neighbour`].
    /// Panics if the side is outside 0..6.
    pub fn set_face(&mut self, at: &Address, side: u8, style: Option<SurfaceStyle>) {
        self.node(at).sides[side as usize] = style;
    }

    pub fn set_material_default(&mut self, material: u16, style: Option<SurfaceStyle>) {
        if let Some(style) = style {
            self.defaults.insert(material, style);
        } else {
            self.defaults.remove(&material);
        }
    }

    fn resolve(&self, path: impl IntoIterator<Item = u8>, side: u8, material: u16) -> SurfaceStyle {
        let mut node = &self.root;
        let mut result = node.sides[side as usize].or(node.style);
        for octant in path {
            let Some(child) = node.children[octant as usize].as_deref() else {
                break;
            };
            node = child;
            result = node.sides[side as usize].or(node.style).or(result);
        }
        result
            .or_else(|| self.defaults.get(&material).copied())
            .unwrap_or_default()
    }

    /// Resolve a face using the same inheritance as the renderer.
    /// Panics if the side is outside 0..6.
    pub fn get(&self, at: &Address, side: u8, material: u16) -> SurfaceStyle {
        self.resolve(at.octants().iter().copied(), side, material)
    }

    pub(crate) fn grid(&self, coord: [u64; 3], lod: u8, side: u8, material: u16) -> SurfaceStyle {
        self.resolve(
            (0..lod).rev().map(|bit| {
                let high = |i: usize| ((coord[i] >> bit) & 1) as u8;
                high(0) | high(1) << 1 | high(2) << 2
            }),
            side,
            material,
        )
    }
}

// One record per original polygon, independent of how it was triangulated.
pub(crate) struct Face {
    pub coord: [u32; 3],
    pub lod: u8,
    pub side: u8,
    pub material: u16,
    pub plane: [i8; 3],
    pub plain: bool,
    pub end: usize,
}

/// Optional companion to a contoured mesh. Reuse it with the original vertex
/// slice until geometry or LOD changes. Neither update needs the source tree.
#[derive(Default)]
pub struct SurfaceCache {
    faces: Vec<Face>,
    flat: Vec<[i8; 3]>,
}

impl SurfaceCache {
    pub(crate) fn record(&mut self, face: Face, vertices: &[Vertex]) {
        if self.flat.len() == face.end {
            return;
        }
        self.flat
            .extend(vertices[self.flat.len()..face.end].iter().map(|v| {
                let [x, y, z, _] = v.normal;
                [x, y, z]
            }));
        self.faces.push(face);
    }

    /// Original material ID per vertex, even if two finishes are identical.
    pub fn materials(&self) -> impl Iterator<Item = u16> + '_ {
        let mut start = 0;
        self.faces.iter().flat_map(move |face| {
            let count = face.end - start;
            start = face.end;
            std::iter::repeat_n(face.material, count)
        })
    }

    /// One plus the depth of the source cell for each vertex. Zero is
    /// reserved for models without a grid in [crate::draw::Renderer::set_thing_grid].
    pub fn grid_levels(&self) -> impl Iterator<Item = u8> + '_ {
        let mut start = 0;
        self.faces.iter().flat_map(move |face| {
            let count = face.end - start;
            start = face.end;
            std::iter::repeat_n(face.lod + 1, count)
        })
    }

    /// Update finish bytes only. Missing entries retain their current finish.
    pub fn recolor(&self, vertices: &mut [Vertex], finishes: &[[u8; 4]]) {
        assert_eq!(vertices.len(), self.flat.len());
        let mut start = 0;
        for face in &self.faces {
            if let Some(&finish) = finishes.get(face.material as usize) {
                for v in &mut vertices[start..face.end] {
                    v.color = finish;
                }
            }
            start = face.end;
        }
    }

    /// Recompute lighting normals from the original facets, never the last
    /// edit. Positions, indices, finishes and the fourth normal byte survive.
    pub fn shade(&self, vertices: &mut [Vertex], surfaces: &SurfaceMap) {
        self.shade_planes(vertices, surfaces, 0.);
    }

    /// On smooth regions, prefer a reliable cut cell's tangent when it agrees
    /// with the contour facet to within `degrees` (0..90). This removes
    /// triangulation noise before testing creases and averaging neighbours.
    /// Zero uses only the original facets, as in [Self::shade].
    pub fn shade_planes(&self, vertices: &mut [Vertex], surfaces: &SurfaceMap, degrees: f32) {
        lohko::finish(self.shade_in_parts(vertices, surfaces, degrees));
    }

    /// Yield while gathering and averaging corners of streamed models.
    pub async fn shade_in_parts(
        &self,
        vertices: &mut [Vertex],
        surfaces: &SurfaceMap,
        degrees: f32,
    ) {
        assert_eq!(vertices.len(), self.flat.len());
        let limit = degrees.clamp(0., 90.).to_radians().cos().max(0.);
        let mut plane = None;
        let mut faces = self.faces.iter();
        let mut end = 0;
        let mut rule = SurfaceStyle::FLAT.rule(false);
        let mut preserve = false;
        blend_in_parts(vertices, |i, vertex| {
            if i == end {
                let face = faces.next().unwrap();
                end = face.end;
                let style = surfaces.grid(
                    face.coord.map(u64::from),
                    face.lod,
                    face.side,
                    face.material,
                );
                preserve = style.preserve_planes;
                rule = style.rule(face.plain);
                plane = (degrees > 0. && rule.active() && face.plane != [0; 3]).then(|| {
                    (
                        face.plane,
                        Vec3::from(face.plane.map(f32::from)).normalize(),
                    )
                });
            }
            let mut n = self.flat[i];
            if preserve && n.iter().any(|a| a.unsigned_abs() == 127) {
                vertex.normal[..3].copy_from_slice(&n);
                return SurfaceStyle::FLAT.rule(true);
            }
            if let Some((packed, tangent)) = plane
                && tangent.dot(Vec3::from(n.map(f32::from)).normalize_or_zero()) > limit
            {
                n = packed;
            }
            vertex.normal[..3].copy_from_slice(&n);
            rule
        })
        .await;
    }
}

/// Coincident corners of different finishes can share lighting. Keep a
/// snapshot of each original direction so traversal order cannot affect it.
pub(crate) async fn blend_in_parts(
    vertices: &mut [Vertex],
    mut rule: impl FnMut(usize, &mut Vertex) -> Rule,
) {
    const BATCH: usize = 4096;
    let mut heads = HashMap::<_, usize, Quick>::default();
    let mut entries = Vec::new();
    for (i, v) in vertices.iter_mut().enumerate() {
        if i % BATCH == 0 {
            lohko::pause().await;
        }
        let style = rule(i, v);
        if !style.active() {
            continue;
        }
        let key = v.position.map(|f| if f == 0. { 0 } else { f.to_bits() });
        let [x, y, z, _] = v.normal.map(f32::from);
        let n = Vec3::new(x, y, z).normalize_or_zero();
        entries.push((i, n, style, heads.insert(key, entries.len())));
    }
    for (i, head) in heads.into_values().enumerate() {
        if i % BATCH == 0 {
            lohko::pause().await;
        }
        let mut next = Some(head);
        while let Some(index) = next {
            let (i, n, style, prev) = entries[index];
            next = prev;
            if prev.is_none() && head == index {
                continue;
            }
            let mut sum = Vec3::ZERO;
            let mut changed = false;
            let mut other = Some(head);
            while let Some(j) = other {
                let (_, m, adjacent, link) = entries[j];
                other = link;
                if style.joins(n, adjacent, m) {
                    changed |= m != n;
                    sum += m;
                }
            }
            if changed && let Some(avg) = sum.try_normalize() {
                vertices[i].normal[..3]
                    .copy_from_slice(&avg.to_array().map(|x| (x * 127.).round() as i8));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{contour, mesh::View};
    use lohko::{Link, Octree, Symmetry};

    #[test]
    fn cut_planes_respect_flat_overrides_and_other_sides_of_a_corner() {
        let original = [
            [20, 0, 125, 126],
            [127, 0, 0, 126],
            [0, 0, -127, 126],
            [20, 0, 125, 126],
        ];
        let mut vertices = original.map(|normal| Vertex {
            position: [0.; 3],
            normal,
            color: [5; 4],
        });
        let mut cache = SurfaceCache::default();
        for (side, end) in [(5, 3), (1, 4)] {
            cache.record(
                Face {
                    coord: [0; 3],
                    lod: 0,
                    side,
                    material: 1,
                    plane: [0, 0, 127],
                    plain: false,
                    end,
                },
                &vertices,
            );
        }
        let mut map = SurfaceMap::uniform(SurfaceStyle::smooth([true; 3], 40.));
        map.set_face(&Address::root(), 1, Some(SurfaceStyle::FLAT));
        cache.shade_planes(&mut vertices, &map, 5.);
        assert_eq!(vertices.map(|v| v.normal), original);
        cache.shade_planes(&mut vertices, &map, 28.);
        assert_eq!(vertices[0].normal, [0, 0, 127, 126]);
        assert_eq!(vertices[3].normal, original[3]);
        cache.shade_planes(&mut vertices, &map, 180.);
        assert_eq!(vertices[1].normal, original[1]);
        assert_eq!(vertices[2].normal, original[2]);
        cache.shade(&mut vertices, &map);
        assert_eq!(vertices.map(|v| v.normal), original);
        assert!(
            vertices
                .iter()
                .all(|v| v.color == [5; 4] && v.position == [0.; 3])
        );
    }

    #[test]
    fn overrides_follow_addresses_not_shared_links() {
        let parent = Address::root().child(6).unwrap();
        let child = parent.child(2).unwrap();
        let curve = SurfaceStyle::smooth([true, true, false], 40.);
        let other = SurfaceStyle::smooth([true; 3], 60.);
        let mut map = SurfaceMap::default();
        map.set_material_default(7, Some(other));
        assert_eq!(map.get(&parent, 0, 7), other);
        assert_eq!(map.get(&parent, 0, 8), SurfaceStyle::FLAT);
        map.set(&parent, Some(curve));
        map.set_face(&parent, 1, Some(SurfaceStyle::FLAT));
        assert_eq!(map.get(&child, 0, 7), curve);
        assert_eq!(map.get(&child, 1, 7), SurfaceStyle::FLAT);
        map.set(&child, Some(other));
        assert_eq!(map.get(&child, 1, 8), other);
        map.set(&child, None);
        map.set_face(&parent, 1, None);
        assert_eq!(map.grid([0, 3, 2], 2, 1, 7), curve);
        assert_eq!(map.get(&Address::root().child(5).unwrap(), 1, 7), other);
    }

    #[test]
    fn independent_updates_preserve_the_contour_and_cross_paint_seams() {
        let mut tree = Octree::new(Symmetry::None);
        let mut cells = [Link::EMPTY; 8];
        cells[0] = tree.solid(0);
        cells[1] = tree.solid(1);
        let root = tree.branch(cells);
        let view = View {
            palette: &[],
            eye: Vec3::ZERO,
            max_lod: 1,
            detail: 0.,
            tint_lod: false,
            outlines: false,
            smooth: 1.,
        };
        let paint = [[255, 0, 0, 10], [0, 255, 0, 80]];
        let (mut mesh, cache) = contour::editable(&tree, root, &view, &paint);
        let original = mesh.clone();
        assert!(
            cache
                .grid_levels()
                .eq(std::iter::repeat_n(2, mesh.vertices.len()))
        );
        let mut curve = SurfaceStyle::smooth([true; 3], 40.);
        let vertices = &mut mesh.vertices;
        cache.shade(vertices, &SurfaceMap::uniform(curve));
        assert_eq!(*vertices, original.vertices); // protect 90 degree edges
        curve.preserve_edges = false;
        curve.preserve_planes = true;
        cache.shade(vertices, &SurfaceMap::uniform(curve));
        assert_eq!(*vertices, original.vertices);
        curve.preserve_planes = false;
        let mut map = SurfaceMap::uniform(curve);
        cache.shade(vertices, &map);
        let shared = |v: &Vertex| v.position == [0.5; 3];
        let seam: Vec<_> = vertices.iter().filter(|v| shared(v)).collect();
        assert_eq!(seam.len(), 4);
        for c in paint {
            assert!(seam.iter().any(|v| v.color == c));
        }
        assert!(seam.iter().all(|v| v.normal == [0, 90, 90, 0]));
        let normals: Vec<_> = vertices.iter().map(|v| v.normal).collect();
        cache.recolor(vertices, &[[40; 4]; 2]);
        assert!(vertices.iter().all(|v| v.color == [40; 4]));
        cache.shade(vertices, &map);
        assert!(vertices.iter().map(|v| v.normal).eq(normals));
        cache.recolor(vertices, &paint);
        // Keep only the left +Z face flat. Neither its own normals nor
        // the adjacent average may incorporate a blend across that edge.
        let left = Address::root().child(0).unwrap();
        map.set_face(&left, 5, Some(SurfaceStyle::FLAT));
        cache.shade(vertices, &map);
        for (v, old) in vertices.iter().zip(&original.vertices) {
            assert_eq!(v.position, old.position);
            assert_eq!(v.color, old.color);
            if shared(v) {
                if old.color == paint[0] && old.normal[2] == 127 {
                    assert_eq!(v, old);
                } else {
                    assert_eq!(v.normal, [0, 114, 57, 0]);
                }
            }
        }
        cache.shade(vertices, &SurfaceMap::default());
        assert_eq!(*vertices, original.vertices);
        assert_eq!(mesh.indices, original.indices);
    }
}
