# Rust libraries and file formats for Vulcan Slicer (survey, 22 December 2026)

**Scope.** Libraries and format support for a cross-platform Rust slicer (resin first, then FDM). Each need ends in one pick.

**How to read.** Versions, dates and licences of crates come from `https://crates.io/api/v1/crates/<name>`. Those and other web pages were read through WebFetch, which returns a model summary, not exact page text. Check a fact again before it becomes load-bearing. "Inferred:" is my reasoning. "Unverified:" was not checked. "Pure" = pure Rust, so only `cargo` is needed (Inferred: same build on Windows, macOS, Linux).

## 0. Findings that change the plan

- **egui lags wgpu.** wgpu is 31.0.1 (2026-12-05). egui/eframe/egui-wgpu 0.38.1 (2026-12-15) require wgpu ^30. https://crates.io/api/v1/crates/egui-wgpu/0.38.1/dependencies . Use wgpu 30.
- **puffin_egui 0.30.0 requires egui ^0.33.3**, so it does not fit egui 0.38. https://crates.io/api/v1/crates/puffin_egui/0.30.0/dependencies
- **wgpu default `max_texture_dimension_2d` is 8192**, less than 11520. https://docs.rs/wgpu/latest/wgpu/struct.Limits.html
- **The crate `amf` is not Additive Manufacturing Format.** It is Adobe-style AMF. https://github.com/sile/amf
- **Photon P1 Max files are `.pp1m`** (a ZIP). The owner's real files hold `pw0Img` or `pwszImg` layers, not PNG; see `resin-formats-and-practice.md`.

## 1. Solid mesh booleans

| Crate | Version / date | Licence | Kind | Build | Limits |
|---|---|---|---|---|---|
| manifold3d, manifold-csg (zmerlynn) | 0.5.1 / 2026-12-12 (sys 4.0.1) | Apache-2.0 | binds C++ Manifold 4.0 | git, cmake, C++ compiler, network on first build; default `parallel` uses TBB | Rust 1.85+; offline via `MANIFOLD3D_LIB_DIR` |
| manifold-rust (larsbrubaker) | 0.19.10 / 2026-12-20; first 0.9.0 on 2026-07-05 | Apache-2.0 | pure port of C++ 3.5.4 | cargo | young, one author; robust engine needs closed input |
| boolmesh | 0.2.3 / 2026-11-25 | MPL-2.0 | pure, from scratch | cargo (glam; rayon optional) | inputs must be manifold, no boundaries or overlaps |
| csgrs | 0.20.1 / 2025-07-24 | MIT | pure | Rust 1.95+ | closed oriented inputs; no bound on work or cancellation for many operations |

Sources: https://github.com/zmerlynn/manifold-csg , https://github.com/larsbrubaker/manifold-rust , https://github.com/komietty/boolmesh , https://github.com/timschmidt/csgrs

- Upstream Manifold is Apache-2.0, C++, needs cmake; TBB optional. v4.0.0 has breaking API changes and replaces Clipper2 with its own 2D engine. It has boolean cancellation, ray casting, winding number, Minkowski sum/difference, and level-set from SDF. https://github.com/elalish/manifold/releases
- Pitfalls: non-manifold input returns an error; `Merge` only fixes slight cases; upstream warns against round-tripping through STL. https://github.com/elalish/manifold
- manifold-rust also claims cooperative cancellation, progress, a repair path (winding-number rebuild, self-intersection check) and a `parallel` feature with results identical to sequential.

**Clearance tolerance.** Options: (a) Minkowski sum with a sphere (upstream says Minkowski "may be slow and memory-intensive for complex meshes"); (b) offset on an SDF, remesh, then boolean (Inferred: accuracy bounded by voxel size); baby_shark 0.3.12 (MIT, pure) already has voxel volume offset.
**Pick:** manifold-csg (the mature kernel) behind our own `BooleanKernel` trait; clearance by SDF offset of the cutter. Keep manifold-rust as the pure-Rust challenger and compare the two on a test corpus. If a C++ toolchain is unacceptable, swap to manifold-rust.

## 2. SDF, sparse voxels, hollowing

| Crate | Version / date | Licence | Notes |
|---|---|---|---|
| openvdb (binding) | 0.1.0 / 2020-10-20 | BSD-3-Clause | stale |
| openvdb-sys | 0.0.1 / 2020-07-31 | MPL-2.0 | stale |
| vdb-rs | 0.6.0 / 2024-01-04 | MIT | pure; reads .vdb only, no writing |
| fast-surface-nets | 0.2.1 / 2025-01-03 | MIT OR Apache-2.0 | pure; chunked naive surface nets; claims ~20M triangles/s/core |
| fidget | 0.6.0 / 2026-12-19 | MPL-2.0 | pure with JIT (x86_64 needs AVX2+BMI2); manifold dual contouring; author calls it experimental |
| isosurface | 0.1.0-alpha.0 / 2021 | Apache-2.0 | stale |
| baby_shark | 0.3.12 / 2025-09-14 | MIT | pure; voxel remesh, offset, volume booleans |

- OpenVDB itself is now Apache-2.0 (was MPL-2.0); building needs cmake, a C++ compiler, TBB, zlib. https://github.com/AcademySoftwareFoundation/openvdb . I found no maintained Rust binding.
- PrusaSlicer hollows with level sets. Parameters `min_thickness` and `closing_distance` are in world units (`PrusaSlicer/src/libslic3r/src/libslic3r/SLA/Hollowing.cpp:91-92`); it oversamples from `MIN_SAMPLES_IN_WALL / min_thickness` (line 661).

**Pick:** our own narrow-band sparse block grid (hash map of dense blocks, built in parallel), distance from a BVH, sign from winding number, meshed with fast-surface-nets. Inferred: per-layer 2D offset is not enough, since it does not give true 3D wall thickness on sloped surfaces. Inferred pitfall: surface nets round sharp corners; that is acceptable for the inner cavity.

## 3. 2D polygon boolean and offset

| Crate | Version / date | Licence | Kind | Limits |
|---|---|---|---|---|
| i_overlay | 9.4.0 / 2026-12-20 | MIT OR Apache-2.0 | pure; integer core (i16/i32/i64), f32/f64 API | i32 inputs within about +/-2^30; infallible APIs panic on bad bounds; offset "works reliably only with valid polygons" |
| clipper2 (tirithen) | 0.6.1 / 2026-11-12 | MIT OR Apache-2.0 | binds C++ (C++17 compiler) | default scaler x100 only |
| clipper2-rust | 2.0.4 / 2026-12-17 | BSL-1.0 | pure safe port | matches Clipper2 3.0.0 plus fixes |
| geo | 0.34.0 / 2026-11-30 | MIT OR Apache-2.0 | pure; uses i_overlay ^9.2 | general GIS types |
| cavalier_contours | 0.9.0 / 2026-08-20 | MIT OR Apache-2.0 | pure; lines and arcs | round joins only; booleans only on two simple closed polylines |
| geo-clipper | 0.9.0 / 2025-02-08 | ISC | binds old Clipper | skip |

Sources: https://github.com/iShape-Rust/iOverlay , https://github.com/tirithen/clipper2 , https://github.com/larsbrubaker/clipper2-rust , https://github.com/jbuckmccready/cavalier_contours

**Pick:** i_overlay, behind our own polygon type with one fixed integer scale. If translated PrusaSlicer/Orca code depends on Clipper semantics (join types, PolyTree), use clipper2-rust there.

## 4. Voronoi / medial axis with segments

- boostvoronoi 0.12.1 (2025-12-04), BSL-1.0, pure port of Boost.Polygon Voronoi. Inputs must be integers (i32/i64); segments may touch only at end points; points must not lie inside segments. https://docs.rs/boostvoronoi/latest/boostvoronoi/
- centerline 0.14.0 (2025-12-04), MIT OR Apache-2.0, same author, medial-axis helper.
- voronator (points only; non-standard licence) and spade (Delaunay) do not cover segments.
- PrusaSlicer's medial axis is in `.../libslic3r/Geometry/MedialAxis.cpp`; Arachne comes from CuraEngine, "AGPLv3 or higher" (`.../Arachne/BeadingStrategy/BeadingStrategy.cpp:2`).

**Pick:** boostvoronoi, FDM phase only. Pitfall (Inferred): union and repair polygons before feeding it, or the preconditions fail.

## 5. BVH and ray casting

| Crate | Version / date | Licence | Notes |
|---|---|---|---|
| parry3d (and -f64) | 0.31.1 / 2026-09-18 | Apache-2.0 | pure; ray, distance, intersection queries |
| bvh | 0.13.0 / 2026-10-12 | MIT | pure; BVH only |
| obvhs | 0.4.0 / 2026-10-05 | MIT OR Apache-2.0 | pure; PLOC and 8-wide BVH builders, BVH2 refit |
| embree4-rs | 0.0.17 stable, 0.1.0-alpha.0 / 2026-12-05 | non-standard on crates.io (repo says MIT) | needs installed Intel Embree 4 |

**Pick:** parry3d for picking, support ray casts and distance queries. Consider obvhs only if profiling shows ray casts dominate. No Embree.

## 6. Mesh repair

- Rust: no mature full repair crate found. `mesh-repair` 0.2.0 is yanked. manifold-rust has orientation repair, winding-number solid rebuild and an exact self-intersection check. baby_shark has voxel remesh (robust but loses detail, Inferred).
- admesh (C, STL only): GPL-2.0-or-later (`src/stl.h` header, https://raw.githubusercontent.com/admesh/admesh/master/src/stl.h). Steps: connect facets, remove degenerates, fill holes, fix normal directions. No new development. Good cheap first pass to translate.
- MeshFix 2.1: GPL-3.0-or-later or commercial. Holes, self-intersections, non-manifold. Keeps only the largest component by default, which would delete supports or multi-part models. https://github.com/MarcoAttene/MeshFix-V2.1
- CGAL: GPL-3.0+/LGPL-3.0+ per package, or commercial. C++ header library. https://www.cgal.org/license.html
- libigl: mainly MPL-2.0; its `copyleft` folders carry GPL/AGPL. https://libigl.github.io/license/ . Fast winding numbers: https://github.com/GavinBarill/fast-winding-number-soups (licence Unverified).
- Algorithms to implement (citations Unverified, papers not read): advancing-front hole filling (Liepa 2003); generalized winding numbers (Jacobson 2013); fast winding numbers (Barill 2018).

**Pick:** own repair pipeline in Rust, staged and visible as graph nodes: weld vertices, drop degenerates, orient, fill holes, then an opt-in winding-number remesh for self-intersections.

## 7. Import and export

| Format | Read | Write | Notes |
|---|---|---|---|
| STL | stl_io 0.11.1 (2026-12-03, MIT), ASCII+binary | stl_io binary only | write ASCII ourselves |
| OBJ | tobj 4.0.5 (2026-08-02, MIT); MTL; fan triangulation only | tobj docs list no writer; write our own | |
| PLY | ply-rs-bw 4.0.1 (2026-07-24, MIT), ASCII+binary | same | ply-rs 0.1.3 is from 2020; serde-ply 0.2.2 is the alternative |
| FBX | ufbx 0.11.8 (2026-12-13, MIT OR Unlicense), binds C | see below | |
| 3MF | see below | | zip 9.10.1 (MIT), quick-xml 0.43.0 (MIT) |
| AMF | no crate found | own, on quick-xml + zip | csgrs lists AMF import/export |
| G-code | gcode 0.7.0 (2026-04-02, MIT OR Apache-2.0) | own writer | parser is syntax only; dialect meaning is ours |

gcode-nom 0.7.0 (MIT) has very low use. Sources: https://docs.rs/stl_io/latest/stl_io/ , https://docs.rs/tobj/latest/tobj/ , https://docs.rs/ply-rs-bw/latest/ply_rs_bw/ , https://docs.rs/gcode/latest/gcode/

### 7.1 3MF

Published specs: Core 1.3.0/1.4.0, Production, Slice 1.0.2, Beam Lattice 1.2.0, Materials 1.2.1, Volumetric 1.0.0, Boolean, Displacement, Secure Content, Toolpath. https://3mf.io/spec/

| Crate | Version / date | Licence | Extensions | Risk |
|---|---|---|---|---|
| threemf2 | 0.6.0 / 2026-12-16 | MIT OR Apache-2.0 | README table marks read MUST, write OPTIONAL for Production, Beam Lattice, Slice, Materials, Boolean, Displacement, Toolpath. No Volumetric. | 1,004 recent downloads; API unstable for Slice/Materials; Rust 1.89 |
| lib3mf (telecos, pure) | 0.1.7 / 2026-10-23 | MIT | claims Core, Materials, Production, Slice, Beam Lattice, Displacement; lists Volumetric (depth not stated); write depth not stated | README says mostly AI-written; low use; not the C++ lib3mf |
| threemf (hannobraun) | 0.8.1 / 2026-10-20 | 0BSD | author: "Functionality is limited" | core only in practice (Inferred) |

The reference C++ lib3mf is 2.4.1, BSD-2-Clause (https://github.com/3MFConsortium/lib3mf).
**Pick:** threemf2 behind our own importer/exporter interface, with conformance tests; fall back to our own quick-xml code if it blocks. Treat Volumetric as not available.

### 7.2 Writing FBX (it can be done)

- ufbx reads only. Confirmed: https://github.com/ufbx/ufbx
- **ufbx_write** exists (same author): C99, two files, MIT OR Unlicense, binary and ASCII. Marked work in progress; 23 stars. https://github.com/ufbx/ufbx-write . I found no Rust binding.
- **Assimp** has `FBXExporter` with `ExportBinary` and `ExportAscii`, BSD-style licence. https://raw.githubusercontent.com/assimp/assimp/master/code/AssetLib/FBX/FBXExporter.h . Rust route: russimp is archived (2025-11-23) and documents loading only; asset-importer 0.9.0 has an optional export feature (FBX not confirmed), needs CMake 3.22+ and C++17.
- **Blender** exporter: `blender/scripts/addons_core/io_scene_fbx/export_fbx_bin.py:4` and `encode_bin.py:3` are `GPL-2.0-or-later`. Python, binary.
- **fbxcel** 0.9.0 (2022-10-29, MIT OR Apache-2.0), pure: has a binary 7.4/7.5 writer (feature `writer`); no ASCII. https://docs.rs/fbxcel/latest/fbxcel/

Own mesh-only writer (Inferred: small, about 200-400 lines). Facts from Blender:
- Magic `Kaydara FBX Binary\x20\x20\x00\x1a\x00` (`encode_bin.py:23`), then a version number; Blender writes 7400 (`fbx_utils.py:23`).
- Each node: end offset, property count, property byte length (`<3I` below 7500, `<3Q` from 7500), name length byte, name; child lists end with a zero sentinel of header size + 1 (`encode_bin.py:321-396`).
- The last index of each polygon in `PolygonVertexIndex` is bit-inverted (`export_fbx_bin.py:1031-1043`).
- `UnitScaleFactor` sets units (`export_fbx_bin.py:3321`). Pitfall: FBX defaults to cm (Unverified); axis settings also matter.
- Blender notes strict CRC rules tied to the timestamp and writes a fixed time and file id (`encode_bin.py:25-30`).

**Pick:** fbxcel writer with our own mesh node tree (binary). Fallback: bind ufbx_write.

### 7.3 Importing G-code as geometry

Inferred: G-code holds tool paths, not the model. Possible: parse moves (G0/G1/G2/G3, absolute/relative modes, E), rebuild extrusion segments with width and height from slicer comments or from E volume, then show them as lines or bead meshes. The original surface cannot be recovered exactly. Offer it as a read-only "toolpath" node with optional bead or voxel meshing. Binary G-code (.bgcode) support: Unverified.

## 8. Resin output format (outside the listed scope, but blocks resin-first)

- UVtools added Photon P1 and P1 Max profiles in v6.0.2. https://github.com/sn4k3/UVtools/releases/tag/v6.0.2
- The P1 Max file is `.pp1m`: a ZIP with one image per layer (`pw0Img` or `pwszImg`, not PNG) and a resin profile list. Issue #1176: the printer read the factory `default_resin` profile, so a 0.02 mm job ran with 0.05 mm settings and stopped early. A fix was committed 2026-12-20, not yet confirmed. https://github.com/sn4k3/UVtools/issues/1176
- UVtools is AGPL-3.0 (SPDX, https://api.github.com/repos/sn4k3/UVtools/license). Inferred: it is the format reference to translate. Unverified: the user's exact printer and firmware; ask for a known-good `.pp1m` file from Photon Workshop.

## 9. GPU, UI and layer rasterisation

wgpu 31.0.1 (2026-12-05); 30.0.0 (2026-07-01), 30.0.2 (2026-11-12). egui/eframe/egui-wgpu 0.38.1; egui_tiles 0.19.0 (needs egui ^0.38); egui_dock 0.23.0 (^0.38). All MIT/Apache except egui_dock (MIT). Seamwright uses egui/eframe 0.37, egui_tiles 0.18, wgpu 30 (`Seamwright/Cargo.toml:23-47`). Releases: https://github.com/gfx-rs/wgpu/releases . Linux system packages for eframe: Unverified.
**Pick:** eframe/egui 0.38.1 + egui_tiles 0.19 + wgpu 30.

**Size of the job (calculated).** 11520 x 8640 = 99,532,800 pixels, about 95 MiB per 8-bit layer; 4,000 layers = about 398 GB raw. So encode each layer as it is produced and keep few in flight.

**GPU stencil method** (https://www.mattkeeter.com/projects/dlp/ , https://lukeparry.uk/gpu-3d-printing-bitmap-slicer-for-dlp-jetting-using-pyslm/):
1. Disable depth test and culling; clear stencil to 0.
2. Clip the mesh at the slice height.
3. Increment stencil for one face orientation, decrement for the other.
4. Draw where stencil != 0; read the image back.

Limits: the mesh must be watertight with consistent normals; output is capped by the framebuffer size. Neither source gives timings. Inferred pitfalls: request `max_texture_dimension_2d >= 11520` from the adapter or tile; each readback is ~100 MB, under the 256 MiB default `max_buffer_size` but over the 128 MiB storage binding limit when padded or RGBA; 8-bit stencil wraps; a hard stencil edge gives no grey anti-aliasing without MSAA or supersampling, which multiplies memory.

**CPU scanline.** mslicer (GPL-3.0, Rust, https://github.com/connorslade/mslicer): intersect triangles with the plane; for each pixel row sort crossings, use normals for inside/outside, and emit run-length spans straight to the encoder; bucket triangles into height segments (a BVH was slower for the author). It uses wgpu only for preview. It wrote its own PNG encoder because the image library was the bottleneck. https://connorslade.com/projects/mslicer . PrusaSlicer uses AGG anti-aliased scanline fill with a gamma function (`.../libslic3r/SLA/AGGRaster.hpp`) and rasterises layers in parallel with TBB (`SLAPrintSteps.cpp:1655`). I found no published head-to-head benchmark.

**Pick:** CPU scanline with analytic or sub-row anti-aliasing, one layer per task, direct to RLE/PNG. Inferred: simpler, deterministic, testable headless, no texture limit. Add GPU later only if profiling asks. Other Rust resin slicers to read (licences Unverified): https://github.com/vvvlladimir/Encrust , https://github.com/dazeroit/karasu-slicer .

## 10. Task scheduling

- rayon 1.12.0 (2026-04-14), MIT/Apache. Its ThreadPool offers `spawn`, `spawn_fifo`, scopes; no priority or cancel API is listed. https://docs.rs/rayon/latest/rayon/struct.ThreadPool.html
- priority-queue 2.7.0 (LGPL-3.0-or-later OR MPL-2.0; a data structure, not a pool); crossbeam 0.8.5; tokio-util 0.7.20 (MIT, has `CancellationToken`).
- I searched for a priority thread pool with cancellation and found no established choice.

**Pick:** write a small scheduler: fixed workers, a few priority lanes (render, UI, interactive preview, background), crossbeam queues, a per-job cancel token checked between chunks, and a generation number to drop stale results. Inferred pitfalls: a running task cannot be pre-empted, so keep tasks short; a second rayon pool oversubscribes cores, so either run data-parallel chunks as our own tasks or cap the rayon pool; C++ TBB inside Manifold adds a third pool.

## 11. Profiling

| Crate | Version / date | Licence | Notes |
|---|---|---|---|
| tracing | 0.1.45 / 2026-12-14 | MIT | spans |
| profiling | 1.0.18 / 2026-05-04 | MIT OR Apache-2.0 | facade over backends |
| tracy-client 0.19.1 / tracing-tracy 0.12.0 | 2026-11-27 / 2026-08-25 | MIT/Apache-2.0 | targets Tracy 0.15.0; compiles C++ (Inferred); viewer version must match; may broadcast on the LAN |
| puffin 0.20.0 / puffin_egui 0.30.0 | 2026-03-18 | MIT OR Apache-2.0 | egui ^0.33 only |
| superluminal-perf | 0.4.0 / 2025-05-07 | MIT OR Apache-2.0 | Windows only; no-op elsewhere |

https://github.com/nagisa/rust_tracy_client . Seamwright has its own crate `seamwright-prof` (named, nested scope timers, feature `profile`, empty when off; GPL-3.0-only; `Seamwright/src/seamwright-prof/Cargo.toml`).
**Pick:** our own scope macro (start from seamwright-prof) with an in-app panel, forwarding to tracy-client behind a feature. This meets "see exactly how long a scope takes" without an external viewer.

## 12. Incremental computation

salsa 0.29.0 (2026-12-16, Apache/MIT): memoised pure queries over inputs. comemo 0.5.1 (2026-01-29, MIT/Apache): constrained memoisation. https://github.com/salsa-rs/salsa , https://docs.rs/comemo/latest/comemo/
**Pick:** neither. Inferred: the node graph is already the dependency graph. Give each node a key = hash(operation, version, parameters, input keys); cache outputs in an LRU with a memory budget; store meshes as immutable `Arc`s. This gives history scrubbing and reordering directly.

## 13. Scripting and automation

| Crate | Version / date | Licence | Notes |
|---|---|---|---|
| rhai | 1.27.0 / 2026-10-21 | MIT OR Apache-2.0 | pure; AST interpreter (slow for heavy loops) |
| mlua | 0.12.3 / 2026-11-22 | MIT | binds Lua/Luau; `vendored` builds from C; sandbox only with Luau |
| pyo3 | 0.30.1 / 2026-10-14 | MIT OR Apache-2.0 | embedding needs a Python shared library on the user machine |
| wasmtime | 52.0.1 / 2026-12-22 | Apache-2.0 WITH LLVM-exception | component model with WIT `bindgen!`; heavy dependency |
| rmcp | 3.17.0 / 2026-12-22 | Apache-2.0 | official MCP SDK; Seamwright uses `rmcp = "3"` |

**Pick:** one serialisable command registry (name, parameter schema, handler) that UI, tests, MCP (rmcp) and scripts all call. Embed rhai first. Python users can drive it over MCP or a local protocol. Consider wasmtime plugins later.

## 14. Licence effects

Local licence files: PrusaSlicer, OrcaSlicer, pancakeslicer `LICENSE` = AGPL-3.0 text; Seamwright = GPL-3.0 text with `license = "GPL-3.0-only"` (`Cargo.toml:19`); Blender = GPL; support-fins = MIT. PrusaSlicer headers say "AGPLv3 or higher" (`src/libslic3r/CMakeLists.txt:6`); I did not check Orca, pancakeslicer or UVtools headers.

Exact text, GPL-3.0 section 13 (`Seamwright/LICENSE:554-561`):
> Notwithstanding any other provision of this License, you have permission to link or combine any covered work with a work licensed under version 3 of the GNU Affero General Public License into a single combined work, and to convey the resulting work.  The terms of this License will continue to apply to the part which is the covered work, but the special requirements of the GNU Affero General Public License, section 13, concerning interaction through a network will apply to the combination as such.

AGPL-3.0 section 13 has the mirror permission (`PrusaSlicer/LICENSE:553-559`), and its first paragraph requires a modified version that users interact with over a network to offer them the source (lines 542-551).

gnu.org (via summary): the FAQ says each licence "explicitly permits linking with code under the other license", and "translation of a work is considered a kind of modification" (https://www.gnu.org/licenses/gpl-faq.html). The licence list says the two are not strictly compatible (you cannot relicense one as the other) but can be combined as separate modules (https://www.gnu.org/licenses/license-list.html). Apache-2.0, Boost, Expat are GPL-3.0 compatible; MPL-2.0 is compatible through its section 3.3.

**Result (my reasoning, not legal advice):**
1. Rust translated from AGPL-3.0 code stays AGPL-3.0. It cannot become GPL or MIT.
2. Code taken from Seamwright stays GPL-3.0-only unless its copyright holder relicenses it (Inferred: if the user holds all copyright in it, they can; confirm).
3. Blender's GPL-2.0-or-later code is taken under GPL-3.0.
4. The program is then a combined work distributed under **AGPL-3.0**, with some files GPL-3.0-only. License our own new files AGPL-3.0-or-later (or -only). The combination as a whole cannot move to a later version while GPL-3.0-only files remain.
5. MIT, Apache-2.0, BSL-1.0, MPL-2.0 parts keep their notices. For priority-queue choose MPL-2.0. GPL-2.0-only code would be incompatible.
6. Inferred: the network clause matters if the MCP/automation server is reachable remotely; bind to localhost by default and provide a source link.
Keep a per-file SPDX header and a third-party notice file from the first commit.

## 15. Recommended picks

| Need | Pick |
|---|---|
| Booleans / clearance | manifold-csg behind a trait; SDF offset for tolerance |
| SDF / hollowing | own narrow-band grid + fast-surface-nets |
| 2D boolean/offset | i_overlay (clipper2-rust where Clipper semantics matter) |
| Segment Voronoi | boostvoronoi (+ centerline) |
| BVH / rays | parry3d |
| Repair | own staged pipeline |
| STL / OBJ / PLY | stl_io / tobj + own writer / ply-rs-bw |
| FBX | ufbx (read), fbxcel writer (write) |
| 3MF / AMF | threemf2 / own quick-xml + zip |
| G-code | gcode parser + own writer |
| GPU / UI | wgpu 30, egui 0.38.1, egui_tiles 0.19 |
| Layer raster | CPU scanline |
| Scheduling | own priority scheduler |
| Profiling | own scopes + tracy-client |
| Incremental | own content-hashed node cache |
| Scripting / MCP | command registry + rmcp, rhai |
| Licence | AGPL-3.0 |

## UNREACHED

- No crate was built or benchmarked. Build burdens come from READMEs.
- Source of the listed crates was not read; capability claims are the authors'.
- Papers (Liepa, Jacobson, Barill) not read.
- PrusaSlicer, OrcaSlicer, pancakeslicer, Blender, Seamwright: only the lines cited above.
- gnu.org pages and crates.io: only WebFetch summaries, not exact text.
- cavalier_contours, centerline and several small crates: no docs beyond crates.io metadata or a README summary.

## Open questions

- Is a C++ toolchain (cmake, TBB) acceptable as a build requirement?
- Does the user own all of Seamwright, and may it be relicensed?
- Which printer and firmware exactly, and can they supply a `.pp1m` from Photon Workshop?
- Is AGPL-3.0 acceptable as the program licence?

## Decisions I made

- Wrote one file, not numbered parts.
- Added section 8 (printer file format) although not asked, because resin-first depends on it.
- Recommended CPU rasterisation without a benchmark.
- Exceeded the 3,000-word target slightly to keep tables complete.
