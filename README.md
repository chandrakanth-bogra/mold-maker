# mold-maker

A Rust desktop app that turns any 3D model (STL) into printable mold parts for
FDM or resin, in a few clicks, with a smooth 3D view.

![First run: torus sample in the viewer](docs/screenshot.png)

## Status (13 Dec 2026)

- Works: open an STL (dialog or command-line path), smooth 3D view (wgpu,
  4x MSAA, depth tested, flat shaded), orbit/pan/zoom, mold settings panel,
  mold block sizing, flat parting plane, key and sprue placement.
- Stubbed: every solid boolean (subtract, union, split, cylinder) goes through
  `GeometryBackend`, and the only backend today is `NullBackend`, which reports
  "not implemented". Undercut scoring and vent placement are also TODO.

## Run

```
cargo run -p mold-app --release -- samples/torus.stl
cargo run -p mold-core --example make_samples   # regenerate samples/
cargo test
```

Linux needs the usual X11/Wayland libraries (for example `libxkbcommon-x11-0`).

## Layout

```
crates/
  mold-core/          pure logic, no UI
    src/mesh.rs       indexed triangle mesh, bounds, cuboid
    src/io.rs         STL load/save (stl_io)
    src/backend.rs    GeometryBackend trait + NullBackend
    src/mold/
      bbox.rs         1. mold block = model bounds + wall
      parting.rs      2. pull axis + parting plane (undercut scoring TODO)
      keys.rs         5. registration key positions
      vents.rs        6. vent points (TODO)
      pour.rs         7. sprue entry and segment
    src/pipeline.rs   generate_mold(): runs the steps, lists what was skipped
  mold-app/           eframe/egui UI
    src/main.rs       side panel, settings, Generate button
    src/viewer.rs     offscreen wgpu renderer shown as an egui texture
vendor/sculta/        clone of github.com/wrong-nebula/sculta (not committed, see below)
samples/              torus.stl, block.stl
```

Pipeline order inside `generate_mold`: block → parting plane → subtract model
→ sprue → vents → split into halves → keys.

## Geometry backend: Sculta or manifold (not decided)

All solid modelling sits behind one trait, so the choice can wait:

```rust
pub trait GeometryBackend {
    fn subtract(&self, a: &Mesh, b: &Mesh) -> Result<Mesh>;
    fn union(&self, a: &Mesh, b: &Mesh) -> Result<Mesh>;
    fn split(&self, solid: &Mesh, plane: Plane) -> Result<(Mesh, Mesh)>;
    fn cylinder(&self, a: Vec3, b: Vec3, r: f32, segments: u32) -> Result<Mesh>;
    fn repair(&self, mesh: &Mesh) -> Result<Mesh>;
}
```

| | Sculta | manifold (manifold-csg crate) |
|---|---|---|
| Language | Pure Rust | Rust bindings to a C++ kernel (needs a C++ toolchain) |
| Strengths | Agent-ready: CLI and MCP server, STEP/3MF export, bevel, shell | Very robust, fast mesh booleans; used by most mold tools (moldgen, matta174/mold-maker) |
| Watch out | Young project; booleans on messy scanned STLs untested here | Extra build dependency; less CAD-style tooling |
| License | GPL-3.0-or-later (the whole app becomes GPL if linked) | Apache-2.0 kernel |

Suggested next step: write `ScultaBackend` and `ManifoldBackend` behind cargo
features, run both on the same Props World STLs, and keep whichever survives
real models. The license matters only if the tool is ever sold closed source.

`vendor/sculta` is a plain clone (commit ad920b8, 13 Dec 2026) kept for
reference and is ignored by git; it is not built as part of this workspace.

## Next steps

1. Pick and implement a backend (see above).
2. `parting::undercut_fraction` to choose the pull axis automatically.
3. Vents at trapped-air high points; keys as pins and sockets with clearance.
4. Show the generated halves in the viewer (exploded view, per-part toggle) and export STL/3MF.
5. Push to the private GitHub repo `mold-maker` once it exists.
