//! The `list` core library module

use super::{
    iterator::collect_pair,
    value_sort::{sort_by_key, sort_values},
};
use crate::{limits::charge, prelude::*};
use std::{cmp::Ordering, ops::DerefMut};

/// Initializes the `list` core library module
pub fn make_module() -> KMap {
    let result = KMap::with_type("core.list");

    result.add_fn("clear", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => {
                l.change()?.clear();
                Ok(KValue::List(l.clone()))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("contains", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [value]) => {
                let l = l.clone();
                let value = value.clone();
                for candidate in l.data().iter() {
                    charge(1)?;
                    match ctx
                        .vm
                        .run_binary_op(BinaryOp::Equal, value.clone(), candidate.clone())
                    {
                        Ok(KValue::Bool(false)) => {}
                        Ok(KValue::Bool(true)) => return Ok(true.into()),
                        Ok(unexpected) => {
                            return runtime_error!(
                                "list.contains: Expected Bool from comparison, found '{}'",
                                unexpected.type_as_string()
                            );
                        }
                        Err(e) => return Err(e),
                    }
                }
                Ok(false.into())
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("extend", |ctx| {
        let expected_error = "|List, Iterable|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [KValue::List(other)]) => {
                charge(other.len())?;
                // It can be the same list.
                let more = other.data().clone();
                l.change()?.extend(more);
                Ok(KValue::List(l.clone()))
            }
            (KValue::List(l), [KValue::Tuple(other)]) => {
                charge(other.len())?;
                l.change()?.extend(other.iter().cloned());
                Ok(KValue::List(l.clone()))
            }
            (KValue::List(l), [iterable]) if iterable.is_iterable() => {
                let l = l.clone();
                let iterable = iterable.clone();
                let mut more = Vec::new();
                for value in ctx.vm.make_iterator(iterable)?.map(collect_pair) {
                    more.push(KValue::try_from(value)?);
                }
                l.change()?.extend(more);
                Ok(KValue::List(l))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("fill", |ctx| {
        let expected_error = "|List, Any|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [value]) => {
                charge(l.len() / 4)?;
                for v in l.change()?.iter_mut() {
                    *v = value.clone();
                }
                Ok(KValue::List(l.clone()))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("first", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => match l.data().first() {
                Some(value) => Ok(value.clone()),
                None => Ok(KValue::Null),
            },
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("get", |ctx| {
        let (list, index, default) = {
            use KValue::{List, Null, Number};
            let expected_error = "|List, Number|, or |List, Number, Any|";

            match ctx.instance_and_args(is_list, expected_error)? {
                (List(list), [Number(n)]) => (list, n, Null),
                (List(list), [Number(n), default]) => (list, n, default.clone()),
                (instance, args) => {
                    return unexpected_args_after_instance(expected_error, instance, args);
                }
            }
        };

        if *index >= 0 {
            match list.data().get(usize::from(index)) {
                Some(value) => Ok(value.clone()),
                None => Ok(default),
            }
        } else {
            Ok(default)
        }
    });

    result.add_fn("insert", |ctx| {
        let expected_error = "|List, Number, Any|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [KValue::Number(n), value]) => {
                let index: usize = n.into();
                if *n < 0.0 || index > l.data().len() {
                    return runtime_error!("index out of bounds");
                }

                charge(l.len() / 64)?;
                l.change()?.insert(index, value.clone());
                Ok(KValue::List(l.clone()))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("is_empty", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => Ok(l.data().is_empty().into()),
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("last", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => match l.data().last() {
                Some(value) => Ok(value.clone()),
                None => Ok(KValue::Null),
            },
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("pop", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => match l.change()?.pop() {
                Some(value) => Ok(value),
                None => Ok(KValue::Null),
            },
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("push", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [value]) => {
                l.change()?.push(value.clone());
                Ok(KValue::List(l.clone()))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("remove", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [KValue::Number(n)]) => {
                let index: usize = n.into();
                if *n < 0.0 || index >= l.data().len() {
                    return runtime_error!("index out of bounds");
                }

                charge(l.len() / 64)?;
                Ok(l.change()?.remove(index))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("resize", |ctx| {
        let expected_error = "|List, Number|, or |List, Number, Any|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (_, [KValue::Number(n), ..]) if *n < 0.0 => {
                runtime_error!("expected a non-negative size")
            }
            (KValue::List(l), [KValue::Number(n)]) => {
                charge(n.into())?;
                l.change()?.resize(n.into(), KValue::Null);
                Ok(KValue::List(l.clone()))
            }
            (KValue::List(l), [KValue::Number(n), value]) => {
                charge(n.into())?;
                l.change()?.resize(n.into(), value.clone());
                Ok(KValue::List(l.clone()))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("resize_with", |ctx| {
        let expected_error = "|List, Number, || -> Any|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [KValue::Number(n), f]) if f.is_callable() => {
                if *n < 0.0 {
                    return runtime_error!("expected a non-negative size");
                }

                let new_size = usize::from(n);
                let len = l.len();
                let l = l.clone();
                let f = f.clone();

                match len.cmp(&new_size) {
                    Ordering::Greater => l.change()?.truncate(new_size),
                    Ordering::Less => {
                        for _ in 0..new_size - len {
                            charge(1)?;
                            let new_value = ctx.vm.call_function(f.clone(), &[])?;
                            l.change()?.push(new_value);
                        }
                    }
                    Ordering::Equal => {}
                }

                Ok(KValue::List(l))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("retain", |ctx| {
        let expected_error = "|List, Any|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [test]) => {
                let l = l.clone();
                let test = test.clone();
                let all = l.data().to_vec();
                let mut kept = ValueVec::new();
                for value in all {
                    charge(1)?;
                    let keep = if test.is_callable() {
                        ctx.vm.call_function(test.clone(), value.clone())?
                    } else {
                        ctx.vm
                            .run_binary_op(BinaryOp::Equal, value.clone(), test.clone())?
                    };
                    match keep {
                        KValue::Bool(true) => kept.push(value),
                        KValue::Bool(false) => {}
                        unexpected => return unexpected_type("a Bool", &unexpected),
                    }
                }
                *l.change()? = kept;
                Ok(KValue::List(l))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("reverse", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => {
                charge(l.len() / 16)?;
                l.change()?.reverse();
                Ok(KValue::List(l.clone()))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("sort", |ctx| {
        let expected_error = "|List|, or |List, |Any| -> Any|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => {
                let l = l.clone();
                let mut all = l.data().to_vec();
                sort_values(ctx.vm, &mut all)?;
                *l.change()? = all.into();
                Ok(KValue::List(l))
            }
            (KValue::List(l), [f]) if f.is_callable() => {
                let l = l.clone();
                let f = f.clone();
                let all = l.data().to_vec();
                let sorted = sort_by_key(ctx.vm, &all, f)?;
                *l.change()? = sorted.into_iter().map(|(_, value)| value).collect();
                Ok(KValue::List(l))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("swap", |ctx| {
        let expected_error = "|List, List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(a), [KValue::List(b)]) => {
                if !a.is_same_instance(b) {
                    std::mem::swap(a.change()?.deref_mut(), b.change()?.deref_mut());
                }
                Ok(KValue::Null)
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("to_tuple", |ctx| {
        let expected_error = "|List|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), []) => {
                charge(l.len() / 4)?;
                Ok(KValue::Tuple(l.data().as_slice().into()))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result.add_fn("transform", |ctx| {
        let expected_error = "|List, |Any| -> Any|";

        match ctx.instance_and_args(is_list, expected_error)? {
            (KValue::List(l), [f]) if f.is_callable() => {
                let l = l.clone();
                let f = f.clone();
                let mut all = l.data().clone();
                for value in all.iter_mut() {
                    charge(1)?;
                    *value = ctx.vm.call_function(f.clone(), value.clone())?;
                }
                *l.change()? = all;
                Ok(KValue::List(l))
            }
            (instance, args) => unexpected_args_after_instance(expected_error, instance, args),
        }
    });

    result
}

fn is_list(value: &KValue) -> bool {
    matches!(value, KValue::List(_))
}
