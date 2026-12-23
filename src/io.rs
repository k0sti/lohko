//! Reads `IOWORLD1`, the packed worlds of the IO engine that Kota shows today.
//!
//! After the magic come the id of the root record (32 bytes), the number of
//! objects (u32, little endian as all), and each object as id, length (u32) and
//! bytes. An id is the SHA-256 of the bytes. Objects are one of:
//!
//! ```text
//! voxels    = 01 | level | node
//! node      = 00                          empty, only as a whole object
//!           | 01 material u16             solid
//!           | 02 mask u8 | node ...       the octants that are not empty
//!           | 08 id [32] | look [23]      voxels of the level below, as an object
//! root      = 02 | version 01 | level | unit level | materials id [32]
//!                | count u8 | (length u8 | name | voxels id [32]) ...
//! materials = 03 | count u16 | rgba [4] ...
//! ```
//!
//! Levels are powers of two in metres, as zigzag varints. A cell divided below the
//! top of an object is in an object of its own if its level is even. Shaped cells
//! (07, 09 and 0a) are not read yet: such a world is refused as a whole.

use std::collections::HashMap;

use crate::{Id, Link, Octree, sha::sha256};

/// Largest file that is read.
const MOST_BYTES: usize = 64 << 20;
/// Most levels from the root down to the smallest cells.
const MOST_LEVELS: i32 = 15;
/// Levels go this far from one metre, up and down.
const FARTHEST: i32 = 64;

const VOXELS: u8 = 1;
const ROOT: u8 = 2;
const MATERIALS: u8 = 3;

/// A world from an `IOWORLD1` file.
pub struct IoWorld {
    pub root: Link,
    /// The root spans `2^level` metres.
    pub level: i32,
    /// The smallest cells are of this level.
    pub unit: i32,
    /// Colour and opacity by material.
    pub materials: Vec<[u8; 4]>,
}

type Result<T> = std::result::Result<T, &'static str>;

impl IoWorld {
    /// Checks everything: each object must match its id, lie within the world, and be
    /// in its simplest form.
    pub fn load(tree: &mut Octree, file: &[u8]) -> Result<Self> {
        if file.len() > MOST_BYTES {
            return Err("the world file is too large");
        }
        let mut file = Bytes(file);
        if file.take(8).ok() != Some(b"IOWORLD1") {
            return Err("not an IOWORLD1 file");
        }
        let root = file.id()?;
        let count = file.u32()?;
        let mut objects = HashMap::new();
        for _ in 0..count {
            let id = file.id()?;
            let length = file.u32()? as usize;
            let object = file.take(length)?;
            if sha256(object) != id {
                return Err("an object of the world does not match its id");
            }
            objects.insert(id, object);
        }
        file.end()?;

        let find = |id: &Id| {
            let object = objects.get(id);
            object.copied().ok_or("an object of the world is missing")
        };
        let mut record = Bytes(find(&root)?);
        if record.take(2)? != [ROOT, 1] {
            return Err("the world has an unknown version");
        }
        let (level, unit) = (record.level()?, record.level()?);
        let far = |level: i32| !(-FARTHEST..=FARTHEST).contains(&level);
        if far(level) || far(unit) || level < unit || level - unit > MOST_LEVELS {
            return Err("the world has too many levels");
        }
        let table = record.id()?;
        let mut voxels = None;
        let mut last: &[u8] = &[];
        for _ in 0..record.u8()? {
            let length = record.u8()? as usize;
            let name = record.take(length)?;
            if name <= last {
                return Err("channels of the world are out of order");
            }
            last = name;
            let id = record.id()?;
            if name == b"material" {
                voxels = Some(id);
            }
        }
        record.end()?;

        let mut materials = Vec::new();
        if table != [0; 32] {
            let mut table = Bytes(find(&table)?);
            if table.u8()? != MATERIALS {
                return Err("the world's materials are something else");
            }
            for _ in 0..table.u16()? {
                materials.push(table.take(4)?.try_into().expect("4 bytes"));
            }
            table.end()?;
        }
        let mut loader = Loader {
            tree,
            find: &find,
            unit,
            known: HashMap::new(),
        };
        let root = loader.object(voxels.ok_or("the world has no materials channel")?, level)?;
        Ok(Self {
            root,
            level,
            unit,
            materials,
        })
    }
}

struct Loader<'a> {
    tree: &'a mut Octree,
    find: &'a dyn Fn(&Id) -> Result<&'a [u8]>,
    unit: i32,
    known: HashMap<Id, Link>,
}

impl Loader<'_> {
    /// Goes no deeper than the world has levels.
    fn object(&mut self, id: Id, level: i32) -> Result<Link> {
        let mut bytes = Bytes((self.find)(&id)?);
        if bytes.u8()? != VOXELS || bytes.level()? != level {
            return Err("an object is not of the level where it is used");
        }
        if let Some(link) = self.known.get(&id) {
            return Ok(*link);
        }
        let link = self.node(&mut bytes, level, true)?;
        bytes.end()?;
        self.known.insert(id, link);
        Ok(link)
    }

    fn node(&mut self, bytes: &mut Bytes, level: i32, top: bool) -> Result<Link> {
        let apart = !top && level % 2 == 0;
        match bytes.u8()? {
            0 if top => Ok(Link::EMPTY),
            1 => {
                let material = bytes.u16()?;
                Ok(self.tree.solid(material))
            }
            2 if !apart => {
                if level <= self.unit {
                    return Err("the world has cells smaller than it says");
                }
                let mask = bytes.u8()?;
                let mut children = [Link::EMPTY; 8];
                for (i, child) in children.iter_mut().enumerate() {
                    if mask >> i & 1 == 1 {
                        *child = self.node(bytes, level - 1, false)?;
                    }
                }
                let plain = |c: &Link| *c == Link::EMPTY || self.tree.children(*c).is_none();
                if children.iter().all(|c| *c == children[0]) && plain(&children[0]) {
                    return Err("a divided cell of the world is all alike");
                }
                Ok(self.tree.branch(children))
            }
            8 if apart && level > self.unit => {
                let id = bytes.id()?;
                // The look is worked out from the cells.
                bytes.take(23)?;
                self.object(id, level)
            }
            7 | 9 | 10 => Err("the world has shaped cells, which are not drawn yet"),
            _ => Err("the world has an unknown kind of cell"),
        }
    }
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self
            .0
            .split_at_checked(count)
            .ok_or("the world file is cut short")?;
        self.0 = rest;
        Ok(taken)
    }

    fn end(&self) -> Result<()> {
        let end = self.0.is_empty();
        end.then_some(())
            .ok_or("the world file has bytes left over")
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        let bytes = self.take(2)?.try_into().expect("2 bytes");
        Ok(u16::from_le_bytes(bytes))
    }

    fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?.try_into().expect("4 bytes");
        Ok(u32::from_le_bytes(bytes))
    }

    fn id(&mut self) -> Result<Id> {
        Ok(self.take(32)?.try_into().expect("32 bytes"))
    }

    /// In the shortest form only, so that a level has one.
    fn level(&mut self) -> Result<i32> {
        let mut value = 0u64;
        for i in 0..5 {
            let byte = self.u8()?;
            value |= ((byte & 127) as u64) << (7 * i);
            if byte < 128 {
                let short = i == 0 || byte > 0;
                let value = u32::try_from(value).ok().filter(|_| short);
                let value = value.ok_or("a level of the world is malformed")?;
                return Ok((value >> 1) as i32 ^ -((value & 1) as i32));
            }
        }
        Err("a level of the world is malformed")
    }
}
