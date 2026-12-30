//! Runs an app without a window, for people on other machines.

use std::{
    io::Read,
    path::Path,
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use crate::{
    App, Asked, Asking, Door, Fault, Package, Session, ask_room, open_files, read_link, secret,
    write_copied, write_save,
};

const STEP: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// Between two saves, if nothing asks for one.
const SAVED: Duration = Duration::from_secs(30);
/// How often an app hears what time it is.
const CLOCK: Duration = Duration::from_secs(60);

pub struct Serve<'a> {
    pub folder: &'a Path,
    /// An address and a port, or a server as `https://play.example.org`. Whoever starts it signs in
    /// there first, and then others come in through that.
    pub at: &'a str,
    pub invitation: Option<&'a str>,
    /// It goes on from there, and is written there.
    pub save: Option<&'a Path>,
    pub chance: u64,
    /// A program has started it, such as `web/rooms.ts`. It gets a line of JSON whenever other
    /// people are there, and the app ends when that program does.
    pub room: bool,
    /// By this word that program tells who of those that it brings is an admin. None is without it.
    pub admins: Option<&'a str>,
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

/// Waits until a save is written.
fn finish(writes: &mut Option<JoinHandle<()>>) {
    if writes.take().is_some_and(|w| w.join().is_err()) {
        eprintln!("a save was not written");
    }
}

fn lines(faults: Vec<Fault>) -> String {
    let all: Vec<String> = faults.iter().map(Fault::to_string).collect();
    all.join("\n")
}

/// Waits until its owner has opened it in a browser. Gives the link, and for how many it is.
fn opened(asked: &Asking) -> Result<(String, i64), String> {
    loop {
        match asked.recv().map_err(|e| e.to_string())? {
            Asked::Open(page, code) => {
                println!("Sign in with Kota and open it here: {page}\nThe code there is {code}.");
            }
            Asked::Invite(link, places) => return Ok((link, places)),
            Asked::Failed(why) => return Err(why),
        }
    }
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
        let mut asked = None;
        let (mut session, mut door);
        if self.at.starts_with("https://") {
            let mut asking = ask_room(self.at, &app.package().manifest)?;
            let (link, places) = opened(&asking)?;
            app.limit_room(places)?;
            session = Session::host(app, files, &read_link(&link)?.1)?;
            door = asking.door().expect("nobody has taken it");
            println!("{name} is open. The invitation is {link}");
            asked = Some(asking);
        } else {
            session = Session::host(app, files, &code)?;
            door = Door::open_for(self.at, self.admins).map_err(|e| format!("{}: {e}", self.at))?;
            println!(
                "{name} is open. The invitation is ws://{}/#{code}",
                door.at()
            );
        }

        let over = self.room.then(until_alone);
        let mut told = None;
        let mut next = Instant::now();
        let (mut saved, mut changed) = (Instant::now(), false);
        // To write a large world takes longer than a step, so another thread does it.
        let mut wanted = false;
        let mut writes: Option<JoinHandle<()>> = None;
        let mut clocked: Option<Instant> = None;
        loop {
            // Scripts have no other way to know what time it is outside of their world.
            let app = session.app_mut().expect("a host has the app");
            if app.awake() && clocked.is_none_or(|at| at.elapsed() >= CLOCK) {
                app.tell_time(SystemTime::now());
                clocked = Some(Instant::now());
            }
            door.tend(&mut session);
            changed |= session.step();
            tend(&mut own, &mut session);
            door.tend(&mut session);
            if let Some((host, _)) = session.as_host() {
                host.take_edits()
                    .iter()
                    .for_each(|line| eprintln!("{line}"));
            }
            let app = session.app_mut().expect("a host has the app");
            app.take_log().iter().for_each(|line| eprintln!("{line}"));
            let alone = over
                .as_ref()
                .is_some_and(|over| over.try_recv() == Err(TryRecvError::Disconnected));
            if let Some(asked) = &mut asked {
                asked.tell(app);
                match asked.try_recv() {
                    Ok(Asked::Invite(link, _)) => println!("The invitation is {link} now"),
                    Ok(Asked::Failed(why)) => {
                        if let Some(file) = self.save {
                            finish(&mut writes);
                            write_save(file, app)
                                .map_err(|e| format!("{}: {e}", file.display()))?;
                        }
                        return Err(why);
                    }
                    _ => {}
                }
            }
            if self.room {
                let roster = app.roster();
                if told.as_ref() != Some(&roster) {
                    println!("{roster}");
                    told = Some(roster);
                }
            }
            let now = Instant::now();
            wanted |= app.wants_save();
            let due = wanted || (changed && (alone || now - saved > SAVED));
            if alone {
                finish(&mut writes);
            }
            let busy = writes.as_ref().is_some_and(|w| !w.is_finished());
            if let Some(file) = self.save.filter(|_| due && !busy) {
                finish(&mut writes);
                let (file, copied) = (file.to_owned(), app.copied());
                writes = Some(thread::spawn(move || {
                    if let Err(error) = write_copied(&file, &copied) {
                        eprintln!("{}: {error}", file.display());
                    }
                }));
                (saved, changed, wanted) = (now, false, false);
            }
            if alone {
                finish(&mut writes);
                return Ok(());
            }
            // One that is late by much doesn't try to catch up with all of it.
            next = (next + STEP).max(now.checked_sub(STEP * 15).unwrap_or(now));
            thread::sleep(next.saturating_duration_since(now));
        }
    }
}
