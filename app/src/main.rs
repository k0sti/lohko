//! Opens an app from its folder without a picture, for trying out and for tests.

use std::{path::Path, process::ExitCode};

use atom_app::{App, Fault, open_folder};

const HELP: &str =
    "atom-app FOLDER [--join PERSON] [--press ACTION] [--steps COUNT] [--chance NUMBER]
         [--save FILE] [--from FILE]

Opens an app and does what follows, in that order. Then it writes the tree.
--press is by the last person who joined, and is let go again a step later.
--from goes on from a file that --save has written, and comes first.";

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
    let mut person = 1;
    for [order, value] in orders {
        match order.as_str() {
            "--join" => {
                person = number(value)?;
                app.join(person);
                app.step();
            }
            "--press" => {
                for down in [true, false] {
                    app.press(person, value, down);
                    app.step();
                }
            }
            "--steps" => {
                for _ in 0..number(value)? {
                    app.step();
                }
            }
            "--save" => std::fs::write(value, app.save()).map_err(|e| format!("{value}: {e}"))?,
            "--chance" | "--from" => {}
            _ => return Err(HELP.into()),
        }
    }
    for line in app.take_log() {
        eprintln!("{line}");
    }
    println!("{:#}", app.shown());
    Ok(())
}
