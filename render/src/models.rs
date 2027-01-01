//! Models that are drawn many times: on chunks, such as plants, or anywhere, such as
//! things that move.

use std::{cell::RefCell, collections::HashSet};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3, Vec4};
use glow::HasContext;

use crate::{
    draw::{ChunkBuffers, Drawn, Program, vertex_array},
    light::{self, Ball, Lit, Ring},
    mesh::{Instance, Plant, Vertex},
    simple,
    still::{Run, Still},
};

/// All models, one after another. [`Plant::model`] is the place in `ranges`.
#[derive(Clone, Default)]
pub struct Library {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// First index and number of indices per model.
    pub ranges: Vec<(u32, u32)>,
    /// No model reaches farther than this from its foot, in metres before scaling.
    pub tallest: f32,
}

enum Meshing<'a> {
    Surface,
    Fitted(&'a mut crate::surface::SurfaceCache, usize),
    Voxels(&'a mut crate::surface::SurfaceCache),
}

impl Library {
    /// Add a native octree world as one instanceable model in metres relative
    /// to `origin`. The table maps material IDs to RGB and a finish byte
    /// (1 + roughness step 0..20 + 21 * metal step 0..4, or 0 for emission).
    /// Only contour again when the root or the requested detail changes.
    pub fn add_world(
        &mut self,
        tree: &lohko::Octree,
        world: lohko::World,
        origin: glam::DVec3,
        lod: u8,
        finishes: &[[u8; 4]],
    ) -> usize {
        self.append_world(tree, world, origin, lod, finishes, Meshing::Surface)
    }

    /// Like [`Self::add_world`], also return a cache for the appended vertices.
    /// Apply [`crate::surface::SurfaceCache::shade`] or recolor to that slice
    /// and upload changes with [`crate::draw::Renderer::update_thing_vertices`].
    pub fn add_editable_world(
        &mut self,
        tree: &lohko::Octree,
        world: lohko::World,
        origin: glam::DVec3,
        lod: u8,
        finishes: &[[u8; 4]],
    ) -> (usize, crate::surface::SurfaceCache) {
        self.add_fitted_world(tree, world, origin, lod, finishes, lohko::SETTLE_ROUNDS)
    }

    /// Draw exposed sides of occupied octree leaves as axis-aligned cubes.
    /// A cut cell counts as occupied under the same majority rule as contouring.
    /// The cache records the solid leaf depth even at a finer empty neighbour.
    pub fn add_voxel_world(
        &mut self,
        tree: &lohko::Octree,
        world: lohko::World,
        origin: glam::DVec3,
        lod: u8,
        finishes: &[[u8; 4]],
    ) -> (usize, crate::surface::SurfaceCache) {
        let mut cache = crate::surface::SurfaceCache::default();
        let model = self.append_world(
            tree,
            world,
            origin,
            lod,
            finishes,
            Meshing::Voxels(&mut cache),
        );
        (model, cache)
    }

    /// Like [Self::add_editable_world], with an explicit limit on plane fitting
    /// iterations at each corner. Higher limits cost time only at mesh creation.
    pub fn add_fitted_world(
        &mut self,
        tree: &lohko::Octree,
        world: lohko::World,
        origin: glam::DVec3,
        lod: u8,
        finishes: &[[u8; 4]],
        rounds: usize,
    ) -> (usize, crate::surface::SurfaceCache) {
        let mut cache = crate::surface::SurfaceCache::default();
        let model = self.append_world(
            tree,
            world,
            origin,
            lod,
            finishes,
            Meshing::Fitted(&mut cache, rounds),
        );
        (model, cache)
    }

    fn append_world(
        &mut self,
        tree: &lohko::Octree,
        world: lohko::World,
        origin: glam::DVec3,
        lod: u8,
        finishes: &[[u8; 4]],
        meshing: Meshing<'_>,
    ) -> usize {
        let (cache, smooth, rounds) = match meshing {
            Meshing::Surface => (None, 1., lohko::SETTLE_ROUNDS),
            Meshing::Fitted(cache, rounds) => (Some(cache), 1., rounds),
            Meshing::Voxels(cache) => (Some(cache), 0., 0),
        };
        let view = crate::mesh::View {
            palette: &[],
            eye: Vec3::ZERO,
            max_lod: lod.min(world.frame.depth()).min(30),
            detail: 0.,
            tint_lod: false,
            outlines: false,
            smooth,
        };
        let mesh = lohko::finish(crate::contour::surfaces(
            tree, world.root, &view, finishes, cache, rounds,
        ));
        let (low, side) = world.frame.place(&lohko::Address::root());
        let offset = glam::DVec3::from(low) - origin;
        let first = self.vertices.len() as u32;
        self.vertices.extend(mesh.vertices.into_iter().map(|mut v| {
            v.position = (offset + Vec3::from(v.position).as_dvec3() * side)
                .as_vec3()
                .to_array();
            v
        }));
        self.ranges
            .push((self.indices.len() as u32, mesh.indices.len() as u32));
        self.indices
            .extend(mesh.indices.into_iter().map(|i| first + i));
        self.ranges.len() - 1
    }
}

/// Draws all visible plants of a model at once.
pub(crate) struct Plants {
    program: Program,
    shaded: Program,
    casts: Program,
    array: glow::VertexArray,
    /// Vertices and indices of the models.
    models: [glow::Buffer; 2],
    instances: glow::Buffer,
    /// First index and number of indices per model.
    ranges: Vec<(u32, u32)>,
    tallest: f32,
    /// Reused between frames.
    visible: RefCell<Vec<Instance>>,
}

impl Plants {
    /// Shows nothing until it gets models.
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = Program::new(gl, header)?;
            let (array, vertices) = vertex_array(gl)?;
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            for i in 3..6 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_divisor(i, 1);
            }
            gl.bind_vertex_array(None);
            Ok(Self {
                program,
                shaded: Program::new(gl, &format!("{header}#define SHADOWS\n"))?,
                casts: Program::new(gl, &format!("{header}#define CASTS\n"))?,
                array,
                models: [vertices, indices],
                instances: gl.create_buffer()?,
                ranges: Vec::new(),
                tallest: 0.0,
                visible: RefCell::default(),
            })
        }
    }

    pub unsafe fn upload(&mut self, gl: &glow::Context, library: Library) {
        unsafe { upload(gl, self.array, self.models, &library) };
        self.ranges = library.ranges;
        self.tallest = library.tallest;
    }

    pub fn tallest(&self) -> f32 {
        self.tallest
    }

    /// Draw the plants of chunks, given with their origins, in a root of `size`.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: Option<(f64, bool)>,
        chunks: &[(&ChunkBuffers, Vec3)],
        lit: &Lit,
    ) -> Drawn {
        let models = self.ranges.len();
        let known = |plant: &&Plant| (plant.model as usize) < models;
        let mut starts = vec![0; models + 1];
        for (chunk, _) in chunks {
            for plant in chunk.plants.iter().filter(known) {
                starts[plant.model as usize + 1] += 1;
            }
        }
        for i in 0..models {
            starts[i + 1] += starts[i];
        }
        let mut drawn = Drawn {
            plants: starts[models],
            ..Drawn::default()
        };
        if drawn.plants == 0 {
            return drawn;
        }
        let mut visible = self.visible.borrow_mut();
        visible.resize(drawn.plants, Instance::zeroed());
        let mut next = starts.clone();
        for (chunk, origin) in chunks {
            for plant in chunk.plants.iter().filter(known) {
                let slot = &mut next[plant.model as usize];
                let position = Vec3::from_array(plant.instance.position) + *origin;
                visible[*slot] = Instance {
                    position: position.to_array(),
                    ..plant.instance
                };
                *slot += 1;
            }
        }
        // SAFETY: the instance ranges lie within the uploaded data.
        unsafe {
            let program = if space.is_some() && lit.effects.leaves && !lit.rings.is_empty() {
                &self.shaded
            } else if space.is_some() {
                &self.program
            } else {
                &self.casts
            };
            program.start(gl, matrix, space, lit);
            // Leaves and blades show both sides.
            gl.disable(glow::CULL_FACE);
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.instances));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&visible),
                glow::STREAM_DRAW,
            );
            let stride = size_of::<Instance>() as i32;
            for (model, &(first, count)) in self.ranges.iter().enumerate() {
                let instances = starts[model + 1] - starts[model];
                if instances == 0 {
                    continue;
                }
                let at = starts[model] as i32 * stride;
                gl.vertex_attrib_pointer_f32(3, 3, glow::FLOAT, false, stride, at);
                gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, stride, at + 12);
                gl.vertex_attrib_pointer_f32(5, 4, glow::UNSIGNED_BYTE, true, stride, at + 28);
                gl.draw_elements_instanced(
                    glow::TRIANGLES,
                    count as i32,
                    glow::UNSIGNED_INT,
                    first as i32 * 4,
                    instances as i32,
                );
                drawn.triangles += instances * count as usize / 3;
            }
        }
        drawn
    }
}

/// Give a vertex array its models.
unsafe fn upload(
    gl: &glow::Context,
    array: glow::VertexArray,
    [vertices, indices]: [glow::Buffer; 2],
    library: &Library,
) {
    // SAFETY: the slices outlive the calls, which copy them.
    unsafe {
        gl.bind_vertex_array(Some(array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices));
        let bytes = bytemuck::cast_slice(&library.vertices);
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
        let bytes = bytemuck::cast_slice(&library.indices);
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        gl.bind_vertex_array(None);
    }
}

/// How a side of a cube goes on in those beside it: where the corners of the cube go, and with them
/// all that is in it, and how the light and the colour are at the corners of the side. By default
/// it is straight, and as its model is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Bend {
    /// Three bytes for each corner. The last two are in the fourth bytes of the others.
    corners: [[i8; 4]; 6],
    /// Where the surface looks at the corners of the side, 0 where it looks its own way.
    looks: [u16; 4],
    /// What is added to the colour there, laid out as the corners are.
    tones: [[i8; 4]; 3],
    /// 0 for unchanged, 2 for a plane, 4 for a display, 6 for a radial twist. Odd values encode a bend with side and level at bits 1 and 4.
    kind: u32,
}

/// The corners of a side of a cube, in the order in which [`Bend`] has them: along x first, then y,
/// then z. The sides are -x, +x, -y, +y, -z and +z.
pub fn corners_of(side: usize) -> [usize; 4] {
    let (axis, up) = (side / 2, side % 2);
    let [b, c] = [1, 2].map(|i| 1 << ((axis + i) % 3));
    [0, b, c, b | c].map(|i| i | up << axis)
}

/// A direction in two bytes, neither of them 0: on the sides of an octahedron, laid flat.
fn packed(way: Vec3) -> u16 {
    if way == Vec3::ZERO {
        return 0;
    }
    let way = way / way.abs().element_sum();
    let mut flat = [way.x, way.y];
    if way.z < 0.0 {
        flat = [
            (1.0 - way.y.abs()).copysign(way.x),
            (1.0 - way.x.abs()).copysign(way.y),
        ];
    }
    let [x, y] = flat.map(|v| (v * 127.0).round() as i16 + 128);
    (x | y << 8) as u16
}

fn bytes(v: Vec3) -> [i8; 3] {
    v.to_array().map(|v| (v * 127.0).round() as i8)
}

impl Bend {
    /// Of a side of a cube `2^level` wide that stands with the middle of its floor at the place of
    /// the model. The corners of the cube move by these shares of its width: along x first, then
    /// y, then z. For the corners of the side, as [`corners_of`] gives them, there is where the
    /// surface looks, or zero where it looks its own way, and what is added to the colour.
    pub fn new(
        (level, side): (u8, usize),
        corners: [Vec3; 8],
        looks: [Vec3; 4],
        tones: [Vec3; 4],
    ) -> Self {
        let mut own = Self {
            looks: looks.map(packed),
            ..Self::default()
        };
        for (i, by) in corners.map(bytes).into_iter().enumerate() {
            for (k, v) in by.into_iter().enumerate() {
                match i {
                    0..6 => own.corners[i][k] = v,
                    _ => own.corners[(i - 6) * 3 + k][3] = v,
                }
            }
        }
        for (i, by) in tones.map(bytes).into_iter().enumerate() {
            for (k, v) in by.into_iter().enumerate() {
                match i {
                    0..3 => own.tones[i][k] = v,
                    _ => own.tones[k][3] = v,
                }
            }
        }
        if own != Self::default() {
            own.kind = 1 | (side as u32) << 1 | u32::from(level) << 4;
        }
        own
    }

    /// Clip in model coordinates, keeping points where normal.dot(point) <= offset.
    /// A plane uses the first four words of the instance in place of corner offsets.
    pub fn section(normal: Vec3, offset: f32) -> Self {
        let mut own = Self {
            kind: 2,
            ..Self::default()
        };
        own.corners[..4].copy_from_slice(&normal.extend(-offset).to_array().map(bytemuck::cast));
        own
    }

    /// Twist an annulus about a local Z axis. The angle in radians peaks
    /// halfway between the radii. Position and slope match the rigid mesh
    /// at both edges. Uses the existing instance words, with no vertex edits.
    pub fn twist(center: [f32; 2], inner: f32, outer: f32, radians: f32) -> Self {
        assert!(inner >= 0. && outer > inner && outer.is_finite() && radians.is_finite());
        if radians == 0. {
            return Self::default();
        }
        let mut own = Self {
            kind: 6,
            ..Self::default()
        };
        let [x, y] = center;
        let params = [x, y, inner, outer, (outer - inner).recip(), radians];
        own.corners = params.map(bytemuck::cast);
        own
    }

    /// Map the renderer's live picture to the emissive faces of this
    /// instance, in local XY coordinates, starting at the bottom left.
    pub fn display(origin: [f32; 2], size: [f32; 2]) -> Self {
        let [x, y] = origin;
        let [w, h] = size;
        assert!(w > 0. && h > 0.);
        let mut own = Self {
            kind: 4,
            ..Self::default()
        };
        own.corners[..4].copy_from_slice(&[x, y, 1. / w, 1. / h].map(bytemuck::cast));
        own
    }

    pub fn is_display(&self) -> bool {
        self.kind == 4
    }

    pub fn is_none(&self) -> bool {
        self.kind == 0
    }

    /// How far a corner goes, by the width.
    pub fn corner(&self, i: usize) -> Vec3 {
        let all = &self.corners;
        let by = match i {
            0..6 => [all[i][0], all[i][1], all[i][2]],
            _ => [0, 1, 2].map(|k| all[(i - 6) * 3 + k][3]),
        };
        Vec3::from(by.map(f32::from)) / 127.0
    }

    /// What is added to the colour at the corners of the side.
    pub fn tones(&self) -> [Vec3; 4] {
        let [a, b, c] = self.tones;
        let last = [a[3], b[3], c[3]];
        let first = [a, b, c].map(|v| [v[0], v[1], v[2]]);
        [first[0], first[1], first[2], last].map(|v| Vec3::from(v.map(f32::from)) / 127.0)
    }

    /// How far the farthest corner goes.
    fn reach(&self) -> f32 {
        if self.kind == 6 {
            // Displacement is bounded by both the arc and the diameter.
            let outer = bytemuck::cast::<_, f32>(self.corners[3]);
            let angle = bytemuck::cast::<_, f32>(self.corners[5]);
            return outer * angle.abs().min(2.);
        }
        if self.kind & 1 == 0 {
            return 0.;
        }
        let far = (0..8).map(|i| self.corner(i).length());
        far.fold(0.0, f32::max) * (1u32 << (self.kind >> 4)) as f32
    }
}

/// A model anywhere, at any turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loose {
    /// Its place in [`Library::ranges`].
    pub model: usize,
    /// The one that throws its shadow, as a simpler one can be enough.
    pub casts: usize,
    pub middle: [f32; 3],
    /// A quaternion: x, y, z and w.
    pub turn: [f32; 4],
    /// How much larger it is along its own axes. 1 is as made.
    pub size: [f32; 3],
    /// 1 where what glows is dark: vertices with an alpha of 0.
    pub dark: f32,
    /// Does someone wear or hold it, or is it their body?
    pub own: bool,
    /// A piece of built ground.
    pub block: bool,
    pub bend: Bend,
}

impl Loose {
    fn numbers(&self) -> Numbers {
        let ([a, b, c], [x, y, z, w]) = (self.middle, self.turn);
        let [u, v, t] = self.size;
        // The shader takes them apart again.
        let dark =
            self.dark + if self.own { 2.0 } else { 0.0 } + if self.block { 4.0 } else { 0.0 };
        Numbers {
            all: [a, b, c, x, y, z, w, u, v, t, dark],
            bend: self.bend,
        }
    }
}

/// Draws all things of a model at once.
pub(crate) struct Things {
    grid: glow::Buffer,
    grid_filled: usize,
    grid_room: usize,
    pub grid_style: f32,
    alternate: Option<[Program; 2]>,
    use_studio: bool,
    program: Program,
    /// Draws them as what throws shadows.
    casts: Program,
    /// Draws what is clear of them.
    clear: Program,
    /// What is clear of each model, if anything is.
    clears: Vec<Option<Clear>>,
    /// Things with something clear: those that are seen, and those that stay, with their groups. And
    /// the groups that are hidden.
    clear_seen: Vec<Loose>,
    clear_still: Vec<(usize, Loose)>,
    hidden: HashSet<usize>,
    clear_placed: glow::Buffer,
    array: glow::VertexArray,
    models: [glow::Buffer; 2],
    /// Those that are seen.
    placed: Placed,
    /// All, as what throws shadows: the model of each, and a ball around it. Those of a light's
    /// picture are gathered in the buffer when it is drawn.
    casting: Vec<(usize, Ball, Numbers)>,
    casting_placed: glow::Buffer,
    ranges: Vec<(u32, u32)>,
    /// Simpler forms of models, for shadows: indices, and where those of each form are.
    simple: Vec<u32>,
    simple_buffer: glow::Buffer,
    simple_ranges: Vec<[(u32, u32); 3]>,
    /// How many bytes of vertices and indices are in `models` and of simpler forms in
    /// `simple_buffer`, and how many have room there.
    filled: [usize; 3],
    room: [usize; 3],
    /// Around each model, and around each thing.
    models_in: Vec<Ball>,
    /// None around one of a model that isn't there.
    things_in: Vec<Option<Ball>>,
    /// Those that stay, and all of them in the order of what is seen and of what throws shadows.
    still: Vec<Batch>,
}

/// Some of those that stay, which came together.
struct Batch {
    still: Still,
    placed: [glow::Buffer; 2],
    /// The number of its first group, and how many it has.
    first: usize,
    count: usize,
}

/// Brings what is new at the end of `all` into the buffer that is bound, which gets room for more
/// than there is, so that seldom all of it has to go there again.
unsafe fn add(gl: &glow::Context, target: u32, all: &[u8], filled: &mut usize, room: &mut usize) {
    // SAFETY: the slice outlives the calls, which copy it into a buffer with room for it.
    unsafe {
        if all.len() > *room || *room == 0 {
            *room = (all.len() * 2).clamp(1 << 16, i32::MAX as usize);
            // What is there stays on the graphics card, as to bring it again takes long. A browser
            // doesn't copy indices to a buffer of another kind.
            let aside = (target == glow::ARRAY_BUFFER && *filled > 0)
                .then(|| gl.create_buffer().ok())
                .flatten();
            let long = *filled as i32;
            if let Some(aside) = aside {
                gl.bind_buffer(glow::COPY_WRITE_BUFFER, Some(aside));
                gl.buffer_data_size(glow::COPY_WRITE_BUFFER, long, glow::STREAM_COPY);
                gl.copy_buffer_sub_data(target, glow::COPY_WRITE_BUFFER, 0, 0, long);
            }
            gl.buffer_data_size(target, *room as i32, glow::DYNAMIC_DRAW);
            match aside {
                Some(aside) => {
                    gl.copy_buffer_sub_data(glow::COPY_WRITE_BUFFER, target, 0, 0, long);
                    gl.bind_buffer(glow::COPY_WRITE_BUFFER, None);
                    gl.delete_buffer(aside);
                }
                None => *filled = 0,
            }
        }
        gl.buffer_sub_data_u8_slice(target, *filled as i32, &all[*filled..]);
        *filled = all.len();
    }
}

/// The triangles of a model that one sees through.
#[derive(Clone, Copy)]
struct Clear {
    first: u32,
    count: u32,
    /// Its surface is water, which one also sees from below.
    waves: bool,
}

/// Things for the graphics card, those of a model one after another.
struct Placed {
    instances: glow::Buffer,
    /// How many of each model.
    counts: Vec<usize>,
}

/// What the graphics card gets of a thing.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Numbers {
    /// Of a middle, a turn, a size and how dark it is.
    all: [f32; 11],
    bend: Bend,
}

impl Placed {
    /// Those of a model come one after the other.
    unsafe fn fill<'a>(
        &mut self,
        gl: &glow::Context,
        ranges: usize,
        things: impl Iterator<Item = (usize, &'a Loose)> + Clone,
    ) {
        self.counts.clear();
        self.counts.resize(ranges, 0);
        things.clone().for_each(|(m, _)| self.counts[m] += 1);
        let mut sum = 0;
        let starts = self.counts.iter().map(|count| {
            sum += count;
            sum - count
        });
        let mut next: Vec<usize> = starts.collect();
        if sum == 0 {
            return;
        }
        let mut numbers = vec![Numbers::zeroed(); sum];
        for (model, thing) in things {
            numbers[next[model]] = thing.numbers();
            next[model] += 1;
        }
        // SAFETY: the slice outlives the call, which copies it.
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.instances));
            let bytes = bytemuck::cast_slice(&numbers);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
        }
    }
}

impl Things {
    pub unsafe fn set_studio(
        &mut self,
        gl: &glow::Context,
        header: &str,
        enabled: bool,
    ) -> Result<(), String> {
        if enabled == self.use_studio {
            return Ok(());
        }
        if self.alternate.is_none() {
            let header = format!("{header}#define THINGS\n#define SHADOWS\n#define STUDIO\n");
            self.alternate = Some(unsafe {
                [
                    Program::new(gl, &header)?,
                    Program::new(gl, &format!("{header}#define CLEAR\n"))?,
                ]
            });
        }
        let [opaque, clear] = self.alternate.as_mut().unwrap();
        std::mem::swap(&mut self.program, opaque);
        std::mem::swap(&mut self.clear, clear);
        self.use_studio = enabled;
        Ok(())
    }

    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = Program::new(gl, &format!("{header}#define THINGS\n#define SHADOWS\n"))?;
            let casts = Program::new(gl, &format!("{header}#define THINGS\n#define CASTS\n"))?;
            let clear = "#define THINGS\n#define SHADOWS\n#define CLEAR\n";
            let clear = Program::new(gl, &format!("{header}{clear}"))?;
            let (array, vertices) = vertex_array(gl)?;
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            for i in 3..9 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_divisor(i, 1);
            }
            gl.bind_vertex_array(None);
            Ok(Self {
                grid: gl.create_buffer()?,
                grid_filled: 0,
                grid_room: 0,
                grid_style: 0.,
                alternate: None,
                use_studio: false,
                placed: Placed {
                    instances: gl.create_buffer()?,
                    counts: Vec::new(),
                },
                casting: Vec::new(),
                casting_placed: gl.create_buffer()?,
                simple: Vec::new(),
                simple_buffer: gl.create_buffer()?,
                simple_ranges: Vec::new(),
                program,
                casts,
                clear,
                clears: Vec::new(),
                clear_seen: Vec::new(),
                clear_still: Vec::new(),
                hidden: HashSet::new(),
                clear_placed: gl.create_buffer()?,
                models_in: Vec::new(),
                things_in: Vec::new(),
                still: Vec::new(),
                array,
                models: [vertices, indices],
                ranges: Vec::new(),
                filled: [0; 3],
                room: [0; 3],
            })
        }
    }

    pub unsafe fn upload(&mut self, gl: &glow::Context, library: Library) {
        self.grid_filled = 0;
        self.grid_style = 0.;
        (self.filled, self.room) = ([0; 3], [0; 3]);
        self.ranges.clear();
        self.clears.clear();
        self.models_in.clear();
        self.simple.clear();
        self.simple_ranges.clear();
        self.casting.clear();
        unsafe {
            self.leave(gl, 0);
            self.grow(gl, &library);
        }
    }

    pub unsafe fn set_grid(&mut self, gl: &glow::Context, levels: &[u8], first: usize) {
        assert_eq!(levels.len(), self.filled[0] / size_of::<Vertex>());
        assert!(first <= self.grid_filled && first <= levels.len());
        self.grid_filled = first;
        // SAFETY: the retained prefix is present and the new range covers
        // every vertex in this VAO, including unmarked studio props.
        unsafe {
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.grid));
            add(
                gl,
                glow::ARRAY_BUFFER,
                levels,
                &mut self.grid_filled,
                &mut self.grid_room,
            );
            gl.vertex_attrib_pointer_f32(9, 1, glow::UNSIGNED_BYTE, false, 1, 0);
            gl.enable_vertex_attrib_array(9);
            gl.bind_vertex_array(None);
        }
    }

    pub unsafe fn update_vertices(&self, gl: &glow::Context, first: usize, vertices: &[Vertex]) {
        let stride = size_of::<Vertex>();
        assert!(
            first <= self.filled[0] / stride && vertices.len() <= self.filled[0] / stride - first
        );
        let offset = i32::try_from(first * stride).expect("vertex offset");
        // SAFETY: the range is inside the uploaded vertex buffer, and GL copies the data.
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.models[0]));
            gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, offset, bytemuck::cast_slice(vertices));
        }
    }

    /// Re-contour a suffix without discarding the other models or their
    /// shadow forms. Only loose instances should reference the edited suffix.
    pub unsafe fn replace_tail(
        &mut self,
        gl: &glow::Context,
        library: &Library,
        first: usize,
        vertex: usize,
    ) {
        let start = library.ranges[first].0;
        assert_eq!(self.ranges[first].0, start);
        let simple = self.simple_ranges[first][0].0 as usize;
        assert!(vertex <= self.filled[0] / size_of::<Vertex>());
        self.filled = [
            vertex * size_of::<Vertex>(),
            start as usize * size_of::<u32>(),
            simple * size_of::<u32>(),
        ];
        self.grid_filled = self.grid_filled.min(vertex);
        self.simple.truncate(simple);
        self.simple_ranges.truncate(first);
        self.ranges.truncate(first);
        self.clears.truncate(first);
        self.models_in.truncate(first);
        // SAFETY: the retained prefix still occupies the start of each buffer.
        unsafe {
            self.append(gl, library, false);
        }
    }

    /// Takes over what a library has more than the last one, which must have begun the same. In
    /// each model, what is clear comes last.
    pub unsafe fn grow(&mut self, gl: &glow::Context, library: &Library) {
        unsafe {
            self.append(gl, library, true);
        }
    }

    unsafe fn append(&mut self, gl: &glow::Context, library: &Library, simplify: bool) {
        let all: [&[u8]; 2] = [
            bytemuck::cast_slice(&library.vertices),
            bytemuck::cast_slice(&library.indices),
        ];
        let targets = [glow::ARRAY_BUFFER, glow::ELEMENT_ARRAY_BUFFER];
        // SAFETY: the slices outlive the calls, which copy them into buffers with room for them.
        unsafe {
            gl.bind_vertex_array(Some(self.array));
            // Until the new levels arrive the extra attribute could be too short.
            if self.grid_filled != library.vertices.len() {
                gl.disable_vertex_attrib_array(9);
            }
            for i in 0..2 {
                gl.bind_buffer(targets[i], Some(self.models[i]));
                add(
                    gl,
                    targets[i],
                    all[i],
                    &mut self.filled[i],
                    &mut self.room[i],
                );
            }
            gl.bind_vertex_array(None);
        }
        let of = |&(first, count): &(u32, u32)| {
            let own = &library.indices[first as usize..][..count as usize];
            light::ball(own.iter().map(|i| library.vertices[*i as usize].position))
        };
        let more = &library.ranges[self.ranges.len()..];
        self.models_in.extend(more.iter().map(of));
        let had = self.simple.len();
        for &(first, count) in more {
            let own = &library.indices[first as usize..][..count as usize];
            let mark = |i: &u32| library.vertices[*i as usize].normal[3];
            let solid = own.partition_point(|i| mark(i) == 0) as u32;
            let ball = self.models_in[self.ranges.len()];
            let forms = if simplify {
                simple::forms(&library.vertices, &own[..solid as usize], ball)
            } else {
                Default::default()
            };
            self.simple_ranges.push(forms.map(|form| {
                let first = self.simple.len() as u32;
                self.simple.extend(&form);
                (first, form.len() as u32)
            }));
            self.ranges.push((first, solid));
            self.clears.push((solid < count).then(|| Clear {
                first: first + solid,
                count: count - solid,
                waves: mark(&own[solid as usize]) < 0,
            }));
        }
        if self.simple.len() > had {
            // SAFETY: the slice outlives the call, which copies it. No vertex array is bound that
            // could take the buffer for its own.
            unsafe {
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.simple_buffer));
                let bytes = bytemuck::cast_slice(&self.simple);
                let (filled, room) = (&mut self.filled[2], &mut self.room[2]);
                add(gl, glow::ELEMENT_ARRAY_BUFFER, bytes, filled, room);
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
            }
        }
    }

    /// How far around all of them reach, from the place that they are around.
    pub fn balls(&self) -> impl Iterator<Item = Ball> {
        self.things_in.iter().flatten().copied()
    }

    /// All of them, with what they throw shadows with. Those that are seen are given with
    /// [`Self::see`].
    pub fn place(&mut self, things: &[Loose]) {
        self.things_in.clear();
        let models = &self.models_in;
        self.things_in
            .extend(things.iter().map(|t| ball_of(models, t)));
        let all = things.iter().zip(&self.things_in);
        let all = all.filter_map(|(t, ball)| Some((t.casts, (*ball)?, t.numbers())));
        self.casting.clear();
        self.casting.extend(all);
    }

    /// Which of those placed are seen: not those outside of `planes`, given from the same place as
    /// the things. Their models may be others now, as finer ones.
    pub unsafe fn see(&mut self, gl: &glow::Context, things: &[Loose], planes: &[Vec4]) {
        let ranges = self.ranges.len();
        let planes: Vec<_> = planes
            .iter()
            .map(|p| (p.truncate(), p.w, p.truncate().length()))
            .collect();
        let seen = things.iter().zip(&self.things_in).filter(|(thing, ball)| {
            ball.is_some_and(|(at, reach)| {
                let inside =
                    |(normal, w, long): &(Vec3, f32, f32)| normal.dot(at) + w >= -reach * long;
                thing.model < ranges && planes.iter().all(inside)
            })
        });
        let seen: Vec<_> = seen.map(|(t, _)| (t.model, t)).collect();
        let clears = &self.clears;
        let own = seen.iter().filter(|(model, _)| clears[*model].is_some());
        self.clear_seen = own.map(|(_, t)| **t).collect();
        unsafe { self.placed.fill(gl, ranges, seen.into_iter()) }
    }

    /// Forgets all batches of those that stay but the first ones.
    pub unsafe fn leave(&mut self, gl: &glow::Context, batches: usize) {
        for batch in self.still.drain(batches.min(self.still.len())..) {
            for buffer in batch.placed {
                // SAFETY: nothing else has it.
                unsafe { gl.delete_buffer(buffer) };
            }
        }
        let groups = self.still.last().map_or(0, |b| b.first + b.count);
        self.hidden.retain(|group| *group < groups);
        self.clear_still.retain(|(group, _)| *group < groups);
    }

    /// Another batch that is drawn from now on, beside those that are there: groups of things, by
    /// where each ends. Their numbers go on after those of the last batch.
    pub unsafe fn stay(&mut self, gl: &glow::Context, things: &[Loose], ends: &[usize]) {
        let models = &self.models_in;
        let (still, orders) = Still::new(things, ends, |t| ball_of(models, t));
        let first = self.still.last().map_or(0, |b| b.first + b.count);
        let mut group = 0;
        for (i, thing) in things.iter().enumerate() {
            while ends.get(group).is_some_and(|end| i >= *end) {
                group += 1;
            }
            if self.clears.get(thing.model).is_some_and(Option::is_some) {
                self.clear_still.push((first + group, *thing));
            }
        }
        let placed = orders.map(|order| {
            let numbers = order.iter().map(|i| things[*i as usize].numbers());
            let numbers: Vec<_> = numbers.collect();
            // SAFETY: the slice outlives the call, which copies it.
            unsafe {
                let buffer = gl.create_buffer().ok()?;
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                let bytes = bytemuck::cast_slice(&numbers);
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                Some(buffer)
            }
        });
        // Without buffers the graphics card is gone, and nothing is drawn anyway.
        let [Some(seen), Some(casts)] = placed else {
            return;
        };
        self.still.push(Batch {
            still,
            placed: [seen, casts],
            first,
            count: ends.len(),
        });
    }

    /// Hides a group of those that stay, or shows it again.
    pub unsafe fn show(&mut self, gl: &glow::Context, group: usize, shows: bool) {
        if shows {
            self.hidden.remove(&group);
        } else {
            self.hidden.insert(group);
        }
        let after = self.still.partition_point(|b| b.first <= group);
        let Some(batch) = after.checked_sub(1).map(|i| &self.still[i]) else {
            return;
        };
        for (order, buffer) in batch.placed.iter().enumerate() {
            let one = |(thing, at): (&Loose, [u32; 2])| {
                // What has no size has no triangles to draw.
                let size = if shows { thing.size } else { [0.0; 3] };
                (at[order], Loose { size, ..*thing }.numbers())
            };
            let mut all: Vec<_> = batch.still.group(group - batch.first).map(one).collect();
            all.sort_unstable_by_key(|(at, _)| *at);
            // SAFETY: they are within what was uploaded there.
            unsafe {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(*buffer));
                for own in all.chunk_by(|a, b| a.0 + 1 == b.0) {
                    let numbers: Vec<_> = own.iter().map(|(_, n)| *n).collect();
                    let at = own[0].0 as usize * size_of::<Numbers>();
                    let bytes = bytemuck::cast_slice(&numbers);
                    gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, at as i32, bytes);
                }
            }
        }
    }

    /// Those that stay, in their batches.
    pub fn still(&self) -> impl Iterator<Item = &Still> {
        self.still
            .iter()
            .map(|b| &b.still)
            .filter(|s| !s.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.things_in.is_empty()
    }

    /// Draw those that are seen, around a place, in a root of a size. Gives the number of triangles.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: (f64, bool),
        around: Vec3,
        lit: &Lit,
    ) -> usize {
        let mut next = 0;
        let runs = self.placed.counts.iter().enumerate();
        let runs = runs.map(|(model, &count)| {
            next += count;
            let first = next - count;
            Run {
                model,
                first,
                count,
            }
        });
        let from = self.placed.instances;
        // SAFETY: the instance ranges lie within the uploaded data.
        unsafe { self.draw_runs(gl, matrix, Some(space), around, lit, from, runs) }
    }

    /// Draws what throws shadows into the picture of a light: all that is in it, as simply as its
    /// pixels allow.
    pub unsafe fn draw_casts(&self, gl: &glow::Context, ring: &Ring, around: Vec3, lit: &Lit) {
        let own = ring.matrix * Mat4::from_translation(around);
        let planes = light::casting_planes(own).map(|p| (p.truncate(), p.w, p.truncate().length()));
        // Each with its model and which form of it is enough: 0 for the model itself.
        let mut all: Vec<((usize, usize), &Numbers)> = Vec::new();
        for (model, (at, reach), numbers) in &self.casting {
            let inside = |(n, w, long): &(Vec3, f32, f32)| n.dot(*at) + w >= -reach * long;
            // What is so small covers no pixel.
            if *reach < 0.35 * ring.pixel || !planes.iter().all(inside) {
                continue;
            }
            let fits = |i: &usize| {
                simple::wide(*i) * reach <= 1.5 * ring.pixel && self.simple_ranges[*model][*i].1 > 0
            };
            let form = (0..simple::CELLS.len()).rev().find(fits);
            all.push(((*model, form.map_or(0, |i| i + 1)), numbers));
        }
        if all.is_empty() {
            return;
        }
        all.sort_by_key(|(of, _)| *of);
        let numbers: Vec<Numbers> = all.iter().map(|(_, n)| **n).collect();
        // SAFETY: the instance ranges lie within what is uploaded, which is copied, and the indices
        // within the buffers of the models.
        unsafe {
            self.casts.start(gl, ring.matrix, None, lit);
            let [x, y, z] = around.to_array();
            gl.uniform_4_f32(self.casts.placement.as_ref(), x, y, z, 1.0);
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.casting_placed));
            let bytes = bytemuck::cast_slice(&numbers);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
            // First the models themselves, and then all simpler forms, which have other indices.
            for simple in [false, true] {
                let mut next = 0;
                if simple {
                    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.simple_buffer));
                    // Where corners were moved, triangles can look the other way.
                    gl.disable(glow::CULL_FACE);
                } else {
                    gl.enable(glow::CULL_FACE);
                }
                for same in all.chunk_by(|a, b| a.0 == b.0) {
                    let first = next;
                    next += same.len();
                    let (model, form) = same[0].0;
                    if (form > 0) != simple {
                        continue;
                    }
                    let (from, count) = match form {
                        0 => self.ranges[model],
                        _ => self.simple_ranges[model][form - 1],
                    };
                    if count == 0 {
                        continue;
                    }
                    instances(gl, first);
                    gl.draw_elements_instanced(
                        glow::TRIANGLES,
                        count as i32,
                        glow::UNSIGNED_INT,
                        from as i32 * 4,
                        same.len() as i32,
                    );
                }
            }
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.models[1]));
            gl.enable(glow::CULL_FACE);
        }
    }

    /// The same of those that stay. `around` is their own place.
    pub unsafe fn draw_still(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: Option<(f64, bool)>,
        around: Vec3,
        lit: &Lit,
    ) -> usize {
        let own = matrix * Mat4::from_translation(around);
        let mut triangles = 0;
        for batch in &self.still {
            let runs = match space {
                Some(_) => batch.still.seen(own),
                None => batch.still.casts(own),
            };
            if runs.is_empty() {
                continue;
            }
            let from = batch.placed[usize::from(space.is_none())];
            let runs = runs.into_iter();
            // SAFETY: the runs are of what was uploaded there.
            triangles += unsafe { self.draw_runs(gl, matrix, space, around, lit, from, runs) };
        }
        triangles
    }

    /// Is there any water?
    pub fn has_waves(&self) -> bool {
        let still = self.clear_still.iter().map(|(_, t)| t);
        let waves = |t: &Loose| self.clears[t.model].is_some_and(|c| c.waves);
        self.clear_seen.iter().chain(still).any(waves)
    }

    /// Draws what is clear over all else, the farthest first. `around` has the places of the things,
    /// and of those that stay if these are shown.
    pub unsafe fn draw_clear(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: (f64, bool),
        (things, still): (Vec3, Option<Vec3>),
        lit: &Lit,
    ) -> usize {
        let planes = crate::draw::side_planes(matrix);
        let stay = still.map(|at| {
            let shown = self.clear_still.iter();
            let shown = shown.filter(|(group, _)| !self.hidden.contains(group));
            shown.map(move |(_, t)| (at, t))
        });
        let all = self.clear_seen.iter().map(|t| (things, t));
        let all = all.chain(stay.into_iter().flatten());
        let mut all: Vec<(f32, Loose)> = all
            .filter_map(|(from, thing)| {
                let (at, reach) = ball_of(&self.models_in, thing)?;
                let at = at + from;
                let inside =
                    |p: &Vec4| p.truncate().dot(at) + p.w >= -reach * p.truncate().length();
                let middle = (Vec3::from(thing.middle) + from).to_array();
                let own = Loose { middle, ..*thing };
                let seen = planes.iter().all(inside);
                seen.then(|| (at.distance_squared(lit.viewer), own))
            })
            .collect();
        if all.is_empty() {
            return 0;
        }
        all.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let numbers: Vec<Numbers> = all.iter().map(|(_, t)| t.numbers()).collect();
        let program = &self.clear;
        let mut triangles = 0;
        // SAFETY: the instance ranges lie within the uploaded data.
        unsafe {
            program.start(gl, matrix, Some(space), lit);
            gl.uniform_4_f32(program.placement.as_ref(), 0.0, 0.0, 0.0, 1.0);
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.clear_placed));
            let bytes = bytemuck::cast_slice(&numbers);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
            gl.enable(glow::BLEND);
            gl.depth_mask(false);
            let mut first = 0;
            for same in all.chunk_by(|a, b| a.1.model == b.1.model) {
                let Some(own) = self.clears[same[0].1.model] else {
                    continue;
                };
                if own.waves {
                    gl.disable(glow::CULL_FACE);
                } else {
                    gl.enable(glow::CULL_FACE);
                }
                instances(gl, first);
                // What is behind takes on its colour, and then comes what it shines back.
                for (adds, from, to) in
                    [(0, glow::ZERO, glow::SRC_COLOR), (1, glow::ONE, glow::ONE)]
                {
                    gl.uniform_1_i32(program.adds.as_ref(), adds);
                    if lit.effects.bloom && adds == 1 {
                        gl.blend_func_separate(from, to, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                    } else {
                        gl.blend_func_separate(from, to, glow::ZERO, glow::ONE);
                    }
                    gl.draw_elements_instanced(
                        glow::TRIANGLES,
                        own.count as i32,
                        glow::UNSIGNED_INT,
                        own.first as i32 * 4,
                        same.len() as i32,
                    );
                }
                first += same.len();
                triangles += 2 * same.len() * own.count as usize / 3;
            }
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            gl.enable(glow::CULL_FACE);
        }
        triangles
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_runs(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: Option<(f64, bool)>,
        around: Vec3,
        lit: &Lit,
        from: glow::Buffer,
        runs: impl Iterator<Item = Run>,
    ) -> usize {
        let program = match space {
            Some(_) => &self.program,
            None => &self.casts,
        };
        let mut triangles = 0;
        // SAFETY: the instance ranges lie within the uploaded data.
        unsafe {
            program.start(gl, matrix, space, lit);
            let grid = self.grid_filled == self.filled[0] / size_of::<Vertex>();
            gl.uniform_1_f32(
                program.edges.as_ref(),
                if grid { self.grid_style } else { 0. },
            );
            let [x, y, z] = around.to_array();
            gl.uniform_4_f32(program.placement.as_ref(), x, y, z, 1.0);
            gl.enable(glow::CULL_FACE);
            if space.is_some() {
                program.cap(gl, lit);
            }
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(from));
            for run in runs.filter(|r| r.count > 0) {
                let (first, count) = self.ranges[run.model];
                // All of it is clear.
                if count == 0 {
                    continue;
                }
                instances(gl, run.first);
                gl.draw_elements_instanced(
                    glow::TRIANGLES,
                    count as i32,
                    glow::UNSIGNED_INT,
                    first as i32 * 4,
                    run.count as i32,
                );
                triangles += run.count * count as usize / 3;
            }
            gl.enable(glow::CULL_FACE);
        }
        triangles
    }
}

/// Things are read from the buffer that is bound, from the `first` on.
unsafe fn instances(gl: &glow::Context, first: usize) {
    let stride = size_of::<Numbers>() as i32;
    let at = first as i32 * stride;
    // SAFETY: the numbers are laid out so.
    unsafe {
        gl.vertex_attrib_pointer_f32(3, 3, glow::FLOAT, false, stride, at);
        gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, stride, at + 12);
        gl.vertex_attrib_pointer_f32(5, 4, glow::FLOAT, false, stride, at + 28);
        for i in 0..3 {
            let own = at + 44 + i * 16;
            gl.vertex_attrib_pointer_i32(6 + i as u32, 4, glow::UNSIGNED_INT, stride, own);
        }
    }
}

/// How far around a thing it reaches. None if there is no such model.
fn ball_of(models: &[Ball], thing: &Loose) -> Option<Ball> {
    let &(middle, reach) = models.get(thing.model)?;
    let size = Vec3::from(thing.size);
    let at = Vec3::from(thing.middle) + Quat::from_array(thing.turn) * (middle * size);
    // What is finer may stand out a little.
    let reach = reach * 1.05 + thing.bend.reach();
    (thing.casts < models.len()).then_some((at, reach * size.abs().max_element()))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_faces_keep_the_occupied_leaf_depth_across_finer_neighbours() {
        use lohko::{Frame, Link, Octree, Symmetry, World};
        let mut tree = Octree::new(Symmetry::None);
        let mut fine = [Link::EMPTY; 8];
        // Mostly empty, with a different material right at the shared face.
        fine[0] = tree.plane([0.25, 0., 0.], [1., 0., 0.], 1);
        let mut cells = [Link::EMPTY; 8];
        cells[0] = tree.plane([0.75, 0., 0.], [1., 0., 0.], 0);
        cells[1] = tree.branch(fine);
        let world = World {
            frame: Frame::new(0, -2, [0; 3]).unwrap(),
            root: tree.branch(cells),
        };
        let mut lib = Library::default();
        let (_, cache) = lib.add_voxel_world(&tree, world, glam::DVec3::ZERO, 2, &[[1; 4], [2; 4]]);
        assert!(
            cache
                .grid_levels()
                .eq(std::iter::repeat_n(2, lib.vertices.len()))
        );
        assert!(cache.materials().all(|m| m == 0));
        // Six faces, with one split into four by the neighbouring branch.
        assert_eq!(lib.indices.len(), 9 * 6);
        for v in lib.vertices {
            assert_eq!(
                v.normal.iter().filter(|n| n.unsigned_abs() == 127).count(),
                1
            );
            assert!(v.position.iter().all(|x| (x * 4.).fract() == 0.));
            if v.normal[0] > 0 {
                assert_eq!(v.position[0], 0.5);
            }
        }
    }

    #[test]
    fn a_world_keeps_its_frame_and_distinct_metal_finishes() {
        use lohko::{Frame, Octree, Symmetry, World};
        let mut tree = Octree::new(Symmetry::None);
        let mut world = World::new(Frame::centred(1, -2).unwrap());
        let a = tree.solid(0);
        let b = tree.solid(1);
        assert!(world.fill(&mut tree, [-2, -1, 0], [0, 2, 1], a));
        assert!(world.fill(&mut tree, [0, -1, 0], [2, 2, 1], b));
        let palette = [[34, 56, 78, 11], [34, 56, 78, 90]];
        let mut lib = Library::default();
        for index in 0..2 {
            let first = lib.vertices.len();
            assert_eq!(
                lib.add_world(&tree, world, glam::DVec3::X, 3, &palette),
                index
            );
            let (start, count) = lib.ranges[index];
            let faces = &lib.indices[start as usize..][..count as usize];
            assert!(faces.iter().all(|i| (*i as usize) >= first));
            let vertices = &lib.vertices[first..];
            for colour in palette {
                assert!(vertices.iter().any(|v| v.color == colour));
            }
            assert!(vertices.iter().any(|v| v.position == [-1.5, -0.25, 0.]));
            assert!(vertices.iter().any(|v| v.position == [-0.5, 0.5, 0.25]));
        }
        assert!(Bend::twist([0.; 2], 0.1, 0.2, 0.).is_none());
        assert_eq!(Bend::twist([0.; 2], 0.1, 0.2, -0.5).reach(), 0.1);
        assert_eq!(Bend::twist([0.; 2], 0.1, 0.2, 3.).reach(), 0.4);
        assert_eq!(Bend::section(Vec3::X, 0.8).reach(), 0.);
        assert_eq!(Bend::display([0.; 2], [1.; 2]).reach(), 0.);
    }

    #[test]
    fn a_direction_fits_in_two_bytes() {
        // As the shader reads it.
        let read = |code: u16| {
            let [x, y] = [code & 255, code >> 8].map(|v| (f32::from(v) - 128.0) / 127.0);
            let mut way = Vec3::new(x, y, 1.0 - x.abs() - y.abs());
            let over = (-way.z).max(0.0);
            way.x += if way.x >= 0.0 { -over } else { over };
            way.y += if way.y >= 0.0 { -over } else { over };
            way.normalize()
        };
        assert_eq!(packed(Vec3::ZERO), 0);
        for i in (0..27).filter(|i| *i != 13) {
            let way = Vec3::new(
                (i % 3) as f32,
                (i / 3 % 3) as f32 * 0.4 + 0.6,
                (i / 9) as f32,
            );
            let way = (way - 1.0).normalize();
            assert!(read(packed(way)).dot(way) > 0.999, "{way}");
        }
    }

    #[test]
    fn all_corners_of_a_bend_are_kept() {
        let at = |i: usize| Vec3::new(i as f32, -(i as f32), 1.0) / 16.0;
        let from = std::array::from_fn(at);
        let bend = Bend::new((5, 3), std::array::from_fn(at), [Vec3::Y; 4], from);
        assert!((0..8).all(|i| bend.corner(i).distance(at(i)) < 0.01));
        assert!((0..4).all(|i| bend.tones()[i].distance(at(i)) < 0.01));
        assert!(!bend.is_none() && bend.reach() > 0.6 * 32.0);
        let none = [Vec3::ZERO; 4];
        assert!(Bend::new((5, 3), [Vec3::ZERO; 8], none, none).is_none());
    }
}
