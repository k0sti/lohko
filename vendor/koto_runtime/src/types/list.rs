use crate::{
    Borrow, BorrowMut, PtrMut, Result,
    limits::{Deeper, FIXED, Held},
    prelude::*,
    runtime_error,
};

/// The underlying `Vec` type used by [KList]
pub type ValueVec = smallvec::SmallVec<[KValue; 4]>;

/// The List type used by the Koto runtime
#[derive(Clone, Default)]
pub struct KList(PtrMut<Held<ValueVec>>);

impl KList {
    /// Creates an empty list with the given capacity
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_data(ValueVec::with_capacity(capacity))
    }

    /// Creates a list containing the provided data
    pub fn with_data(data: ValueVec) -> Self {
        Self(Held::from(data).into())
    }

    /// Creates a list containing the provided slice of [Values](crate::KValue)
    pub fn from_slice(data: &[KValue]) -> Self {
        Self::with_data(data.iter().cloned().collect())
    }

    /// Returns the number of entries of the list
    pub fn len(&self) -> usize {
        self.data().len()
    }

    /// Returns true if there are no entries in the list
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns a reference to the list's entries
    pub fn data(&self) -> Borrow<'_, ValueVec> {
        match Borrow::filter_map(self.0.borrow(), |held| Some(&**held)) {
            Ok(data) => data,
            Err(_) => unreachable!(),
        }
    }

    /// Returns a mutable reference to the list's entries, unless it is fixed or in use
    pub(crate) fn change(&self) -> Result<BorrowMut<'_, ValueVec>> {
        let Some(held) = self.0.try_borrow_mut() else {
            return runtime_error!("the list is in use, and can't be changed");
        };
        if held.fixed.get() {
            return runtime_error!("{FIXED}");
        }
        match BorrowMut::filter_map(held, |held| Some(&mut **held)) {
            Ok(data) => Ok(data),
            Err(_) => unreachable!(),
        }
    }

    /// For the host. What scripts do goes through `change`.
    pub fn data_mut(&self) -> BorrowMut<'_, ValueVec> {
        match BorrowMut::filter_map(self.0.borrow_mut(), |held| Some(&mut **held)) {
            Ok(data) => data,
            Err(_) => unreachable!(),
        }
    }

    /// False if it was fixed already
    pub(crate) fn fix(&self) -> bool {
        !self.0.borrow().fixed.replace(true)
    }

    /// Returns true if the lists refer to the same underlying data
    pub fn is_same_instance(&self, other: &Self) -> bool {
        PtrMut::ptr_eq(&self.0, &other.0)
    }

    /// Renders the list to the provided display context
    pub fn display(&self, ctx: &mut DisplayContext) -> Result<()> {
        let _deeper = Deeper::go()?;
        ctx.append('[');

        let id = PtrMut::address(&self.0);
        if ctx.is_in_parents(id) {
            ctx.append("...");
        } else {
            ctx.push_container(id);

            for (i, value) in self.data().iter().enumerate() {
                if i > 0 {
                    ctx.append(", ");
                }
                value.display(ctx)?;
            }

            ctx.pop_container();
        }

        ctx.append(']');
        Ok(())
    }
}
