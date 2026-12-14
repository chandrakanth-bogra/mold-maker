//! mold-core: checks whether a model can be molded and turns it into
//! printable mold parts.
//!
//! - `repair` + `analysis`: fix the mesh, find undercuts, thin walls,
//!   trapped cavities and the best pull direction, and give a verdict.
//! - `mold`: seven mold types (block, contoured, multi-part, shell,
//!   open-face, pour box, silicone mother mold).
//! - `presets`: pourable materials and FDM/resin printers.
//!
//! All solid-geometry operations go through the `GeometryBackend` trait
//! (manifold today, in the `mold-manifold` crate).

pub mod advice;
pub mod analysis;
pub mod backend;
pub mod bvh;
pub mod error;
pub mod io;
pub mod mesh;
pub mod mold;
pub mod presets;
pub mod repair;
pub mod samples;
pub mod shapes;

pub use backend::{GeometryBackend, NullBackend, Plane};
pub use error::{MoldError, Result};
pub use mesh::{Aabb, Mesh};
