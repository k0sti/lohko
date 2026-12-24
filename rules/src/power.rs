//! Which parts are connected, and what power does in them. Parts that touch are one network if
//! power goes through them. Wires are such parts.

/// A box of cells: its lowest one, and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub at: [i32; 3],
    pub size: [i32; 3],
}

impl Cells {
    /// How many cells two boxes have in common along an axis. 0 if they only meet, and less if
    /// there is something between.
    fn common(&self, other: &Self, axis: usize) -> i32 {
        let end = |c: &Self| c.at[axis] + c.size[axis];
        end(self).min(end(other)) - self.at[axis].max(other.at[axis])
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        (0..3).all(|axis| self.common(other, axis) > 0)
    }

    /// Side against side. Edges and corners are not enough.
    pub fn touches(&self, other: &Self) -> bool {
        let common = [0, 1, 2].map(|axis| self.common(other, axis));
        common.iter().filter(|c| **c == 0).count() == 1 && common.iter().all(|c| *c >= 0)
    }

    pub fn middle(&self) -> [f64; 3] {
        [0, 1, 2].map(|i| f64::from(self.at[i]) + f64::from(self.size[i]) / 2.0)
    }
}

fn pairs(cells: &[Cells]) -> impl Iterator<Item = (usize, usize)> {
    let all = (0..cells.len()).flat_map(|i| (0..i).map(move |j| (j, i)));
    all.filter(|(j, i)| cells[*j].touches(&cells[*i]))
}

/// Do all hold together by their sides?
pub fn in_one_piece(cells: &[Cells]) -> bool {
    together(cells.len(), pairs(cells)).iter().all(|n| *n == 0)
}

/// The networks of parts, some of which let power through. The others get it from the first
/// they touch that does, and do not pass it on.
pub fn networks(cells: &[Cells], conducts: &[bool]) -> Vec<usize> {
    let through = pairs(cells).filter(|(a, b)| conducts[*a] && conducts[*b]);
    let mut of = together(cells.len(), through);
    for i in (0..cells.len()).filter(|i| !conducts[*i]) {
        let from = (0..cells.len()).find(|j| conducts[*j] && cells[*j].touches(&cells[i]));
        of[i] = from.map_or(i, |j| of[j]);
    }
    of
}

/// Which of so many are together, by the pairs that are joined. Each has the number of the
/// first one it is together with.
pub fn together(count: usize, pairs: impl IntoIterator<Item = (usize, usize)>) -> Vec<usize> {
    fn first(of: &mut [usize], mut i: usize) -> usize {
        while of[i] != i {
            of[i] = of[of[i]];
            i = of[i];
        }
        i
    }
    let mut of: Vec<usize> = (0..count).collect();
    for (a, b) in pairs {
        let (a, b) = (first(&mut of, a), first(&mut of, b));
        of[a.max(b)] = a.min(b);
    }
    (0..count).map(|i| first(&mut of, i)).collect()
}

/// What a part has to do with power, in watts and joules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Battery {
        charge: f64,
        /// How much more it could hold.
        room: f64,
        /// The most it gives or takes.
        power: f64,
    },
    /// Gives this much now.
    Generator {
        power: f64,
    },
    /// Turns power into drive for propellers.
    Engine {
        power: f64,
    },
    /// Needs drive.
    Propeller {
        wants: f64,
    },
    /// Needs power, and no engine.
    Thruster {
        wants: f64,
    },
    None,
}

/// What a part did in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Did {
    /// It is in a network with a generator that runs or a battery that is not empty.
    pub live: bool,
    /// The part of what it wanted that it got, 0 to 1.
    pub got: f64,
    /// Joules that left it, if it is a battery. Less than 0 if it was charged.
    pub spent: f64,
}

/// Let power flow for some seconds. Batteries give what generators can not, and are charged with
/// what is left over. `network` has the number of the network of each part.
pub fn flow(roles: &[Role], network: &[usize], seconds: f64) -> Vec<Did> {
    #[derive(Clone, Copy, Default)]
    struct Sum {
        /// The most that batteries give.
        most: f64,
        /// The most that batteries take.
        takes: f64,
        generators: f64,
        engines: f64,
        propellers: f64,
        thrusters: f64,
    }
    let gives = |charge: f64, power: f64| power.min(charge / seconds);
    let mut sums = vec![Sum::default(); roles.len()];
    for (role, n) in roles.iter().zip(network) {
        let sum = &mut sums[*n];
        match *role {
            Role::Battery {
                charge,
                room,
                power,
            } => {
                sum.most += gives(charge, power);
                sum.takes += gives(room, power);
            }
            Role::Generator { power } => sum.generators += power,
            Role::Engine { power } => sum.engines += power,
            Role::Propeller { wants } => sum.propellers += wants,
            Role::Thruster { wants } => sum.thrusters += wants,
            Role::None => {}
        }
    }
    let part = |of: f64, all: f64| if all > 0.0 { (of / all).min(1.0) } else { 0.0 };
    let each = roles.iter().zip(network).map(|(role, n)| {
        let sum = sums[*n];
        let drive = sum.propellers.min(sum.engines);
        let wanted = drive + sum.thrusters;
        // All get less if there is not enough.
        let enough = part(sum.generators + sum.most, wanted);
        let (got, spent) = match *role {
            Role::Battery {
                charge,
                room,
                power,
            } => {
                let used = part((wanted - sum.generators).max(0.0), sum.most);
                let over = part((sum.generators - wanted).max(0.0), sum.takes);
                let given = (gives(charge, power) * used * seconds).min(charge);
                (0.0, given - (gives(room, power) * over * seconds).min(room))
            }
            Role::Propeller { wants } if wants > 0.0 => (enough * part(drive, sum.propellers), 0.0),
            Role::Thruster { wants } if wants > 0.0 => (enough, 0.0),
            _ => (0.0, 0.0),
        };
        Did {
            live: sum.generators + sum.most > 0.0,
            got,
            spent,
        }
    });
    each.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_touch_by_their_sides() {
        let cells = |at, size| Cells { at, size };
        let a = cells([0, 0, 0], [2, 1, 2]);
        assert!(a.touches(&cells([2, 0, 1], [1, 1, 1])));
        assert!(a.touches(&cells([0, 1, 0], [1, 1, 1])));
        assert!(!a.touches(&cells([2, 1, 0], [1, 1, 1])), "an edge");
        assert!(!a.touches(&cells([3, 0, 0], [1, 1, 1])), "a cell between");
        let within = cells([1, 0, 1], [1, 1, 1]);
        assert!(a.overlaps(&within) && !a.touches(&within));
    }

    #[test]
    fn pairs_make_networks() {
        assert_eq!(together(5, [(3, 4), (1, 3)]), [0, 1, 2, 1, 1]);
    }

    #[test]
    fn some_get_power_without_passing_it_on() {
        let row = [0, 1, 2, 3].map(|x| Cells {
            at: [x, 0, 0],
            size: [1, 1, 1],
        });
        assert_eq!(networks(&row, &[true, true, false, true]), [0, 0, 0, 3]);
        assert_eq!(networks(&row, &[false, false, false, true]), [0, 1, 3, 3]);
    }

    #[test]
    fn power_is_shared() {
        let battery = Role::Battery {
            charge: 100.0,
            room: 0.0,
            power: 10.0,
        };
        let propeller = Role::Propeller { wants: 10.0 };
        let engine = Role::Engine { power: 10.0 };
        // The engine is enough for half of what both want, and the last is not connected.
        let roles = [battery, engine, propeller, propeller, propeller];
        let did = flow(&roles, &[0, 0, 0, 0, 4], 2.0);
        assert_eq!(did[0].spent, 20.0);
        assert_eq!([did[2].got, did[3].got, did[4].got], [0.5, 0.5, 0.0]);
        assert_eq!([did[2].live, did[4].live], [true, false]);

        let did = flow(&[battery, propeller], &[0, 0], 1.0);
        assert_eq!((did[0].spent, did[1].got), (0.0, 0.0), "without an engine");
        let generator = Role::Generator { power: 4.0 };
        let half = Role::Battery {
            charge: 50.0,
            room: 5.0,
            power: 10.0,
        };
        let little = Role::Thruster { wants: 1.0 };
        let did = flow(&[generator, half, little], &[0; 3], 1.0);
        assert_eq!((did[1].spent, did[2].got), (-3.0, 1.0), "the rest charges");
        let did = flow(&[generator, half, little], &[0; 3], 10.0);
        assert_eq!(did[1].spent, -5.0, "no more than fits");
        let much = Role::Thruster { wants: 10.0 };
        let did = flow(&[generator, half, much], &[0; 3], 1.0);
        assert_eq!((did[1].spent, did[2].got), (6.0, 1.0), "both together");
        let thruster = Role::Thruster { wants: 40.0 };
        let did = flow(&[battery, thruster], &[0, 0], 20.0);
        assert_eq!(
            (did[0].spent, did[1].got),
            (100.0, 0.125),
            "until it is empty"
        );
    }
}
