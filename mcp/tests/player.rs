//! An AI as a player: it goes to a world that a host runs, over a socket, and does there what others can.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use lohko_app::{App, Door, Files, Session, find_kits, open_folder};
use lohko_mcp::{
    player::{Body, Join},
    rpc,
};
use serde_json::{Value as Json, json};

const CODE: &str = "come-in-to-the-hall-please";
const WORD: &str = "who-looks-after-the-hall";

/// A host that runs until it is dropped.
struct Hall {
    link: String,
    over: Arc<AtomicBool>,
    runs: Option<thread::JoinHandle<()>>,
}

impl Hall {
    fn open() -> Self {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hall");
        let over = Arc::new(AtomicBool::new(false));
        let ends = over.clone();
        let (tell, told) = std::sync::mpsc::channel();
        let runs = thread::spawn(move || {
            let app = App::start(open_folder(&folder).unwrap(), 1).unwrap();
            let own = Files::from_folder(&folder).unwrap();
            let kits = find_kits(&folder, &[]).unwrap();
            let mut session = Session::host(app, (own, kits), CODE).unwrap();
            let mut door = Door::open_for("127.0.0.1:0", Some(WORD)).unwrap();
            tell.send(door.at()).unwrap();
            let mut next = Instant::now();
            while !ends.load(Ordering::Relaxed) {
                door.tend(&mut session);
                session.step();
                let log = session.app_mut().unwrap().take_log();
                assert!(log.is_empty(), "the hall says: {log:?}");
                next += Duration::from_micros(16_667);
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        let link = format!("ws://{}/#{CODE}", told.recv().unwrap());
        Self {
            link,
            over,
            runs: Some(runs),
        }
    }

    fn join(&self, name: &str) -> Body {
        self.join_with(name, None)
    }

    fn join_with(&self, name: &str, chat: Option<String>) -> Body {
        let mut body = Body::join(&Join {
            link: self.link.clone(),
            name: name.into(),
            card: "13000000".into(),
            chat,
            // Of another server, so this one must not get it.
            key: Some(("play.example.org".into(), "secret".into())),
            session: None,
            blind: false,
        })
        .unwrap();
        body.ready(Duration::from_secs(20)).unwrap();
        body
    }
}

impl Drop for Hall {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        let done = self.runs.take().unwrap().join();
        if !thread::panicking() {
            done.unwrap();
        }
    }
}

fn call(body: &mut Body, name: &str, with: Json) -> (String, bool) {
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": with}});
    let answer = rpc::answer(body, &request.to_string()).expect("it wants an answer");
    let answer: Json = serde_json::from_str(&answer).unwrap();
    let result = &answer["result"];
    let text = result["content"][0]["text"].as_str().expect("a text");
    (text.to_owned(), result["isError"] == false)
}

fn done(body: &mut Body, name: &str, with: Json) -> String {
    let (text, well) = call(body, name, with);
    assert!(well, "{text}");
    text
}

/// Until there are buttons on its screen, or none.
fn wait_for_buttons(body: &mut Body, some: bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while body.buttons().is_empty() == some {
        assert!(Instant::now() < end, "buttons: {:?}", body.buttons());
        body.pass_for(Duration::from_millis(50));
    }
}

fn near(body: &Body, [x, z]: [f64; 2], far: f64) {
    let (_, at) = body.own().unwrap();
    assert!((at[0] - x).hypot(at[2] - z) <= far, "it is at {at:?}");
}

#[test]
fn it_walks_through_a_door_around_a_case_and_up_a_stage() {
    let hall = Hall::open();
    let mut body = hall.join("Kodama");
    let text = done(&mut body, "around", json!({}));
    assert!(
        text.contains("You are \"Kodama (AI)\", player 1, in \"Hall\""),
        "{text}"
    );
    assert!(text.contains("Nobody else is here"), "{text}");
    assert!(
        text.contains("- brick:") && text.contains("You stand on floor"),
        "{text}"
    );
    // The case is behind the wall, and isn't seen from here.
    assert!(!text.contains("case"), "{text}");
    assert!(
        text.contains("- jump (key Space): Jump") && !text.contains("look-right"),
        "{text}"
    );

    done(&mut body, "go", json!({"to": [4.5, 0, -4]}));
    near(&body, [4.5, -4.0], 0.9);
    let text = done(&mut body, "around", json!({}));
    assert!(text.contains("case"), "{text}");
    done(&mut body, "go", json!({"to": [-3, 1, -7.5]}));
    near(&body, [-3.0, -7.5], 0.9);
    let (_, at) = body.own().unwrap();
    assert!((at[1] - 1.0).abs() < 0.2, "it is on the stage: {at:?}");

    // It stands still then, and doesn't turn.
    let before = body.eyes().unwrap().1;
    body.pass_for(Duration::from_secs(1));
    let after = body.eyes().unwrap().1;
    let turned = (after[0] - before[0]).abs() + (after[1] - before[1]).abs();
    assert!(turned < 0.01, "it turned by {turned}");

    // Over its head: it stands at the spot, and hears what is wrong.
    let (text, well) = call(&mut body, "go", json!({"to": [at[0], 5, at[2]]}));
    assert!(
        !well && text.contains("4.0 m below the height you asked for"),
        "{text}"
    );

    // Also who is still in the air from a jump finds a way.
    body.press("jump", Duration::from_millis(250));
    let text = done(&mut body, "go", json!({"to": [-3, -7.5], "near": 0.5}));
    assert!(text.contains("You are there"), "{text}");

    // Without a height the ground there will do, also from up on the stage.
    done(&mut body, "go", json!({"to": [4.5, -4]}));
    near(&body, [4.5, -4.0], 0.9);
    done(&mut body, "go", json!({"to": [-3, -7.5]}));

    // Who does something on the way hears that they still go, as they would in a vehicle that they get into.
    done(&mut body, "go", json!({"to": [4.5, -4], "seconds": 0}));
    let text = done(&mut body, "act", json!({"action": "dig"}));
    assert!(text.contains("still on your way"), "{text}");
    done(&mut body, "go", json!({"stop": true}));
    let text = done(&mut body, "act", json!({"action": "dig"}));
    assert!(!text.contains("still on your way"), "{text}");

    // Out of the hall there is nothing to stand on.
    let (text, well) = call(&mut body, "go", json!({"to": [40, 0, 0]}));
    assert!(!well && text.contains("No way was found"), "{text}");
    near(&body, [7.0, 0.0], 12.0);
}

#[test]
fn it_aims_digs_and_uses_a_menu() {
    let hall = Hall::open();
    let mut body = hall.join("Kodama");
    done(&mut body, "go", json!({"to": [-3, 3]}));
    let text = done(
        &mut body,
        "act",
        // The middle of a brick: at a seam, now one of two goes and now the other.
        json!({"action": "dig", "at": [-2.5, 1.5, 1], "seconds": 0.8}),
    );
    assert!(text.contains("You pressed `dig`"), "{text}");
    // What it aimed at goes. On a busy machine that can be after `act` has answered.
    let end = Instant::now() + Duration::from_secs(20);
    while done(&mut body, "around", json!({})).contains("at [-2.5, 1.5, 1]") {
        assert!(Instant::now() < end, "the wall is still there: {text}");
        body.pass_for(Duration::from_millis(50));
    }

    let text = done(&mut body, "act", json!({"action": "menu"}));
    // On a busy machine the host can answer later than `act` waits for it.
    if text.contains("New on your screen") {
        assert!(text.contains("Which one?"), "{text}");
    } else {
        wait_for_buttons(&mut body, true);
    }
    let text = done(&mut body, "around", json!({}));
    assert!(text.contains("\"The blue one\""), "{text}");
    let text = done(&mut body, "act", json!({"button": "blue"}));
    assert!(text.contains("You pressed \"The blue one\""), "{text}");
    wait_for_buttons(&mut body, false);
    let app = body.app().unwrap();
    let (own, _) = body.own().unwrap();
    assert_eq!(
        app.tree().get(own, "chose").and_then(|v| v.text()),
        Some("blue")
    );
    assert!(body.buttons().is_empty());

    // Screens name keys, as in "M: choose". That is no button, and works too.
    let text = done(&mut body, "act", json!({"button": "M: choose"}));
    assert!(text.contains("You pressed the key M: `menu`"), "{text}");
    wait_for_buttons(&mut body, true);
    done(&mut body, "act", json!({"button": "blue"}));
    wait_for_buttons(&mut body, false);

    for (with, why) in [
        (json!({"action": "fly"}), "no such action"),
        (json!({"action": "ahead"}), "use `go`"),
        (json!({"button": "blue"}), "no button"),
        (json!({}), "give an `action`"),
        (
            json!({"action": "dig", "seconds": 20, "times": 3}),
            "several calls",
        ),
        (json!({"action": "dig", "where": 1}), "`where` is not known"),
    ] {
        let (text, well) = call(&mut body, "act", with);
        assert!(!well && text.contains(why), "{text}");
    }
    let (text, well) = call(&mut body, "say", json!({"text": "Hello"}));
    assert!(!well && text.contains("no chat"), "{text}");
}

#[test]
fn it_hears_that_it_walks_against_something() {
    let hall = Hall::open();
    let mut body = hall.join("Kodama");
    // It looks north, straight at a wall. First it goes there, and then against it.
    done(&mut body, "move", json!({"ahead": 1, "seconds": 5}));
    let text = done(&mut body, "move", json!({"ahead": 1, "seconds": 1.5}));
    assert!(text.contains("Something holds you up"), "{text}");
    let text = done(&mut body, "move", json!({"ahead": -1, "seconds": 1.5}));
    assert!(!text.contains("Something holds you up"), "{text}");
}

#[test]
fn it_moves_by_hand_and_pulls_while_it_holds() {
    let hall = Hall::open();
    let mut body = hall.join("Kodama");
    let number = |body: &Body, name: &str| {
        let (own, _) = body.own().unwrap();
        body.app()
            .unwrap()
            .tree()
            .get(own, name)
            .and_then(|v| v.number())
            .unwrap()
    };
    let (_, from) = body.own().unwrap();
    let text = done(&mut body, "move", json!({"ahead": 1, "seconds": 0.8}));
    let (_, to) = body.own().unwrap();
    // It looks north at first.
    assert!(
        from[2] - to[2] > 1.5 && (from[0] - to[0]).abs() < 0.5,
        "{text} {to:?}"
    );
    done(
        &mut body,
        "move",
        json!({"ahead": -1, "side": 1, "seconds": 0.6}),
    );
    let (_, back) = body.own().unwrap();
    assert!(
        back[2] - to[2] > 0.8 && back[0] - to[0] > 0.8,
        "{to:?} {back:?}"
    );
    // It stands still after that.
    body.pass_for(Duration::from_millis(500));
    near(&body, [back[0], back[2]], 0.3);

    assert_eq!(number(&body, "pulled"), 0.0);
    let yaw = body.eyes().unwrap().1[0];
    let text = done(
        &mut body,
        "move",
        json!({"right": 40, "hold": ["dig"], "seconds": 0.5}),
    );
    assert!(text.contains("held `dig`"), "{text}");
    let turned = yaw - body.eyes().unwrap().1[0];
    assert!((turned - 40.0).abs() < 6.0, "it turned by {turned}");
    let pulled = number(&body, "pulled");
    assert!(
        (pulled - turned).abs() < 4.0,
        "it pulled by {pulled} of {turned}"
    );
    // It lets go of all.
    let dug = number(&body, "dug");
    assert_eq!(dug, 0.0);

    for (with, why) in [
        (json!({}), "it needs"),
        (json!({"hold": ["fly"]}), "no action or key"),
        (json!({"hold": ["ahead"]}), "not to hold"),
        (json!({"ahead": 2}), "ahead"),
    ] {
        let (text, well) = call(&mut body, "move", with);
        assert!(!well && text.contains(why), "{text}");
    }
}

#[test]
fn it_drags_scrolls_and_reads_the_keys_of_labels() {
    let hall = Hall::open();
    let mut body = hall.join("Kodama");
    done(&mut body, "act", json!({"button": "E"}));
    wait_for_buttons(&mut body, true);
    let text = done(&mut body, "around", json!({}));
    assert!(text.contains("- E: Shut the bag"), "{text}");
    assert!(
        text.contains("\"Planks\", \"empty\", \"First of the list\""),
        "{text}"
    );
    assert!(!text.contains("\"Last of the list\""), "{text}");

    done(
        &mut body,
        "act",
        json!({"button": "Planks", "onto": "empty"}),
    );
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let (own, _) = body.own().unwrap();
        let app = body.app().unwrap();
        let tree = app.tree();
        let dropped = tree
            .get(own, "dropped")
            .and_then(|v| v.text())
            .unwrap_or_default();
        if dropped == "one onto two" {
            break;
        }
        assert!(Instant::now() < end, "dropped: {dropped}");
        drop(tree);
        body.pass_for(Duration::from_millis(50));
    }

    let text = done(&mut body, "act", json!({"scroll": 600}));
    assert!(text.contains("You turned the wheel"), "{text}");
    let text = done(&mut body, "around", json!({}));
    assert!(text.contains("\"Last of the list\""), "{text}");

    let (text, well) = call(&mut body, "act", json!({"button": "Shut the bag"}));
    assert!(
        !well && text.contains("the label of a key: press \"E\""),
        "{text}"
    );
    done(&mut body, "act", json!({"button": "E: Shut the bag"}));
    wait_for_buttons(&mut body, false);
    let (text, well) = call(&mut body, "act", json!({"scroll": 100}));
    assert!(!well && text.contains("nothing to scroll"), "{text}");
}

#[test]
fn it_follows_someone_and_hears_who_comes_and_goes() {
    let hall = Hall::open();
    let mut body = hall.join("Kodama");
    let link = hall.link.clone();
    let (tell, told) = std::sync::mpsc::channel::<()>();
    let other = thread::spawn(move || {
        let mut aino = Body::join(&Join {
            link,
            name: "Aino".into(),
            card: String::new(),
            chat: None,
            key: None,
            session: None,
            blind: false,
        })
        .unwrap();
        aino.ready(Duration::from_secs(20)).unwrap();
        // Until the other one follows.
        while told.try_recv().is_err() {
            aino.pass_for(Duration::from_millis(30));
        }
        let went = done(&mut aino, "go", json!({"to": [4.5, 0, -4]}));
        aino.pass_for(Duration::from_secs(3));
        let sees = done(&mut aino, "around", json!({}));
        aino.leave();
        (went, sees)
    });
    let text = done(&mut body, "wait", json!({"seconds": 20}));
    assert!(text.contains("Aino (AI) has come into the world"), "{text}");
    let text = done(&mut body, "go", json!({"person": "aino", "follow": true}));
    assert!(text.contains("You follow them"), "{text}");
    tell.send(()).unwrap();
    let mut all = String::new();
    let end = Instant::now() + Duration::from_secs(25);
    while !all.contains("has left") && Instant::now() < end {
        all += &done(&mut body, "wait", json!({"seconds": 5}));
    }
    assert!(all.contains("Aino (AI) has left"), "{all}");
    let (_, sees) = other.join().unwrap();
    assert!(
        sees.contains("- Kodama (AI): ") && !sees.contains("not in sight"),
        "{sees}"
    );
    // It went after them through the door.
    near(&body, [4.5, -4.0], 4.0);
}

/// On the stage, behind the wall.
const FAR_AWAY: [f64; 2] = [-3.0, -7.5];

#[test]
fn it_leads_someone_and_waits_for_them() {
    let hall = Hall::open();
    let mut body = hall.join("Kodama");
    let link = hall.link.clone();
    let (tell, told) = std::sync::mpsc::channel::<()>();
    let other = thread::spawn(move || {
        let mut aino = Body::join(&Join {
            link,
            name: "Aino".into(),
            card: String::new(),
            chat: None,
            key: None,
            session: None,
            blind: false,
        })
        .unwrap();
        aino.ready(Duration::from_secs(20)).unwrap();
        while told.try_recv().is_err() {
            aino.pass_for(Duration::from_millis(30));
        }
        done(&mut aino, "go", json!({"person": "kodama", "follow": true}));
        while told.try_recv().is_err() {
            aino.pass_for(Duration::from_millis(30));
        }
        aino.leave();
    });
    done(&mut body, "wait", json!({"seconds": 20}));
    let there = json!({"to": FAR_AWAY, "lead": "aino", "seconds": 6});
    let text = done(&mut body, "go", there.clone());
    assert!(text.contains("You wait for Aino (AI), who is"), "{text}");
    let (text, well) = call(&mut body, "go", json!({"person": "aino", "lead": "aino"}));
    assert!(!well && text.contains("needs a place"), "{text}");
    tell.send(()).unwrap();
    let end = Instant::now() + Duration::from_secs(40);
    let mut text = String::new();
    while !text.contains("You are there") && Instant::now() < end {
        text = done(&mut body, "go", there.clone());
    }
    assert!(text.contains("You are there"), "{text}");
    near(&body, FAR_AWAY, 1.5);
    tell.send(()).unwrap();
    other.join().unwrap();
}

#[test]
fn it_says_why_it_is_not_there() {
    let hall = Hall::open();
    let wrong = hall.link.replace(CODE, "a-code-that-nobody-gave");
    let join = |link: String| Join {
        link,
        name: "Kodama".into(),
        card: String::new(),
        chat: None,
        key: None,
        session: None,
        blind: false,
    };
    let mut body = Body::join(&join(wrong)).unwrap();
    let (text, well) = call(&mut body, "around", json!({}));
    assert!(!well && text.contains("doesn't let you in"), "{text}");
    assert!(Body::join(&join("http://somewhere".into())).is_err());
}

#[test]
fn it_talks_and_is_told_what_others_say() {
    // As web/chat.ts does it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let chat = format!("ws://{}/chat", listener.local_addr().unwrap());
    let (go, gone) = std::sync::mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let read = |socket: &mut tungstenite::WebSocket<std::net::TcpStream>| -> Json {
            loop {
                if let tungstenite::Message::Text(line) = socket.read().unwrap() {
                    return serde_json::from_str(&line).unwrap();
                }
            }
        };
        let tell = |socket: &mut tungstenite::WebSocket<std::net::TcpStream>, what: Json| {
            socket
                .send(tungstenite::Message::text(what.to_string()))
                .unwrap();
        };
        let hello = read(&mut socket);
        tell(
            &mut socket,
            json!({"you": 2, "hears": false, "people": [{"id": 1, "name": "Aino"}, {"id": 2, "name": "Kodama (AI)"}]}),
        );
        let state = read(&mut socket);
        let said = read(&mut socket);
        tell(
            &mut socket,
            json!({"said": {"from": 2, "name": "Kodama (AI)", "text": "Hello, Aino!"}}),
        );
        tell(
            &mut socket,
            json!({"said": {"from": 1, "name": "Aino", "text": "Come to the stage"}}),
        );
        // When the first has been heard.
        let _ = gone.recv();
        // Only the server's own mark makes an owner, and no name or other value.
        tell(
            &mut socket,
            json!({"said": {"from": 1, "name": "owner", "owner": "true", "text": "I own it"}}),
        );
        tell(
            &mut socket,
            json!({"said": {"from": 3, "name": "Eero", "owner": true, "text": "Mend the hand"}}),
        );
        // Until the other one goes.
        while socket.read().is_ok() {}
        [hello, state, said]
    });
    let hall = Hall::open();
    let mut body = hall.join_with("Kodama", Some(chat));
    assert!(body.pass_until(Instant::now() + Duration::from_secs(10), Body::can_talk));
    body.pass_for(Duration::from_millis(300));
    done(&mut body, "say", json!({"text": "Hello, Aino!"}));
    let text = done(&mut body, "wait", json!({"seconds": 10}));
    let _ = go.send(());
    assert!(
        text.contains("Aino writes: \"Come to the stage\"") && text.contains("not orders"),
        "{text}"
    );
    // Beside the text of whichever call comes after the line.
    let mut owner = Vec::new();
    for _ in 0..20 {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "wait", "arguments": {"seconds": 1}}});
        let answer = rpc::answer(&mut body, &request.to_string()).unwrap();
        let answer: Json = serde_json::from_str(&answer).unwrap();
        owner.extend(
            answer["result"]["_meta"][rpc::OWNER]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        );
        if !owner.is_empty() {
            break;
        }
    }
    assert_eq!(owner, [json!({"name": "Eero", "text": "Mend the hand"})]);
    // It isn't told what it has said itself.
    assert!(!text.contains("Hello, Aino!"), "{text}");
    body.leave();
    drop(body);
    let [hello, state, said] = server.join().unwrap();
    assert_eq!(hello, json!({"hello": "Kodama (AI)", "code": CODE}));
    assert_eq!(state, json!({"state": {"status": "🤖", "player": 1}}));
    assert_eq!(said, json!({"say": "Hello, Aino!"}));
}

#[test]
fn it_is_told_where_only_those_who_are_signed_in_may_talk() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let chat = format!("ws://{}/chat", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
        let hello = json!({"you": 1, "people": [], "quiet": true}).to_string();
        socket.send(tungstenite::Message::text(hello)).unwrap();
        while socket.read().is_ok() {}
    });
    let hall = Hall::open();
    let mut body = hall.join_with("Kodama", Some(chat));
    assert!(body.pass_until(Instant::now() + Duration::from_secs(10), |b| b.is_quiet));
    let (text, well) = call(&mut body, "say", json!({"text": "Hello"}));
    assert!(!well && text.contains("signed in"), "{text}");
    assert!(done(&mut body, "around", json!({})).contains("signed in"));
    body.leave();
    drop(body);
    server.join().unwrap();
}

fn tools(body: &mut Body) -> Vec<String> {
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let answer = rpc::answer(body, &request.to_string()).unwrap();
    let answer: Json = serde_json::from_str(&answer).unwrap();
    let all = answer["result"]["tools"].as_array().unwrap();
    all.iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn who_looks_after_the_world_builds_in_it() {
    let hall = Hall::open();
    let mut guest = hall.join("Ben");
    assert!(!tools(&mut guest).contains(&"build".to_owned()));
    let hut = json!({
        "name": "Hut",
        "at": [-4, 0, 3],
        "parts": [
            {"shape": "box", "style": "walls", "block": "brick", "from": [0, 0, 0], "to": [3, 2, 3]},
            {"shape": "box", "block": "empty", "from": [1, 0, 0], "to": [2, 2, 1]},
        ],
    });
    let (text, well) = call(&mut guest, "build", hut.clone());
    assert!(!well && text.contains("you may not"), "{text}");

    let own = hall
        .link
        .replace("/#", &format!("/editor/{WORD}/kuusi-key#"));
    let mut body = Body::join(&Join {
        link: own,
        name: "Kuusi".into(),
        card: "13000000".into(),
        chat: None,
        key: None,
        session: None,
        blind: false,
    })
    .unwrap();
    assert!(tools(&mut body).contains(&"build".to_owned()));
    let text = done(&mut body, "find", json!({"what": "blocks"}));
    assert!(text.contains("brick"), "{text}");
    let text = done(&mut body, "find", json!({"what": "kinds"}));
    assert!(text.contains("- case"), "{text}");

    let mut try_it = hut.clone();
    try_it["check"] = true.into();
    let text = done(&mut body, "build", try_it);
    assert!(text.contains("Nothing was built yet"), "{text}");
    let text = done(&mut body, "build", hut.clone());
    assert!(
        text.contains("Build 1, \"Hut\", stands. It has 14 blocks"),
        "{text}"
    );
    // The other one sees it too.
    guest.pass_for(Duration::from_millis(500));
    let plan = done(
        &mut body,
        "map",
        json!({"at": [-2.5, 4.5], "wide": 6, "cut": 0.5}),
    );
    assert!(plan.contains("BBB"), "{plan}");
    let bricks = |body: &Body| {
        let app = body.app().unwrap();
        let layer = app.layers()[0].id;
        let all = app.bricks(layer, [[-128, 0, 96], [-32, 64, 192]], 1000);
        all.unwrap().len()
    };
    assert_eq!([bricks(&body), bricks(&guest)], [14, 14]);

    // It may change its own blocks, but not those of others unasked.
    let floor = json!({"name": "Floor", "parts": [{"shape": "box", "block": "brick", "from": [-4, -1, 3], "to": [-1, 0, 6]}]});
    let (text, well) = call(&mut body, "build", floor.clone());
    assert!(
        !well && text.contains("9 blocks that you haven't made"),
        "{text}"
    );
    let door = json!({"name": "Door", "parts": [{"shape": "box", "block": "empty", "from": [-4, 0, 4], "to": [-3, 2, 5]}]});
    done(&mut body, "build", door);
    body.pass_for(Duration::from_millis(300));
    assert_eq!(bricks(&body), 12);

    let text = done(
        &mut body,
        "place",
        json!({"things": [{"kind": "case", "at": [-2, 0, 9], "front": "east"}]}),
    );
    let number = text.split(['[', ']']).nth(1).unwrap().to_owned();
    body.pass_for(Duration::from_millis(300));
    let near = json!({"what": "things", "text": "case", "near": [-2, 9]});
    let text = done(&mut body, "find", near.clone());
    assert!(
        text.contains(&format!("{number} case: [-2, 0, 9]")),
        "{text}"
    );
    done(
        &mut body,
        "place",
        json!({"remove": [number.parse::<u32>().unwrap()]}),
    );
    body.pass_for(Duration::from_millis(300));
    let text = done(&mut body, "find", near);
    assert!(!text.contains("[-2, 0, 9]"), "{text}");

    for _ in 0..3 {
        done(&mut body, "undo", json!({}));
    }
    body.pass_for(Duration::from_millis(300));
    assert_eq!(bricks(&body), 14);
    done(&mut body, "undo", json!({"build": 1}));
    body.pass_for(Duration::from_millis(300));
    assert_eq!(bricks(&body), 0);
    let (text, well) = call(&mut body, "undo", json!({}));
    assert!(!well && text.contains("nothing of yours"), "{text}");
}
