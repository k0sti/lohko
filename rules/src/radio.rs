//! How far radio goes. It is a simple formula of distance, band, and the ground in the way, and
//! no simulation of waves.

/// A kind of wave, by what an antenna can send in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Band {
    /// Far and past hills, but only simple commands.
    Long,
    /// Commands, and what sensors say.
    Medium,
    /// Pictures, where the view is clear.
    Short,
}

impl Band {
    pub fn of(data: f64) -> Self {
        match data {
            d if d >= 100.0 => Self::Short,
            d if d >= 10.0 => Self::Medium,
            _ => Self::Long,
        }
    }

    /// Metres of ground that take away as much as the whole way through air does.
    fn through(self) -> f64 {
        match self {
            Self::Long => 100.0,
            Self::Medium => 10.0,
            Self::Short => 0.5,
        }
    }
}

/// Something that sends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sender {
    pub band: Band,
    /// Metres in the open.
    pub range: f64,
}

impl Sender {
    /// How well it is heard, from 1 beside it to 0 where it is not, with so many metres of
    /// ground on the way.
    pub fn heard(&self, metres: f64, ground: f64) -> f64 {
        let way = metres * (1.0 + ground / self.band.through());
        (1.0 - way / self.range).clamp(0.0, 1.0)
    }
}

/// What a link lets others do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    /// Listen, and send commands of their own.
    Open,
    /// The same, after hearing enough of it.
    Code,
    /// Only know that someone is sending.
    Sealed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longer_waves_go_past_hills() {
        let sender = |band, range| Sender { band, range };
        let [long, medium, short] = [
            sender(Band::Long, 10_000.0),
            sender(Band::Medium, 1000.0),
            sender(Band::Short, 300.0),
        ];
        assert!(short.heard(200.0, 0.0) > 0.3 && short.heard(200.0, 2.0) == 0.0);
        assert!(medium.heard(200.0, 10.0) > 0.5 && medium.heard(200.0, 60.0) == 0.0);
        assert!(long.heard(200.0, 100.0) > 0.9);
    }
}
