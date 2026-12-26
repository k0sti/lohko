//! Does wishes for a page: one line of JSON for each, and one for each answer. The first line says
//! what there is. The page's server starts this, and keeps the keys out of the page.

use std::{
    io::{BufRead, Write},
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use lohko_app::{Answer, Wish};
use lohko_services::{Services, Settings};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Line {
    number: u64,
    wish: Option<Wish>,
    /// A WAV file, in base 64.
    transcribe: Option<String>,
}

fn tell(line: &serde_json::Value) {
    let mut out = std::io::stdout().lock();
    // If nobody reads it any more, this ends soon anyway.
    _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn answer(number: u64, answer: &Answer) {
    tell(&match answer {
        Answer::Said(bytes) => json!({ "number": number, "said": STANDARD.encode(bytes) }),
        other => json!({ "number": number, "answer": other }),
    });
}

fn main() {
    let file = std::env::args().nth(1);
    let services = Settings::load(file.as_deref().map(Path::new)).and_then(Services::new);
    let services = services.unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(1);
    });
    tell(&json!({ "able": services.able() }));
    let services = Arc::new(Mutex::new(services));
    let lock = |s: &Arc<Mutex<Services>>| -> Vec<(u64, Answer)> {
        let s = s.lock().unwrap_or_else(PoisonError::into_inner);
        s.answers().collect()
    };
    let own = services.clone();
    std::thread::spawn(move || {
        loop {
            for (number, one) in lock(&own) {
                answer(number, &one);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(line) = serde_json::from_str::<Line>(&line) else {
            eprintln!("a line is not understood");
            continue;
        };
        let mut services = services.lock().unwrap_or_else(PoisonError::into_inner);
        let sound = line.transcribe.map(|text| STANDARD.decode(text));
        match (line.wish, sound) {
            (Some(wish), None) => services.wish(line.number, wish),
            (None, Some(Ok(wav))) => services.transcribe(line.number, wav),
            _ => {
                let why = Answer::Refused("that is not understood".into());
                answer(line.number, &why);
            }
        }
    }
}
