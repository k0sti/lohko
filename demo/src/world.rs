//! The huge terrain as a source of chunks. The octree holds what is loaded.

use std::{collections::HashMap, rc::Rc};

use atom::Link;
pub use atom_render::stream::{Key, Region, Sink, distance};
use atom_render::{
    chunk::{Mesher, Outside},
    mesh::{Mesh, Plant},
    stream::{Loaded, Source, Stream, Within, address, within},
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
    /// All that is shown, if not the whole world.
    region: Option<Region>,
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
                region: None,
                columns: HashMap::new(),
            },
            stream: Stream::new(WORLD_METRES),
        }
    }

    /// Take everything back from the sink, before dropping the world.
    pub fn clear(self, sink: &mut impl Sink) {
        self.stream.clear(sink);
    }

    /// Show only a cube of `2^levels` metres around a place, or all. It is made of chunks,
    /// so the cube moves by a quarter of its side, or by the smallest chunk.
    pub fn crop(&mut self, cube: Option<(DVec3, u8)>, sink: &mut impl Sink) {
        let region = cube.map(|(middle, levels)| {
            // Four chunks along the side, if there are such small ones.
            let whole = METRE_LOD - levels.min(METRE_LOD);
            let lod = (whole + 2).min(self.land.finest);
            let side = 1u32 << (lod - whole.min(lod));
            let size = metres(lod);
            let low = middle.to_array().map(|m| {
                let first = (m / size - side as f64 / 2.0).round();
                first.clamp(0.0, ((1u32 << lod) - side) as f64) as u32
            });
            Region { lod, low, side }
        });
        for key in self.stream.set_region(region, sink) {
            self.land.merged(key);
        }
        self.land.region = region;
    }

    /// Corner and side of what is shown, in metres.
    pub fn shown(&self) -> (DVec3, f64) {
        self.land.region.map_or((DVec3::ZERO, WORLD_METRES), |r| {
            let size = metres(r.lod);
            let low = DVec3::from_array(r.low.map(f64::from)) * size;
            (low, r.side as f64 * size)
        })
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
    /// LOD of the smallest chunks.
    pub fn finest(&self) -> u8 {
        self.finest
    }

    /// A chunk with its plants, whether it is shown or not. None if no surface is in it.
    pub fn near(&mut self, (lod, [x, y, z]): Key) -> Option<Mesh> {
        let column = self.column(lod, x, z);
        let size = cell_size(lod);
        let bottom = y as i32 * size;
        if !column.may_split(bottom, size) {
            return None;
        }
        let node = column.build(&mut self.ground, bottom);
        let mesher = &mut Mesher::default();
        let mesh = chunk_mesh(mesher, &mut self.ground, node, &column, bottom, (0, 0));
        self.ground.sweep(&mut self.root);
        Some(mesh)
    }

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
        let sides = match within(self.region.as_ref(), key) {
            Within::Inside(sides) if self.region.is_some() => sides,
            Within::Inside(_) => 0,
            // Only its parts are drawn.
            _ => {
                return Loaded {
                    mesh: None,
                    finer: true,
                };
            }
        };
        let column = self.column(lod, coord[0], coord[2]);
        let size = cell_size(lod);
        let bottom = coord[1] as i32 * size;
        // Anything else is buried or open air, and draws nothing unless it is cut.
        let surface = column.may_split(bottom, size);
        if !surface && sides == 0 {
            return Loaded {
                mesh: None,
                finer: false,
            };
        }
        let node = column.build(&mut self.ground, bottom);
        self.root = self.ground.tree.set(self.root, &address(key), node);
        let soil = self
            .region
            .map_or(0, |r| r.side as i32 * cell_size(r.lod) / 24);
        let mesh = chunk_mesh(
            mesher,
            &mut self.ground,
            node,
            &column,
            bottom,
            (sides, soil),
        );
        self.ground.sweep(&mut self.root);
        Loaded {
            mesh: Some(mesh),
            finer: surface && lod < self.finest,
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
    (sides, soil): (u8, i32),
) -> Mesh {
    mesher.clear();
    mesher.put(&ground.tree, node, [0; 3], CHUNK_CELLS as i32);
    column.margin(ground, bottom, mesher);
    if sides != 0 {
        mesher.cut(&mut ground.tree, sides, |cell| {
            column.layer(bottom, cell, soil)
        });
    }
    let seams = Seams {
        soil,
        ..Seams::new(column, bottom)
    };
    let shape = mesher.build(&ground.tree, &seams);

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
    /// Of the layers in a cut through the ground, if there are any.
    soil: i32,
}

impl<'a> Seams<'a> {
    pub fn new(column: &'a Column, bottom: i32) -> Self {
        let top = bottom + CHUNK_CELLS as i32 * column.step;
        Self {
            column,
            top,
            soil: 0,
        }
    }
}

impl Outside for Seams<'_> {
    fn color(&self, cell: [i32; 3], material: u16) -> [u8; 3] {
        let bottom = self.top - CHUNK_CELLS as i32 * self.column.step;
        self.column.color_at(bottom, cell, material, self.soil)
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
