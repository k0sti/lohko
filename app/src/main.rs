//! Opens an app from its folder without a picture, for trying out and for tests.

use std::{path::Path, process::ExitCode};

use atom_app::{App, Fault, Hearing, open_folder};
use atom_sound::Mixer;

const HELP: &str =
    "atom-app FOLDER [--join PERSON] [--press ACTION] [--steps COUNT] [--chance NUMBER]
         [--save FILE] [--from FILE] [--listen FILE]

Opens an app and does what follows, in that order. Then it writes the tree.
--press is by the last person who joined, and is let go again a step later.
--listen writes what a node with `ear` hears of all that into a WAV file.
--from goes on from a file that --save has written, and comes first.";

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

fn run(args: &[String]) -> Result<(), String> {
    let Some((folder, rest)) = args.split_first().filter(|(f, _)| !f.starts_with('-')) else {
        return Err(HELP.into());
    };
    let (orders, []) = rest.as_chunks::<2>() else {
        return Err(HELP.into());
    };
    let lines = |faults: Vec<Fault>| {
        let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
        lines.join("\n")
    };
    let find = |key: &str| orders.iter().find(|o| o[0] == key).map(|o| &o[1]);
    let number = |text: &String| {
        text.parse::<i64>()
            .map_err(|_| format!("{text}: a number?"))
    };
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
