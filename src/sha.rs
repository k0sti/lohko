//! SHA-256, for the names in files of other engines.

use crate::Id;

/// The first 32 bits of the fraction of a root of a prime: square for the start
/// values, cube for the rounds.
const fn fraction(prime: u128, cube: bool) -> u32 {
    // The largest `x` with `x^2 <= prime * 2^64`, or `x^3 <= prime * 2^96`.
    let (mut low, mut high) = (0u128, 1u128 << 37);
    while high - low > 1 {
        let middle = (low + high) / 2;
        let below = if cube {
            // x^3 needs 111 bits at most.
            middle * middle * middle <= prime << 96
        } else {
            middle * middle <= prime << 64
        };
        if below {
            low = middle;
        } else {
            high = middle;
        }
    }
    low as u32
}

const fn fractions<const N: usize>(cube: bool) -> [u32; N] {
    let (mut out, mut found, mut number) = ([0; N], 0, 2);
    while found < N {
        let mut by = 2;
        while by * by <= number && number % by != 0 {
            by += 1;
        }
        if by * by > number {
            out[found] = fraction(number, cube);
            found += 1;
        }
        number += 1;
    }
    out
}

const START: [u32; 8] = fractions(false);
const ROUNDS: [u32; 64] = fractions(true);

pub fn sha256(bytes: &[u8]) -> Id {
    let mut state = START;
    let (blocks, rest) = bytes.as_chunks();
    blocks.iter().for_each(|b| mix(&mut state, b));
    let mut last = [0; 128];
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] = 0x80;
    let end = if rest.len() < 56 { 64 } else { 128 };
    last[end - 8..end].copy_from_slice(&(8 * bytes.len() as u64).to_be_bytes());
    let (blocks, _) = last[..end].as_chunks();
    blocks.iter().for_each(|b| mix(&mut state, b));
    let mut id = [0; 32];
    for (to, word) in id.chunks_mut(4).zip(state) {
        to.copy_from_slice(&word.to_be_bytes());
    }
    id
}

fn mix(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut words = [0u32; 64];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    let turn = |v: u32, by: [u32; 3]| by.map(|n| v.rotate_right(n));
    for i in 16..64 {
        let [a, b, _] = turn(words[i - 15], [7, 18, 0]);
        let [c, d, _] = turn(words[i - 2], [17, 19, 0]);
        words[i] = words[i - 16]
            .wrapping_add(a ^ b ^ words[i - 15] >> 3)
            .wrapping_add(words[i - 7])
            .wrapping_add(c ^ d ^ words[i - 2] >> 10);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (word, round) in words.into_iter().zip(ROUNDS) {
        let [x, y, z] = turn(e, [6, 11, 25]);
        let one = h
            .wrapping_add(x ^ y ^ z)
            .wrapping_add((e & f) ^ (!e & g))
            .wrapping_add(round)
            .wrapping_add(word);
        let [x, y, z] = turn(a, [2, 13, 22]);
        let two = (x ^ y ^ z).wrapping_add((a & b) ^ (a & c) ^ (b & c));
        (h, g, f, e) = (g, f, e, d.wrapping_add(one));
        (d, c, b, a) = (c, b, a, one.wrapping_add(two));
    }
    for (to, from) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *to = to.wrapping_add(from);
    }
}
