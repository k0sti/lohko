//! Runs an app without a window, for people on other machines.

use std::{
    io::Read,
    path::Path,
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    thread,
    time::{Duration, Instant},
};

use crate::{App, Door, Fault, Package, Session, open_files, secret, write_save};

const STEP: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// Between two saves, if nothing asks for one.
const SAVED: Duration = Duration::from_secs(30);

pub struct Serve<'a> {
    pub folder: &'a Path,
    /// An address and a port.
    pub at: &'a str,
    pub invitation: Option<&'a str>,
    /// It goes on from there, and is written there.
    pub save: Option<&'a Path>,
    pub chance: u64,
    /// A program has started it, such as `web/rooms.ts`. It gets a line of JSON whenever other
    /// people are there, and the app ends when that program does.
    pub room: bool,
}

/// Its other end is gone as soon as nobody can write to this program any more.
fn until_alone() -> Receiver<()> {
    let (tell, over) = channel();
    thread::spawn(move || {
        let _tell: Sender<()> = tell;
        let mut some = [0; 256];
        while std::io::stdin().read(&mut some).is_ok_and(|n| n > 0) {}
    });
    over
}

fn lines(faults: Vec<Fault>) -> String {
    let all: Vec<String> = faults.iter().map(Fault::to_string).collect();
    all.join("\n")
}

impl Serve<'_> {
    /// Until something is wrong. `prepare` gets the app before anybody is there, and `tend` does
    /// what it wishes for, after every step.
    pub fn run<T>(
        &self,
        prepare: impl FnOnce(&mut App) -> Result<T, String>,
        mut tend: impl FnMut(&mut T, &mut Session),
    ) -> Result<(), String> {
        let files = open_files(self.folder).map_err(lines)?;
        let package = Package::load(files.0.clone(), files.1.clone()).map_err(lines)?;
        let name = package.manifest.name.clone();
        let mut app = match self.save.filter(|f| f.exists()) {
            Some(file) => {
                let named = |e| format!("{}: {e}", file.display());
                let text = std::fs::read_to_string(file).map_err(|e| named(e.to_string()))?;
                App::open(package, &text).map_err(|f| named(lines(f)))?
            }
            None => App::start(package, self.chance).map_err(lines)?,
        };
        let mut own = prepare(&mut app)?;
        let code = self.invitation.map_or_else(secret, str::to_owned);
        let mut session = Session::host(app, files, &code)?;
        let mut door = Door::open(self.at).map_err(|e| format!("{}: {e}", self.at))?;
        println!(
            "{name} is open. The invitation is ws://{}/#{code}",
            door.at()
        );

        let over = self.room.then(until_alone);
        let mut told = None;
        let mut next = Instant::now();
        let (mut saved, mut changed) = (Instant::now(), false);
        loop {
            door.tend(&mut session);
            changed |= session.step();
            tend(&mut own, &mut session);
            door.tend(&mut session);
            let app = session.app_mut().expect("a host has the app");
            app.take_log().iter().for_each(|line| eprintln!("{line}"));
            let alone = over
                .as_ref()
                .is_some_and(|over| over.try_recv() == Err(TryRecvError::Disconnected));
            if self.room {
                let roster = app.roster();
                if told.as_ref() != Some(&roster) {
                    println!("{roster}");
                    told = Some(roster);
                }
            }
            let now = Instant::now();
            let due = app.wants_save() || (changed && (alone || now - saved > SAVED));
            if let Some(file) = self.save.filter(|_| due) {
                if let Err(error) = write_save(file, app) {
                    eprintln!("{}: {error}", file.display());
                }
                (saved, changed) = (now, false);
            }
            if alone {
                return Ok(());
            }
            // One that is late by much doesn't try to catch up with all of it.
            next = (next + STEP).max(now.checked_sub(STEP * 15).unwrap_or(now));
            thread::sleep(next.saturating_duration_since(now));
        }
    }
}
