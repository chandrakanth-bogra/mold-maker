# mold-maker plan

> Draft, 2026-12-14. Built on default assumptions (listed below) because no
> requirements were written down yet. Change anything that doesn't fit.

## Goal

Take a 3D model of a part and generate a **two-part mold** around it that can be
3D-printed and then used to cast the part (resin, silicone, plaster, wax, etc.).

## Assumptions (confirm or change)

| Question | Assumed answer |
|---|---|
| Kind of mold | Two-part (top/bottom) casting mold |
| Input | One STL file (binary or ASCII), units in millimetres |
| Output | Two STL files, one per mold half, ready for a slicer |
| Interface | Command-line tool first; desktop app with 3D preview later |
| Platform | Windows first (your PC), also builds on Linux/macOS |

## How it works

1. **Load** the part's STL and check it is a closed (watertight) mesh.
2. **Orient & size**: find the part's bounding box; the user may choose the
   parting axis (default: Z, split at the widest cross-section).
3. **Build the mold block**: a box around the part with a wall thickness
   (default 10 mm) on every side.
4. **Subtract the part** from the block (mesh boolean) to make the cavity.
5. **Split** the block into two halves along the parting plane.
6. **Add features**:
   - registration keys (bumps on one half, matching holes on the other) so the
     halves line up,
   - a pour spout and an air vent from the cavity to the top surface,
   - optional bolt/clamp holes through the flanges.
7. **Export** `<name>_mold_top.stl` and `<name>_mold_bottom.stl`.

Example command:

```
mold-maker part.stl --wall 10 --axis z --spout 6 --out molds/
```

## Milestones

| # | Milestone | Done when |
|---|---|---|
| 1 | **Mesh I/O**: read/write STL, report size and watertightness | `mold-maker info part.stl` prints dimensions and triangle count |
| 2 | **Mold block + cavity**: box around part, boolean subtract | A single solid block with the part's cavity exports and opens in a slicer |
| 3 | **Split into halves** along the parting plane | Two STL files that fit back together exactly |
| 4 | **Registration keys** | Halves only fit together one way |
| 5 | **Spout and vent** | Pour channel reaches the cavity's highest point |
| 6 | **CLI polish**: options, errors, `--help`, progress output | All options documented; bad input gives a clear message |
| 7 | **Desktop app**: 3D preview of the part and mold, sliders for settings | Settings change and the preview updates live; export button works |
| 8 | **Release**: Windows `.exe` built by GitHub Actions | Download from the GitHub Releases page and run |

Milestones 1–6 make a usable tool; 7–8 make it friendly.

## Technical choices

- **Language**: Rust (2024 edition).
- **Mesh I/O**: `stl_io` crate.
- **Maths**: `glam` for vectors/matrices.
- **Mesh booleans**: evaluate `csgrs` or `manifold3d` (Rust bindings to the
  Manifold library); Manifold is preferred for robustness on real-world STLs.
- **CLI**: `clap`.
- **Desktop app (later)**: `egui`/`eframe` with a simple 3D view (`three-d` or
  `wgpu`).
- **Tests**: unit tests for geometry; end-to-end tests that run the tool on a
  sample cube/sphere STL and check the halves are watertight and fit together.
- **CI**: GitHub Actions running `cargo fmt --check`, `cargo clippy`,
  `cargo test` on Windows and Linux.

## Code layout

```
src/
  main.rs        CLI entry point
  mesh.rs        load/save STL, bounding box, watertight check
  mold.rs        block, cavity, split
  features.rs    keys, spout, vent, bolt holes
tests/
  fixtures/      sample STLs (cube, sphere)
  end_to_end.rs
```

## Open questions

- What will you cast, and in what material? (Affects wall thickness and draft.)
- Do parts have undercuts that need more than two pieces?
- Typical part size, and which 3D printer / slicer you use?
- Any need for multi-cavity molds (several copies in one mold)?
