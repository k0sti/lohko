//! The voices of people, through a room of LiveKit. Each sends what their own microphone hears,
//! and hears the others from where they stand in the world.
//!
//! Its library is large, so it is there only with the feature `voice`.

#[cfg(feature = "voice")]
pub(crate) use there::Voice;

#[cfg(not(feature = "voice"))]
pub(crate) use not_there::Voice;

#[cfg(not(feature = "voice"))]
mod not_there {
    use std::sync::Arc;

    use atom_sound::Sound;

    pub(crate) enum Voice {}

    impl Voice {
        pub fn enter(_: &str, _: &str, _: &str) -> Result<Self, String> {
            Err("this program is built without it: --features voice".into())
        }

        pub fn level(&self) -> f64 {
            match *self {}
        }

        pub fn changed(&mut self) -> Vec<(i64, Option<Arc<Sound>>)> {
            match *self {}
        }

        pub fn people(&self) -> std::vec::IntoIter<i64> {
            match *self {}
        }

        pub fn over(&self) -> bool {
            match *self {}
        }
    }
}

#[cfg(feature = "voice")]
mod there {
    use std::{
        collections::BTreeMap,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU32, Ordering},
            mpsc,
        },
        time::Duration,
    };

    use atom_sound::{Live, Microphone, Sound, loudness};
    use futures_util::StreamExt;
    use livekit::{
        options::TrackPublishOptions,
        prelude::*,
        webrtc::{
            audio_frame::AudioFrame,
            audio_source::{AudioSourceOptions, RtcAudioSource, native::NativeAudioSource},
            audio_stream::native::NativeAudioStream,
        },
    };
    use tokio::{
        runtime::Runtime,
        sync::mpsc::{UnboundedReceiver, unbounded_channel},
    };

    /// WebRTC's own.
    const RATE: u32 = 48_000;
    /// 10 ms.
    const PART: usize = RATE as usize / 100;
    /// Samples that can wait to be sent: 100 ms.
    pub(super) const MOST: usize = PART * 10;
    /// Speech near a microphone has about this loudness, and counts as loud.
    const LOUD: f32 = 0.12;

    pub(super) type News = (i64, Option<Arc<Sound>>);

    /// In a room, until this is dropped.
    pub(crate) struct Voice {
        /// Whom one can hear now.
        there: BTreeMap<i64, Arc<Sound>>,
        news: mpsc::Receiver<News>,
        level: Arc<AtomicU32>,
        over: Arc<AtomicBool>,
        _microphone: Microphone,
        runtime: Option<Runtime>,
    }

    impl Drop for Voice {
        fn drop(&mut self) {
            if let Some(runtime) = self.runtime.take() {
                runtime.shutdown_background();
            }
        }
    }

    impl Voice {
        pub fn enter(title: &str, address: &str, token: &str) -> Result<Self, String> {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            let (tell, news) = mpsc::channel();
            let (hear, heard) = unbounded_channel::<Vec<f32>>();
            let level = Arc::new(AtomicU32::new(0));
            let own = level.clone();
            let take = move |samples: &[f32]| {
                // It goes up at once and down slowly, so that it doesn't flicker between words.
                let now = (loudness(samples) / LOUD).min(1.0);
                let old = f32::from_bits(own.load(Ordering::Relaxed));
                let seconds = samples.len() as f32 / RATE as f32;
                let new = now.max(old - seconds * 2.0).max(0.0);
                own.store(new.to_bits(), Ordering::Relaxed);
                _ = hear.send(samples.to_vec());
            };
            // Without one, others are heard all the same.
            let silent = level.clone();
            let lost = move |why| {
                silent.store(0, Ordering::Relaxed);
                eprintln!("voice: {why}");
            };
            let microphone = Microphone::open(title, RATE, take, lost);
            let over = Arc::new(AtomicBool::new(false));
            let (address, token, end) = (address.to_owned(), token.to_owned(), over.clone());
            runtime.spawn(async move {
                if let Err(why) = stay(&address, &token, heard, tell).await {
                    eprintln!("voice: {why}");
                }
                end.store(true, Ordering::Relaxed);
            });
            Ok(Self {
                there: BTreeMap::new(),
                news,
                level,
                over,
                _microphone: microphone,
                runtime: Some(runtime),
            })
        }

        /// How loud the person here speaks, 0 to 1.
        pub fn level(&self) -> f64 {
            f32::from_bits(self.level.load(Ordering::Relaxed)).into()
        }

        /// All that can be heard, and who can no longer be. An app that comes anew needs all.
        pub fn changed(&mut self) -> Vec<News> {
            let mut gone = Vec::new();
            for (person, sound) in self.news.try_iter() {
                match sound {
                    Some(sound) => _ = self.there.insert(person, sound),
                    None => {
                        self.there.remove(&person);
                        gone.push((person, None));
                    }
                }
            }
            let there = self.there.iter().map(|(p, s)| (*p, Some(s.clone())));
            gone.into_iter().chain(there).collect()
        }

        pub fn people(&self) -> impl Iterator<Item = i64> + '_ {
            self.there.keys().copied()
        }

        /// Has it come to an end?
        pub fn over(&self) -> bool {
            self.over.load(Ordering::Relaxed)
        }
    }

    pub(super) async fn stay(
        address: &str,
        token: &str,
        heard: UnboundedReceiver<Vec<f32>>,
        tell: mpsc::Sender<News>,
    ) -> Result<(), String> {
        let named = |e: RoomError| e.to_string();
        let enter = Room::connect(address, token, RoomOptions::default());
        let enter = tokio::time::timeout(Duration::from_secs(15), enter);
        let (room, mut events) = enter
            .await
            .map_err(|_| "the room does not answer")?
            .map_err(named)?;
        let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 100);
        let own = RtcAudioSource::Native(source.clone());
        let track = LocalAudioTrack::create_audio_track("voice", own);
        let options = TrackPublishOptions {
            source: TrackSource::Microphone,
            ..Default::default()
        };
        room.local_participant()
            .publish_track(LocalTrack::Audio(track), options)
            .await
            .map_err(named)?;
        let sends = tokio::spawn(send(heard, source));
        let of = |p: &RemoteParticipant| p.identity().as_str().parse::<i64>().ok();
        while let Some(event) = events.recv().await {
            let gone = match event {
                RoomEvent::TrackSubscribed {
                    track: RemoteTrack::Audio(track),
                    participant,
                    ..
                } => {
                    if let Some(person) = of(&participant) {
                        let live = Live::new(RATE);
                        let sound = Arc::new(Sound::live(RATE, live.clone()));
                        _ = tell.send((person, Some(sound)));
                        let rate = RATE as i32;
                        let mut stream = NativeAudioStream::new(track.rtc_track(), rate, 1);
                        tokio::spawn(async move {
                            while let Some(frame) = stream.next().await {
                                live.push(frame.data.iter().copied());
                            }
                        });
                    }
                    continue;
                }
                RoomEvent::TrackUnsubscribed { participant, .. }
                | RoomEvent::ParticipantDisconnected(participant) => participant,
                RoomEvent::Disconnected { .. } => break,
                _ => continue,
            };
            if let Some(person) = of(&gone) {
                _ = tell.send((person, None));
            }
        }
        sends.abort();
        _ = room.close().await;
        Ok(())
    }

    /// Waits for what the microphone hears, and adds all that there is. Only the newest is kept:
    /// parts are sent as fast as they are spoken, so one that is late would stay so for ever. False
    /// at the end.
    pub(super) async fn take_in(
        left: &mut Vec<i16>,
        heard: &mut UnboundedReceiver<Vec<f32>>,
    ) -> bool {
        let Some(first) = heard.recv().await else {
            return false;
        };
        let mut next = Some(first);
        while let Some(part) = next {
            left.extend(part.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16));
            next = heard.try_recv().ok();
        }
        let over = left.len().saturating_sub(MOST);
        left.drain(..over);
        true
    }

    /// What the microphone hears, in parts of 10 ms.
    async fn send(mut heard: UnboundedReceiver<Vec<f32>>, source: NativeAudioSource) {
        // What was said before one was in the room is for nobody.
        while heard.try_recv().is_ok() {}
        let mut left: Vec<i16> = Vec::new();
        while take_in(&mut left, &mut heard).await {
            while left.len() >= PART {
                let data: Vec<i16> = left.drain(..PART).collect();
                let frame = AudioFrame {
                    data: data.into(),
                    sample_rate: RATE,
                    num_channels: 1,
                    samples_per_channel: PART as u32,
                };
                if source.capture_frame(&frame).await.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(all(test, feature = "voice"))]
mod tests {
    use std::sync::mpsc;

    use tokio::sync::mpsc::unbounded_channel;

    use super::there::{MOST, stay, take_in};
    use crate::Settings;

    #[tokio::test]
    async fn only_the_newest_waits_to_be_sent() {
        let (hear, mut heard) = unbounded_channel();
        // Two seconds that came while nobody took them.
        for part in 0..200 {
            hear.send(vec![part as f32 / 400.0; 480]).unwrap();
        }
        let mut left = Vec::new();
        assert!(take_in(&mut left, &mut heard).await);
        assert_eq!(left.len(), MOST);
        assert_eq!(left.last(), Some(&((199.0 / 400.0 * 32767.0) as i16)));
        assert!(heard.is_empty());
        drop(hear);
        assert!(!take_in(&mut left, &mut heard).await);
    }

    /// Needs a server of LiveKit: ATOM_LIVEKIT is its address, with the key and secret below.
    #[tokio::test(flavor = "multi_thread")]
    async fn two_hear_each_other() {
        let Ok(address) = std::env::var("ATOM_LIVEKIT") else {
            eprintln!("ATOM_LIVEKIT is not set: skipped");
            return;
        };
        let text = format!(
            "[voice]\naddress = \"{address}\"\nkey = \"testkey\"\n\
             secret = \"a-secret-only-for-tests-0123456789abcdef\""
        );
        let settings = Settings::read(&text).unwrap();
        let room = settings.voice.as_ref().unwrap();
        // One of its own, as those of an earlier run may not have left yet.
        let name = format!("test-{}", atom_app::secret());
        let mut people = Vec::new();
        for person in 1..=2 {
            let (hear, heard) = unbounded_channel();
            let (tell, news) = mpsc::channel();
            let (address, token) = (address.clone(), room.token(&name, person));
            tokio::spawn(async move { stay(&address, &token, heard, tell).await.unwrap() });
            people.push((hear, news));
        }
        // The first says something, and the second nothing.
        let hear = people[0].0.clone();
        tokio::spawn(async move {
            for part in 0.. {
                let wave = |i| ((part * 480 + i) as f32 * 0.05).sin() * 0.5;
                if hear.send((0..480).map(wave).collect()).is_err() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });
        let news = people.remove(1).1;
        let loud = tokio::task::spawn_blocking(move || {
            let patience = std::time::Duration::from_secs(20);
            let (person, sound) = news.recv_timeout(patience).expect("nobody came");
            assert_eq!(person, 1);
            let voice = atom_sound::Voice {
                sound: sound.unwrap(),
                repeat: false,
                from: 0.0,
                volume: 1.0,
                pitch: 1.0,
                place: Default::default(),
                speed: Default::default(),
                near: 1.0,
                far: 2.0,
                cone: None,
                flat: true,
                group: None,
            };
            let mut mixer = atom_sound::Mixer::new(48_000);
            mixer.set(atom_sound::Scene {
                voices: vec![(1, voice)],
                ..Default::default()
            });
            // It takes a while until it sounds, and then it is about as loud as it was.
            let mut most = 0.0f32;
            for _ in 0..500 {
                let mut out = [0.0f32; 960];
                mixer.fill(&mut out);
                most = out.iter().fold(most, |most, v| most.max(v.abs()));
                if most > 0.3 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            most
        });
        let loud = loud.await.unwrap();
        assert!(loud > 0.3, "{loud}");
    }
}
