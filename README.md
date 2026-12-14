# mold-maker

Turns a 3D model (STL) into printable mold parts for FDM or resin printers.
It checks whether the model can be molded at all, ranks seven mold types for
the material you want to cast (25 presets, from silicone and epoxy to
chocolate, concrete and low-melt alloy), builds the mold you pick and saves
every part as an STL. Runs as a desktop app and in the browser on WebGPU.

![Pawn, two-part block for epoxy](docs/app-screenshots/02-pawn-block-epoxy.jpg)

## Status (14 Dec 2026)

- Phases 0 to 5 of the plan are done: manifold geometry engine, moldability
  check, seven mold types, material and printer advice, desktop app, browser
  build.
- Every mold size can be changed by hand in "Adjust this mold" (wall, shell,
  silicone, keys, fit gap, pour hole, funnel, vents, shrink, flange, pull
  direction), then rebuilt. "Back to automatic" returns to the presets.
- Vents go only where air is really trapped; a model whose high points all
  join the pour hole gets none, and the notes say so.
- The contoured parting follows the model's outline (smooth on the cup).
- Glove + mother mold: about 2 s for the pawn in the browser build (was
  11.8 s), 2.4 s natively.
- Tested on real public-domain models as well as the generated ones: the
  Stanford bunny and the Utah teapot (`samples/`), all seven mold types.
- The browser build compiles and its geometry path passes a node test
  (`tools/web-smoke.mjs`); it has not yet been opened in a real browser.

![Cup, contoured parting](docs/app-screenshots/12-cup-contoured.jpg)
![Stanford bunny, glove + mother mold](docs/app-screenshots/14-bunny-mother.jpg)

## What it does

1. **Check**: repairs the mesh, picks the pull direction, colours every face
   (top half, bottom half, low draft, undercut, too thin) and gives a verdict:
   rigid mold, flexible mold only, or not moldable as it is (sealed voids).
2. **Rank**: the seven mold types, best first, for the chosen cast material,
   printer and print material. Types that can't work are shown in red with the
   reason (heat, food safety, a rigid mold on undercuts, no flat side, ...).
3. **Build**: two-part block (flat or contoured parting), two-part shell with
   flanges, four-part block, open-face, silicone pour box, silicone glove +
   mother mold. Keys, sprue and pour cup are added; amounts of cast material
   and silicone are estimated.
4. **View and save**: exploded view, cut in half, cast on/off, save each part
   or all parts as STL.

Mold types: `block contoured shell multipart openface pourbox mother`.
Printers: `fdm_generic bambu_x1 prusa_mk4 ender3 resin_generic saturn4_ultra form4`.
Materials: see `presets/`.

## Run

Desktop app:

```
cargo run -p mold-app --release --bin mold-maker -- [MODEL.stl]
```

Scripted screenshots (used for `docs/app-screenshots/`):

```
mold-maker --size 1440x900 --script "sample pawn; material epoxy; build block; wait 6; explode 0.8; shot pawn.png; quit"
```

Steps: `sample ID`, `open FILE`, `material ID`, `printer ID`, `print PLA|PETG|ABS|PC|resin|hightemp_resin`,
`build KIND`, `view check|mold`, `explode N`, `section N|off`, `cast on|off`,
`turn YAW PITCH`, `wait FRAMES`, `tune NAME VALUE`, `shot FILE`, `quit`.
`tune` sets one size before the next `build` (names: `wall shell silicone gap
key pour funnel vents ventsize shrink flange pull`; `pull` takes `auto +z -z
+x -x +y -y`).

Browser (WebGPU, Chrome or Edge):

```
bash crates/mold-app/web/build.sh          # needs the wasm32 target and wasm-bindgen-cli 0.2.130
python3 -m http.server -d crates/mold-app/web/dist 8080
node tools/web-smoke.mjs $PWD/crates/mold-app/web/dist   # geometry test without a browser
```

The page runs the geometry in a Web Worker with the official manifold-3d wasm
(Apache-2.0, `web/vendor/`), so the 3D view never waits on a boolean.

Command line:

```
cargo run -p mold-cli --release -- samples DIR
cargo run -p mold-cli --release -- check MODEL.stl
cargo run -p mold-cli --release -- make MODEL.stl --kind shell --material silicone_tin --out DIR
cargo run -p mold-cli --release -- advise MODEL.stl --all --printer bambu_x1 --print PLA
cargo run -p mold-cli --release -- gallery DIR
cargo test --release -p mold-core -p mold-manifold
```

`make` refuses a mold the advice blocks unless you pass `--force`.

## Layout

```
crates/
  mold-core/       pure logic: mesh, STL io, repair, analysis, presets, advice,
                   mold types (mold/), sample models, GeometryBackend trait
  mold-manifold/   GeometryBackend on manifold (native, manifold-csg)
  mold-render/     wgpu renderer (exploded parts, cut plane), headless PNGs
  mold-cli/        `mold` command: check, make, advise, gallery
  mold-app/        egui app; same code native and wasm
    src/job.rs     check + rank + build, run off the UI thread
    src/port.rs    native thread or browser Web Worker
    src/jsgeom.rs  GeometryBackend on manifold-3d (browser)
    web/           index.html, worker.js, geom.js, build.sh
presets/           printers and 25 casting materials (TOML)
docs/              gallery, advice tables, app screenshots
```

## Known rough edges

- The browser build has not been opened in a real browser yet.
- Messy meshes (like the Utah teapot: holes, loose pieces, faces cutting
  through each other) are repaired and warned about, but the cavity can show
  thin slivers where the pieces overlap. Join the pieces first for a clean
  mold.
- The contoured parting can leave a small lip near sharp turns of the
  outline on organic shapes (seen on the bunny).

## License

MIT, see `LICENSE`. The manifold geometry kernel (native crate and the
manifold-3d wasm in `web/vendor/`) is Apache-2.0.
