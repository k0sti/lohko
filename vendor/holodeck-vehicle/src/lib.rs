//! Cars from Holodeck: tyres that slip, springs, engine, clutch, gears, brakes and steering. The
//! files that are not `world` or this one are copies: see PROVENANCE.md.

// The copies ask for `holodeck_sim`, whose part is played by `world` here.
extern crate self as holodeck_sim;

pub use rapier3d;

pub mod drivetrain;
pub mod input;
pub mod m;
pub mod params;
pub mod path;
pub mod tire;
pub mod vehicle;
mod world;

pub use drivetrain::DriveMode;
pub use input::RawInput;
pub use params::CarParams;
pub use vehicle::{CarTelemetry, Vehicle};
pub use world::{BodyState, EntityId, StateHasher, WorldApi};
