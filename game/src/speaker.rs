//! Sends what the mixer makes to the speakers.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use atom_game::{sound::Mixer, synth::RATE};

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
        let shared = mixer.clone();
        atom_sound::speak("ATOM marbles", RATE, move |out| lock(&shared).fill(out));
        Self { mixer }
    }

    pub fn mixer(&self) -> MutexGuard<'_, Mixer> {
        lock(&self.mixer)
    }
}
