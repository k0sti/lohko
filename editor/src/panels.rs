//! The menus, bars and panels around the world.

use std::collections::BTreeMap;

use egui::{
    Align, Color32, Context, DragValue, FontId, Frame, Id, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, Vec2, vec2,
};
use lohko_app::{App, Value};

use crate::{
    clip::Turn,
    editor::{
        Chosen, Editor, Errand, Float, Lower, Mask, Question, Sculpt, Tab, Tool, count_of,
        thousands,
    },
    icons::{self, Icon},
    levels::{self, HIGHEST, VOXELS},
    select::{Region, Selection},
    shapes::{Form, Style},
    store, text_of, theme,
    view::Mode,
};

/// Nodes that the list of the scene goes through.
const MOST_NODES: usize = 3000;

/// What people call a node.
pub fn called(app: &App, id: lohko_app::Id) -> String {
    let tree = app.tree();
    let kind = tree.kind(id).to_owned();
    match tree.get(id, "node.name").and_then(Value::text) {
        Some(name) if !name.is_empty() && name != kind => format!("{name} ({kind})"),
        _ => kind,
    }
}

fn weak(text: impl Into<String>) -> RichText {
    RichText::new(text).color(theme::WEAK)
}

fn title(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.0)
            .strong()
            .color(theme::WEAK),
    );
}

/// A line of a menu, with its key. True if it was clicked.
fn line(ui: &mut Ui, enabled: bool, text: &str, key: &str) -> bool {
    let button = egui::Button::new(text)
        .shortcut_text(key)
        .min_size(vec2(210.0, 0.0));
    let clicked = ui.add_enabled(enabled, button).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// Some of which one is chosen, side by side.
fn segments<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, all: &[(T, &str)]) {
    ui.spacing_mut().item_spacing.x = 2.0;
    for (own, name) in all {
        ui.selectable_value(value, *own, *name);
    }
    ui.spacing_mut().item_spacing.x = 6.0;
}

impl Editor {
    pub(crate) fn panels(&mut self, ctx: &Context, app: &mut App) {
        if self.hidden {
            return;
        }
        let bar = |x: i8, y: i8| {
            Frame::new()
                .fill(theme::BAR)
                .inner_margin(Margin::symmetric(x, y))
        };
        egui::TopBottomPanel::top("menu")
            .frame(bar(8, 3))
            .show(ctx, |ui| self.menu(ui, app));
        egui::TopBottomPanel::top("options")
            .frame(
                Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(Margin::symmetric(8, 5)),
            )
            .show(ctx, |ui| {
                ScrollArea::horizontal().id_salt("options").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_height(24.0);
                        self.options(ui, app);
                    });
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(bar(10, 4))
            .show(ctx, |ui| self.status(ui, app));
        egui::SidePanel::left("tools")
            .resizable(false)
            .exact_width(44.0)
            .frame(
                Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(Margin::symmetric(5, 6)),
            )
            .show(ctx, |ui| self.toolbar(ui, app));
        egui::SidePanel::right("dock")
            .default_width(304.0)
            .width_range(250.0..=560.0)
            .frame(Frame::new().fill(theme::PANEL))
            .show(ctx, |ui| {
                // What doesn't fit must not make it wider.
                let rect = ui.max_rect();
                let mut own = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                own.shrink_clip_rect(rect);
                self.dock(&mut own, app);
                ui.allocate_rect(rect, Sense::hover());
            });
    }

    // The menus.

    fn menu(&mut self, ui: &mut Ui, app: &mut App) {
        egui::MenuBar::new().ui(ui, |ui| {
            let some = self.selection.is_some();
            let hangs = self.float.is_some();
            ui.menu_button("File", |ui| {
                if line(ui, true, "Save", "Ctrl+S") {
                    self.save(app);
                }
                if line(ui, self.folder.is_some(), "Save as…", "") {
                    self.place(app);
                    self.name = self
                        .file
                        .as_ref()
                        .map_or_else(|| "World".into(), |f| stem(f));
                    self.asks = Some(Question::SaveAs);
                }
                if line(ui, true, "Open…", "Ctrl+O") {
                    self.ask_open();
                }
                ui.separator();
                if line(
                    ui,
                    some || hangs || self.copied.is_some(),
                    "Keep as a structure…",
                    "",
                ) {
                    self.name = "Structure".into();
                    self.asks = Some(Question::Structure);
                }
                ui.separator();
                if line(ui, true, "Back to the app", "F4") {
                    self.leave(app);
                }
                if line(ui, true, "Quit", "") {
                    self.wants(Errand::Quit);
                }
            });
            ui.menu_button("Edit", |ui| {
                let (at, count) = (self.history.at, self.history.entries.len());
                let name = |i: usize| {
                    self.history
                        .entries
                        .get(i)
                        .map_or("", |e| &e.name)
                        .to_owned()
                };
                let undo = at.checked_sub(1).map(name).unwrap_or_default();
                let next = name(at);
                if line(ui, at > 0 || hangs, format!("Undo {undo}").trim(), "Ctrl+Z") {
                    self.undo(app);
                }
                if line(
                    ui,
                    at < count,
                    format!("Redo {next}").trim(),
                    "Ctrl+Shift+Z",
                ) {
                    self.redo(app);
                }
                ui.separator();
                if line(ui, some, "Cut", "Ctrl+X") {
                    self.cut(app);
                }
                if line(ui, some, "Copy", "Ctrl+C") {
                    self.copy(app);
                }
                if line(ui, self.copied.is_some(), "Paste", "Ctrl+V") {
                    self.paste(app);
                }
                if line(ui, some, "Delete", "Del") {
                    self.delete(app, "Delete");
                }
                ui.separator();
                for (name, key, style) in [
                    ("Fill", "Ctrl+F", Style::Filled),
                    ("Fill as a hollow box", "", Style::Hollow),
                    ("Build walls around", "", Style::Walls),
                ] {
                    if line(ui, some, name, key) {
                        self.fill(app, style);
                    }
                }
                if line(ui, some, "Hollow out", "Ctrl+H") {
                    self.hollow(app);
                }
                if line(ui, some, "Replace all with the block in the hand", "Ctrl+R") {
                    self.replace(app, None);
                }
                ui.separator();
                for (name, key, turn) in turns() {
                    if line(ui, some || hangs, name, key) {
                        self.turn(app, turn);
                    }
                }
                if line(ui, some || hangs, "Twice as large", "") {
                    self.scale_by(app, 2.0);
                }
                if line(ui, some || hangs, "Half as large", "") {
                    self.scale_by(app, 0.5);
                }
            });
            ui.menu_button("Select", |ui| {
                if line(ui, true, "All in this layer", "Ctrl+A") {
                    self.select_all(app);
                }
                if line(ui, some, "Nothing", "Ctrl+D") {
                    self.select(None);
                }
                if line(ui, some, "Look at it", "F") {
                    self.focus(app);
                }
                ui.separator();
                ui.checkbox(&mut self.within, "Tools stay in the selection");
            });
            ui.menu_button("View", |ui| {
                for (mode, name, tip) in Mode::ALL {
                    let on = self.camera.mode == mode;
                    if ui.radio(on, name).on_hover_text(tip).clicked() {
                        self.set_mode(mode);
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.grid, "Grid at the cursor   (G)");
                ui.checkbox(&mut self.camera.gaze.lit, "Light to work by   (L)");
                let mut fov = self.camera.gaze.fov.to_degrees();
                ui.horizontal(|ui| {
                    ui.label("Angle of view");
                    let field = DragValue::new(&mut fov).range(20.0..=110.0).suffix("°");
                    if ui.add(field.max_decimals(0)).changed() {
                        self.camera.gaze.fov = fov.to_radians();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Speed");
                    let field = DragValue::new(&mut self.camera.speed).range(0.5..=400.0);
                    ui.add(field.speed(0.1).max_decimals(1).suffix(" m/s"));
                });
                ui.separator();
                if line(ui, true, "Hide all panels", "H") {
                    self.hidden = true;
                }
            });
            ui.menu_button("AI", |ui| {
                if line(ui, true, "Build from words…", "T") {
                    self.talk.open = true;
                }
            });
            ui.menu_button("Help", |ui| {
                if line(ui, true, "Keys and mouse", "F1") {
                    self.helps = true;
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Back to the app").on_hover_text("F4").clicked() {
                    self.leave(app);
                }
                let (icon, tip) = if self.playing {
                    (icons::PAUSE, "Stop the world (F5)")
                } else {
                    (icons::PLAY, "Let the world go on while you edit (F5)")
                };
                if icons::button(ui, icon, 22.0, self.playing, tip).clicked() {
                    self.playing = !self.playing;
                }
                if icons::button(ui, icons::GRID, 22.0, self.grid, "Grid (G)").clicked() {
                    self.grid = !self.grid;
                }
                let lit = &mut self.camera.gaze.lit;
                if icons::button(ui, icons::LIGHT, 22.0, *lit, "Light to work by (L)").clicked() {
                    *lit = !*lit;
                }
                ui.separator();
                let (at, count) = (self.history.at, self.history.entries.len());
                ui.add_enabled_ui(at < count, |ui| {
                    if icons::button(ui, icons::REDO, 22.0, false, "Redo (Ctrl+Shift+Z)").clicked()
                    {
                        self.redo(app);
                    }
                });
                ui.add_enabled_ui(at > 0 || self.float.is_some(), |ui| {
                    if icons::button(ui, icons::UNDO, 22.0, false, "Undo (Ctrl+Z)").clicked() {
                        self.undo(app);
                    }
                });
                if icons::button(ui, icons::SAVE, 22.0, false, "Save (Ctrl+S)").clicked() {
                    self.save(app);
                }
                let name = self
                    .file
                    .as_ref()
                    .map_or_else(|| "not saved yet".into(), |f| stem(f));
                let star = if self.changed() { " *" } else { "" };
                ui.label(weak(format!(
                    "{} · {name}{star}",
                    app.package().manifest.name
                )));
            });
        });
    }

    fn leave(&mut self, app: &mut App) {
        self.place(app);
        self.errands.push(Errand::Leave);
    }

    // The bar with what the tool can do.

    fn options(&mut self, ui: &mut Ui, app: &mut App) {
        let (_, name, _, tip) = Tool::ALL[self.tool as usize];
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        icons::of_tool(self.tool).draw(ui.painter(), rect, theme::ACCENT);
        ui.label(RichText::new(name).strong()).on_hover_text(tip);
        ui.separator();
        if self.tool != Tool::Thing {
            self.size_option(ui);
        }
        match self.tool {
            Tool::Draw | Tool::Erase | Tool::Paint => {
                ui.separator();
                self.brush_options(ui);
            }
            Tool::Sculpt => {
                ui.separator();
                let all = [
                    (Sculpt::Raise, "Raise"),
                    (Sculpt::Lower, "Lower"),
                    (Sculpt::Smooth, "Smooth"),
                ];
                segments(ui, &mut self.sculpt, &all);
                ui.separator();
                self.brush_options(ui);
            }
            Tool::Shape => {
                ui.separator();
                for (form, name) in Form::ALL {
                    let on = self.form == form;
                    if icons::button(ui, icon_of(form), 24.0, on, name).clicked() {
                        self.form = form;
                    }
                }
                ui.separator();
                if self.form == Form::Line {
                    self.brush_options(ui);
                } else {
                    segments(ui, &mut self.style, &Style::ALL);
                }
            }
            Tool::Fill => {
                ui.separator();
                let all = [(true, "What is connected"), (false, "A hole")];
                segments(ui, &mut self.same, &all);
            }
            Tool::Wand => {
                ui.separator();
                let all = [(true, "The same block"), (false, "Any block")];
                segments(ui, &mut self.same, &all);
            }
            Tool::Select | Tool::Move => {
                ui.separator();
                self.selection_actions(ui, app, 24.0);
            }
            Tool::Pick => {
                ui.label(weak("Click a block to take it into the hand"));
            }
            Tool::Thing => match self.kind.clone() {
                Some(kind) => {
                    ui.label(format!("Click to place {kind}"));
                    if ui.button("Done").clicked() {
                        self.kind = None;
                    }
                }
                None => {
                    ui.label(weak(
                        "Click a dot to select a thing, or choose one to place",
                    ));
                    if self.thing.is_some() && ui.button("Delete").clicked() {
                        self.pull(app);
                    }
                }
            },
        }
        if matches!(
            self.tool,
            Tool::Draw | Tool::Erase | Tool::Paint | Tool::Shape | Tool::Fill
        ) {
            ui.separator();
            self.mask_options(ui);
        }
        if self.tool.places() || self.tool == Tool::Erase {
            ui.separator();
            self.mirror_options(ui);
        }
        if self.selection.is_some() {
            ui.separator();
            ui.checkbox(&mut self.within, "Only in the selection");
        }
    }

    fn size_option(&mut self, ui: &mut Ui) {
        let least = self.active().map_or(0, |l| l.level);
        ui.label("Cursor");
        if ui
            .small_button("−")
            .on_hover_text("Smaller ( [ or Ctrl and the wheel )")
            .clicked()
        {
            self.level = self.level.saturating_sub(1).max(least);
        }
        egui::ComboBox::from_id_salt("level")
            .width(76.0)
            .selected_text(levels::name(self.level))
            .show_ui(ui, |ui| {
                for level in least..=HIGHEST {
                    let text = format!("{}   (2^{level})", levels::name(level));
                    ui.selectable_value(&mut self.level, level, text);
                }
            });
        if ui
            .small_button("+")
            .on_hover_text("Larger ( ] or Ctrl and the wheel )")
            .clicked()
        {
            self.level = (self.level + 1).min(HIGHEST);
        }
    }

    fn brush_options(&mut self, ui: &mut Ui) {
        ui.label("Brush");
        for form in [Form::Ball, Form::Box, Form::Cylinder] {
            let on = self.brush == form;
            if icons::button(ui, icon_of(form), 24.0, on, form.name()).clicked() {
                self.brush = form;
            }
        }
        let mut wide = self.radius * 2 + 1;
        let slider = egui::Slider::new(&mut wide, 1..=33).step_by(2.0);
        let answer = ui
            .add(slider)
            .on_hover_text("Cells across ( + and −, or Shift and the wheel )");
        if answer.changed() {
            self.radius = wide / 2;
        }
    }

    fn mask_options(&mut self, ui: &mut Ui) {
        let all = [
            (Mask::All, "Everywhere"),
            (Mask::Empty, "Only empty cells"),
            (Mask::Filled, "Only filled cells"),
        ];
        let name = all[self.mask as usize].1;
        egui::ComboBox::from_id_salt("mask")
            .width(118.0)
            .selected_text(name)
            .show_ui(ui, |ui| {
                for (mask, name) in all {
                    ui.selectable_value(&mut self.mask, mask, name);
                }
            })
            .response
            .on_hover_text("Where the tool changes something");
    }

    fn mirror_options(&mut self, ui: &mut Ui) {
        ui.label("Mirror");
        ui.spacing_mut().item_spacing.x = 2.0;
        for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let text = RichText::new(name).strong().color(theme::AXES[axis]);
            if ui.selectable_label(self.mirror[axis], text).clicked() {
                self.mirror[axis] = !self.mirror[axis];
                if self.mirror[axis] {
                    self.centre_here(axis);
                }
            }
        }
        ui.spacing_mut().item_spacing.x = 6.0;
        if self.mirror != [false; 3] {
            let tip = "Moves the mirrors to the middle of the selection, or of what is ahead";
            if ui.button("Centre").on_hover_text(tip).clicked() {
                (0..3).for_each(|a| self.centre_here(a));
            }
        }
    }

    /// Puts a mirror through the middle of the selection, or of the cell that was pointed at last.
    fn centre_here(&mut self, axis: usize) {
        self.centre[axis] = match (&self.selection, self.active()) {
            (Some(s), _) => {
                let [low, high] = s.bounds();
                low[axis] + high[axis]
            }
            _ => {
                let ahead = self.camera.middle().to_array()[axis];
                let wide = 1 << self.level;
                let low = ((ahead * VOXELS) as i32).div_euclid(wide) * wide;
                low * 2 + wide
            }
        };
    }

    fn selection_actions(&mut self, ui: &mut Ui, app: &mut App, size: f32) {
        type Does = fn(&mut Editor, &mut App);
        let all: [(Icon, &str, Does); 10] = [
            (icons::COPY, "Copy (Ctrl+C)", |e, app| _ = e.copy(app)),
            (icons::CUT, "Cut (Ctrl+X)", |e, app| e.cut(app)),
            (icons::PASTE, "Paste (Ctrl+V)", |e, app| e.paste(app)),
            (icons::DELETE, "Delete (Del)", |e, app| {
                e.delete(app, "Delete")
            }),
            (icons::FILL, "Fill (Ctrl+F)", |e, app| {
                e.fill(app, Style::Filled)
            }),
            (icons::HOLLOW, "Hollow out (Ctrl+H)", |e, app| e.hollow(app)),
            (
                icons::REPLACE,
                "Replace with the block in the hand (Ctrl+R)",
                |e, app| {
                    e.replace(app, None);
                },
            ),
            (icons::ROTATE, "Rotate by a quarter (R)", |e, app| {
                e.turn(app, Turn::Around(1));
            }),
            (icons::FLIP, "Flip sideways", |e, app| {
                e.turn(app, Turn::Flip(0))
            }),
            (icons::MOVE, "Move and scale (3)", |e, app| {
                e.set_tool(app, Tool::Move)
            }),
        ];
        ui.spacing_mut().item_spacing.x = 2.0;
        for (icon, tip, does) in all {
            let can = match icon {
                icons::PASTE => self.copied.is_some(),
                icons::ROTATE | icons::FLIP | icons::MOVE => {
                    self.selection.is_some() || self.float.is_some()
                }
                _ => self.selection.is_some() && self.float.is_none(),
            };
            ui.add_enabled_ui(can, |ui| {
                if icons::button(ui, icon, size, false, tip).clicked() {
                    does(self, app);
                }
            });
        }
        ui.spacing_mut().item_spacing.x = 6.0;
        if self.float.is_some() {
            if ui.button("Place").on_hover_text("Enter").clicked() {
                self.place(app);
            }
            if ui.button("Cancel").on_hover_text("Esc").clicked() {
                self.cancel(app);
            }
        }
    }

    // The tools.

    fn toolbar(&mut self, ui: &mut Ui, app: &mut App) {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                for (tool, name, key, tip) in Tool::ALL {
                    let on = self.tool == tool;
                    let tip = format!("{name} ({key})\n{tip}");
                    if icons::button(ui, icons::of_tool(tool), 34.0, on, &tip).clicked() {
                        self.set_tool(app, tool);
                    }
                }
                ui.separator();
                if icons::button(ui, icons::ASK, 34.0, self.talk.open, "Build from words (T)")
                    .clicked()
                {
                    self.talk.open = !self.talk.open;
                }
                ui.separator();
                for (mode, name, tip) in Mode::ALL {
                    let on = self.camera.mode == mode;
                    let tip = format!("{name} (V goes to the next)\n{tip}");
                    if icons::button(ui, icons::of_mode(mode), 34.0, on, &tip).clicked() {
                        self.set_mode(mode);
                    }
                }
                ui.separator();
                self.hands(ui);
            });
    }

    /// The block in the hand in front of the other one.
    fn hands(&mut self, ui: &mut Ui) {
        let (rect, answer) = ui.allocate_exact_size(vec2(34.0, 40.0), Sense::click());
        for (chosen, at) in [
            (&self.other, vec2(9.0, 13.0)),
            (&self.chosen, vec2(-4.0, -5.0)),
        ] {
            let own = egui::Rect::from_center_size(rect.center() + at, Vec2::splat(25.0));
            ui.painter().rect_filled(own.expand(1.0), 3.0, theme::BAR);
            if let Some(swatch) = self.swatch(&chosen.id) {
                icons::block(ui.painter(), own.shrink(1.0), swatch);
            }
        }
        let name = |c: &Chosen| self.swatch(&c.id).map_or("nothing", |s| &s.name).to_owned();
        let tip = format!(
            "In the hand: {}\nThe other: {}\nClick or X to swap",
            name(&self.chosen),
            name(&self.other)
        );
        if answer.on_hover_text(tip).clicked() {
            self.swap();
        }
    }

    // The panels at the right.

    fn dock(&mut self, ui: &mut Ui, app: &mut App) {
        let high = ui.available_height();
        egui::TopBottomPanel::bottom("lower")
            .resizable(true)
            .default_height(high * 0.45)
            .height_range(110.0..=(high - 140.0).max(111.0))
            .frame(Frame::new())
            .show_inside(ui, |ui| {
                let all = [
                    (Lower::Selection, "Selection"),
                    (Lower::Scene, "Scene"),
                    (Lower::History, "History"),
                ];
                tabs(ui, &mut self.lower, &all);
                inside(ui, |ui| match self.lower {
                    Lower::Selection => self.selection_panel(ui, app),
                    Lower::Scene => self.scene_panel(ui, app),
                    Lower::History => self.history_panel(ui, app),
                });
            });
        egui::CentralPanel::default()
            .frame(Frame::new())
            .show_inside(ui, |ui| {
                let all = [
                    (Tab::Palette, "Palette"),
                    (Tab::Library, "Library"),
                    (Tab::Things, "Things"),
                ];
                tabs(ui, &mut self.tab, &all);
                inside(ui, |ui| match self.tab {
                    Tab::Palette => self.palette(ui),
                    Tab::Library => self.library(ui, app),
                    Tab::Things => self.kinds_panel(ui, app),
                });
            });
    }

    fn palette(&mut self, ui: &mut Ui) {
        self.chosen_block(ui);
        let hint = "Search blocks and materials";
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        );
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for tag in self.swatches.iter().flat_map(|s| &s.tags) {
            *counts.entry(tag).or_default() += 1;
        }
        let mut tags: Vec<(String, usize)> = counts
            .into_iter()
            .map(|(tag, n)| (tag.to_owned(), n))
            .collect();
        tags.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        tags.truncate(10);
        if !tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                if ui.selectable_label(self.tag.is_none(), "All").clicked() {
                    self.tag = None;
                }
                for (tag, _) in tags {
                    let on = self.tag.as_ref() == Some(&tag);
                    if ui.selectable_label(on, &tag).clicked() {
                        self.tag = (!on).then_some(tag);
                    }
                }
            });
        }
        ui.separator();
        let words = self.search.to_lowercase();
        let fits = |s: &&lohko_app::Swatch| {
            let tag = self.tag.as_ref().is_none_or(|t| s.tags.contains(t));
            let text = format!("{} {}", s.name, s.id).to_lowercase();
            tag && words.split_whitespace().all(|w| text.contains(w))
        };
        let mut picked = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let all: Vec<_> = self.swatches.iter().filter(fits).collect();
            if all.is_empty() {
                ui.label(weak("Nothing has this name"));
            }
            for (name, material) in [("Blocks", false), ("Materials", true)] {
                let own: Vec<_> = all.iter().filter(|s| s.material == material).collect();
                if own.is_empty() {
                    continue;
                }
                title(ui, name);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                    for swatch in own {
                        let on = self.chosen.id == swatch.id;
                        let other = self.other.id == swatch.id;
                        let answer = cell(ui, swatch, on, other);
                        if answer.clicked() {
                            picked = Some((swatch.id.clone(), false));
                        } else if answer.secondary_clicked() {
                            picked = Some((swatch.id.clone(), true));
                        }
                    }
                });
            }
        });
        if let Some((id, second)) = picked {
            let chosen = Chosen {
                id,
                ..Chosen::default()
            };
            if second {
                self.other = chosen;
            } else {
                self.choose(chosen);
            }
        }
    }

    /// What is in the hand, its sizes and what else can be chosen of it.
    fn chosen_block(&mut self, ui: &mut Ui) {
        let Some(swatch) = self.swatch(&self.chosen.id).cloned() else {
            return;
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            icons::block(ui.painter(), rect, &swatch);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(&swatch.name).strong().size(14.0));
                let sizes: Vec<String> = swatch.levels.iter().map(|l| levels::name(*l)).collect();
                let sizes = match sizes.as_slice() {
                    [first, .., last] if sizes.len() > 3 => format!("{first} to {last}"),
                    all => all.join(", "),
                };
                ui.label(weak(sizes));
                let own = levels::fitting(&swatch.levels, self.level);
                if let Some(own) = own.filter(|own| *own != self.level) {
                    let text = format!("The cursor is filled with cells of {}", levels::name(own));
                    let text = if own > self.level {
                        format!("Its smallest size is {}", levels::name(own))
                    } else {
                        text
                    };
                    ui.label(RichText::new(text).size(10.5).color(theme::WARN));
                }
            });
        });
        for (name, values) in &swatch.states {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                ui.label(weak(name.clone()));
                let now = self.chosen.states.get(name).or(values.first()).cloned();
                if values.len() > 8 {
                    egui::ComboBox::from_id_salt(("state", name))
                        .selected_text(now.as_ref().map(text_of).unwrap_or_default())
                        .show_ui(ui, |ui| {
                            for value in values {
                                let on = now.as_ref() == Some(value);
                                if ui.selectable_label(on, text_of(value)).clicked() {
                                    self.chosen.states.insert(name.clone(), value.clone());
                                }
                            }
                        });
                    return;
                }
                for value in values {
                    let on = now.as_ref() == Some(value);
                    if ui.selectable_label(on, text_of(value)).clicked() {
                        self.chosen.states.insert(name.clone(), value.clone());
                    }
                }
            });
        }
    }

    fn library(&mut self, ui: &mut Ui, app: &mut App) {
        let can = self.selection.is_some() || self.float.is_some() || self.copied.is_some();
        ui.add_enabled_ui(can && self.folder.is_some(), |ui| {
            let tip = "Keeps the selected blocks, so that they can be placed in any world";
            if ui
                .button("Keep the selection…")
                .on_hover_text(tip)
                .clicked()
            {
                self.name = "Structure".into();
                self.asks = Some(Question::Structure);
            }
        });
        ui.separator();
        if self.list.is_empty() {
            ui.label(weak(
                "Select something and keep it here, to place it again whenever you like.",
            ));
        }
        let mut taken = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (name, file) in &self.list {
                if row(ui, name, false, "Click to take it into the hand").clicked() {
                    taken = Some((name.clone(), file.clone()));
                }
            }
        });
        if let Some((name, file)) = taken {
            self.take_structure(app, &name, &file);
        }
    }

    fn kinds_panel(&mut self, ui: &mut Ui, app: &App) {
        let hint = "Search things of the app";
        ui.add(
            TextEdit::singleline(&mut self.wanted)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        );
        ui.separator();
        let words = self.wanted.to_lowercase();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for kind in app.kinds() {
                if !words
                    .split_whitespace()
                    .all(|w| kind.to_lowercase().contains(w))
                {
                    continue;
                }
                let on = self.kind.as_ref() == Some(&kind);
                if row(ui, &kind, on, "Click, then click in the world to place it").clicked() {
                    self.kind = (!on).then_some(kind);
                    self.tool = Tool::Thing;
                }
            }
        });
    }

    fn selection_panel(&mut self, ui: &mut Ui, app: &mut App) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| self.selection_actions(ui, app, 24.0));
            if self.selection.is_none() && self.float.is_none() {
                ui.add_space(6.0);
                ui.label(weak(
                    "Nothing is selected. Drag with the select tool (1), or click a block with \
                     the magic wand (2).",
                ));
                return;
            }
            self.numbers(ui, app);
            if self.float.is_some() {
                return;
            }
            title(ui, "Contents");
            if self.stats.too_many {
                ui.label(weak("Too many blocks to count"));
                return;
            }
            ui.label(count_of(self.stats.count));
            let mut replaced = None;
            for (chosen, count) in &self.stats.blocks {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    let swatch = self.swatches.iter().find(|s| s.id == chosen.id);
                    if let Some(swatch) = swatch {
                        icons::block(ui.painter(), rect, swatch);
                    }
                    ui.label(swatch.map_or(&chosen.id, |s| &s.name));
                    ui.label(weak(thousands(*count)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let tip = "Makes all of these the block in the hand";
                        if ui.small_button("Replace").on_hover_text(tip).clicked() {
                            replaced = Some(chosen.id.clone());
                        }
                    });
                });
            }
            if let Some(id) = replaced {
                self.replace(app, Some(&id));
            }
        });
    }

    /// Where the selection is and how large, to write it exactly.
    fn numbers(&mut self, ui: &mut Ui, app: &App) {
        let step = levels::metres(self.level);
        let (at, size, own) = match (&self.float, &self.selection) {
            (Some(f), _) => (f.at, f.clip.size, f.clip.level()),
            (None, Some(s)) => {
                let [low, high] = s.bounds();
                (low, std::array::from_fn(|a| high[a] - low[a]), 0)
            }
            _ => return,
        };
        let can_size = self.float.is_some()
            || self
                .selection
                .as_ref()
                .is_some_and(|s| s.as_box().is_some());
        let row = |ui: &mut Ui, name: &str, values: [i32; 3], can: bool| {
            let mut changed = None;
            ui.label(weak(name));
            for a in 0..3 {
                let mut value = f64::from(values[a]) / VOXELS;
                let field = DragValue::new(&mut value)
                    .speed(step / 8.0)
                    .max_decimals(3)
                    .prefix(["x ", "y ", "z "][a])
                    .suffix(" m");
                let answer = ui.add_enabled(can, field.update_while_editing(false));
                if answer.changed() {
                    let mut new = values;
                    new[a] = (value * VOXELS).round() as i32;
                    changed = Some(new);
                }
            }
            ui.end_row();
            changed
        };
        let (moved, sized) = egui::Grid::new("numbers")
            .num_columns(4)
            .spacing(vec2(5.0, 4.0))
            .show(ui, |ui| {
                (row(ui, "Place", at, true), row(ui, "Size", size, can_size))
            })
            .inner;
        let cell = |v: i32| v >> own << own;
        if let Some(to) = moved {
            if let Some(float) = &mut self.float {
                float.at = to.map(cell);
                float.hangs = false;
            } else if let Some(selection) = &self.selection {
                let by = std::array::from_fn(|a| to[a] - at[a]);
                let new = selection.moved(by);
                self.select(Some(new));
            }
        }
        if let Some(to) = sized {
            let to = to.map(|v| v.max(1));
            if self.float.is_some() {
                self.scale(app, to);
            } else if let Some(layer) = self.layer {
                let bounds = [at, std::array::from_fn(|a| at[a] + to[a])];
                self.select(Some(Selection::new(layer, Region::Box(bounds))));
            }
        }
        if self.float.is_none() && self.tool != Tool::Move {
            ui.label(weak(
                "To move or scale the blocks themselves, take the move tool (3)",
            ));
        }
    }

    fn scene_panel(&mut self, ui: &mut Ui, app: &mut App) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            title(ui, "Layers");
            for layer in self.layers.clone() {
                ui.horizontal(|ui| {
                    let icon = if layer.shown { icons::EYE } else { icons::SHUT };
                    if icons::button(ui, icon, 20.0, false, "Show or hide").clicked() {
                        let shown = Value::Flag(!layer.shown);
                        self.set_property(app, layer.id, "node.shown", Some(shown));
                    }
                    let on = self.layer == Some(layer.id);
                    let size = levels::name(layer.level);
                    let land = if layer.land { ", with ground" } else { "" };
                    let tip = format!("Cells of {size}{land}. Tools change this layer");
                    if ui
                        .selectable_label(on, &layer.name)
                        .on_hover_text(tip)
                        .clicked()
                        && !on
                    {
                        self.place(app);
                        self.select(None);
                        self.layer = Some(layer.id);
                    }
                    ui.label(weak(format!("{size}{land}")));
                });
            }
            if self.layers.is_empty() {
                ui.label(weak("This app has no blocks"));
            }
            self.properties(ui, app);
            title(ui, "Nodes");
            if let Some(root) = app.tree().root() {
                let mut left = MOST_NODES;
                self.node(ui, app, root, 0, &mut left);
                if left == 0 {
                    ui.label(weak("There are more"));
                }
            }
        });
    }

    fn node(&mut self, ui: &mut Ui, app: &App, id: lohko_app::Id, deep: usize, left: &mut usize) {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let down = app.tree().down(id).to_vec();
        let key = Id::new(("node", id));
        let mut open = ui.data(|d| d.get_temp(key)).unwrap_or(deep == 0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(deep as f32 * 12.0);
            let (rect, answer) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::click());
            if !down.is_empty() {
                let sign = if open { "⏷" } else { "⏵" };
                let font = FontId::proportional(11.0);
                let middle = egui::Align2::CENTER_CENTER;
                ui.painter()
                    .text(rect.center(), middle, sign, font, theme::WEAK);
                if answer.clicked() {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(key, open));
                }
            }
            let on = self.thing == Some(id);
            let answer = ui.selectable_label(on, called(app, id));
            if answer.clicked() {
                self.thing = (!on).then_some(id);
                if app.tree().get(id, "node.place").is_some() {
                    self.tool = Tool::Thing;
                }
            }
            if answer.double_clicked() {
                self.thing = Some(id);
                self.camera.show(app.place(id).at.into(), 8.0);
            }
            if !down.is_empty() && !open {
                ui.label(weak(down.len().to_string()));
            }
        });
        if open {
            for id in down {
                self.node(ui, app, id, deep + 1, left);
            }
        }
    }

    fn properties(&mut self, ui: &mut Ui, app: &mut App) {
        let Some(id) = self.thing.filter(|id| app.tree().has(*id)) else {
            return;
        };
        title(ui, "Properties");
        ui.horizontal(|ui| {
            ui.label(RichText::new(called(app, id)).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let root = app.tree().up(id).is_none();
                ui.add_enabled_ui(!root, |ui| {
                    if icons::button(ui, icons::DELETE, 20.0, false, "Delete").clicked() {
                        self.pull(app);
                    }
                });
                if icons::button(ui, icons::FOCUS, 20.0, false, "Look at it").clicked() {
                    self.camera.show(app.place(id).at.into(), 8.0);
                }
            });
        });
        let mut all: Vec<(String, Value)> = Vec::new();
        // These all have, though they need not be written.
        let plain = [
            ("node.place", Value::from([0.0; 3])),
            ("node.turn", Value::from([0.0; 3])),
            ("node.scale", Value::Float(1.0)),
        ];
        for (name, value) in plain {
            let own = app.tree().get(id, name).cloned();
            all.push((name.into(), own.unwrap_or(value)));
        }
        for (name, value) in app.tree().properties(id) {
            if !all.iter().any(|(n, _)| n == name) {
                all.push((name.into(), value.clone()));
            }
        }
        let mut changed = None;
        egui::Grid::new("properties")
            .num_columns(2)
            .spacing(vec2(8.0, 3.0))
            .show(ui, |ui| {
                for (name, value) in &all {
                    ui.label(weak(name.strip_prefix("node.").unwrap_or(name)));
                    if let Some(new) = field(ui, id, name, value) {
                        changed = Some((name.clone(), new));
                    }
                    ui.end_row();
                }
            });
        if let Some((name, new)) = changed {
            self.set_property(app, id, &name, Some(new));
        }
    }

    fn history_panel(&mut self, ui: &mut Ui, app: &mut App) {
        let mut to = None;
        ScrollArea::vertical()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if row(ui, "As it was opened", self.history.at == 0, "").clicked() {
                    to = Some(0);
                }
                for (i, entry) in self.history.entries.iter().enumerate() {
                    let own = i + 1;
                    let answer = ui
                        .scope(|ui| {
                            if own > self.history.at {
                                ui.visuals_mut().override_text_color =
                                    Some(theme::WEAK.gamma_multiply(0.6));
                            }
                            row(ui, &entry.name, own == self.history.at, "")
                        })
                        .inner;
                    if answer.clicked() {
                        to = Some(own);
                    }
                }
            });
        if let Some(to) = to {
            self.cancel(app);
            if let Err(why) = self.history.go(app, to) {
                self.fail(why);
            }
        }
    }

    // The bottom.

    fn status(&mut self, ui: &mut Ui, app: &App) {
        ui.horizontal(|ui| {
            let mode = Mode::ALL[self.camera.mode as usize].1;
            ui.label(weak(mode));
            ui.separator();
            let says = self.says.as_ref().filter(|s| s.1 > self.now);
            if let Some((text, _, bad)) = says {
                let colour = if *bad { theme::WARN } else { theme::TEXT };
                ui.label(RichText::new(text).color(colour));
            } else {
                ui.label(weak(self.hint()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(weak("F1 helps"));
                ui.separator();
                if let Some(s) = &self.selection {
                    let [low, high] = s.bounds();
                    let size = std::array::from_fn(|a| high[a] - low[a]);
                    ui.label(format!("Selected {}", crate::tools::size_of(size)));
                    ui.separator();
                }
                ui.label(format!("Cursor {}", levels::name(self.level)));
                ui.separator();
                if let Some((cell, ..)) = self.cell {
                    let [x, y, z] = cell.map(|v| levels::length(f64::from(v) / VOXELS));
                    let bare = |t: &str| t.trim_end_matches(" m").to_owned();
                    ui.label(weak(format!(
                        "x {}  y {}  z {}",
                        bare(&x),
                        bare(&y),
                        bare(&z)
                    )));
                    let id = self
                        .met
                        .and_then(|m| m.brick)
                        .and_then(|b| app.named(b.number));
                    if let Some((id, _)) = id {
                        let name = self.swatch(&id).map_or(id.clone(), |s| s.name.clone());
                        ui.separator();
                        ui.label(name);
                    }
                }
            });
        });
    }

    fn hint(&self) -> &'static str {
        match (&self.hand, &self.float) {
            (crate::tools::Hand::Height { .. }, _) => {
                "Move up or down, and click to build. Esc cancels"
            }
            (_, Some(Float { hangs: true, .. })) => {
                "Click to put it down, Shift and a click to place one and go on. R turns it"
            }
            (_, Some(_)) => {
                "Drag the arrows to move and the boxes to scale. Enter places, Esc cancels"
            }
            _ => Tool::ALL[self.tool as usize].3,
        }
    }

    // Windows.

    pub(crate) fn windows(&mut self, ctx: &Context, app: &mut App) {
        self.ask_window(ctx, app);
        self.help_window(ctx);
        self.question(ctx, app);
    }

    fn ask_window(&mut self, ctx: &Context, app: &mut App) {
        let mut open = self.talk.open;
        let before = open;
        // Not in front of what it builds.
        let corner = ctx.content_rect().left_bottom() + vec2(60.0, -250.0);
        egui::Window::new("Build from words")
            .open(&mut open)
            .default_pos(corner)
            .default_width(420.0)
            .resizable([true, false])
            .collapsible(false)
            .show(ctx, |ui| self.ask_inside(ui, app));
        self.talk.open = open && self.talk.open;
        if before && !self.talk.open {
            ctx.memory_mut(|m| m.request_focus(Id::NULL));
        }
    }

    fn ask_inside(&mut self, ui: &mut Ui, app: &mut App) {
        let place = match &self.selection {
            Some(s) => {
                let [low, high] = s.bounds();
                let size = crate::tools::size_of(std::array::from_fn(|a| high[a] - low[a]));
                format!("It is built into the selection, {size}, ")
            }
            None => "It hangs at the pointer until you put it down, ".into(),
        };
        ui.label(weak(format!(
            "{place}from blocks of {}: the size of the cursor.",
            levels::name(self.level)
        )));
        let said = self.talk.said.iter().filter(|(model, _)| !model);
        let said: Vec<&str> = said.map(|(_, text)| text.as_str()).collect();
        if self.talk.goes_on && !said.is_empty() {
            ScrollArea::vertical().max_height(90.0).show(ui, |ui| {
                for text in said {
                    ui.label(RichText::new(format!("› {text}")).color(theme::TEXT));
                }
            });
        }
        let hint = if self.talk.goes_on {
            "Make the roof higher and add a chimney"
        } else {
            "A small log cabin with a porch and a stone chimney"
        };
        let busy = self.talk.since.is_some();
        let key = Id::new("prompt");
        let text = TextEdit::multiline(&mut self.talk.text)
            .id(key)
            .hint_text(hint)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            // Enter sends it, and Shift with it makes a new line.
            .return_key(egui::KeyboardShortcut::new(
                egui::Modifiers::SHIFT,
                egui::Key::Enter,
            ));
        let answer = ui.add_enabled(!busy, text);
        if ui.data(|d| d.get_temp::<bool>(key)) != Some(true) {
            answer.request_focus();
        }
        ui.data_mut(|d| d.insert_temp(key, true));
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        let sent = enter && answer.has_focus();
        ui.horizontal(|ui| {
            if let Some(since) = self.talk.since {
                ui.spinner();
                ui.label(format!("Building… {:.0} s", self.now - since));
                if ui.button("Stop").clicked() {
                    self.talk.since = None;
                    self.talk.said.pop();
                    self.errands.push(Errand::Hush);
                }
                return;
            }
            let ready = !self.talk.text.trim().is_empty();
            if ui.add_enabled(ready, egui::Button::new("Build")).clicked() || (sent && ready) {
                self.ask();
            }
            if self.talk.said.len() > 1 {
                ui.checkbox(&mut self.talk.goes_on, "Change the last one");
            }
            if self.float.is_some() && ui.button("Place").clicked() {
                self.place(app);
            }
        });
        if let Some(why) = &self.talk.error {
            ui.label(RichText::new(why).color(theme::WARN));
        }
    }

    fn help_window(&mut self, ctx: &Context) {
        let mut open = self.helps;
        egui::Window::new("Keys and mouse")
            .open(&mut open)
            .default_pos(ctx.content_rect().center() - vec2(330.0, 240.0))
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    for (i, groups) in HELP.iter().enumerate() {
                        ui.vertical(|ui| {
                            for (name, lines) in *groups {
                                title(ui, name);
                                egui::Grid::new((i, name)).num_columns(2).show(ui, |ui| {
                                    for (key, does) in *lines {
                                        ui.label(RichText::new(*key).strong());
                                        ui.label(*does);
                                        ui.end_row();
                                    }
                                });
                            }
                        });
                        ui.add_space(14.0);
                    }
                });
            });
        self.helps = open;
    }

    fn question(&mut self, ctx: &Context, app: &App) {
        let Some(question) = self.asks.clone() else {
            return;
        };
        let (mut done, mut keeps) = (false, false);
        let answer = egui::Modal::new(Id::new("question")).show(ctx, |ui| {
            ui.set_width(340.0);
            match question {
                Question::SaveAs | Question::Structure => {
                    let world = question == Question::SaveAs;
                    ui.heading(if world {
                        "Save the world"
                    } else {
                        "Keep a structure"
                    });
                    let text = TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY);
                    let field = ui.add(text);
                    if !field.has_focus() && !field.lost_focus() {
                        field.request_focus();
                    }
                    let name = store::plain(&self.name);
                    let all = if world { &self.worlds } else { &self.list };
                    if all.iter().any(|(n, _)| *n == name) {
                        let text = format!("{name} is there already, and would be replaced");
                        ui.label(RichText::new(text).color(theme::WARN));
                    }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() || enter {
                            done = true;
                            let folder = self.worlds_folder();
                            if !world {
                                keeps = true;
                            } else if let Some(folder) = folder {
                                let file = folder.join(format!("{name}.json"));
                                self.errands.push(Errand::Save(Some(file)));
                            } else {
                                self.fail("there is no folder to save to");
                            }
                        }
                        done |= ui.button("Cancel").clicked();
                    });
                }
                Question::Open => {
                    ui.heading("Open a world");
                    let mut picked = None;
                    ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        if row(ui, "A new one, as the app begins", false, "").clicked() {
                            picked = Some(None);
                        }
                        for (name, file) in &self.worlds {
                            let on = self.file.as_ref() == Some(file);
                            if row(ui, name, on, "").clicked() {
                                picked = Some(Some(file.clone()));
                            }
                        }
                    });
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                    if let Some(file) = picked {
                        self.asks = None;
                        self.wants(Errand::Open(file));
                    }
                }
                Question::Lose(errand) => {
                    ui.heading("Changes are not saved");
                    ui.label("They are lost if you go on.");
                    ui.horizontal(|ui| {
                        if ui.button("Go on without them").clicked() {
                            self.errands.push(errand);
                            done = true;
                        }
                        done |= ui.button("Cancel").clicked();
                    });
                }
            }
        });
        if keeps {
            self.keep_structure(app);
        }
        if done || answer.should_close() {
            self.asks = None;
        }
    }
}

fn turns() -> [(&'static str, &'static str, Turn); 6] {
    [
        ("Rotate by a quarter", "R", Turn::Around(1)),
        ("Tip over forwards", "", Turn::Around(0)),
        ("Tip over sideways", "", Turn::Around(2)),
        ("Flip west and east", "", Turn::Flip(0)),
        ("Flip north and south", "", Turn::Flip(2)),
        ("Flip upside down", "", Turn::Flip(1)),
    ]
}

fn icon_of(form: Form) -> Icon {
    match form {
        Form::Box => icons::CUBE,
        Form::Ball => icons::BALL,
        Form::Cylinder => icons::CYLINDER,
        Form::Cone => icons::CONE,
        Form::Pyramid => icons::PYRAMID,
        Form::Line => icons::LINE,
    }
}

fn stem(file: &std::path::Path) -> String {
    file.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn tabs<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, all: &[(T, &str)]) {
    Frame::new().fill(theme::BAR).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (own, name) in all {
                let on = value == own;
                let font = FontId::proportional(12.0);
                let colour = if on { Color32::WHITE } else { theme::WEAK };
                let text = ui
                    .painter()
                    .layout_no_wrap((*name).to_owned(), font, colour);
                let size = vec2(text.size().x + 24.0, 27.0);
                let (rect, answer) = ui.allocate_exact_size(size, Sense::click());
                let enabled = ui.is_enabled();
                answer.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        enabled,
                        on,
                        *name,
                    )
                });
                if on {
                    ui.painter().rect_filled(rect, 0.0, theme::PANEL);
                    let line = [rect.left_top(), rect.right_top()];
                    ui.painter()
                        .line_segment(line, Stroke::new(2.0_f32, theme::ACCENT));
                }
                let at = rect.center() - text.size() / 2.0;
                ui.painter().galley(at, text, colour);
                if answer.clicked() {
                    *value = *own;
                }
            }
        });
    });
}

fn inside(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let frame = Frame::new().inner_margin(Margin::symmetric(9, 7));
    frame.show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        add(ui);
    });
}

/// A line of a list, over its whole width.
fn row(ui: &mut Ui, text: &str, on: bool, tip: &str) -> egui::Response {
    let size = vec2(ui.available_width(), 22.0);
    let answer = ui.add_sized(size, egui::Button::selectable(on, text).right_text(""));
    if tip.is_empty() {
        answer
    } else {
        answer.on_hover_text(tip)
    }
}

/// A block of the palette.
fn cell(ui: &mut Ui, swatch: &lohko_app::Swatch, on: bool, other: bool) -> egui::Response {
    let (rect, answer) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
    let enabled = ui.is_enabled();
    answer.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, &swatch.name)
    });
    if !ui.is_rect_visible(rect) {
        return answer;
    }
    let fill = if answer.hovered() {
        Color32::from_rgb(68, 71, 79)
    } else {
        theme::FIELD
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    icons::block(ui.painter(), rect.shrink(5.0), swatch);
    let line = match (on, other) {
        (true, _) => Some(theme::ACCENT),
        (_, true) => Some(theme::WEAK),
        _ => None,
    };
    if let Some(line) = line {
        let inside = egui::StrokeKind::Inside;
        ui.painter()
            .rect_stroke(rect, 4.0, Stroke::new(2.0_f32, line), inside);
    }
    let sizes: Vec<String> = swatch.levels.iter().map(|l| levels::name(*l)).collect();
    let mut about = format!("{}\n{}\n{}", swatch.name, swatch.id, sizes.join(", "));
    if !swatch.solid {
        about += "\nOne can go through it";
    }
    about += "\nClick for the hand, right click for the other one";
    answer.on_hover_text(about)
}

/// A field for a value. Gives the new one if it was changed.
fn field(ui: &mut Ui, id: lohko_app::Id, name: &str, value: &Value) -> Option<Value> {
    let number = |ui: &mut Ui, n: &mut f64, prefix: &str| {
        let speed = if name == "node.turn" { 1.0 } else { 0.05 };
        ui.add(
            DragValue::new(n)
                .speed(speed)
                .max_decimals(3)
                .prefix(prefix),
        )
        .changed()
    };
    match value {
        Value::Flag(flag) => {
            let mut new = *flag;
            ui.checkbox(&mut new, "")
                .changed()
                .then_some(Value::Flag(new))
        }
        Value::Int(n) => {
            let mut new = *n;
            ui.add(DragValue::new(&mut new))
                .changed()
                .then_some(Value::Int(new))
        }
        Value::Float(n) => {
            let mut new = *n;
            number(ui, &mut new, "").then_some(Value::Float(new))
        }
        Value::Text(text) => {
            // It counts once one is done with it.
            let key = Id::new(("text", id, name));
            let mut new = ui.data(|d| d.get_temp(key)).unwrap_or_else(|| text.clone());
            let answer = ui.add(TextEdit::singleline(&mut new).desired_width(150.0));
            if answer.has_focus() {
                ui.data_mut(|d| d.insert_temp(key, new));
                return None;
            }
            ui.data_mut(|d| d.remove::<String>(key));
            (answer.lost_focus() && new != *text).then_some(Value::Text(new))
        }
        value => {
            if let Some(three) = value.three() {
                let mut new = three;
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for (n, prefix) in new.iter_mut().zip(["x ", "y ", "z "]) {
                        changed |= number(ui, n, prefix);
                    }
                });
                return changed.then(|| new.into());
            }
            let text = text_of(value);
            ui.add(egui::Label::new(weak(text)).truncate());
            None
        }
    }
}

type Group = (&'static str, &'static [(&'static str, &'static str)]);

const HELP: [&[Group]; 2] = [
    &[
        (
            "Mouse",
            &[
                ("Left", "use the tool"),
                ("Right click", "circle of actions"),
                ("Right drag", "look around"),
                ("Middle drag", "go around what is there"),
                ("Shift + middle drag", "move sideways"),
                ("Wheel", "forwards and back"),
                ("Ctrl + wheel", "size of the cursor"),
                ("Shift + wheel", "size of the brush"),
                ("Alt + click", "take a block into the hand"),
            ],
        ),
        (
            "Moving",
            &[
                ("V", "fly, walk or orbit"),
                ("W A S D", "move"),
                ("E, Q", "up and down"),
                ("Space", "up, or jump"),
                ("Shift", "faster"),
                ("F", "look at the selection"),
            ],
        ),
    ],
    &[
        (
            "Tools",
            &[
                ("1 to 0, N", "tools from the top"),
                ("[ and ]", "size of the cursor"),
                ("− and +", "size of the brush"),
                ("X", "swap the two blocks"),
                ("T", "build from words"),
                ("G, L", "grid, light to work by"),
            ],
        ),
        (
            "Editing",
            &[
                ("Ctrl + Z, Y", "undo, redo"),
                ("Ctrl + C, X, V", "copy, cut, paste"),
                ("Ctrl + A, D", "select all, nothing"),
                ("Ctrl + F, H, R", "fill, hollow out, replace"),
                ("Arrows, PgUp, PgDn", "move by a cell"),
                ("R", "rotate"),
                ("Enter, Esc", "place, cancel"),
                ("Del", "delete"),
                ("Ctrl + S, O", "save, open"),
            ],
        ),
        (
            "Window",
            &[
                ("H", "hide the panels"),
                ("F4", "to the app and back"),
                ("F5", "let the world go on, or stop it"),
            ],
        ),
    ],
];
