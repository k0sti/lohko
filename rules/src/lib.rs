//! What the game of the home ship knows, without physics or pictures.
//!
//! [`store`] keeps things and their properties, and [`states`] the states that things are in.
//! Neither knows the game. [`tree`] is the technology tree and [`world`] where
//! its materials are, both read from files. [`power`]
//! works out which parts of the ship are connected and what they do, and [`game`] has the
//! rules: what can be asked for, and what a step of time does.

pub mod game;
pub mod power;
pub mod radio;
pub mod states;
pub mod store;
pub mod tree;
pub mod world;
