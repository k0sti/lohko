//! The editor in the window of the player.

use std::{path::PathBuf, sync::Arc};

use egui_glow::EguiGlow;
use lohko_app::{App, Gaze, Turn};
use lohko_editor::{Editor, Errand};
use lohko_services::{Building, Settings, build};
use winit::{event::WindowEvent, event_loop::ActiveEventLoop, window::Window};

pub struct Desk {
    pub editor: Editor,
    egui: EguiGlow,
    building: Option<Building>,
    /// The file that says which model to ask.
    services: Option<PathBuf>,
    /// Is it in use? If not, the app has the window, and the editor keeps what was done.
    pub open: bool,
}

impl Desk {
    /// `gl` stands for the context of the window.
    pub fn new(
        event_loop: &ActiveEventLoop,
        gl: Arc<glow::Context>,
        editor: Editor,
        services: Option<PathBuf>,
    ) -> Self {
        let egui = EguiGlow::new(event_loop, gl, None, None, true);
        Editor::set_style(&egui.egui_ctx);
        Self {
            editor,
            egui,
            building: None,
            services,
            open: true,
        }
    }

    pub fn hear(&mut self, window: &Window, event: &WindowEvent) {
        _ = self.egui.on_window_event(window, event);
    }

    /// Works on the app, before it is drawn. Gives what it can't do itself, and where it looks from.
    pub fn work(&mut self, window: &Window, app: &mut App) -> (Vec<Errand>, Gaze) {
        if let Some(answer) = self.building.as_mut().and_then(Building::take) {
            self.building = None;
            self.editor.answered(app, answer);
        }
        let editor = &mut self.editor;
        let mut errands = Vec::new();
        self.egui
            .run(window, |ctx| errands.extend(editor.show(ctx, app)));
        errands.retain(|errand| match errand {
            Errand::Ask { about, talk } => {
                let turn = |(model, text): &(bool, String)| Turn {
                    model: *model,
                    text: text.clone(),
                };
                match Settings::load(self.services.as_deref()) {
                    Ok(settings) => {
                        let talk = talk.iter().map(turn).collect();
                        self.building = Some(build(settings, about.clone(), talk));
                    }
                    Err(why) => self.editor.answered(app, Err(why)),
                }
                false
            }
            Errand::Hush => {
                self.building = None;
                false
            }
            _ => true,
        });
        (errands, self.editor.gaze())
    }

    /// Over the picture of the world.
    pub fn paint(&mut self, window: &Window) {
        self.egui.paint(window);
    }

    pub fn close(&mut self) {
        self.egui.destroy();
    }
}
