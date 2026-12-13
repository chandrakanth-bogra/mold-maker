//! Step 7: pour hole (sprue) and funnel.

use glam::Vec3;

use crate::{Aabb, Mesh, MoldError, Result};

#[derive(Debug, Clone, Copy)]
pub struct PourSettings {
    pub radius: f32,
    pub funnel_radius: f32,
}

impl Default for PourSettings {
    fn default() -> Self {
        Self { radius: 3.0, funnel_radius: 8.0 }
    }
}

/// Where the sprue enters the model: the model's highest point along `up`.
pub fn pour_entry(model: &Mesh, up: Vec3) -> Result<Vec3> {
    model
        .positions
        .iter()
        .copied()
        .max_by(|a, b| a.dot(up).total_cmp(&b.dot(up)))
        .ok_or(MoldError::EmptyMesh)
}

/// Segment for the sprue: from the entry point straight up to the block surface.
pub fn sprue_segment(model: &Mesh, block: Aabb, up: Vec3) -> Result<(Vec3, Vec3)> {
    let entry = pour_entry(model, up)?;
    let top = block.max.dot(up).max(block.min.dot(up));
    let exit = entry + up * (top - entry.dot(up));
    Ok((entry, exit))
}
