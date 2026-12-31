//! The huge terrain as a source of chunks. The octree can also keep the loaded chunks for inspection.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use glam::DVec3;
use lohko::Link;
pub use lohko_render::stream::{Key, Region, Sink, distance};
use lohko_render::{
    chunk::{Light, Mesher, Outside},
    mesh::{Mesh, Plant},
    stream::{Loaded, Source, Stream, Within, address, within},
};

use crate::{
    changes::{Changes, Read},
    city::{Builder, City},
    inlay::Inlay,
    landscape::{Clearing, Terrain},
    materials::{self, GLASS, LEAVES, Softness, WOOD},
    nature::{Sheets, Square},
    now_ms,
    params::{Param, Params},
    plants::{
        self,
        cells::{Forest, Wood},
        circle,
        models::Forms,
    },
    terrain::{
        CHUNK_CELLS, CHUNK_LEVELS, Column, Ground, METRE, METRE_LOD, SEA, SEA_METRES, WORLD_METRES,
        With, cell_size, metres,
    },
};

// Allow a scan of a 20 by 20 area at several heights without regenerating each column.
// A renderer also visits all the coarser levels.
const NEAR_COLUMNS: usize = 512;
const CACHED_COLUMNS: usize = 1024;
type Columns = HashMap<(u8, u32, u32), (Rc<Column>, u64)>;

pub struct World {
    pub land: Land,
    pub stream: Stream,
}

/// Consecutive samples of a box usually fall in the same chunk.
struct Sample {
    chunk: [u32; 3],
    column: Rc<Column>,
    wood: Option<Rc<Wood>>,
}

/// The generator, and what it made so far.
pub struct Land {
    pub terrain: Terrain,
    /// Choose soft light and rounding before loading chunks. Walking never uses it.
    pub soft: bool,
    pub hard_trees: bool,
    pub ground: Ground,
    root: Link,
    keep_root: bool,
    /// The trees, if there are any.
    forest: Option<Forest>,
    /// The blocks of cities.
    builder: Builder,
    /// LOD of the smallest chunks.
    finest: u8,
    /// All that is shown, if not the whole world.
    region: Option<Region>,
    /// The ground of columns and beds.
    sheets: Sheets,
    used: u64,
    columns: Columns,
    /// Those with water, without it.
    beds: Columns,
    /// What grows in chunks that were asked for a cell.
    woods: HashMap<Key, Option<Rc<Wood>>>,
    sample: Option<Sample>,
}

impl World {
    /// Bare ground.
    pub fn new(params: &Params) -> Self {
        Self::grown(params, None)
    }

    /// With trees grown from these forms, if any.
    pub fn grown(params: &Params, forms: Option<&Forms>) -> Self {
        Self {
            land: Land::new(params, forms),
            stream: Stream::new(WORLD_METRES),
        }
    }

    /// The same with something set into it.
    pub fn inlaid(params: &Params, forms: Option<&Forms>, inlay: Arc<dyn Inlay>) -> Self {
        assert!(!params.is_deep(), "there may be no overhangs");
        let mut world = Self::grown(params, forms);
        world.land.terrain.inlay = Some(inlay);
        world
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
        let late = |_| now_ms() - start >= budget_ms;
        let late: Option<&dyn Fn(bool) -> bool> = if budget_ms.is_finite() {
            Some(&late)
        } else {
            None
        };
        self.stream
            .update(&mut self.land, eye, detail, None, late, sink);
    }
}

impl Land {
    /// With trees grown from these forms, if any.
    pub fn new(params: &Params, forms: Option<&Forms>) -> Self {
        Self {
            terrain: Terrain::new(params),
            soft: true,
            hard_trees: false,
            ground: Ground::default(),
            root: Link::EMPTY,
            keep_root: true,
            forest: forms.map(Forest::new),
            builder: Builder::default(),
            finest: METRE_LOD + params.whole(Param::Subdivisions) as u8 - CHUNK_LEVELS,
            region: None,
            sheets: Sheets::new(NEAR_COLUMNS),
            used: 0,
            columns: HashMap::new(),
            beds: HashMap::new(),
            woods: HashMap::new(),
            sample: None,
        }
    }

    /// Build chunks for meshing only. Leave the root empty so the next sweep
    /// can reclaim the nodes used to make the meshes.
    pub fn for_meshes(mut self) -> Self {
        self.keep_root = false;
        self.root = Link::EMPTY;
        self
    }

    /// The same with regions where no trees or buildings are.
    pub fn cleared(mut self, clearings: Vec<Clearing>) -> Self {
        self.terrain.clearings = clearings;
        self
    }

    /// The same with cities at places of one's own.
    pub fn settled(mut self, towns: Vec<City>) -> Self {
        self.terrain.towns.extend(towns);
        self
    }

    /// What fills the smallest cell at a place, in finest cells, as the seed gave it. Water
    /// fills nothing.
    pub fn holds(&mut self, at: [i32; 3]) -> Option<u16> {
        let size = cell_size(self.finest);
        if at.iter().any(|v| !(0..cell_size(0)).contains(v)) {
            return None;
        }
        let chunk = at.map(|v| (v / size) as u32);
        let [x, y, z] = chunk;
        let bottom = y as i32 * size;
        if self.sample.as_ref().is_none_or(|s| s.chunk != chunk) {
            let column = self.bed(self.finest, x, z);
            if !column.may_split(bottom, size, With::default()) && bottom > column.range().1 {
                return None;
            }
            if self.woods.len() >= self.sheets.most {
                self.woods.clear();
            }
            let wood = self
                .woods
                .entry((self.finest, chunk))
                .or_insert_with(|| column.wood(bottom, true).map(Rc::new));
            self.sample = Some(Sample {
                chunk,
                column,
                wood: wood.clone(),
            });
        }
        let sample = self.sample.as_ref()?;
        let cell = at.map(|v| v % size / sample.column.step);
        sample.column.holds(bottom, cell, sample.wood.as_deref())
    }

    /// Material on the seed's surface at a contact in metres from the corner.
    /// A slope can cross a cell whose centre is in the air, where `holds`
    /// returns nothing. Never infer the surface over a cut or a replacement.
    pub fn surface_material(&mut self, at: DVec3, changes: &dyn Changes) -> Option<u16> {
        let cell = (at * f64::from(METRE)).floor().as_ivec3().to_array();
        if cell.iter().any(|v| !(0..cell_size(0)).contains(v)) {
            return None;
        }
        let size = cell_size(self.finest);
        let [x, _, z] = cell.map(|v| (v / size) as u32);
        let column = self.bed(self.finest, x, z);
        let step = column.step;
        if changes.at(cell.map(|v| v - v % step), step).is_some() {
            return None;
        }
        let [i, _, j] = cell.map(|v| v % size / step);
        let y = cell[1];
        column
            .has_surface(i, j, [y - step, y + step + 1])
            .then(|| column.ground(i, j).0)
    }

    /// LOD of the smallest chunks.
    pub fn finest(&self) -> u8 {
        self.finest
    }

    /// What stops things in a chunk, whether it is shown or not: no leaves, and the sea
    /// floor instead of water unless that is hard. None if no surface is in it.
    pub fn near(
        &mut self,
        (lod, [x, y, z]): Key,
        hard_water: bool,
        changes: Option<&dyn Changes>,
    ) -> Option<Mesh> {
        let mut column = self.column(lod, x, z);
        if !hard_water && column.has_water() {
            column = self.bed(lod, x, z);
        }
        let size = cell_size(lod);
        let bottom = y as i32 * size;
        if !column.may_split(bottom, size, changed(changes)) {
            return None;
        }
        // One walks through leaves.
        let wood = column.wood(bottom, false);
        let read = changes.and_then(|c| Read::new(c, column.place(bottom, [0; 3]), column.step));
        let with = With {
            wood: wood.as_ref(),
            changes: read.as_ref().map(|r| r as &dyn Changes),
        };
        let node = column.build(&mut self.ground, bottom, with);
        let mesher = &mut Mesher::default();
        let ground = &mut self.ground;
        let mesh = chunk_mesh(
            mesher,
            ground,
            node,
            (&column, with, changes),
            bottom,
            (0, 0, false, false, false),
        );
        self.ground.sweep(&mut self.root);
        Some(mesh)
    }

    /// The nearest place, more or less, with room for someone to stand on the ground.
    pub fn clearing(&mut self, place: [f64; 2]) -> [f64; 2] {
        let mut at = place;
        for i in 1..700 {
            if !self.wooded(at) {
                return at;
            }
            // Around it in growing circles, which grow faster when it is in a large building.
            let far = (i as f32).sqrt() * (i as f32 / 200.0).max(1.0);
            let out = circle(0.618 * i as f32) * far;
            at = [place[0] + out.x as f64, place[1] + out.y as f64];
        }
        place
    }

    /// Does a tree, boulder or building take the room of someone who stands there?
    fn wooded(&mut self, [x, z]: [f64; 2]) -> bool {
        if self.terrain.city(x, z).is_some() {
            let floor = self.terrain.height(x, z, 1.0);
            let around = [[0.0, 0.0], [-0.5, 0.0], [0.5, 0.0], [0.0, -0.5], [0.0, 0.5]];
            let full = |by: &[f64; 2]| {
                let at = [x + by[0], floor + 1.0, z + by[1]];
                self.holds(at.map(|v| (v * METRE as f64) as i32)).is_some()
            };
            if around.iter().any(full) {
                return true;
            }
        }
        let Some(forest) = &mut self.forest else {
            return false;
        };
        let floor = self.terrain.floor(x, WORLD_METRES, z);
        let step = METRE / 4;
        let low = [x - 1.0, floor, z - 1.0].map(|v| (v * METRE as f64) as i32);
        let trees = forest.near(
            &self.terrain,
            self.finest + CHUNK_LEVELS,
            [low[0], low[2]],
            2 * METRE,
        );
        let wood = Wood::new(&trees, low, step, false);
        let mut cells = (0..8 * 8 * 8).map(|n| [n % 8, n / 8 % 8, n / 64]);
        wood.is_some_and(|w| cells.any(|c| w.at(c).is_some()))
    }

    /// The whole world as a node of `ground.tree`, valid until the next update.
    pub fn root(&self) -> Link {
        self.root
    }

    fn column(&mut self, lod: u8, x: u32, z: u32) -> Rc<Column> {
        self.cached(lod, x, z, true)
    }

    /// The same column without its water.
    fn bed(&mut self, lod: u8, x: u32, z: u32) -> Rc<Column> {
        self.cached(lod, x, z, false)
    }

    fn cached(&mut self, lod: u8, x: u32, z: u32, wet: bool) -> Rc<Column> {
        let columns = if wet {
            &mut self.columns
        } else {
            &mut self.beds
        };
        let key = (lod, x, z);
        self.used += 1;
        if let Some((column, used)) = columns.get_mut(&key) {
            *used = self.used;
            return column.clone();
        }
        // Keep the most recently used three quarters, including where people stand still.
        if columns.len() >= self.sheets.most {
            let mut ages: Vec<_> = columns.values().map(|(_, used)| *used).collect();
            let (_, cutoff, _) = ages.select_nth_unstable(columns.len() / 4);
            columns.retain(|_, (_, used)| *used >= *cutoff);
        }
        let square = Square { lod, at: [x, z] };
        let sheet = self.sheets.get(&self.terrain, square);
        let column = grown(
            Column::of(&self.terrain, square, sheet, wet),
            &mut self.forest,
            &mut self.builder,
            &self.terrain,
            lod,
        );
        columns.insert(key, (column.clone(), self.used));
        column
    }

    /// Height of the water's surface over a place in it, both in metres.
    pub fn water(&mut self, place: DVec3) -> Option<f64> {
        let [top, low] = self.water_at([place.x, place.z])?;
        (low..top).contains(&place.y).then_some(top)
    }

    /// How high the water is at a place seen from above, and down to where it is water, in metres. The
    /// sea has no lower end. Lakes and rivers go on a little under their bed, for whoever digs there.
    pub fn water_at(&mut self, place: [f64; 2]) -> Option<[f64; 2]> {
        const DUG: f64 = 2.0;
        if !place.iter().all(|v| (0.0..WORLD_METRES).contains(v)) {
            return None;
        }
        let at = place.map(|v| (v * METRE as f64) as i32);
        let [x, z] = at.map(|v| (v / cell_size(self.finest)) as u32);
        // A passing ear asks about water even high above dry land. On a cache miss the
        // four corners can rule out both the sea and fresh water without growing a column.
        if !self.columns.contains_key(&(self.finest, x, z)) && self.dry(at) {
            return None;
        }
        let column = self.column(self.finest, x, z);
        if column.is_water(at) {
            return Some([SEA_METRES, f64::NEG_INFINITY]);
        }
        let [top, bed] = column.fresh_over(at)?;
        Some([SEA_METRES + top, SEA_METRES + bed - DUG])
    }

    fn dry(&self, at: [i32; 2]) -> bool {
        let step = cell_size(self.finest + CHUNK_LEVELS);
        let spacing = f64::from(step) / f64::from(METRE);
        // As in Terrain::sheet_near, profiles get their climate another way.
        let land = &self.terrain;
        if land.params().is_deep() || land.bulges(spacing) || land.inlay.is_some() {
            return false;
        }
        let [x, z] = at.map(|v| f64::from(v / step) * spacing);
        [x, x + spacing].into_iter().all(|x| {
            [z, z + spacing].into_iter().all(|z| {
                let (_, c) = land.ground(x, z, spacing);
                c.above > 0.0
                    && c.fresh.is_none()
                    && !matches!(c.cover, crate::city::Cover::Real(_))
            })
        })
    }
}

fn grown(
    mut column: Column,
    forest: &mut Option<Forest>,
    builder: &mut Builder,
    terrain: &Terrain,
    lod: u8,
) -> Rc<Column> {
    if let Some(forest) = forest {
        column.grow(forest, terrain, lod);
    }
    column.settle(builder, forest.as_mut(), terrain, lod);
    Rc::new(column)
}

fn changed(changes: Option<&dyn Changes>) -> With<'_> {
    With {
        wood: None,
        changes,
    }
}

/// Land with what was changed about it, as a source of chunks.
pub struct Changed<'a> {
    pub land: &'a mut Land,
    pub changes: &'a dyn Changes,
}

impl Source for Changed<'_> {
    fn load(&mut self, key: Key, mesher: &mut Mesher) -> Loaded {
        self.land.load_with(key, mesher, Some(self.changes))
    }

    fn merged(&mut self, key: Key) {
        self.land.merged(key);
    }
}

impl Source for Land {
    fn load(&mut self, key: Key, mesher: &mut Mesher) -> Loaded {
        self.load_with(key, mesher, None)
    }

    fn merged(&mut self, key: Key) {
        if !self.keep_root {
            return;
        }
        let (tree, address) = (&mut self.ground.tree, address(key));
        let short = tree.truncate(tree.get(self.root, &address), CHUNK_LEVELS);
        self.root = tree.set(self.root, &address, short);
    }
}

impl Land {
    fn load_with(
        &mut self,
        key: Key,
        mesher: &mut Mesher,
        changes: Option<&dyn Changes>,
    ) -> Loaded {
        self.sheets.most = CACHED_COLUMNS;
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
        // Asked once for all of it, with what is beside it: most chunks have nothing changed, and
        // then none of their cells has to ask.
        let more = 4 * column.step;
        let low = column.place(bottom, [0; 3]).map(|v| v - more);
        let changes = changes.filter(|c| c.meets(low, size + 2 * more));
        // One sees through the water to the ground under it, unless the world is cut open.
        let bed = (self.region.is_none() && column.has_water())
            .then(|| self.bed(lod, coord[0], coord[2]));
        let seas = bed
            .as_ref()
            .map_or(Vec::new(), |bed| column.seas(bed, bottom, changed(changes)));
        let mut seas = seas;
        if self.region.is_none() {
            seas.extend(column.fresh(bottom, changed(changes)));
        }
        let column = bed.unwrap_or(column);
        // Anything else is buried or open air, and draws nothing unless it is cut.
        let surface = column.may_split(bottom, size, changed(changes));
        // Nobody sees the ground through so much water, unless they dive.
        let dark = bottom + size <= SEA - CLEAR_WATER && lod + 2 < self.finest;
        if (!surface || dark) && sides == 0 {
            if !seas.is_empty() {
                let mesh = Mesh {
                    seas: seas.len(),
                    patches: seas,
                    ..Mesh::default()
                };
                return Loaded {
                    mesh: Some(mesh),
                    finer: surface && lod < self.finest,
                };
            }
            if surface {
                return Loaded {
                    mesh: None,
                    finer: lod < self.finest,
                };
            }
            return Loaded {
                mesh: None,
                finer: false,
            };
        }
        let wood = column.wood(bottom, true);
        let read = changes.and_then(|c| Read::new(c, column.place(bottom, [0; 3]), column.step));
        let with = With {
            wood: wood.as_ref(),
            changes: read.as_ref().map(|r| r as &dyn Changes),
        };
        let node = column.build(&mut self.ground, bottom, with);
        if self.keep_root {
            self.root = self.ground.tree.set(self.root, &address(key), node);
        }
        let soil = self
            .region
            .map_or(0, |r| r.side as i32 * cell_size(r.lod) / 24);
        let mut mesh = crate::timing::time(crate::timing::Part::Mesh, || {
            chunk_mesh(
                mesher,
                &mut self.ground,
                node,
                (&column, with, changes),
                bottom,
                (sides, soil, true, self.soft, self.hard_trees),
            )
        });
        mesh.seas += seas.len();
        mesh.patches.extend(seas);
        self.ground.sweep(&mut self.root);
        Loaded {
            mesh: Some(mesh),
            finer: surface && lod < self.finest,
        }
    }
}

/// Through so much water one sees next to nothing, in finest cells.
const CLEAR_WATER: i32 = 14 * METRE;

fn chunk_mesh(
    mesher: &mut Mesher,
    ground: &mut Ground,
    node: Link,
    (column, with, changes): (&Column, With, Option<&dyn Changes>),
    bottom: i32,
    (sides, soil, drawing, soft, hard_trees): (u8, i32, bool, bool, bool),
) -> Mesh {
    mesher.clear();
    mesher.put(&ground.tree, node, [0; 3], CHUNK_CELLS as i32);
    let wood = with.wood;
    column.margin(ground, bottom, with, mesher);
    if sides != 0 {
        mesher.cut(&mut ground.tree, sides, |cell| {
            match wood.and_then(|w| w.at(cell)) {
                Some((_, material)) if !column.is_ground(bottom, cell) => material,
                _ => column.layer(bottom, cell, soil),
            }
        });
    }
    let seams = Seams {
        drawing,
        hard_trees,
        soft: soft && column.step <= 2 * METRE,
        soil,
        with,
        ..Seams::new(column, bottom)
    };
    let shape = mesher.build(&ground.tree, &seams);

    // Each plant belongs to the chunk that holds its foot.
    let [low, size] =
        [bottom - SEA, CHUNK_CELLS as i32 * column.step].map(|v| v as f32 / METRE as f32);
    let stands = |p: &&Plant| {
        !plants::who(p.model).0.is_ground() && (low..low + size).contains(&p.instance.position[1])
    };
    // Nothing grows where the ground was changed.
    let [left, back] = column.corner();
    let left_alone = |p: &&Plant| {
        let foot = p
            .instance
            .position
            .map(|v| (v * METRE as f32).floor() as i32);
        let foot = [left + foot[0], SEA + foot[1], back + foot[2]];
        let near = foot.map(|v| v - column.step);
        changes.is_none_or(|c| !c.meets(near, 2 * column.step))
    };
    let plants = column.plants.iter().filter(stands).filter(left_alone);
    let mut plants: Vec<Plant> = plants.copied().collect();
    for plant in &mut plants {
        plant.instance.position[1] -= low;
    }
    Mesh {
        plants,
        chimneys: if drawing && size <= 32.0 {
            column.chimneys(bottom, changes)
        } else {
            Vec::new()
        },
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
    drawing: bool,
    soft: bool,
    hard_trees: bool,
    with: With<'a>,
}

impl<'a> Seams<'a> {
    pub fn new(column: &'a Column, bottom: i32) -> Self {
        let top = bottom + CHUNK_CELLS as i32 * column.step;
        Self {
            column,
            top,
            soil: 0,
            drawing: true,
            hard_trees: false,
            soft: column.step <= 2 * METRE,
            with: With::default(),
        }
    }
}

impl Outside for Seams<'_> {
    fn color(&self, cell: [i32; 3], material: u16) -> [u8; 3] {
        // What stands there has its own colour, whatever it is made of.
        let own = |w: &&Wood| w.at(cell).is_some_and(|c| c.1 == material);
        let color = if let Some(wood) = self.with.wood.filter(own) {
            wood.color(cell)
        } else {
            let bottom = self.top - CHUNK_CELLS as i32 * self.column.step;
            self.column.color_at(bottom, cell, material, self.soil)
        };
        if self.drawing {
            crate::materials::paint(color, material)
        } else {
            color
        }
    }

    fn fixed(&self, cell: [i32; 3]) -> bool {
        use crate::changes::Change;
        self.with.changes.is_some_and(|changes| {
            let bottom = self.top - CHUNK_CELLS as i32 * self.column.step;
            matches!(
                changes.at(self.column.place(bottom, cell), self.column.step),
                Some(Change::Taken | Change::Of(WOOD))
            )
        })
    }

    fn max_move(&self) -> f32 {
        // Leave half a grid step on each axis for packing the new position.
        let error = 0.5 * 3f32.sqrt() / lohko_render::patch::STEPS as f32;
        0.05 * METRE as f32 / self.column.step as f32 - error
    }

    fn round(&self, cell: [i32; 3], material: u16) -> f32 {
        match materials::softness(material) {
            Softness::Round(by) if self.soft => {
                if material == WOOD
                    && (self.hard_trees || !self.with.wood.is_some_and(|w| w.tree_wood(cell)))
                {
                    return 0.;
                }
                by
            }
            _ => 0.,
        }
    }

    fn light(&self, cell: [i32; 3], material: u16) -> Light {
        if !self.soft
            || (self.hard_trees && matches!(material, WOOD | LEAVES))
            || materials::softness(material) == Softness::Flat
        {
            return Light::Flat;
        }
        // A placed piece may have the same material as the tree it replaced.
        if material == WOOD {
            let grown = self.with.wood.and_then(|w| w.at(cell));
            if self.fixed(cell) || !matches!(grown, Some((_, WOOD))) {
                return Light::Flat;
            }
        }
        if material == LEAVES
            && let Some(middle) = self.with.wood.and_then(|w| w.crown(cell))
        {
            return Light::Crown(middle);
        }
        Light::Smooth
    }

    fn leaf(&self, material: u16) -> bool {
        self.drawing && material == LEAVES && self.column.step <= 2 * METRE
    }

    fn opacity(&self, material: u16, color: [u8; 3]) -> Option<u8> {
        use crate::city::{CLEAR, LIT};
        // Walking uses Mesh::surface, which excludes transparent patches.
        if !self.drawing {
            return None;
        }
        match (material, color) {
            (GLASS, CLEAR) => Some(52),
            (GLASS, LIT) => Some(108),
            _ => None,
        }
    }

    fn waves(&self, material: u16) -> bool {
        self.column.shows_water(material)
    }

    fn lid(&self, [x, z]: [i32; 2]) -> bool {
        let buried = self.top + self.column.step * self.column.reach();
        // On steep ground it may be somewhat under the top at some corners.
        let under = self.top - 2 * self.column.step;
        self.column.has_surface(x, z, [under, buried])
    }

    fn walls(&self, [x, y, z]: [i32; 3]) -> i32 {
        // Nothing hangs from a crown.
        if self.with.wood.is_some_and(|w| w.at([x, y, z]).is_some()) {
            return 1;
        }
        // Nor from a bridge.
        let bottom = self.top - CHUNK_CELLS as i32 * self.column.step;
        let inlaid = self.column.is_inlaid(bottom, [x, y, z], 1);
        if inlaid || self.column.is_touched(bottom, [x, y, z], 1, self.with) {
            return 1;
        }
        let bottom = bottom + y * self.column.step;
        self.column.wall([x, z], bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_lookup_stays_at_the_skin_and_respects_edits() {
        use crate::changes::Change;
        struct Edited(bool);
        impl Changes for Edited {
            fn meets(&self, _: [i32; 3], _: i32) -> bool {
                self.0
            }
            fn at(&self, _: [i32; 3], _: i32) -> Option<Change> {
                self.0.then_some(Change::Air)
            }
        }
        let mut land = Land::new(&Params::default(), None);
        let lod = land.finest();
        let [x, z] = crate::landscape::START.map(|a| (a / metres(lod)) as u32);
        let bed = land.bed(lod, x, z);
        let at = DVec3::new(
            f64::from(x) * metres(lod),
            f64::from(bed.surface(0, 0)) / f64::from(METRE),
            f64::from(z) * metres(lod),
        );
        assert_eq!(
            land.surface_material(at, &Edited(false)),
            Some(bed.ground(0, 0).0)
        );
        assert_eq!(land.surface_material(at, &Edited(true)), None);
        assert_eq!(
            land.surface_material(at - 10.0 * DVec3::Y, &Edited(false)),
            None
        );
    }

    #[test]
    fn a_column_and_its_bed_share_their_ground() {
        for vertical in [0.0, 1.0] {
            let mut params = Params::default();
            params.set(Param::Vertical, vertical);
            let mut land = Land::new(&params, None);
            let (lod, x, z) = (17, 65_700, 65_700);
            let [column, bed] = [land.column(lod, x, z), land.bed(lod, x, z)];
            assert!(Rc::ptr_eq(column.sheet(), bed.sheet()));
        }
    }

    #[test]
    fn water_on_the_way_matches_full_columns() {
        let mut passing = Land::new(&Params::default(), None);
        let mut full = Land::new(&Params::default(), None);
        let lod = full.finest();
        let [x, z] = crate::landscape::START;
        for i in 0..32 {
            let at = [x + f64::from(i) * 32.0, z + 0.37];
            let [a, b] = at.map(|v| (v / metres(lod)) as u32);
            full.column(lod, a, b);
            assert_eq!(passing.water_at(at), full.water_at(at));
        }
        assert!(passing.columns.len() < full.columns.len());

        let mut params = Params::default();
        params.set(Param::Seed, 6.0);
        let mut coast = Land::new(&params, None);
        assert_eq!(
            coast.water_at([2_055_100.0, 2_300_616.0]),
            Some([SEA_METRES, f64::NEG_INFINITY])
        );
    }

    #[test]
    fn travelling_keeps_busy_columns_and_releases_old_ones() {
        let mut land = Land::new(&Params::default(), None);
        let lod = land.finest();
        let home = land.column(lod, 0, 0);
        let left = Rc::downgrade(&land.column(lod, 1, 0));
        for x in 2..=NEAR_COLUMNS as u32 {
            assert!(Rc::ptr_eq(&home, &land.column(lod, 0, 0)));
            land.column(lod, x, 0);
        }
        assert!(left.upgrade().is_none());
        assert!(Rc::ptr_eq(&home, &land.column(lod, 0, 0)));
        assert!(land.columns.len() <= NEAR_COLUMNS);
    }

    #[test]
    fn meshing_without_a_root_gives_the_same_surface() {
        let params = Params::default();
        let mut kept = Land::new(&params, None);
        let mut scratch = Land::new(&params, None).for_meshes();
        let lod = kept.finest();
        let [x, z] = crate::landscape::START;
        let y = kept.terrain.ground(x, z, metres(lod + CHUNK_LEVELS)).0;
        let key = (lod, [x, y, z].map(|v| (v / metres(lod)) as u32));
        let mut mesher = Mesher::default();
        let mesh = kept.load(key, &mut mesher).mesh.unwrap();
        assert_ne!(kept.root(), Link::EMPTY);
        let other = scratch.load(key, &mut mesher).mesh.unwrap();
        assert_eq!(mesh.checksum(), other.checksum());
        assert_eq!(scratch.root(), Link::EMPTY);
        scratch.merged(key);
        assert_eq!(scratch.root(), Link::EMPTY);
    }

    #[test]
    fn the_finish_never_moves_the_floor() {
        let mut land = Land::new(&Params::default(), None);
        let lod = land.finest();
        let [x, z] = crate::landscape::START;
        let y = land.terrain.ground(x, z, metres(lod + CHUNK_LEVELS)).0;
        let key = (lod, [x, y, z].map(|v| (v / metres(lod)) as u32));
        let floor = land.near(key, false, None).unwrap();
        for soft in [true, false] {
            land.soft = soft;
            let other = land.near(key, false, None).unwrap();
            assert!(other.normals.is_empty());
            assert_eq!(floor.patches, other.patches);
        }
    }

    #[test]
    fn all_water_has_a_surface_over_its_ground() {
        // A pool in the shared world of lohko-games, which was levelled to the height of the sea.
        let mut params = Params::default();
        params.set(Param::Seed, 6.0);
        let mut land = Land::new(&params, None);
        let mut mesher = Mesher::default();
        let mut some = 0;
        for lod in land.finest() - 6..=land.finest() {
            let size = cell_size(lod);
            let step = size / CHUNK_CELLS as i32;
            let [x, z] = [2055120 - 2, 2300620 - 22].map(|v| (v * METRE / size) as u32);
            let y = (SEA / size) as u32 - 1;
            let column = land.column(lod, x, z);
            let mesh = land.load((lod, [x, y, z]), &mut mesher).mesh.unwrap();
            let seas = &mesh.patches[mesh.patches.len() - mesh.seas..];
            let covered: i32 = seas.iter().map(|p| p.wide().iter().product::<i32>()).sum();
            let corner = column.corner();
            let mut wet = 0;
            for n in 0..CHUNK_CELLS as i32 * CHUNK_CELLS as i32 {
                let [i, j] = [n % 32, n / 32];
                wet += column.is_water([corner[0] + i * step, corner[1] + j * step]) as i32;
            }
            // Large ones would seem farther than the ground under them where they reach behind the eye.
            assert!(seas.iter().all(|p| p.wide().iter().all(|w| *w <= 4)));
            assert!(covered >= wet, "{lod}: {covered} of {wet}");
            some += wet;
        }
        assert!(some > 0);
    }

    #[test]
    fn a_lake_is_in_the_same_place_at_every_lod() {
        // Or two chunks show it at once while the land loads.
        use crate::drawn::{Cause, Map};
        let (corner, lake) = ([2_051_072, 2_295_808], 11.5f32);
        let cause = Cause {
            height: 5.0,
            temperature: 0.5,
            moisture: 0.5,
            ..Cause::default()
        };
        let map = Map::new(corner, 128, vec![cause; 128 * 128], 5, 1.0)
            .and_then(|m| m.with_own_heights(0.1))
            .and_then(|m| m.with_lakes(vec![Some(lake); 128 * 128]))
            .unwrap();
        let mut land = Land::new(&Params::default(), None);
        land.terrain.draw(std::sync::Arc::new(map));
        let high = (SEA_METRES + f64::from(lake)) * f64::from(METRE);
        for lod in land.finest() - 9..=land.finest() {
            let size = cell_size(lod);
            let [x, z] = corner.map(|v| ((v + 2048) * METRE / size) as u32);
            let column = land.column(lod, x, z);
            for y in SEA / size - 1..SEA / size + 3 {
                let there = !column.fresh(y * size, With::default()).is_empty();
                let inside = (f64::from(y * size)..f64::from((y + 1) * size)).contains(&high);
                assert_eq!(there, inside, "{lod} {y}");
            }
        }
    }

    #[test]
    fn a_fall_has_no_gaps_at_any_lod() {
        use crate::drawn::{Cause, Map, River};
        let corner = [2_051_072, 2_295_808];
        let causes = (0..64 * 64).map(|n| Cause {
            height: if n / 64 < 32 { 90.0 } else { 20.0 },
            temperature: 0.5,
            moisture: 0.5,
            ..Cause::default()
        });
        let at = |z: i32| [corner[0] + 1024, corner[1] + z];
        let river = River {
            radius: 9,
            line: vec![at(900), at(1020), at(1030), at(1200)],
            heights: vec![80.0, 78.0, 22.0, 20.0],
        };
        let map = Map::new(corner, 64, causes.collect(), 5, 1.0)
            .and_then(|m| m.with_own_heights(0.1))
            .unwrap()
            .with_rivers(vec![river]);
        let mut land = Land::new(&Params::default(), None);
        land.terrain.draw(std::sync::Arc::new(map));
        for lod in land.finest() - 4..=land.finest() {
            let size = cell_size(lod);
            let metres = f64::from(size) / f64::from(METRE);
            // From above, all of its patches cover as much as the squares with water. Here is the fall.
            let [from, to] = [[-24.0, 1000.0], [24.0, 1050.0]].map(|[x, z]| {
                let [x, z] = [x + f64::from(corner[0] + 1024), z + f64::from(corner[1])];
                [x, z].map(|v| (v / metres) as u32)
            });
            let (mut squares, mut covered) = (0, 0.0);
            for [x, z] in (from[1]..=to[1]).flat_map(|z| (from[0]..=to[0]).map(move |x| [x, z])) {
                let column = land.column(lod, x, z);
                let cells = CHUNK_CELLS as i32;
                squares += (0..cells * cells)
                    .filter(|n| column.fresh_at(n % cells, n / cells).is_some())
                    .count();
                let [low, high] = [0.0, 100.0].map(|h| ((SEA_METRES + h) / metres).floor() as i32);
                for y in low..=high {
                    for patch in column.fresh(y * size, With::default()) {
                        for [a, b, c] in patch.triangles() {
                            let side = |p: [f32; 3]| {
                                [0, 2].map(|k| f64::from(p[k] - a[k]) * f64::from(CHUNK_CELLS))
                            };
                            let ([bx, bz], [cx, cz]) = (side(b), side(c));
                            covered += (bz * cx - bx * cz) / 2.0;
                        }
                    }
                }
            }
            let share = covered / squares as f64;
            assert!(squares > 100, "{lod}: {squares}");
            // A fall hangs a little before its rock, which is more where cells are large.
            assert!((0.98..1.15).contains(&share), "{lod}: {share}");
        }
    }
}
