//! The few-clicks path: model in, mold halves out.

use crate::backend::{GeometryBackend, Plane};
use crate::mold::{bbox, keys, parting, pour, vents};
use crate::{Aabb, Mesh, MoldError, Result};

#[derive(Debug, Clone, Copy)]
pub struct MoldSettings {
    /// Wall thickness around the model, in model units (mm).
    pub wall: f32,
    pub axis: Option<parting::PullAxis>,
    pub keys: keys::KeySettings,
    pub vents: vents::VentSettings,
    pub pour: pour::PourSettings,
}

impl Default for MoldSettings {
    fn default() -> Self {
        Self {
            wall: 8.0,
            axis: None,
            keys: Default::default(),
            vents: Default::default(),
            pour: Default::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MoldParts {
    pub block: Aabb,
    pub parting: Plane,
    pub halves: Vec<Mesh>,
    /// Steps that were skipped because the backend or module isn't implemented yet.
    pub skipped: Vec<String>,
}

pub fn generate_mold(
    backend: &dyn GeometryBackend,
    model: &Mesh,
    s: &MoldSettings,
) -> Result<MoldParts> {
    if model.is_empty() {
        return Err(MoldError::EmptyMesh);
    }
    let model = backend.repair(model)?;

    // 1. block
    let (block, block_mesh) = bbox::mold_block(&model, s.wall)?;

    // 2. parting
    let axis = match s.axis {
        Some(a) => a,
        None => parting::suggest_axis(&model)?,
    };
    let plane = parting::center_plane(&model, axis)?;
    let up = axis.dir();

    // 3. cavity
    let cavity = backend.subtract(&block_mesh, &model)?;

    // 7. sprue (before split so it goes through the top half)
    let mut skipped = Vec::new();
    let (a, b) = pour::sprue_segment(&model, block, up)?;
    let cavity = match backend.cylinder(a, b, s.pour.radius, 32) {
        Ok(sprue) => backend.subtract(&cavity, &sprue)?,
        Err(MoldError::NotImplemented { op, .. }) => {
            skipped.push(format!("pour hole ({op})"));
            cavity
        }
        Err(e) => return Err(e),
    };

    // 6. vents
    match vents::vent_points(&model, up, s.vents) {
        Ok(_points) => { /* TODO: cylinders to block top, subtract */ }
        Err(MoldError::NotImplemented { op, .. }) => skipped.push(format!("vents ({op})")),
        Err(e) => return Err(e),
    }

    // 4. split
    let (top, bottom) = backend.split(&cavity, plane)?;

    // 5. keys
    let _key_centers = keys::key_positions(block, plane, s.wall * 0.5, s.keys.count)?;
    skipped.push("registration keys (union/subtract not wired yet)".into());

    Ok(MoldParts { block, parting: plane, halves: vec![top, bottom], skipped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NullBackend;
    use glam::Vec3;

    #[test]
    fn null_backend_reports_missing_subtract() {
        let model = Mesh::cuboid(Aabb { min: Vec3::ZERO, max: Vec3::splat(10.0) });
        let err = generate_mold(&NullBackend, &model, &MoldSettings::default()).unwrap_err();
        assert!(matches!(err, MoldError::NotImplemented { op: "subtract", .. }));
    }
}
