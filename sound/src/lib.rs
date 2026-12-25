//! Sounds from files, and a mixer that places them around the ears of a listener. Nothing here
//! knows how samples get to a speaker.

mod file;
mod live;
mod mixer;
mod speaker;

pub use file::Sound;
pub use live::{Listener, Live, SPOKEN, loudness, mono};
pub use mixer::{Ear, Group, Mixer, Scene, Voice};
pub use speaker::{Ear as Microphone, speak};

/// A WAV file of two channels that take turns.
pub fn wav(rate: u32, samples: &[f32]) -> Vec<u8> {
    write(rate, 2, samples.iter().map(|v| (v * 32767.0) as i16))
}

fn write(rate: u32, channels: u16, samples: impl ExactSizeIterator<Item = i16>) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let wide = channels * 2;
    let mut all = b"RIFF".to_vec();
    all.extend((36 + size).to_le_bytes());
    all.extend(b"WAVEfmt ");
    all.extend(16u32.to_le_bytes());
    all.extend([1, channels].map(u16::to_le_bytes).concat());
    all.extend(
        [rate, rate * u32::from(wide)]
            .map(u32::to_le_bytes)
            .concat(),
    );
    all.extend([wide, 16].map(u16::to_le_bytes).concat());
    all.extend(b"data");
    all.extend(size.to_le_bytes());
    all.extend(samples.flat_map(i16::to_le_bytes));
    all
}
