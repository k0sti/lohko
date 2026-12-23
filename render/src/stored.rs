//! An octree in memory as a source of chunks: any one, such as a world from a file.

use atom::{Link, Node, Octree};

use crate::{
    chunk::{MARGIN, Mesher, Outside, Solid},
    mesh::{self, Mesh},
    patch::{CHUNK_CELLS, CHUNK_LEVELS},
    stream::{Key, Loaded, Source, address},
};

const CELLS: i32 = CHUNK_CELLS as i32;
/// Cells that walls hang down where the LOD changes. Surfaces of neighbours differ
/// by less.
const WALL: i32 = 3;

pub struct Stored {
    pub tree: Octree,
    pub root: Link,
    /// Colours of the materials.
    pub palette: Vec<[u8; 3]>,
    /// LOD of the smallest chunks: their cells are [`CHUNK_LEVELS`] further down.
    pub finest: u8,
}

struct Around<'a> {
    palette: &'a [[u8; 3]],
    solid: Solid,
}

impl Outside for Around<'_> {
    fn color(&self, _: [i32; 2], material: u16) -> [u8; 3] {
        mesh::color(self.palette, material)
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
        let (lod, coord) = key;
        let node = self.tree.reach(self.root, &address(key));
        if node == Link::EMPTY {
            return Loaded {
                mesh: None,
                finer: false,
            };
        }
        let finer = lod < self.finest && deeper(&mut self.tree, node, CHUNK_LEVELS);
        mesher.clear();
        for i in 0..27 {
            let by = [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1];
            let beside = [0, 1, 2].map(|a| coord[a] as i64 + by[a] as i64);
            if beside.iter().any(|c| *c < 0 || *c >= 1 << lod) {
                continue;
            }
            let place = address((lod, beside.map(|c| c as u32)));
            let link = self.tree.reach(self.root, &place);
            mesher.put_part(&mut self.tree, link, by.map(|v| v * CELLS), CELLS);
        }
        let around = Around {
            palette: &self.palette,
            solid: mesher.solid(),
        };
        Loaded {
            mesh: Some(Mesh::from(mesher.build(&self.tree, &around))),
            finer,
        }
    }
}
