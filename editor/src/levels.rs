//! Sizes of cells, as powers of two of voxels.

/// In a metre.
pub const VOXELS: f64 = 32.0;
/// The largest cell that the cursor can be: 32 m.
pub const HIGHEST: u8 = 10;

pub fn metres(level: u8) -> f64 {
    f64::from(1u32 << level) / VOXELS
}

/// For people, as `50 cm`.
pub fn name(level: u8) -> String {
    length(metres(level))
}

pub fn length(metres: f64) -> String {
    let (value, unit) = if metres.abs() >= 1.0 || metres == 0.0 {
        (metres, "m")
    } else {
        (metres * 100.0, "cm")
    };
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {unit}")
}

/// Of those that something comes in, the largest that is not above a level, or else the smallest.
pub fn fitting(all: &[u8], level: u8) -> Option<u8> {
    let below = all.iter().filter(|l| **l <= level).max();
    below.or_else(|| all.iter().min()).copied()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_have_names() {
        assert_eq!(super::name(5), "1 m");
        assert_eq!(super::name(4), "50 cm");
        assert_eq!(super::name(0), "3.125 cm");
        assert_eq!(super::fitting(&[3, 5], 4), Some(3));
        assert_eq!(super::fitting(&[3, 5], 9), Some(5));
        assert_eq!(super::fitting(&[3, 5], 1), Some(3));
    }
}
