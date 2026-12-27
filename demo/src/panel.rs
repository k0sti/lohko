//! The debug panel of the native window. The web page has its own.

use std::sync::Arc;

use egui_glow::EguiGlow;
use lohko_demo::{
    app::{App, CUBES, MIN_DETAIL, Mode, Settings},
    params::{BANDS, BAR_TOP, Biome, FORMS, Info, Param, Params, TABLE, TRAITS, length},
    scene::Scene,
    testbed::{self, Outcome},
};
use winit::{event::WindowEvent, event_loop::ActiveEventLoop, window::Window};

use crate::{
    cards::Cards,
    forms::{Forms, Plants},
    guide::Guide,
    rules::Rules,
    wall::{self, Wall},
};

pub struct Panel {
    pub guide: Guide,
    pub cards: Cards,
    forms: Forms,
    wall: Wall,
    rules: Rules,
    plants: Plants,
    egui: EguiGlow,
    pub open: bool,
    /// Shown while a slider moves; the world follows on release.
    draft: Params,
    detail: f32,
    /// The biome whose settings are shown, or those for all land.
    tab: Option<Biome>,
    /// The biome that was looked for in vain.
    missing: Option<Biome>,
}

impl Panel {
    /// `gl` must stand for the same context as the app's.
    pub fn new(event_loop: &ActiveEventLoop, gl: glow::Context, settings: &Settings) -> Self {
        Self {
            guide: Guide::default(),
            cards: Cards::default(),
            forms: Forms::new(settings.recipe),
            wall: Wall::default(),
            rules: Rules::new(settings.recipe),
            plants: Plants::new(&settings.forms),
            egui: EguiGlow::new(event_loop, Arc::new(gl), None, None, true),
            open: true,
            draft: settings.params,
            detail: settings.detail,
            tab: None,
            missing: None,
        }
    }

    fn shows(&self) -> bool {
        self.open || self.guide.open || self.cards.open
    }

    /// Does the panel keep this event to itself?
    pub fn takes(&mut self, window: &Window, event: &WindowEvent) -> bool {
        // Hidden, it would store events and act on them when shown again.
        self.shows() && self.egui.on_window_event(window, event).consumed
    }

    pub fn draw(&mut self, window: &Window, app: &mut App, fps: f64) {
        if !self.shows() {
            return;
        }
        let mut settings = app.settings();
        let (mut land, mut visit) = (false, None);
        let (mut throw, mut clear) = (false, false);
        let loose = app.loose();
        let (draft, detail, tab) = (&mut self.draft, &mut self.detail, &mut self.tab);
        let missing = self.missing;
        let (cards, forms, mut grow) = (&mut self.cards, &mut self.forms, None);
        let (trees, rules) = (&mut self.wall, &mut self.rules);
        let plants = &mut self.plants;
        let (guide, mut view, open) = (&mut self.guide, None, self.open);
        self.egui.run(window, |context| {
            if guide.open {
                view = guide.draw(context).or(view);
            }
            if cards.open && settings.scene == Scene::Huge && cards.draw(context, app, draft) {
                settings.params = *draft;
            }
            if cards.open
                && settings.scene == Scene::Form
                && let Some(recipe) = rules.draw(context, &mut cards.open, &settings.recipe)
            {
                settings.recipe = recipe;
            }
            if !open {
                return;
            }
            // The function is shown in its place.
            if settings.scene == Scene::Form && !cards.open {
                egui::Window::new("Trees")
                    .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
                    .default_size([wall::WIDTH, 620.0])
                    .vscroll(true)
                    .show(context, |ui| {
                        ui.set_max_width(wall::WIDTH);
                        if let Some(recipe) = trees.draw(ui, &settings.recipe) {
                            settings.recipe = recipe;
                        }
                    });
            }
            egui::Window::new("Debug (F1)")
                .default_pos([12.0, 12.0])
                .default_size([330.0, 650.0])
                .vscroll(true)
                .show(context, |ui| {
                    ui.spacing_mut().slider_width = 130.0;
                    ui.label(format!("{fps:.0} fps"));
                    ui.collapsing("Numbers", |ui| {
                        for line in app.status().split(" | ") {
                            ui.label(line);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for scene in Scene::ALL {
                            ui.selectable_value(&mut settings.scene, scene, scene.name());
                        }
                    });
                    egui::CollapsingHeader::new("View")
                        .default_open(true)
                        .show(ui, |ui| {
                            let slider = egui::Slider::new(&mut settings.smooth, 0.0..=1.0)
                                .step_by(0.05)
                                .text("Smoothing");
                            ui.add(slider).on_hover_text(
                                "0 is plain voxels, 1 is dual contouring. V switches.",
                            );
                            ui.checkbox(&mut settings.outlines, "Cell edges (O)");
                            ui.checkbox(&mut settings.tint_lod, "Colour by LOD (T)");
                            if settings.scene == Scene::Huge {
                                ui.checkbox(&mut settings.plants, "Plants (P)");
                                ui.checkbox(&mut settings.walls, "Walls between LODs (L)");
                            }
                        });
                    if settings.scene == Scene::Form {
                        ui.horizontal_wrapped(|ui| {
                            let kind = settings.recipe.kind;
                            ui.toggle_value(&mut cards.open, "Function (F3)")
                                .on_hover_text("The rule that grows it, step by step.");
                            ui.label(format!("Grown by the {} rule.", kind.name()))
                                .on_hover_text(kind.rule().says);
                        });
                        grow = forms.draw(ui, &mut settings, app.form.pace());
                        return;
                    }
                    if settings.scene != Scene::Huge {
                        ui.label("Only the huge and form scenes have parameters.");
                        return;
                    }
                    ui.horizontal(|ui| {
                        for (mode, says, hint) in [
                            (Mode::Fly, "Fly", "WASD, Space and C. Drag looks around."),
                            (Mode::Walk, "Walk", "WASD, Space jumps, Shift runs."),
                            (
                                Mode::Cube,
                                "Cube",
                                "Cut out a cube. Drag turns, wheel zooms, WASD moves it.",
                            ),
                        ] {
                            ui.selectable_value(&mut settings.mode, mode, says)
                                .on_hover_text(format!("{hint} M switches."));
                        }
                    });
                    if settings.mode == Mode::Cube {
                        let side = |v: f64, _| length(2f64.powi(v as i32));
                        let slider = egui::Slider::new(&mut settings.cube, CUBES)
                            .custom_formatter(side)
                            .text("Side");
                        ui.add(slider);
                    }
                    ui.horizontal(|ui| {
                        land = ui.button("Go to the ground").clicked();
                        if ui.button("Reset").clicked() {
                            let usual = Settings::default();
                            (*draft, *detail) = (usual.params, usual.detail);
                            (settings.params, settings.detail) = (usual.params, usual.detail);
                            settings.forms = usual.forms;
                        }
                    });
                    ui.horizontal(|ui| {
                        let hint = "A crate, a ball or a barrel. B does it too.";
                        throw = ui.button("Throw").on_hover_text(hint).clicked();
                        let button = egui::Button::new(format!("Clear {loose}"));
                        clear = ui
                            .add_enabled(loose > 0, button)
                            .on_hover_text("Take away all that was thrown (X).")
                            .clicked();
                    });
                    let slider = egui::Slider::new(detail, MIN_DETAIL..=256.0)
                        .step_by(4.0)
                        .text("Detail");
                    let hint = "Cells split when nearer than this many times their size.";
                    if done(&ui.add(slider).on_hover_text(hint)) {
                        settings.detail = *detail;
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(tab, None, "All land");
                        for biome in Biome::ALL {
                            ui.selectable_value(tab, Some(biome), biome.name());
                        }
                    });
                    let mut changed = false;
                    if let Some(biome) = *tab {
                        ui.horizontal(|ui| {
                            let hint = "Fly to the nearest land that is mostly this biome.";
                            if ui.button("Find").on_hover_text(hint).clicked() {
                                visit = Some(biome);
                            }
                            ui.weak(if missing == Some(biome) {
                                "None found in this world."
                            } else {
                                "On top of what is set for all land."
                            });
                        });
                    }
                    egui::CollapsingHeader::new("Terrain spectrum")
                        .default_open(true)
                        .show(ui, |ui| changed |= spectrum(ui, draft, *tab));
                    if let Some(biome) = *tab {
                        for info in &TRAITS {
                            let mut value = draft.biome(biome, info.param);
                            let decimal = |v: f64, _| format!("{v:.2}");
                            let response = setting(ui, info, &mut value, decimal);
                            if response.changed() {
                                draft.set_biome(biome, info.param, value);
                            }
                            changed |= done(&response);
                        }
                    }
                    let mut settings_of = |ui: &mut egui::Ui, group: &[Info]| {
                        for info in group {
                            let (mut value, shown) = (draft[info.param], *draft);
                            let describe = |v, _| shown.describe(info.param, v);
                            let response = setting(ui, info, &mut value, describe);
                            if response.changed() {
                                draft.set(info.param, value);
                            }
                            changed |= done(&response);
                        }
                    };
                    for group in TABLE.chunk_by(|a, b| a.group == b.group) {
                        let name = group[0].group;
                        let biome = Biome::ALL.into_iter().find(|b| b.name() == name);
                        if biome != *tab {
                            continue;
                        }
                        if biome.is_some() || name.is_empty() {
                            settings_of(ui, group);
                            continue;
                        }
                        egui::CollapsingHeader::new(name)
                            .default_open(true)
                            .show(ui, |ui| settings_of(ui, group));
                    }
                    if tab.is_none() {
                        ui.collapsing("Plants grown from", |ui| plants.draw(ui, &mut settings));
                    }
                    if changed {
                        settings.params = *draft;
                    }
                });
        });
        self.egui.paint(window);
        app.set(settings);
        if let Some(what) = grow {
            app.grow(what);
        }
        if land {
            app.land();
        }
        if throw {
            app.throw();
        }
        if clear {
            app.clear();
        }
        if let Some(biome) = visit {
            self.missing = (!app.visit(biome)).then_some(biome);
        }
        if let Some(view) = view {
            testbed::show(app, view, false).expect("the pictures of the testbed are valid");
            let settings = app.settings();
            (self.draft, self.detail) = (settings.params, settings.detail);
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.egui.destroy();
    }
}

pub fn setting<P>(
    ui: &mut egui::Ui,
    info: &Info<P>,
    value: &mut f64,
    describe: impl Fn(f64, std::ops::RangeInclusive<usize>) -> String,
) -> egui::Response {
    let slider = egui::Slider::new(value, info.min..=info.max)
        .step_by(info.step)
        .custom_formatter(describe)
        .text(info.label);
    ui.add(slider).on_hover_text(info.hint)
}

/// One bar per octave of the height noise, long waves on the left: of a biome, or
/// for all land. True when the world should follow.
fn spectrum(ui: &mut egui::Ui, params: &mut Params, tab: Option<Biome>) -> bool {
    use egui::{Align2, Color32, FontId, Sense, Stroke, epaint::TextShape, pos2, vec2};
    const BARS: f32 = 110.0;
    const LABELS: f32 = 46.0;
    let size = vec2(ui.available_width().min(330.0), BARS + LABELS);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let width = rect.width() / BANDS as f32;
    let bottom = rect.top() + BARS;
    let column = |b: usize| BANDS - 1 - b;
    let at = |p: egui::Pos2| {
        let i = ((p.x - rect.left()) / width).clamp(0.0, BANDS as f32 - 1.0) as usize;
        (column(i), p.y > bottom)
    };
    let mut changed = false;
    if let Some(p) = response.interact_pointer_pos() {
        let (band, label) = at(p);
        let height = ((bottom - p.y) / BARS) as f64 * BAR_TOP;
        let from_bars = |i: &egui::InputState| i.pointer.press_origin().is_some_and(|p| !at(p).1);
        if response.clicked() && label {
            let alone = params.solo() == Some(band);
            params.set_solo((!alone).then_some(band));
        } else if response.double_clicked() {
            params.set_bar(tab, band, 1.0);
        } else if response.clicked() || (response.dragged() && ui.input(from_bars)) {
            params.set_bar(tab, band, height);
        }
        changed = response.clicked() || response.drag_stopped();
    }

    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    let (weak, strong) = (visuals.weak_text_color(), visuals.strong_text_color());
    painter.rect_filled(rect.with_max_y(bottom), 3.0, visuals.extreme_bg_color);
    let hovered = response.hover_pos().map(|p| at(p).0);
    let bands = tab.map_or(BANDS, Biome::bands);
    for band in 0..BANDS {
        let left = rect.left() + column(band) as f32 * width;
        let heard = params.solo().is_none_or(|s| s == band);
        let color = match (heard, hovered == Some(band)) {
            (false, _) => Color32::from_gray(70),
            (true, false) => Color32::from_rgb(96, 150, 220),
            (true, true) => Color32::from_rgb(140, 190, 250),
        };
        let height = (params.bar(tab, band) / BAR_TOP) as f32 * BARS;
        let bar = egui::Rect::from_min_max(
            pos2(left + 1.0, bottom - height.max(1.0)),
            pos2(left + width - 1.0, bottom),
        );
        if band < bands {
            painter.rect_filled(bar, 1.0, color);
        }
        let ink = if params.solo() == Some(band) {
            strong
        } else {
            weak
        };
        let name = length(params.wavelength(band));
        let text = painter.layout_no_wrap(name, FontId::proportional(10.0), ink);
        // Read upwards, ending below the bar.
        let place = pos2(
            left + (width - text.size().y) / 2.0,
            bottom + 4.0 + text.size().x,
        );
        painter.add(TextShape::new(place, text, ink).with_angle(-std::f32::consts::FRAC_PI_2));
    }
    // Landforms, where their width belongs, as high as they are strong.
    for form in FORMS.iter().filter(|_| tab.is_none()) {
        let info = &TABLE[form.strength as usize];
        let strength = (params[form.strength] / info.max) as f32;
        let x = rect.left() + params.place(params.width(form)).clamp(0.02, 0.98) * rect.width();
        let y = bottom - 7.0 - strength * (BARS - 14.0);
        let ink =
            Color32::from_rgb(255, 196, 96).gamma_multiply(if strength > 0.0 { 1.0 } else { 0.4 });
        painter.circle_filled(pos2(x, y), 6.5, Color32::from_black_alpha(200));
        let letter = &form.name[..1];
        painter.text(
            pos2(x, y),
            Align2::CENTER_CENTER,
            letter,
            FontId::proportional(10.0),
            ink,
        );
    }
    let middle = bottom - BARS / BAR_TOP as f32;
    painter.hline(rect.x_range(), middle, Stroke::new(1.0_f32, weak));
    painter.text(
        pos2(rect.right() - 3.0, middle),
        Align2::RIGHT_BOTTOM,
        "usual",
        FontId::proportional(9.0),
        weak,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand);

    ui.label(match hovered.or(params.solo()) {
        Some(band) => {
            let wave = params.wavelength(band);
            let alone = if params.solo() == Some(band) {
                ", alone"
            } else {
                ""
            };
            let bar = params.bar(tab, band);
            format!(
                "Waves of {} to {}: {:.2} times{alone}",
                length(wave),
                length(2.0 * wave),
                bar * bar * bar
            )
        }
        None => "Drag bars. Click a length to have it alone.".into(),
    });
    let names = FORMS.each_ref().map(|f| f.name.to_lowercase()).join(", ");
    if tab.is_none() {
        ui.weak(format!("Letters: {names}. Set below or with their biome."));
    }
    ui.horizontal(|ui| {
        let mut button = |text: &str, hint: &str| ui.button(text).on_hover_text(hint).clicked();
        let even = button(
            "Even out",
            "All bars to the middle. A double click does it for one.",
        );
        let flat = button(
            "Flat",
            if tab.is_none() {
                "All bars and landforms to zero."
            } else {
                "All bars of this biome to zero."
            },
        );
        let shift = button(
            "× 2",
            "Everything twice as large, widths and heights alike.",
        ) as i32
            - button("÷ 2", "Everything half as large, widths and heights alike.") as i32;
        if even {
            params.reset_bars(tab);
        }
        if flat {
            params.flatten(tab);
        }
        params.set(Param::Shift, params[Param::Shift] + shift as f64);
        changed |= even || flat || shift != 0;
    });
    changed
}

/// Released after a drag, or changed in another way.
pub fn done(response: &egui::Response) -> bool {
    response.drag_stopped() || (response.changed() && !response.dragged())
}

/// Run the bars with the pointer going through `path`, pressed on the way.
fn act(params: &mut Params, tab: Option<Biome>, path: &[egui::Pos2]) -> bool {
    use egui::{Event, Modifiers, PointerButton};
    let context = egui::Context::default();
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let mut frames = vec![vec![], vec![Event::PointerMoved(path[0])]];
    frames.push(vec![press(path[0], true)]);
    frames.extend(path[1..].iter().map(|p| vec![Event::PointerMoved(*p)]));
    frames.push(vec![press(path[path.len() - 1], false)]);
    let mut changed = false;
    for events in frames {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let _ = context.run(input, |context| {
            egui::Area::new("bars".into())
                .fixed_pos([0.0, 0.0])
                .constrain(false)
                .show(context, |ui| {
                    ui.set_width(330.0);
                    changed |= spectrum(ui, params, tab);
                });
        });
    }
    changed
}

/// Bars of the spectrum follow the pointer: a check for the testbed.
pub fn bars_follow_the_pointer() -> Outcome {
    // Bars are 16.5 wide and 110 high; the leftmost has the longest waves.
    let bar = |band: usize, y: f32| egui::pos2((BANDS - 1 - band) as f32 * 16.5 + 8.0, y);
    let mut params = Params::default();
    assert!(act(
        &mut params,
        None,
        &[bar(9, 60.0), bar(9, 30.0), bar(9, 0.0)]
    ));
    assert_eq!((params.bar(None, 9), params.bar(None, 8)), (BAR_TOP, 1.0));
    // To the bottom and past it, over the lengths.
    assert!(act(
        &mut params,
        None,
        &[bar(3, 60.0), bar(3, 100.0), bar(3, 130.0)]
    ));
    assert_eq!(params.bar(None, 3), 0.0);
    // A click on a length has it alone, and another ends that.
    assert!(act(&mut params, None, &[bar(9, 130.0)]));
    assert_eq!((params.solo(), params.bar(None, 9)), (Some(9), BAR_TOP));
    assert!(act(&mut params, None, &[bar(9, 130.0)]));
    assert_eq!(params.solo(), None);
    // Dragging from a length moves nothing.
    let before = params;
    act(
        &mut params,
        None,
        &[bar(5, 130.0), bar(5, 80.0), bar(5, 40.0)],
    );
    assert_eq!(params, before);
    // A biome's bars are its own.
    let taiga = Some(Biome::Taiga);
    assert!(act(&mut params, taiga, &[bar(5, 60.0), bar(5, 0.0)]));
    assert_eq!([taiga, None].map(|t| params.bar(t, 5)), [BAR_TOP, 1.0]);
    Ok("dragged, clicked and heard alone".into())
}
