//! Added for ATOM: how much scripts may do. All counts are of this thread.

use std::cell::Cell;

/// Most functions that can be waiting for each other in a script.
pub(crate) const FRAMES: usize = 1000;
/// Most calls from native functions back into scripts, one within another. Each takes some of the
/// machine's own stack, of which a browser gives 1 MiB.
const NESTED: usize = 32;

thread_local! {
    static STEPS: Cell<u64> = const { Cell::new(u64::MAX) };
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Lets scripts run for so many instructions from now on.
pub fn allow(steps: u64) {
    STEPS.set(steps);
}

/// How many instructions are left.
pub fn left() -> u64 {
    STEPS.get()
}

#[inline]
pub(crate) fn spend() -> bool {
    let left = STEPS.get();
    STEPS.set(left.saturating_sub(1));
    left > 0
}

pub(crate) struct Nested;

impl Nested {
    pub(crate) fn enter() -> Option<Self> {
        let depth = DEPTH.get();
        (depth < NESTED).then(|| {
            DEPTH.set(depth + 1);
            Self
        })
    }
}

impl Drop for Nested {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
    }
}
