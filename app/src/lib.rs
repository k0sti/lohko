//! Opens apps from folders. An app is a tree of nodes with properties. Its scripts are actors on
//! those nodes and send each other messages. Nothing here knows of any app.

mod app;
mod components;
mod files;
mod host;
mod package;
pub mod place;
mod shown;
mod tree;
mod value;
#[cfg(target_arch = "wasm32")]
mod web;

pub use app::App;
pub use files::{Fault, Files, find_kits, open_folder};
pub use package::{Action, Kind, Manifest, Package};
pub use tree::{Change, Id, Tree};
pub use value::Value;
