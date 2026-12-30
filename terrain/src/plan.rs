//! What is built where in a city. The rule of [`crate::city`] asks a [`Plan`] about each block.
//! [`Round`] is the plan of cities that the seed invents. [`Drawn`] is a map of how much is
//! built and how high, from a drawing, a picture or anything else.

use crate::city::{City, Kind};

/// What is on a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Use {
    pub kind: Kind,
    /// Towers have at most so many floors, and at least half of them.
    pub floors: i32,
    /// The fewest and the most floors of houses in rows.
    pub rows: [i32; 2],
    /// Of a hundred gardens so many have a house.
    pub share: u32,
}

impl Use {
    fn usual(kind: Kind, floors: i32) -> Self {
        let (rows, share) = ([3, 6], 100);
        Self {
            kind,
            floors,
            rows,
            share,
        }
    }
}

/// Answers what is built on a block, if it is one of the city.
pub trait Plan: Send + Sync {
    fn built(&self, city: &City, block: [i32; 2]) -> Option<Use>;
}

/// No tower has more floors.
const MOST_FLOORS: f64 = 60.0;
/// So many of a hundred blocks are parks.
const PARKS: u32 = 9;

/// All follows from how far the middle is: towers, then rows of houses, then gardens.
pub struct Round;

impl Plan for Round {
    fn built(&self, city: &City, block: [i32; 2]) -> Option<Use> {
        // Blocks reach half their width beyond their middle.
        let far = city.away(block);
        let out = far / f64::from(city.radius - crate::city::PITCH[0]);
        let h = city.chance(block);
        let fray = f64::from(h >> 24) / 255.0;
        if out > 0.8 + 0.2 * fray {
            return None;
        }
        let out = out + 0.12 * (fray - 0.5);
        let kind = match () {
            _ if h % 100 < PARKS => Kind::Park,
            _ if out < 0.32 => Kind::Towers,
            _ if out < 0.68 => Kind::Rows,
            _ => Kind::Houses,
        };
        let high = (1.0 - 0.6 * (far / (0.32 * f64::from(city.radius)))).clamp(0.3, 1.0);
        // Small cities have lower ones.
        let high = high * (0.45 + 0.55 * f64::from(city.radius) / f64::from(crate::city::LARGEST));
        let floors = (high * MOST_FLOORS) as i32;
        Some(Use::usual(kind, floors))
    }
}

/// From this many people on, of 0 to 1, there are towers, and rows of houses.
const TOWERS: f64 = 0.62;
const ROWS: f64 = 0.36;

/// All follows from one number for each place: how many people live there. See [`crowd`].
pub struct Peopled;

/// How many people live at a place of a city, 0 to 1. `at` is in metres from its middle. Most
/// are in the middle, and it thins out to an edge that is not round.
pub fn crowd(city: &City, at: [f64; 2]) -> f64 {
    let wave = 0.6 * f64::from(city.radius) + 60.0;
    let lobes = crate::landscape::noise(at[0] / wave, at[1] / wave, city.seed);
    let out = at[0].hypot(at[1]) / f64::from(city.radius) * (1.0 + 0.6 * lobes);
    f64::from(city.people) / 100.0 * (1.0 - out * out).max(0.0)
}

impl Plan for Peopled {
    fn built(&self, city: &City, block: [i32; 2]) -> Option<Use> {
        // With all of its streets on the level ground.
        if block != [0, 0] && !city.has_room(block, crate::city::STREET) {
            return None;
        }
        let h = city.chance(block);
        let fray = f64::from(h >> 24) / 255.0;
        let people = crowd(city, city.offset(block).map(f64::from));
        if block != [0, 0] && people < 0.02 + 0.08 * fray {
            return None;
        }
        let people = people + 0.1 * (fray - 0.5) * people.min(0.5) * 2.0;
        let kind = match () {
            _ if people > 0.2 && h % 100 < PARKS => Kind::Park,
            _ if people > TOWERS => Kind::Towers,
            _ if people > ROWS => Kind::Rows,
            _ => Kind::Houses,
        };
        let high = ((people - TOWERS) / (1.0 - TOWERS)).clamp(0.0, 1.0);
        let most = 2 + ((people - ROWS) / (TOWERS - ROWS) * 4.0).clamp(0.0, 4.0) as i32;
        Some(Use {
            kind,
            floors: 6 + (high * (MOST_FLOORS - 6.0)) as i32,
            rows: [(most / 2).max(2), most],
            share: (people * 400.0).clamp(15.0, 100.0) as u32,
        })
    }
}

/// How a place is built.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Built {
    /// The share of its blocks that have something. From a half on all have.
    pub share: f32,
    /// In metres. Under 12 there are houses with gardens, under 25 rows of houses, and else
    /// towers.
    pub high: f32,
}

/// A map of what is built, of square cells.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub(crate) low: [i32; 2],
    pub(crate) cell: i32,
    pub(crate) across: usize,
    pub(crate) cells: Vec<Built>,
}

impl Drawn {
    /// From its low corner, in metres from the corner of the world, row by row along x. None if
    /// the cells don't fill whole rows, or are too small.
    pub fn new(low: [i32; 2], cell: i32, across: usize, cells: Vec<Built>) -> Option<Self> {
        let whole = across > 0 && cell > 0 && cells.len().is_multiple_of(across);
        whole.then_some(Self {
            low,
            cell,
            across,
            cells,
        })
    }

    fn at(&self, place: [i32; 2]) -> Built {
        let [x, z] = [0, 1].map(|a| (place[a] - self.low[a]).div_euclid(self.cell));
        let (Ok(x), Ok(z)) = (usize::try_from(x), usize::try_from(z)) else {
            return Built::default();
        };
        let cell = (x < self.across).then(|| self.cells.get(z * self.across + x));
        cell.flatten().copied().unwrap_or_default()
    }
}

impl Plan for Drawn {
    fn built(&self, city: &City, block: [i32; 2]) -> Option<Use> {
        let built = self.at(city.place(block));
        let h = city.chance(block);
        let fray = (h >> 24) as f32 / 256.0;
        if fray >= 2.0 * built.share || !city.reaches(block) {
            return None;
        }
        let kind = match () {
            _ if h % 100 < PARKS => Kind::Park,
            _ if built.high >= 25.0 => Kind::Towers,
            _ if built.high >= 12.0 => Kind::Rows,
            _ => Kind::Houses,
        };
        let floors = (f64::from(built.high) / 3.0).clamp(3.0, MOST_FLOORS) as i32;
        Some(Use::usual(kind, floors))
    }
}
