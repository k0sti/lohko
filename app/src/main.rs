//! Opens an app from its folder without a picture, for trying out and for tests.

use std::{path::Path, process::ExitCode};

use atom_app::{App, Fault, Hearing, open_folder, play};
use atom_sound::Mixer;

const HELP: &str =
    "atom-app FOLDER [--join PERSON] [--press ACTION] [--steps COUNT] [--chance NUMBER]
         [--save FILE] [--from FILE] [--listen FILE]
atom-app FOLDER --host ADDRESS [--invitation TEXT] [--save FILE]
atom-app FOLDER --test

Opens an app and does what follows, in that order. Then it writes the tree.
--press is by the last person who joined, and is let go again a step later.
--listen writes what a node with `ear` hears of all that into a WAV file.
--from goes on from a file that --save has written, and comes first.

--host opens the app for people on other machines, as 0.0.0.0:7777, until it is stopped. With
--save it goes on from that file if it is there, and writes it now and then.

--test plays the tests of the app, tests/*.koto.";

/// Samples a second.
const RATE: u32 = 48_000;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(text) => {
            eprintln!("{text}");
            ExitCode::FAILURE
        }
    }
}

fn lines(faults: Vec<Fault>) -> String {
    let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
    lines.join("\n")
}

/// Plays the tests of an app, and says how each went.
fn test(folder: &str) -> Result<(), String> {
    let package = open_folder(Path::new(folder)).map_err(lines)?;
    let all = play(&package, 1, &mut |test| match &test.wrong {
        None => println!("ok    {}", test.name),
        Some(why) => println!("WRONG {}\n  {why}", test.name),
    })
    .map_err(lines)?;
    let wrong = all.iter().filter(|t| t.wrong.is_some()).count();
    match (all.len(), wrong) {
        (0, _) => Err("there are no tests: functions `test_...` in tests/*.koto".into()),
        (_, 0) => Ok(()),
        (count, wrong) => Err(format!("{wrong} of {count} tests went wrong")),
    }
}

/// Runs an app for people on other machines.
#[cfg(not(target_arch = "wasm32"))]
fn host(
    folder: &str,
    at: &str,
    code: Option<&String>,
    save: Option<&Path>,
    chance: u64,
) -> Result<(), String> {
    use atom_app::{Door, Package, Session, open_files, secret, write_save};
    use std::time::{Duration, Instant};

    const STEP: Duration = Duration::from_nanos(1_000_000_000 / 60);
    let files = open_files(Path::new(folder)).map_err(lines)?;
    let package = Package::load(files.0.clone(), files.1.clone()).map_err(lines)?;
    let name = package.manifest.name.clone();
    let app = match save.filter(|f| f.exists()) {
        Some(file) => {
            let named = |e| format!("{}: {e}", file.display());
            let text = std::fs::read_to_string(file).map_err(|e| named(e.to_string()))?;
            App::open(package, &text).map_err(|f| named(lines(f)))?
        }
        None => App::start(package, chance).map_err(lines)?,
    };
    let code = code.cloned().unwrap_or_else(secret);
    let mut session = Session::host(app, files, &code)?;
    let mut door = Door::open(at).map_err(|e| format!("{at}: {e}"))?;
    println!(
        "{name} is open. The invitation is ws://{}/#{code}",
        door.at()
    );

    let mut next = Instant::now();
    let (mut saved, mut changed) = (Instant::now(), false);
    loop {
        door.tend(&mut session);
        changed |= session.step();
        door.tend(&mut session);
        let app = session.app_mut().expect("a host has the app");
        app.take_log().iter().for_each(|line| eprintln!("{line}"));
        let now = Instant::now();
        let due = app.wants_save() || (changed && now - saved > Duration::from_secs(30));
        if let Some(file) = save.filter(|_| due) {
            if let Err(error) = write_save(file, app) {
                eprintln!("{}: {error}", file.display());
            }
            (saved, changed) = (now, false);
        }
        // One that is late by much doesn't try to catch up with all of it.
        next = (next + STEP).max(now.checked_sub(STEP * 15).unwrap_or(now));
        std::thread::sleep(next.saturating_duration_since(now));
    }
}

#[cfg(target_arch = "wasm32")]
fn host(_: &str, _: &str, _: Option<&String>, _: Option<&Path>, _: u64) -> Result<(), String> {
    Err("a page can't be a host".into())
}

fn run(args: &[String]) -> Result<(), String> {
    let Some((folder, rest)) = args.split_first().filter(|(f, _)| !f.starts_with('-')) else {
        return Err(HELP.into());
    };
    if rest == ["--test"] {
        return test(folder);
    }
    let (orders, []) = rest.as_chunks::<2>() else {
        return Err(HELP.into());
    };
    let find = |key: &str| orders.iter().find(|o| o[0] == key).map(|o| &o[1]);
    let number = |text: &String| {
        text.parse::<i64>()
            .map_err(|_| format!("{text}: a number?"))
    };
    if let Some(at) = find("--host") {
        let known = ["--host", "--invitation", "--save", "--chance"];
        if orders.iter().any(|o| !known.contains(&o[0].as_str())) {
            return Err(HELP.into());
        }
        let chance = find("--chance").map_or(Ok(1), number)?;
        let (code, save) = (find("--invitation"), find("--save"));
        return host(folder, at, code, save.map(Path::new), chance as u64);
    }
    let package = open_folder(Path::new(folder)).map_err(lines)?;
    for note in &package.notes {
        eprintln!("{note}");
    }
    let mut app = if let Some(file) = find("--from") {
        let saved = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        App::open(package, &saved).map_err(lines)?
    } else {
        let chance = find("--chance").map_or(Ok(1), number)?;
        App::start(package, chance as u64).map_err(lines)?
    };
    let mut listener = find("--listen").map(|_| (Hearing::default(), Mixer::new(RATE)));
    let mut heard = Vec::new();
    let mut step = |app: &mut App| {
        app.step();
        if let Some((hearing, mixer)) = &mut listener {
            let mut part = [0.0; RATE as usize / 60 * 2];
            mixer.set(hearing.listen(app, None));
            mixer.fill(&mut part);
            heard.extend(part);
        }
    };
    let mut person = 1;
    for [order, value] in orders {
        match order.as_str() {
            "--join" => {
                person = number(value)?;
                app.join(person);
                step(&mut app);
            }
            "--press" => {
                for down in [true, false] {
                    app.press(person, value, down);
                    step(&mut app);
                }
            }
            "--steps" => {
                for _ in 0..number(value)? {
                    step(&mut app);
                }
            }
            "--save" => std::fs::write(value, app.save()).map_err(|e| format!("{value}: {e}"))?,
            "--chance" | "--from" | "--listen" => {}
            _ => return Err(HELP.into()),
        }
    }
    if let Some(file) = find("--listen") {
        let wav = atom_sound::wav(RATE, &heard);
        std::fs::write(file, wav).map_err(|e| format!("{file}: {e}"))?;
    }
    for line in app.take_log() {
        eprintln!("{line}");
    }
    println!("{:#}", app.shown());
    Ok(())
}
