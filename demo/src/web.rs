//! WebGL2 bindings for `web/main.js`.

use glam::Vec3;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, WebGl2RenderingContext};

use crate::{
    app::{App, Mode, Settings},
    bench,
    drawn::{CELL, Cause, Map},
    flow,
    grow::{
        picture::picture,
        recipe::{self, Recipe},
        search::{DEPTH, Measures},
        species::SPECIES,
        wall,
    },
    landscape::Terrain,
    params::{self, Params},
    scene::Scene,
    terrain::SEA_METRES,
    testbed,
};
use lohko_pads::pad::Pad;

#[wasm_bindgen]
pub struct Demo(App);

#[wasm_bindgen]
impl Demo {
    #[wasm_bindgen(constructor)]
    pub fn new(canvas: HtmlCanvasElement) -> Result<Demo, JsValue> {
        console_error_panic_hook::set_once();
        let context = canvas
            .get_context("webgl2")?
            .ok_or("WebGL2 is not available")?
            .dyn_into::<WebGl2RenderingContext>()?;
        let gl = glow::Context::from_webgl2_context(context);
        Ok(Demo(App::new(gl, Settings::default())?))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set(
        &mut self,
        scene: &str,
        depth: u8,
        max_lod: u8,
        detail: f32,
        tint_lod: bool,
        outlines: bool,
    ) -> Result<(), JsValue> {
        // The menu has a world from a file as a scene.
        let scene = match scene {
            "file" if self.0.opened() => self.0.settings().scene,
            _ => {
                let scene = Scene::from_name(scene).ok_or("unknown scene")?;
                self.0.close();
                scene
            }
        };
        self.0.set(Settings {
            scene,
            depth,
            max_lod,
            detail,
            tint_lod,
            outlines,
            ..self.0.settings()
        });
        Ok(())
    }

    /// `smooth` is 0 for plain voxels to 1 for dual contouring. The others are
    /// for the huge scene.
    pub fn set_view(&mut self, smooth: f32, plants: bool, walls: bool) {
        self.0.set(Settings {
            smooth,
            plants,
            walls,
            ..self.0.settings()
        });
    }

    /// How the huge scene is seen: fly, walk or cube, with a side of 2^`cube` metres.
    pub fn set_mode(&mut self, name: &str, cube: u8) -> Result<(), JsValue> {
        let mode = Mode::from_name(name).ok_or("unknown mode")?;
        self.0.set(Settings {
            mode,
            cube,
            ..self.0.settings()
        });
        Ok(())
    }

    /// The parameters of the huge terrain with their limits, as JSON.
    pub fn params() -> String {
        params::json()
    }

    pub fn set_param(&mut self, key: &str, value: f64) -> Result<(), JsValue> {
        let mut settings = self.0.settings();
        settings.params.set_by_key(key, value)?;
        self.0.set(settings);
        Ok(())
    }

    pub fn param(&self, key: &str) -> Option<f64> {
        self.0.settings().params.by_key(key)
    }

    /// The biomes with their settings, as JSON.
    pub fn biomes() -> String {
        params::biomes()
    }

    /// Fly to the nearest land of a biome, by its place in `biomes`. False if none
    /// was found.
    pub fn visit(&mut self, biome: usize) -> bool {
        let biome = params::Biome::ALL.get(biome);
        biome.is_some_and(|b| self.0.visit(*b))
    }

    /// Number of bars in the terrain spectrum, the shortest waves first.
    pub fn bars() -> usize {
        params::BANDS
    }

    /// Shortest and longest waves of a bar, for people.
    pub fn bar_waves(&self, bar: usize) -> Vec<String> {
        let wave = self.0.settings().params.wavelength(bar);
        [wave, 2.0 * wave].map(params::length).into()
    }

    /// Landforms outside the spectrum, with their place on its axis, as JSON.
    pub fn landforms(&self) -> String {
        params::landforms(&self.0.settings().params)
    }

    /// How people read a value of a parameter.
    pub fn describe(&self, key: &str, value: f64) -> String {
        self.0.settings().params.describe_by_key(key, value)
    }

    /// The steps of the generator, as JSON.
    pub fn steps() -> String {
        flow::json()
    }

    /// Changes when the camera or a setting does.
    pub fn line(&self) -> String {
        format!("{:?}{:?}", self.0.line(1.0), self.0.settings().params)
    }

    /// What they do along a line of some metres through the camera, as JSON. `changes`
    /// are settings that are being tried: `key=value`, with spaces between.
    pub fn flow(&self, metres: f64, changes: &str) -> Result<String, JsValue> {
        let mut params = self.0.settings().params;
        for (key, value) in changes.split_whitespace().filter_map(|c| c.split_once('=')) {
            params.set_by_key(key, value.parse().unwrap_or(f64::NAN))?;
        }
        Ok(flow::Flow::new(&params, &self.0.line(metres)).json())
    }

    pub fn reset_params(&mut self) {
        self.0.set(Settings {
            params: Default::default(),
            forms: Default::default(),
            ..self.0.settings()
        });
    }

    /// Put the flying camera down where it is.
    pub fn land(&mut self) {
        self.0.land();
    }

    /// Throw something. False in scenes without physics.
    pub fn throw_thing(&mut self) -> bool {
        self.0.throw()
    }

    /// Take away all that was thrown.
    pub fn clear_things(&mut self) {
        self.0.clear();
    }

    pub fn drag(&mut self, dx: f32, dy: f32) {
        self.0.drag(dx, dy);
    }

    pub fn scroll(&mut self, steps: f32) {
        self.0.scroll(steps);
    }

    /// The state of a gamepad with the standard mapping, for the next `steer`.
    pub fn hear_pad(&mut self, sticks: &[f32], buttons: &[f32]) {
        let mut pad = Pad::default();
        pad.sticks.iter_mut().zip(sticks).for_each(|(p, v)| *p = *v);
        pad.buttons
            .iter_mut()
            .zip(buttons)
            .for_each(|(p, v)| *p = *v);
        self.0.pads.hear(&pad);
    }

    /// Go right, up and forward by keys, and do what gamepads ask for. True if one
    /// changed the settings.
    pub fn steer(&mut self, right: f32, up: f32, forward: f32, seconds: f32) -> bool {
        self.0.steer(Vec3::new(right, up, forward), seconds)
    }

    /// Let the huge scene follow a map, a file of `lohko-land/2` to `5`. The first time one comes to its
    /// middle, and then stays where one is.
    pub fn follow(&mut self, map: &[u8]) -> Result<(), JsValue> {
        self.0.follow(Map::read(map).ok_or("this is not a map")?);
        Ok(())
    }

    /// Where one is in the huge scene, and which way one looks: x, metres above the sea, z,
    /// yaw and pitch.
    pub fn place(&self) -> Vec<f64> {
        let fly = &self.0.fly;
        let [x, y, z] = fly.position.to_array();
        vec![x, y - SEA_METRES, z, fly.yaw.into(), fly.pitch.into()]
    }

    /// Put the flying camera at a place, `above` the ground.
    pub fn look(&mut self, x: f64, z: f64, above: f64, yaw: f32, pitch: f32) {
        self.0.look(x, z, above, yaw, pitch);
    }

    pub fn frame(&mut self, width: i32, height: i32) {
        self.0.frame((width, height));
    }

    pub fn status(&self) -> String {
        self.0.status()
    }

    pub fn renderer(&self) -> String {
        self.0.renderer.description()
    }

    /// RGBA rows, top first.
    pub fn pixels(&mut self, width: i32, height: i32) -> Result<Vec<u8>, JsValue> {
        Ok(self.0.pixels((width, height))?)
    }

    /// The screens of the testbed, as JSON.
    pub fn testbed() -> String {
        testbed::json()
    }

    /// Show a world from an `IOWORLD1` file.
    pub fn open(&mut self, file: &[u8]) -> Result<(), JsValue> {
        Ok(self.0.open(file)?)
    }

    /// Set up a picture of the testbed.
    pub fn show(&mut self, view: &str) -> Result<(), JsValue> {
        Ok(testbed::show(&mut self.0, view, false)?)
    }

    /// The settings of the view now, as `set` and `set_view` take them.
    pub fn view(&self) -> String {
        let s = self.0.settings();
        let scene = if self.0.opened() {
            "file"
        } else {
            s.scene.name()
        };
        format!(
            "{{\"scene\":{:?},\"depth\":{},\"lod\":{},\"detail\":{},\"tint\":{},\"outlines\":{},\"smooth\":{},\"plants\":{},\"walls\":{},\"form\":{:?},\"mode\":{:?},\"cube\":{}}}",
            scene,
            s.depth,
            s.max_lod,
            s.detail,
            s.tint_lod,
            s.outlines,
            s.smooth,
            s.plants,
            s.walls,
            s.recipe.text(),
            s.mode.name(),
            s.cube
        )
    }

    /// Show a grown form, by its text.
    pub fn set_form(&mut self, text: &str) -> Result<(), JsValue> {
        self.0.set(Settings {
            recipe: Recipe::parse(text)?,
            ..self.0.settings()
        });
        Ok(())
    }

    pub fn set_form_number(&mut self, key: &str, value: f64) -> Result<(), JsValue> {
        let mut settings = self.0.settings();
        settings.recipe.set(key, value)?;
        self.0.set(settings);
        Ok(())
    }

    /// Where the form's numbers are from, as JSON.
    pub fn form_origins(&self) -> String {
        self.0.settings().recipe.origins()
    }

    pub fn form_number(&self, key: &str) -> Option<f64> {
        self.0.settings().recipe.get(key)
    }

    /// The plants of the huge scene with the texts of their forms, as JSON.
    pub fn plants(&self) -> String {
        self.0.settings().forms.json()
    }

    /// Grow a plant of the huge scene from a form, by its text. Without one, as usual.
    pub fn set_plant(&mut self, name: &str, text: &str) -> Result<(), JsValue> {
        let mut settings = self.0.settings();
        let form = match text {
            "" => Settings::default().forms.get(name)?,
            text => Recipe::parse(text)?,
        };
        settings.forms.set(name, form)?;
        self.0.set(settings);
        Ok(())
    }

    /// See [`App::grow`].
    pub fn grow(&mut self, what: &str) -> bool {
        self.0.grow(what)
    }

    /// Draw picture `index` of the testbed, as RGBA rows.
    pub fn picture(&mut self, index: usize) -> Result<Vec<u8>, JsValue> {
        let (_, _, view) = testbed::views().nth(index).ok_or("no such picture")?;
        Ok(testbed::picture(&mut self.0, view)?.0)
    }

    /// Run a check of the testbed. The first character tells how it went: + or -.
    pub fn check(&self, screen: usize, check: usize) -> String {
        match (testbed::SCREENS[screen].checks[check].run)() {
            Ok(said) => format!("+{said}"),
            Err(said) => format!("-{said}"),
        }
    }

    /// Run benchmark case `index`; JSON, or undefined past the last one.
    pub fn bench(&mut self, index: usize) -> Result<Option<String>, JsValue> {
        let measurement = if let Some(case) = bench::CPU.get(index) {
            case()
        } else if let Some(case) = bench::GPU.get(index - bench::CPU.len()) {
            case(&mut self.0)?
        } else {
            return Ok(None);
        };
        Ok(Some(measurement.json()))
    }
}

/// The land that Lohko makes by itself, for a map to lie on: `count` times `count` cells from the
/// corner at `x` and `z`, over `metres`, a row for each step to larger Z. Each has eight numbers, as
/// `drawn::Cause` has them. `changes` are settings of the land: `key=value`, with spaces between.
#[wasm_bindgen]
pub fn ground(x: f64, z: f64, metres: f64, count: u32, changes: &str) -> Result<Vec<f32>, JsValue> {
    let mut params = Params::default();
    for (key, value) in changes.split_whitespace().filter_map(|c| c.split_once('=')) {
        params.set_by_key(key, value.parse().unwrap_or(f64::NAN))?;
    }
    let (land, cell) = (Terrain::new(&params), metres / f64::from(count));
    let mut all = Vec::with_capacity(8 * (count * count) as usize);
    for n in 0..count * count {
        let [i, j] = [n % count, n / count].map(|v| (f64::from(v) + 0.5) * cell);
        let climate = land.ground(x + i, z + j, cell).1;
        let cause = Cause {
            height: climate.above,
            temperature: climate.temperature,
            moisture: climate.moisture,
            water: if climate.above < 0.0 { 1.0 } else { 0.0 },
            sand: climate.dunes,
            red_rock: climate.mesa,
            swamp: climate.swamp,
            volcano: climate.volcano,
        };
        all.extend(cause.numbers());
    }
    Ok(all)
}

/// An island with every kind of land, made from a number, for a map to begin with. `x` and `z` are its
/// middle in metres from the corner of the world. First come its low corner, how many cells of 32 m
/// it is wide, and how many rivers it has; for each river half of its width, how many places it has and
/// those; then eight numbers for each cell, as `drawn::Cause` has them.
#[wasm_bindgen]
pub fn island(seed: u32, x: i32, z: i32, radius: i32) -> Result<Vec<f32>, JsValue> {
    let map = crate::island::island(seed, [x, z], radius).ok_or("it does not fit there")?;
    let [x, z] = map.corner().map(|v| v as f32);
    let wide = (map.sides()[0] / f64::from(CELL)) as f32;
    let mut all = vec![x, z, wide, map.rivers().len() as f32];
    for river in map.rivers() {
        all.extend([river.radius as f32, river.line.len() as f32]);
        all.extend(river.line.iter().flatten().map(|v| *v as f32));
    }
    all.extend(map.cells().iter().flat_map(|c| c.numbers()));
    Ok(all)
}

/// How high the land of an [`island`] is in each of its cells, with what the learned function adds.
#[wasm_bindgen]
pub fn island_heights(seed: u32, x: i32, z: i32, radius: i32) -> Result<Vec<f32>, JsValue> {
    let map = crate::island::island(seed, [x, z], radius).ok_or("it does not fit there")?;
    let ([wide, deep], corner) = (map.sides().map(|v| v as i32 / CELL), map.corner());
    let at = |a: usize, n: i32| f64::from(corner[a] + n * CELL + CELL / 2);
    let cells = (0..deep).flat_map(|z| (0..wide).map(move |x| [x, z]));
    let step = f64::from(CELL);
    let height = cells.map(|[x, z]| map.place(at(0, x), at(1, z), step));
    Ok(height.map(|p| p.map_or(0.0, |p| p.height as f32)).collect())
}

/// A land file in fewer bytes, as [`Map::write`] packs it.
#[wasm_bindgen]
pub fn packed(map: &[u8]) -> Result<Vec<u8>, JsValue> {
    Ok(Map::read(map).ok_or("this is not a map")?.write())
}

/// What forms can be drawn as, their numbers and presets, as JSON.
#[wasm_bindgen]
pub fn forms() -> String {
    recipe::json()
}

/// Texts of forms to choose from, as JSON: others like a form, by its text, or new ones of a
/// like, or of all species. Each turn has others.
#[wasm_bindgen]
pub fn wall(of: &str, turn: u32, count: u32) -> Result<String, JsValue> {
    let recipes = match of.contains(':') {
        true => wall::around(&Recipe::parse(of)?, turn, count),
        false => wall::fresh(of, turn, count),
    };
    let texts: Vec<_> = recipes.iter().map(|r| format!("{:?}", r.text())).collect();
    Ok(format!("[{}]", texts.join(",")))
}

/// Names of all species, as JSON.
#[wasm_bindgen]
pub fn species() -> String {
    format!("{:?}", SPECIES.map(|s| s.0))
}

/// A form that was tried by a worker.
#[wasm_bindgen]
pub struct Tried {
    pub score: f32,
    text: String,
    ground: f32,
    grid: crate::grow::Grid,
}

#[wasm_bindgen]
impl Tried {
    /// By its text. A `large` picture shows more.
    #[wasm_bindgen(constructor)]
    pub fn new(text: &str, large: bool) -> Result<Tried, JsValue> {
        let recipe = Recipe::parse(text)?;
        let form = recipe.grow();
        Ok(Self {
            score: recipe.score(&Measures::of(&form.grid(DEPTH))),
            text: recipe.text(),
            ground: recipe.ground(),
            grid: form.grid(DEPTH + 1 + large as u8),
        })
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }

    /// RGBA rows.
    pub fn picture(&self, side: usize) -> Vec<u8> {
        picture(&self.grid, side, self.ground)
    }
}
