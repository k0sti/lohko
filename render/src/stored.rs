//! An octree in memory as a source of chunks: any one, such as a world from a file.

use std::collections::HashMap;

use lohko::{IoWorld, Link, Node, Octree, Symmetry};

use crate::{
    chunk::{MARGIN, Mesher, Outside, Solid},
    contour::Quick,
    draw::EXACT,
    mesh::{self, Mesh},
    patch::{self, CHUNK_CELLS, CHUNK_LEVELS},
    stream::{Key, Loaded, Source, address},
    surface::{SurfaceMap, SurfaceStyle},
    whole,
};

const CELLS: i32 = CHUNK_CELLS as i32;
/// Cells that walls hang down where the LOD changes. Surfaces of neighbours differ
/// by less.
const WALL: i32 = 3;

pub struct Stored {
    pub tree: Octree,
    pub root: Link,
    /// What can be seen through, apart from `root`. Often [`Link::EMPTY`].
    pub clear: Link,
    /// Colours of the materials in `root`, and of those in `clear` by
    /// [`patch::clear`].
    pub palette: Vec<[u8; 3]>,
    /// LOD of the smallest chunks: their cells are [`CHUNK_LEVELS`] further down.
    pub finest: u8,
    /// Put flat pieces of the surface together. Only for roots up to [`EXACT`] metres.
    pub merge: bool,
    /// Draw it all at once if it is small, by [`whole::surface`]. As `merge`.
    pub whole: bool,
}

/// A stored world with independent surface settings. Styled chunks use the
/// patch path so each corner can retain its own direction.
pub struct StyledStored {
    pub world: Stored,
    pub surfaces: SurfaceMap,
}

impl Source for StyledStored {
    fn load(&mut self, key: Key, mesher: &mut Mesher) -> Loaded {
        self.world.load_chunk(key, mesher, Some(&self.surfaces))
    }
}

/// Low and high corners.
type Corners = [[u32; 3]; 2];

fn around(a: Corners, b: Corners) -> Corners {
    [
        [0, 1, 2].map(|i| a[0][i].min(b[0][i])),
        [0, 1, 2].map(|i| a[1][i].max(b[1][i])),
    ]
}

impl Stored {
    /// A world from an `IOWORLD1` file, and the side of its root in metres.
    pub fn from_io(file: &[u8]) -> Result<(Self, f64), &'static str> {
        let mut tree = Octree::new(Symmetry::None);
        let world = IoWorld::load(&mut tree, file)?;
        let opaque = |m: u16| world.materials.get(m as usize).is_none_or(|c| c[3] == 255);
        let root = tree.only(world.root, &opaque);
        let clear = tree.only(world.root, &|m| !opaque(m));
        let palette = world.materials.iter().map(|c| match c {
            [r, g, b, 255] => [*r, *g, *b],
            _ => patch::clear(*c),
        });
        let size = 2f64.powi(world.level);
        let stored = Self {
            root,
            clear,
            palette: palette.collect(),
            finest: ((world.level - world.unit) as u8).saturating_sub(CHUNK_LEVELS),
            merge: size <= EXACT,
            whole: size <= EXACT,
            tree,
        };
        Ok((stored, size))
    }

    /// LOD of the smallest chunks.
    pub fn finest(&self) -> u8 {
        self.finest
    }

    /// Low and high corners of the smallest box with all that can be seen, in the
    /// smallest cells. Both 0 if there is nothing.
    pub fn bounds(&self) -> [[u32; 3]; 2] {
        let size = 1 << (self.finest + CHUNK_LEVELS);
        let mut known = HashMap::default();
        let boxes = [self.root, self.clear].map(|root| self.inside(root, size, &mut known));
        boxes
            .into_iter()
            .flatten()
            .reduce(around)
            .unwrap_or_default()
    }

    /// The same of a node that is `size` cells wide.
    fn inside(
        &self,
        link: Link,
        size: u32,
        known: &mut HashMap<(Link, u32), Option<Corners>, Quick>,
    ) -> Option<Corners> {
        let children = match self.tree.children(link) {
            Some(children) if size > 1 => children,
            _ => return (link != Link::EMPTY).then_some([[0; 3], [size; 3]]),
        };
        if let Some(found) = known.get(&(link, size)) {
            return *found;
        }
        let half = size / 2;
        let found = (0..8)
            .filter_map(|i| {
                let part = self.inside(children[i], half, known)?;
                let by = [0, 1, 2].map(|a| (i as u32 >> a & 1) * half);
                Some(part.map(|corner| [0, 1, 2].map(|a| corner[a] + by[a])))
            })
            .reduce(around);
        known.insert((link, size), found);
        found
    }

    /// The whole surface, if it is small.
    fn all(&self) -> Option<Mesh> {
        let levels = self.finest + CHUNK_LEVELS;
        let color = |material| mesh::color(&self.palette, material);
        let mut patches = whole::surface(&self.tree, self.root, levels, &color)?;
        let clear = whole::surface(&self.tree, self.clear, levels, &color)?;
        let count = clear.len();
        patches.extend(clear);
        Some(Mesh {
            patches,
            clear: count,
            ..Mesh::default()
        })
    }

    /// Give the mesher the cells of a chunk and of those around it. False if it is empty.
    fn gather(&mut self, root: Link, (lod, coord): Key, mesher: &mut Mesher) -> bool {
        if self.tree.reach(root, &address((lod, coord))) == Link::EMPTY {
            return false;
        }
        mesher.clear();
        for i in 0..27 {
            let by = [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1];
            let beside = [0, 1, 2].map(|a| coord[a] as i64 + by[a] as i64);
            if beside.iter().any(|c| *c < 0 || *c >= 1 << lod) {
                continue;
            }
            let place = address((lod, beside.map(|c| c as u32)));
            let link = self.tree.reach(root, &place);
            mesher.put_part(&mut self.tree, link, by.map(|v| v * CELLS), CELLS);
        }
        true
    }
}

struct Around<'a> {
    palette: &'a [[u8; 3]],
    solid: Solid,
    key: Key,
    surfaces: Option<&'a SurfaceMap>,
}

impl Outside for Around<'_> {
    fn color(&self, _: [i32; 3], material: u16) -> [u8; 3] {
        mesh::color(self.palette, material)
    }

    fn surface(&self, cell: [i32; 3], side: u8, material: u16) -> Option<SurfaceStyle> {
        let map = self.surfaces?;
        let (lod, chunk) = self.key;
        let coord = [0, 1, 2].map(|a| (chunk[a] as i64 * CELLS as i64 + cell[a] as i64) as u64);
        Some(map.grid(coord, lod + CHUNK_LEVELS, side, material))
    }

    fn lid(&self, [x, z]: [i32; 2]) -> bool {
        !self.solid.at([x, CELLS + MARGIN - 1, z])
    }

    fn walls(&self, [x, y, z]: [i32; 3]) -> i32 {
        let below = (1..WALL).take_while(|d| y - d >= -MARGIN && self.solid.at([x, y - d, z]));
        1 + below.count() as i32
    }
}

fn divides(tree: &Octree, link: Link) -> bool {
    matches!(tree.node(link), Node::Branch(_) | Node::Placed(_))
}

/// Is there anything more than `levels` below a node?
fn deeper(tree: &mut Octree, link: Link, levels: u8) -> bool {
    divides(tree, link)
        && (levels == 0
            || tree
                .split(link)
                .into_iter()
                .any(|child| deeper(tree, child, levels - 1)))
}

impl Source for Stored {
    fn load(&mut self, key: Key, mesher: &mut Mesher) -> Loaded {
        self.load_chunk(key, mesher, None)
    }
}

impl Stored {
    pub fn with_surfaces(self, surfaces: SurfaceMap) -> StyledStored {
        StyledStored {
            world: self,
            surfaces,
        }
    }

    fn load_chunk(
        &mut self,
        key: Key,
        mesher: &mut Mesher,
        surfaces: Option<&SurfaceMap>,
    ) -> Loaded {
        if surfaces.is_none() && self.whole && key.0 == 0 {
            if let Some(mesh) = self.all() {
                return Loaded {
                    mesh: Some(mesh),
                    finer: false,
                };
            }
            self.whole = false;
        }
        let mut loaded = Loaded {
            mesh: None,
            finer: false,
        };
        for root in [self.root, self.clear] {
            if !self.gather(root, key, mesher) {
                continue;
            }
            let node = self.tree.reach(root, &address(key));
            loaded.finer |= key.0 < self.finest && deeper(&mut self.tree, node, CHUNK_LEVELS);
            let around = Around {
                palette: &self.palette,
                solid: mesher.solid(),
                key,
                surfaces: if root == self.root { surfaces } else { None },
            };
            let mut shape = mesher.build(&self.tree, &around);
            if self.merge {
                shape.merge();
            }
            if root == self.root {
                loaded.mesh = Some(shape.into());
            } else {
                // Without aprons, which would show twice where they overlap.
                let mesh = loaded.mesh.get_or_insert_default();
                mesh.clear = shape.surface.len();
                mesh.patches.extend(shape.surface);
            }
        }
        loaded
    }
}

#[test]
fn styled_chunks_share_normals_across_materials_and_respect_local_faces() {
    use lohko::{Address, Frame, World};
    let mut tree = Octree::new(Symmetry::None);
    let mut world = World::new(Frame::new(0, -6, [0; 3]).unwrap());
    for x in [31, 32] {
        let block = tree.solid((x - 31) as u16);
        assert!(world.fill(&mut tree, [x, 4, 4], [x + 1, 5, 5], block));
    }
    let stored = Stored {
        tree,
        root: world.root,
        clear: Link::EMPTY,
        palette: vec![[255, 0, 0], [0, 0, 255]],
        finest: 1,
        merge: false,
        whole: true,
    };
    let mut styled =
        stored.with_surfaces(SurfaceMap::uniform(SurfaceStyle::smooth([true; 3], 100.)));
    let mut mesher = Mesher::default();
    let mut read = |styled: &mut StyledStored, x: u32| {
        let key = (1, [x, 0, 0]);
        let mesh = styled.load(key, &mut mesher).mesh.unwrap();
        let mut corner = Vec::new();
        for (patch, normals) in mesh.surface().iter().zip(&mesh.normals) {
            let [[a, b, c], [_, _, d]] = patch.triangles();
            for (p, n) in [a, b, c, d].into_iter().zip(normals) {
                if p == [1. - x as f32, 5. / 32., 5. / 32.] {
                    corner.push(*n);
                }
            }
        }
        corner
    };
    let left = read(&mut styled, 0);
    assert_eq!(left.len(), 2);
    assert_eq!(left, read(&mut styled, 1));
    assert_ne!(left[0], 0);
    assert_eq!(left[0], left[1]);
    let at = Address::from_grid([31, 4, 4], 6).unwrap();
    styled.surfaces.set_face(&at, 5, Some(SurfaceStyle::FLAT));
    let right = read(&mut styled, 1);
    let left = read(&mut styled, 0);
    assert!(left.contains(&0));
    assert!(!right.contains(&0));
    assert!(left.contains(&right[0]));
}
