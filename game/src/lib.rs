//! A marble race for up to six on one screen, after Marble Madness.
//!
//! [`course`] is what they roll on, [`sim`] lets them roll, [`play`] has the rules, and
//! [`view`] is the camera that keeps them all in sight, and what they look like. [`synth`]
//! makes the single sounds, and [`sound`] puts together what is heard.

pub mod course;
pub mod crew;
pub mod levels;
pub mod lode;
pub mod menu;
pub mod music;
pub mod place;
pub mod play;
pub mod remote;
pub mod ship;
pub mod sim;
pub mod soil;
pub mod sound;
pub mod split;
pub mod synth;
pub mod view;
