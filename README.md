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
samples/              torus.stl, block.stl
```

Pipeline order inside `generate_mold`: block → parting plane → subtract model
→ sprue → vents → split into halves → keys.

## Geometry engine: manifold

All solid modelling goes through the `GeometryBackend` trait, implemented by
`ManifoldBackend` (crate `mold-manifold`, wrapping the Apache-2.0 manifold
kernel through the `manifold-csg` crate). Native builds need cmake and a C++
compiler. Sculta was considered and dropped on 13 Dec 2026.

## Next steps

1. Wire in the manifold backend.
2. `parting::undercut_fraction` to choose the pull axis automatically.
3. Vents at trapped-air high points; keys as pins and sockets with clearance.
4. Show the generated halves in the viewer (exploded view, per-part toggle) and export STL/3MF.
5. Push to the private GitHub repo `mold-maker` once it exists.
