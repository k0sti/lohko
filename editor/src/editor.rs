//! All that the editor knows, and what can be done to the world with it.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
};

use egui::{Context, Pos2};
use glam::DVec3;
use lohko_app::{App, Brick, Gaze, Id, Layer, Met, Swatch, place::Frame};

use crate::{
    build,
    clip::{Clip, States, Turn},
    ghost::Ghost,
    history::{History, Step},
    levels::{self, VOXELS},
    radial::Radial,
    select::{Join, Region, Selection},
    shapes::{self, Form, Style, Voxel, corner},
    store, theme,
    view::{Camera, Lens, Mode},
};

/// Blocks in one change, and in what is copied.
pub const MOST: usize = 1_000_000;
/// Blocks that are given to the clipboard of the computer.
const MOST_SENT: usize = 20_000;
/// Seconds in which a new world gets ready.
const SETTLES: f64 = 15.0;
/// That a flood finds.
const MOST_FLOOD: usize = 200_000;
/// Metres that one can point at.
pub const REACH: f64 = 3000.0;

/// What the editor wants of whoever has the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    /// Write the world to this file, or to where it came from.
    Save(Option<PathBuf>),
    /// Go on from this file, or from how the app begins.
    Open(Option<PathBuf>),
    /// Back to the app.
    Leave,
    /// Close the window.
    Quit,
    /// The answer is wanted no more.
    Hush,
    /// Ask a language model. The answer comes through [`Editor::answered`].
    Ask {
        about: String,
        talk: Vec<(bool, String)>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    Select,
    Wand,
    Move,
    #[default]
    Draw,
    Erase,
    Paint,
    Shape,
    Fill,
    Sculpt,
    Pick,
    Thing,
}

impl Tool {
    /// With the key of each.
    pub const ALL: [(Self, &'static str, &'static str, &'static str); 11] = [
        (
            Self::Select,
            "Select",
            "1",
            "Drag from corner to corner. Shift adds and Ctrl takes away. Drag its dots to move a side",
        ),
        (
            Self::Wand,
            "Magic wand",
            "2",
            "Selects what is connected to a block",
        ),
        (
            Self::Move,
            "Move and scale",
            "3",
            "Moves the selected blocks: drag an arrow, or the box at its tip to scale. With Alt it moves a copy",
        ),
        (Self::Draw, "Draw", "4", "Puts blocks on what is there"),
        (Self::Erase, "Erase", "5", "Takes blocks and ground away"),
        (Self::Paint, "Paint", "6", "Changes what blocks are made of"),
        (
            Self::Shape,
            "Shape",
            "7",
            "Drag the base, then move up and click: boxes, balls, cylinders, cones, pyramids and lines",
        ),
        (
            Self::Fill,
            "Fill",
            "8",
            "Changes all connected blocks of a kind, or fills a hole",
        ),
        (
            Self::Sculpt,
            "Sculpt",
            "9",
            "Raises, lowers and smooths what is on top",
        ),
        (
            Self::Pick,
            "Pick",
            "0",
            "Takes the block that is there into the hand. Alt and a click does so with any tool",
        ),
        (
            Self::Thing,
            "Things",
            "N",
            "Places, selects and moves nodes of the app",
        ),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    /// Does it put the block in the hand somewhere?
    pub fn places(self) -> bool {
        matches!(self, Self::Draw | Self::Paint | Self::Shape | Self::Fill)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mask {
    #[default]
    All,
    Empty,
    Filled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sculpt {
    #[default]
    Raise,
    Lower,
    Smooth,
}

/// What the hand holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    pub id: String,
    pub states: States,
}

/// Blocks that hang over the world until they are placed.
pub struct Float {
    pub clip: Clip,
    /// What it was before it was scaled, so that nothing gets lost on the way.
    whole: Clip,
    pub at: Voxel,
    pub ghost: Ghost,
    pub name: String,
    /// It goes where the pointer is until someone clicks.
    pub hangs: bool,
    /// Its blocks were taken from here, and are back if nothing comes of it.
    taken: Option<Step>,
    /// The selection goes with it, from where it was.
    selection: Option<(Selection, Voxel)>,
}

pub struct Talk {
    pub open: bool,
    pub text: String,
    /// What was said, and whether the model said it.
    pub said: Vec<(bool, String)>,
    /// Since when it is thinking.
    pub since: Option<f64>,
    pub error: Option<String>,
    /// Does it change the last structure?
    pub goes_on: bool,
    /// Its units, and where it was wanted.
    unit: u8,
    at: Option<Voxel>,
}

/// What is shown of a selection.
#[derive(Default)]
pub struct Stats {
    key: (u64, u64),
    pub blocks: Vec<(Chosen, usize)>,
    pub count: usize,
    pub too_many: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Palette,
    Library,
    Things,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lower {
    Selection,
    Scene,
    History,
}

pub struct Editor {
    pub(crate) folder: Option<PathBuf>,
    pub(crate) app: String,
    /// The file of this world.
    pub(crate) file: Option<PathBuf>,
    pub(crate) camera: Camera,
    pub(crate) lens: Option<Lens>,
    pub(crate) layers: Vec<Layer>,
    pub(crate) layer: Option<Id>,
    /// Those of the layer that they were asked for.
    pub(crate) swatches: Vec<Swatch>,
    swatched: Option<Layer>,
    colours: HashMap<u16, [u8; 3]>,

    pub(crate) tool: Tool,
    /// The size of the cursor.
    pub(crate) level: u8,
    pub(crate) radius: i32,
    pub(crate) brush: Form,
    pub(crate) form: Form,
    pub(crate) style: Style,
    pub(crate) mask: Mask,
    pub(crate) sculpt: Sculpt,
    /// Changes stay in what is selected.
    pub(crate) within: bool,
    /// The wand and the bucket look for the same block, or for any.
    pub(crate) same: bool,
    pub(crate) mirror: [bool; 3],
    /// In half voxels, so that it can go through a cell.
    pub(crate) centre: Voxel,
    pub(crate) grid: bool,
    pub(crate) chosen: Chosen,
    pub(crate) other: Chosen,
    pub(crate) recent: Vec<Chosen>,
    pub(crate) search: String,
    pub(crate) tag: Option<String>,

    pub(crate) met: Option<Met>,
    /// The cell with what one points at, and the one in front of it.
    pub(crate) cell: Option<(Voxel, Voxel, [i32; 3])>,
    pub(crate) hand: crate::tools::Hand,
    pub(crate) selection: Option<Selection>,
    selected: u64,
    pub(crate) stats: Stats,
    pub(crate) copied: Option<Clip>,
    /// It as text, for the clipboard of the computer.
    pub(crate) sent: String,
    pub(crate) sends: bool,
    /// When it was opened, until someone does something: it looks with the app, which may still
    /// make its world.
    pub(crate) fresh: Option<f64>,
    pub(crate) float: Option<Float>,
    pub(crate) history: History,
    /// The stamp of the history when it was last saved.
    pub(crate) saved: u64,
    pub(crate) drag: u64,

    pub(crate) thing: Option<Id>,
    pub(crate) kind: Option<String>,
    pub(crate) wanted: String,

    pub(crate) playing: bool,
    pub(crate) hidden: bool,
    pub(crate) tab: Tab,
    pub(crate) lower: Lower,
    pub(crate) radial: Option<Radial>,
    pub(crate) talk: Talk,
    pub(crate) helps: bool,
    pub(crate) asks: Option<Question>,
    pub(crate) name: String,
    pub(crate) list: Vec<(String, PathBuf)>,
    pub(crate) worlds: Vec<(String, PathBuf)>,
    /// What it says at the bottom, until when, and whether it is bad news.
    pub(crate) says: Option<(String, f64, bool)>,
    pub(crate) now: f64,
    pub(crate) errands: Vec<Errand>,
    pub(crate) looks: bool,
    /// How far the mouse went while the window held it.
    pub(crate) moved: Option<[f64; 2]>,
}

/// Something that a person has to answer first.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    SaveAs,
    Open,
    Structure,
    /// Changes would be lost.
    Lose(Errand),
}

impl Editor {
    /// `folder` is where structures and worlds of the person are, and `file` the save of this one.
    pub fn new(app: &App, folder: Option<PathBuf>, file: Option<PathBuf>) -> Self {
        let layers = app.layers();
        let gaze = app.first_gaze().unwrap_or(Gaze {
            at: [6.0, 6.0, 10.0],
            yaw: 0.5,
            pitch: -0.4,
            fov: 1.0,
            near: 0.05,
            far: 1500.0,
            lit: false,
        });
        let mut editor = Self {
            folder,
            app: app.package().manifest.id.clone(),
            file,
            camera: Camera::new(gaze),
            lens: None,
            layer: layers.first().map(|l| l.id),
            layers,
            swatches: Vec::new(),
            swatched: None,
            colours: HashMap::new(),
            tool: Tool::Draw,
            level: 5,
            radius: 0,
            brush: Form::Ball,
            form: Form::Box,
            style: Style::Filled,
            mask: Mask::All,
            sculpt: Sculpt::Raise,
            within: false,
            same: true,
            mirror: [false; 3],
            centre: [0; 3],
            grid: true,
            chosen: Chosen::default(),
            other: Chosen::default(),
            recent: Vec::new(),
            search: String::new(),
            tag: None,
            met: None,
            cell: None,
            hand: crate::tools::Hand::None,
            selection: None,
            selected: 0,
            stats: Stats::default(),
            copied: None,
            sent: String::new(),
            sends: false,
            fresh: Some(f64::INFINITY),
            float: None,
            history: History::default(),
            saved: 0,
            drag: 0,
            thing: None,
            kind: None,
            wanted: String::new(),
            playing: false,
            hidden: false,
            tab: Tab::Palette,
            lower: Lower::Selection,
            radial: None,
            talk: Talk {
                open: false,
                text: String::new(),
                said: Vec::new(),
                since: None,
                error: None,
                goes_on: false,
                unit: 5,
                at: None,
            },
            helps: false,
            asks: None,
            name: String::new(),
            list: Vec::new(),
            worlds: Vec::new(),
            says: None,
            now: 0.0,
            errands: Vec::new(),
            looks: false,
            moved: None,
        };
        editor.look_at_layers(app);
        editor.level = editor.active().map_or(5, |l| l.level.max(5));
        editor.refresh_lists();
        editor
    }

    /// Does the world go on while it is edited?
    pub fn plays(&self) -> bool {
        self.playing
    }

    /// Where it looks from.
    pub fn gaze(&self) -> Gaze {
        self.camera.gaze
    }

    /// Should the window hold the mouse, as someone looks around with it?
    pub fn looks_around(&self) -> bool {
        self.looks
    }

    /// The window holds the mouse, and it went so far.
    pub fn motion(&mut self, x: f64, y: f64) {
        let [a, b] = self.moved.unwrap_or_default();
        self.moved = Some([a + x, b + y]);
    }

    /// Where this world was saved, or came from.
    pub fn file(&self) -> Option<&std::path::Path> {
        self.file.as_deref()
    }

    /// Has anything changed since it was saved?
    pub fn changed(&self) -> bool {
        self.saved != self.history.stamp || self.float.is_some()
    }

    /// It was saved here, or that has failed.
    pub fn was_saved(&mut self, done: Result<PathBuf, String>) {
        match done {
            Ok(file) => {
                self.say(format!("Saved to {}", file.display()));
                self.file = Some(file);
                self.saved = self.history.stamp;
                self.refresh_lists();
            }
            Err(why) => self.fail(why),
        }
    }

    /// Someone wants to close the window. True if it can be closed at once.
    pub fn may_quit(&mut self) -> bool {
        if self.changed() {
            self.asks = Some(Question::Lose(Errand::Quit));
        }
        self.asks.is_none()
    }

    /// Everything for one picture. The world is drawn after it, and what this has drawn over that.
    pub fn show(&mut self, ctx: &Context, app: &mut App) -> Vec<Errand> {
        self.now = ctx.input(|i| i.time);
        self.begin(ctx, app);
        self.look_at_layers(app);
        self.look_at_selection(app);
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.drag += 1;
        }
        self.keys(ctx, app);
        self.panels(ctx, app);
        self.world(ctx, app);
        self.windows(ctx, app);
        self.moved = None;
        if std::mem::take(&mut self.sends) {
            ctx.copy_text(self.sent.clone());
        }
        std::mem::take(&mut self.errands)
    }

    fn begin(&mut self, ctx: &Context, app: &App) {
        let Some(since) = &mut self.fresh else { return };
        *since = since.min(self.now);
        let does = |e: &egui::Event| {
            matches!(
                e,
                egui::Event::PointerButton { .. } | egui::Event::Key { .. }
            ) || matches!(e, egui::Event::MouseWheel { .. })
        };
        if self.now - *since > SETTLES || ctx.input(|i| i.events.iter().any(does)) {
            self.fresh = None;
            if app.is_dim() && !self.camera.gaze.lit {
                self.say("It is dark here. L turns on a light to work by");
            }
        } else if let Some(gaze) = app.first_gaze() {
            self.camera = Camera::new(gaze);
        }
    }

    pub fn set_style(ctx: &Context) {
        theme::set(ctx);
    }

    /// Something that was wanted didn't work.
    pub fn complain(&mut self, why: &str) {
        self.fail(why);
    }

    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.says = Some((text.into(), self.now + 5.0, false));
    }

    pub(crate) fn fail(&mut self, text: impl Into<String>) {
        let text = text.into();
        let mut letters = text.chars();
        let first = letters.next().map(|c| c.to_uppercase().collect::<String>());
        let text = first.unwrap_or_default() + letters.as_str();
        self.says = Some((text, self.now + 9.0, true));
    }

    pub(crate) fn refresh_lists(&mut self) {
        let Some(folder) = &self.folder else { return };
        self.list = store::list(&folder.join("structures"));
        self.worlds = store::list(&self.worlds_folder().unwrap_or_default());
    }

    pub(crate) fn worlds_folder(&self) -> Option<PathBuf> {
        let own = store::plain(&self.app);
        Some(self.folder.as_ref()?.join("worlds").join(own))
    }

    fn look_at_layers(&mut self, app: &App) {
        self.layers = app.layers();
        if !self.layers.iter().any(|l| Some(l.id) == self.layer) {
            self.layer = self.layers.first().map(|l| l.id);
            self.selection = None;
            self.float = None;
        }
        let Some(layer) = self.active().cloned() else {
            self.swatches.clear();
            self.swatched = None;
            return;
        };
        let same =
            |old: &Layer| (old.id, old.level, old.land) == (layer.id, layer.level, layer.land);
        if self.swatched.as_ref().is_some_and(same) {
            return;
        }
        self.swatches = app.swatches(&layer);
        self.colours.clear();
        let has = |chosen: &Chosen, all: &[Swatch]| all.iter().any(|s| s.id == chosen.id);
        let mut solid = self.swatches.iter().filter(|s| s.solid && !s.model);
        let names = [solid.next(), solid.next()].map(|s| s.or(self.swatches.first()));
        for (chosen, first) in [&mut self.chosen, &mut self.other].into_iter().zip(names) {
            if !has(chosen, &self.swatches) {
                *chosen = Chosen {
                    id: first.map(|s| s.id.clone()).unwrap_or_default(),
                    states: States::new(),
                };
            }
        }
        let swatches = &self.swatches;
        self.recent.retain(|c| has(c, swatches));
        self.level = self.level.max(layer.level);
        self.swatched = Some(layer);
    }

    /// The layer that is edited.
    pub(crate) fn active(&self) -> Option<&Layer> {
        self.layers.iter().find(|l| Some(l.id) == self.layer)
    }

    pub(crate) fn frame(&self, app: &App) -> Frame {
        self.layer.map_or(
            Frame {
                at: [0.0; 3],
                turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                scale: 1.0,
            },
            |id| app.place(id),
        )
    }

    pub(crate) fn swatch(&self, id: &str) -> Option<&Swatch> {
        self.swatches.iter().find(|s| s.id == id)
    }

    pub(crate) fn colour(&mut self, app: &App, number: u16) -> [u8; 3] {
        if let Some(colour) = self.colours.get(&number) {
            return *colour;
        }
        let id = app.named(number).map(|(id, _)| id);
        let swatch = id.and_then(|id| self.swatch(&id).map(|s| s.colour));
        let colour = swatch.unwrap_or([150, 150, 160]);
        self.colours.insert(number, colour);
        colour
    }

    fn ghost_of(&mut self, app: &App, clip: &Clip) -> Ghost {
        for brick in &clip.bricks {
            self.colour(app, brick.number);
        }
        Ghost::new(&clip.bricks, |n| {
            self.colours.get(&n).copied().unwrap_or_default()
        })
    }

    pub(crate) fn choose(&mut self, chosen: Chosen) {
        if self.chosen != chosen {
            self.remember(self.chosen.clone());
        }
        self.remember(chosen.clone());
        self.chosen = chosen;
        if !self.tool.places() && self.tool != Tool::Sculpt {
            self.tool = Tool::Draw;
        }
    }

    fn remember(&mut self, chosen: Chosen) {
        self.recent.retain(|c| *c != chosen);
        if !chosen.id.is_empty() {
            self.recent.insert(0, chosen);
        }
        self.recent.truncate(16);
    }

    pub(crate) fn swap(&mut self) {
        std::mem::swap(&mut self.chosen, &mut self.other);
    }

    /// The level and the number of the block in the hand, for a cursor of a level.
    pub(crate) fn held(&self, app: &App, level: u8) -> Option<(u8, u16)> {
        let layer = self.active()?;
        let swatch = self.swatch(&self.chosen.id)?;
        let level = levels::fitting(&swatch.levels, level)?;
        let number = app.number(layer, &swatch.id, level, &self.chosen.states)?;
        Some((level, number))
    }

    /// Bricks of a level that fill cells of another one.
    pub(crate) fn fill_cells(&self, cells: &[Voxel], level: u8, own: u8) -> Vec<Voxel> {
        if own >= level {
            let mut all: Vec<Voxel> = cells.iter().map(|at| corner(*at, own)).collect();
            all.sort_unstable();
            all.dedup();
            return all;
        }
        let end = |at: &Voxel| at.map(|v| v + (1 << level));
        let parts = |at: &Voxel| {
            shapes::cells(Form::Box, Style::Filled, [*at, end(at)], own, MOST).unwrap_or_default()
        };
        cells.iter().flat_map(parts).collect()
    }

    pub(crate) fn occupied(&self, app: &App, at: Voxel, level: u8) -> bool {
        let Some(layer) = self.active() else {
            return false;
        };
        let bounds = [at, at.map(|v| v + (1 << level))];
        app.bricks(layer.id, bounds, 1)
            .is_none_or(|all| !all.is_empty())
            || (layer.land && app.filled(layer.id, at.map(|v| v + (1 << level) / 2)))
    }

    /// Bricks with their mirror images, in what may be changed. The number 0 takes away.
    fn allowed(&self, app: &App, mut bricks: Vec<Brick>) -> Vec<Brick> {
        let Some(layer) = self.active() else {
            return Vec::new();
        };
        for a in (0..3).filter(|a| self.mirror[*a]) {
            let turn = Turn::Flip(a);
            let mut numbers = HashMap::new();
            let other = bricks.iter().map(|b| {
                let mut at = b.at;
                at[a] = corner([self.centre[a] - at[a] - (1 << b.level); 3], b.level)[0];
                let number = *numbers
                    .entry(b.number)
                    .or_insert_with(|| turn.number(app, layer, b.number, b.level));
                Brick { at, number, ..*b }
            });
            let other: Vec<Brick> = other.collect();
            bricks.extend(other);
        }
        let mut seen = HashSet::new();
        bricks.retain(|b| seen.insert((b.level, b.at)));
        if let (true, Some(selection)) = (self.within, &self.selection) {
            bricks.retain(|b| selection.has_cell(b.at, b.level));
        }
        match self.mask {
            Mask::All => {}
            Mask::Empty => bricks.retain(|b| !self.occupied(app, b.at, b.level)),
            Mask::Filled => bricks.retain(|b| self.occupied(app, b.at, b.level)),
        }
        bricks
    }

    /// Changes the world, through masks and mirrors. Gives the step, if anything was changed.
    pub(crate) fn write(&mut self, app: &mut App, bricks: Vec<Brick>) -> Option<Step> {
        let bricks = self.allowed(app, bricks);
        self.write_all(app, &bricks)
    }

    fn write_all(&mut self, app: &mut App, bricks: &[Brick]) -> Option<Step> {
        let layer = self.layer?;
        if bricks.is_empty() {
            return None;
        }
        match app.write(layer, bricks) {
            Ok(past) => Some(Step::Bricks(past)),
            Err(why) => {
                self.fail(why);
                None
            }
        }
    }

    pub(crate) fn apply(&mut self, app: &mut App, name: &str, bricks: Vec<Brick>) -> bool {
        let count = bricks.len();
        let step = self.write(app, bricks);
        let done = step.is_some();
        if done {
            self.say(format!("{name}: {}", count_of(count)));
        }
        self.history.add(name, step.into_iter().collect());
        done
    }

    pub(crate) fn undo(&mut self, app: &mut App) {
        if self.float.is_some() {
            self.cancel(app);
            return;
        }
        match self.history.undo(app) {
            Ok(Some(name)) => {
                self.say(format!("Undone: {name}"));
                self.select_as(self.history.at, 0);
            }
            Ok(None) => self.say("There is nothing to undo"),
            Err(why) => self.fail(why),
        }
    }

    pub(crate) fn redo(&mut self, app: &mut App) {
        if self.float.is_some() {
            return;
        }
        match self.history.redo(app) {
            Ok(Some(name)) => {
                self.say(format!("Done again: {name}"));
                self.select_as(self.history.at - 1, 1);
            }
            Ok(None) => self.say("There is nothing to redo"),
            Err(why) => self.fail(why),
        }
    }

    /// As it was before or after a step.
    fn select_as(&mut self, step: usize, side: usize) {
        if let Some(both) = &self.history.entries[step].selected {
            self.select(both[side].clone());
        }
    }

    // The selection.

    pub(crate) fn select(&mut self, selection: Option<Selection>) {
        self.selected += 1;
        self.selection = selection;
    }

    pub(crate) fn join(&mut self, region: Region, how: Join) {
        if let Some(layer) = self.layer {
            let new = Selection::joined(self.selection.take(), layer, region, how);
            self.select(new);
            self.lower = Lower::Selection;
        }
    }

    fn look_at_selection(&mut self, app: &App) {
        let key = (self.selected, self.history.stamp);
        if self.stats.key == key {
            return;
        }
        self.stats = Stats {
            key,
            ..Stats::default()
        };
        let Some(selection) = &self.selection else {
            return;
        };
        let Some(all) = selection.bricks(app, 300_000) else {
            self.stats.too_many = true;
            return;
        };
        let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
        all.iter()
            .for_each(|b| *counts.entry(b.number).or_default() += 1);
        self.stats.count = all.len();
        // Sizes and variants of a block are one here.
        let mut blocks: Vec<(Chosen, usize)> = Vec::new();
        for (number, count) in counts {
            let Some((id, _)) = app.named(number) else {
                continue;
            };
            match blocks.iter_mut().find(|(c, _)| c.id == id) {
                Some((_, n)) => *n += count,
                None => blocks.push((
                    Chosen {
                        id,
                        states: States::new(),
                    },
                    count,
                )),
            }
        }
        blocks.sort_by_key(|b| std::cmp::Reverse(b.1));
        self.stats.blocks = blocks;
    }

    pub(crate) fn select_all(&mut self, app: &App) {
        let Some(layer) = self.layer else { return };
        let far = 1 << 20;
        match app.bricks(layer, [[-far; 3], [far; 3]], MOST) {
            Some(all) if !all.is_empty() => {
                let bounds = crate::clip::bounds(&all).unwrap_or_default();
                self.select(Some(Selection::new(layer, Region::Box(bounds))));
                self.lower = Lower::Selection;
            }
            Some(_) => self.say("There are no blocks in this layer"),
            None => self.fail("there are too many blocks to select all"),
        }
    }

    fn chosen_bricks(&mut self, app: &App) -> Option<Vec<Brick>> {
        let Some(selection) = &self.selection else {
            self.say("Select something first");
            return None;
        };
        let all = selection.bricks(app, MOST);
        if all.is_none() {
            self.fail(format!("{MOST} blocks at once are the most"));
        }
        all
    }

    pub(crate) fn copy(&mut self, app: &App) -> bool {
        let Some(all) = self.chosen_bricks(app) else {
            return false;
        };
        let count = all.len();
        match Clip::of(all) {
            Some((clip, _)) => {
                // Other windows of the editor can paste it, unless it is much.
                self.sent = if count <= MOST_SENT {
                    store::write(app, &clip)
                } else {
                    format!("{count} blocks of {}", self.app)
                };
                self.sends = true;
                self.copied = Some(clip);
                self.say(format!("Copied {}", count_of(count)));
                true
            }
            None => {
                self.say("There are no blocks in the selection");
                false
            }
        }
    }

    pub(crate) fn cut(&mut self, app: &mut App) {
        if self.copy(app) {
            self.delete(app, "Cut");
        }
    }

    /// Takes away the blocks in the selection, and the ground there if the layer has some.
    pub(crate) fn delete(&mut self, app: &mut App, name: &str) {
        let Some(all) = self.chosen_bricks(app) else {
            return;
        };
        let gone = |b: &Brick| Brick { number: 0, ..*b };
        let mut bricks: Vec<Brick> = all.iter().map(gone).collect();
        let layer = self.active().cloned();
        if let (Some(layer), Some(selection)) = (layer.filter(|l| l.land), &self.selection) {
            let bounds = selection.bounds();
            let low = corner(bounds[0], layer.level);
            let cells = shapes::cells(
                Form::Box,
                Style::Filled,
                [low, bounds[1]],
                layer.level,
                MOST,
            );
            let there = cells.into_iter().flatten().filter(|at| {
                selection.has_cell(*at, layer.level)
                    && app.brick_at(layer.id, *at).is_none()
                    && app.filled(layer.id, at.map(|v| v + (1 << layer.level) / 2))
            });
            bricks.extend(there.map(|at| Brick {
                level: layer.level,
                at,
                number: 0,
            }));
        }
        if bricks.is_empty() {
            self.say("There is nothing in the selection");
            return;
        }
        let count = bricks.len();
        // A selection is chosen already: no mask keeps anything of it.
        let step = self.write_all(app, &bricks);
        if step.is_some() {
            self.say(format!("{name}: {}", count_of(count)));
        }
        self.history.add(name, step.into_iter().collect());
    }

    /// Fills the selection with the block in the hand, all of it or its outside.
    pub(crate) fn fill(&mut self, app: &mut App, style: Style) {
        let Some(selection) = self.selection.clone() else {
            self.say("Select something first");
            return;
        };
        let finest = self.active().map_or(0, |l| l.level);
        let Some((level, number)) = self.held(app, self.level.max(finest)) else {
            return;
        };
        let bounds = selection.bounds();
        // With a cursor that is too large for it, smaller blocks may fit.
        let end = 1 << level;
        let low = corner(bounds[0], level);
        let high = bounds[1].map(|v| corner([v + end - 1; 3], level)[0]);
        let Some(mut cells) = shapes::cells(Form::Box, style, [low, high], level, MOST) else {
            self.fail(format!("{MOST} blocks at once are the most"));
            return;
        };
        cells.retain(|at| selection.has_cell(*at, level));
        let bricks = cells.into_iter().map(|at| Brick { level, at, number });
        let name = Style::ALL[style as usize].1;
        self.apply(
            app,
            &format!("Fill, {}", name.to_lowercase()),
            bricks.collect(),
        );
    }

    /// Leaves only blocks that something open touches.
    pub(crate) fn hollow(&mut self, app: &mut App) {
        let Some(all) = self.chosen_bricks(app) else {
            return;
        };
        let Some(layer) = self.layer else { return };
        let inner = all.iter().filter(|b| {
            (0..3).all(|a| {
                [-1, 1 << b.level].into_iter().all(|by| {
                    let mut at = b.at.map(|v| v + (1 << b.level) / 2);
                    at[a] = b.at[a] + by;
                    app.filled(layer, at)
                })
            })
        });
        let bricks: Vec<Brick> = inner.map(|b| Brick { number: 0, ..*b }).collect();
        if bricks.is_empty() {
            self.say("There is nothing inside");
            return;
        }
        let step = self.write_all(app, &bricks);
        self.say(format!("Hollowed out: {}", count_of(bricks.len())));
        self.history.add("Hollow", step.into_iter().collect());
    }

    /// Makes all blocks of a kind in the selection what the hand holds. All kinds if none is said.
    pub(crate) fn replace(&mut self, app: &mut App, from: Option<&str>) {
        let Some(all) = self.chosen_bricks(app) else {
            return;
        };
        let (Some(layer), Some(swatch)) = (self.active(), self.swatch(&self.chosen.id)) else {
            return;
        };
        let mut numbers = HashMap::new();
        let mut kept = 0;
        let bricks = all.iter().filter_map(|b| {
            let number = numbers.entry(b.number).or_insert_with(|| {
                let (id, states) = app.named(b.number)?;
                if from.is_some_and(|from| from != id) {
                    return Some(None);
                }
                // What both have, as a shape, stays.
                let own = &self.chosen.states;
                let mut all = own.clone();
                for (name, value) in states {
                    let can = swatch.states.iter().find(|(n, _)| *n == name);
                    if can.is_some_and(|(_, v)| v.contains(&value)) {
                        all.entry(name).or_insert(value);
                    }
                }
                let new = app.number(layer, &swatch.id, b.level, &all);
                new.or_else(|| app.number(layer, &swatch.id, b.level, own))
                    .map(Some)
            });
            match *number {
                Some(Some(number)) if number != b.number => Some(Brick { number, ..*b }),
                Some(_) => None,
                None => {
                    kept += 1;
                    None
                }
            }
        });
        let bricks: Vec<Brick> = bricks.collect();
        let count = bricks.len();
        let step = self.write_all(app, &bricks);
        self.history.add("Replace", step.into_iter().collect());
        if kept > 0 {
            self.fail(format!(
                "{} became the new block, and {} stayed: it doesn't come in their size",
                count_of(count),
                count_of(kept)
            ));
        } else {
            self.say(format!("Replaced {}", count_of(count)));
        }
    }

    // What hangs over the world.

    pub(crate) fn hang(&mut self, app: &App, name: &str, clip: Clip, at: Option<Voxel>) {
        let ghost = self.ghost_of(app, &clip);
        self.float = Some(Float {
            whole: clip.clone(),
            clip,
            at: at.unwrap_or_default(),
            ghost,
            name: name.into(),
            hangs: at.is_none(),
            taken: None,
            selection: None,
        });
        self.tool = Tool::Move;
        if at.is_none() {
            self.hang_ahead(app);
        }
    }

    /// What the clipboard has, if those are blocks, and otherwise what was copied here.
    pub(crate) fn paste_text(&mut self, app: &mut App, text: &str) {
        if text != self.sent
            && text.starts_with(store::BEGINS)
            && let Some(layer) = self.active()
        {
            match store::read(app, layer, text, MOST) {
                Ok((clip, _)) => {
                    self.copied = Some(clip);
                    text.clone_into(&mut self.sent);
                }
                Err(why) => return self.fail(why),
            }
        }
        self.paste(app);
    }

    pub(crate) fn paste(&mut self, app: &mut App) {
        let Some(clip) = self.copied.clone() else {
            self.say("Nothing was copied yet");
            return;
        };
        self.place(app);
        self.hang(app, "Paste", clip, None);
        self.say("Click where it goes. Shift and a click builds one and goes on");
    }

    /// Takes the selected blocks into the hand, or a copy of them.
    pub(crate) fn lift(&mut self, app: &mut App, copies: bool) -> bool {
        if self.float.is_some() {
            return true;
        }
        let Some(all) = self.chosen_bricks(app) else {
            return false;
        };
        let Some((clip, at)) = Clip::of(all.clone()) else {
            self.say("There are no blocks in the selection");
            return false;
        };
        let gone: Vec<Brick> = all.iter().map(|b| Brick { number: 0, ..*b }).collect();
        let taken = if copies {
            None
        } else {
            let Some(step) = self.write_all(app, &gone) else {
                return false;
            };
            self.history.stamp += 1;
            Some(step)
        };
        let selection = self.selection.clone().map(|s| (s, at));
        self.hang(app, if copies { "Copy" } else { "Move" }, clip, Some(at));
        if let Some(float) = &mut self.float {
            float.taken = taken;
            float.selection = selection;
        }
        true
    }

    /// Places what hangs there, and is done with it.
    pub(crate) fn place(&mut self, app: &mut App) {
        let Some(float) = self.float.take() else {
            return;
        };
        let bricks: Vec<Brick> = float.clip.placed(float.at).collect();
        let step = self.write(app, bricks);
        if step.is_none() && float.taken.is_some() {
            self.float = Some(float);
            self.cancel(app);
            return;
        }
        let steps: Vec<Step> = float.taken.into_iter().chain(step).collect();
        let done = !steps.is_empty();
        self.history.add(float.name, steps);
        let end = std::array::from_fn(|a| float.at[a] + float.clip.size[a]);
        let boxed = self
            .layer
            .map(|l| Selection::new(l, Region::Box([float.at, end])));
        let moved = float.selection.filter(|_| float.clip == float.whole);
        let moved = moved.map(|(selection, from)| {
            selection.moved(std::array::from_fn(|a| float.at[a] - from[a]))
        });
        let (old, new) = (self.selection.take(), moved.or(boxed));
        if let Some(entry) = self.history.entries.last_mut().filter(|_| done) {
            entry.selected = Some([old, new.clone()]);
        }
        self.select(new);
    }

    /// Places one, and another one hangs there.
    pub(crate) fn stamp(&mut self, app: &mut App) {
        let Some(float) = &self.float else { return };
        let bricks: Vec<Brick> = float.clip.placed(float.at).collect();
        let name = float.name.clone();
        let mut steps: Vec<Step> = Vec::new();
        let step = self.write(app, bricks);
        if step.is_some()
            && let Some(float) = &mut self.float
        {
            steps.extend(float.taken.take());
        }
        steps.extend(step);
        self.history.add(name, steps);
    }

    pub(crate) fn cancel(&mut self, app: &mut App) {
        if let Some(float) = self.float.take()
            && let Some(Step::Bricks(past)) = float.taken
        {
            self.history.stamp += 1;
            if let Err(why) = app.go(&past, true) {
                self.fail(why);
            }
        }
    }

    /// What hangs there is gone, and does not go back to where it was taken.
    pub(crate) fn drop_float(&mut self) {
        if let Some(float) = self.float.take() {
            self.history
                .add("Delete", float.taken.into_iter().collect());
            self.select(None);
        }
    }

    pub(crate) fn turn(&mut self, app: &mut App, turn: Turn) {
        if self.float.is_none() && !self.lift(app, false) {
            return;
        }
        let Some(layer) = self.active().cloned() else {
            return;
        };
        let Some(mut float) = self.float.take() else {
            return;
        };
        let old = float.clip.size;
        float.clip = float.clip.turned(app, &layer, turn);
        // Around its middle, on the cells of its largest block.
        let level = float.clip.level();
        let at = std::array::from_fn(|a| float.at[a] + (old[a] - float.clip.size[a]) / 2);
        float.at = corner(at, level);
        float.whole = float.clip.clone();
        float.selection = None;
        float.ghost = self.ghost_of(app, &float.clip);
        self.float = Some(float);
    }

    /// Scales what hangs there to a size in voxels, always from what it was at first.
    pub(crate) fn scale(&mut self, app: &App, to: Voxel) {
        let Some(layer) = self.active().cloned() else {
            return;
        };
        let Some(mut float) = self.float.take() else {
            return;
        };
        match float.whole.scaled(app, &layer, to, MOST / 2) {
            Ok(clip) if clip != float.clip => {
                float.clip = clip;
                let level = float.clip.level();
                float.at = corner(float.at, level);
                float.ghost = self.ghost_of(app, &float.clip);
            }
            Ok(_) => {}
            Err(why) => self.fail(why),
        }
        self.float = Some(float);
    }

    pub(crate) fn scale_by(&mut self, app: &mut App, by: f64) {
        if self.float.is_some() || self.lift(app, false) {
            let size = self.float.as_ref().map_or([0; 3], |f| f.clip.size);
            self.scale(app, size.map(|v| (f64::from(v) * by).round() as i32));
        }
    }

    /// Moves what hangs there, or else the selection itself.
    pub(crate) fn nudge(&mut self, app: &mut App, way: [i32; 3]) {
        let level = self.level;
        if self.tool == Tool::Move && self.float.is_none() && !self.lift(app, false) {
            return;
        }
        if let Some(float) = &mut self.float {
            let step = 1 << level.max(float.clip.level());
            float.hangs = false;
            float.at = std::array::from_fn(|a| float.at[a] + way[a] * step);
        } else if let Some(selection) = &self.selection {
            let new = selection.moved(way.map(|v| v << level));
            self.select(Some(new));
        }
    }

    // Structures.

    pub(crate) fn keep_structure(&mut self, app: &App) {
        let clip = match &self.float {
            Some(float) => Some(float.clip.clone()),
            None => {
                if self.selection.is_some() && !self.copy(app) {
                    return;
                }
                self.copied.clone()
            }
        };
        let (Some(clip), Some(folder)) = (clip, &self.folder) else {
            self.say("Select something first");
            return;
        };
        let name = store::plain(&self.name);
        let file = folder.join("structures").join(format!("{name}.json"));
        match store::keep(&file, &store::write(app, &clip)) {
            Ok(()) => {
                self.say(format!("{name} is in the library"));
                self.refresh_lists();
                self.tab = Tab::Library;
            }
            Err(why) => self.fail(why),
        }
    }

    pub(crate) fn take_structure(&mut self, app: &mut App, name: &str, file: &PathBuf) {
        let Some(layer) = self.active().cloned() else {
            return;
        };
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string());
        let clip = text.and_then(|text| store::read(app, &layer, &text, MOST));
        match clip {
            Ok((clip, missing)) => {
                self.place(app);
                self.hang(app, name, clip, None);
                if missing > 0 {
                    let count = count_of(missing);
                    self.fail(format!(
                        "{count} are missing, as this app doesn't have them"
                    ));
                }
            }
            Err(why) => self.fail(format!("{name}: {why}")),
        }
    }

    // A language model.

    pub(crate) fn ask(&mut self) {
        let text = self.talk.text.trim().to_owned();
        if text.is_empty() || self.talk.since.is_some() {
            return;
        }
        if !self.talk.goes_on {
            self.talk.said.clear();
        }
        self.talk.said.push((false, text));
        self.talk.since = Some(self.now);
        self.talk.error = None;
        let finest = self.active().map_or(0, |l| l.level);
        self.talk.unit = self.level.clamp(finest, 8);
        let unit = self.talk.unit;
        let bounds = self.selection.as_ref().map(Selection::bounds);
        self.talk.at = bounds.map(|b| b[0]);
        let room = bounds.map(|[a, b]| std::array::from_fn(|i| ((b[i] - a[i]) >> unit).max(1)));
        self.errands.push(Errand::Ask {
            about: build::about(&self.swatches, unit, room, self.talk.goes_on),
            talk: self.talk.said.clone(),
        });
    }

    /// The answer to [`Errand::Ask`], or why there is none.
    pub fn answered(&mut self, app: &mut App, answer: Result<String, String>) {
        if self.talk.since.take().is_none() {
            return;
        }
        let Some(layer) = self.active().cloned() else {
            return;
        };
        let read = answer.and_then(|text| {
            let unit = self.talk.unit;
            let done = build::read(app, &layer, &self.swatches, unit, &text, MOST / 2)?;
            Ok((text, done))
        });
        match read {
            Ok((text, (name, clip, wrong))) => {
                self.talk.said.push((true, text));
                self.talk.text.clear();
                self.talk.goes_on = true;
                // What it changes is still in the hand, or was placed.
                let hung = self.float.take_if(|f| f.taken.is_none() && !f.hangs);
                let at = hung.map(|f| f.at).or(self.talk.at);
                self.place(app);
                let count = clip.bricks.len();
                self.hang(app, &name, clip, at);
                self.say(match wrong {
                    0 => format!(
                        "{name}: {}. Click where it goes, and Enter builds it",
                        count_of(count)
                    ),
                    n => format!(
                        "{name}: {}, without {n} parts that can't be built",
                        count_of(count)
                    ),
                });
            }
            Err(why) => {
                // It can be asked again as it was.
                self.talk.said.pop();
                self.talk.error = Some(why);
            }
        }
    }

    // Finding.

    pub(crate) fn meet(&self, app: &App, at: Pos2) -> Option<Met> {
        let lens = self.lens.as_ref()?;
        let along = lens.along(at).to_array();
        app.meet(&self.layers, lens.eye.to_array(), along, REACH)
    }

    /// Cells of a level that are connected with one. Nothing if they are too many.
    pub(crate) fn connected(&mut self, app: &App, from: Brick) -> Option<HashSet<(u8, Voxel)>> {
        let layer = self.layer?;
        let id = app.named(from.number)?.0;
        let same = self.same;
        let mut known: HashMap<u16, bool> = HashMap::new();
        let mut fits = |number: u16| {
            !same
                || *known
                    .entry(number)
                    .or_insert_with(|| app.named(number).is_some_and(|n| n.0 == id))
        };
        // Blocks of several sizes can touch each other, so it goes from block to block.
        let mut all = HashSet::from([(from.level, from.at)]);
        let mut next = vec![from];
        while let Some(brick) = next.pop() {
            let wide = 1 << brick.level;
            let low = brick.at.map(|v| v - 1);
            let high = brick.at.map(|v| v + wide + 1);
            let around = app.bricks(layer, [low, high], 100_000)?;
            for other in around {
                let end = 1 << other.level;
                let apart = (0..3)
                    .filter(|a| {
                        other.at[*a] + end <= brick.at[*a] || other.at[*a] >= brick.at[*a] + wide
                    })
                    .count();
                if apart <= 1 && fits(other.number) && all.insert((other.level, other.at)) {
                    next.push(other);
                }
            }
            if all.len() > MOST_FLOOD {
                self.fail(format!("more than {MOST_FLOOD} blocks are connected"));
                return None;
            }
        }
        Some(all)
    }

    pub(crate) fn flood_empty(&mut self, app: &App, from: Voxel, level: u8) -> Option<Vec<Voxel>> {
        let selection = self.selection.clone().filter(|_| self.within);
        // Only down and to the sides, as water would.
        let found = shapes::flood(from, level, MOST_FLOOD / 4, &mut |at| {
            at[1] <= from[1]
                && !self.occupied(app, at, level)
                && selection.as_ref().is_none_or(|s| s.has_cell(at, level))
        });
        if found.is_none() {
            self.fail("this hole is open: nothing holds a filling");
        }
        found
    }

    /// Looks at the selection, at what hangs there, or at what is pointed at.
    pub(crate) fn focus(&mut self, app: &App) {
        let frame = self.frame(app);
        let bounds = match (&self.float, &self.selection) {
            (Some(f), _) => Some([f.at, std::array::from_fn(|a| f.at[a] + f.clip.size[a])]),
            (_, Some(s)) => Some(s.bounds()),
            _ => None,
        };
        if let (Tool::Thing, Some(id)) = (self.tool, self.thing) {
            self.camera.show(app.place(id).at.into(), 8.0);
        } else if let Some([low, high]) = bounds {
            let [a, b] = [low, high].map(|v| crate::ghost::to_world(&frame, v));
            let far = (b - a).length() * 0.5 / (self.camera.gaze.fov / 2.0).tan() * 1.15;
            self.camera.show((a + b) / 2.0, far.max(2.0));
        } else if let Some(met) = &self.met {
            let to = self.met_at(app, met);
            self.camera.show(to, met.far.min(40.0));
        }
    }

    pub(crate) fn met_at(&self, app: &App, met: &Met) -> DVec3 {
        app.place(met.layer).put(met.at.map(|v| v / VOXELS)).into()
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) {
        self.camera.mode = mode;
        if mode == Mode::Orbit {
            self.camera.far = self.met.map_or(12.0, |m| m.far.clamp(1.0, 200.0));
        }
    }

    pub(crate) fn wants(&mut self, errand: Errand) {
        let loses = matches!(errand, Errand::Open(_) | Errand::Quit);
        if loses && self.changed() {
            self.asks = Some(Question::Lose(errand));
        } else {
            self.errands.push(errand);
        }
    }

    pub(crate) fn ask_open(&mut self) {
        self.refresh_lists();
        self.asks = Some(Question::Open);
    }

    pub(crate) fn save(&mut self, app: &mut App) {
        self.place(app);
        if self.file.is_some() {
            self.errands.push(Errand::Save(None));
        } else {
            self.name = "World".into();
            self.asks = Some(Question::SaveAs);
        }
    }
}

pub fn count_of(count: usize) -> String {
    match count {
        1 => "1 block".into(),
        n => format!("{} blocks", thousands(n)),
    }
}

pub fn thousands(count: usize) -> String {
    let text = count.to_string();
    let mut all = String::new();
    for (i, digit) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            all.push(' ');
        }
        all.push(digit);
    }
    all
}
