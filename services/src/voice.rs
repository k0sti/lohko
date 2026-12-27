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

    use lohko_sound::Sound;

    pub(crate) enum Voice {}

    impl Voice {
        pub fn enter(_: &str, _: &str) -> Result<Self, String> {
            Err("this program is built without it: --features voice".into())
        }

        pub fn speak(&mut self, _: &str, _: bool) {
            match *self {}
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
    use lohko_sound::{Live, Microphone, Sound, loudness};
    use tokio::{
        runtime::Runtime,
        sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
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
        /// Only while the person wants to be heard.
        microphone: Option<Microphone>,
        hear: UnboundedSender<Vec<f32>>,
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
        pub fn enter(address: &str, token: &str) -> Result<Self, String> {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            let (tell, news) = mpsc::channel();
            let (hear, heard) = unbounded_channel::<Vec<f32>>();
            let level = Arc::new(AtomicU32::new(0));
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
                microphone: None,
                hear,
                runtime: Some(runtime),
            })
        }

        /// Opens the microphone, or closes it. `title` is what the system shows for it.
        pub fn speak(&mut self, title: &str, yes: bool) {
            if yes == self.microphone.is_some() {
                return;
            }
            self.microphone = None;
            self.level.store(0, Ordering::Relaxed);
            if !yes {
                return;
            }
            let (own, hear) = (self.level.clone(), self.hear.clone());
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
            let silent = self.level.clone();
            let lost = move |why| {
                silent.store(0, Ordering::Relaxed);
                eprintln!("voice: {why}");
            };
            self.microphone = Some(Microphone::open(title, RATE, take, lost));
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

    /// Needs a server of LiveKit: LOHKO_LIVEKIT is its address, with the key and secret below.
    #[tokio::test(flavor = "multi_thread")]
    async fn two_hear_each_other() {
        let Ok(address) = std::env::var("LOHKO_LIVEKIT") else {
            eprintln!("LOHKO_LIVEKIT is not set: skipped");
            return;
        };
        let text = format!(
            "[voice]\naddress = \"{address}\"\nkey = \"testkey\"\n\
             secret = \"a-secret-only-for-tests-0123456789abcdef\""
        );
        let settings = Settings::read(&text).unwrap();
        let room = settings.voice.as_ref().unwrap();
        // One of its own, as those of an earlier run may not have left yet.
        let name = format!("test-{}", lohko_app::secret());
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
            let voice = lohko_sound::Voice {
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
            let mut mixer = lohko_sound::Mixer::new(48_000);
            mixer.set(lohko_sound::Scene {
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

    /// How loud a tone is in every second sample from `first` on.
    fn loud(sound: &[f32], first: usize, tone: f32) -> f32 {
        let [mut a, mut b] = [0.0f32; 2];
        for (i, v) in sound.iter().skip(first).step_by(2).enumerate() {
            let at = i as f32 * tone * std::f32::consts::TAU / 48_000.0;
            a += v * at.cos();
            b += v * at.sin();
        }
        a.hypot(b) * 4.0 / sound.len() as f32
    }

    /// Someone made up, for worlds that are tried out: it presses keys, sends a tone instead of what
    /// a microphone hears, and writes where everyone is and how loud each tone is in both ears.
    /// LOHKO_GUEST is an invitation, a name, its tone, the tones to listen for, and keys with seconds,
    /// with `|` between: `ws://127.0.0.1:7777/#code|Dan|700|400,900|KeyW 2,- 5`.
    #[test]
    fn a_guest_made_up() {
        use lohko_app::{Errand, Guest, Hearing, Line, Session, read_link, secret};

        let Ok(text) = std::env::var("LOHKO_GUEST") else {
            eprintln!("LOHKO_GUEST is not set: skipped");
            return;
        };
        let parts: Vec<&str> = text.split('|').collect();
        let [link, name, tone, tones, keys] = parts[..] else {
            panic!("{text}")
        };
        let tone: f32 = tone.parse().unwrap();
        let tones: Vec<f32> = tones.split(',').map(|t| t.parse().unwrap()).collect();
        let mut keys = keys.split(',').map(|k| {
            let (key, seconds) = k.split_once(' ').unwrap();
            (key, (seconds.parse::<f64>().unwrap() * 60.0) as usize)
        });
        let (address, code) = read_link(link).unwrap();
        let mut line = Line::to(&address).unwrap();
        let mut session = Session::guest(Guest::new(&code, name, &secret()));
        let device = session.sit("keys", "Keyboard").unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (hear, heard) = unbounded_channel();
        let (tell, news) = mpsc::channel();
        let mut room = Some((heard, tell));
        let mut hearing = Hearing::default();
        let mut mixer = lohko_sound::Mixer::new(48_000);
        let (mut second, mut now) = (Vec::new(), None::<(&str, usize)>);
        let began = std::time::Instant::now();
        for step in 0usize.. {
            let due = std::time::Duration::from_secs_f64(step as f64 / 60.0);
            std::thread::sleep(due.saturating_sub(began.elapsed()));
            line.tend(&mut session).unwrap();
            session.step();
            // A tone of a second, and then half of one without.
            let wave = |i: usize| {
                let at = step * 800 + i;
                let on = if at % 72_000 < 48_000 { 0.4 } else { 0.0 };
                (at as f32 * tone * std::f32::consts::TAU / 48_000.0).sin() * on
            };
            _ = hear.send((0..800).map(wave).collect());
            session.loud(if step * 800 % 72_000 < 48_000 {
                1.0
            } else {
                0.0
            });
            for errand in session.errands() {
                if let Errand::Room { address, token } = errand
                    && let Some((heard, tell)) = room.take()
                {
                    println!("{name} goes to the room of voices");
                    runtime.spawn(async move {
                        let end = stay(&address, &token, heard, tell).await;
                        println!("the room of voices has ended: {end:?}");
                    });
                }
            }
            if room.is_some() && step % 300 == 60 {
                session.as_guest().unwrap().enter();
            }
            if let Some(app) = session.app_mut() {
                if !app.allows("voice") {
                    app.allow("voice", true);
                }
                for (person, sound) in news.try_iter() {
                    app.voice(person, sound);
                }
                mixer.set(hearing.listen(app, None));
                let mut part = [0.0; 1600];
                mixer.fill(&mut part);
                second.extend(part);
                // As long as all tones and their silence.
                if second.len() >= 144_000 {
                    let tree = app.tree();
                    let there = tree.ids().filter_map(|id| {
                        let get = |name| tree.get(id, name).cloned();
                        let [x, y, z] = get("node.place")?.three()?;
                        let yaw = get("look.yaw").and_then(|v| v.number()).unwrap_or(0.0);
                        let called = get("called")?;
                        let called = called.text()?;
                        Some(format!("{called} {x:.1} {y:.1} {z:.1} yaw {yaw:.0}"))
                    });
                    let there: Vec<String> = there.collect();
                    let ears = tones.iter().map(|t| {
                        format!(
                            "{t}: {:.4} {:.4}",
                            loud(&second, 0, *t),
                            loud(&second, 1, *t)
                        )
                    });
                    let ears: Vec<String> = ears.collect();
                    println!("{name} | {} | {}", there.join("; "), ears.join("; "));
                    second.clear();
                }
                now = match now.take() {
                    Some((key, 0)) => {
                        if key != "-" {
                            session.feel(device, key, 0.0);
                        }
                        None
                    }
                    Some((key, left)) => Some((key, left - 1)),
                    None => {
                        let Some(next) = keys.next() else { break };
                        // Nothing is pressed for a while.
                        if next.0 != "-" {
                            session.feel(device, next.0, 1.0);
                        }
                        Some(next)
                    }
                };
            }
            line.tend(&mut session).unwrap();
        }
    }
}
