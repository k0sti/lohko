//! The race in a page: `game/web/page.js` gives it keys, gamepads and time, and plays its sound.

use std::{cell::RefCell, sync::Arc};

use atom_demo::now_ms;
use atom_game::{
    play::{Game, MOST, Phase},
    sound::{self, Mixer},
    split::{self, Views},
};
use atom_pads::pad::Pad;
use atom_render::draw::Renderer;
use egui_glow::Painter;
use glam::Vec2;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, WebGl2RenderingContext};

use crate::{
    hands::Hands,
    scene::{Kind, Scene},
    screen,
};

macro_rules! keys {
    ($($key:ident)*) => {
        /// The keys that the game knows, by the names that browsers have for them.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum KeyCode { $($key),* }

        impl KeyCode {
            fn from_code(code: &str) -> Option<Self> {
                match code {
                    $(stringify!($key) => Some(Self::$key),)*
                    _ => None,
                }
            }
        }
    };
}

keys! {
    KeyA KeyB KeyC KeyD KeyE KeyH KeyI KeyJ KeyK KeyL KeyM KeyN KeyO KeyQ KeyR KeyS KeyT KeyU KeyW
    ArrowUp ArrowDown ArrowLeft ArrowRight Space ShiftLeft ShiftRight Slash Period Comma
    Tab Backspace Enter
}

thread_local! {
    static PADS: RefCell<Vec<(u32, Pad)>> = const { RefCell::new(Vec::new()) };
}

/// Those that the page has told about.
pub struct Gamepads;

impl Gamepads {
    pub fn new() -> Self {
        Self
    }

    pub fn each(&mut self) -> Vec<(u32, Pad)> {
        PADS.with_borrow(Clone::clone)
    }
}

#[wasm_bindgen]
pub struct Race {
    game: Game,
    scene: Scene,
    views: Views,
    hands: Hands,
    mixer: Mixer,
    renderer: Renderer,
    /// Draws what is written over the picture.
    painter: Painter,
    context: egui::Context,
    last_frame: f64,
}

#[wasm_bindgen]
impl Race {
    #[wasm_bindgen(constructor)]
    pub fn new(canvas: HtmlCanvasElement, seed: u32, bots: usize) -> Result<Race, JsValue> {
        console_error_panic_hook::set_once();
        let webgl = canvas
            .get_context("webgl2")?
            .ok_or("WebGL2 is not available")?
            .dyn_into::<WebGl2RenderingContext>()?;
        let gl = || glow::Context::from_webgl2_context(webgl.clone());
        let renderer = Renderer::new(gl())?;
        // The painter asks for an Arc, though a page has one thread.
        #[allow(clippy::arc_with_non_send_sync)]
        let painter = Painter::new(Arc::new(gl()), "", None, true).map_err(|e| e.to_string())?;
        let mut game = Game::new();
        let scene = Scene::new(Kind::Sky, seed, &mut game);
        (0..bots.min(MOST)).for_each(|_| _ = game.join(true));
        Ok(Self {
            views: Views::new(&game, 16.0 / 9.0),
            game,
            scene,
            hands: Hands::new(),
            mixer: Mixer::new(),
            renderer,
            painter,
            context: egui::Context::default(),
            last_frame: now_ms(),
        })
    }

    /// A key went down or up. True if it is one of the game's.
    pub fn key(&mut self, code: &str, down: bool) -> bool {
        let Some(key) = KeyCode::from_code(code) else {
            return false;
        };
        self.hands.key(key, down);
        if down {
            self.order(key);
        }
        true
    }

    /// All gamepads as they are now: the number of each, its 4 axes and its 17 buttons.
    pub fn pads(&mut self, all: &[f32]) {
        let mut pads = Vec::new();
        for one in all.as_chunks::<22>().0 {
            let mut pad = Pad::default();
            pad.sticks.copy_from_slice(&one[1..5]);
            pad.buttons.copy_from_slice(&one[5..]);
            pads.push((one[0] as u32, pad));
        }
        PADS.set(pads);
    }

    /// Nobody holds a key any more, as far as the page can tell.
    pub fn let_go(&mut self) {
        self.hands.let_go();
    }

    /// Go on to now, and draw it on a canvas of so many pixels.
    pub fn frame(&mut self, width: u32, height: u32, focused: bool) {
        let now = now_ms();
        let seconds = ((now - self.last_frame) / 1e3).clamp(0.0, 0.1) as f32;
        self.last_frame = now;
        let aspect = width as f32 / height.max(1) as f32;
        let mut controls = self.hands.read(&mut self.game, focused);
        self.views.look(self.hands.look, &self.game, seconds);
        for (i, control) in controls.iter_mut().enumerate() {
            control.go = self.views.eyes[self.views.of(&self.game, i)].turned(control.go);
        }
        if self.game.go(&controls, seconds) {
            self.hands.done();
        }
        if std::mem::take(&mut self.game.again) {
            self.change(aspect);
        }
        self.views.follow(&self.game, aspect, seconds);
        sound::hear(&mut self.game, &self.views.eyes, aspect, &mut self.mixer);
        self.paint(width, height, aspect);
    }

    /// The next so many samples, left and right by turns.
    pub fn sound(&mut self, count: usize) -> Vec<f32> {
        let mut out = vec![0.0; 2 * count];
        self.mixer.fill(&mut out);
        out
    }

    /// For tests: what goes on, the course, and how many people and bots play.
    pub fn about(&self) -> String {
        let phase = match self.game.phase {
            Phase::Waiting => "waiting",
            Phase::Counting(_) => "counting",
            Phase::Racing(_) => "racing",
            Phase::Over => "over",
            Phase::Roaming => "roaming",
        };
        let players = || self.game.players.iter().flatten();
        let bots = players().filter(|p| p.bot).count();
        let people = players().count() - bots;
        format!("{phase} {} {people} {bots}", self.scene.seed)
    }
}

impl Race {
    fn order(&mut self, key: KeyCode) {
        match key {
            KeyCode::Enter => self.game.start(),
            KeyCode::KeyR => self.game.restart(),
            KeyCode::KeyM => self.mixer.muted = !self.mixer.muted,
            KeyCode::KeyT => self.mixer.plays = !self.mixer.plays,
            KeyCode::KeyB => _ = self.game.join(true),
            KeyCode::KeyN => {
                let bot = |i: &usize| self.game.players[*i].is_some_and(|p| p.bot);
                if let Some(i) = (0..MOST).rev().find(bot) {
                    self.game.leave(i);
                }
            }
            // Not by mistake in the middle of a race.
            KeyCode::KeyC if matches!(self.game.phase, Phase::Waiting | Phase::Over) => {
                self.change(16.0 / 9.0);
            }
            _ => {}
        }
    }

    /// Go to the next course.
    fn change(&mut self, aspect: f32) {
        self.scene.next(&mut self.game, &mut self.renderer);
        self.views = self.views.moved(&self.game, aspect);
    }

    fn paint(&mut self, width: u32, height: u32, aspect: f32) {
        let eyes = &self.views.eyes;
        self.scene
            .update(&mut self.game, eyes, false, &mut self.renderer);
        let whole = Vec2::new(width as f32, height as f32);
        let mut views = Vec::new();
        for (i, (eye, tile)) in eyes.iter().zip(split::tiles(eyes.len())).enumerate() {
            let aspect = aspect * tile.size.x / tile.size.y;
            // Whole pixels, with none left out between two.
            let low = (tile.corner * whole).round();
            let high = ((tile.corner + tile.size) * whole).round();
            let [x, y] = low.to_array().map(|v| v as i32);
            let [w, h] = (high - low).to_array().map(|v| v as i32);
            let pass = self.scene.pass(i, eye, aspect);
            self.renderer.draw_at(&pass, [x, y, w, h], 1.0);
            views.push((tile, eye.who, eye.place(), eye.view_projection(aspect)));
        }
        // All sizes on the screen come from its height, so a point is a pixel.
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(whole.x, whole.y),
            )),
            max_texture_side: Some(self.painter.max_texture_side()),
            time: Some(self.last_frame / 1e3),
            ..Default::default()
        };
        let (game, hands, name) = (&self.game, &self.hands, self.scene.name());
        let output = self.context.run(input, |context| {
            screen::draw(context, (game, &name), hands, &views);
        });
        let scale = output.pixels_per_point;
        let shapes = self.context.tessellate(output.shapes, scale);
        self.painter.paint_and_update_textures(
            [width, height],
            scale,
            &shapes,
            &output.textures_delta,
        );
    }
}
