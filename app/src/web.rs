//! The same for a page. Files come as JSON: `{"folder": "lamp", "texts": {"app.toml": "..."}}`.

use std::{collections::BTreeMap, sync::Arc};

use js_sys::Uint8Array;
use lohko_render::draw::Renderer;
use lohko_sound::{Listener, Live, Mixer, Sound};
use lohko_terrain::plants::cells;
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, WebGl2RenderingContext};

use crate::{
    Answer, App, Draft, Errand, Fault, Files, Guest, Hearing, Here, Key, Look, Package, Picture,
    Point, Session, Shot, Value,
    acts::is_flat,
    package::{APP, KIT, id_of, uses_of},
    place::Frame,
    smooth::Tuning,
    style::later,
};

#[derive(Deserialize)]
struct Folder {
    folder: String,
    texts: BTreeMap<String, String>,
}

/// The app, and what was heard and has to be written down, by number.
#[wasm_bindgen]
pub struct WebApp(pub(crate) Session, BTreeMap<u64, Vec<u8>>);

#[wasm_bindgen]
pub struct WebDraft(Draft);

#[wasm_bindgen]
impl WebDraft {
    /// The next rows of pixels, as a canvas takes them. Empty when all are done.
    pub fn next(&mut self, rows: usize) -> Vec<u8> {
        self.0.next(rows)
    }
}

/// How many forms of trees are worth growing before a land needs them, by number from zero.
#[wasm_bindgen]
pub fn trees_ahead() -> usize {
    cells::AHEAD
}

/// Grows one of them, in a worker: it takes long.
#[wasm_bindgen]
pub fn grow_tree(number: usize) -> Option<Vec<u8>> {
    cells::grow_ahead(number)
}

/// Whether this page has it.
#[wasm_bindgen]
pub fn has_tree(number: usize) -> bool {
    cells::is_grown(number)
}

/// What a worker has grown.
#[wasm_bindgen]
pub fn tree_grown(number: usize, packed: Vec<u8>) -> bool {
    cells::grown_ahead(number, packed)
}

/// The version of a text, for files that a page reads and writes.
#[wasm_bindgen]
pub fn version_of(text: &str) -> String {
    crate::version_of(text)
}

/// Pages let people write in a field of the browser, which has its own way to copy.
fn page(mut session: Session) -> WebApp {
    session.screen().letters = true;
    WebApp(session, BTreeMap::new())
}

fn point(how: u8) -> Point {
    match how {
        0 => Point::Down,
        1 => Point::Move,
        _ => Point::Up,
    }
}

/// Each fault on a line of its own.
fn lines(faults: Vec<Fault>) -> JsError {
    let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
    JsError::new(&lines.join("\n"))
}

/// Sounds and pictures, by folder. They are not text, so they don't fit into the JSON.
#[wasm_bindgen]
#[derive(Default)]
pub struct WebSounds(BTreeMap<String, Vec<(String, Vec<u8>)>>);

#[wasm_bindgen]
impl WebSounds {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, folder: &str, path: String, bytes: Vec<u8>) {
        let own = self.0.entry(folder.to_owned()).or_default();
        own.push((path, bytes));
    }

    /// A picture that the page brings only when `WebPicture::wanted` names it.
    pub fn later(&mut self, folder: &str, path: String, width: u32, height: u32) {
        self.add(folder, path, later([width, height]));
    }
}

fn package(app: &str, kits: &str, sounds: Option<WebSounds>) -> Result<Package, JsError> {
    let mut sounds = sounds.unwrap_or_default().0;
    let app: Folder = serde_json::from_str(app)?;
    let mut kits: Vec<Folder> = serde_json::from_str(kits)?;
    let uses = app.texts.get(APP).map_or(Vec::new(), |t| uses_of(t));
    kits.retain(|k| {
        let id = k.texts.get(KIT).and_then(|t| id_of(t));
        id.is_some_and(|id| uses.contains(&id))
    });
    let mut read = |f: Folder| {
        let own = sounds.remove(&f.folder).unwrap_or_default();
        Files::from_texts(&f.folder, f.texts)?.with_bytes(own)
    };
    let app = read(app).map_err(lines)?;
    let kits = kits.into_iter().map(read).collect::<Result<_, _>>();
    Package::load(app, kits.map_err(lines)?).map_err(lines)
}

#[wasm_bindgen]
impl WebApp {
    /// A kit that the app doesn't use is left alone.
    #[wasm_bindgen(constructor)]
    pub fn new(
        app: &str,
        kits: &str,
        chance: u32,
        sounds: Option<WebSounds>,
    ) -> Result<WebApp, JsError> {
        console_error_panic_hook::set_once();
        let app = App::start(package(app, kits, sounds)?, chance.into()).map_err(lines)?;
        Ok(page(Session::alone(app)))
    }

    pub fn open(
        app: &str,
        kits: &str,
        saved: &str,
        sounds: Option<WebSounds>,
    ) -> Result<WebApp, JsError> {
        console_error_panic_hook::set_once();
        let app = App::open(package(app, kits, sounds)?, saved).map_err(lines)?;
        Ok(page(Session::alone(app)))
    }

    /// Goes to a host. There is no app until it has answered. `key` is made by chance, and is the
    /// same as before for someone who comes back.
    pub fn guest(invitation: &str, name: &str, key: &str) -> WebApp {
        console_error_panic_hook::set_once();
        page(Session::guest(Guest::new(invitation, name, key)))
    }

    /// The person says who they are, before anything is plugged in. See `Session::introduce`.
    pub fn introduce(&mut self, name: &str, card: &str) {
        self.0.introduce(name, card);
    }

    /// There is a new connection to the host.
    pub fn connected(&mut self) {
        if let Some(guest) = self.0.as_guest() {
            guest.connected();
        }
    }

    /// The files of the host, once after they have come. See `Guest::take_files`.
    pub fn files_to_keep(&mut self) -> Option<Vec<u8>> {
        self.0.as_guest()?.take_files()
    }

    /// Files that were kept, before there is a connection. See `Guest::remember`.
    pub fn remember(&mut self, files: &[u8]) -> bool {
        self.0.as_guest().is_some_and(|g| g.remember(files))
    }

    /// What the host says. An error is why it doesn't let us in.
    pub fn hear(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        let guest = self.0.as_guest();
        guest.map_or(Ok(()), |g| g.hear(bytes).map_err(|why| JsError::new(&why)))
    }

    /// The same for one of many that have come. After the last one `settle` is due, before anything
    /// else is asked of the app. See `Guest::take_in`.
    pub fn take_in(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        let guest = self.0.as_guest();
        guest.map_or(Ok(()), |g| {
            g.take_in(bytes).map_err(|why| JsError::new(&why))
        })
    }

    /// Runs ahead again after what was taken in.
    pub fn settle(&mut self) {
        if let Some(guest) = self.0.as_guest() {
            guest.settle();
        }
    }

    /// Messages for the host, in their order.
    pub fn say(&mut self) -> Vec<Uint8Array> {
        let all = self.0.as_guest().map_or(Vec::new(), Guest::take_out);
        all.iter().map(|b| Uint8Array::from(&b[..])).collect()
    }

    /// How much of the host's world has come, and how much there is, in bytes. See `Guest::coming`.
    pub fn coming(&mut self) -> Vec<f64> {
        let (got, all) = self.0.as_guest().map_or((0, 0), |g| g.coming());
        vec![got as f64, all as f64]
    }

    /// Is the app here?
    pub fn ready(&self) -> bool {
        self.0.app().is_some()
    }

    /// Whether anything in the tree has changed.
    pub fn step(&mut self) -> bool {
        self.0.step()
    }

    pub fn awake(&self) -> bool {
        self.0.awake()
    }

    pub fn between(&self, part: f64) -> f64 {
        self.0.between(part)
    }

    /// How a guest gets on, as JSON, or nothing for a world of one's own. See `Measures`.
    pub fn measures(&mut self) -> Option<String> {
        let all = self.0.measures()?;
        let all = json!({
            "answer": all.answer, "mistake": all.mistake, "buffer": all.buffer, "uneven": all.uneven,
            "host": all.host, "packets": all.packets, "bytes": all.bytes,
        });
        Some(all.to_string())
    }

    /// Turns parts of the smoothing on and off. A `buffer` below 0 follows the connection.
    pub fn tune(&mut self, between: bool, ahead: bool, loose: bool, buffer: f64) {
        let buffer = Some(buffer).filter(|b| *b >= 0.0);
        self.0.tune(Tuning {
            between,
            ahead,
            loose,
            buffer,
        });
    }

    /// For tests. People come when they sit down.
    pub fn join(&mut self, person: u32) {
        if let Some(app) = self.0.app_mut() {
            app.join(person.into());
        }
    }

    pub fn leave(&mut self, person: u32) {
        if let Some(app) = self.0.app_mut() {
            app.leave(person.into());
        }
    }

    pub fn press(&mut self, action: &str, down: bool) {
        self.0.press(action, down);
    }

    /// A device was plugged in: `keys`, `mouse`, `touch` or `gamepad`. Gives its number, or 0.
    pub fn sit(&mut self, kind: &str, name: &str) -> f64 {
        self.0.sit(kind, name).unwrap_or(0) as f64
    }

    pub fn rise(&mut self, device: f64) {
        self.0.rise(device as i64);
    }

    pub fn feel(&mut self, device: f64, control: &str, far: f64) {
        self.0.feel(device as i64, control, far);
    }

    /// Should the page lock the pointer, and give what the mouse does to `feel` alone?
    pub fn grabs(&self) -> bool {
        self.0.grabs()
    }

    /// As `Session::waits`.
    pub fn waits(&self) -> Option<String> {
        self.0.waits()
    }

    /// Does the first person use the 2D tree now?
    pub fn busy(&self) -> bool {
        self.0.busy()
    }

    /// Is this key a button of a gamepad, as the keyboard is two of them?
    pub fn is_button(&self, key: &str) -> bool {
        self.0.is_button(key)
    }

    /// A key goes down. True if it was for the 2D tree, and `feel` must not get it.
    pub fn key(&mut self, device: f64, code: &str, shift: bool, ctrl: bool) -> bool {
        let key = Key {
            code,
            text: None,
            shift,
            ctrl,
        };
        // The page goes on after the last one.
        self.0.key(device as i64, &key, &mut String::new(), false)
    }

    /// 0 is down, 1 moves and 2 is up, at a place in points. True if something of the 2D tree is
    /// there.
    pub fn point(&mut self, x: f32, y: f32, how: u8, touch: bool) -> bool {
        self.0.point([x, y], point(how), touch)
    }

    /// The same for what the 2D tree doesn't want, at a place given in shares of the picture. True
    /// if a camera of the app is there.
    pub fn aim(&mut self, picture: &WebPicture, x: f64, y: f64, how: u8) -> bool {
        self.0.aim(&picture.0, [x, y], point(how))
    }

    pub fn wheel(&mut self, x: f32, y: f32, by: f32) -> bool {
        self.0.wheel([x, y], by)
    }

    pub fn away(&mut self) {
        self.0.screen().away();
    }

    /// Text, from where to where it is selected, and whether it can have more than one line, in
    /// JSON. Nothing if nobody writes.
    pub fn writing(&self) -> Option<String> {
        let all = self.0.writing()?;
        Some(serde_json::to_string(&all).expect("it can be written"))
    }

    pub fn write(&mut self, text: &str, from: u32, to: u32) {
        self.0.write(text, from as usize, to as usize);
    }

    /// What has the focus in the 2D tree, for those who don't see it.
    pub fn said(&self) -> String {
        self.0.said().unwrap_or_default().to_owned()
    }

    /// As `Screen::places`, in JSON.
    pub fn places(&mut self) -> String {
        serde_json::to_string(&self.0.screen().places()).expect("it can be written")
    }

    /// The panels of the app for the first person, in JSON. See `Panel`.
    pub fn panels(&self) -> String {
        serde_json::to_string(&self.0.panels()).expect("it can be written")
    }

    /// As `Screen::dock`, from JSON: `[[12, [0, 40, 400, 600]], [14, null]]`.
    pub fn dock(&mut self, all: &str) {
        let all: Vec<(u32, Option<[f32; 4]>)> = serde_json::from_str(all).unwrap_or_default();
        self.0.screen().dock(&all);
    }

    /// As `Screen::rest`.
    pub fn rest(&mut self, rests: bool) {
        self.0.screen().rest(rests);
    }

    /// A property of a node as JSON, for what the page itself shows in a panel.
    pub fn look(&self, node: u32, name: &str) -> Option<String> {
        Some(self.0.app()?.property(node, name)?.to_string())
    }

    /// How the land would be from above with this seed and these settings, for a page on which one
    /// makes a world. `settings` is a value as JSON.
    pub fn draft(
        &self,
        seed: f64,
        settings: &str,
        x: f64,
        z: f64,
        wide: f64,
        side: usize,
    ) -> Result<WebDraft, JsError> {
        let app = self
            .0
            .app()
            .ok_or_else(|| JsError::new("there is no app"))?;
        let all = [Value::Int(seed as i64), serde_json::from_str(settings)?];
        let draft = app.draft(all, [x, z], wide, side);
        draft.map(WebDraft).map_err(|why| JsError::new(&why))
    }

    /// The tab of a panel was opened or closed.
    pub fn turn(&mut self, node: u32, open: bool) {
        let person = self.0.first();
        self.0.screen().turn(person, node, open);
        self.0.tell();
    }

    /// Does the 2D tree look different from when it was last drawn?
    pub fn stale(&mut self) -> bool {
        self.0.screen().stale()
    }

    pub fn person_of(&self, device: f64) -> Option<f64> {
        self.0.person_of(device as i64).map(|p| p as f64)
    }

    /// What the page should do for people here, as JSON: `[[1, "full", {"List": [{"Flag": true}]}]]`.
    pub fn orders(&mut self) -> String {
        serde_json::to_string(&self.0.orders()).expect("it can be written")
    }

    /// What a script asked for with `machine.recall`: what was last kept, as JSON, or nothing.
    /// `rooms`: is there a server that has rooms? `server`: is this page from that server, so that
    /// `machine.server` works? `invitation` is empty if there is none.
    #[allow(clippy::too_many_arguments)]
    pub fn tell_here(
        &mut self,
        person: f64,
        kept: &str,
        full: bool,
        copy: bool,
        rooms: bool,
        server: bool,
        invitation: &str,
    ) {
        let mut can = vec!["join", "quit"];
        if copy {
            can.extend(["copy", "full"]);
        }
        let shared = |app: &App| app.package().manifest.shared;
        if rooms && self.0.app().is_some_and(shared) {
            can.extend(["host", "rooms"]);
        }
        if server && self.0.app().is_some_and(shared) {
            can.push("server");
        }
        let here = Here {
            kept: serde_json::from_str(kept).ok(),
            can,
            full,
            invitation: Some(invitation.to_owned()).filter(|i| !i.is_empty()),
        };
        self.0.tell_here(person as i64, here);
    }

    /// How things are on the server with rooms: a value as JSON, as `orders` writes them.
    pub fn tell_server(&mut self, person: f64, value: &str) {
        if let Ok(value) = serde_json::from_str(value) {
            self.0.tell_machine(person as i64, "server", value);
        }
    }

    pub fn tell_failed(&mut self, person: f64, why: &str) {
        self.0.tell_machine(person as i64, "failed", why.into());
    }

    pub fn escapes(&self) -> bool {
        self.0.escapes()
    }

    /// Four numbers for each: person, low, high and seconds.
    pub fn rumbles(&mut self) -> Vec<f64> {
        let all = self.0.app_mut().map_or(Vec::new(), App::take_rumbles);
        all.iter()
            .flat_map(|(p, [low, high], s)| [*p as f64, *low, *high, *s])
            .collect()
    }

    /// As `App::shown`, in JSON.
    pub fn tree(&self) -> String {
        let shown = self.0.app().map(App::shown);
        shown.unwrap_or_default().to_string()
    }

    pub fn about(&self) -> String {
        let shown = self.0.app().map(|app| app.package().shown());
        shown.unwrap_or_default().to_string()
    }

    pub fn log(&mut self) -> Vec<String> {
        self.0.app_mut().map_or(Vec::new(), App::take_log)
    }

    /// The bytes of a picture that was wanted, as `screen/map.png`.
    pub fn came(&self, path: &str, bytes: &[u8]) -> Result<(), JsError> {
        let name = path.strip_prefix("screen/").unwrap_or(path);
        let result = self.0.app().map_or(Ok(()), |app| app.came(name, bytes));
        result.map_err(|why| JsError::new(&format!("{path} {why}")))
    }

    /// Whether there is anything to draw.
    pub fn seen(&self) -> bool {
        self.0.app().is_some_and(|app| {
            let tree = app.tree();
            tree.ids().any(|id| is_flat(&tree, id)) || app.has_things()
        })
    }

    /// What the app asks for, as JSON: each folder, and whether it writes there too.
    pub fn asks(&self) -> String {
        let all = self.0.app().map(App::asks);
        serde_json::to_string(&all.unwrap_or_default()).expect("it can be written")
    }

    pub fn allow(&mut self, name: &str, yes: bool) {
        if let Some(app) = self.0.app_mut() {
            app.allow(name, yes);
        }
    }

    /// What else it asks for, as JSON: `{"speech": "why"}`.
    pub fn reasons(&self) -> String {
        let all = self.0.app().map(App::reasons);
        serde_json::to_string(&all).expect("it can be written")
    }

    /// What there is to do wishes with, as `App::able`.
    pub fn able(&mut self, names: Vec<String>) {
        if let Some(app) = self.0.app_mut() {
            app.able(names.iter().map(String::as_str));
        }
    }

    /// What there is to do for the app, as JSON: `[{"wish": {"do": "read", "path": "…"}, "number":
    /// 1}]`, or with `listen`, `transcribe` and `room` instead of `wish`.
    pub fn errands(&mut self) -> String {
        let all = self.0.errands().into_iter().filter_map(|errand| {
            Some(match errand {
                Errand::Wish(number, wish) => json!({ "number": number, "wish": wish }),
                Errand::Listen(number, person) => json!({ "number": number, "listen": person }),
                Errand::Transcribe(number, sound) => {
                    self.1.insert(number, sound);
                    json!({ "number": number, "transcribe": true })
                }
                Errand::Room { address, token } => {
                    json!({ "room": { "address": address, "token": token } })
                }
                // A page is never a host, and knows itself when its line breaks.
                Errand::Enter(..) | Errand::Leave => return None,
            })
        });
        let all: Vec<serde_json::Value> = all.collect();
        serde_json::Value::from(all).to_string()
    }

    /// The WAV file of `transcribe`.
    pub fn heard(&mut self, number: f64) -> Vec<u8> {
        self.1.remove(&(number as u64)).unwrap_or_default()
    }

    /// A sound file, for a wish to say something.
    pub fn spoken(&mut self, number: f64, sound: Vec<u8>) {
        self.0.answer(number as u64, Answer::Said(sound.into()));
    }

    /// For `listen`: a WAV file, or why there is none.
    pub fn listened(&mut self, number: f64, sound: Option<Vec<u8>>, why: &str) {
        self.0.listened(number as u64, sound.ok_or(why.to_owned()));
    }

    /// How loud the person here speaks, 0 to 1.
    pub fn loud(&mut self, level: f64) {
        self.0.loud(level);
    }

    /// The connection to the host is gone. Whoever is in the room where voices are must leave it, and
    /// can ask again when there is another connection.
    pub fn lost(&mut self) {
        if let Some(guest) = self.0.as_guest() {
            guest.lost();
        }
    }

    /// Asks the host for the room where voices are. The answer is `room` in `errands`.
    pub fn enter(&mut self) -> bool {
        self.0.as_guest().is_some_and(Guest::enter)
    }

    /// The voice of someone else, or none any more.
    pub fn voice(&mut self, person: f64, live: Option<WebLive>) {
        if let Some(app) = self.0.app_mut() {
            app.voice(person as i64, live.map(|l| l.0));
        }
    }

    /// As `{"read": {"text": "…"}}`, with its version, or `{"refused": "why"}`.
    pub fn answer(&mut self, number: f64, answer: &str) -> Result<(), JsError> {
        let answer: Answer = serde_json::from_str(answer)?;
        self.0.answer(number as u64, answer);
        Ok(())
    }

    pub fn save(&self) -> String {
        self.0.app().map_or(String::new(), App::save)
    }

    /// Whether a script has asked to save since this was last asked.
    pub fn wants_save(&mut self) -> bool {
        self.0.app_mut().is_some_and(App::wants_save)
    }
}

/// Sound that comes in while it plays. Clones have the same.
#[wasm_bindgen]
pub struct WebLive(Arc<Sound>, Live);

#[wasm_bindgen]
impl WebLive {
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32) -> Self {
        let live = Live::new(rate);
        Self(Arc::new(Sound::live(rate, live.clone())), live)
    }

    pub fn copy(&self) -> Self {
        Self(self.0.clone(), self.1.clone())
    }

    pub fn push(&self, samples: &[f32]) {
        let whole = samples
            .iter()
            .map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16);
        self.1.push(whole);
    }
}

/// As `lohko_sound::Listener`.
#[wasm_bindgen]
pub struct WebListener(Listener, Option<Vec<u8>>);

#[wasm_bindgen]
impl WebListener {
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32) -> Self {
        Self(Listener::new(rate), None)
    }

    /// True when they have stopped.
    pub fn hear(&mut self, samples: &[f32]) -> bool {
        let end = self.0.hear(samples);
        let over = end.is_some();
        self.1 = end.flatten();
        over
    }

    /// The WAV file of it, if they have said anything.
    pub fn take(&mut self) -> Option<Vec<u8>> {
        self.1.take()
    }
}

/// Draws apps on a canvas.
#[wasm_bindgen]
pub struct WebPicture(Picture, HtmlCanvasElement);

#[wasm_bindgen]
impl WebPicture {
    #[wasm_bindgen(constructor)]
    pub fn new(canvas: HtmlCanvasElement) -> Result<WebPicture, JsValue> {
        let context = canvas
            .get_context("webgl2")?
            .ok_or("WebGL2 is not available")?
            .dyn_into::<WebGl2RenderingContext>()?;
        let gl = glow::Context::from_webgl2_context(context);
        Ok(Self(Picture::new(Renderer::new(gl)?), canvas))
    }

    /// For another app.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// As `Picture::trouble`.
    pub fn trouble(&mut self) -> Option<String> {
        self.0.trouble()
    }

    /// As `Picture::wanted`, with the whole path.
    pub fn wanted(&mut self) -> Vec<String> {
        let all = self.0.wanted().into_iter();
        all.map(|name| format!("screen/{name}")).collect()
    }

    /// Where the camera is: its place, and then to its right, up and back.
    pub fn eye(&self, yaw: f32, pitch: f32, far: f32) -> Vec<f64> {
        let eye = self.0.eye(Look { yaw, pitch, far });
        eye.map_or(Vec::new(), |eye| {
            let turn = (0..3).flat_map(|i| eye.turn.map(|row| row[i]));
            eye.at.into_iter().chain(turn).collect()
        })
    }

    /// As `Picture::sees`, where the words of a person stand. Empty if they are nowhere.
    pub fn words_of(&self, app: &WebApp, person: f64, between: f64) -> Vec<f64> {
        let at = app
            .0
            .app()
            .and_then(|app| app.words_at(person as i64, between));
        let seen = at.and_then(|at| self.0.sees(at));
        seen.map_or(Vec::new(), |seen| seen.to_vec())
    }

    /// Local spectator pose. Does not move a game node or send network input.
    pub fn camera_pose(&mut self, x: f64, y: f64, z: f64, yaw: f64, pitch: f64, fov: f64) {
        self.0.gaze = Some(crate::editing::Gaze {
            at: [x, y, z],
            yaw,
            pitch,
            fov: fov.to_radians(),
            near: 0.1,
            far: 400.0,
            lit: false,
        });
    }

    pub fn camera_person(&self, app: &WebApp, person: f64, between: f64) -> Vec<f64> {
        app.0
            .app()
            .and_then(|a| a.words_at(person as i64, between))
            .map_or(Vec::new(), |p| p.to_vec())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn camera_ray(
        &self,
        app: &WebApp,
        x: f64,
        y: f64,
        z: f64,
        dx: f64,
        dy: f64,
        dz: f64,
        far: f64,
    ) -> f64 {
        app.0
            .app()
            .and_then(|a| a.meet(&a.layers(), [x, y, z], [dx, dy, dz], far))
            .map_or(far, |m| m.far)
    }

    /// As `Picture::pending`.
    pub fn pending(&self) -> usize {
        self.0.pending()
    }

    /// Which part of the detail of the land to draw from now on, up to 1.
    pub fn ease(&mut self, part: f64) {
        self.0.ease = part.clamp(0.25, 1.0);
    }

    pub fn effects(&mut self, enabled: bool) {
        self.0.no_insects = false;
        self.0.no_shadows = false;
        self.0.effects = if enabled {
            lohko_render::effects::Effects::all()
        } else {
            Default::default()
        };
    }

    /// Disable a single effect for a paired measurement.
    pub fn omit(&mut self, name: &str) {
        let p = &mut self.0;
        match name {
            "light" => {
                p.effects.rim = false;
                p.effects.bloom = false;
                p.effects.corners = false;
            }
            "shine" => p.effects.surfaces = false,
            "mist" => p.effects.mist = false,
            "beams" => p.effects.beams = false,
            "trees" => p.hard_trees = true,
            "insects" => p.no_insects = true,
            "shadows" => p.no_shadows = true,
            _ => {}
        }
    }

    pub fn route_yaw(&mut self, radians: f64) {
        self.0.route_yaw = radians;
    }

    pub fn draw_budget(&mut self, units: f64) {
        self.0.draw_limit = Some(units);
    }

    pub fn draw_units(&self) -> f64 {
        self.0.draw_units
    }

    pub fn background(&mut self, enabled: bool) {
        self.0.chunks.reset();
        self.0.chunks.enabled = enabled;
    }

    pub fn land_recipe(&mut self) -> Option<Vec<u8>> {
        self.0.chunks.recipe()
    }
    pub fn chunk_requests(&mut self) -> Vec<u32> {
        self.0.chunks.requests()
    }
    pub fn chunk_received(&mut self, job: &[u32], bytes: Vec<u8>) {
        self.0.chunks.receive(job, bytes);
    }

    /// Includes growing plants, which get the time left after terrain.
    pub fn allowance(&mut self, ms: f64) {
        self.0.making = Some(ms.clamp(if self.0.draw_limit.is_some() { 0. } else { 1. }, 8.0));
    }

    /// As `Session::draw`, on the whole canvas, with `sharp` pixels in a point.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        app: &mut WebApp,
        sharp: f32,
        yaw: f32,
        pitch: f32,
        far: f32,
        between: f64,
        seconds: f32,
    ) -> bool {
        let shot = Shot {
            size: (self.1.width() as i32, self.1.height() as i32),
            sharp,
            look: Look { yaw, pitch, far },
            between,
            seconds,
        };
        app.0.draw(&mut self.0, &shot)
    }
}

/// Mixes what is heard of an app.
#[wasm_bindgen]
pub struct WebMixer(Hearing, Mixer);

#[wasm_bindgen]
impl WebMixer {
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32) -> Self {
        Self(Hearing::default(), Mixer::new(rate))
    }

    /// Follows the app. `eye` is from `WebPicture::eye`, and hears if no node does.
    pub fn listen(&mut self, app: &mut WebApp, eye: &[f64]) {
        let eye = <&[f64; 12]>::try_from(eye).ok().map(|e| Frame {
            at: [e[0], e[1], e[2]],
            turn: std::array::from_fn(|i| [e[3 + i], e[6 + i], e[9 + i]]),
            scale: 1.0,
        });
        if let Some(app) = app.0.app_mut() {
            self.1.set(self.0.listen(app, eye.as_ref()));
        }
    }

    pub fn sounds(&self) -> bool {
        self.1.sounds()
    }

    pub fn mute(&mut self, muted: bool) {
        self.1.muted = muted;
    }

    /// So many samples for each ear: left and right take turns.
    pub fn fill(&mut self, count: usize) -> Vec<f32> {
        let mut out = vec![0.0; count.min(1 << 16) * 2];
        self.1.fill(&mut out);
        out
    }
}

/// Scripts, land (including meshes and uploads), meshes, uploads, models.
#[wasm_bindgen]
pub fn picture_times() -> Vec<f64> {
    lohko_terrain::timing::take()
}
