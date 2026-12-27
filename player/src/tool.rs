//! What another program can lay over the window of an app, such as an editor of its world.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use lohko_app::{App, Gaze};
use winit::{event::WindowEvent, event_loop::ActiveEventLoop, window::Window};

/// What there is when a tool is opened for the first time.
pub struct Start<'a> {
    pub event_loop: &'a ActiveEventLoop,
    /// Stands for the context of the window.
    pub gl: Arc<glow::Context>,
    pub app: &'a App,
    /// The save that this world came from, or goes to.
    pub save: Option<&'a Path>,
    /// The file for `lohko-services`, if it isn't the usual one.
    pub services: Option<&'a Path>,
}

/// What a tool can't do itself.
pub enum Wish {
    Save(PathBuf),
    /// Another world of the same app, or a new one.
    Open(Option<PathBuf>),
    /// Back to the app.
    Leave,
    Quit,
}

/// The program begins in it, and F4 goes between it and the app. While it is open, it gets what
/// happens in the window instead of the app, whose world stands still.
pub trait Tool {
    /// The first lines of the help of the program.
    fn help(&self) -> &str;

    fn start(&mut self, start: Start);

    fn hear(&mut self, window: &Window, event: &WindowEvent);

    /// The window holds the mouse, and it went so far, in points.
    fn motion(&mut self, x: f64, y: f64);

    /// Works on the app, before it is drawn. Also tells where it is looked at from.
    fn work(&mut self, window: &Window, app: &mut App) -> (Vec<Wish>, Gaze);

    /// Over the picture of the app.
    fn paint(&mut self, window: &Window);

    /// Does the world go on meanwhile?
    fn plays(&self) -> bool;

    /// Should the window hold the mouse?
    fn holds_mouse(&self) -> bool;

    /// A world was saved there, or that has failed.
    fn saved(&mut self, done: Result<PathBuf, String>);

    /// It is another world now, from a file or a new one.
    fn opened(&mut self, app: &App, file: Option<PathBuf>);

    /// What was wished for didn't work.
    fn failed(&mut self, why: &str);

    /// Has anything changed that is not saved?
    fn changed(&self) -> bool;

    /// Someone wants to close the window. If it can't be closed at once, the tool asks them.
    fn may_quit(&mut self) -> bool;

    /// The window goes away.
    fn close(&mut self);
}
