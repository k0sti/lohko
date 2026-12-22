//! Finds equal models and equal groups of cells, and keeps one of each.

use std::{
    collections::{HashMap, HashSet},
    hash::{BuildHasherDefault, Hash, Hasher},
    sync::Arc,
};

use crate::{Cell, Function, Model, Payload, PolygonModel, Transform, cell::Detail};

/// Which turned copies count as equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symmetry {
    /// Only those in the same orientation.
    None,
    /// The eight orientations that keep +Y up. Contents turned otherwise are
    /// kept, but equal ones may be missed.
    Upright,
    /// All 48.
    All,
}

impl Symmetry {
    /// The identity comes first.
    pub(crate) fn group(self) -> Vec<Transform> {
        match self {
            Self::None => vec![Transform::IDENTITY],
            Self::Upright => Transform::upright().collect(),
            Self::All => Transform::all().collect(),
        }
    }
}

/// Canonical models and groups of eight cells. Of everything equal up to the
/// chosen symmetry, one form is stored, and cells refer to it with a
/// [`Transform`].
///
/// Cells from a pool work without it. Only cells shared through the same pool
/// share with each other.
pub struct Pool {
    model_group: Vec<Transform>,
    cell_group: Vec<Transform>,
    models: HashSet<Arc<PolygonModel>>,
    groups: HashSet<Shared, BuildHasherDefault<Mix>>,
    functions: HashSet<Arc<Function>>,
    /// Of everything in the three sets, by address.
    known: KnownParts,
    last_id: u32,
}

#[derive(Clone, Copy)]
struct Known {
    /// Gives an order that does not depend on addresses. Contents have lower
    /// ids than what contains them.
    id: u32,
    /// Bit per transform that leaves it as it is.
    symmetries: u64,
}

impl Known {
    /// The first of the transforms that look the same.
    fn simplest(self, t: Transform) -> Transform {
        let mut simplest = t;
        // The lowest bit is the identity.
        let mut rest = self.symmetries & !1;
        while rest != 0 {
            let same = Transform::from_code(rest.trailing_zeros() as u8);
            simplest = simplest.min(t.after(same.expect("48 bits")));
            rest &= rest - 1;
        }
        simplest
    }
}

impl Pool {
    /// Looking for turned cells takes several times longer than for turned
    /// models, and usually saves less.
    pub fn new(models: Symmetry, cells: Symmetry) -> Self {
        Self {
            model_group: models.group(),
            cell_group: cells.group(),
            models: HashSet::new(),
            groups: HashSet::default(),
            functions: HashSet::new(),
            known: HashMap::default(),
            last_id: 0,
        }
    }

    /// Distinct models.
    pub fn models(&self) -> usize {
        self.models.len()
    }

    /// Distinct groups of eight cells.
    pub fn groups(&self) -> usize {
        self.groups.len()
    }

    /// The same cell, made of shared parts.
    pub fn share(&mut self, cell: &Cell) -> Cell {
        self.share_cell(cell, &mut Seen::default())
    }

    fn share_cell(&mut self, cell: &Cell, seen: &mut Seen) -> Cell {
        let payload = match &cell.payload {
            Payload::Model(model) => Payload::Model(self.share_model(model)),
            other => other.clone(),
        };
        let detail = match &cell.detail {
            Detail::None => Detail::None,
            Detail::Cells(cells, turn) => {
                let (cells, back) = self.share_group(cells, seen);
                let turn = self.known[&address(&cells)].simplest(turn.after(back));
                Detail::Cells(cells, turn)
            }
            Detail::Function(function, turn) => {
                if !self.functions.contains(function) {
                    self.functions.insert(function.clone());
                    self.know(address(function), &[Transform::IDENTITY]);
                }
                Detail::Function(
                    self.functions.get(function).expect("just added").clone(),
                    *turn,
                )
            }
        };
        Cell { payload, detail }
    }

    /// The same model with a shared shape.
    pub fn share_model(&mut self, model: &Model) -> Model {
        let mut model = model.clone();
        if !self.known.contains_key(&address(&model.shape)) {
            let (shape, turn) = self.add_shape(&model.shape);
            model.transform = model.transform.after(turn);
            model.shape = shape;
        }
        model.transform = self.known[&address(&model.shape)].simplest(model.transform);
        model
    }

    /// The canonical form of a shape, and the turn from it to the given one.
    fn add_shape(&mut self, shape: &PolygonModel) -> (Arc<PolygonModel>, Transform) {
        let mut best: Option<(PolygonModel, Vec<Transform>)> = None;
        for &by in &self.model_group {
            let mut turned = shape.turned(by);
            turned.sort();
            let order = best.as_ref().map(|(best, _)| {
                (turned.filled_sides, &turned.triangles).cmp(&(best.filled_sides, &best.triangles))
            });
            match (order, &mut best) {
                (Some(std::cmp::Ordering::Greater), _) => {}
                (Some(std::cmp::Ordering::Equal), Some((_, ways))) => ways.push(by),
                _ => best = Some((turned, vec![by])),
            }
        }
        let (canonical, ways) = best.expect("groups have the identity");
        let back = ways[0].inverse();
        if let Some(shape) = self.models.get(&canonical) {
            return (shape.clone(), back);
        }
        let shape = Arc::new(canonical);
        self.models.insert(shape.clone());
        self.know(address(&shape), &ways);
        (shape, back)
    }

    fn share_group(
        &mut self,
        group: &Arc<[Cell; 8]>,
        seen: &mut Seen,
    ) -> (Arc<[Cell; 8]>, Transform) {
        // Without this, a cell that repeats at every level would take forever.
        let repeats = Arc::strong_count(group) > 1;
        if repeats && let Some(done) = seen.get(&address(group)) {
            return done.clone();
        }
        let done = self.add_group(group, seen);
        if repeats {
            seen.insert(address(group), done.clone());
        }
        done
    }

    fn add_group(
        &mut self,
        group: &Arc<[Cell; 8]>,
        seen: &mut Seen,
    ) -> (Arc<[Cell; 8]>, Transform) {
        // Equal to a shared one as it stands: no need to look inside.
        if let Some(Shared(found)) = self.groups.get(&Shared(group.clone())) {
            return (found.clone(), Transform::IDENTITY);
        }
        let cells = std::array::from_fn(|i| self.share_cell(&group[i], seen));
        let (cells, ways) = self.canonical(cells);
        let back = ways[0].inverse();
        if cells.iter().map(parts).eq(group.iter().map(parts)) {
            // Its own canonical form, and new.
            self.groups.insert(Shared(group.clone()));
            self.know(address(group), &ways);
            return (group.clone(), back);
        }
        let candidate = Shared(Arc::new(cells));
        if let Some(Shared(found)) = self.groups.get(&candidate) {
            return (found.clone(), back);
        }
        let shared = candidate.0.clone();
        self.groups.insert(candidate);
        self.know(address(&shared), &ways);
        (shared, back)
    }

    /// The lowest of all turned forms of eight shared cells, and every
    /// transform that gives it.
    fn canonical(&self, cells: [Cell; 8]) -> ([Cell; 8], Vec<Transform>) {
        if self.cell_group.len() == 1 {
            return (cells, vec![Transform::IDENTITY]);
        }
        let parts = cells.each_ref().map(|cell| self.part(cell));
        let mut best = [u128::MAX; 8];
        let mut ways = Vec::new();
        for &by in &self.cell_group {
            let inverse = by.inverse();
            let mut lower = false;
            for octant in 0..8 {
                let key = parts[inverse.octant(octant as u8) as usize].key(by);
                if !lower && key > best[octant] {
                    break;
                }
                if key < best[octant] && !lower {
                    lower = true;
                    ways.clear();
                }
                best[octant] = key;
                if octant == 7 {
                    ways.push(by);
                }
            }
        }
        let by = ways[0];
        let inverse = by.inverse();
        let turned = std::array::from_fn(|octant| {
            let from = inverse.octant(octant as u8) as usize;
            let mut cell = cells[from].turned(by);
            if let Payload::Model(model) = &mut cell.payload {
                model.transform = parts[from].model.simplest(model.transform);
            }
            if let Detail::Cells(_, turn) | Detail::Function(_, turn) = &mut cell.detail {
                *turn = parts[from].detail.simplest(*turn);
            }
            cell
        });
        (turned, ways)
    }

    fn part(&self, cell: &Cell) -> Part {
        const NOTHING: Known = Known {
            id: 0,
            symmetries: 1,
        };
        let (kind, material, model, model_turn) = match &cell.payload {
            Payload::Empty => (0, 0, NOTHING, None),
            Payload::Voxel(m) => (1, *m, NOTHING, None),
            Payload::Model(m) => {
                let known = self.known[&address(&m.shape)];
                (2, m.material, known, Some(m.transform))
            }
        };
        let (detail, detail_turn) = match &cell.detail {
            Detail::None => (NOTHING, None),
            Detail::Cells(cells, turn) => (self.known[&address(cells)], Some(*turn)),
            Detail::Function(f, turn) => (self.known[&address(f)], Some(*turn)),
        };
        Part {
            fixed: (kind << 16 | material as u128) << 64
                | (model.id as u128) << 32
                | detail.id as u128,
            model,
            model_turn,
            detail,
            detail_turn,
        }
    }

    fn know(&mut self, address: usize, ways: &[Transform]) {
        self.last_id = self.last_id.checked_add(1).expect("fewer than 2^32 parts");
        let back = ways[0].inverse();
        let symmetries = ways
            .iter()
            .map(|way| 1u64 << way.after(back).code())
            .fold(0, |all, bit| all | bit);
        let id = self.last_id;
        self.known.insert(address, Known { id, symmetries });
    }

    /// Forget everything that no cell outside the pool uses.
    pub fn sweep(&mut self) {
        // What contains others goes first and lets go of them.
        let mut groups: Vec<_> = self.groups.drain().collect();
        groups.sort_unstable_by_key(|g| std::cmp::Reverse(self.known[&address(&g.0)].id));
        for group in groups {
            if Arc::strong_count(&group.0) > 1 {
                self.groups.insert(group);
            } else {
                self.known.remove(&address(&group.0));
            }
        }
        sweep(&mut self.functions, &mut self.known);
        sweep(&mut self.models, &mut self.known);
    }
}

type KnownParts = HashMap<usize, Known, BuildHasherDefault<Mix>>;

fn sweep<T: Eq + Hash>(parts: &mut HashSet<Arc<T>>, known: &mut KnownParts) {
    parts.retain(|part| {
        let used = Arc::strong_count(part) > 1;
        if !used {
            known.remove(&address(part));
        }
        used
    });
}

/// Shared forms of groups met in one call, by the address of the original,
/// which stays alive meanwhile.
type Seen = HashMap<usize, (Arc<[Cell; 8]>, Transform), BuildHasherDefault<Mix>>;

/// What decides the place of a cell among the turned forms of its group.
struct Part {
    fixed: u128,
    model: Known,
    model_turn: Option<Transform>,
    detail: Known,
    detail_turn: Option<Transform>,
}

impl Part {
    fn key(&self, by: Transform) -> u128 {
        let turn = |known: Known, t: Option<Transform>| {
            t.map_or(0, |t| known.simplest(by.after(t)).code()) as u128
        };
        self.fixed << 16
            | turn(self.model, self.model_turn) << 8
            | turn(self.detail, self.detail_turn)
    }
}

fn address<T>(shared: &Arc<T>) -> usize {
    Arc::as_ptr(shared) as usize
}

/// Compares cells one level deep, and what they contain by address.
struct Shared(Arc<[Cell; 8]>);

fn parts(cell: &Cell) -> [u64; 3] {
    let (kind, material, model, turn) = match &cell.payload {
        Payload::Empty => (0, 0, 0, 0),
        Payload::Voxel(m) => (1, *m, 0, 0),
        Payload::Model(m) => (2, m.material, address(&m.shape), m.transform.code()),
    };
    let (detail, detail_turn) = match &cell.detail {
        Detail::None => (0, 0),
        Detail::Cells(cells, turn) => (address(cells), turn.code()),
        Detail::Function(f, turn) => (address(f), turn.code()),
    };
    [
        kind << 32 | (material as u64) << 16 | (turn as u64) << 8 | detail_turn as u64,
        model as u64,
        detail as u64,
    ]
}

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || self
                .0
                .iter()
                .zip(other.0.iter())
                .all(|(a, b)| parts(a) == parts(b))
    }
}

impl Eq for Shared {}

impl Hash for Shared {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0
            .iter()
            .flat_map(parts)
            .for_each(|part| state.write_u64(part));
    }
}

/// A quick hash for addresses and small numbers.
#[derive(Default)]
pub(crate) struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        // The table uses the high and the low bits.
        self.0 ^ self.0 >> 32
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&b| self.write_u64(b.into()));
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }
}
