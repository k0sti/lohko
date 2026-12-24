//! What a loose body is to the simulation.

use holodeck_sim::rapier3d::{
    math::{Matrix, Pose, Vector},
    prelude::*,
};

/// A part without hollows, in metres from the middle of the body.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// Low and high corners.
    Box([f32; 3], [f32; 3]),
    /// Around the middle, with this radius.
    Ball(f32),
    /// All that is between these points.
    Hull(Vec<[f32; 3]>),
}

/// How heavy a body is, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weight {
    /// In kilograms.
    pub mass: f32,
    /// From the middle of the body, in metres.
    pub centre: [f32; 3],
    /// Around that centre, in kg m²: how hard it is to turn.
    pub inertia: [[f32; 3]; 3],
}

/// The pieces of a body, ready to be thrown many times.
pub struct Shape {
    shape: SharedShape,
    weight: Weight,
    reach: f32,
}

impl Shape {
    /// None if there is nothing in it.
    pub fn new(pieces: &[Piece], weight: Weight) -> Option<Self> {
        let mut reach = 0.0f32;
        let mut parts = Vec::with_capacity(pieces.len());
        for piece in pieces {
            let mut far = |p: [f32; 3]| reach = reach.max(Vector::from_array(p).length());
            parts.push(match piece {
                Piece::Box(low, high) => {
                    far([0, 1, 2].map(|a| low[a].abs().max(high[a].abs())));
                    let [low, high] = [low, high].map(|p| Vector::from_array(*p));
                    let half = (high - low) / 2.0;
                    let middle = Pose::from_translation((low + high) / 2.0);
                    (middle, SharedShape::cuboid(half.x, half.y, half.z))
                }
                Piece::Ball(radius) => {
                    far([*radius, 0.0, 0.0]);
                    (Pose::IDENTITY, SharedShape::ball(*radius))
                }
                Piece::Hull(points) => {
                    points.iter().for_each(|p| far(*p));
                    let points: Vec<_> = points.iter().map(|p| Vector::from_array(*p)).collect();
                    (Pose::IDENTITY, SharedShape::convex_hull(&points)?)
                }
            });
        }
        let shape = match parts.len() {
            0 => return None,
            1 if parts[0].0 == Pose::IDENTITY => parts.remove(0).1,
            _ => SharedShape::compound(parts),
        };
        (weight.mass > 0.0).then_some(Self {
            shape,
            weight,
            reach,
        })
    }

    pub fn weight(&self) -> &Weight {
        &self.weight
    }

    /// Its farthest point from the middle.
    pub fn reach(&self) -> f32 {
        self.reach
    }

    pub(crate) fn collider(&self) -> ColliderBuilder {
        let Weight {
            mass,
            centre,
            inertia,
        } = self.weight;
        let mass = MassProperties::with_inertia_matrix(
            Vector::from_array(centre),
            mass,
            Matrix::from_cols_array_2d(&inertia),
        );
        ColliderBuilder::new(self.shape.clone()).mass_properties(mass)
    }
}
