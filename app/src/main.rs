//! Opens an app from its folder without a picture, for trying out and for tests.

use std::{path::Path, process::ExitCode};

use lohko_app::{App, Fault, Hearing, open_folder, play};
use lohko_sound::Mixer;

const HELP: &str =
    "lohko-app FOLDER [--join PERSON] [--press ACTION] [--steps COUNT] [--chance NUMBER]
         [--save FILE] [--from FILE] [--listen FILE] [--docs FOLDER --allow NAME]
lohko-app FOLDER --host ADDRESS [--max-people N] [--invitation TEXT] [--save FILE] [--docs FOLDER --allow NAME]
lohko-app FOLDER --test
lohko-app FOLDER --chart FILE --around X,Z,METRES
lohko-app FOLDER --cells FILE --model NAME

Opens an app and does what follows, in that order. Then it writes the tree.
--press is by the last person who joined, and is let go again a step later.
--listen writes what a node with `ear` hears of all that into a WAV file.
--from goes on from a file that --save has written, and comes first.

--host opens the app for people on other machines, as 0.0.0.0:7777, until it is stopped. With
--save it goes on from that file if it is there, and writes it now and then. With an ADDRESS as
https://play.example.org it goes through that server: you sign in there in a browser first.

--max-people caps a room at N people (1 to 64), at most eight per connection.
The app’s own maximum still applies.

--docs is where your own files are, and --allow lets the app use a folder there that it asks for in
app.toml. It can be there several times. Without them it reaches none of your files.

--test plays the tests of the app, tests/*.koto.

--chart draws the land of the app from above into a PNG file of 1024 pixels to each side, for a map:
so many METRES along a side, around X,Z in metres from the node with the land.

--cells writes the voxels of a model, models/NAME.koto, into a JSON file. Each of `runs` is x, y, z,
how many there are along z, and the number of the material. `metre` tells how many voxels that is.";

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
    orders: &[[String; 2]],
) -> Result<(), String> {
    let admins = std::env::var("LOHKO_ADMINS").ok();
    let serve = lohko_app::Serve {
        folder: Path::new(folder),
        at,
        invitation: code.map(String::as_str),
        save,
        chance,
        room: std::env::var_os("LOHKO_ROOM").is_some_and(|v| v == "1"),
        admins: admins.as_deref(),
    };
    serve.run(
        |app| {
            let mut limits = orders.iter().filter(|o| o[0] == "--max-people");
            if let Some([_, count]) = limits.next() {
                if limits.next().is_some() {
                    return Err("--max-people may be given only once".into());
                }
                app.limit_room(count.parse().map_err(|_| "invalid --max-people")?)?;
            }
            docs(app, orders)
        },
        |docs, session| {
            if let (Some(docs), Some(app)) = (docs, session.app_mut()) {
                docs.tend(app);
            }
        },
    )
}

#[cfg(target_arch = "wasm32")]
fn host(
    _: &str,
    _: &str,
    _: Option<&String>,
    _: Option<&Path>,
    _: u64,
    _: &[[String; 2]],
) -> Result<(), String> {
    Err("a page can't be a host".into())
}

/// The person's own files, if they let the app have some.
#[cfg(not(target_arch = "wasm32"))]
fn docs(app: &mut App, orders: &[[String; 2]]) -> Result<Option<lohko_app::Docs>, String> {
    let all = |key| orders.iter().filter(move |o| o[0] == key).map(|o| &o[1]);
    let names: Vec<&str> = all("--allow").map(String::as_str).collect();
    let folder = all("--docs").next().map(Path::new);
    lohko_app::Docs::for_app(app, folder, &names)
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
        let known = [
            "--host",
            "--max-people",
            "--invitation",
            "--save",
            "--chance",
            "--docs",
            "--allow",
        ];
        if orders.iter().any(|o| !known.contains(&o[0].as_str())) {
            return Err(HELP.into());
        }
        let chance = find("--chance").map_or(Ok(1), number)?;
        let (code, save) = (find("--invitation"), find("--save"));
        return host(folder, at, code, save.map(Path::new), chance as u64, orders);
    }
    if let Some(file) = find("--chart") {
        let around = find("--around").ok_or(HELP)?;
        let numbers: Result<Vec<f64>, _> = around.split(',').map(str::parse).collect();
        let Ok([x, z, wide]) = numbers.as_deref() else {
            return Err(format!("{around}: three numbers, as 0,0,2000?"));
        };
        if orders.len() != 2 || !(1.0..=1e6).contains(wide) {
            return Err(HELP.into());
        }
        let package = open_folder(Path::new(folder)).map_err(lines)?;
        let app = App::start(package, 1).map_err(lines)?;
        let picture = app.chart([*x, *z], *wide, 1024)?;
        return std::fs::write(file, picture).map_err(|e| format!("{file}: {e}"));
    }
    if let Some(file) = find("--cells") {
        let model = find("--model").ok_or(HELP)?;
        if orders.len() != 2 {
            return Err(HELP.into());
        }
        let package = open_folder(Path::new(folder)).map_err(lines)?;
        let cells = App::start(package, 1).map_err(lines)?.cells(model)?;
        return std::fs::write(file, cells).map_err(|e| format!("{file}: {e}"));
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
    #[cfg(not(target_arch = "wasm32"))]
    let docs = docs(&mut app, orders)?;
    let mut listener = find("--listen").map(|_| (Hearing::default(), Mixer::new(RATE)));
    let mut heard = Vec::new();
    let mut step = |app: &mut App| {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(docs) = &docs {
            docs.tend(app);
        }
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
            "--chance" | "--from" | "--listen" | "--docs" | "--allow" => {}
            _ => return Err(HELP.into()),
        }
    }
    if let Some(file) = find("--listen") {
        let wav = lohko_sound::wav(RATE, &heard);
        std::fs::write(file, wav).map_err(|e| format!("{file}: {e}"))?;
    }
    for line in app.take_log() {
        eprintln!("{line}");
    }
    println!("{:#}", app.shown());
    Ok(())
}
