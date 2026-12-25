//! Sends what is mixed to the speakers, over the socket of PulseAudio, where PipeWire listens too.
//! Without either, and on other systems, all is silent.

/// Asks `fill` for samples, left and right in turns, from a thread of its own and for as long as the
/// program runs. `name` is what the volume control of the desktop shows.
pub fn speak(name: &str, rate: u32, fill: impl FnMut(&mut [f32]) + Send + 'static) {
    #[cfg(target_os = "linux")]
    linux::start(name, rate, fill);
    #[cfg(not(target_os = "linux"))]
    let _ = (name, rate, fill);
}

/// A microphone that is on. It is off again when this is dropped.
pub struct Ear {
    #[cfg(target_os = "linux")]
    _on: std::sync::mpsc::Sender<()>,
}

impl Ear {
    /// Gives `take` what the microphone hears: one channel at so many samples a second. If there is
    /// none, `lost` is told why.
    #[cfg(target_os = "linux")]
    pub fn open(
        name: &str,
        rate: u32,
        take: impl FnMut(&[f32]) + Send + 'static,
        lost: impl FnOnce(String) + Send + 'static,
    ) -> Self {
        let (on, off) = std::sync::mpsc::channel();
        linux::hear(name, rate, take, lost, off);
        Self { _on: on }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open(
        _: &str,
        _: u32,
        _: impl FnMut(&[f32]) + Send + 'static,
        lost: impl FnOnce(String) + Send + 'static,
    ) -> Self {
        lost("a microphone is heard only on Linux yet".into());
        Self {}
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        error::Error,
        ffi::CString,
        sync::{Arc, Mutex, PoisonError, mpsc::Receiver},
        thread,
        time::Duration,
    };

    use futures_executor::block_on;
    use pulseaudio::{
        AsPlaybackSource, Client,
        protocol::{
            ChannelMap, PlaybackStreamParams, RecordStreamParams, SampleFormat, SampleSpec,
            stream::{BufferAttr, StreamFlags},
        },
    };

    /// Two channels of four bytes.
    const FRAME: u32 = 8;
    /// Milliseconds that are sent ahead. With more, sounds would come late.
    const AHEAD: u32 = 40;

    type Fill = Arc<Mutex<dyn FnMut(&mut [f32]) + Send>>;

    /// In a thread of its own, as the server may take its time.
    pub fn start(name: &str, rate: u32, fill: impl FnMut(&mut [f32]) + Send + 'static) {
        let name = CString::new(name).unwrap_or_default();
        let fill: Fill = Arc::new(Mutex::new(fill));
        thread::spawn(move || {
            let mut told = false;
            loop {
                if let Err(error) = play(&name, rate, &fill)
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

    /// Until nobody holds the other end of `off`.
    pub fn hear(
        name: &str,
        rate: u32,
        mut take: impl FnMut(&[f32]) + Send + 'static,
        lost: impl FnOnce(String) + Send + 'static,
        off: Receiver<()>,
    ) {
        let name = CString::new(name).unwrap_or_default();
        let params = RecordStreamParams {
            sample_spec: SampleSpec {
                format: SampleFormat::Float32Le,
                channels: 1,
                sample_rate: rate,
            },
            channel_map: ChannelMap::mono(),
            buffer_attr: BufferAttr {
                // 10 ms.
                fragment_size: rate / 100 * 4,
                ..BufferAttr::default()
            },
            flags: StreamFlags {
                adjust_latency: true,
                ..StreamFlags::default()
            },
            ..RecordStreamParams::default()
        };
        let mut samples = Vec::new();
        let sink = move |bytes: &[u8]| {
            samples.clear();
            samples.extend(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b)),
            );
            take(&samples);
        };
        thread::spawn(move || {
            let hear = || -> Result<(), Box<dyn Error>> {
                let client = Client::from_env(&name)?;
                let _stream = block_on(client.create_record_stream(params, sink))?;
                // It ends with an error when the other end is dropped, as nothing is ever sent.
                let _ = off.recv();
                Ok(())
            };
            if let Err(error) = hear() {
                lost(format!("there is no microphone: {error}"));
            }
        });
    }

    /// Until the server is gone.
    fn play(name: &CString, rate: u32, fill: &Fill) -> Result<(), Box<dyn Error>> {
        let bytes = |ms: u32| rate / 1000 * ms * FRAME;
        let params = PlaybackStreamParams {
            sample_spec: SampleSpec {
                format: SampleFormat::Float32Le,
                channels: 2,
                sample_rate: rate,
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
        let fill = fill.clone();
        let mut samples = Vec::new();
        let source = move |out: &mut [u8]| {
            let frames = out.len() / FRAME as usize;
            samples.resize(frames * 2, 0.0);
            // A panic elsewhere leaves nothing half done that would matter here.
            fill.lock().unwrap_or_else(PoisonError::into_inner)(&mut samples);
            let bytes = samples.iter().flat_map(|v: &f32| v.to_le_bytes());
            out.iter_mut().zip(bytes).for_each(|(to, v)| *to = v);
            frames * FRAME as usize
        };
        let client = Client::from_env(name)?;
        let stream = block_on(client.create_playback_stream(params, source.as_playback_source()))?;
        block_on(stream.source_eof())?;
        Ok(())
    }
}
