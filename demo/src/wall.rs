//! Pictures of forms to choose from, beside the form scene. A click on one shows it, and
//! others like it.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
};

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use lohko_demo::{
    grow::{
        picture::picture,
        recipe::Recipe,
        species::SPECIES,
        wall::{around, fresh},
    },
    testbed::Outcome,
};

const COUNT: u32 = 12;
const DEPTH: u8 = 7;
/// Pixels along the side of a picture, and points in the window.
const PICTURE: usize = 200;
const SHOWN: f32 = 120.0;
/// Of the window, for three beside each other.
pub const WIDTH: f32 = 3.0 * SHOWN + 8.0;
const ALL: &str = "all";

/// What the wall is filled with.
#[expect(clippy::large_enum_variant, reason = "there are only a few")]
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Like(&'static str),
    Around(Recipe),
}

#[derive(Clone, Copy, PartialEq)]
struct View {
    of: Of,
    turn: u32,
}

struct Shared {
    recipes: Vec<Recipe>,
    next: AtomicUsize,
    stop: AtomicBool,
    pixels: Mutex<Vec<Option<Vec<u8>>>>,
}

impl Shared {
    fn work(&self) {
        while !self.stop.load(Ordering::Relaxed) {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(recipe) = self.recipes.get(i) else {
                return;
            };
            let grid = recipe.grow().grid(DEPTH);
            let pixels = picture(&grid, PICTURE, recipe.ground());
            self.pixels.lock().unwrap()[i] = Some(pixels);
        }
    }
}

struct Tiles {
    shared: Arc<Shared>,
    textures: Vec<Option<TextureHandle>>,
}

impl Drop for Tiles {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl Tiles {
    fn new(view: View) -> Self {
        let recipes = match view.of {
            Of::Like(like) => fresh(like, view.turn, COUNT),
            Of::Around(recipe) => around(&recipe, view.turn, COUNT),
        };
        let shared = Arc::new(Shared {
            pixels: Mutex::new(vec![None; recipes.len()]),
            next: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            recipes,
        });
        // Two are left for the window.
        let threads = thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2));
        for _ in 0..threads.clamp(1, COUNT as usize) {
            let shared = shared.clone();
            thread::spawn(move || shared.work());
        }
        Self {
            textures: vec![None; shared.recipes.len()],
            shared,
        }
    }
}

pub struct Wall {
    view: View,
    /// Those before it.
    past: Vec<View>,
    /// None until it is first drawn.
    tiles: Option<Tiles>,
}

impl Default for Wall {
    fn default() -> Self {
        Self {
            view: View {
                of: Of::Like(ALL),
                turn: 0,
            },
            past: Vec::new(),
            tiles: None,
        }
    }
}

impl Wall {
    fn show(&mut self, view: View) {
        if view != self.view {
            self.past.push(self.view);
            (self.view, self.tiles) = (view, None);
        }
    }

    /// Gives the form that was chosen. `shown` is the one in the scene.
    pub fn draw(&mut self, ui: &mut Ui, shown: &Recipe) -> Option<Recipe> {
        let View { of, turn } = self.view;
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            for like in std::iter::once(ALL).chain(SPECIES.iter().map(|s| s.0)) {
                if ui.selectable_label(of == Of::Like(like), like).clicked() {
                    next = Some(View {
                        of: Of::Like(like),
                        turn: 0,
                    });
                }
            }
        });
        ui.horizontal(|ui| {
            let back = ui.add_enabled(!self.past.is_empty(), egui::Button::new("Back"));
            if back
                .on_hover_text("To the pictures before these.")
                .clicked()
                && let Some(view) = self.past.pop()
            {
                (self.view, self.tiles) = (view, None);
            }
            if ui
                .button("Others")
                .on_hover_text("New ones of the same.")
                .clicked()
            {
                next = Some(View { of, turn: turn + 1 });
            }
            let hint = "Others like the form in the scene, with the numbers that it has now.";
            if ui.button("Like this one").on_hover_text(hint).clicked() {
                next = Some(View {
                    of: Of::Around(*shown),
                    turn: 0,
                });
            }
        });
        let says = match self.view.of {
            Of::Like(ALL) => "One of each. Click one for others like it.".to_string(),
            Of::Like(like) => format!("Different ones: {like}. Click one for others like it."),
            Of::Around(recipe) => format!("Others like the first: {}", recipe.like),
        };
        ui.weak(says);
        let view = self.view;
        let tiles = self.tiles.get_or_insert_with(|| Tiles::new(view));
        let mut chosen = None;
        egui::Grid::new("wall").spacing([4.0, 4.0]).show(ui, |ui| {
            for (i, recipe) in tiles.shared.recipes.iter().enumerate() {
                if tiles.textures[i].is_none()
                    && let Some(pixels) = tiles.shared.pixels.lock().unwrap()[i].take()
                {
                    let image = ColorImage::from_rgba_unmultiplied([PICTURE; 2], &pixels);
                    let texture = ui.ctx().load_texture("wall", image, TextureOptions::LINEAR);
                    tiles.textures[i] = Some(texture);
                }
                let size = egui::Vec2::splat(SHOWN);
                if let Some(texture) = &tiles.textures[i] {
                    let image = egui::Image::new(texture).fit_to_exact_size(size);
                    let button = egui::Button::image(image)
                        .frame(false)
                        .selected(recipe == shown);
                    if ui.add(button).on_hover_text(recipe.text()).clicked() {
                        chosen = Some(*recipe);
                    }
                } else {
                    let (place, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.put(place, egui::Spinner::new());
                }
                if i % 3 == 2 {
                    ui.end_row();
                }
            }
        });
        if let Some(recipe) = chosen {
            next = Some(View {
                of: Of::Around(recipe),
                turn: 0,
            });
        }
        if let Some(view) = next {
            self.show(view);
        }
        chosen
    }
}

/// A picture can be clicked, and one can go back. For the testbed.
pub fn wall_offers_others() -> Outcome {
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    let context = egui::Context::default();
    let mut wall = Wall::default();
    let shown = Recipe::default();
    let frame = |wall: &mut Wall, events: Vec<Event>| {
        let mut chosen = None;
        let input = RawInput {
            events,
            ..Default::default()
        };
        let output = context.run(input, |context| {
            egui::Area::new("wall".into())
                .fixed_pos([0.0, 0.0])
                .constrain(false)
                .show(context, |ui| {
                    ui.set_width(WIDTH);
                    chosen = wall.draw(ui, &shown);
                });
        });
        (chosen, output.shapes)
    };
    let click = |wall: &mut Wall, at: Pos2| {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(wall, vec![Event::PointerMoved(at)]);
        frame(wall, vec![button(true)]);
        frame(wall, vec![button(false)]).0
    };
    // Until the second picture is there. A move of the pointer draws a frame.
    let mut turns = 0;
    let at = loop {
        click(&mut wall, Pos2::new(-10.0, -10.0));
        let tiles = wall.tiles.as_ref().expect("it was drawn");
        if let Some(texture) = &tiles.textures[1] {
            let id = texture.id();
            let shapes = frame(&mut wall, vec![]).1;
            let shape = shapes.iter().find(|s| s.shape.texture_id() == id);
            break shape
                .ok_or("no picture")?
                .shape
                .visual_bounding_rect()
                .center();
        }
        turns += 1;
        if turns > 6000 {
            return Err("no picture".into());
        }
        thread::sleep(std::time::Duration::from_millis(5));
    };
    let first = wall.view;
    let chosen = click(&mut wall, at).ok_or("nothing was chosen")?;
    assert_eq!(chosen.like, SPECIES[1].0);
    assert!(wall.view.of == Of::Around(chosen) && wall.past.len() == 1);
    frame(&mut wall, vec![]);
    let others = wall.tiles.as_ref().expect("it was drawn");
    let others = &others.shared.recipes;
    assert!(others[0] == chosen && others[1] != chosen);
    assert!(others.iter().all(|r| r.like == chosen.like));
    let back = frame(&mut wall, vec![])
        .1
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Back" => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        });
    click(&mut wall, back.ok_or("nothing says Back")?);
    assert!(wall.view == first && wall.past.is_empty());
    Ok(format!("{} and {} others", chosen.text(), COUNT - 1))
}
