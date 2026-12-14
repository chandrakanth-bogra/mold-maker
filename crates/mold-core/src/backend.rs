//! Geometry kernel abstraction.
//!
//! The mold pipeline only talks to `GeometryBackend`. The real implementation is
//! `ManifoldBackend` in the `mold-manifold` crate (Apache-2.0 manifold kernel).
//! `NullBackend` lets tests run without a kernel and reports what is missing.

use glam::Vec3;

use crate::{Aabb, Mesh, MoldError, Result};

/// A plane `normal · p = offset`. `normal` should be unit length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub offset: f32,
}

impl Plane {
    pub fn through(point: Vec3, normal: Vec3) -> Plane {
        let normal = normal.normalize_or_zero();
        Plane { normal, offset: normal.dot(point) }
    }
}

/// Signed distance style field: positive inside the solid.
pub type Field<'a> = &'a (dyn Fn(Vec3) -> f32 + Sync);

pub trait GeometryBackend: Send + Sync {
    /// Short name for logs and error messages.
    fn name(&self) -> &'static str;

    fn union(&self, a: &Mesh, b: &Mesh) -> Result<Mesh>;
    /// `a - b`.
    fn subtract(&self, a: &Mesh, b: &Mesh) -> Result<Mesh>;
    fn intersect(&self, a: &Mesh, b: &Mesh) -> Result<Mesh>;

    /// Union of many solids at once (faster than folding pairwise).
    fn union_all(&self, parts: &[Mesh]) -> Result<Mesh> {
        let mut it = parts.iter();
        let Some(first) = it.next() else { return Ok(Mesh::default()) };
        it.try_fold(first.clone(), |acc, m| self.union(&acc, m))
    }

    /// `a` minus every cutter.
    fn subtract_all(&self, a: &Mesh, cutters: &[Mesh]) -> Result<Mesh> {
        if cutters.is_empty() {
            return Ok(a.clone());
        }
        let c = self.union_all(cutters)?;
        self.subtract(a, &c)
    }

    /// Cut a solid by a plane: (side the normal points to, other side), both closed.
    fn split(&self, solid: &Mesh, plane: Plane) -> Result<(Mesh, Mesh)>;

    /// Convex hull of points.
    fn hull(&self, points: &[Vec3]) -> Result<Mesh>;

    /// Mesh the region where `f > 0` inside `bounds`, with cells about `edge` long.
    fn level_set(&self, f: Field, bounds: Aabb, edge: f32) -> Result<Mesh>;

    /// Split a solid into its disconnected pieces.
    fn components(&self, m: &Mesh) -> Result<Vec<Mesh>>;

    /// Is the mesh valid input (closed, manifold)? Returns the reason if not.
    fn validate(&self, _m: &Mesh) -> Result<()> {
        Ok(())
    }
}

/// Placeholder backend: every operation reports `NotImplemented`.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullBackend;

fn missing<T>(op: &'static str) -> Result<T> {
    Err(MoldError::NotImplemented { backend: "null", op })
}

impl GeometryBackend for NullBackend {
    fn name(&self) -> &'static str {
        "null"
    }
    fn union(&self, _: &Mesh, _: &Mesh) -> Result<Mesh> {
        missing("union")
    }
    fn subtract(&self, _: &Mesh, _: &Mesh) -> Result<Mesh> {
        missing("subtract")
    }
    fn intersect(&self, _: &Mesh, _: &Mesh) -> Result<Mesh> {
        missing("intersect")
    }
    fn split(&self, _: &Mesh, _: Plane) -> Result<(Mesh, Mesh)> {
        missing("split")
    }
    fn hull(&self, _: &[Vec3]) -> Result<Mesh> {
        missing("hull")
    }
    fn level_set(&self, _: Field, _: Aabb, _: f32) -> Result<Mesh> {
        missing("level_set")
    }
    fn components(&self, _: &Mesh) -> Result<Vec<Mesh>> {
        missing("components")
    }
}
