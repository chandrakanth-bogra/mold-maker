//! Geometry kernel abstraction.
//!
//! The mold pipeline only talks to `GeometryBackend`. Planned implementations:
//! - `ScultaBackend`   : wraps Sculta (vendor/sculta, GPL-3.0-or-later, pure Rust, MCP-ready)
//! - `ManifoldBackend`: wraps manifold-csg (Apache-2.0 Manifold kernel via C++ bindings)
//!
//! Neither is wired in yet; the choice is still open (see README "Geometry backend").
//! `NullBackend` lets the app and pipeline run end to end today and reports which
//! operation is missing.

use glam::Vec3;

use crate::{Mesh, MoldError, Result};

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

pub trait GeometryBackend: Send + Sync {
    /// Short name for logs and error messages.
    fn name(&self) -> &'static str;

    /// `a - b` as a closed, manifold solid.
    fn subtract(&self, a: &Mesh, b: &Mesh) -> Result<Mesh>;

    /// `a ∪ b`.
    fn union(&self, a: &Mesh, b: &Mesh) -> Result<Mesh>;

    /// Cut a solid by a plane, returning (front side, back side), both capped/closed.
    fn split(&self, solid: &Mesh, plane: Plane) -> Result<(Mesh, Mesh)>;

    /// Closed cylinder from `a` to `b` (used for pins, vents, sprues).
    fn cylinder(&self, a: Vec3, b: Vec3, radius: f32, segments: u32) -> Result<Mesh>;

    /// Optional: make the mesh watertight before booleans. Default is a no-op.
    fn repair(&self, mesh: &Mesh) -> Result<Mesh> {
        Ok(mesh.clone())
    }
}

/// Placeholder backend: every boolean reports `NotImplemented`.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullBackend;

impl NullBackend {
    fn missing<T>(op: &'static str) -> Result<T> {
        Err(MoldError::NotImplemented { backend: "null", op })
    }
}

impl GeometryBackend for NullBackend {
    fn name(&self) -> &'static str {
        "null"
    }
    fn subtract(&self, _a: &Mesh, _b: &Mesh) -> Result<Mesh> {
        Self::missing("subtract")
    }
    fn union(&self, _a: &Mesh, _b: &Mesh) -> Result<Mesh> {
        Self::missing("union")
    }
    fn split(&self, _solid: &Mesh, _plane: Plane) -> Result<(Mesh, Mesh)> {
        Self::missing("split")
    }
    fn cylinder(&self, _a: Vec3, _b: Vec3, _radius: f32, _segments: u32) -> Result<Mesh> {
        Self::missing("cylinder")
    }
}
