//! The huge terrain as a source of chunks. The octree holds what is loaded.

use std::{collections::HashMap, rc::Rc};

use atom::Link;
pub use atom_render::stream::{Key, Sink, distance};
use atom_render::{
    chunk::{Mesher, Outside},
    mesh::{Mesh, Plant},
    stream::{Loaded, Source, Stream, address},
};
use glam::DVec3;

use crate::{
    landscape::Terrain,
    now_ms,
    params::{Param, Params},
    terrain::{
        CHUNK_CELLS, CHUNK_LEVELS, Column, Ground, METRE, METRE_LOD, SEA, WORLD_METRES, cell_size,
        metres,
    },
};

const CACHED_COLUMNS: usize = 1024;

pub struct World {
    pub land: Land,
    pub stream: Stream,
}

/// The generator, and what it made so far.
pub struct Land {
    pub terrain: Terrain,
    pub ground: Ground,
    root: Link,
    /// LOD of the smallest chunks.
    finest: u8,
    columns: HashMap<(u8, u32, u32), Rc<Column>>,
}

impl World {
    pub fn new(params: &Params) -> Self {
        Self {
            land: Land {
                terrain: Terrain::new(params),
                ground: Ground::default(),
                root: Link::EMPTY,
                finest: METRE_LOD + params.whole(Param::Subdivisions) as u8 - CHUNK_LEVELS,
                columns: HashMap::new(),
            },
            stream: Stream::new(WORLD_METRES),
        }
    }

    /// Take everything back from the sink, before dropping the world.
    pub fn clear(self, sink: &mut impl Sink) {
        self.stream.clear(sink);
    }

    /// Side of the smallest cells drawn, in metres.
    pub fn finest_drawn(&self) -> f64 {
        metres(self.stream.finest_drawn() + CHUNK_LEVELS)
    }

    /// As [`Stream::update`], for about `budget_ms`. An infinite budget completes the
    /// view.
    pub fn update(&mut self, eye: DVec3, detail: f64, budget_ms: f64, sink: &mut impl Sink) {
        let start = now_ms();
        let late = || now_ms() - start >= budget_ms;
        let late: Option<&dyn Fn() -> bool> = if budget_ms.is_finite() {
            Some(&late)
        } else {
            None
        };
        self.stream.update(&mut self.land, eye, detail, late, sink);
    }
}

impl Land {
    /// The whole world as a node of `ground.tree`, valid until the next update.
    pub fn root(&self) -> Link {
        self.root
    }

    fn column(&mut self, lod: u8, x: u32, z: u32) -> Rc<Column> {
        if self.columns.len() >= CACHED_COLUMNS {
            self.columns.clear();
        }
        let column = self.columns.entry((lod, x, z));
        column
            .or_insert_with(|| Rc::new(Column::new(&self.terrain, lod, x, z)))
            .clone()
    }
}

impl Source for Land {
    fn load(&mut self, key: Key, mesher: &mut Mesher) -> Loaded {
        let (lod, coord) = key;
        let column = self.column(lod, coord[0], coord[2]);
        let size = cell_size(lod);
        let bottom = coord[1] as i32 * size;
        // Anything else is buried or open air, and draws nothing.
        if !column.may_split(bottom, size) {
            return Loaded {
                mesh: None,
                finer: false,
            };
        }
        let node = column.build(&mut self.ground, bottom);
        self.root = self.ground.tree.set(self.root, &address(key), node);
        let mesh = chunk_mesh(mesher, &mut self.ground, node, &column, bottom);
        self.ground.sweep(&mut self.root);
        Loaded {
            mesh: Some(mesh),
            finer: lod < self.finest,
        }
    }

    fn merged(&mut self, key: Key) {
        let (tree, address) = (&mut self.ground.tree, address(key));
        let short = tree.truncate(tree.get(self.root, &address), CHUNK_LEVELS);
        self.root = tree.set(self.root, &address, short);
    }
}

fn chunk_mesh(
    mesher: &mut Mesher,
    ground: &mut Ground,
    node: Link,
    column: &Column,
    bottom: i32,
) -> Mesh {
    mesher.clear();
    mesher.put(&ground.tree, node, [0; 3], CHUNK_CELLS as i32);
    column.margin(ground, bottom, mesher);
    let shape = mesher.build(&ground.tree, &Seams::new(column, bottom));

    // Each plant belongs to the chunk that holds its foot.
    let [low, size] =
        [bottom - SEA, CHUNK_CELLS as i32 * column.step].map(|v| v as f32 / METRE as f32);
    let stands = |p: &&Plant| (low..low + size).contains(&p.instance.position[1]);
    let mut plants: Vec<Plant> = column.plants.iter().filter(stands).copied().collect();
    for plant in &mut plants {
        plant.instance.position[1] -= low;
    }
    Mesh {
        plants,
        ..shape.into()
    }
}

/// What a column knows about the surroundings of one of its chunks.
pub struct Seams<'a> {
    column: &'a Column,
    /// Height of the chunk's top.
    top: i32,
}

impl<'a> Seams<'a> {
    pub fn new(column: &'a Column, bottom: i32) -> Self {
        let top = bottom + CHUNK_CELLS as i32 * column.step;
        Self { column, top }
    }
}

impl Outside for Seams<'_> {
    fn color(&self, [x, z]: [i32; 2], material: u16) -> [u8; 3] {
        self.column.color(x, z, material)
    }

    fn lid(&self, [x, z]: [i32; 2]) -> bool {
        let buried = self.top + self.column.step * self.column.reach();
        // On steep ground it may be somewhat under the top at some corners.
        let under = self.top - 2 * self.column.step;
        self.column.has_surface(x, z, [under, buried])
    }

    fn walls(&self, [x, y, z]: [i32; 3]) -> i32 {
        let bottom = self.top + (y - CHUNK_CELLS as i32) * self.column.step;
        self.column.wall([x, z], bottom)
    }
}
