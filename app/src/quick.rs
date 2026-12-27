//! Maps that are looked into very often.

use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

/// For small keys of the engine's own, of which there are very many in each picture.
#[derive(Default)]
pub(crate) struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(u64::from(*b)));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

pub(crate) type Quickly<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;
