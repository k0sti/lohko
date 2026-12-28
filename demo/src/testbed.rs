//! The testbed: screens that explain Lohko, show it, and check that it is so. The
//! native app and the web page have the same ones. `just test` runs them all in both,
//! compares the pictures and writes them down as a page to read.

/// What a check found out, or where it failed.
pub type Outcome = Result<String, String>;

macro_rules! ensure {
    ($ok:expr) => { ensure!($ok, "{}", stringify!($ok)) };
    ($ok:expr, $($what:tt)+) => {
        let ok: bool = $ok;
        if !ok {
            return Err(format!("{}:{}: {}", file!(), line!(), format!($($what)+)));
        }
    };
}

macro_rules! equal {
    ($a:expr, $b:expr) => {{
        let (a, b) = (&$a, &$b);
        ensure!(*a == *b, "{} is {a:?}, not {b:?}", stringify!($a));
    }};
}

mod bodies;
mod drawing;
mod greenery;
mod ground;
mod growth;
mod space;
mod tree;
mod views;
mod world;

use crate::{
    app::{AROUND, App, Mode, Settings},
    grow::recipe::Recipe,
    scene::Scene,
};

pub struct Check {
    /// A fact, for people.
    pub says: &'static str,
    pub run: fn() -> Outcome,
}

pub struct Screen {
    pub title: &'static str,
    pub text: &'static str,
    /// Pictures, the first to begin with: what it shows, and settings. See [`show`].
    pub views: &'static [(&'static str, &'static str)],
    pub checks: &'static [Check],
}

const fn check(says: &'static str, run: fn() -> Outcome) -> Check {
    Check { says, run }
}

/// Size of the pictures that are tested.
pub const SIZE: (i32, i32) = (640, 360);

#[rustfmt::skip]
pub const SCREENS: &[Screen] = &[
    Screen {
        title: "An octree of materials",
        text: "The world is one cube. A cell is empty, solid with a material, or split into eight cells of half the size. \
            There are no polygons and no slope shapes. Where finer cells are not known, as in land made on demand, a cell may keep how they look together: a plane and a material. A cell is found by its address, the way down from the root.\n\
            Equal cells are stored once and shared, so cells form a graph rather than a tree. An edit makes a new root and leaves the old one as it was.",
        views: &[
            ("Voxels as they are, without smoothing", "scene=world smooth=0 edges detail=0"),
            ("The same cells, smoothed", "scene=world detail=96"),
        ],
        checks: &[
            check("Eight equal solid cells become one, and equal cells are stored once, however they are turned.", tree::stored_once),
            check("Every edit can be undone by going back to the root before it.", tree::edits),
            check("An address names a cell at any level.", tree::addresses),
        ],
    },
    Screen {
        title: "Cells that contain themselves",
        text: "A cell may hold itself. A 45° slope is solid below, empty above, and in between it is the same slope at half the size. \
            One node gives detail without end. Other slopes need a few nodes, and fractals work too.",
        views: &[
            ("A slope, a pyramid and other solids that contain themselves", "scene=shapes detail=0"),
            ("The voxels behind them", "scene=shapes detail=0 smooth=0 edges"),
            ("A fractal of one node", "scene=sierpinski lod=6 detail=0"),
        ],
        checks: &[
            check("A slope is one node, the same at any depth.", tree::slope_in_itself),
            check("Slopes of small whole numbers take few nodes and are exact.", tree::planes),
            check("Octahedra, pairs of nodes in each other, and fractals work.", tree::shapes),
            check("A turned or mirrored cell needs no node of its own.", tree::turns),
        ],
    },
    Screen {
        title: "From voxels to polygons",
        text: "Each cell also knows its surface: a point, a direction, a material and how much of it is solid. It is worked out from the cells below it, so it holds at any size. \
            Drawing takes the sides between solid and empty cells and moves their corners to where the surfaces around them meet. This is dual contouring. \
            Smoothing sets how far the corners move: 0 leaves cubes. Voxels stay the model, and another renderer could draw them in another way.",
        views: &[
            ("Terrain, every cell drawn", "scene=terrain detail=0"),
            ("Halfway smooth, with the edges of cells", "size=1 look=2193000,2152000,6,2.6,-0.25 smooth=0.5 edges"),
        ],
        checks: &[
            check("Stored surfaces add up to the plane they came from.", tree::surfaces),
            check("A lone voxel stays a cube, and caves are drawn.", drawing::cubes_and_caves),
            check("A slope is drawn as a flat plane.", drawing::slopes_are_flat),
            check("Turned cells give turned polygons.", drawing::turned_meshes),
            check("A side shows the material behind it.", drawing::sides_have_their_material),
        ],
    },
    Screen {
        title: "Levels of detail",
        text: "Any cell can be drawn as a whole, by its own surface, instead of the cells in it. Far cells are drawn large and near ones small. \
            LOD 0 is the whole world, and each level halves the cells. Colours show the level.",
        views: &[
            ("Levels by distance", "scene=shapes detail=6 tint"),
            ("Terrain", "scene=terrain detail=12 tint"),
        ],
        checks: &[
            check("Polygons have no gaps where cells of different sizes meet.", drawing::closed_everywhere),
            check("Coarse levels hold about as much ground, with fewer triangles.", drawing::lods_keep_the_volume),
            check("Any octree can be drawn in chunks as well as whole.", drawing::stored_worlds),
            check("Cells no longer used can be dropped, and a tree can be cut short.", tree::dropping),
        ],
    },
    Screen {
        title: "The huge world",
        text: "A cube of 4,194 km with cells down to 1/8 m. Nothing is stored beforehand: a generator makes any cell at any level from a seed. \
            It loads in chunks of 32 cells a side. Near the camera a chunk splits into eight, and stays until all eight are ready.",
        views: &[
            ("From 60 km up", "size=1 look=2100000,2100000,60000,0.6,-0.9 tint"),
            ("Straight down from 40 km", "size=1 look=2100000,2100000,40000,0.3,-1.5"),
            ("As the demo starts", "look=2055000,2300000,1500,1.5,-0.15"),
        ],
        checks: &[
            check("A view is fine near and coarse far, and the tree alone holds the ground.", ground::complete_view),
            check("There is a whole world on the screen at every step of loading.", ground::streaming),
            check("Places left behind are forgotten.", ground::leaving),
            check("Subdivisions set the smallest cells.", ground::subdivisions),
        ],
    },
    Screen {
        title: "Chunks and their borders",
        text: "The graphics card builds each side of a cell from 16 bytes. Neighbours of the same level look two cells into each other and fit exactly. \
            Neighbours of different levels differ a little. There the surface goes on for a cell into the neighbour, and walls hang from its edge, as far as the ground goes. \
            Seen straight from above, every pixel must show ground: that is how gaps are found.",
        views: &[
            ("Hills across levels", "size=1 look=2075000,2290000,120,1.2,-0.18 tint bare"),
            ("Straight down", "size=1 look=2160000,2070000,900,0.3,-1.5"),
            ("Straight down, as voxels", "size=1 look=1930000,2300000,5000,0.3,-1.5 smooth=0 bare"),
            ("Steep land, straight down", "height=3 mountains=2.5 hills=2.5 look=2193000,2152000,60,0.3,-1.5"),
        ],
        checks: &[
            check("Chunks of one level join edge to edge.", ground::neighbours),
            check("Each column of chunks covers its ground once, near where the generator has it.", ground::columns),
            check("A coarse chunk never hides ground that finer ones would find.", ground::bounds),
        ],
    },
    Screen {
        title: "The terrain spectrum",
        text: "Height is a sum of noise, each wave half as long as the one before. The spectrum has a bar for each, from continents on the left to grain on the right. \
            Halfway up is the usual height, the top is eight times that, and the bottom is none. A wave too short for a level is left out of it. \
            Volcanoes, rivers, terraces and swamps are not waves and have their own settings.",
        views: &[
            ("Three bars raised", "wave-16384=2 wave-512=1.5 wave-64=1.5 look=2055000,2300000,1500,1.5,-0.15"),
            ("The bar of 512 m alone", "wave-512=2 solo=512 look=2055000,2300000,1500,1.5,-0.15"),
            ("Everything at zero", "flat look=2090000,2263000,900,0.3,-1.5"),
            ("Other landforms, twice as large", "shift=1 volcano-height=2 volcano-size=-1.5 rivers=2 river-size=-1 red-rock=2 red-rock-size=-1.5 swamp-size=1 look=2090000,2263000,900,0.3,-1.5"),
        ],
        checks: &[
            check("A bar changes its own waves.", ground::bars),
            check("With all bars and landforms at zero the ground is level.", ground::flat),
            check("A shift by an octave makes everything twice as wide and high.", ground::shift),
            check("Settings keep to their limits.", ground::settings),
        ],
    },
    Screen {
        title: "The generator as a flow",
        text: "The ground is a function of place. Its height goes through steps, one after another: land, hills, mountains, dunes, plateaus, rivers, pools, volcanoes. \
            Press F3, or Function on the web page, to see them as cards. Each has its formula, and a cut through the ground where you stand: faint before the step, bright after it. \
            Drag a number in a formula and the curves follow at once. The world follows when you let go. The strip under a curve shows where the step acts.",
        views: &[
            ("Red rock, a volcano, dunes and a river", "look=2055000,2300000,1500,1.5,-0.15"),
            ("The same without mountains and hills", "mountains=0 hills=0 look=2055000,2300000,1500,1.5,-0.15"),
        ],
        checks: &[check("The curves end in the ground that is drawn, and every number changes the card that it is on.", ground::flow)],
    },
    Screen {
        title: "Biomes",
        text: "Temperature and moisture vary over hundreds of kilometres and decide the biome: tundra, taiga, forest, steppe, savanna, jungle, desert, red rock or swamp. Cities stand on level land in any of them. \
            Each has its own spectrum and settings on top of those for all land. Where biomes meet, their settings blend.",
        views: &[
            ("Steppe with three times its relief", "tundra.wave-64=2 taiga.wave-256=2 forest.wave-1024=0 steppe.relief=3 taiga.trees=0 look=2193000,2152000,300,0.6,-0.2"),
            ("High dunes and plateaus", "desert.wave-128=2 dunes=2 red-rock.wave-2048=2 jungle.wave-512=2 savanna.trees=3 swamp.wave-64=2 look=2055000,2300000,1500,1.5,-0.15"),
            ("Jungle ridges of the same world, straight down", "desert.wave-128=2 dunes=2 red-rock.wave-2048=2 jungle.wave-512=2 savanna.trees=3 swamp.wave-64=2 look=2090000,2263000,900,0.3,-1.5"),
            ("A city in the desert", "look=2052928,2295500,170,3.14,-0.2"),
        ],
        checks: &[
            check("A biome's settings change it and no other.", ground::biomes),
            check("A city is the same everywhere: its streets are free and its buildings solid.", ground::cities),
        ],
    },
    Screen {
        title: "Ground over air",
        text: "The Y multiplier makes the noise change going up as well. At 0 each place has one height. From about 1 there are overhangs, and from 2 arches, holes and floating rocks. \
            Ground is where height at that level, less the level itself, is above zero. A line is searched from the top down for every surface. Far from them only long waves are computed.",
        views: &[
            ("An arch in red rock", "y=2 look=2075000,2290000,40,2.6,0.1"),
            ("The same place as voxels", "y=2 look=2075000,2290000,40,2.6,0.1 smooth=0"),
            ("Ledges above a shore, straight down", "y=2 look=2058000,2310000,300,0.3,-1.5"),
            ("Only in red rock and taiga", "red-rock.y=2 taiga.y=1 look=2075000,2290000,900,0.3,-1.5"),
            ("A little, straight down", "y=1 look=2075000,2290000,60,0.3,-1.5"),
        ],
        checks: &[check("Surfaces on a line are tops and ceilings in turn, and only where the multiplier is above 0.", ground::overhangs)],
    },
    Screen {
        title: "Plants",
        text: "Fifteen kinds of trees, bushes, grass and flowers are grown by the automaton of the next page, and there are rocks. Trees, bushes, cacti and rocks are cells of the ground, as large as those of the ground around them. \
            Ferns, reeds, grass and flowers are thinner than cells, and are drawn on the ground as many copies of a few models.\n\
            Far away fewer and larger trees stand for the rest, and beyond 6 km forests only colour the ground.\n\
            Each kind can be grown from another form: see *Plants grown from* in the panel, or *Plant as* in the form scene.",
        views: &[
            ("Over a jungle", "size=1 look=2193000,2152000,45,0.6,-0.12"),
            ("Among the trees, with the edges of cells", "size=1 look=2193000,2152000,2,0.6,0.05 edges"),
            ("Large trees and high grass", "size=1 subdivisions=3 tree-size=2 grass=4 look=2193000,2152000,3,0.6,0.1"),
            ("Another world, warmer and wetter", "size=1 seed=7 land=0.2 temperature=0.2 moisture=0.2 object-range=1 object-detail=-1 subdivisions=0 trees=3 look=2300000,2100000,40,0.6,-0.2"),
            ("The jungle, but of crystals", "size=1 plant=jungle-tree:artificial:1777 look=2193000,2152000,45,0.6,-0.12"),
        ],
        checks: &[
            check("Plants stand on the ground, and those seen from afar are still there up close.", ground::plants_stay),
            check("Trees are the same cells on both sides of a chunk's edge, and as large in coarse cells as in fine ones.", ground::tree_cells),
            check("Density and size do as they say.", ground::plant_settings),
            check("Ferns, reeds, grass and flowers are grown in four details, each lighter than the last, as tall as it should be and with its foot in the ground.", greenery::models),
            check("Any form can stand for any plant, and only that model is made again.", greenery::choice),
        ],
    },
    Screen {
        title: "Ways to see it",
        text: "The huge world can be flown over, walked on, or seen as a cube cut out of it. M goes from one to the next, and the panel has them too.\n\
            On foot, WASD walks, Shift runs and Space jumps. Too steep ground and trunks stop you. In water you swim.\n\
            A cube has a side of 32 m to the whole world. A drag turns it, the wheel zooms and WASD moves the cube. Its cut sides show soil, rock and water. \
            Only what is in it is made, so it is a quick way to try the parameters.",
        views: &[
            ("On foot", "size=1 mode=walk look=2193000,2152000,0,0.6,0"),
            ("A cube of 32 m", "cube=5 look=2193000,2152000,0,0,0"),
            ("128 m of jungle", "size=1 cube=7 look=2193000,2152000,0,0,0"),
            ("Up close, with the edges of cells", "cube=5 look=2193000,2152000,0,0,0 orbit=0.1,0.7,0.35,0.9 edges"),
            ("128 km with mountains and sea", "cube=17 look=2193000,2152000,0,0,0"),
            ("512 m of red rock", "y=1 cube=9 look=2075000,2290000,0,0,0"),
        ],
        checks: &[
            check("A cube has all its sides, and as much ground whichever way it is measured.", views::cubes),
            check("A cube that was moved is the same as a new one.", views::moved),
        ],
    },
    Screen {
        title: "Things that fall",
        text: "B throws a crate, a ball or a barrel, and X takes them all away. In the cube view they drop from above. On foot you push them, and can stand on them.\n\
            Rapier moves them, 60 steps a second, the same on every machine. The world stays an octree: only the surface of the finest chunks near what moves is made solid, trees and rocks included, and let go again. \
            Leaves are not solid.\n\
            Each thing is an octree of its own, with cells of 1/16 m. They have materials like those of the ground, and tell how heavy it is and what shape others bump into.\n\
            Water slows what falls in, and things sink to the sea floor. One swims at the surface, at half the speed.\n\
            The simulation counts from a place near you, which moves along, so it is as exact anywhere in the 4,194 km.",
        views: &[
            ("A heap on the ground", "size=1 mode=walk things=40 look=2193000,2152000,0,0,-0.2"),
            ("In a cube of 32 m", "cube=5 things=60 look=2193000,2152000,0,0,0"),
            ("In a world from a file", "hut things=24 look=4,11,3,0,-0.2"),
        ],
        checks: &[
            check("Things land the same natively and in a browser.", bodies::same),
            check("Crates stay stacked, and balls roll over the edges of chunks.", bodies::stacks),
            check("Nothing falls through the ground, however fast.", bodies::falling),
            check("Whatever is thrown on level ground comes to rest.", bodies::resting),
            check("Things land in worlds from files.", bodies::files),
            check("Weight and shape follow from the cells, hollows included.", bodies::cells),
            check("Things sink to the sea floor, and one swims.", bodies::water),
            check("Trees stop those who walk, unless there are none.", bodies::trunks),
            check("One pushes crates and stands on them, and walls stop one.", bodies::pushing),
            check("Going far changes nothing, and keeps only the ground nearby.", bodies::far),
            check("Feet stay on the ground, cliffs stop them, and jumps come down.", bodies::walking),
        ],
    },
    Screen {
        title: "Grown forms",
        text: "A cellular automaton on the octree grows trees, bushes, grass and other forms. In a step, from the root down, each cell gets a new value from its parent's new value, its children's last ones, and its place, and may open one level deeper. \
            Children are heard down to a set level. Below it values only flow down, so the finest cells are made for what is near enough to see them.\n\
            A seed draws the numbers of the rule. The form scene (6) grows any seed step by step, changes its numbers, and searches for seeds that look like a plant.",
        views: &[
            ("A tree", "form=tree:3122"),
            ("The same tree after four steps", "form=tree:3122,steps=4"),
            ("Its crown up close, with the edges of its cells", "form=tree:3122 lod=9 orbit=0.7,0.7,0.1,0.5 edges"),
            ("A conifer", "form=conifer:4672 orbit=0.5,0.7,0.2,1.3"),
            ("A bush", "form=bush:675"),
            ("Flower heads", "form=grass:22 lod=8 orbit=0.7,0.7,0.1,0.8"),
            ("Ruled by a random table", "form=artificial:1777"),
        ],
        checks: &[
            check("Cells open one level per step, and what children say goes up one level per step.", growth::steps),
            check("Finer cells do not change the shape.", growth::detail),
            check("A seed always grows the same form.", growth::seeds),
            check("Symmetric tables grow symmetric forms.", growth::symmetry),
            check("As an octree and as voxels, forms are the same.", growth::trees),
            check("Made in parts, a form is the same as made at once, and finer up close.", growth::parts),
            check("A form can be written as text and read back.", growth::texts),
            check("All presets hang together and look like what they are.", growth::presets),
        ],
    },
    Screen {
        title: "Cells at any place and scale",
        text: "A cell may show a part of another node, moved by whole units and at any power of two of its size. So a tree or a house can stand off the grid of its own size, and is still stored once. \
            This is exact: after a few halvings the units line up, and from there on the cells are ordinary ones. Free turns and scales are for models, which stand beside the octree.\n\
            A world has a level for its root and for its unit, where level 0 is 1 m. The root doubles when something is put outside it. \
            Nodes have names that are the same in every octree, so a part of a world can be loaded and the rest asked for by name.",
        views: &[
            ("One house at four sizes, none on the grid of its size", "scene=placed detail=0"),
            ("Its cells", "scene=placed detail=0 smooth=0 edges"),
        ],
        checks: &[
            check("A placed node is the same, unit by unit, as the one it shows.", space::placed_exactly),
            check("On its own grid it is an ordinary cell, and it turns and looks as others do.", space::placed_like_others),
            check("Regions can be pasted, added, filled and painted.", space::pasting),
            check("A placement takes few nodes in a huge world, and outlives a sweep.", space::small_and_far),
            check("Neighbours are found by address, and rays meet the nearest solid.", space::neighbours_and_rays),
            check("Equal nodes have equal names, whatever order they were made in.", space::names),
            check("A part can be loaded, edited and completed later.", space::saving),
            check("Worlds grow and refine, and models stand in them at any turn and scale.", space::worlds),
        ],
    },
    Screen {
        title: "Worlds from files",
        text: "Kota's 3D worlds are files of an octree in pieces, each under the SHA-256 of its bytes, with a table of colours. \
            They open here as they are: every piece is checked, and a damaged file is refused as a whole.\n\
            A world is drawn in chunks like the huge terrain. Flat pieces are put together into large rectangles. \
            What can be seen through is apart from the rest and is drawn over it, the farthest first. \
            Drop a .world file on the web page, or start the native window with --world.",
        views: &[
            ("A hut with a glass window", "hut look=-2.5,-0.5,4,-2.36,-0.2"),
            ("Through the glass from inside", "hut look=5,4.2,2,1.4,-0.05"),
            ("Straight down, with the edges of cells", "hut edges look=4,4,5,0,-1.5"),
            ("Any octree in chunks: borders between LODs are closed", "stored=terrain detail=7 look=32,32,44,0,-1.5"),
            ("The same by LOD, from the side", "stored=terrain detail=7 tint look=10,60,30,-0.6,-0.5"),
        ],
        checks: &[
            check("A world opens with every cell in its place.", world::opens),
            check("Damaged worlds are refused.", world::refuses),
            check("SHA-256 gives the published values.", world::hashes),
            check("Glass is apart from the rest, and both close in what they should.", world::glass),
            check("Flat pieces put together cover the same cells in the same colours.", world::merges),
            check("A small world drawn at once shows each side that can be seen, once.", world::wholes),
        ],
    },
];

/// All pictures, with their screen.
pub fn views() -> impl Iterator<Item = (&'static Screen, &'static str, &'static str)> {
    let of = |s: &'static Screen| s.views.iter().map(move |v| (s, v.0, v.1));
    SCREENS.iter().flat_map(of)
}

/// Set up a picture: words as `KEY=VALUE`, `tint`, `edges`, `bare` (no plants), `gaps`
/// (no walls between LODs), `hut` (a world from a file) and `flat`. `stored` names a scene
/// to draw in chunks, 64 m wide. Keys are mode (fly or walk), cube (two to how many metres), scene, lod, detail, smooth, look (X, Z, height
/// over ground, yaw and pitch), form (its text), plant (its name, `:` and a form), orbit
/// (height of the target, yaw, pitch and distance), things (how many to drop ahead) and the parameters of the huge world.
/// `coarse` loads less, for tests.
pub fn show(app: &mut App, view: &str, coarse: bool) -> Result<(), String> {
    let mut settings = Settings::default();
    let (mut look, mut orbit, mut land) = (None, None, String::new());
    let (mut hut, mut stored, mut things) = (false, None, 0);
    let number = |v: &str| v.parse::<f64>().map_err(|e| format!("{v}: {e}"));
    for word in view.split_whitespace() {
        match word.split_once('=') {
            Some(("scene", name)) => {
                settings.scene = Scene::from_name(name).ok_or(format!("no scene {name}"))?;
            }
            Some(("lod", v)) => settings.max_lod = number(v)? as u8,
            Some(("detail", v)) => settings.detail = number(v)? as f32,
            Some(("smooth", v)) => settings.smooth = number(v)? as f32,
            Some(("form", v)) => {
                settings.recipe = Recipe::parse(v)?;
                settings.scene = Scene::Form;
            }
            Some(("mode", v)) => {
                settings.mode = Mode::from_name(v).ok_or(format!("no mode {v}"))?;
            }
            Some(("cube", v)) => (settings.mode, settings.cube) = (Mode::Cube, number(v)? as u8),
            Some(("things", v)) => things = number(v)? as usize,
            Some(("plant", v)) => settings.forms.read(v)?,
            Some(("orbit", v)) => {
                let numbers: Vec<f64> = v.split(',').map(number).collect::<Result<_, _>>()?;
                orbit =
                    Some(<[f64; 4]>::try_from(numbers).map_err(|_| "orbit needs four numbers")?);
            }
            Some(("look", v)) => {
                let numbers: Vec<f64> = v.split(',').map(number).collect::<Result<_, _>>()?;
                look = Some(<[f64; 5]>::try_from(numbers).map_err(|_| "look needs five numbers")?);
            }
            None if word == "tint" => settings.tint_lod = true,
            None if word == "edges" => settings.outlines = true,
            None if word == "hut" => hut = true,
            Some(("stored", name)) => {
                stored = Some(Scene::from_name(name).ok_or(format!("no scene {name}"))?);
            }
            None if word == "bare" => settings.plants = false,
            None if word == "gaps" => settings.walls = false,
            _ => land += &format!("{word} "),
        }
    }
    settings.params = ground::world(&land);
    if coarse && settings.scene == Scene::Huge && stored.is_none() {
        settings.detail = 40.0;
    }
    if settings.scene == Scene::Form {
        settings.depth = settings.max_lod;
    }
    app.close();
    app.set(settings);
    // Not before: who walks was just put down where the last picture was, on the ground of there.
    app.restart();
    (app.camera, app.around) = (settings.scene.camera(), AROUND);
    if let Some(orbit) = orbit {
        let [height, yaw, pitch, distance] = orbit.map(|v| v as f32);
        let camera = match settings.mode {
            Mode::Cube => &mut app.around,
            _ => &mut app.camera,
        };
        camera.target.y = height;
        (camera.yaw, camera.pitch, camera.distance) = (yaw, pitch, distance);
    }
    if hut {
        app.open(world::HUT)?;
    }
    if let Some(scene) = stored {
        app.enter(world::stored(scene), 64.0);
    }
    if let Some([x, z, above, yaw, pitch]) = look {
        app.look(x, z, above, yaw as f32, pitch as f32);
    }
    if things > 0 {
        app.drop_heap(things, 4.0);
    }
    Ok(())
}

/// Draw a picture as RGBA rows, top first, and check that it has no gaps.
pub fn picture(app: &mut App, view: &str) -> Result<(Vec<u8>, Outcome), String> {
    show(app, view, true)?;
    let pixels = app.pixels(SIZE)?;
    // Alpha is 0 where nothing was drawn. Straight down there is ground everywhere.
    let open = pixels.chunks(4).filter(|p| p[3] == 0).count();
    let all = pixels.len() / 4;
    let good = if view.contains(",-1.5") {
        open == 0
    } else {
        open < all * 95 / 100
    };
    let said = format!("{} triangles, {open} open pixels", app.triangles());
    Ok((pixels, if good { Ok(said) } else { Err(said) }))
}

/// The same numbers every time.
struct Random(u32);

impl Default for Random {
    fn default() -> Self {
        Self(0x2545_F491)
    }
}

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % limit
    }

    fn place(&mut self, limit: u32) -> [u64; 3] {
        [0; 3].map(|_| self.below(limit) as u64)
    }
}

/// The screens as JSON, for the web page.
pub fn json() -> String {
    let list = |parts: Vec<String>| format!("[{}]", parts.join(","));
    list(
        SCREENS
            .iter()
            .map(|s| {
                let views = s
                    .views
                    .iter()
                    .map(|v| format!("[{:?},{:?}]", v.0, v.1))
                    .collect();
                let checks = s.checks.iter().map(|c| format!("{:?}", c.says)).collect();
                format!(
                    "{{\"title\":{:?},\"text\":{:?},\"views\":{},\"checks\":{}}}",
                    s.title,
                    s.text,
                    list(views),
                    list(checks)
                )
            })
            .collect(),
    )
}

/// Run all checks, several at a time, and give each result with its milliseconds as it
/// comes, by its place among all. `more` come last.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_checks(more: &[Check], done: impl Fn(usize, Outcome, f64) + Sync) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let checks: Vec<_> = SCREENS.iter().flat_map(|s| s.checks).chain(more).collect();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads.min(checks.len()) {
            scope.spawn(|| {
                while let Some(check) = {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    checks.get(i).map(|c| (i, c))
                } {
                    let start = crate::now_ms();
                    let outcome = std::panic::catch_unwind(check.1.run);
                    let outcome = outcome.unwrap_or_else(|_| Err("panicked, see above".into()));
                    done(check.0, outcome, crate::now_ms() - start);
                }
            });
        }
    });
}

#[cfg(test)]
#[test]
#[ignore = "slow, for `just check`"]
fn slow_all_checks() {
    let failed = std::sync::Mutex::new(Vec::new());
    run_checks(&[], |_, outcome, _| {
        failed.lock().unwrap().extend(outcome.err())
    });
    assert_eq!(failed.into_inner().unwrap(), Vec::<String>::new());
}
