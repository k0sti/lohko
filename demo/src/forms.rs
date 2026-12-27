//! The form scene's part of the native panel: numbers, growing, and a search for good
//! seeds. The web page has its own.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use lohko_demo::{
    app::{MAX_DEPTH, Settings},
    grow::{
        local::Pace,
        picture::picture,
        recipe::{Kind, LIKES, Recipe},
        search::{self, DEPTH, Measures, PRESETS, Wanted},
    },
    now_ms,
    plants::models::{self, HABITS},
    scene::Scene,
    testbed::Outcome,
};

use crate::panel::{done, setting};

/// Seeds tried by one search, and how many of them are shown.
const SEEDS: u32 = 2000;
const KEPT: usize = 12;
/// Pixels along the side of a picture, and points in the panel.
const PICTURE: usize = 160;
const SHOWN: f32 = 98.0;

pub struct Forms {
    /// Shown while a slider moves; the form follows on release.
    draft: Recipe,
    /// Of the app when last seen, as others change it too.
    seen: Recipe,
    /// Being typed.
    text: String,
    depth: u8,
    detail: f32,
    problem: String,
    favourites: Vec<String>,
    /// The first seed of the next search.
    from: u32,
    search: Option<Search>,
    /// The plant that the form is for, by its place in [`HABITS`].
    plant: usize,
}

struct Tile {
    score: f32,
    recipe: Recipe,
    pixels: Vec<u8>,
    texture: Option<TextureHandle>,
}

struct Search {
    shared: Arc<Shared>,
}

struct Shared {
    like: String,
    seeds: std::ops::Range<u32>,
    next: AtomicU32,
    tried: AtomicU32,
    stop: AtomicBool,
    /// Best first.
    tiles: Mutex<Vec<Tile>>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl Search {
    fn new(like: &str, from: u32) -> Self {
        let shared = Arc::new(Shared {
            like: like.into(),
            seeds: from..from.saturating_add(SEEDS),
            next: AtomicU32::new(0),
            tried: AtomicU32::new(0),
            stop: AtomicBool::new(false),
            tiles: Mutex::default(),
        });
        // Two are left for the window.
        let threads = thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2));
        for _ in 0..threads.max(1) {
            let shared = shared.clone();
            thread::spawn(move || shared.work());
        }
        Self { shared }
    }

    fn running(&self) -> bool {
        let Shared {
            stop, tried, seeds, ..
        } = &*self.shared;
        !stop.load(Ordering::Relaxed) && tried.load(Ordering::Relaxed) < seeds.len() as u32
    }
}

impl Shared {
    fn work(&self) {
        while !self.stop.load(Ordering::Relaxed) {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(seed) = self.seeds.clone().nth(i as usize) else {
                return;
            };
            let recipe = Recipe::drawn(&self.like, seed).expect("one of the likes");
            let form = recipe.grow();
            let score = recipe.score(&Measures::of(&form.grid(DEPTH)));
            // Equal scores go by seed, so that threads make no difference.
            let place = |tiles: &[Tile]| {
                tiles.partition_point(|t| (-t.score, t.recipe.seed) < (-score, seed))
            };
            if score > 0.0 && place(&self.tiles.lock().unwrap()) < KEPT {
                let tile = Tile {
                    score,
                    recipe,
                    pixels: picture(&form.grid(DEPTH + 1), PICTURE, recipe.ground()),
                    texture: None,
                };
                let mut tiles = self.tiles.lock().unwrap();
                let at = place(&tiles);
                tiles.insert(at, tile);
                tiles.truncate(KEPT);
            }
            self.tried.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Favourites are kept here, one on each line.
fn file() -> Option<PathBuf> {
    let home = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let data = home("XDG_DATA_HOME").or_else(|| Some(home("HOME")?.join(".local/share")))?;
    Some(data.join("lohko/favourites.txt"))
}

impl Forms {
    pub fn new(recipe: Recipe) -> Self {
        let usual = Settings::default();
        let read = file().and_then(|f| fs::read_to_string(f).ok());
        Self {
            draft: recipe,
            seen: recipe,
            text: recipe.text(),
            depth: usual.max_lod,
            detail: usual.detail,
            problem: String::new(),
            favourites: read.unwrap_or_default().lines().map(Into::into).collect(),
            from: 0,
            search: None,
            plant: 0,
        }
    }

    fn save(&mut self) {
        let written = file().ok_or("no home folder".to_string()).and_then(|file| {
            let folder = file.parent().expect("it has one");
            fs::create_dir_all(folder)
                .and_then(|()| fs::write(&file, self.favourites.join("\n")))
                .map_err(|e| format!("{}: {e}", file.display()))
        });
        self.problem = written.err().unwrap_or_default();
    }

    fn open(&mut self, text: &str) {
        match Recipe::parse(text) {
            Ok(recipe) => (self.draft, self.problem) = (recipe, String::new()),
            Err(problem) => self.problem = problem,
        }
    }

    /// Gives what to do with the growing form, as `App::grow` takes it.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        settings: &mut Settings,
        pace: Pace,
    ) -> Option<&'static str> {
        if self.seen != settings.recipe {
            (self.draft, self.seen) = (settings.recipe, settings.recipe);
            self.text = self.seen.text();
        }
        let mut moving = false;
        let mut grow = None;

        ui.horizontal(|ui| {
            let running = pace == Pace::Steady;
            for (what, says, hint) in [
                (
                    "step",
                    "Step",
                    "Every cell gets a new value once, from the root down.",
                ),
                (
                    "run",
                    "Run",
                    "Step after step, from the start if it is grown.",
                ),
                ("finish", "Finish", "All steps at once."),
                ("reset", "Reset", "Back to a single cell."),
            ] {
                let pause = what == "run" && running;
                let says = if pause { "Pause" } else { says };
                if ui.button(says).on_hover_text(hint).clicked() {
                    grow = Some(if pause { "pause" } else { what });
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            let (mut like, mut seed) = (self.draft.like, self.draft.seed);
            egui::ComboBox::from_id_salt("like")
                .width(90.0)
                .selected_text(like)
                .show_ui(ui, |ui| {
                    for each in LIKES {
                        ui.selectable_value(&mut like, each, each);
                    }
                })
                .response
                .on_hover_text("What seeds are drawn as. Branching and table draw anything that the rule can make.");
            ui.label("Seed");
            // The form follows when the number is let go or typed.
            let number = ui.add(egui::DragValue::new(&mut seed).speed(0.2).update_while_editing(false));
            moving |= number.dragged();
            if ui.button("Random").clicked() {
                seed = (now_ms() * 1e3) as u32 % 1_000_000;
            }
            if (like, seed) != (self.draft.like, self.draft.seed) {
                self.draft = Recipe::drawn(like, seed).expect("one of the likes");
            }
        });
        ui.horizontal(|ui| {
            let hint = "The whole form as text: LIKE:SEED, and what was changed. Enter shows it.";
            let line = egui::TextEdit::singleline(&mut self.text).desired_width(190.0);
            if ui.add(line).on_hover_text(hint).lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                let text = self.text.trim().to_string();
                self.open(&text);
            }
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(self.draft.text());
            }
            if ui
                .button("Keep")
                .on_hover_text("Among the favourites.")
                .clicked()
            {
                let text = self.draft.text();
                if !self.favourites.contains(&text) {
                    self.favourites.push(text);
                    self.save();
                }
            }
        });
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("plant")
                .width(110.0)
                .selected_text(HABITS[self.plant].name)
                .show_ui(ui, |ui| {
                    for (i, habit) in HABITS.iter().enumerate() {
                        ui.selectable_value(&mut self.plant, i, habit.name);
                    }
                });
            let name = HABITS[self.plant].name;
            let used = settings.forms.get(name) == Ok(self.draft);
            let says = if used { "Planted" } else { "Plant as this" };
            let hint =
                "All plants of this kind in the huge scene are grown from the form shown here.";
            let button = ui.add_enabled(!used, egui::Button::new(says));
            if button.on_hover_text(hint).clicked() {
                settings.forms.set(name, self.draft).expect("a known plant");
            }
        });
        if !self.problem.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.problem);
        }

        self.lists(ui);

        egui::CollapsingHeader::new("Seen from here")
            .default_open(true)
            .show(ui, |ui| {
                let depth = egui::Slider::new(&mut self.depth, 1..=MAX_DEPTH).text("Finest level");
                let depth = ui
                    .add(depth)
                    .on_hover_text("Cells are two to this along the cube, where near enough.");
                let detail = egui::Slider::new(&mut self.detail, 0.0..=256.0)
                    .step_by(4.0)
                    .text("Detail");
                let detail = ui.add(detail).on_hover_text(
                    "Cells split when nearer than this many times their size. 0 splits all.",
                );
                if done(&depth) || done(&detail) {
                    (settings.depth, settings.max_lod) = (self.depth, self.depth);
                    settings.detail = self.detail;
                } else if !depth.dragged() && !detail.dragged() {
                    (self.depth, self.detail) = (settings.max_lod, settings.detail);
                }
            });

        let numbers: Vec<_> = self.draft.numbers().collect();
        let mut groups: Vec<&str> = Vec::new();
        for info in &numbers {
            if !groups.contains(&info.group) {
                groups.push(info.group);
            }
        }
        for name in groups {
            let group = numbers.iter().filter(|i| i.group == name);
            // The pictures are the easier way to begin.
            egui::CollapsingHeader::new(name)
                .default_open(false)
                .show(ui, |ui| {
                    for info in group {
                        let mut value = self.draft.get(info.key).expect("its own number");
                        let decimals = if info.step < 1.0 { 2 } else { 0 };
                        let describe = |v: f64, _| format!("{v:.decimals$}");
                        let response = setting(ui, info, &mut value, describe);
                        if response.changed() {
                            self.draft.set(info.key, value).expect("within its limits");
                        }
                        moving |= response.dragged();
                    }
                });
        }
        if !moving && self.draft != self.seen {
            settings.recipe = self.draft;
        }
        grow
    }

    /// Presets, favourites and the search.
    fn lists(&mut self, ui: &mut Ui) {
        ui.collapsing("Presets", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (name, wanted, seed) in PRESETS {
                    let recipe = wanted.recipe(seed);
                    if ui.selectable_label(self.draft == recipe, name).clicked() {
                        self.draft = recipe;
                    }
                }
            });
        });
        ui.collapsing(format!("Favourites ({})", self.favourites.len()), |ui| {
            let (mut open, mut remove) = (None, None);
            for (i, text) in self.favourites.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.small_button("×").on_hover_text("Remove").clicked() {
                        remove = Some(i);
                    }
                    if ui.link(text).clicked() {
                        open = Some(text.clone());
                    }
                });
            }
            if let Some(i) = remove {
                self.favourites.remove(i);
                self.save();
            }
            if let Some(text) = open {
                self.open(&text);
            }
        });
        // Seeds of species are all good.
        if self.draft.kind == Kind::Living {
            return;
        }
        ui.collapsing("Search", |ui| {
            let running = self.search.as_ref().is_some_and(Search::running);
            ui.horizontal(|ui| {
                ui.label("From seed");
                ui.add_enabled(!running, egui::DragValue::new(&mut self.from));
                let hint = format!("Tries {SEEDS} seeds and shows the best as they are found. The next search goes on from there.");
                if running {
                    if ui.button("Stop").clicked()
                        && let Some(search) = &self.search
                    {
                        search.shared.stop.store(true, Ordering::Relaxed);
                    }
                } else if ui
                    .button(format!("Find a {}", self.draft.like))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.search = Some(Search::new(self.draft.like, self.from));
                    self.from = self.from.saturating_add(SEEDS);
                }
            });
            let Some(search) = &self.search else { return };
            let shared = &search.shared;
            let tried = shared.tried.load(Ordering::Relaxed);
            ui.weak(format!("{tried} of {SEEDS} from {}", shared.seeds.start));
            let mut tiles = shared.tiles.lock().unwrap();
            egui::Grid::new("found").spacing([4.0, 4.0]).show(ui, |ui| {
                for (i, tile) in tiles.iter_mut().enumerate() {
                    let texture = tile.texture.get_or_insert_with(|| {
                        let image =
                            ColorImage::from_rgba_unmultiplied([PICTURE; 2], &tile.pixels);
                        ui.ctx()
                            .load_texture("form", image, TextureOptions::LINEAR)
                    });
                    let image = egui::Image::new(&*texture)
                        .fit_to_exact_size(egui::Vec2::splat(SHOWN))
                        .sense(egui::Sense::click());
                    let hint = format!("{}, score {:.2}", tile.recipe.text(), tile.score);
                    if ui.add(image).on_hover_text(hint).clicked() {
                        self.draft = tile.recipe;
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
    }
}

/// What the plants of the huge scene are grown from.
pub struct Plants {
    /// Of the app when last seen.
    seen: models::Forms,
    /// Being typed.
    texts: Vec<String>,
    problem: String,
}

impl Plants {
    pub fn new(forms: &models::Forms) -> Self {
        Self {
            seen: *forms,
            texts: forms.0.iter().map(Recipe::text).collect(),
            problem: String::new(),
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, settings: &mut Settings) {
        if self.seen != settings.forms {
            *self = Self::new(&settings.forms);
        }
        let usual = models::Forms::default();
        let rows = egui::Grid::new("plants").num_columns(3);
        rows.show(ui, |ui| {
            for (i, habit) in HABITS.iter().enumerate() {
                ui.label(habit.name);
                let line = egui::TextEdit::singleline(&mut self.texts[i]).desired_width(130.0);
                let hint = "The form as text. Enter plants it.";
                if ui.add(line).on_hover_text(hint).lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    let set = Recipe::parse(self.texts[i].trim());
                    self.problem = set
                        .map(|r| settings.forms.0[i] = r)
                        .err()
                        .unwrap_or_default();
                }
                ui.horizontal(|ui| {
                    let look = ui.button("Look");
                    if look.on_hover_text("Open it in the form scene.").clicked() {
                        settings.recipe = settings.forms.0[i];
                        settings.scene = Scene::Form;
                    }
                    let changed = settings.forms.0[i] != usual.0[i];
                    let back = ui.add_enabled(changed, egui::Button::new("↺"));
                    if back.on_hover_text("As usual.").clicked() {
                        settings.forms.0[i] = usual.0[i];
                    }
                });
                ui.end_row();
            }
        });
        if !self.problem.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.problem);
        }
    }
}

/// Draw the panel, press the middle of what says `text`, and give what came of it.
fn press(
    context: &egui::Context,
    forms: &mut Forms,
    settings: &mut Settings,
    text: &str,
) -> Result<Option<&'static str>, String> {
    use egui::{Event, Modifiers, PointerButton, Pos2, Shape};
    let mut frame = |events: Vec<Event>| {
        let mut grow = None;
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let output = context.run(input, |context| {
            egui::Area::new("forms".into())
                .fixed_pos([0.0, 0.0])
                .constrain(false)
                .show(context, |ui| {
                    ui.set_width(330.0);
                    grow = forms.draw(ui, settings, Pace::Paused);
                });
        });
        (grow, output.shapes)
    };
    // The first frame only finds out sizes.
    frame(vec![]);
    let at = frame(vec![]).1.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    let at: Pos2 = at.ok_or_else(|| format!("nothing says {text}"))?;
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(vec![Event::PointerMoved(at)]);
    frame(vec![button(true)]);
    let grow = frame(vec![button(false)]).0;
    // Headers take a while to open.
    for _ in 0..30 {
        frame(vec![]);
    }
    Ok(grow)
}

/// The panel of the form scene, for the testbed.
pub fn panel_grows_forms() -> Outcome {
    let context = egui::Context::default();
    let mut settings = Settings::default();
    let mut forms = Forms::new(settings.recipe);
    let press =
        |forms: &mut Forms, settings: &mut Settings, text| press(&context, forms, settings, text);
    for (text, what) in [("Step", "step"), ("Run", "run"), ("Reset", "reset")] {
        assert_eq!(press(&mut forms, &mut settings, text)?, Some(what));
    }
    let before = settings.recipe;
    press(&mut forms, &mut settings, "Random")?;
    assert_ne!(settings.recipe, before);
    press(&mut forms, &mut settings, "Presets")?;
    press(&mut forms, &mut settings, "Hedge")?;
    assert_eq!(settings.recipe.text(), "bush:1839");
    // It can stand for a plant of the huge scene.
    press(&mut forms, &mut settings, "Plant as this")?;
    assert_eq!(settings.forms.get("oak")?.text(), "bush:1839");
    press(&mut forms, &mut settings, "Planted")?;
    // A search on threads finds what one without them does.
    let search = Search::new("artificial", 0);
    while search.running() {
        thread::sleep(std::time::Duration::from_millis(5));
    }
    let tiles = search.shared.tiles.lock().unwrap();
    let found: Vec<_> = tiles.iter().map(|t| t.recipe.seed).collect();
    let best = search::search(Wanted::Artificial, 0..SEEDS, KEPT);
    let best: Vec<_> = best.iter().map(|f| f.recipe.seed).collect();
    assert_eq!(found, best);
    Ok(format!("the best of {SEEDS} seeds is {}", found[0]))
}
