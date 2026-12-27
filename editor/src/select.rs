//! What is selected in a layer: boxes and single blocks, added and taken away.

use std::{collections::HashSet, rc::Rc};

use lohko_app::{App, Brick, Id};

use crate::shapes::{Voxel, corner};

#[derive(Clone, Debug, PartialEq)]
pub enum Region {
    /// From the lowest corner up to but without the highest.
    Box([Voxel; 2]),
    Cells(Rc<HashSet<(u8, Voxel)>>, [Voxel; 2]),
}

impl Region {
    pub fn cells(cells: HashSet<(u8, Voxel)>) -> Option<Self> {
        let mut all = cells.iter();
        let (level, at) = all.next()?;
        let first = [*at, at.map(|v| v + (1 << level))];
        let bounds = all.fold(first, |bounds, (level, at)| {
            around(bounds, [*at, at.map(|v| v + (1 << level))])
        });
        Some(Self::Cells(Rc::new(cells), bounds))
    }

    pub fn bounds(&self) -> [Voxel; 2] {
        match self {
            Self::Box(bounds) | Self::Cells(_, bounds) => *bounds,
        }
    }

    fn has(&self, at: Voxel) -> bool {
        let [low, high] = self.bounds();
        (0..3).all(|a| (low[a]..high[a]).contains(&at[a]))
            && match self {
                Self::Box(_) => true,
                Self::Cells(cells, _) => {
                    (0..=8).any(|level| cells.contains(&(level, corner(at, level))))
                }
            }
    }
}

fn around([a, b]: [Voxel; 2], [c, d]: [Voxel; 2]) -> [Voxel; 2] {
    [
        std::array::from_fn(|i| a[i].min(c[i])),
        std::array::from_fn(|i| b[i].max(d[i])),
    ]
}

/// How something new changes what is selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    New,
    Add,
    Take,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub layer: Id,
    /// In their order. False takes away from those before.
    pub parts: Vec<(bool, Region)>,
}

impl Selection {
    pub fn new(layer: Id, region: Region) -> Self {
        Self {
            layer,
            parts: vec![(true, region)],
        }
    }

    pub fn joined(old: Option<Self>, layer: Id, region: Region, how: Join) -> Option<Self> {
        match (old.filter(|o| o.layer == layer), how) {
            (Some(mut old), Join::Add) => {
                old.parts.push((true, region));
                Some(old)
            }
            (Some(mut old), Join::Take) => {
                old.parts.push((false, region));
                Some(old)
            }
            (None, Join::Take) => None,
            _ => Some(Self::new(layer, region)),
        }
    }

    /// The box if it is one, so that its sides can be moved.
    pub fn as_box(&self) -> Option<[Voxel; 2]> {
        match self.parts.as_slice() {
            [(true, Region::Box(bounds))] => Some(*bounds),
            _ => None,
        }
    }

    pub fn bounds(&self) -> [Voxel; 2] {
        let all = self.parts.iter().filter(|p| p.0).map(|p| p.1.bounds());
        all.reduce(around).unwrap_or_default()
    }

    pub fn has(&self, at: Voxel) -> bool {
        let part = self.parts.iter().rev().find(|(_, region)| region.has(at));
        part.is_some_and(|(adds, _)| *adds)
    }

    /// Is the middle of a cell in it?
    pub fn has_cell(&self, at: Voxel, level: u8) -> bool {
        self.has(at.map(|v| v + (1 << level) / 2))
    }

    /// The blocks in it, or None if there are more than so many around.
    pub fn bricks(&self, app: &App, most: usize) -> Option<Vec<Brick>> {
        let mut all = app.bricks(self.layer, self.bounds(), most)?;
        all.retain(|b| self.has_cell(b.at, b.level));
        Some(all)
    }

    /// As it is after its blocks have moved.
    pub fn moved(&self, by: Voxel) -> Self {
        let to = |at: Voxel| std::array::from_fn(|a| at[a] + by[a]);
        let parts = self.parts.iter().map(|(adds, region)| {
            let region = match region {
                Region::Box(bounds) => Region::Box(bounds.map(to)),
                Region::Cells(cells, bounds) => {
                    let cells = cells.iter().map(|(level, at)| (*level, to(*at)));
                    Region::Cells(Rc::new(cells.collect()), bounds.map(to))
                }
            };
            (*adds, region)
        });
        Self {
            layer: self.layer,
            parts: parts.collect(),
        }
    }
}
