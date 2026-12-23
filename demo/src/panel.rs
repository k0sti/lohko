//! The debug panel of the native window. The web page has its own.

use std::sync::Arc;

use atom_demo::{
    app::{App, MIN_DETAIL, Settings},
    params::{Params, TABLE},
    scene::Scene,
};
use egui_glow::EguiGlow;
use winit::{event::WindowEvent, event_loop::ActiveEventLoop, window::Window};

pub struct Panel {
    egui: EguiGlow,
    pub open: bool,
    /// Shown while a slider moves; the world follows on release.
    draft: Params,
    detail: f32,
}

impl Panel {
    /// `gl` must stand for the same context as the app's.
    pub fn new(event_loop: &ActiveEventLoop, gl: glow::Context, settings: &Settings) -> Self {
        Self {
            egui: EguiGlow::new(event_loop, Arc::new(gl), None, None, true),
            open: true,
            draft: settings.params,
            detail: settings.detail,
        }
    }

    /// Does the panel keep this event to itself?
    pub fn takes(&mut self, window: &Window, event: &WindowEvent) -> bool {
        // Hidden, it would store events and act on them when shown again.
        self.open && self.egui.on_window_event(window, event).consumed
    }

    pub fn draw(&mut self, window: &Window, app: &mut App, fps: f64) {
        if !self.open {
            return;
        }
        let mut settings = app.settings();
        let mut land = false;
        let (draft, detail) = (&mut self.draft, &mut self.detail);
        self.egui.run(window, |context| {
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
                    if settings.scene != Scene::Huge {
                        ui.label("The parameters are for the huge scene: press 4.");
                        return;
                    }
                    ui.horizontal(|ui| {
                        land = ui.button("Go to the ground").clicked();
                        if ui.button("Reset").clicked() {
                            let usual = Settings::default();
                            (*draft, *detail) = (usual.params, usual.detail);
                            (settings.params, settings.detail) = (usual.params, usual.detail);
                        }
                    });
                    let slider = egui::Slider::new(detail, MIN_DETAIL..=256.0)
                        .step_by(4.0)
                        .text("Detail");
                    let hint = "Cells split when nearer than this many times their size.";
                    if done(&ui.add(slider).on_hover_text(hint)) {
                        settings.detail = *detail;
                    }
                    for group in TABLE.chunk_by(|a, b| a.group == b.group) {
                        egui::CollapsingHeader::new(group[0].group)
                            .default_open(true)
                            .show(ui, |ui| {
                                for info in group {
                                    let mut value = draft[info.param];
                                    let slider = egui::Slider::new(&mut value, info.min..=info.max)
                                        .step_by(info.step)
                                        .max_decimals(if info.step < 1.0 { 2 } else { 0 })
                                        .text(info.label);
                                    let response = ui.add(slider).on_hover_text(info.hint);
                                    if response.changed() {
                                        draft.set(info.param, value);
                                    }
                                    if done(&response) {
                                        settings.params = *draft;
                                    }
                                }
                            });
                    }
                });
        });
        self.egui.paint(window);
        app.set(settings);
        if land {
            app.land();
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.egui.destroy();
    }
}

/// Released after a drag, or changed in another way.
fn done(response: &egui::Response) -> bool {
    response.drag_stopped() || (response.changed() && !response.dragged())
}
