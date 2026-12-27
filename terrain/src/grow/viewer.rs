//! Shows a form while it grows, without holding up whoever draws it. Growing, making cells
//! and the mesh of them is all done on a thread, or on the web a little in each frame. Until
//! that is done, the last picture stays.

use glam::Vec3;
use lohko_render::{
    contour,
    mesh::{Mesh, View},
};

use super::{
    DEEPEST, PALETTE,
    local::{Local, Pace},
    recipe::Recipe,
};
use crate::now_ms;

/// From where a form is looked at, and how it should look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub eye: Vec3,
    /// As in [`Local::aim`].
    pub detail: f32,
    pub depth: u8,
    pub smooth: f32,
    pub tint_lod: bool,
    pub outlines: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// A picture from here. Each gives one, unless another is asked for before it is begun.
    Aim(Aim),
    /// One step of growth.
    Step,
    /// Step after step, from the start if it is grown.
    Run,
    Pause,
    /// All steps at once.
    Finish,
    /// Back to a single cell.
    Reset,
}

pub struct Picture {
    pub mesh: Mesh,
    pub eye: Vec3,
    /// Of the octree, and its bytes.
    pub nodes: (usize, usize),
    /// What the mesh took.
    pub mesh_ms: f64,
}

/// Does what is asked, a little at a time.
struct Engine {
    local: Local,
    /// The picture that is being made. It is finished before the next, or one who never
    /// stands still would never see any.
    aim: Option<Aim>,
    next: Option<Aim>,
    /// `aim` has no picture yet.
    due: bool,
}

impl Engine {
    fn new(recipe: Recipe) -> Self {
        Self {
            local: Local::new(recipe),
            aim: None,
            next: None,
            due: false,
        }
    }

    fn ask(&mut self, ask: Ask) {
        let local = &mut self.local;
        match ask {
            Ask::Aim(aim) => self.next = Some(aim),
            Ask::Step => local.step(),
            Ask::Run => {
                if local.grown() {
                    local.reset();
                }
                local.pace = Pace::Steady;
            }
            Ask::Pause => local.pace = Pace::Paused,
            Ask::Finish => local.pace = Pace::Fast,
            Ask::Reset => local.reset(),
        }
    }

    /// Nothing is left to do until somebody asks.
    fn idle(&self) -> bool {
        let done = !self.due && self.local.complete() && self.local.pace == Pace::Paused;
        self.next.is_none() && (self.aim.is_none() || done)
    }

    fn work(&mut self, budget_ms: f64) -> Option<Picture> {
        if !self.due
            && let Some(aim) = self.next.take()
        {
            self.local
                .aim(aim.eye, aim.detail, aim.depth, aim.smooth > 0.0);
            (self.aim, self.due) = (Some(aim), true);
        }
        let aim = self.aim?;
        let changed = self.local.work(budget_ms);
        if !(changed || self.due && self.local.complete()) {
            return None;
        }
        self.due = false;
        let start = now_ms();
        let (tree, root) = self.local.tree();
        let view = View {
            palette: &PALETTE,
            eye: aim.eye,
            // It has only the cells that should be drawn.
            max_lod: DEEPEST,
            detail: 0.0,
            tint_lod: aim.tint_lod,
            outlines: aim.outlines,
            smooth: aim.smooth,
        };
        Some(Picture {
            mesh: contour::build(tree, root, &view),
            eye: aim.eye,
            nodes: (tree.len(), tree.bytes()),
            mesh_ms: now_ms() - start,
        })
    }
}

#[cfg(target_arch = "wasm32")]
pub struct Viewer(Engine);

#[cfg(target_arch = "wasm32")]
impl Viewer {
    pub fn new(recipe: Recipe) -> Self {
        Self(Engine::new(recipe))
    }

    pub fn ask(&mut self, ask: Ask) {
        self.0.ask(ask);
    }

    /// Go on for about `budget_ms`. Gives a picture when there is a new one.
    pub fn work(&mut self, budget_ms: f64) -> Option<Picture> {
        let mut picture = self.0.work(budget_ms);
        while budget_ms.is_infinite() && !self.0.idle() {
            picture = self.0.work(budget_ms).or(picture);
        }
        picture
    }

    pub fn pace(&self) -> Pace {
        self.0.local.pace
    }

    pub fn status(&self) -> String {
        self.0.local.status()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use threaded::Viewer;

#[cfg(not(target_arch = "wasm32"))]
mod threaded {
    use std::{
        sync::mpsc::{self, Receiver, Sender, TryRecvError},
        thread,
        time::Duration,
    };

    use super::*;

    /// How long the thread works before it looks for what is asked.
    const TURN_MS: f64 = 8.0;
    /// How often it tells how far it is.
    const NEWS_MS: f64 = 100.0;

    enum Message {
        Ask(Ask),
        /// Somebody waits: do not show steps one by one.
        Hurry,
    }

    struct News {
        /// Messages that it has heard.
        heard: u64,
        idle: bool,
        pace: Pace,
        status: String,
        picture: Option<Picture>,
    }

    pub struct Viewer {
        messages: Sender<Message>,
        news: Receiver<News>,
        sent: u64,
        pace: Pace,
        status: String,
    }

    impl Viewer {
        pub fn new(recipe: Recipe) -> Self {
            let (messages, asked) = mpsc::channel();
            let (tell, news) = mpsc::channel();
            thread::spawn(move || run(Engine::new(recipe), &asked, &tell));
            Self {
                messages,
                news,
                sent: 0,
                pace: Pace::Fast,
                status: recipe.text(),
            }
        }

        fn send(&mut self, message: Message) {
            self.sent += 1;
            self.messages
                .send(message)
                .expect("the thread that grows forms has stopped");
        }

        pub fn ask(&mut self, ask: Ask) {
            self.send(Message::Ask(ask));
            // As it will be, until the thread tells.
            self.pace = match ask {
                Ask::Aim(_) => self.pace,
                Ask::Run => Pace::Steady,
                Ask::Finish => Pace::Fast,
                Ask::Step | Ask::Pause | Ask::Reset => Pace::Paused,
            };
        }

        /// Gives a picture when there is a new one. Waits for all that was asked if there
        /// is no end to the budget, and otherwise never.
        pub fn work(&mut self, budget_ms: f64) -> Option<Picture> {
            let mut picture = None;
            if budget_ms.is_infinite() {
                self.send(Message::Hurry);
                loop {
                    let news = self.news.recv();
                    let news = news.expect("the thread that grows forms has stopped");
                    let done = news.idle && news.heard == self.sent;
                    picture = self.hear(news).or(picture);
                    if done {
                        return picture;
                    }
                }
            }
            loop {
                match self.news.try_recv() {
                    Ok(news) => picture = self.hear(news).or(picture),
                    Err(TryRecvError::Empty) => return picture,
                    Err(TryRecvError::Disconnected) => {
                        panic!("the thread that grows forms has stopped")
                    }
                }
            }
        }

        fn hear(&mut self, news: News) -> Option<Picture> {
            if news.heard == self.sent {
                self.pace = news.pace;
            }
            self.status = news.status;
            news.picture
        }

        pub fn pace(&self) -> Pace {
            self.pace
        }

        pub fn status(&self) -> String {
            self.status.clone()
        }
    }

    /// Until nobody listens any more.
    fn run(mut engine: Engine, asked: &Receiver<Message>, tell: &Sender<News>) {
        let (mut heard, mut hurry) = (0, false);
        let mut told = now_ms();
        loop {
            let mut fresh = false;
            loop {
                // Sleeps when there is nothing to do.
                let message = if engine.idle() && !fresh {
                    asked.recv().map_err(|_| TryRecvError::Disconnected)
                } else {
                    asked.try_recv()
                };
                match message {
                    Ok(Message::Ask(ask)) => engine.ask(ask),
                    Ok(Message::Hurry) => hurry = true,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
                (heard, fresh) = (heard + 1, true);
            }
            let start = now_ms();
            let picture = engine.work(if hurry { f64::INFINITY } else { TURN_MS });
            let idle = engine.idle();
            hurry &= !idle;
            // Between two steps that are shown for a moment.
            let waits = !idle && picture.is_none() && now_ms() - start < 1.0;
            if idle || picture.is_some() || now_ms() - told > NEWS_MS {
                told = now_ms();
                let news = News {
                    heard,
                    idle,
                    pace: engine.local.pace,
                    status: engine.local.status(),
                    picture,
                };
                if tell.send(news).is_err() {
                    return;
                }
            }
            if waits {
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
