//! Mold Maker app: the egui UI shared by the desktop build and the browser
//! (WebGPU) build, plus the job protocol both use to run geometry off the UI
//! thread.

pub mod app;
pub mod job;
pub mod port;
pub mod viewer;

#[cfg(target_arch = "wasm32")]
pub mod jsgeom;
#[cfg(target_arch = "wasm32")]
pub mod web;
