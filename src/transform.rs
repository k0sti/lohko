//! The 48 ways a cube maps onto itself.

/// A turn or flip of a cube: axis `i` of the content goes to axis `axes()[i]`,
/// and then the axes in `flips()` are reversed.
///
/// The code is six permutations of the axes times eight sets of flips, as in
/// the shapes of IO World Core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Transform {
    /// An enum leaves the compiler unused values to pack cells with.
    axes: Axes,
    flips: u8,
}

/// Index in [`PERMUTATIONS`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
enum Axes {
    #[default]
    Xyz,
    Xzy,
    Yxz,
    Yzx,
    Zxy,
    Zyx,
}

const COUNT: usize = 48;
/// Table length: a mask then replaces the bounds check.
const TABLE: usize = 64;
const PERMUTATIONS: [[u8; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

/// By code.
const ALL: [Transform; COUNT] = {
    use Axes::*;
    let axes = [Xyz, Xzy, Yxz, Yzx, Zxy, Zyx];
    let mut all = [Transform::IDENTITY; COUNT];
    let mut t = 0;
    while t < COUNT {
        all[t] = Transform {
            axes: axes[t >> 3],
            flips: (t & 7) as u8,
        };
        t += 1;
    }
    all
};

/// Move bit `i` to bit `axes[i]`.
const fn permute(bits: u8, axes: [u8; 3]) -> u8 {
    (bits & 1) << axes[0] | (bits >> 1 & 1) << axes[1] | (bits >> 2 & 1) << axes[2]
}

/// Where each octant goes, by code.
static OCTANTS: [[u8; 8]; TABLE] = {
    let mut table = [[0; 8]; TABLE];
    let mut t = 0;
    while t < COUNT {
        let mut octant = 0;
        while octant < 8 {
            table[t][octant] = permute(octant as u8, PERMUTATIONS[t >> 3]) ^ (t & 7) as u8;
            octant += 1;
        }
        t += 1;
    }
    table
};

/// `AFTER[a][b]` does `b` first, then `a`.
static AFTER: [[Transform; TABLE]; TABLE] = {
    let mut table = [[Transform::IDENTITY; TABLE]; TABLE];
    let mut a = 0;
    while a < COUNT {
        let outer = PERMUTATIONS[a >> 3];
        let mut b = 0;
        while b < COUNT {
            let inner = PERMUTATIONS[b >> 3];
            let axes = [
                outer[inner[0] as usize],
                outer[inner[1] as usize],
                outer[inner[2] as usize],
            ];
            // The first two axes tell the permutations apart.
            let mut p = 0;
            while PERMUTATIONS[p][0] != axes[0] || PERMUTATIONS[p][1] != axes[1] {
                p += 1;
            }
            let flips = permute((b & 7) as u8, outer) ^ (a & 7) as u8;
            table[a][b] = ALL[p << 3 | flips as usize];
            b += 1;
        }
        a += 1;
    }
    table
};

static INVERSE: [Transform; TABLE] = {
    let mut table = [Transform::IDENTITY; TABLE];
    let mut a = 0;
    while a < COUNT {
        let mut b = 0;
        while AFTER[a][b].code() != 0 {
            b += 1;
        }
        table[a] = ALL[b];
        a += 1;
    }
    table
};

/// Where each side goes, by code.
static SIDES: [[u8; 8]; TABLE] = {
    let mut table = [[0; 8]; TABLE];
    let mut t = 0;
    while t < COUNT {
        let mut side = 0;
        while side < 6 {
            let axis = PERMUTATIONS[t >> 3][side / 2];
            table[t][side] = axis * 2 + ((side as u8 ^ t as u8 >> axis) & 1);
            side += 1;
        }
        t += 1;
    }
    table
};

impl Transform {
    pub const IDENTITY: Self = Self {
        axes: Axes::Xyz,
        flips: 0,
    };

    /// None unless `axes` is a permutation of 0, 1 and 2.
    pub fn new(axes: [u8; 3], flips: [bool; 3]) -> Option<Self> {
        let p = PERMUTATIONS.iter().position(|p| *p == axes)?;
        let flips = (0..3).map(|a| (flips[a] as u8) << a).sum::<u8>();
        Some(ALL[p << 3 | flips as usize])
    }

    /// All 48.
    pub fn all() -> impl Iterator<Item = Self> {
        ALL.into_iter()
    }

    /// The eight that keep +Y up.
    pub fn upright() -> impl Iterator<Item = Self> {
        Self::all().filter(|t| t.side(3) == 3)
    }

    /// From 0 to 47.
    pub const fn code(self) -> u8 {
        (self.axes as u8) << 3 | self.flips
    }

    pub fn from_code(code: u8) -> Option<Self> {
        ALL.get(code as usize).copied()
    }

    pub fn axes(self) -> [u8; 3] {
        PERMUTATIONS[self.axes as usize]
    }

    pub fn flips(self) -> [bool; 3] {
        [0, 1, 2].map(|a| self.flips >> a & 1 == 1)
    }

    /// First `inner`, then this.
    pub fn after(self, inner: Self) -> Self {
        AFTER[self.index()][inner.index()]
    }

    pub fn inverse(self) -> Self {
        INVERSE[self.index()]
    }

    /// Does it swap left and right hands? Then triangles change winding.
    pub fn mirrors(self) -> bool {
        let odd = matches!(self.axes, Axes::Xzy | Axes::Yxz | Axes::Zyx);
        odd ^ (self.flips.count_ones() % 2 == 1)
    }

    /// Where an octant (below 8) goes.
    pub fn octant(self, octant: u8) -> u8 {
        OCTANTS[self.index()][octant as usize]
    }

    /// Where a side (-X, +X, -Y, +Y, -Z, +Z) goes.
    pub fn side(self, side: u8) -> u8 {
        SIDES[self.index()][side as usize]
    }

    /// Where a point goes in a cube that spans 0 to `size`.
    pub fn point(self, point: [u16; 3], size: u16) -> [u16; 3] {
        // Take each axis from where the inverse sends it.
        let from = self.inverse().axes();
        let flips = self.flips();
        [0, 1, 2].map(|a| {
            let value = point[from[a] as usize];
            if flips[a] { size - value } else { value }
        })
    }

    fn index(self) -> usize {
        self.code() as usize % TABLE
    }
}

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
