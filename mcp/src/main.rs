//! A server for the Model Context Protocol, on the standard input and output of whoever starts it.

use std::{
    io::{BufRead, Write, stdin, stdout},
    path::PathBuf,
    process::ExitCode,
    sync::mpsc::{RecvTimeoutError, sync_channel},
    time::Instant,
};

use lohko_mcp::{
    acting::describe as describes,
    player::{Body, Join},
    rpc,
    studio::Studio,
    world::World,
};

const HELP: &str = "\
lohko-mcp FOLDER [--save FILE] [--shelf FOLDER] [--studio FOLDER]
lohko-mcp --join LINK [--name NAME] [--card TEXT] [--chat ADDRESS] [--chat-key FILE] [--session FILE] [--blind]
lohko-mcp --describe [--name NAME] [--blind]

Runs the world of an app and lets an AI look at it, build in it and take that back. It speaks MCP on
its standard input and output, so an AI starts it: see mcp/README.md.

--save goes on from that file if it is there, and writes it after each change. Without it, what was
built is gone at the end.

--shelf has things to build with, as `just studio-model` makes them. Those that are placed are
written into the folder of the app.

--studio is the folder `studio` of Lohko, or HOST:FOLDER for one on another computer that ssh gets
into. With it, an AI can paint pictures and make new things of them for the shelf.

--join goes to a shared world as a player whom the AI moves. LINK is an invitation, as people get
it: ws://ADDRESS/#CODE or https://ADDRESS/play#CODE. --name is what it is called there, Kodama if left
out, and everyone sees that it is an AI. --card chooses its look in games that let people choose.
--chat is where the chat of the world is, if the link doesn't tell. --chat-key is a file with the
host of a server and a key, as `play.example.org KEY`, with which an AI may talk there in the world for
everyone. No other server gets it. --session is a file like it, with a session of an account that the AI
has there. With it, it is signed in: it may talk, and change what those who are signed in may change.
--blind is for a computer without a graphics card: there are no pictures.

--describe writes what an AI is told about being a player, as JSON, and goes nowhere. web/mcp.ts asks for it.";

/// The tree spirit of lohko-players, in models/someone.koto of lohko-games.
const SPIRIT: &str = "13000000";

/// An AI that plays. The world doesn't wait for it, so what it asks comes from another thread.
fn play(join: &Join) -> Result<(), String> {
    let mut body = Body::join(join)?;
    let (tell, lines) = sync_channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        for line in stdin().lock().split(b'\n').map_while(Result::ok) {
            if tell.send(line).is_err() {
                return;
            }
        }
    });
    let mut out = stdout().lock();
    loop {
        let next = body.pass();
        let line = match lines.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let line = String::from_utf8_lossy(&line);
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = rpc::answer(&mut body, &line)
            && writeln!(out, "{answer}")
                .and_then(|()| out.flush())
                .is_err()
        {
            break;
        }
    }
    body.leave();
    Ok(())
}

/// The host and the key in a file.
fn key_in(path: &str) -> Result<(String, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    match text.split_whitespace().collect::<Vec<_>>()[..] {
        [host, key] => Ok((host.to_owned(), key.to_owned())),
        _ => Err(format!("{path} should have a host and a key")),
    }
}

fn run() -> Result<(), String> {
    let (mut folder, mut save, mut shelf, mut studio) = (None, None, None, None);
    let (mut link, mut name, mut card, mut chat, mut key) = (None, None, None, None, None);
    let mut session = None;
    let (mut blind, mut describe) = (false, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--save" => save = Some(PathBuf::from(args.next().ok_or("--save needs a file")?)),
            "--shelf" => {
                shelf = Some(PathBuf::from(args.next().ok_or("--shelf needs a folder")?));
            }
            "--studio" => {
                studio = Some(Studio::new(&args.next().ok_or("--studio needs a folder")?)?);
            }
            "--join" => link = Some(args.next().ok_or("--join needs a link")?),
            "--name" => name = Some(args.next().ok_or("--name needs a name")?),
            "--card" => card = Some(args.next().ok_or("--card needs a text")?),
            "--chat" => chat = Some(args.next().ok_or("--chat needs an address")?),
            "--chat-key" => key = Some(key_in(&args.next().ok_or("--chat-key needs a file")?)?),
            "--session" => {
                session = Some(key_in(&args.next().ok_or("--session needs a file")?)?);
            }
            "--blind" => blind = true,
            "--describe" => describe = true,
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            _ if folder.is_none() && !arg.starts_with("--") => folder = Some(PathBuf::from(arg)),
            _ => return Err(format!("{arg} is not known\n\n{HELP}")),
        }
    }
    if describe {
        println!("{}", describes(name.as_deref().unwrap_or("Kodama"), blind));
        return Ok(());
    }
    if let Some(link) = link {
        if folder.is_some() || save.is_some() || shelf.is_some() || studio.is_some() {
            return Err(format!(
                "--join goes to a world that runs already\n\n{HELP}"
            ));
        }
        return play(&Join {
            link,
            name: name.unwrap_or_else(|| "Kodama".into()),
            card: card.unwrap_or_else(|| SPIRIT.into()),
            chat,
            key,
            session,
            blind,
        });
    }
    if name.is_some()
        || card.is_some()
        || chat.is_some()
        || key.is_some()
        || session.is_some()
        || blind
    {
        return Err(format!(
            "--name, --card, --chat, --chat-key, --session and --blind need --join\n\n{HELP}"
        ));
    }
    let mut world = World::open(&folder.ok_or(HELP)?, save, shelf)?;
    if let Some(studio) = studio {
        world = world.with_studio(studio)?;
    }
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
