//! As operators can be overridden, we can't treat values specifically (i.e. use `PartialOrd` and
//! `Ord` for example). So we always need to call operators to compare them. This module contains
//! helpers for comparing and sorting [Value].

use std::cmp::Ordering;

use crate::{BinaryOp, Error, KValue, KotoVm, limits::charge, runtime_error};

/// Sorts by merging, and keeps equal ones in their order. Rust's own sort may panic if a script
/// compares in ways that contradict each other.
pub(crate) fn sort<T: Clone>(
    all: &mut Vec<T>,
    compare: &mut impl FnMut(&T, &T) -> Result<Ordering, Error>,
) -> Result<(), Error> {
    let mut width = 1;
    while width < all.len() {
        let mut merged = Vec::with_capacity(all.len());
        for pair in all.chunks(width * 2) {
            let (mut a, mut b) = pair.split_at(width.min(pair.len()));
            while let ([first, rest_a @ ..], [second, rest_b @ ..]) = (a, b) {
                charge(1)?;
                if compare(first, second)? == Ordering::Greater {
                    merged.push(second.clone());
                    b = rest_b;
                } else {
                    merged.push(first.clone());
                    a = rest_a;
                }
            }
            merged.extend_from_slice(a);
            merged.extend_from_slice(b);
        }
        *all = merged;
        width *= 2;
    }
    Ok(())
}

/// Sorts values using Koto operators for comparison.
pub fn sort_values(vm: &mut KotoVm, all: &mut Vec<KValue>) -> Result<(), Error> {
    sort(all, &mut |a, b| compare_values(vm, a, b))
}

/// Returns a sorted copy of a slice of values, compared using a key function
///
/// The returned data is a sorted vec of key/value pairs, sorted by key.
///
/// Used by list.sort and tuple.sort_copy
pub fn sort_by_key(
    vm: &mut KotoVm,
    input: &[KValue],
    key_fn: KValue,
) -> Result<Vec<(KValue, KValue)>, Error> {
    // Build up a vec of key/value pairs by calling key_fn for each value
    let mut keys_and_values: Vec<(KValue, KValue)> = input
        .iter()
        .map(|value| {
            vm.call_function(key_fn.clone(), value.clone())
                .map(|key| (key, value.clone()))
        })
        .collect::<Result<_, _>>()?;

    sort(&mut keys_and_values, &mut |a, b| {
        compare_values(vm, &a.0, &b.0)
    })?;
    Ok(keys_and_values)
}

/// Compares values using Koto operators.
pub fn compare_values(vm: &mut KotoVm, a: &KValue, b: &KValue) -> Result<Ordering, Error> {
    use KValue::Bool;

    match vm.run_binary_op(BinaryOp::Less, a.clone(), b.clone())? {
        Bool(true) => Ok(Ordering::Less),
        Bool(false) => match vm.run_binary_op(BinaryOp::Greater, a.clone(), b.clone())? {
            Bool(true) => Ok(Ordering::Greater),
            Bool(false) => Ok(Ordering::Equal),
            unexpected => runtime_error!(
                "Expected Bool from > comparison, found '{}'",
                unexpected.type_as_string()
            ),
        },
        unexpected => {
            runtime_error!(
                "Expected Bool from < comparison, found '{}'",
                unexpected.type_as_string()
            )
        }
    }
}
