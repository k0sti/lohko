//! The same for a page. Files come as JSON: `{"folder": "lamp", "texts": {"app.toml": "..."}}`.

use std::collections::BTreeMap;

use atom_render::draw::Renderer;
use atom_sound::Mixer;
use js_sys::Uint8Array;
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, WebGl2RenderingContext};

use crate::{
    App, Fault, Files, Guest, Hearing, Look, Package, Picture, Session,
    package::{APP, KIT, id_of, uses_of},
    place::Frame,
};

#[derive(Deserialize)]
struct Folder {
    folder: String,
    texts: BTreeMap<String, String>,
}

#[wasm_bindgen]
pub struct WebApp(Session);

/// Each fault on a line of its own.
fn lines(faults: Vec<Fault>) -> JsError {
    let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
    JsError::new(&lines.join("\n"))
}

/// Files with sounds, by folder. They are not text, so they don't fit into the JSON.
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
        Files::from_texts(&f.folder, f.texts)?.with_sounds(own)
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
        Ok(Self(Session::alone(app)))
    }

    pub fn open(
        app: &str,
        kits: &str,
        saved: &str,
        sounds: Option<WebSounds>,
    ) -> Result<WebApp, JsError> {
        console_error_panic_hook::set_once();
        let app = App::open(package(app, kits, sounds)?, saved).map_err(lines)?;
        Ok(Self(Session::alone(app)))
    }

    /// Goes to a host. There is no app until it has answered. `key` is made by chance, and is the
    /// same as before for someone who comes back.
    pub fn guest(invitation: &str, name: &str, key: &str) -> WebApp {
        console_error_panic_hook::set_once();
        Self(Session::guest(Guest::new(invitation, name, key)))
    }

    /// There is a new connection to the host.
    pub fn connected(&mut self) {
        if let Some(guest) = self.0.as_guest() {
            guest.connected();
        }
    }

    /// What the host says. An error is why it doesn't let us in.
    pub fn hear(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        let guest = self.0.as_guest();
        guest.map_or(Ok(()), |g| g.hear(bytes).map_err(|why| JsError::new(&why)))
    }

    /// Messages for the host, in their order.
    pub fn say(&mut self) -> Vec<Uint8Array> {
        let all = self.0.as_guest().map_or(Vec::new(), Guest::take_out);
        all.iter().map(|b| Uint8Array::from(&b[..])).collect()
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

    /// A device was plugged in: `keys`, `touch` or `gamepad`. Gives its number, or 0.
    pub fn sit(&mut self, kind: &str, name: &str) -> f64 {
        self.0.sit(kind, name).unwrap_or(0) as f64
    }

    pub fn rise(&mut self, device: f64) {
        self.0.rise(device as i64);
    }

    pub fn feel(&mut self, device: f64, control: &str, far: f64) {
        self.0.feel(device as i64, control, far);
    }

    pub fn person_of(&self, device: f64) -> Option<f64> {
        self.0.person_of(device as i64).map(|p| p as f64)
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

    /// Whether there is a model anywhere in it.
    pub fn seen(&self) -> bool {
        self.0.app().is_some_and(|a| !a.things(0.0, 0.0).is_empty())
    }

    pub fn save(&self) -> String {
        self.0.app().map_or(String::new(), App::save)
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

    /// Where the camera is: its place, and then to its right, up and back.
    pub fn eye(&self, yaw: f32, pitch: f32, far: f32) -> Vec<f64> {
        let eye = self.0.eye(Look { yaw, pitch, far });
        eye.map_or(Vec::new(), |eye| {
            let turn = (0..3).flat_map(|i| eye.turn.map(|row| row[i]));
            eye.at.into_iter().chain(turn).collect()
        })
    }

    /// As `Picture::draw`, on the whole canvas.
    pub fn draw(
        &mut self,
        app: &WebApp,
        yaw: f32,
        pitch: f32,
        far: f32,
        between: f64,
        seconds: f32,
    ) -> bool {
        let size = (self.1.width() as i32, self.1.height() as i32);
        let look = Look { yaw, pitch, far };
        let app = app.0.app();
        app.is_some_and(|app| self.0.draw(app, size, look, between, seconds))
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
