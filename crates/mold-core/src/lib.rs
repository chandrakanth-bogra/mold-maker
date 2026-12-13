//! mold-core: turns a closed triangle mesh into printable mold parts.
//!
//! Pipeline (see `pipeline::generate_mold`):
//! 1. bounding box   -> size the mold block around the model (`mold::bbox`)
//! 2. parting line   -> choose where the mold splits (`mold::parting`)
//! 3. subtract       -> carve the model out of the block (`backend::GeometryBackend::subtract`)
//! 4. split          -> cut the block into halves along the parting plane (`backend::GeometryBackend::split`)
//! 5. keys           -> registration pins/sockets so halves align (`mold::keys`)
//! 6. vents          -> air escape channels (`mold::vents`)
//! 7. pour hole      -> sprue/funnel for casting material (`mold::pour`)
//!
//! All solid-geometry operations go through the `GeometryBackend` trait so the
//! kernel (Sculta, manifold, or something else) can be swapped without touching
//! the mold logic or the UI.

pub mod backend;
pub mod error;
pub mod io;
pub mod mesh;
pub mod mold;
pub mod pipeline;

pub use backend::{GeometryBackend, NullBackend};
pub use error::{MoldError, Result};
pub use mesh::{Aabb, Mesh};
pub use pipeline::{generate_mold, MoldParts, MoldSettings};
