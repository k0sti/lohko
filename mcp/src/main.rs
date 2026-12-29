//! A server for the Model Context Protocol, on the standard input and output of whoever starts it.

use std::{
    io::{BufRead, Write, stdin, stdout},
    path::PathBuf,
    process::ExitCode,
};

use lohko_mcp::{rpc, world::World};

const HELP: &str = "\
lohko-mcp FOLDER [--save FILE] [--shelf FOLDER]

Runs the world of an app and lets an AI look at it, build in it and take that back. It speaks MCP on
its standard input and output, so an AI starts it: see mcp/README.md.

--save goes on from that file if it is there, and writes it after each change. Without it, what was
built is gone at the end.

--shelf has things to build with, as `just studio-model` makes them. Those that are placed are
written into the folder of the app.";

fn run() -> Result<(), String> {
    let (mut folder, mut save, mut shelf) = (None, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--save" => save = Some(PathBuf::from(args.next().ok_or("--save needs a file")?)),
            "--shelf" => {
                shelf = Some(PathBuf::from(args.next().ok_or("--shelf needs a folder")?));
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            _ if folder.is_none() && !arg.starts_with("--") => folder = Some(PathBuf::from(arg)),
            _ => return Err(format!("{arg} is not known\n\n{HELP}")),
        }
    }
    let mut world = World::open(&folder.ok_or(HELP)?, save, shelf)?;
    let mut out = stdout().lock();
    for line in stdin().lock().split(b'\n') {
        let line = line.map_err(|e| e.to_string())?;
        // What isn't text is answered as a fault, and doesn't end the world.
        let line = String::from_utf8_lossy(&line);
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = rpc::answer(&mut world, &line) {
            let sent = writeln!(out, "{answer}").and_then(|()| out.flush());
            sent.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(text) => {
            eprintln!("{text}");
            ExitCode::FAILURE
        }
    }
}
