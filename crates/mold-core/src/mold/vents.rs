//! Step 6: air vents.
//!
//! Plan: find local maxima of the model along the pour direction (where air
//! gets trapped) and run thin cylinders from each to the top of the block.

use glam::Vec3;

use crate::{Mesh, MoldError, Result};

#[derive(Debug, Clone, Copy)]
pub struct VentSettings {
    pub radius: f32,
    pub max_vents: u32,
}

impl Default for VentSettings {
    fn default() -> Self {
        Self { radius: 1.0, max_vents: 4 }
    }
}

/// Points on the model where trapped air should be vented.
/// TODO: implement (vertices that are higher than all their neighbors along `up`).
pub fn vent_points(_model: &Mesh, _up: Vec3, _settings: VentSettings) -> Result<Vec<Vec3>> {
    Err(MoldError::NotImplemented { backend: "mold-core", op: "vent_points" })
}
