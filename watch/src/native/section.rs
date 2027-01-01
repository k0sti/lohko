//! Preserve the GPU mesh of each outer shell up to the exact same plane
//! that edits its octree. Only the newly exposed cross sections need meshes.
use super::*;
use lohko_render::section::section;

#[derive(Default)]
pub(super) struct Sections {
    pub model: Model,
    checkpoint: Option<lohko::Checkpoint>,
    start: Option<(usize, usize)>,
    cuts: Vec<Option<Face>>,
}

struct Face {
    normal: Vec2,
    offset: f32,
    cap: Option<usize>,
}

impl Sections {
    pub fn first_vertex(&self) -> Option<usize> {
        self.start.map(|(_, v)| v)
    }

    pub fn active(&self) -> bool {
        self.checkpoint.is_some()
    }

    // Always release the preview before persistent edits, including burns.
    pub fn release(&mut self, tree: &mut Octree) {
        if let Some(mark) = self.checkpoint.take() {
            tree.rewind(mark);
            self.cuts.clear();
        }
    }

    pub fn update(
        &mut self,
        watch: &mut Native,
        renderer: &mut Renderer,
        poses: &[lohko::Pose],
        cut: f32,
    ) {
        if cut >= CLOSED {
            return;
        }
        self.checkpoint = Some(watch.tree.checkpoint());
        let base = watch
            .live
            .as_ref()
            .filter(|_| watch.morph)
            .map_or(&watch.model, |m| &m.model);
        self.model.clone_from(base);
        let lib = &mut watch.library;
        let (first, vertex) = self.start.unwrap_or((lib.ranges.len(), lib.vertices.len()));
        if self.start.is_some() {
            lib.indices.truncate(lib.ranges[first].0 as usize);
            lib.ranges.truncate(first);
            lib.vertices.truncate(vertex);
            watch.levels.truncate(vertex);
        }
        self.cuts.resize_with(watch.roles.len(), || None);
        for (i, (&role, p)) in watch.roles.iter().zip(poses).enumerate() {
            if !role.front() && !matches!(role, Role::Wall) {
                continue;
            }
            let limb = &base.limbs()[i];
            let turn = glam::DQuat::from_array(p.rotation).as_quat();
            let normal = (turn.inverse() * Vec3::X).truncate().normalize();
            let offset = (cut - p.position[0] as f32) / p.scale as f32;
            let [x, y, z] = (normal.extend(0.) * 127.)
                .round()
                .to_array()
                .map(|f| f as i8);
            let clear = if matches!(role, Role::Glass) { 126 } else { 0 };
            let depth = (limb.level + 8) as u8;
            let start = lib.indices.len() as u32;
            let result = section(
                &mut watch.tree,
                limb.link,
                normal,
                offset,
                depth,
                |points, material, lod| {
                    let k = lib.vertices.len() as u32;
                    let color = FINISHES[material as usize];
                    lib.vertices.extend(points.map(|point| Vertex {
                        position: point.to_array(),
                        normal: [x, y, z, clear],
                        color,
                    }));
                    lib.indices.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
                    watch.levels.extend([lod + 1; 4]);
                },
            );
            self.model.set_link(i, result);
            let count = lib.indices.len() as u32 - start;
            let cap = (count > 0).then_some(lib.ranges.len());
            lib.ranges.push((start, count));
            self.cuts[i] = Some(Face {
                normal,
                offset,
                cap,
            });
        }
        if self.start.is_some() {
            renderer.replace_thing_tail(lib, first, vertex);
        } else {
            renderer.grow_things(lib);
            self.start = Some((first, vertex));
        }
        renderer.set_thing_grid(&watch.levels, vertex);
    }

    pub fn place(&self, i: usize, mut item: Loose, parts: &mut Vec<Loose>) {
        if let Some(Some(face)) = self.cuts.get(i) {
            if self.model.limbs()[i].link == Link::EMPTY {
                return;
            }
            if let Some(mesh) = face.cap {
                let mut cap = item;
                cap.model = mesh;
                cap.casts = mesh;
                parts.push(cap);
            }
            item.bend = Bend::section(face.normal.extend(0.), face.offset);
        }
        parts.push(item);
    }
}
