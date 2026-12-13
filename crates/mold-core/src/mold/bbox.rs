//! Step 1: size the mold block around the model.

use crate::{Aabb, Mesh, MoldError, Result};

/// The outer block: model bounds grown by `wall` on every side.
pub fn mold_block(model: &Mesh, wall: f32) -> Result<(Aabb, Mesh)> {
    let bounds = model.aabb().ok_or(MoldError::EmptyMesh)?;
    let block = bounds.expanded(wall);
    Ok((block, Mesh::cuboid(block)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn block_adds_wall_on_every_side() {
        let model = Mesh::cuboid(Aabb { min: Vec3::ZERO, max: Vec3::splat(10.0) });
        let (b, _) = mold_block(&model, 5.0).unwrap();
        assert_eq!(b.min, Vec3::splat(-5.0));
        assert_eq!(b.max, Vec3::splat(15.0));
    }
}
