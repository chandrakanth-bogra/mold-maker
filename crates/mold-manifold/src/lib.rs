//! `GeometryBackend` on the manifold kernel (manifold-csg crate, Apache-2.0).

use glam::Vec3;
use manifold_csg::Manifold;
use mold_core::backend::{Field, GeometryBackend, Plane};
use mold_core::{Aabb, Mesh, MoldError, Result};

#[derive(Debug, Default, Clone, Copy)]
pub struct ManifoldBackend;

pub fn to_manifold(m: &Mesh) -> Result<Manifold> {
    if m.triangles.is_empty() {
        return Ok(Manifold::empty());
    }
    let verts: Vec<f64> = m.positions.iter().flat_map(|p| [p.x as f64, p.y as f64, p.z as f64]).collect();
    let tris: Vec<u64> = m.triangles.iter().flat_map(|t| t.map(|i| i as u64)).collect();
    Manifold::from_mesh_f64(&verts, 3, &tris).map_err(|e| MoldError::Geometry(format!("not a closed solid: {e}")))
}

pub fn from_manifold(m: &Manifold) -> Mesh {
    let (verts, nprop, tris) = m.to_mesh_f64();
    let positions = verts
        .chunks(nprop.max(3))
        .map(|c| Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32))
        .collect();
    let triangles = tris.chunks(3).map(|t| [t[0] as u32, t[1] as u32, t[2] as u32]).collect();
    Mesh { positions, triangles }
}

fn check(m: Manifold, op: &str) -> Result<Manifold> {
    m.status().map_err(|e| MoldError::Geometry(format!("{op}: {e}")))?;
    Ok(m)
}

impl GeometryBackend for ManifoldBackend {
    fn name(&self) -> &'static str {
        "manifold"
    }

    fn union(&self, a: &Mesh, b: &Mesh) -> Result<Mesh> {
        let r = check(to_manifold(a)?.union(&to_manifold(b)?), "union")?;
        Ok(from_manifold(&r))
    }

    fn subtract(&self, a: &Mesh, b: &Mesh) -> Result<Mesh> {
        let r = check(to_manifold(a)?.difference(&to_manifold(b)?), "subtract")?;
        Ok(from_manifold(&r))
    }

    fn intersect(&self, a: &Mesh, b: &Mesh) -> Result<Mesh> {
        let r = check(to_manifold(a)?.intersection(&to_manifold(b)?), "intersect")?;
        Ok(from_manifold(&r))
    }

    fn union_all(&self, parts: &[Mesh]) -> Result<Mesh> {
        if parts.is_empty() {
            return Ok(Mesh::default());
        }
        let ms = parts.iter().map(to_manifold).collect::<Result<Vec<_>>>()?;
        Ok(from_manifold(&check(Manifold::batch_union(&ms), "union")?))
    }

    fn subtract_all(&self, a: &Mesh, cutters: &[Mesh]) -> Result<Mesh> {
        let mut ms = vec![to_manifold(a)?];
        for c in cutters {
            ms.push(to_manifold(c)?);
        }
        Ok(from_manifold(&check(Manifold::batch_difference(&ms), "subtract")?))
    }

    fn split(&self, solid: &Mesh, plane: Plane) -> Result<(Mesh, Mesh)> {
        let n = plane.normal;
        let (a, b) = to_manifold(solid)?.split_by_plane([n.x as f64, n.y as f64, n.z as f64], plane.offset as f64);
        Ok((from_manifold(&check(a, "split")?), from_manifold(&check(b, "split")?)))
    }

    fn hull(&self, points: &[Vec3]) -> Result<Mesh> {
        let pts: Vec<[f64; 3]> = points.iter().map(|p| [p.x as f64, p.y as f64, p.z as f64]).collect();
        Ok(from_manifold(&check(Manifold::hull_pts(&pts), "hull")?))
    }

    fn level_set(&self, f: Field, b: Aabb, edge: f32) -> Result<Mesh> {
        let g = |x: f64, y: f64, z: f64| f(Vec3::new(x as f32, y as f32, z as f32)) as f64;
        let m = Manifold::from_sdf(
            g,
            ([b.min.x as f64, b.min.y as f64, b.min.z as f64], [b.max.x as f64, b.max.y as f64, b.max.z as f64]),
            edge as f64,
            0.0,
            (edge * 0.05) as f64,
        );
        // marching cubes leaves many tiny triangles; merge them within a
        // tenth of a cell so the booleans after this stay quick
        let m = check(m, "level set")?.simplify((edge * 0.1) as f64);
        Ok(from_manifold(&m))
    }

    fn components(&self, m: &Mesh) -> Result<Vec<Mesh>> {
        Ok(to_manifold(m)?.decompose().iter().map(from_manifold).collect())
    }

    fn validate(&self, m: &Mesh) -> Result<()> {
        to_manifold(m).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mold_core::shapes;

    #[test]
    fn subtract_and_split_a_sphere_from_a_box() {
        let b = ManifoldBackend;
        let block = Mesh::cuboid(Aabb { min: Vec3::splat(-20.0), max: Vec3::splat(20.0) });
        let ball = shapes::sphere(Vec3::ZERO, 10.0, 48);
        let cavity = b.subtract(&block, &ball).unwrap();
        let v = cavity.signed_volume();
        assert!((v - (64000.0 - ball.signed_volume())).abs() < 50.0, "{v}");
        let (top, bottom) = b.split(&cavity, Plane::through(Vec3::ZERO, Vec3::Z)).unwrap();
        assert!(top.aabb().unwrap().min.z >= -1e-3);
        assert!(bottom.aabb().unwrap().max.z <= 1e-3);
        assert!((top.signed_volume() - bottom.signed_volume()).abs() < 50.0);
    }

    #[test]
    fn level_set_sphere() {
        let b = ManifoldBackend;
        let f = |p: Vec3| 10.0 - p.length();
        let m = b.level_set(&f, Aabb { min: Vec3::splat(-12.0), max: Vec3::splat(12.0) }, 1.0).unwrap();
        let v = m.signed_volume();
        assert!((v - 4188.8).abs() / 4188.8 < 0.05, "{v}");
    }
}
