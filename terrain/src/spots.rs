//! Where things can stand in towns: in rooms, gardens, parks, on squares and beside streets. As
//! what is built, all of it follows from the seed and the place, so that a game can furnish a
//! town and find the same spots again.

use crate::{
    city::{BAY, FLOOR, SHOP, STAIRS, THICK},
    terrain::METRE,
};

/// What a spot is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Where {
    Room,
    Shop,
    Garden,
    Park,
    Square,
    Street,
}

impl Where {
    pub fn name(self) -> &'static str {
        match self {
            Self::Room => "room",
            Self::Shop => "shop",
            Self::Garden => "garden",
            Self::Park => "park",
            Self::Square => "square",
            Self::Street => "street",
        }
    }
}

/// What is beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum By {
    /// Its back is to a wall without a window or door behind it, or with a window above.
    Wall,
    Window,
    /// Free on all sides.
    Open,
}

impl By {
    pub fn name(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Window => "window",
            Self::Open => "open",
        }
    }
}

/// A free box on a floor or on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub kind: Where,
    pub by: By,
    /// The middle of its floor. In metres: in a block from the middle of the city and the height of
    /// its streets, and else from the corner of the world and the sea.
    pub at: [f64; 3],
    /// Where the front of a thing goes, in degrees: 0 is north (-z), and 90 is west (-x).
    pub turn: i32,
    /// How wide it is from side to side, how high, and how deep from front to back, in metres.
    pub size: [f64; 3],
    /// 0 is at the ground.
    pub storey: i32,
    /// Which room of its block it is in, if it is indoors.
    pub room: Option<i32>,
}

/// The direction to a side: -x, +x, -z or +z.
pub(crate) fn turn_to(side: usize) -> i32 {
    [90, 270, 0, 180][side]
}

fn metres(cells: i32) -> f64 {
    f64::from(cells) / f64::from(METRE)
}

/// From a wall things are so far, in finest cells.
const GAP: i32 = 1;

/// Those in a house with rooms, a box in finest cells, with its door on a side. Its rooms are
/// numbered from `first`.
pub(crate) fn rooms(
    first: i32,
    low: [i32; 3],
    high: [i32; 3],
    door: usize,
    has_shop: bool,
    is_flat: bool,
) -> Vec<Spot> {
    let (depth, along) = if door < 2 { (0, 2) } else { (2, 0) };
    let long = high[along] - low[along];
    let bays = long / BAY;
    // As in `Part::room`: a wall between two rooms, and a way past the stairs at the back.
    let between = (long - bays * BAY) / 2 + bays / 2 * BAY;
    let near = STAIRS[1] + 14;
    let far = high[depth] - low[depth] - THICK - GAP;
    let mut spots = Vec::new();
    if far - near < METRE {
        return spots;
    }
    let base = if has_shop { SHOP } else { 0 };
    let tall = high[1] - low[1] - if is_flat { METRE } else { 0 };
    let storeys = (tall - base) / FLOOR + i32::from(has_shop);
    let (left, right) = (
        [THICK + GAP, between - GAP],
        [between + 2 + GAP, long - THICK - GAP],
    );
    for storey in 0..storeys {
        let is_shop = has_shop && storey == 0;
        let floor = match storey {
            _ if is_shop => 0,
            n => base + (n - i32::from(has_shop)) * FLOOR,
        };
        // Boards are two cells thick, but there are none under a shop.
        let from = floor + if is_shop { 0 } else { 2 };
        let ceiling = floor + if is_shop { SHOP } else { FLOOR };
        // `a` goes along the front and `b` from the back to it.
        let mut put = |by: By, a: [i32; 2], b: [i32; 2], front: usize, end: i32| {
            let sizes = [a[1] - a[0], b[1] - b[0]];
            if sizes.iter().any(|v| *v < METRE / 2) {
                return;
            }
            let place = |axis: usize| {
                if axis == along {
                    metres(2 * low[along] + a[0] + a[1]) / 2.0
                } else if door.is_multiple_of(2) {
                    metres(2 * high[depth] - b[0] - b[1]) / 2.0
                } else {
                    metres(2 * low[depth] + b[0] + b[1]) / 2.0
                }
            };
            let across = front / 2 == along / 2;
            let [wide, deep] = if across { [sizes[1], sizes[0]] } else { sizes };
            spots.push(Spot {
                kind: if is_shop { Where::Shop } else { Where::Room },
                by,
                at: [place(0), metres(low[1] + from), place(2)],
                turn: turn_to(front),
                size: [wide, ceiling - 2 - from, deep].map(metres),
                storey,
                room: Some(first + 2 * storey + end),
            });
        };
        // Sides of the house along the front, and to its back.
        let [to_low, to_high] = if along == 0 { [0, 1] } else { [2, 3] };
        let to_back = door ^ 1;
        const DEEP: i32 = 10;
        for (room, [end, front]) in [(left, [0, to_high]), (right, [1, to_low])] {
            let wide = room[1] - room[0];
            if wide < 2 * METRE {
                continue;
            }
            // Against the wall at the end of the house.
            let a = if end == 0 {
                [room[0], room[0] + DEEP]
            } else {
                [room[1] - DEEP, room[1]]
            };
            put(By::Wall, a, [near, far - DEEP], front, end as i32);
            // In the middle of what is left, with a way around it.
            let a = if end == 0 {
                [a[1] + 5, room[1] - 5]
            } else {
                // The door to the street opens there.
                [room[0] + 5, a[0] - 5]
            };
            put(By::Open, a, [near + 3, far - DEEP - 5], to_back, end as i32);
            // Under the windows of the front, but not before the door.
            let a = if end == 0 {
                room
            } else {
                [room[0] + BAY, room[1]]
            };
            put(By::Window, a, [far - DEEP + 2, far], to_back, end as i32);
        }
    }
    spots
}
