//! Each service against something on this machine that stands for the real one.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc::{Receiver, channel},
};

use lohko_app::{Answer, Turn, Wish};
use lohko_services::{Services, Settings};
use lohko_sound::Sound;
use serde_json::{Value, json};

struct Call {
    head: String,
    body: Value,
}

/// Answers each call with the next of these, and tells what came.
fn stand_in(answers: Vec<(u16, Vec<u8>)>) -> (String, Receiver<Call>) {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", door.local_addr().unwrap());
    let (tell, calls) = channel();
    std::thread::spawn(move || {
        for (status, answer) in answers {
            let (stream, _) = door.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                let low = line.to_lowercase();
                if let Some(count) = low.strip_prefix("content-length:") {
                    length = count.trim().parse().unwrap();
                }
                head.push_str(&low);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = serde_json::from_slice(&body).unwrap();
            tell.send(Call { head, body }).unwrap();
            let mut stream = reader.into_inner();
            let count = answer.len();
            write!(
                stream,
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                 content-length: {count}\r\nconnection: close\r\n\r\n"
            )
            .unwrap();
            stream.write_all(&answer).unwrap();
        }
    });
    (at, calls)
}

fn services(settings: &str) -> Services {
    Services::new(Settings::read(settings).unwrap()).unwrap()
}

fn say(text: &str, voice: Option<&str>) -> Wish {
    Wish::Say {
        text: text.into(),
        voice: voice.map(Into::into),
        language: None,
    }
}

fn why(services: &Services) -> String {
    match services.next().unwrap() {
        (_, Answer::Refused(why)) => why,
        other => panic!("{other:?}"),
    }
}

fn message(content: Value, stop: &str) -> (u16, Vec<u8>) {
    let all = json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": content, "stop_reason": stop, "stop_sequence": null,
        "usage": { "input_tokens": 20, "output_tokens": 5 },
    });
    (200, all.to_string().into_bytes())
}

fn question() -> Wish {
    let turn = |model, text: &str| Turn {
        model,
        text: text.into(),
    };
    Wish::Ask {
        about: "You are a robot.".into(),
        may: vec![("point_to".into(), "Points at a place".into())],
        talk: vec![
            turn(false, "Hello"),
            turn(true, "Good day."),
            turn(false, "Where is the pier?"),
        ],
        keep: None,
    }
}

fn mind(at: &str) -> Services {
    services(&format!("[ask]\nkey = \"secret-key\"\naddress = \"{at}\""))
}

#[test]
fn nothing_is_there_unless_someone_has_set_it() {
    let mut none = services("");
    assert!(none.able().is_empty());
    none.wish(1, say("Hello", None));
    assert!(why(&none).contains("did not work"));
    assert!(none.room("a", 1).is_none());
}

#[test]
fn a_model_sends_something_and_then_answers() {
    let call = json!([{ "type": "tool_use", "id": "toolu_1", "name": "point_to", "input": { "name": "pier" } }]);
    let words = json!([{ "type": "text", "text": "On the left.\n" }]);
    let (at, calls) = stand_in(vec![message(call, "tool_use"), message(words, "end_turn")]);
    let mut own = mind(&at);
    assert_eq!(own.able(), ["ask"]);
    own.wish(7, question());
    let (number, answer) = own.next().unwrap();
    let Answer::Answered {
        text,
        tokens,
        sends,
    } = answer
    else {
        panic!("{answer:?}");
    };
    assert_eq!((number, text.as_str(), tokens), (7, "On the left.", 50));
    assert_eq!(sends, [("point_to".to_owned(), "pier".to_owned())]);

    let first = calls.recv().unwrap();
    assert!(first.head.starts_with("post /v1/messages"));
    assert!(first.head.contains("bearer secret-key"));
    assert!(first.head.contains("server-side-fallback-2026-07-01"));
    let body = &first.body;
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["output_config"]["effort"], "low");
    assert_eq!(body["tools"][0]["name"], "point_to");
    let roles: Vec<_> = body["messages"].as_array().unwrap().iter().collect();
    assert_eq!(roles.len(), 3);
    assert_eq!(roles[1]["role"], "assistant");
    let second = calls.recv().unwrap().body;
    let last = &second["messages"][4]["content"][0];
    assert_eq!(
        (&last["type"], &last["tool_use_id"]),
        (&json!("tool_result"), &json!("toolu_1"))
    );
}

#[test]
fn another_model_goes_on_when_one_declines() {
    let content = json!([
        { "type": "tool_use", "id": "toolu_1", "name": "point_to", "input": { "name": "moon" } },
        { "type": "text", "text": "Good " },
        { "type": "fallback", "from": { "model": "claude-opus-5-5" }, "to": { "model": "claude-opus-5" }, "trigger": { "type": "refusal", "category": null } },
        { "type": "text", "text": "day." },
    ]);
    let (at, _calls) = stand_in(vec![message(content, "end_turn")]);
    let mut own = mind(&at);
    own.wish(1, question());
    let answer = own.next().unwrap().1;
    assert!(
        matches!(&answer, Answer::Answered { text, sends, .. } if text == "Good day." && sends.is_empty()),
        "{answer:?}"
    );
}

#[test]
fn an_app_never_learns_what_went_wrong_inside() {
    let error = json!({ "type": "error", "error": { "type": "authentication_error", "message": "bad secret-key" } });
    let answers = [
        (401, error.to_string().into_bytes()),
        message(json!([]), "refusal"),
        message(json!([]), "max_tokens"),
    ];
    for answer in answers {
        let (at, _calls) = stand_in(vec![answer]);
        let mut own = mind(&at);
        own.wish(1, question());
        assert_eq!(why(&own), "it did not work");
    }
}

#[test]
fn it_stops_when_all_is_used() {
    let mut own = services("most = 1\n[say]\nwith = \"command\"\nrun = [\"cat\"]");
    own.wish(1, say("Hello", None));
    let (_, answer) = own.next().unwrap();
    assert!(
        matches!(&answer, Answer::Said(b) if **b == *b"Hello"),
        "{answer:?}"
    );
    own.wish(2, say("Hello", None));
    assert!(why(&own).contains("is used"));
}

#[test]
fn programs_get_only_plain_voices() {
    let own = "[say]\nwith = \"command\"\nrun = [\"sh\", \"-c\", \"printf '%s' $1; cat\", \"sh\", \"{voice}\"]\nvoice = \"calm\"";
    let mut own = services(own);
    own.wish(1, say(" says; rm", None));
    let (_, answer) = own.next().unwrap();
    assert!(
        matches!(&answer, Answer::Said(b) if **b == *b"calm says; rm"),
        "{answer:?}"
    );
    for odd in ["--help", "a b", "$(id)", "", "../x"] {
        own.wish(2, say("Hello", Some(odd)));
        assert_eq!(why(&own), "it did not work");
    }
}

#[test]
fn a_program_hears_a_file_that_is_gone_after_it() {
    let mut own = services(
        "[hear]\nwith = \"command\"\nrun = [\"sh\", \"-c\", \"head -c 4 $1; echo \\\" $1\\\"\", \"sh\", \"{file}\"]",
    );
    assert_eq!(own.able(), ["hear"]);
    own.transcribe(3, lohko_sound::mono(16_000, &[0; 100]));
    let (3, Answer::Heard { text, .. }) = own.next().unwrap() else {
        panic!();
    };
    let (kind, file) = text.split_once(' ').unwrap();
    assert_eq!(kind, "RIFF");
    // It is taken away just after the answer is made.
    assert!(!std::path::Path::new(file).exists(), "{file}");

    let mut broken = services("[hear]\nwith = \"command\"\nrun = [\"false\"]");
    broken.transcribe(1, lohko_sound::mono(16_000, &[0; 100]));
    assert_eq!(why(&broken), "it did not work");
}

#[test]
fn soniox_says() {
    let samples: Vec<u8> = (0..240i16).flat_map(i16::to_le_bytes).collect();
    let (at, calls) = stand_in(vec![(200, samples), (402, b"no money".to_vec())]);
    let mut own = services(&format!(
        "[say]\nwith = \"soniox\"\nkey = \"secret-key\"\naddress = \"{at}/tts\""
    ));
    own.wish(1, say("Päivää", None));
    let (_, Answer::Said(bytes)) = own.next().unwrap() else {
        panic!();
    };
    assert!((Sound::read(bytes).unwrap().seconds() - 0.01).abs() < 1e-6);
    let call = calls.recv().unwrap();
    assert!(call.head.contains("authorization: bearer secret-key"));
    assert_eq!(call.body["text"], "Päivää");
    own.wish(2, say("Hello", None));
    assert_eq!(why(&own), "it did not work");
}

#[test]
fn soniox_hears() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (tell, address) = channel();
    let (count, bytes) = channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        runtime.unwrap().block_on(async move {
            let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tell.send(format!("ws://{}", door.local_addr().unwrap()))
                .unwrap();
            let stream = door.accept().await.unwrap().0;
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let Some(Ok(Message::Text(start))) = socket.next().await else {
                panic!();
            };
            let start: Value = serde_json::from_str(&start).unwrap();
            assert_eq!(start["sample_rate"], 16_000);
            let mut all = 0;
            loop {
                match socket.next().await.unwrap().unwrap() {
                    Message::Binary(part) => all += part.len(),
                    Message::Text(text) if text.is_empty() => break,
                    other => panic!("{other:?}"),
                }
            }
            count.send(all).unwrap();
            let token =
                |text: &str, sure| json!({ "text": text, "is_final": sure, "language": "fi" });
            for part in [
                json!({ "tokens": [token("Mis", false)] }),
                json!({ "tokens": [token("Missä", true), token(" laituri", false)] }),
                json!({ "tokens": [token(" laituri on?", true), token("<fin>", true)] }),
                json!({ "tokens": [], "finished": true }),
            ] {
                socket.send(Message::text(part.to_string())).await.unwrap();
            }
        });
    });
    let mut own = services(&format!(
        "[hear]\nwith = \"soniox\"\nkey = \"k\"\nlanguages = [\"fi\"]\naddress = \"{}\"",
        address.recv().unwrap()
    ));
    own.transcribe(1, lohko_sound::mono(16_000, &[1; 40_000]));
    let (_, Answer::Heard { text, language }) = own.next().unwrap() else {
        panic!();
    };
    assert_eq!(
        (text.as_str(), language.as_deref()),
        ("Missä laituri on?", Some("fi"))
    );
    assert_eq!(bytes.recv().unwrap(), 80_000);
}

#[test]
fn faults_in_the_file_are_told_without_the_keys() {
    let fault = |text: &str| Settings::read(text).unwrap_err();
    assert!(fault("[ask]\nkey = \"$LOHKO_NO_SUCH_KEY\"").contains("LOHKO_NO_SUCH_KEY is not set"));
    assert!(fault("[ask]\neffort = \"most\"").contains("low, medium or high"));
    assert!(fault("[sing]\nwith = \"soniox\"").contains("sing"));
    let all = Settings::read("[ask]\nkey = \"secret-key\"").unwrap();
    assert!(!format!("{all:?}").contains("secret-key"));
}

#[test]
fn a_program_can_be_the_model_of_an_app_and_of_a_builder() {
    let settings = "[ask]\nrun = [\"sh\", \"-c\", \"cat; echo {about}\"]";
    let mut own = services(settings);
    own.wish(1, question());
    let answer = own.next().unwrap().1;
    let Answer::Answered { text, .. } = answer else {
        panic!("{answer:?}");
    };
    assert!(
        text.starts_with("The person:\nHello\n\nYou answered:\nGood day."),
        "{text}"
    );
    assert!(text.ends_with("You are a robot."), "{text}");

    let settings = Settings::read("[ask]\nrun = [\"cat\"]").unwrap();
    assert_eq!(built(settings), Ok("Know this.\n\nA hut".into()));
    let settings =
        Settings::read("[ask]\nrun = [\"sh\", \"-c\", \"echo no such thing >&2; exit 3\"]");
    assert!(
        built(settings.unwrap())
            .unwrap_err()
            .contains("no such thing")
    );
}

fn built(settings: Settings) -> Result<String, String> {
    let talk = vec![Turn {
        model: false,
        text: "A hut".into(),
    }];
    let mut own = lohko_services::build(settings, "Know this.".into(), talk);
    loop {
        match own.take() {
            Some(answer) => return answer,
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}

#[test]
fn a_builder_gets_a_long_answer_in_pieces() {
    let events = [
        json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message", "role": "assistant",
            "model": "claude-opus-5-5", "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": { "input_tokens": 20, "output_tokens": 1 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "{\"parts\":" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": " []}" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn", "stop_sequence": null }, "usage": { "output_tokens": 9 } }),
        json!({ "type": "message_stop" }),
    ];
    let lines = events.map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()));
    let (at, calls) = stand_in(vec![(200, lines.concat().into_bytes())]);
    let settings = format!("[ask]\nkey = \"secret-key\"\naddress = \"{at}\"");
    assert_eq!(
        built(Settings::read(&settings).unwrap()),
        Ok("{\"parts\": []}".into())
    );
    let body = calls.recv().unwrap().body;
    assert_eq!(
        (&body["stream"], &body["system"]),
        (&json!(true), &json!("Know this."))
    );
    assert_eq!(body["output_config"]["effort"], "medium");
}
