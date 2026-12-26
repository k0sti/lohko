//! The testbed's screens in the native window. The web page has its own.

use std::{
    sync::{Arc, Mutex},
    thread,
};

use egui::{Color32, RichText};
use lohko_demo::testbed::{self, Outcome, SCREENS};

type Results = Arc<Mutex<Vec<Option<Outcome>>>>;

#[derive(Default)]
pub struct Guide {
    pub open: bool,
    screen: usize,
    view: usize,
    /// The picture must be set up.
    fresh: bool,
    /// Of all checks in order, once they have been started.
    results: Results,
}

impl Guide {
    /// Open, or go `by` screens on.
    pub fn turn(&mut self, by: usize) {
        if self.open {
            self.screen = (self.screen + by) % SCREENS.len();
        }
        (self.open, self.view, self.fresh) = (true, 0, true);
    }

    /// Draw the window. Gives a picture when it should be set up.
    pub fn draw(&mut self, context: &egui::Context) -> Option<&'static str> {
        let screen = &SCREENS[self.screen];
        let (mut open, mut by) = (self.open, 0);
        egui::Window::new("Testbed (F2)")
            .open(&mut open)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
            .default_width(360.0)
            .vscroll(true)
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("<").on_hover_text("Page Up").clicked() {
                        by = SCREENS.len() - 1;
                    }
                    if ui.button(">").on_hover_text("Page Down").clicked() {
                        by = 1;
                    }
                    ui.weak(format!("{} of {}", self.screen + 1, SCREENS.len()));
                });
                ui.heading(screen.title);
                for paragraph in screen.text.lines() {
                    ui.label(paragraph);
                    ui.add_space(4.0);
                }
                if !screen.views.is_empty() {
                    ui.strong("Pictures");
                }
                for (i, (says, _)) in screen.views.iter().enumerate() {
                    if ui.selectable_label(self.view == i, *says).clicked() {
                        (self.view, self.fresh) = (i, true);
                    }
                }
                ui.add_space(6.0);
                ui.strong("What is checked");
                let first: usize = SCREENS[..self.screen].iter().map(|s| s.checks.len()).sum();
                let results = self.results.lock().unwrap();
                for (i, check) in screen.checks.iter().enumerate() {
                    let result = results.get(first + i).and_then(Option::as_ref);
                    let (mark, color, said) = match result {
                        None => ("•", ui.visuals().weak_text_color(), None),
                        Some(Ok(said)) => ("OK", Color32::from_rgb(120, 200, 120), Some(said)),
                        Some(Err(said)) => ("Failed", Color32::from_rgb(240, 110, 100), Some(said)),
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(mark).color(color));
                        ui.label(check.says);
                        if let Some(said) = said {
                            ui.weak(said);
                        }
                    });
                }
                let (all, done) = (results.len(), results.iter().flatten().count());
                drop(results);
                ui.add_space(6.0);
                if done < all {
                    ui.label(format!("{done} of {all} checks are done"));
                } else if ui.button("Run all checks").clicked() {
                    self.run();
                }
            });
        self.open = open;
        if by > 0 {
            self.turn(by);
        }
        // Some screens have nothing to show yet.
        let view = SCREENS[self.screen].views.get(self.view)?.1;
        std::mem::take(&mut self.fresh).then_some(view)
    }

    fn run(&self) {
        let count = SCREENS.iter().map(|s| s.checks.len()).sum();
        *self.results.lock().unwrap() = vec![None; count];
        let results = self.results.clone();
        thread::spawn(move || {
            testbed::run_checks(&[], |i, outcome, _| {
                results.lock().unwrap()[i] = Some(outcome);
            });
        });
    }
}
