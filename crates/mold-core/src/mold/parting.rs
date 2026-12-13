//! Step 2: choose the parting plane (where the two halves meet).
//!
//! Today: a flat plane through the model's center, perpendicular to the chosen
//! pull axis. Planned: score candidate pull directions by undercut area
//! (faces whose normal points against the pull), like moldgen/MoldForge do,
//! then support contoured parting surfaces.

use glam::Vec3;

use crate::backend::Plane;
use crate::{Mesh, MoldError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PullAxis {
    X,
    Y,
    #[default]
    Z,
}

impl PullAxis {
    pub fn dir(self) -> Vec3 {
        match self {
            PullAxis::X => Vec3::X,
            PullAxis::Y => Vec3::Y,
            PullAxis::Z => Vec3::Z,
        }
    }
}

/// Flat parting plane through the model center along `axis`.
pub fn center_plane(model: &Mesh, axis: PullAxis) -> Result<Plane> {
    let b = model.aabb().ok_or(MoldError::EmptyMesh)?;
    Ok(Plane::through(b.center(), axis.dir()))
}

/// Fraction of surface area (0..1) that would lock in the mold when pulled
/// both ways along `axis` from `plane`. Lower is better.
///
/// TODO: implement. Sketch: for each triangle, find which half it lies in
/// (sign of plane distance at its centroid); it is an undercut if its normal
/// faces toward the parting plane, i.e. `n · pull_dir < 0` for that half and
/// the triangle is shadowed by geometry further out along the pull direction
/// (ray cast against a BVH).
pub fn undercut_fraction(_model: &Mesh, _plane: Plane) -> Result<f32> {
    Err(MoldError::NotImplemented { backend: "mold-core", op: "undercut_fraction" })
}

/// Pick the axis with the least undercut. Falls back to Z until
/// `undercut_fraction` exists.
pub fn suggest_axis(model: &Mesh) -> Result<PullAxis> {
    let mut best: Option<(PullAxis, f32)> = None;
    for axis in [PullAxis::X, PullAxis::Y, PullAxis::Z] {
        let plane = center_plane(model, axis)?;
        match undercut_fraction(model, plane) {
            Ok(f) if best.is_none_or(|(_, b)| f < b) => best = Some((axis, f)),
            Ok(_) => {}
            Err(MoldError::NotImplemented { .. }) => return Ok(PullAxis::Z),
            Err(e) => return Err(e),
        }
    }
    Ok(best.map(|(a, _)| a).unwrap_or_default())
}
