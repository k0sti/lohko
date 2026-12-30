//! Opens apps from folders. An app is a tree of nodes with properties. Its scripts are actors on
//! those nodes and send each other messages. Nothing here knows of any app.

mod acts;
mod ahead;
mod app;
mod bends;
mod blocks;
mod cameras;
mod cars;
mod cells;
#[cfg(target_arch = "wasm32")]
mod chunks;
mod clips;
mod components;
mod details;
#[cfg(not(target_arch = "wasm32"))]
mod docs;
mod edit;
mod editing;
mod edits;
mod files;
mod flat;
mod follow;
mod grid;
mod host;
mod input;
mod kept;
mod land;
mod lights;
mod models;
mod outlines;
mod outside;
mod package;
mod palette;
mod paths;
mod physics;
mod picture;
pub mod place;
mod play;
mod quick;
#[cfg(not(target_arch = "wasm32"))]
mod room;
mod screen;
mod seams;
#[cfg(not(target_arch = "wasm32"))]
mod serve;
mod session;
mod shown;
mod smooth;
mod solids;
mod sounds;
mod space;
mod style;
mod talk;
mod together;
mod tree;
#[cfg(not(target_arch = "wasm32"))]
mod trees;
mod value;
mod weather;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(not(target_arch = "wasm32"))]
mod wire;

pub use acts::{Act, How};
pub use app::App;
#[cfg(not(target_arch = "wasm32"))]
pub use docs::Docs;
pub use editing::{Brick, Gaze, Kept, Layer, Met, Past, Swatch, Taken};
pub use edits::{
    Block, Done, Edit, MOST_EDIT_BRICKS, MOST_EDIT_CUBES, MOST_EDIT_THINGS, Planted, cubes,
};
pub use files::{Fault, Files, find_kits, open_files, open_folder, write_copied, write_save};
pub use input::{AXES, BUTTONS, Order, Seats};
pub use kept::Copied;
pub use land::Draft;
pub use models::Made;
pub use outside::{Answer, MOST_TEXT, Wish, version_of};
pub use package::{Action, Kind, Manifest, Package};
pub use picture::{Along, Look, Picture, Thing};
pub use play::{Played, play};
#[cfg(not(target_arch = "wasm32"))]
pub use room::{Asked, Asking, ask_room};
pub use screen::{Clip, Key, Panel, Point, Screen};
#[cfg(not(target_arch = "wasm32"))]
pub use serve::Serve;
pub use session::{Errand, Here, Session, Shot};
pub use smooth::{Measures, Tuning};
pub use sounds::Hearing;
pub use talk::{Sends, Turn};
pub use together::{Guest, Host};
pub use tree::{Change, Id, Tree};
#[cfg(not(target_arch = "wasm32"))]
pub use trees::Trees;
pub use value::Value;
#[cfg(not(target_arch = "wasm32"))]
pub use wire::{Door, Line, Talk, read_link, secret};
