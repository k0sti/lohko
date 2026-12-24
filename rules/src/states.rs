//! States that things are in, one of each kind at a time, such as whether a robot rolls or
//! steers. What leads from one to another is told in one place, and they are kept in the
//! [`Store`] by name, so they are saved, sent and taken back like all else.

use crate::store::{Id, Property, Store};

pub trait States: Copy + PartialEq + 'static {
    /// Of the property that keeps the state.
    const NAME: &'static str;
    /// All of them with their names, the one that things begin in first.
    const ALL: &'static [(Self, &'static str)];
    /// What can happen to a thing.
    type Event: Copy;

    /// Where an event leads, or None if it can not happen in this state.
    fn after(self, event: Self::Event) -> Option<Self>;
}

fn property<S: States>() -> Property<String> {
    Property::new(S::NAME)
}

/// The event can not happen in the state that the thing is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stays;

impl Store {
    /// The state a thing is in, which is the first one until something happens.
    pub fn state<S: States>(&self, thing: Id) -> S {
        let name = self.get(thing, &property::<S>());
        let known = S::ALL.iter().find(|(_, n)| Some(*n) == name.as_deref());
        known.unwrap_or(&S::ALL[0]).0
    }

    /// Let something happen to a thing. Gives the new state.
    pub fn happen<S: States>(&mut self, thing: Id, event: S::Event) -> Result<S, Stays> {
        if !self.has(thing) {
            return Err(Stays);
        }
        let state = self.state::<S>(thing).after(event).ok_or(Stays)?;
        let known = S::ALL.iter().find(|(s, _)| *s == state);
        let name = known.expect("all states have names").1;
        self.set(thing, &property::<S>(), name.to_owned());
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Door {
        Shut,
        Open,
        Locked,
    }

    #[derive(Clone, Copy)]
    enum Hand {
        Pull,
        Push,
        Lock,
    }

    impl States for Door {
        const NAME: &'static str = "door";
        const ALL: &'static [(Self, &'static str)] = &[
            (Self::Shut, "shut"),
            (Self::Open, "open"),
            (Self::Locked, "locked"),
        ];
        type Event = Hand;

        fn after(self, event: Hand) -> Option<Self> {
            match (self, event) {
                (Self::Shut, Hand::Pull) => Some(Self::Open),
                (Self::Open, Hand::Push) => Some(Self::Shut),
                (Self::Shut, Hand::Lock) => Some(Self::Locked),
                _ => None,
            }
        }
    }

    #[test]
    fn events_lead_from_state_to_state() {
        let mut store = Store::default();
        let door = store.make();
        assert_eq!(store.state::<Door>(door), Door::Shut);
        assert_eq!(store.happen::<Door>(door, Hand::Pull), Ok(Door::Open));
        assert_eq!(store.happen::<Door>(door, Hand::Lock), Err(Stays));
        assert_eq!(store.state::<Door>(door), Door::Open);
        store.happen::<Door>(door, Hand::Push).unwrap();
        store.happen::<Door>(door, Hand::Lock).unwrap();
        let text = serde_json::to_string(&store).unwrap();
        let loaded: Store = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded.state::<Door>(door), Door::Locked);
        store.remove(door);
        assert_eq!(store.happen::<Door>(door, Hand::Pull), Err(Stays));
    }
}
