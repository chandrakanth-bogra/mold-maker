//! Step 5: registration keys so the halves line up.
//!
//! Plan: hemispherical or conical pins unioned onto one half at the parting
//! plane, matching sockets subtracted from the other half with `clearance`
//! extra radius. Placed near the block corners, inside the wall margin.

use glam::Vec3;

use crate::backend::Plane;
use crate::{Aabb, Result};

#[derive(Debug, Clone, Copy)]
pub struct KeySettings {
    pub count: u32,
    pub radius: f32,
    /// Extra socket radius so printed parts still fit (FDM ~0.2 mm, resin ~0.1 mm).
    pub clearance: f32,
}

impl Default for KeySettings {
    fn default() -> Self {
        Self { count: 4, radius: 3.0, clearance: 0.2 }
    }
}

/// Key centers on the parting plane, inset from the block corners by `inset`.
///
/// Works for the axis-aligned flat planes produced by `parting::center_plane`.
pub fn key_positions(block: Aabb, plane: Plane, inset: f32, count: u32) -> Result<Vec<Vec3>> {
    let n = plane.normal.abs();
    // Two in-plane axes: whichever world axes are not the plane normal.
    let (u, v) = if n.z > 0.5 {
        (Vec3::X, Vec3::Y)
    } else if n.y > 0.5 {
        (Vec3::X, Vec3::Z)
    } else {
        (Vec3::Y, Vec3::Z)
    };
    let c = block.center();
    let c = c + plane.normal * (plane.offset - plane.normal.dot(c));
    let half = block.size() * 0.5 - Vec3::splat(inset);
    let corners = [(-1.0, -1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, 1.0)];
    Ok(corners
        .iter()
        .take(count.min(4) as usize)
        .map(|(su, sv)| c + u * (su * half.dot(u)) + v * (sv * half.dot(v)))
        .collect())
}
