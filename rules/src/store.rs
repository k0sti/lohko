//! Things and their properties. A thing is only a number, and what it is follows from the
//! properties it has. Every change is written down, so that others can show it, send it on or
//! take it back.

use std::{borrow::Cow, collections::BTreeMap};

use serde::{Deserialize, Serialize};

/// A thing. No number is used twice in a store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Id(u32);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Flag(bool),
    Count(i64),
    /// Always finite.
    Amount(f64),
    Text(String),
    Thing(Id),
    /// A cell, on the grid of what the thing is on.
    Cell([i32; 3]),
}

/// What a property can hold.
pub trait Holds: Sized {
    fn value(self) -> Value;
    fn from(value: &Value) -> Option<Self>;
}

macro_rules! holds {
    ($($type:ty: $kind:ident),*) => {$(
        impl Holds for $type {
            fn value(self) -> Value {
                Value::$kind(self)
            }
            fn from(value: &Value) -> Option<Self> {
                match value {
                    Value::$kind(v) => Some(v.clone()),
                    _ => None,
                }
            }
        }
    )*};
}
holds!(bool: Flag, i64: Count, f64: Amount, String: Text, Id: Thing, [i32; 3]: Cell);

/// The name of a property and the type of its values.
pub struct Property<T> {
    name: Cow<'static, str>,
    holds: std::marker::PhantomData<fn() -> T>,
}

impl<T> Property<T> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name: Cow::Borrowed(name),
            holds: std::marker::PhantomData,
        }
    }

    /// One of a family, such as how much there is of one material.
    pub fn of(family: &str, member: &str) -> Self {
        Self {
            name: Cow::Owned(format!("{family}/{member}")),
            holds: std::marker::PhantomData,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Change {
    Made(Id),
    /// After all its properties are gone.
    Gone(Id),
    Set {
        thing: Id,
        name: String,
        old: Option<Value>,
        new: Option<Value>,
    },
}

/// A change that does not fit what is in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Misfit;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Store {
    things: BTreeMap<Id, BTreeMap<String, Value>>,
    next: u32,
    #[serde(skip)]
    changes: Vec<Change>,
}

/// Two stores are equal if the same things are in them, whatever happened before.
impl PartialEq for Store {
    fn eq(&self, other: &Self) -> bool {
        self.next == other.next && self.things == other.things
    }
}

impl Store {
    pub fn make(&mut self) -> Id {
        let id = Id(self.next);
        self.next += 1;
        self.things.insert(id, BTreeMap::new());
        self.changes.push(Change::Made(id));
        id
    }

    /// Take a thing away. Properties of others that tell of it stay.
    pub fn remove(&mut self, thing: Id) {
        let Some(properties) = self.things.get(&thing) else {
            return;
        };
        for name in properties.keys().cloned().collect::<Vec<_>>() {
            self.write(thing, &name, None);
        }
        self.things.remove(&thing);
        self.changes.push(Change::Gone(thing));
    }

    pub fn has(&self, thing: Id) -> bool {
        self.things.contains_key(&thing)
    }

    /// None if the thing does not have it.
    pub fn get<T: Holds>(&self, thing: Id, property: &Property<T>) -> Option<T> {
        T::from(self.things.get(&thing)?.get(property.name())?)
    }

    /// Nothing happens if the thing is gone.
    ///
    /// # Panics
    /// If the value is an amount that is not finite: it could not be saved.
    pub fn set<T: Holds>(&mut self, thing: Id, property: &Property<T>, value: T) {
        let value = value.value();
        if let Value::Amount(v) = value {
            assert!(v.is_finite(), "{} is {v}", property.name());
        }
        self.write(thing, property.name(), Some(value));
    }

    pub fn unset<T>(&mut self, thing: Id, property: &Property<T>) {
        self.write(thing, property.name(), None);
    }

    fn write(&mut self, thing: Id, name: &str, new: Option<Value>) {
        let Some(properties) = self.things.get_mut(&thing) else {
            return;
        };
        if properties.get(name) == new.as_ref() {
            return;
        }
        let old = match new.clone() {
            Some(value) => properties.insert(name.to_owned(), value),
            None => properties.remove(name),
        };
        self.changes.push(Change::Set {
            thing,
            name: name.to_owned(),
            old,
            new,
        });
    }

    /// All things, in the order they were made.
    pub fn things(&self) -> impl Iterator<Item = Id> {
        self.things.keys().copied()
    }

    /// Those that have a property, with its value.
    pub fn with<T: Holds>(&self, property: Property<T>) -> impl Iterator<Item = (Id, T)> {
        self.things()
            .filter_map(move |id| Some((id, self.get(id, &property)?)))
    }

    /// What a thing has of a family of properties, by the names of its members.
    pub fn family<T: Holds>(&self, thing: Id, family: &str) -> impl Iterator<Item = (&str, T)> {
        let properties = self.things.get(&thing).into_iter().flatten();
        properties.filter_map(move |(name, value)| {
            let member = name.strip_prefix(family)?.strip_prefix('/')?;
            Some((member, T::from(value)?))
        })
    }

    /// Do all of something or, if it fails, nothing.
    pub fn attempt<R, E>(&mut self, act: impl FnOnce(&mut Self) -> Result<R, E>) -> Result<R, E> {
        let (before, next) = (self.changes.len(), self.next);
        let result = act(self);
        if result.is_err() {
            for change in self.changes.split_off(before).into_iter().rev() {
                match change {
                    Change::Made(id) => _ = self.things.remove(&id),
                    Change::Gone(id) => _ = self.things.insert(id, BTreeMap::new()),
                    Change::Set {
                        thing, name, old, ..
                    } => {
                        let properties = self.things.entry(thing).or_default();
                        match old {
                            Some(value) => _ = properties.insert(name, value),
                            None => _ = properties.remove(&name),
                        }
                    }
                }
            }
            self.next = next;
        }
        result
    }

    /// What has changed since this was last asked. Someone must ask, or they pile up.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Do what was done in another store that was equal to this one.
    pub fn follow(&mut self, change: &Change) -> Result<(), Misfit> {
        match change {
            Change::Made(id) if id.0 == self.next => _ = self.make(),
            Change::Gone(id) if self.things.get(id).is_some_and(BTreeMap::is_empty) => {
                self.remove(*id);
            }
            Change::Set {
                thing,
                name,
                old,
                new,
            } => {
                let properties = self.things.get(thing).ok_or(Misfit)?;
                if properties.get(name) != old.as_ref() {
                    return Err(Misfit);
                }
                self.write(*thing, name, new.clone());
            }
            _ => return Err(Misfit),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHARGE: Property<f64> = Property::new("charge");
    const NAME: Property<String> = Property::new("name");

    #[test]
    fn properties_have_types() {
        let mut store = Store::default();
        let thing = store.make();
        assert_eq!(store.get(thing, &CHARGE), None);
        store.set(thing, &CHARGE, 2.5);
        assert_eq!(store.get(thing, &CHARGE), Some(2.5));
        assert_eq!(store.get(thing, &Property::<bool>::new("charge")), None);
        store.unset(thing, &CHARGE);
        assert_eq!(store.with(CHARGE).count(), 0);
    }

    #[test]
    fn families_are_apart() {
        let mut store = Store::default();
        let thing = store.make();
        store.set(thing, &Property::of("stock", "copper"), 3i64);
        store.set(thing, &Property::of("stock", "copper-ore"), 4i64);
        store.set(thing, &Property::of("stocks", "tin"), 5i64);
        let stock: Vec<(&str, i64)> = store.family(thing, "stock").collect();
        assert_eq!(stock, [("copper", 3), ("copper-ore", 4)]);
    }

    #[test]
    fn what_fails_leaves_nothing() {
        let mut store = Store::default();
        let (a, b) = (store.make(), store.make());
        store.set(a, &CHARGE, 1.0);
        store.set(b, &NAME, "b".to_owned());
        store.take_changes();
        let before = store.clone();
        let result: Result<(), ()> = store.attempt(|s| {
            let c = s.make();
            s.set(c, &CHARGE, 9.0);
            s.set(a, &CHARGE, 2.0);
            s.unset(a, &CHARGE);
            s.remove(b);
            // One within another that succeeds is taken back as well.
            s.attempt(|s| {
                s.set(a, &CHARGE, 5.0);
                Ok::<_, ()>(())
            })?;
            Err(())
        });
        assert!(result.is_err());
        assert_eq!(store, before);
        assert_eq!(store.take_changes(), []);
    }

    #[test]
    fn another_store_can_follow() {
        let mut store = Store::default();
        let mut other = Store::default();
        let a = store.make();
        store.set(a, &CHARGE, 1.0);
        store.set(a, &CHARGE, 1.0);
        let b = store.make();
        store.set(b, &NAME, "b".to_owned());
        store.remove(a);
        let changes = store.take_changes();
        assert_eq!(changes.len(), 6, "setting the same again is no change");
        for change in &changes {
            other.follow(change).unwrap();
        }
        assert_eq!(store, other);
        assert_eq!(other.follow(&changes[0]), Err(Misfit));
    }
}
