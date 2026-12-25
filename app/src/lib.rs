//! Opens apps from folders. An app is a tree of nodes with properties. Its scripts are actors on
//! those nodes and send each other messages. Nothing here knows of any app.

mod acts;
mod app;
mod blocks;
mod cells;
mod clips;
mod components;
mod edit;
mod files;
mod flat;
mod follow;
mod grid;
mod host;
mod input;
mod lights;
mod models;
mod package;
mod physics;
mod picture;
pub mod place;
mod screen;
mod seams;
mod session;
mod shown;
mod solids;
mod sounds;
mod style;
mod together;
mod tree;
mod value;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(not(target_arch = "wasm32"))]
mod wire;

pub use acts::Act;
pub use app::App;
pub use files::{Fault, Files, find_kits, open_files, open_folder, write_save};
pub use input::{AXES, BUTTONS, Seats};
pub use models::Made;
pub use package::{Action, Kind, Manifest, Package};
pub use picture::{Look, Picture, Thing};
pub use screen::{Clip, Key, Point, Screen};
pub use session::{Session, Shot};
pub use sounds::Hearing;
pub use together::{Guest, Host};
pub use tree::{Change, Id, Tree};
pub use value::Value;
#[cfg(not(target_arch = "wasm32"))]
pub use wire::{Door, Line, read_link, secret};
