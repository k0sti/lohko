//! Sounds from files, and a mixer that places them around the ears of a listener. Nothing here
//! knows how samples get to a speaker.

mod file;
mod mixer;
mod speaker;

pub use file::Sound;
pub use mixer::{Ear, Group, Mixer, Scene, Voice};
pub use speaker::speak;

/// A WAV file of two channels that take turns.
pub fn wav(rate: u32, samples: &[f32]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut all = b"RIFF".to_vec();
    all.extend((36 + size).to_le_bytes());
    all.extend(b"WAVEfmt ");
    all.extend(16u32.to_le_bytes());
    all.extend([1u16, 2].map(u16::to_le_bytes).concat());
    all.extend([rate, rate * 4].map(u32::to_le_bytes).concat());
    all.extend([4u16, 16].map(u16::to_le_bytes).concat());
    all.extend(b"data");
    all.extend(size.to_le_bytes());
    let whole = samples.iter().map(|v| (v * 32767.0) as i16);
    all.extend(whole.flat_map(i16::to_le_bytes));
    all
}
