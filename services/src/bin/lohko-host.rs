//! Runs an app for people on other machines, with speech, a language model and voices.

use std::path::{Path, PathBuf};

use lohko_app::Serve;
use lohko_services::{Crew, Services, Settings};

const HELP: &str = "\
lohko-host FOLDER ADDRESS [--invitation TEXT] [--save FILE] [--chance NUMBER]
          [--docs FOLDER] [--allow NAME] [--services FILE]

Runs an app for people on other machines, at an address as 0.0.0.0:7777, or through a server as
https://play.example.org, where you sign in first. --allow lets it have
something that it asks for, as speech, and can be there many times. With what that is done is in
--services, or else in ~/.config/lohko/host.toml.";

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (Some(folder), Some(at)) = (args.next(), args.next()) else {
        return Err(HELP.into());
    };
    if folder.starts_with('-') || at.starts_with('-') {
        return Err(HELP.into());
    }
    let (mut code, mut chance, mut allowed) = (None, 1, Vec::new());
    let [mut save, mut docs, mut services] = [const { None::<PathBuf> }; 3];
    while let Some(arg) = args.next() {
        let value = args.next().ok_or(HELP)?;
        match arg.as_str() {
            "--invitation" => code = Some(value),
            "--save" => save = Some(value.into()),
            "--docs" => docs = Some(value.into()),
            "--services" => services = Some(value.into()),
            "--allow" => allowed.push(value),
            "--chance" => chance = value.parse().map_err(|_| HELP)?,
            _ => return Err(HELP.into()),
        }
    }
    let services = Services::new(Settings::load(services.as_deref())?)?;
    let serve = Serve {
        folder: Path::new(&folder),
        at: &at,
        invitation: code.as_deref(),
        save: save.as_deref(),
        chance,
        room: false,
        admins: None,
    };
    serve.run(
        |app| Crew::for_app(app, services, docs.as_deref(), &allowed),
        Crew::tend,
    )
}

fn main() -> std::process::ExitCode {
    let Err(error) = run() else {
        return std::process::ExitCode::SUCCESS;
    };
    eprintln!("{error}");
    std::process::ExitCode::FAILURE
}
