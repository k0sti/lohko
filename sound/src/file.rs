//! Sound files: Ogg Vorbis and WAV.

use std::{io::Cursor, sync::Arc};

use lewton::inside_ogg::OggStreamReader;

use crate::Live;

/// Longer ones are read while they play.
const SHORT: f64 = 10.0;

#[derive(Clone, Debug)]
pub struct Sound {
    pub rate: u32,
    /// Samples for each side.
    pub frames: u64,
    channels: usize,
    data: Data,
}

#[derive(Clone, Debug)]
enum Data {
    /// The channels take turns.
    Whole(Arc<[i16]>),
    Ogg(Arc<[u8]>),
    /// It has no end, and nothing of it can be heard twice.
    Live(Live),
}

type Reader = OggStreamReader<Cursor<Arc<[u8]>>>;

fn reader(bytes: &Arc<[u8]>) -> Result<Reader, String> {
    let odd = |e| format!("is not Ogg Vorbis that can be read: {e}");
    OggStreamReader::new(Cursor::new(bytes.clone())).map_err(odd)
}

impl Sound {
    pub fn read(bytes: Arc<[u8]>) -> Result<Self, String> {
        if bytes.starts_with(b"RIFF") {
            return wav(&bytes);
        }
        if !bytes.starts_with(b"OggS") {
            return Err("is neither Ogg Vorbis nor WAV".into());
        }
        let mut ogg = reader(&bytes)?;
        let rate = ogg.ident_hdr.audio_sample_rate;
        let channels = usize::from(ogg.ident_hdr.audio_channels);
        check(rate, channels)?;
        let frames = length(&bytes);
        if frames as f64 > f64::from(rate) * SHORT {
            let (channels, data) = (channels.min(2), Data::Ogg(bytes));
            return Ok(Self {
                rate,
                frames,
                channels,
                data,
            });
        }
        let mut all = Vec::new();
        let most = frames as usize * channels.min(2);
        while all.len() < most
            && let Some(packet) = ogg
                .read_dec_packet()
                .map_err(|e| format!("is broken: {e}"))?
        {
            take(&packet, channels.min(2), &mut all);
        }
        all.truncate(most);
        Self::whole(rate, channels.min(2), all)
    }

    /// From samples whose channels take turns.
    pub fn whole(rate: u32, channels: usize, samples: Vec<i16>) -> Result<Self, String> {
        check(rate, channels)?;
        let frames = (samples.len() / channels) as u64;
        if frames == 0 {
            return Err("is empty".into());
        }
        let data = Data::Whole(samples.into());
        Ok(Self {
            rate,
            frames,
            channels,
            data,
        })
    }

    /// Something that comes in while it plays.
    pub fn live(rate: u32, live: Live) -> Self {
        Self {
            rate,
            frames: u64::MAX,
            channels: 1,
            data: Data::Live(live),
        }
    }

    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate)
    }
}

fn check(rate: u32, channels: usize) -> Result<(), String> {
    if !(4000..=192_000).contains(&rate) || channels == 0 {
        return Err(format!(
            "has {channels} channels and {rate} samples a second"
        ));
    }
    Ok(())
}

/// Of what one packet has, the first channels.
fn take(packet: &[Vec<i16>], channels: usize, to: &mut Vec<i16>) {
    let Some(first) = packet.first() else { return };
    for i in 0..first.len() {
        for channel in 0..channels {
            let own = packet.get(channel).unwrap_or(first);
            to.push(own.get(i).copied().unwrap_or(0));
        }
    }
}

/// The last page tells how many there are up to it.
fn length(bytes: &[u8]) -> u64 {
    let last = bytes.windows(4).rposition(|w| w == b"OggS");
    let own = last.and_then(|at| bytes.get(at + 6..at + 14));
    let count = own.map_or(0, |b| i64::from_le_bytes(b.try_into().expect("it has 8")));
    count.max(0) as u64
}

fn wav(bytes: &[u8]) -> Result<Sound, String> {
    let short = || "is a WAV file that ends too early".to_owned();
    if bytes.get(8..12) != Some(b"WAVE") {
        return Err("is not a WAV file".into());
    }
    let (mut at, mut form) = (12, None);
    loop {
        let head = bytes.get(at..at + 8).ok_or_else(short)?;
        let size = u32::from_le_bytes(head[4..].try_into().expect("it has 4")) as usize;
        let body = &bytes[at + 8..];
        // Some programs don't know the length when they begin to write.
        let own = &body[..size.min(body.len())];
        let two = |i: usize| Some(u16::from_le_bytes(own.get(i..i + 2)?.try_into().ok()?));
        match &head[..4] {
            b"fmt " => {
                let rate = own.get(4..8).ok_or_else(short)?;
                let rate = u32::from_le_bytes(rate.try_into().expect("it has 4"));
                let mut kind = two(0).ok_or_else(short)?;
                if kind == 0xfffe {
                    kind = two(24).ok_or_else(short)?;
                }
                let channels = two(2).ok_or_else(short)?;
                form = Some((
                    kind,
                    usize::from(channels),
                    rate,
                    two(14).ok_or_else(short)?,
                ));
            }
            b"data" => {
                let (kind, channels, rate, bits) = form.ok_or_else(short)?;
                check(rate, channels)?;
                let read: fn(&[u8]) -> i16 = match (kind, bits) {
                    (1, 8) => |b| (i16::from(b[0]) - 128) << 8,
                    (1, 16 | 24 | 32) => |b| i16::from_le_bytes([b[b.len() - 2], b[b.len() - 1]]),
                    (3, 32) => |b| {
                        let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        (v.clamp(-1.0, 1.0) * 32767.0) as i16
                    },
                    _ => {
                        return Err(format!(
                            "is WAV of a kind that isn't read: {kind}, {bits} bits"
                        ));
                    }
                };
                let wide = usize::from(bits) / 8;
                let mut all = Vec::new();
                for frame in own.chunks_exact(wide * channels) {
                    all.extend(frame.chunks_exact(wide).take(2).map(read));
                }
                return Sound::whole(rate, channels.min(2), all);
            }
            _ => {}
        }
        at = at
            .saturating_add(8)
            .saturating_add(size)
            .saturating_add(size % 2);
        if at >= bytes.len() {
            return Err(short());
        }
    }
}

/// Most samples that a packet of Vorbis is about.
const LONGEST: u64 = 8192;

/// Reads a sound from its beginning, at any speed.
pub(crate) struct Playing {
    pub sound: Arc<Sound>,
    pub repeat: bool,
    /// Where it is, in samples.
    at: f64,
    /// What has been read of a long one, and where that begins.
    ogg: Option<Reader>,
    window: Vec<i16>,
    begins: u64,
    pub over: bool,
    /// Of what comes in: is it waited for?
    waits: bool,
}

impl Playing {
    pub fn new(sound: Arc<Sound>, repeat: bool, seconds: f64) -> Self {
        let mut at = seconds.max(0.0) * f64::from(sound.rate);
        let frames = sound.frames as f64;
        if repeat {
            at %= frames;
        }
        Self {
            over: at >= frames,
            sound,
            repeat,
            at,
            ogg: None,
            window: Vec::new(),
            begins: 0,
            waits: true,
        }
    }

    fn seek(&mut self, frame: u64) {
        let Data::Ogg(bytes) = &self.sound.data else {
            return;
        };
        self.window.clear();
        self.begins = 0;
        self.ogg = reader(bytes).ok();
        let Some(ogg) = self.ogg.as_mut().filter(|_| frame > LONGEST) else {
            return;
        };
        // The first packet after it gives nothing, as it needs the one before.
        if ogg.seek_absgp_pg(frame - LONGEST).is_ok() {
            // Only the last packet of a page tells where one is: that counts back from there.
            while let Ok(Some(packet)) = ogg.read_dec_packet() {
                take(&packet, self.sound.channels, &mut self.window);
                if let Some(end) = ogg.get_last_absgp() {
                    let read = (self.window.len() / self.sound.channels) as u64;
                    self.begins = end.saturating_sub(read);
                    if self.begins <= frame {
                        return;
                    }
                    break;
                }
            }
        }
        // It can't be found that way: from the beginning.
        self.window.clear();
        self.begins = 0;
        self.ogg = reader(bytes).ok();
    }

    /// The samples at a place, for both sides.
    fn frame(&mut self, at: u64) -> [f32; 2] {
        let channels = self.sound.channels;
        let pick = |all: &[i16], i: usize| {
            let own = all.get(i * channels..(i + 1) * channels);
            own.map_or([0.0; 2], |own| {
                [own[0], own[channels - 1]].map(|v| f32::from(v) / 32768.0)
            })
        };
        if let Data::Whole(all) = &self.sound.data {
            return pick(all, at as usize);
        }
        if self.ogg.is_none() || at < self.begins {
            self.seek(at);
        }
        while at >= self.begins + (self.window.len() / channels) as u64 {
            let packet = self
                .ogg
                .as_mut()
                .and_then(|ogg| ogg.read_dec_packet().ok().flatten());
            let Some(packet) = packet else {
                return [0.0; 2];
            };
            // The one before is kept: two samples next to each other are needed.
            let old = self.window.len() / channels;
            if old > 8192 {
                self.window.drain(..(old - 4096) * channels);
                self.begins += (old - 4096) as u64;
            }
            take(&packet, channels, &mut self.window);
        }
        pick(&self.window, (at - self.begins) as usize)
    }

    /// The next sample, and goes on so many.
    pub fn next(&mut self, by: f64) -> [f32; 2] {
        if self.over {
            return [0.0; 2];
        }
        if let Data::Live(live) = &self.sound.data {
            return [live.read(&mut self.at, &mut self.waits, by); 2];
        }
        let frames = self.sound.frames;
        let (whole, part) = (self.at as u64, self.at.fract() as f32);
        let a = self.frame(whole);
        let after = whole + 1;
        let b = if after < frames {
            self.frame(after)
        } else if self.repeat && matches!(self.sound.data, Data::Whole(_)) {
            self.frame(0)
        } else {
            a
        };
        self.at += by;
        if self.at >= frames as f64 {
            if self.repeat {
                self.at %= frames as f64;
            } else {
                self.over = true;
            }
        }
        [0, 1].map(|i| a[i] + (b[i] - a[i]) * part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(kind: u16, bits: u16, channels: u16, data: &[u8]) -> Vec<u8> {
        let mut all = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        for v in [kind, channels] {
            all.extend(v.to_le_bytes());
        }
        all.extend(8000u32.to_le_bytes());
        all.extend([0; 6]);
        all.extend(bits.to_le_bytes());
        all.extend(b"data");
        all.extend((data.len() as u32).to_le_bytes());
        all.extend(data);
        all
    }

    fn samples(bytes: Vec<u8>) -> Vec<i16> {
        let sound = Sound::read(bytes.into()).unwrap();
        let Data::Whole(all) = sound.data else {
            panic!()
        };
        all.to_vec()
    }

    #[test]
    fn all_kinds_of_wav_are_read() {
        assert_eq!(
            samples(wave(1, 8, 1, &[128, 255, 0])),
            [0, 127 << 8, -128 << 8]
        );
        assert_eq!(samples(wave(1, 16, 2, &[1, 0, 2, 0])), [1, 2]);
        assert_eq!(samples(wave(1, 24, 1, &[9, 1, 0])), [1]);
        assert_eq!(samples(wave(3, 32, 1, &(-1.0f32).to_le_bytes())), [-32767]);
        // Of four channels the first two.
        assert_eq!(samples(wave(1, 16, 4, &[1, 0, 2, 0, 3, 0, 4, 0])), [1, 2]);
    }

    #[test]
    fn broken_files_are_faults() {
        let good = wave(1, 16, 1, &[1, 0, 2, 0]);
        for end in 0..good.len() - 3 {
            assert!(Sound::read(good[..end].into()).is_err(), "{end}");
        }
        for odd in [
            &b"OggS"[..],
            b"OggS\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            b"mp3",
        ] {
            assert!(Sound::read(odd.into()).is_err());
        }
        assert!(Sound::read(wave(1, 16, 0, &[1, 0]).into()).is_err());
        assert!(Sound::read(wave(2, 4, 1, &[1, 0]).into()).is_err());
    }
}
