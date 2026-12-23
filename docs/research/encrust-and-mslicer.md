# Encrust and mslicer as sources of reusable code

Scope: Encrust (AGPL-3.0, commit 47b062e8) and mslicer (GPL-3.0, commit 83cfcda6), judged as code sources for Vulcan Slicer. Paths are relative to each clone root. Nothing was built or run. "Inferred:" marks my reasoning. "Unverified:" marks unchecked claims.

## Summary and recommendation

**Recommend option A: copy selected Encrust crates and build our own node graph, scheduler and profiler around them.** License the result AGPL-3.0-only.

- Encrust is a resin-only, MSLA/SLA slicer (docs/features.md). I saw no FDM support.
- Its geometry crates have no UI dependency (.claude/rules/architecture.md, rule 1; no core-*/Cargo.toml names egui, wgpu or winit). They work as pure functions that a node can call.
- Its document, undo and recipe layers are not an operation graph. Replace them.
- It already writes `.pp1m`, but that output was never checked against a P1 Max file or a P1 Max (docs/formats/pwsz.md:20-21).
- It is young: first decision record 2026-09-17 (docs/decisions/0001-workspace-layout.md:4), 0.1.0 on 2026-10-02 and 0.11.0 on 2026-12-18 (CHANGELOG.md). About 277k Rust lines outside test files and 104k in them, 516 decision records, one maintainer (SUPPORT.md), heavy AI assistance (CONTRIBUTING.md, "AI-assisted contributions").

## 1. Crates

Line counts include comments and blanks. Sizes were counted by file path, so inline `#[cfg(test)]` blocks count as source. Every core-*, format-*, net-* and printer-profiles crate is headless (inferred from manifests and the architecture rule). Dependency lists omit most internal crates; dependencies and entry points come from each Cargo.toml, lib.rs and docs/architecture.md. "as is" means reuse nearly as is.

| Crate | Lines (src + tests) | Verdict | What it does / note | Entry points | Outside deps |
|---|---|---|---|---|---|
| core-geometry | 13071 + 5001 | as is | Mesh, BVH, weld, repair, plane cut, hull, ray. f32 millimetres | `Mesh`, `Bvh`, `weld`, `cut`, `mend`, `orient_outward` | glam 0.33, parry3d 0.31, earcutr, rayon, serde |
| core-mesh-io | 1992 + 935 | with changes | Reads STL, OBJ, 3MF. Writes STL, 3MF only. No PLY, AMF, FBX, gcode | `MeshLoader`, `write_mesh` | quick-xml, stl_io, tobj, zip, image |
| core-csg | 773 + 183 | as is | Exact booleans on closed meshes | `Solid` | boolmesh (git fork, MPL-2.0), rayon |
| core-slicer | 2476 + 850 | with changes | Mesh to contours. FDM needs more work on contours | `PlaneSliceEngine`, `layer_heights`, `offset_contours` | i_overlay 9, glam, rayon, serde |
| core-raster | 2661 + 1013 | as is | Contours to greyscale runs | `ScanlineRasterizer`, `LayerRuns` | glam only (plus core-slicer) |
| core-supports | 17790 + 12435 | with changes | Resin supports only | `generate_supports`, `columns`, `grow`, `mesh_trees` | rayon, serde; core-slicer, core-raster, printer-profiles |
| core-volume | 15875 + 7490 | with changes | SDF, hollow, lattice, drains, plugs, combine, relief | `hollow`, `build`, `extract`, `drilled`, `combine`, `repair` | rayon, serde; core-csg |
| core-analysis | 3062 + 1164 | as is | Islands, levers, peel, cups, thin parts (resin) | `cure`, `measure`, `Measured` | core-raster only |
| core-joint | 5857 + 2136 | as is | Pegs, magnets, keys, balls for cut halves. Later | `join`, `Joints` | rayon, serde; core-csg |
| core-plate | 5348 + 2602 | with changes | Auto-orient, arrange, collisions. No FDM scoring | `orient`, `arrange`, `place` | rayon, serde; core-analysis, core-slicer |
| core-segment | 4207 + 443 | skip for now | Paints a figure into cuttable parts | `segment`, `cut_loops` | rayon |
| core-text | 841 + 282 | skip for now | Text on a model | `Font`, `label` | ttf-parser, rayon |
| core-samples | 715 + 0 | skip for now | Built-in test prints (useful for hardware checks) | `TestPrint` | none outside |
| core-thumbnail | 1354 + 324 | as is | CPU render of file previews | `render` | none outside |
| core-format | 3045 + 365 | as is | Shared traits for sliced files | `PrintJob`, `SlicedFileWriter`, `LayerSink` | png, zip, serde |
| format-anycubic | 3134 + 1545 | as is | Photon tables, PWSZ family, .photons; read and write | `PwszWriter`, `PwszReader`, `AnycubicWriter` | serde_json, zip, tracing |
| format-goo | 1974 + 939 | as is (later) | Elegoo .goo | `GooWriter` | md-5, tracing |
| format-chitu | 2790 + 1375 | as is (later) | .ctb v4/v5, .cbddlp, .fdg, .phz | `CtbWriter`, `ChituReader` | tracing |
| format-ctb-encrypted | 1078 + 391 | skip for now | Encrypted .ctb | `CtbEncryptedWriter` | aes, cbc, sha2 |
| format-creality | 3158 + 659 | skip for now | .cxdlp, .cxline | `CxdlpWriter` | glam, tracing |
| format-sl1 | 898 + 287 | skip for now | Prusa .sl1/.sl1s | `Sl1Writer` | zip |
| format-gcode-zip | 921 + 489 | skip for now | PNG zip plus gcode | `GcodeZipWriter` | zip |
| format-svgx | 1071 + 218 | skip for now | FlashForge .svgx | `SvgxWriter` | glam |
| format-cws | 971 + 225 | skip for now | .cws | `CwsWriter` | zip |
| printer-profiles | 6805 + 3047 | with changes | TOML printers, resins, support profiles. Resin only; embeds catalogue in the binary | `PrinterProfile`, `MaterialProfile`, `Catalogue` | serde, toml, serde_json, directories, getrandom |
| core-pipeline | 1974 + 2219 | with changes | Streams a layer stack into a file | `write_to`, `measure`, `convert` | rayon; all format crates |
| core-engine | 9293 + 5034 | learn only | Plate run, autopilot, `.encrust` project format | `Plate`, `Run`, `project` | rayon, serde, jiff, meshoptimizer, sha2, zip |
| core-edit | 601 + 535 | learn only | `Edit` enum: one value per user action | `Edit` | serde |
| core-document | 7042 + 5790 | learn only | Applies an `Edit` to a plate | `Document`, `apply` | rayon; nearly all cores |
| core-recipe | 2436 + 1503 | learn only | Ordered conditional step list | `decide`, `preview` | serde, toml |
| encrust-cli | 25592 + 10710 | learn only | `encrust` binary, `serve` | subcommands | clap, indicatif, ctrlc, rayon |
| encrust-mcp | 8414 + 4148 | learn only | MCP server over stdio | tools | rmcp 3.9, tokio |
| encrust-app | 97099 + 27739 | learn only | Desktop window (needs GPU, not headless) | `run` | egui/eframe/wgpu, rfd, transform-gizmo-egui |
| encrust-ui | 14046 + 353 | learn only | Widgets, tokens, languages | `ui`, `tr!` | egui, egui-phosphor, fluent |
| encrust-web | 20 + 0 | skip | Browser window | `start` | wasm-bindgen |
| web-engine | 225 + 48 | skip | Browser slicing without window | `slice_project` | wasm-bindgen |
| net-sdcp | 3764 + 1121 | skip for now | Elegoo/Chitu network | `discover`, `upload` | tungstenite, ureq, serde, md-5 |
| net-prusalink | 1129 + 0 | skip for now | PrusaLink | `Link` | ureq, md-5 |
| printer-link | 808 + 0 | skip for now | One interface over both | `Wire` | net crates |
| agent-link | 381 + 0 | learn only | MCP server to window messages | message types | serde, directories |
| xtask | 1927 + 171 | skip | Repo tasks | `xtask arch` | clap, toml, zip |

Coupling that affects copying:
- core-geometry, core-slicer, core-raster, core-csg, core-volume, core-supports, core-analysis, core-joint and core-format do not depend on core-document, core-engine or core-edit (manifests). They can be copied without the document model.
- core-edit takes `ObjectId`, `HollowState` and other types from `core_engine::project` (crates/core-edit/src/lib.rs). core-engine pulls core-pipeline, which pulls all nine format crates. Reusing core-edit or core-document therefore drags in most of the workspace.
- `Cancel` and `Progress` live in core-volume (crates/core-volume/src/cancel.rs). Move them to a base crate.

## 2. The hard parts

### Supports (core-supports; docs/design/supports.md)
- **Point generation.** Slice the model, read layers onto a 0.1 mm grid, and hold: islands (>= 0.4 mm across), overhangs past `tan(max_overhang_deg)` measured over a 1 mm rise, steps, and "adrift" pieces. Sample corners, then rim, then a lattice at `contact_spacing_mm`, spacing varying with slope. A second island pass runs on a 0.02 mm grid. Tips are inset from the outline by head radius plus one cell.
- **Branching** ("Clever Support", ADR 0040). Each tip owns a cone of descent directions (`branching.max_angle_deg`). Pairs sit in a max-heap on meeting height. A merge needs `max_merge_distance_mm`, `max_tips_per_trunk`, `max_strut_length_mm` and a clear body. Trunk width grows as `(r_a^k + r_b^k)^(1/k)`, k = `trunk_exponent` = 2.5. The merge loop is sequential for repeatability.
- **Collision.** Nine rays plus a row of balls per strut, plus `clearance_mm`. Fallbacks: move the tip 0.3 mm, lean or turn the head, bend a knee, use a small pillar, then drop and report.
- **Geometry.** Each strut is its own closed tube; tubes overlap and are not welded. Raft (skates, grid, connected), bracing and buttresses are included.
- **Manual edits** (ADR 0095). A touched tree is "frozen": copied into the object in model space, its points leave the automatic run. "Grow these again" reverses it.
- **Groups** (ADR 0094). Each support carries a group number; a `Profiles` table holds each group's shape.
- Assessment (inferred): this is the most developed part, with 598 test markers. Limits: resin only; no organic FDM trees. Raw mesh volume overcounts by up to ten times on dense plates because tubes overlap.

### Hollowing, lattices (core-volume; docs/design/volume.md, hollowing.md)
- Narrow-band SDF in 8^3 tiles, i16 distances, inside stored as runs. Sign by angle-weighted pseudonormal, or generalised winding number for broken meshes. Surface nets extracts the cavity. A memory budget is priced first (`FieldSettings::budget_bytes`, `VolumeError::TooFine`).
- Modes: inward, outward (mould), open floor. Blockers and keep-thin-solid exist.
- Lattices: hive, grid, scaffold, each as meshes cut exactly from the cavity and also as an analytic SDF. These are hollow-cavity lattices, not FDM infill.
- **Pitfall:** the output is the model with cavity and lattice appended, not welded (ADR 0059). It is only correct under a positive-winding fill rule (ADR 0071). Every downstream consumer, including our FDM path and per-node mesh export, must handle overlapping shells.

### Drain holes and plugs
- A hole is a meshed cone, not voxelised, subtracted through core-csg on the faces near it only (ADR 0322). Round or 3 to 12 sides, taper, polyline channels. Kinds: `Drain` (deepened through the wall), `AtDepth`, `Walled`. Default size 3 mm wide, 3 mm deep (docs/design/recipes.md).
- Plugs are the model intersected with the hole body shrunk by a gap.
- Automatic drains cast 17 rays per trapped pocket and verify by rescanning (ADR 0401).
- Trapped resin: flood of air across a 0.05 mm layer grid with material grown one cell; reads pockets about 1.3% small on a 2 mm shell (ADR 0411). It lives in core-supports, not core-volume.

### Island, suction and peel checks (core-analysis; docs/design/analysis.md)
- Reads the written layer runs, so it checks what cures. Union-find over row spans gives pieces.
- Island: a piece of at least `MIN_ISLAND_MM2` touching nothing below. Neck stress `F/A + 2FL/sqrt(IA)`, limit `NECK_LIMIT_MPA` = 13 MPa.
- Peel: `F = A (PULL_N_PER_MM2 + PULL_N_PER_MM3 r)`, warning at `PEEL_LIMIT_N` = 30 N. The doc says the newtons are good to about a factor of three.
- Cup: a sealed dark region pulling >= 10 N (`CUP_LIMIT_N`) holding >= 0.02 ml.
- Calibrated on one print, one resin (ABS-Like Pro 2) and a tilting vat. Treat thresholds as uncalibrated for our printer.

### Slicing, rasterising, anti-aliasing (core-slicer, core-raster)
- Faces are bucketed by Z (cap 1024, ADR 0007). Plane at mid-layer, segments stitched along shared edges, layers in parallel on rayon, written in windows of 64 (ADR 0066). Identical copies are sliced once. Adaptive layer plans exist.
- Positive-winding scanline fill with exact-area coverage; grey snaps to 0 below 0.02 and 255 above 0.98 (ADR 0021, 0039). `Grey` sets level count and machine grey range. Sub-layer sampling: up to several planes combined by brightest (ADR 0114); Z anti-aliasing uses 5 planes. Edge blur exists (crates/core-raster/src/blur.rs, not read).
- Stated limit: two unrelated edges in one pixel give their signed sum, not union.
- `.pp1m` is 4-bit; edges dimmer than 1/16 are lost (docs/features/file-formats.md:16).

### Booleans and repair (core-csg, core-geometry, core-mesh-io)
- core-csg welds, checks closedness, splits edge-touching shells (moving vertices 1e-4 mm), then calls a forked `boolmesh` in f64. Output is bit-identical across thread counts (ADR 0315). Cost on an M1: 1M faces, 350 ms read plus 0.52 s cut.
- Non-closed input gives `CsgError::NotSolid`; callers fall back to sampled SDF combine. **There is no tolerance-range boolean.** Inferred: ours can be built by offsetting one operand with core-volume (`offset`) before the exact boolean, at voxel accuracy.
- The boolean engine is a single-maintainer upstream plus Encrust's own fork (ADR 0315). We would inherit that.
- Repair: weld (tolerance 1e-5 mm), collapse zero faces, stitch seams, drop specks, orient, fill holes (minimum-area triangulation up to 256 corners, else ear clip). It refuses a result worse than the input. `wrap` unions shells; there is no sampled fallback (ADR 0357).

### Joints and cuts (core-joint; docs/design/joints.md, cutting.md)
- Plane cut on the mesh with `earcutr` caps (ADR 0089); line cuts by a cutter (ADR 0470).
- Joints: the cut face goes on a grid (0.05 mm or coarser), two distance transforms find room (socket radius + 0.8 mm wall), rays probe depth, exact booleans build pegs, dowels, magnets, rods, keys, rails, balls.

## 3. Document, recipe and undo model

**It is not an operation graph. It is mutable state with snapshot undo.**
- `Document` is the plate as the project file holds it: manifest plus meshes (crates/core-document/src/document.rs). `apply(&mut Document, &Edit, Cancel)` mutates it atomically (docs/design/document.md).
- `Edit` is a serde-tagged enum of about 25 user actions (crates/core-edit/src/edit.rs). Print settings, printer and resin are not edits (document.md:35).
- The window does not use `apply` yet: "Until the window's `Scene` is a `Document`, a front end runs an edit's steps" (document.md:42-44).
- Undo keeps up to 64 whole `Scene` clones (crates/encrust-app/src/undo.rs:14), detected by hashing scene inputs (ADR 0086). A field missing from the hash is silently not undoable.
- The project stores the plate as it stands, not its history (ADR 0191 title; docs/design/document.md). Format version 9, minimum reader 9 (crates/core-engine/src/project/header.rs:11-15).
- The task named `encrust-app/src/app/snapshots.rs`. That file is UI screenshot tests, not undo.
- Recipes are a linear TOML list of steps with `when` conditions, `on_fail` and variables (docs/design/recipes.md). Steps can be re-ordered in the file, and each works on what earlier ones left. Results are baked into the plate. No branching graph, no per-step preview of stored results.
- Edits that destroy later state: repair, mend and relief remove supports, cavity and painted regions; cut halves get none (document.md). Moving a model regrows supports but carries frozen ones.
- **Closest prior art for us:** `encrust serve` keys each plate state by a chained SHA-256 (previous key plus the edit, plus bytes of any file it reads) and replays only from the first change (ADR 0465). Kept in memory only.

Pitfall for our graph (inferred): manual data refers to geometry by position (frozen trees, drain points) or by face set (painted patches, ADR 0092). Re-ordering or editing an upstream node can invalidate both. We need a re-targeting rule per node type.

How much the core crates assume the model: the geometry crates do not. `ModelSupports` and `ModelHollow` assume "one record per model, in model space" (ADR 0129), which maps well onto node parameters.

## 4. Threading, progress, cancellation, determinism

- Parallelism is `rayon` data parallelism inside functions. core-engine starts no threads (crates/core-engine/src/lib.rs:1).
- The window runs each job on its own `std::thread` with a `Worker<T>` handle (crates/encrust-app/src/job/worker.rs). A job pool has cores minus one threads (ADR 0019). There are no task queues or priorities.
- Cancellation is a polled closure or atomic flag (`Cancel`); progress is step plus done/total counters. Other variants: core-plate `Watch`, core-pipeline `Observer`.
- Determinism is deliberate: ordered rayon collection (ADR 0007), sequential support merge, forked boolmesh. Unverified: identical floating-point results across CPU architectures.
- **No scope profiling.** A search of crates/ for tracing spans, `#[instrument]`, puffin and tracy found none. `tracing` is used for logging only. Each copied crate needs scopes added by hand.

## 5. Anycubic formats

**The newer ZIP family is supported.** `.pwsz`, `.pm7`, `.pm7m`, `.pm4u` and `.pp1m` are written and read by format-anycubic (docs/formats/pwsz.md:7-14; ADR 0361), beside the older table family (`.pwmx` and others) and `.photons`.

- Contents: `anycubic_photon_resins.pwsp`, `layers_controller.conf`, `print_info.json`, `scene.slice`, `calc_layer_volumes.data`, two PNG previews, `layer_images/layer_N.pw0Img` (PW0 runs, not the `pwszImg` vector codec).
- P1 Max differences written: `key_suffix` pp1m, `rotate_z` 180, `print_platform_zheights` [0, 35], second bottom exposure, extra lift rests.
- Profile (assets/profiles/printers/anycubic-photon-p1-max.toml): 11520 x 8640, 285.5 x 214.0 x 300 mm, `mirror = "lcd-mirror"`, `connection = "none"`.
- **Risk:** "None of these machines is in the room." Only M7 Pro and Mono 4 Ultra files were compared. Constants are copied from those files; ADR 0361 says they are copied, not understood.
- The Photon P1 (non-Max) is not supported (two panels).

## 6. UI toolkit and versions

egui and eframe 0.36, wgpu 30.0 (Cargo.toml:121-131), Rust edition 2024, rust-version 1.96 (Cargo.toml:10-11). Also glam 0.33, parry3d 0.31, rayon 1.12, i_overlay 9.0.

## 7. Command line and MCP

- CLI: `clap` binary `encrust`; shaping flags become `Edit` values (ADR 0458). `encrust serve` reads `{"id","args"}` lines on stdin, answers `{"id","exit_code","report"}`, supports `{"cancel":id}` (ADR 0465).
- MCP: `encrust-mcp` (rmcp, stdio) keeps one `encrust serve` child and turns tool calls into CLI flags. Tools include `inspect_model`, `start_job`, `set_pose`, `set_hollow`, `set_drains`, `set_supports`, `set_shape`, `set_repair`, `set_slicing`, `check`, `revert`, `render`, `write_file` (crates/encrust-mcp/src/server.rs; docs/design/ai-integration.md). Jobs keep numbered revisions; the open window can show them.
- Not everything is reachable: the command line has no painting and no manual supports (docs/features.md:21).
- Lesson (inferred): make one serialisable operation the only way to change state, for UI and automation alike. Encrust retrofitted this and has not finished.

## 8. Licence

- Workspace licence is `AGPL-3.0-only` (Cargo.toml:12; LICENSE). Not "or later".
- **No per-file licence headers.** A search of crates/ for SPDX or Copyright matched only the licence generator (xtask/src/licenses.rs). Authors are "Encrust contributors".
- Copying crates into another AGPL-3.0 program is permitted by the licence (inferred from AGPL sections 4 and 5; not legal advice). We must keep the licence text, state that we changed the files with a date, and offer source. Record origin repo and commit per copied crate, and add our own header since none exists.
- THIRD-PARTY-LICENSES.md is generated: 477 MIT, 25 ISC, 22 Apache-2.0, 20 Unicode, 3 BSD-3, 3 zlib, 2 Boost, 2 MPL-2.0, plus a few others. The boolmesh fork is MPL-2.0: its changed files stay open.
- Contributor agreement (.github/CLA.md) lets the maintainer relicense contributions, including commercially. It binds contributors to Encrust, not people who copy under AGPL. Inferred: future Encrust releases could change terms; the commit we copy stays AGPL.
- Name and icon: I found no trademark policy in README, CONTRIBUTING or ADR 0096. Do not copy the name or `assets/icon/` anyway. IBM Plex fonts are OFL.
- Provenance points to check:
  - Heavy AI authorship, with a CLA clause requiring contributors to review it. I found no sign of pasted third-party code, and did not audit for it.
  - PWSZ field order came partly from an unnamed "open-source reader and writer of the archive" (docs/formats/pwsz.md). Unverified: likely UVtools.
  - Encrypted CTB ships a fixed key (ADR 0298). Skip that crate unless needed.
  - Printer profiles are hand-kept and checked against makers' machine settings (ADR 0359). The contributing guide forbids bulk import of other catalogues.

## 9. Maturity

- Self-described "beta" (docs/features.md:11). Weekly-or-faster releases, 11 minor versions in under three months.
- About 6,800 test markers across crates (count of `#[test]`, `#[cfg(test)]` and `proptest!` lines, so higher than the number of tests), criterion benches, proptest, fuzz targets, CI.
- Listed limits (docs/features.md): no bundled resins; adaptive layers need a custom profile; convert cannot carry varying layer heights; browser build lacks network sending.
- Other limits found: PWSZ unverified on hardware; analysis calibrated on one print; unsigned builds; window and CLI not yet on one edit path; the MCP plan's later steps are unbuilt (docs/design/ai-integration.md:7).
- Unverified: GitHub issues and discussions were not read.

## 10. mslicer: what is better

mslicer 0.10.1 (mslicer/Cargo.toml:3), egui 0.33.3, wgpu 27, edition 2024. Licence: GPL-3.0 text in License.txt; only dist/msla_format/Cargo.toml declares `GPL-3.0-only`. GPL-3.0 code can be combined with AGPL-3.0 (GPL section 13).

- **Slicing speed method** (slicer/src/slicer/raster/): 100 Z bins per model; each layer intersects its bin's triangles into unordered segments tagged by face direction; **no contour stitching**; an edge table and active-edge scanline counts winding directly into RLE runs, with XY supersampling done on runs, layers in parallel. Per-model exposure and priority are handled in the same sweep. All layers are collected into a `Vec` in memory. The README claims 20x to 120x faster than other slicers (unverified; not benchmarked against Encrust).
  - Lesson (inferred): for pure resin output, skipping stitching is a real saving. It gives no contours for FDM, and it uses one sample per pixel row, not exact area.
- **Formats:** CTB v4 and v5 including AES-256-CBC for v5, goo, NanoDLP, SVG. **No Anycubic format, so it cannot write for our printer.** Encrust also covers encrypted CTB.
- **Supports:** much weaker. Overhang faces by angle (default 30 degrees), quasi-random points, edge and minimum points, one gradient-descent route per support (100 steps). No merging trees. The README points users to closed-source Runebrace.
- Also has: tools for exposure tests, PCB and height maps, simple inverse-operation undo (128 entries, mslicer/src/core/history.rs).
- Provenance warnings: Changelog.md:18 "based on decompiled printer firmware"; format/ctb_format/src/shared/mod.rs:16-17 questions whether a key came from UVtools and embeds a vendor copyright disclaimer. Do not copy its CTB or network code.
- Verdict: learn from the rasteriser only; copy nothing for now.

## 11. Options

| Need | A: copy crates, own graph | B: fork all of Encrust | C: write fresh, PrusaSlicer as guide |
|---|---|---|---|
| Editable, re-orderable graph as core | Designed in from day one | Replace core-document, core-edit, core-engine, project format and a ~97k-line app built on `Scene` | Designed in |
| FDM and resin share operations | Share mesh nodes; write FDM slicing and toolpaths | Resin assumptions run through profiles, pipeline, UI | Designed in; PrusaSlicer covers FDM and SLA |
| Scope profiling everywhere | Add scopes while copying each crate | Add across ~380k lines and track upstream | Designed in |
| Scheduler with queues | Ours; crates keep rayon inside a task | Rework per-job threads in app and CLI | Designed in |
| Time to first resin print | Short | Shortest | Longest |
| Licence | AGPL-3.0-only | AGPL-3.0-only | AGPL if code is translated (PrusaSlicer licence unverified here) |

**Why A.** The valuable work (SDF hollowing, supports, exact-area raster, PWSZ writer, analysis) sits in crates that are already headless and independent of the document model. The parts that conflict with our design are exactly the parts A leaves behind. B means rewriting the centre of a large, fast-moving program that we did not write. C discards a working Rust `.pp1m` path and re-implements C++ algorithms by hand. Use PrusaSlicer as the guide only for what Encrust lacks: FDM perimeters, infill, G-code, organic supports.

Suggested copy order: (1) core-geometry, core-mesh-io, core-csg; (2) core-slicer, core-raster, core-format, format-anycubic, printer-profiles (cut to our needs); (3) core-volume; (4) core-supports, core-analysis; (5) core-plate, core-joint.

Design requirements that follow (inferred):
1. Each node is a pure function of input meshes and serialisable parameters, cached by chained content hash as in ADR 0465.
2. Carry geometry between nodes as a set of bodies with roles (solid, cavity, support, hole), not one flat mesh, so both FDM and resin consumers handle overlap correctly.
3. A scheduler task wraps a crate call. Decide early how its internal rayon work shares threads with our queues; a single rayon pool under the queues is the simplest start.
4. Copy crates with their tests, and do not track upstream automatically.

**Riskiest assumption:** that code about three months old, largely AI-written, is correct enough to build on, above all that its `.pp1m` output prints correctly on the P1 Max. Test this before anything else: build Encrust as it is, write the built-in test print, compare the archive entry by entry with a file from Anycubic's slicer for the same machine, then print it. Also confirm the printer is a P1 Max.

## UNREACHED

- Not read: most Rust source. Algorithm descriptions come from design docs and lib.rs; the code was not checked against them.
- Design docs not read: segmentation, orientation, arranging, viewport*, ui-*, profiles, thumbnail, labels, parts, slice-memory, hostile-files, support-springs, support-handles, surface-path, web-build, window-link, compensation, check-fixes and others. Several docs listed above were read only in part.
- docs/decisions: only about a dozen of 516 records read, plus titles.
- THIRD-PARTY-LICENSES.md: header only.
- Git history (shallow clones), GitHub issues, and any build, test or benchmark run.
- mslicer: repair, island detection, remote_print and UI not read; license.txt headers only.

## Open questions for the planner

- Is AGPL-3.0-only acceptable for the whole program?
- Is the printer confirmed as a Photon P1 Max, and can the user supply a file sliced by Anycubic's slicer?

## Decisions I made

- "as is" allows renaming and adding profiler scopes.
- Verdicts marked "for now" reflect resin-first priority, not quality.
- One report file, not parts.
