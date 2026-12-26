//! Added for Lohko: how much scripts may do. All counts are of this thread.

use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::HashSet,
    mem::take,
    ops::{Deref, DerefMut},
};

use crate::{Error, Result, prelude::*, runtime_error};

/// Most functions that can be waiting for each other in a script.
pub(crate) const FRAMES: usize = 1000;
/// Most calls from native functions back into scripts, one within another. Each takes some of the
/// machine's own stack, of which a browser gives 1 MiB.
const NESTED: usize = 32;
pub(crate) const FIXED: &str = "what a script holds can't change after the app is loaded: \
    keep it in properties, or make a copy with koto.copy";
/// Most values one within another that are compared, written, copied or gone through.
const DEEP: usize = 100;
/// Most that one call can add: elements, or 16 bytes of text.
const AT_ONCE: usize = 4_000_000;

thread_local! {
    static STEPS: Cell<u64> = const { Cell::new(u64::MAX) };
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    static WITHIN: Cell<usize> = const { Cell::new(0) };
    static LETTING_GO: Cell<usize> = const { Cell::new(0) };
    static LEFT_OVER: RefCell<Vec<Box<dyn Any>>> = const { RefCell::new(Vec::new()) };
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

/// Pays for work that is not done by instructions: a step for each element.
pub fn charge(count: usize) -> Result<()> {
    let left = STEPS.get();
    let count = count.min(AT_ONCE + 1);
    if count > AT_ONCE || count as u64 > left {
        STEPS.set(0);
        return runtime_error!("too many steps");
    }
    STEPS.set(left - count as u64);
    Ok(())
}

/// The same for text, which is quicker.
pub fn charge_text(bytes: usize) -> Result<()> {
    charge(bytes / 16)
}

/// How much to set aside for what an iterator says that it will give, which may be anything.
pub(crate) fn room(hint: usize) -> usize {
    hint.min(1024)
}

/// Going into a value that is within others.
pub(crate) struct Deeper;

impl Deeper {
    pub(crate) fn enter() -> Option<Self> {
        let depth = WITHIN.get();
        (depth < DEEP).then(|| {
            WITHIN.set(depth + 1);
            Self
        })
    }

    pub(crate) fn go() -> Result<Self> {
        Self::enter().ok_or_else(|| Error::from("the value is too deep"))
    }
}

impl Drop for Deeper {
    fn drop(&mut self) {
        WITHIN.set(WITHIN.get() - 1);
    }
}

/// Drops a value. What is very deep in it is put aside and dropped after it, as each level would
/// need some of the machine's stack.
pub(crate) fn let_go(value: impl Any) {
    let Ok(depth) = LETTING_GO.try_with(Cell::get) else {
        return;
    };
    if depth >= DEEP {
        let value = Box::new(value);
        _ = LEFT_OVER.try_with(|all| all.borrow_mut().push(value));
        return;
    }
    _ = LETTING_GO.try_with(|d| d.set(depth + 1));
    drop(value);
    if depth == 0 {
        while let Ok(Some(next)) = LEFT_OVER.try_with(|all| all.borrow_mut().pop()) {
            drop(next);
        }
    }
    _ = LETTING_GO.try_with(|d| d.set(depth));
}

/// What a list, tuple or map holds.
#[derive(Default)]
pub(crate) struct Held<T: Default + Any> {
    data: T,
    pub(crate) fixed: Cell<bool>,
}

impl<T: Default + Any> From<T> for Held<T> {
    fn from(data: T) -> Self {
        let fixed = Cell::new(false);
        Self { data, fixed }
    }
}

impl<T: Default + Any> Deref for Held<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.data
    }
}

impl<T: Default + Any> DerefMut for Held<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.data
    }
}

impl<T: Default + Any> Drop for Held<T> {
    fn drop(&mut self) {
        let_go(take(&mut self.data));
    }
}

/// Makes all lists and maps that can be reached from a value unchangeable. False if there is an
/// iterator among them: it changes by being used.
pub fn fix(value: &KValue) -> bool {
    let mut next = vec![value.clone()];
    let mut tuples = HashSet::new();
    let mut good = true;
    while let Some(value) = next.pop() {
        match value {
            KValue::List(list) if list.fix() => next.extend(list.data().iter().cloned()),
            KValue::Tuple(tuple) if tuples.insert(tuple.data().as_ptr()) => {
                next.extend(tuple.iter().cloned());
            }
            KValue::Map(map) => {
                if map.fix() {
                    next.extend(map.data().values().cloned());
                }
                // Two maps can share their data, and not this.
                if let Some(meta) = map.meta_map()
                    && meta.borrow().fix()
                {
                    next.extend(meta.borrow().values().cloned());
                }
            }
            KValue::Function(f) => next.extend(f.captures().cloned().map(KValue::List)),
            KValue::Iterator(_) => good = false,
            _ => {}
        }
    }
    good
}
