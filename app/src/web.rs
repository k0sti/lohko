//! The same for a page. Files come as JSON: `{"folder": "lamp", "texts": {"app.toml": "..."}}`.

use std::collections::BTreeMap;

use serde::Deserialize;
use wasm_bindgen::prelude::*;

use crate::{
    App, Fault, Files, Package,
    package::{APP, KIT, id_of, uses_of},
};

#[derive(Deserialize)]
struct Folder {
    folder: String,
    texts: BTreeMap<String, String>,
}

#[wasm_bindgen]
pub struct WebApp(App);

/// Each fault on a line of its own.
fn lines(faults: Vec<Fault>) -> JsError {
    let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
    JsError::new(&lines.join("\n"))
}

fn package(app: &str, kits: &str) -> Result<Package, JsError> {
    let app: Folder = serde_json::from_str(app)?;
    let mut kits: Vec<Folder> = serde_json::from_str(kits)?;
    let uses = app.texts.get(APP).map_or(Vec::new(), |t| uses_of(t));
    kits.retain(|k| {
        let id = k.texts.get(KIT).and_then(|t| id_of(t));
        id.is_some_and(|id| uses.contains(&id))
    });
    let app = Files::from_texts(&app.folder, app.texts).map_err(lines)?;
    let kits = kits
        .into_iter()
        .map(|k| Files::from_texts(&k.folder, k.texts))
        .collect::<Result<_, _>>();
    Package::load(app, kits.map_err(lines)?).map_err(lines)
}

#[wasm_bindgen]
impl WebApp {
    /// A kit that the app doesn't use is left alone.
    #[wasm_bindgen(constructor)]
    pub fn new(app: &str, kits: &str, chance: u32) -> Result<WebApp, JsError> {
        console_error_panic_hook::set_once();
        let app = App::start(package(app, kits)?, chance.into()).map_err(lines)?;
        Ok(Self(app))
    }

    pub fn open(app: &str, kits: &str, saved: &str) -> Result<WebApp, JsError> {
        console_error_panic_hook::set_once();
        let app = App::open(package(app, kits)?, saved).map_err(lines)?;
        Ok(Self(app))
    }

    /// Whether anything in the tree has changed.
    pub fn step(&mut self) -> bool {
        !self.0.step().is_empty()
    }

    pub fn awake(&self) -> bool {
        self.0.awake()
    }

    pub fn join(&mut self, person: u32) {
        self.0.join(person.into());
    }

    pub fn leave(&mut self, person: u32) {
        self.0.leave(person.into());
    }

    pub fn press(&mut self, person: u32, action: &str, down: bool) {
        self.0.press(person.into(), action, down);
    }

    /// As `App::shown`, in JSON.
    pub fn tree(&self) -> String {
        self.0.shown().to_string()
    }

    pub fn about(&self) -> String {
        self.0.package().shown().to_string()
    }

    pub fn log(&mut self) -> Vec<String> {
        self.0.take_log()
    }

    pub fn save(&self) -> String {
        self.0.save()
    }
}
