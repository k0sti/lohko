//! Sends what the mixer makes to the speakers, over the socket of PulseAudio, where PipeWire
//! listens too. Without either the game is silent.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use atom_game::sound::Mixer;

pub struct Speaker {
    mixer: Arc<Mutex<Mixer>>,
}

fn lock(mixer: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
    // A panic elsewhere leaves nothing half done that would matter here.
    mixer.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Speaker {
    pub fn new(muted: bool) -> Self {
        let mut mixer = Mixer::new();
        mixer.muted = muted;
        let mixer = Arc::new(Mutex::new(mixer));
        #[cfg(target_os = "linux")]
        linux::start(mixer.clone());
        Self { mixer }
    }

    pub fn mixer(&self) -> MutexGuard<'_, Mixer> {
        lock(&self.mixer)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{error::Error, thread, time::Duration};

    use atom_game::synth::RATE;
    use futures_executor::block_on;
    use pulseaudio::{
        AsPlaybackSource, Client,
        protocol::{
            ChannelMap, PlaybackStreamParams, SampleFormat, SampleSpec,
            stream::{BufferAttr, StreamFlags},
        },
    };

    use super::*;

    /// Two channels of four bytes.
    const FRAME: u32 = 8;
    /// Milliseconds that are sent ahead. With more, sounds would come late.
    const AHEAD: u32 = 40;

    /// In a thread of its own, as the server may take its time.
    pub fn start(mixer: Arc<Mutex<Mixer>>) {
        thread::spawn(move || {
            let mut told = false;
            loop {
                if let Err(error) = play(&mixer)
                    && !told
                {
                    eprintln!("no sound: {error}");
                    told = true;
                }
                // It may come, or come back.
                thread::sleep(Duration::from_secs(2));
            }
        });
    }

    /// Until the server is gone.
    fn play(mixer: &Arc<Mutex<Mixer>>) -> Result<(), Box<dyn Error>> {
        let bytes = |ms: u32| RATE / 1000 * ms * FRAME;
        let params = PlaybackStreamParams {
            sample_spec: SampleSpec {
                format: SampleFormat::Float32Le,
                channels: 2,
                sample_rate: RATE,
            },
            channel_map: ChannelMap::stereo(),
            buffer_attr: BufferAttr {
                target_length: bytes(AHEAD),
                minimum_request_length: bytes(AHEAD / 4),
                ..BufferAttr::default()
            },
            flags: StreamFlags {
                adjust_latency: true,
                ..StreamFlags::default()
            },
            ..PlaybackStreamParams::default()
        };
        let mixer = mixer.clone();
        let mut samples = Vec::new();
        let source = move |out: &mut [u8]| {
            let frames = out.len() / FRAME as usize;
            samples.resize(frames * 2, 0.0);
            lock(&mixer).fill(&mut samples);
            let bytes = samples.iter().flat_map(|v: &f32| v.to_le_bytes());
            out.iter_mut().zip(bytes).for_each(|(to, v)| *to = v);
            frames * FRAME as usize
        };
        let client = Client::from_env(c"ATOM marbles")?;
        let stream = block_on(client.create_playback_stream(params, source.as_playback_source()))?;
        block_on(stream.source_eof())?;
        Ok(())
    }
}
