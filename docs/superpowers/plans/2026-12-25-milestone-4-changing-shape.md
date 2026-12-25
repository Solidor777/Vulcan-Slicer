# Milestone 4, "Changing the shape": implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: use parallel-subagent-development with this plan's Lanes section. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** you hollow a model, drain it, cut one model with another so that they fit, attach, split, skin, paint and rebuild models, and each of these stays a step you can edit, move or switch off.

**Architecture:** one new crate, `vulcan-shape`, does the work on volumes: a distance grid copied from Encrust, and booleans by the C++ library Manifold. New steps in `vulcan-ops` call it. `vulcan-geom` gains what everything shares: a number per face that says which step made it, places on a surface, painted areas and skins. `vulcan-graph` gains bodies of more kinds, spare pieces, an input that names a model, and attached models. Slicing, checks, export and the 3D view read the same bodies and the same skin.

**Tech Stack:** Rust 1.99.0 (edition 2024), egui 0.38.1, wgpu 30.0.2, rmcp 3.17, parry3d 0.31, glam 0.34. New: `manifold-csg = "=0.5.1"` with `default-features = false` (it builds C++ Manifold 4.0.0 and needs git, cmake, a C++ compiler and, the first time, the network).

**Spec:** `docs/superpowers/specs/2026-12-25-milestone-4-changing-shape-design.md` ("the design"). Section numbers below refer to it. An implementer reads the sections its task names.

**Execution method:** parallel, owned by the running session

**The request it serves:** the owner asked for "Hollowing models", "Adding drain holes to models", "creating infill", "Boolean operations with optional tolerance ranges", "Attaching models to each other at specific points", "Model repair", the cut tool, and "skin options as well, for both FDM and SLA".

**Approval:** by the running session on 2026-12-25 under the owner's standing instructions, together with the new library `manifold-csg` and the departures at the end. Reason: every task traces to a request quoted above; the departures either follow from the code as it is or keep one step from waiting for itself, and each lost comfort is said to the person in a sentence. Changed in the review: the trial in CI does not hold Task 6 (see the stops), and `over_mm` of the exact way grows with the clearance.

## Global Constraints

These go into every brief.

**Code**
- Crates live in `src/vulcan-*`. New files start with `// SPDX-License-Identifier: AGPL-3.0-only`. Only `vulcan-ui` and `vulcan` may use egui.
- Lengths are millimetres (`f64`; mesh corners and the description of supports `f32`), angles radians, times seconds. Each physical value states its unit in its name or doc comment.
- A step is a pure function: same inputs and settings, same bytes, on any worker count. The order of a `HashMap` never reaches a result.
- Heavy work runs on `vulcan-task`. No rayon: a copied rayon loop becomes `TaskContext::map_chunks` or `for_chunks_mut`. Functions that loop over a mesh, layers or supports take `&TaskContext` and return `Err(Cancelled)` when stopped.
- Every public item has a doc comment. Comments describe the code as it is: no plan, task, date, past version or project document, also not in names and texts. Cite the source of each algorithm and why it was chosen.
- A step that makes new meshes writes them in the model's imported coordinates, with `placement` equal to `Bodies::frame`. Every part, cavity and infill body stands so until a Supports step lifts it; support bodies have a placement of their own.
- Test bodies live in sibling files: `#[cfg(test)] mod tests;` with the body in `<stem>/tests.rs`. A helper for tests is behind `#[cfg(test)]` or in a `tests/` folder.
- No lint is silenced. No dead code: a copied function that nothing calls goes.
- A text shown to a person is one plain sentence: a `Message` below the window, `define_texts!` in it. Changes to the project go through commands; a drag is one `GestureId`.
- Build paths with `std::path`. All runs on Windows, macOS and Linux.
- Delete files with `vulcan_io::recycle`, in tests too.
- No guard against input the product cannot send, no feature the task does not name, no reading of project or profile files that earlier milestones wrote (nothing is released).

**Copying**
- The source is Encrust at commit `47b062e8` (AGPL-3.0-only; paths inside its `crates/`), read-only; the clone is `temp/milestone-0/encrust`. Its own rule files do not apply here.
- Copy with `git -C <clone> show 47b062e8:<path> > <target>`. Do not retype or read whole files: copy, rename, compile, and read only where the compiler or a cut leads you.
- Copied files get the AGPL line and `// Copyright (c) Encrust contributors`. Encrust's comments cite its own documents ("ADR 0325", `docs/design/...`): replace each by the reason itself. `Scalar` is `f32`, `FastMap` is `HashMap`.
- Copy only tests of behaviour this plan names.
- One provenance row per copied file goes to `temp/provenance/task-<n>.md`: `| target | origin, path, commit, "changed" or "translated" | licence |`.

**Working in the shared tree**
- Several agents work in this tree at once. Write only the files your task names. Commit nothing. Do not touch the root `Cargo.toml`, a crate's `Cargo.toml` or `Cargo.lock` (only Task 1 does); if something is missing there, report it.
- Run cargo only like this, from the repository root, with your lane's letter in the folder and after `--cfg`, the same way every time so that earlier builds are reused:
  `CARGO_TARGET_DIR=target/lanes/a RUSTFLAGS="--cfg lane_a --check-cfg cfg(lane_a,lane_b,lane_c,lane_d)" node scripts/limited-cargo.mjs cargo test -p vulcan-graph -j 3`
- Below, "test `crate`" means that command for that crate. Expected: exit code 0 and every test passing. "clippy `crate`" means the same form with `cargo clippy -p <crate> --all-targets -j 3 -- -D warnings -D missing-docs`; expected: exit code 0.
- Change an existing file in steps that each compile, since other lanes build on it at the same time. If a file of another lane does not compile, wait two minutes and try again; do not touch it.
- The first build of a lane compiles the C++ library and takes a few minutes. It needs `git`, `cmake` and a C++ compiler, which this machine has.
- A line `#[cfg(lane_a)] pub mod x;` hides a module from the other lanes while it is written. The session adds and strips these lines. Leave them alone.
- Format with `rustfmt --edition 2024 <your files>`; `cargo fmt` would rewrite other lanes' files.
- No `grep`, `sed` or heredocs in the shell; use the Grep and Read tools. Delete with `trash`. Scratch files go in `temp/`.
- Before you write a test, run the new behaviour once end to end and put what it gave into your report. Then write the tests your task names, no more. Each fails without the code it covers. A test that needs a finished step or job waits for it and never assumes it.
- Models and print files stay in `reference-samples/`. No name, setting or value out of a print file goes into code, tests or documents.

## Review Focus

1. **A cavity must not be filled by shells that overlap.** Slicing adds windings: where two shells of one model overlap, one cavity shell takes away only one of them and the hollow prints solid. Hollow joins such shells first (Task 9).
2. **Supports must not move a hole.** Standing a block on supports, or the model attached to it, leaves the cut of a boolean where it was (Task 8).
3. **Both halves of a cut stay together** when the Cut step, or a step before it, is dragged to another place (Task 8).
4. **A tip never lands on a surface another step made:** a tip beside a new drain hole stays outside or is lost (Task 17).
5. **A step after a skin keeps it:** a skinned model that is cut keeps its texture where it had it, and the cut face is smooth (Task 17).

## Lanes

Review timing of every group: phase end.

| Task | Lane | Wave | Writes | Waits on | Group | Risky |
|---|---|---|---|---|---|---|
| 1 Crate, library, solids | a | 1 | root cargo files, `src/*/Cargo.toml`, `vulcan-shape/src/{lib,solid*}`, `scripts/check-crate-deps*`, `README.md` | none | Base | yes |
| 2 Face numbers and shared data | b | 1 | `vulcan-geom/src/{lib,mesh*,spot,anchor*,buckets*,faces*,paint,skin,surface*}`, `vulcan-io/src/mesh_file*`, `vulcan-support/src/`, `vulcan-graph/src/{value,schema,eval/key,project/values,project/manifest}*`, and every place outside that builds a `Spot` | none | Base | yes (files) |
| 3 Trapped resin | c | 1 | `vulcan-resin/src/checks*` | none | Print | no |
| 4 Bodies, spare pieces, reading a model | a | 2 | `vulcan-graph/src/{bodies,step,frames,scene}.rs`, `vulcan-graph/src/eval*`, `src/vulcan-ops` (signatures), `vulcan-support/src/{placed,rules,branch}*`, callers of `Evaluator::parts` in `vulcan-cmd/src` and `vulcan-ui/src/view3d/scene.rs` | 2 | Base | yes |
| 5 Distance grid | b | 2 | `vulcan-shape/src/distance*`, `temp/m4/readings/distance/` | 1, 2 | Volumes | yes |
| 6 Preparing solids, and the exact larger cutter | d | 2 | `vulcan-shape/src/{solid*,larger*}`, `vulcan-geom/src/repair.rs` and `repair/orient*` (visibility only), `temp/m4/readings/larger/` | 1, 2 | Volumes | yes |
| 7 Paint and skin functions | c | 2 | `vulcan-geom/src/{paint*,skin*}` | 2 | Skin | no |
| 8 Order, halves, attached models | a | 3 | `vulcan-graph/src/{scene,copies,frames}*`, `vulcan-graph/src/eval/tests.rs`, `vulcan-cmd/src/objects/place.rs` | 4 | Base | yes |
| 9 Hollowing | b | 3 | `vulcan-shape/src/hollow*`, `temp/m4/readings/hollow/` | 5, 6 | Volumes | yes |
| 10 Plane cut, and larger from the grid | d | 3 | `vulcan-shape/src/{plane*,larger*}` | 5, 6 | Volumes | no |
| 11 Skins on outlines and meshes | c | 3 | `vulcan-geom/src/{outlines*,skin*}`, `SolidToCut` literals in `vulcan-cmd` and `vulcan-support` | 7 | Skin | yes |
| 12 Steps: Hollow, Boolean, Cut, Other piece | a | 4 | `vulcan-ops/src/{lib,made,hollow*,boolean*,cut*,other_piece*}` | 8, 9, 10 | Steps | yes |
| 13 Patterns | b | 4 | `vulcan-shape/src/infill*` | 6, 9 | Volumes | no |
| 14 Repair keeps numbers; Rebuild | c | 4 | `vulcan-geom/src/{repair*,weld*}`, `vulcan-shape/src/rebuild*` | 5, 11 | Volumes | no |
| 15 Holes and plugs | d | 4 | `vulcan-shape/src/holes*` | 6, 9 | Volumes | no |
| 16 Steps: Drain holes, pattern, Rebuild | a | 5 | `vulcan-ops/src/{holes*,hollow*,repair*,boolean*}` | 12 to 15 | Steps | no |
| 17 Steps: Skin, and the painted rule | b | 5 | `vulcan-ops/src/{skin*,paint*,supports*,edit_supports*}`, `vulcan-support/src/{find*,rules*,edit*,placed*}`, `vulcan-profile/src/support.rs` | 11, 12 | Skin | yes |
| 18 Slicing, checks, export | c | 5 | `vulcan-cmd/src/{slice*,checks*,files/export*,mesh_facts.rs,problems*,engine.rs}` | 3, 11, 12, 14 | Print | yes |
| 19 Commands: boolean, cut, attach | d | 5 | `vulcan-cmd/src/shape.rs`, `vulcan-cmd/src/shape/{combine,cut,tests}.rs`, `vulcan-cmd/src/objects/` | 8, 12 | Commands | no |
| 20 Commands: holes, paint, places | a | 6 | `vulcan-cmd/src/shape.rs`, `vulcan-cmd/src/shape/{holes,paint,places,tests}.rs` | 16 to 19 | Commands | no |
| 21 Ghosts, skinned meshes, lost places | b | 6 | `vulcan-cmd/src/{ghosts*,skinned*,attached*,engine.rs,problems*}`, `vulcan-cmd/src/supports/ghost*`, `vulcan-cmd/src/control*`, `src/vulcan-mcp` | 16 to 19 | Commands | no |
| 22 Settings and lists in the window | b | 7 | `vulcan-ui/src/{properties*,editors*,asks*,builtin_tree,shell_mod,sections}.rs`, `vulcan-ui/src/{shape/,lists/,support/cards.rs}` | 20, 21 | Window | no |
| 23 View: Cut, Drain hole, skins, tools | a | 7 | `src/vulcan-ui/src/view3d/`, `src/vulcan-render` | 20, 21 | Window | yes |
| 24 View: Attach, Paint | a | 8 | `src/vulcan-ui/src/view3d/`, `vulcan-ui/src/{builtin_tree,asks}.rs` | 22, 23 | Window | no |
| 25 The window joined, the whole way | a | 9 | `src/vulcan-ui`, `src/vulcan/tests/` | 24 | Window | no |
| 26 End run and documents | session | 10 | `docs/`, `.claude/` | all, reviews, full test run | Window | no |

Shared resources, one at a time, by the session: a timing run (the readings, Task 26) and the running Vulcan window (Task 26). Longest chain: 2, 4, 8, 12, 17, 20, 23, 24, 25, 26. Tasks 6 and 10 both write `larger*`, 12 and 16 both write `hollow*` and `boolean*`; they stand in different waves.

| Stop | Where | Kind |
|---|---|---|
| 1 The library in CI on three systems, once the branch is pushed: with the owner's word for an early push, or at the end of the milestone | before `pnpm gate:push` counts as done; holds no lane | stops nothing |
| 2 Readings 2, 3, 4 | before Tasks 9 and 10 | stops this lane, waits for the running session |
| 3 Reading 5 | before Task 12 | stops this lane, waits for the running session |

If stop 1 is red on macOS or Linux because a runner lacks a tool, the session adds the install step to `.github/workflows/ci.yml` and its entry to `scripts/gates.toml`. If the three results differ, the session decides anew on section 7 of the design, which rests on equal results.

**Lines the session adds before each wave** (and strips to plain lines afterwards):

| Wave | File | Lines |
|---|---|---|
| 2 | `vulcan-shape/src/lib.rs` | b: `pub mod distance`; d: `pub mod larger` |
| 3 | `vulcan-shape/src/lib.rs` | b: `pub mod hollow`; d: `pub mod plane` |
| 4 | `vulcan-shape/src/lib.rs` | b: `pub mod infill`; c: `pub mod rebuild`; d: `pub mod holes` |
| 5 | `vulcan-ops/src/lib.rs` | a: `mod holes`, its line in `register` and in `TEXTS`; b: `mod skin`, `mod paint`, their lines |
| 5 | `vulcan-cmd/src/lib.rs` | d: `pub mod shape` |
| 6 | `vulcan-cmd/src/lib.rs` | b: `mod ghosts`, `mod skinned`, `mod attached` |
| 7 | `vulcan-ui/src/lib.rs` | b: `mod shape` |

**After each wave the session:** strips the lane `#[cfg]`s; runs `cargo check --workspace --all-targets` and `cargo fmt --all`; merges `temp/provenance/*.md` into `docs/PROVENANCE.md`; runs `pnpm gate:commit`; commits. After wave 5 it adds `ShapeMod` to the program's list of mods in `vulcan-cmd/src/engine.rs`. After wave 9: one review over all groups, then `pnpm gate:push`, then Task 26.

## What the readings decide

Each reading program is a small cargo project of its own under `temp/m4/readings/`, outside the workspace, that uses the crates by path. The builder writes it and runs it on a small shape; the session runs it alone on the machine, on models A, B, C and the large job in `reference-samples/`. Each number is a reading with no pass or fail.

| Reading | Written by | Taken | Rule |
|---|---|---|---|
| 1 Where a hole lands when the cut model has a Place after the boolean: by the frames at the step, and by the frames at both ends | Task 4, its first step | at once, by the builder | The way that puts the hole where the peg stands on the plate is built. Expected (design 3.3): the ends |
| 2 Distance grid: time, peak memory, cells and cell size, with 1 worker and all | Task 5 | after wave 2 | Peak over 8 GB on the large job: the session lowers `MOST_CELLS` before Task 9 |
| 3 The exact larger cutter on one thread: seconds by number of triangles, a ball and a torus, doubling from 500; clearance 0.2 and 1 mm | Task 6 | after wave 2 | The largest count at which both shapes end within 10 s becomes `EXACT_MOST_FACES` |
| 4 The grid's error: for clearance 0.05, 0.2, 0.5, 1, 5 mm and three cell sizes, the smallest and largest true distance on a cube, an L peg, a ball and model A | Task 5 | after wave 2 | Task 10 adds the largest shortfall seen for that ratio of cell to clearance, times 1.5 |
| 5 Hollow: time by stage and peak memory; subtract on model C; the search for a crossing round the cutter | Task 9 | after wave 3 | Goals: 3 s for A and B, 10 s for C, subtract on C 3 s. Over a goal: the session puts one task on the slowest stage before wave 6. The large job has no goal; its time is reported to the owner |
| 6 Skins: time of slicing with and without | Task 11 | after wave 3 | Goal: less than half as much again. Over it: as reading 5 |

## Names every task relies on

These tables go into the briefs of Tasks 4 to 25.

**Coordinates.** *Imported* coordinates are those of the file; every part, cavity and infill mesh is in them. *Sized* coordinates are imported ones times `StepCall::size`, axis by axis: the model in plate millimetres, not turned. Work with lengths happens there; results go back by dividing. *Plate* coordinates come by `Bodies::frame`.

**Kinds of step.** All stand before the supports.

| Kind | Settings of its own |
|---|---|
| `step.hollow` | `mark`; `wall`: mm, 2, from 0.3 to 20; `pattern`: `none`, `honeycomb`, `grid`, `struts`, starts at `none`; `cell`: mm, 8, from 3 to 50; `amount`: percent, 25, from 5 to 90 |
| `step.holes` | `mark`; `holes`: items of kind `hole` with `spot`; `width`: mm, 3, from 0.5 to 20; `round`: yes; `sides`: 6, from 3 to 12; `plug`: no |
| `step.boolean` | `mark`; `do`: `join`, `subtract`, `intersect`, starts at `subtract`; `clearance`: mm, 0, from 0 to 5. Input `with`: a model |
| `step.cut` | `mark`; `at`: point, imported; `normal`: direction of length 1, imported, starts at +Z; `keep`: `this` (the side the normal points away from), `other`, `both`, starts at `both` |
| `step.other_piece` | none |
| `step.skin` | `pattern`: `classic`, `perlin`, `billow`, `ridged`, `cells`, `ripple`; `where`: `outside`, `holes`, `both`, `painted`, starts at `both`; `depth`: mm, 0.2, from 0.01 to 2; `point`: mm, 0.3, from 0.1 to 5; `feature`: mm, 1, from 0.1 to 50; `detail`: 4, from 1 to 8; `roughness`: 0.5, from 0 to 1; `wave`: mm, 2, from 0.2 to 50; `shift`: percent, 50, from 0 to 100; `every`: mm, 0.2, from 0.05 to 10; `first_layer`: no; `seed`: whole number, 1; `paint`: items (below) |
| `step.repair` | as now, and `rebuild`: no; `fineness`: mm, 0.1, from 0.02 to 1 |
| `step.supports` | as now, and `paint`; a rule kind `painted` with the settings all rules share and none beside |

**Items in `paint`:** `stroke` with `spots` (list of spots), `size` (the width of the brush, mm, 5, from 0.2 to 100), `erase` (no); `fill` with `spot`, `angle` (30 degrees, from 1 to 180), `erase`. Later items lie over earlier ones.

**On `scene.model`:** `attach`: items of kind `point`, at most one, with `here` (spot on this model), `there` (spot on the parent), `turn` (radians, 0), `distance` (mm, 0, from -100 to 100). The parent is the setting `parent` as now.

**`mark`** is the number the step's new faces carry. `scene::insert_step` sets it to the step's id when it is 0; a copy of a step keeps it, so that places stay valid after [Separate]. It is not shown in the window.

**A tool** is a model that a Boolean step that is on, in a model that exists, names as `with`. Nothing stores this.

---

## Wave 1

### Task 1: Crate, library, solids

**Files:** root `Cargo.toml`, `Cargo.lock`; `src/*/Cargo.toml`; `scripts/check-crate-deps.mjs` and its test; `README.md`; create `src/vulcan-shape/{Cargo.toml,src/lib.rs,src/solid.rs,src/solid/tests.rs}`. **Read:** sections 5, 7; `temp/m4/briefs/trial-manifold-report.md`, and `temp/m4/trial-manifold/csg/` for calls that compile. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_shape
pub enum ShapeError { Cancelled, NotClosed, Refused(String) }  // thiserror; From<Cancelled>. Refused: the library's own word for it
pub struct FaceFrom { pub solid: u32, pub body: u32, pub face: u32 }  // the tag of the solid, the body's index in it, the face of that body's mesh
pub enum PieceKind { Part, Cavity, Infill }
pub struct Piece { pub kind: PieceKind, pub mesh: Mesh, pub from: Vec<Option<FaceFrom>> }  // None: a face that no input had
// vulcan_shape::solid
pub struct Solid;  // a closed solid whose faces know where they came from
impl Solid {
    pub fn of_closed(tag: u32, mesh: &Mesh, task: &TaskContext) -> Result<Solid, ShapeError>;  // one closed mesh, all shells the right way round, none overlapping
    pub fn join(&self, other: &Solid, task: &TaskContext) -> Result<Solid, ShapeError>;
    pub fn subtract(&self, other: &Solid, task: &TaskContext) -> Result<Solid, ShapeError>;
    pub fn intersect(&self, other: &Solid, task: &TaskContext) -> Result<Solid, ShapeError>;
    pub fn is_empty(&self) -> bool;
    pub fn volume_mm3(&self) -> f64;
    pub fn mesh(&self) -> (Mesh, Vec<Option<FaceFrom>>);
}
```

- [ ] The crate in the form of `vulcan-support`: `vulcan-prof`, `vulcan-task`, `vulcan-geom`, `glam`, `thiserror`, `manifold-csg`; `profile` feature passed down; `doctest = false`. In the root manifest `manifold-csg = { version = "=0.5.1", default-features = false }`.
- [ ] `ALLOWED_WORKSPACE_DEPS` and the manifests: `vulcan-shape` may use `prof`, `task`, `geom`; `vulcan-ops` and `vulcan-cmd` may also use `vulcan-shape`; `vulcan-geom` gets `serde_json` as a dev-dependency if it has none. No other crate gets anything new in this milestone.
- [ ] `Solid`: the mesh goes in with `MeshGL::new_with_options`, one run per body under an id from `reserve_ids`, face ids 0, 1, 2 and so on; `merge(0.0)`; `Manifold::from_meshgl`. A refusal as not manifold is `NotClosed`, any other is `Refused`. The mesh comes back by `to_meshgl64`, its corners rounded to `f32` and equal ones joined; `run_index`, `run_original_id` and `face_id` give `from`.
- [ ] Cancelling: the library stops through its `ExecutionContext`, which goes on the *result* of a boolean. While a call runs, a thread inside `std::thread::scope` asks `task.check()` every 10 ms and cancels the context.
- [ ] README, "Working on it": building needs git, cmake and a C++ compiler (Visual Studio Build Tools, Xcode command line tools, or gcc or clang) and, the first time, the network; a prebuilt library can be named in `MANIFOLD3D_LIB_DIR`.
- [ ] Tests: `a_peg_leaves_its_hole_and_each_face_names_its_source` (a 20 mm cube minus a 6 mm cube through it turned by 0.3 rad: the volume is that of the two shapes' own arithmetic within 1e-3; every result face lies in the plane of the face it names within 1e-4 mm); `a_fixed_boolean_gives_the_same_bytes_on_every_system` (a 64-sided cylinder minus a turned cube, both built in the test without `sin` or `cos`: corners from whole numbers divided by 1024; `Mesh::hash()` equals the constant that the first run printed); `a_cancelled_boolean_stops` (a task cancelled before the call gives `Cancelled`).

**Done when:** test and clippy `vulcan-shape` pass; `pnpm run test:scripts` passes; `cargo check --workspace --all-targets` in the lane form gives exit code 0.

### Task 2: Face numbers and shared data

**Files:** as in the Lanes table. `buckets*` moves from `vulcan-support` to `vulcan-geom` with its provenance row. Outside its crates this task only adds the new field where a `Spot` or `Value::Spot` is built or matched: find them with the Grep tool, pattern `Spot \{`, in `src/`. **Read:** sections 3.2, 4.6, 4.7, 5. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_geom
pub struct Mesh { pub vertices: Vec<Vec3>, pub faces: Vec<[u32; 3]>, pub origins: Vec<u32> }  // origins: which step made each face; empty when every face is 0, the imported surface
impl Mesh { pub fn with_origins(self, origins: Vec<u32>) -> Mesh; pub fn origin(&self, face: usize) -> u32; }
pub const INSIDE: u32 = 1 << 31;  // set in the number of a face that lies on the wall of a hollow
pub struct Spot { pub at: DVec3, pub facing: DVec3, pub origin: u32 }
pub struct FaceSet;  // faces of one mesh as sorted runs; serde
impl FaceSet { pub fn all(count: usize) -> FaceSet; pub fn of(faces: impl Iterator<Item = u32>) -> FaceSet;  // rising
    pub fn contains(&self, face: u32) -> bool; pub fn is_empty(&self) -> bool;
    pub fn carried(&self, from: &[Option<u32>]) -> FaceSet; }  // the faces whose source is in the set
pub struct Buckets<T>;  // as it was in vulcan_support
// vulcan_geom::anchor
pub const REACH_MM: f64 = 0.5; pub const FACING_DEG: f64 = 30.0; pub const HELD_MM: f64 = 0.05;
pub enum AnchorState { Held, Moved { by_mm: f32 }, Lost }
pub struct Surface<'a> { pub mesh: &'a Mesh, pub tree: &'a SurfaceTree }  // in imported coordinates
pub struct Found { pub body: usize, pub face: u32, pub spot: Spot, pub off_mm: f64 }
pub fn find(bodies: &[Surface<'_>], spot: &Spot, size: DVec3) -> Option<Found>;  // the nearest face with the spot's origin within REACH_MM (times size) and FACING_DEG
pub fn state(found: Option<&Found>) -> AnchorState;  // Held up to HELD_MM
// SurfaceTree::nearest takes one more argument: origin: Option<u32>, only faces with that number
// vulcan_geom::paint; serde
pub enum PaintMark { Stroke { spots: Vec<Spot>, radius_mm: f64, erase: bool }, Fill { spot: Spot, angle_deg: f64, erase: bool } }
pub struct Painted { pub marks: Vec<FoundMark> }  // sized coordinates; later marks lie over earlier ones
pub enum FoundMark { Balls { balls: Vec<(Vec3, Vec3)>, radius_mm: f32, erase: bool }, Faces { faces: FaceSet, erase: bool } }  // a ball: its middle and the direction the surface faces there
// vulcan_geom::skin; serde and PartialEq
pub enum Pattern { Classic, Perlin, Billow, Ridged, Cells, Ripple }
pub struct SkinSettings { pub pattern: Pattern, pub depth_mm: f32, pub point_mm: f32, pub feature_mm: f32, pub detail: u32, pub roughness: f32, pub wave_mm: f32, pub shift: f32, pub every_mm: f32, pub first_layer: bool, pub seed: u64 }  // shift: a share of a wave
pub struct Calm { pub at: Vec3, pub radius_mm: f32 }  // sized: no skin within the radius, full skin 0.5 mm further out
pub struct Skin { pub settings: SkinSettings, pub size: DVec3, pub middle: Vec3, pub half_width_mm: f32, pub faces: FaceSet, pub paint: Option<Painted>, pub calm: Vec<Calm> }
// middle, half_width_mm: the middle of the model's box and half its longer side across the upright axis, sized. faces: the faces of the body's mesh that may have a skin
// vulcan_graph
pub enum Value { /* as now */ Spot { at: DVec3, facing: DVec3, origin: u32 } }
```

- [ ] `Mesh::hash` covers `origins` only when it is not empty, so that the hash of an imported mesh stays what it is. `bytes` counts them. The mesh file gets a section `ORIG`, written only when there are any, in the form of `FACE`.
- [ ] `Value::Spot`: `origin` in the key and in the project's JSON; over control and MCP it may be left out and is then 0. A project's `VERSION` and `OLDEST_READER` become 4.
- [ ] Supports use the shared places: the constants `SPOT_REACH_MM`, `SPOT_FACING_DEG` of `vulcan_support::edit` and `REACH_MM`, `HELD_MM` of `vulcan_ops::edit_supports` go, and `anchor`'s take their place. `EditState` stays, since it also counts how many supports of an edit are lost. A tip a rule finds takes the number of its face; `find_tip`, `names` and `follow_tip` compare numbers too.
- [ ] The data types above carry their doc comments here; their functions come in Task 7.
- [ ] Tests: `numbers_are_part_of_a_mesh_and_read_back_from_its_file` (a cube with numbers: another hash than without, equal after the file; a cube without: the hash it had, taken from the test before the change); `a_place_is_looked_for_only_on_its_own_surface` (a cube whose +X face has number 7: a spot with number 0 0.2 mm from that face's edge on top is held on top; the same spot asked on +X with number 0 is lost, with number 7 held); `a_place_says_how_far_it_moved` (the top 0.03, 0.3 and 0.8 mm higher: held, moved by 0.3, lost); `a_set_of_faces_follows_its_faces` (faces 2, 3, 9 through a source list).

**Done when:** test and clippy pass for `vulcan-geom`, `vulcan-io`, `vulcan-support`, `vulcan-graph`, `vulcan-ops` and `vulcan-cmd`, and `cargo check --workspace --all-targets` gives exit code 0.

### Task 3: Trapped resin

**Files:** `vulcan-resin/src/checks.rs`; create `vulcan-resin/src/checks/pockets.rs`; `vulcan-resin/src/checks/tests.rs`. **Read:** section 4.2 ("Trapped resin"). **Source:** `core-supports/src/trapped.rs`.

**Produces:**
```rust
// vulcan_resin::checks
pub struct Pocket { pub layer: u32, pub at_mm: [f64; 2], pub volume_mm3: f64 }  // layer: its lowest; at_mm: inside it there, from the screen's lower left corner, as LooseIsland
pub struct Findings { pub islands: Vec<LooseIsland>, pub cups: Vec<Cup>, pub pockets: Vec<Pocket> }
```

- [ ] A pocket is empty space that no way through empty pixels joins to the outside: not at the sides, not below the first layer, not above the last. Two empty runs of neighbouring layers join where they share a pixel. `Climb::push` keeps the pockets still open upwards and sums their volume; `finish` closes none that reaches the last layer's empty space.
- [ ] Reuse the runs, holes and `Roots` that `pieces.rs` and `cups.rs` already have; take from the source only the rule for joining and closing. Pockets under 5 mm3 are left out. Empty space on the first layer is open where the film is: a hollow with an open bottom is no pocket, but it can be a cup.
- [ ] Memory grows with the pockets that are open, not with the layers.
- [ ] Tests with layers drawn by `raster::draw`: `a_closed_box_traps_its_volume` (outside 12 mm, inside 10 x 10 x 5 mm: one pocket of 500 mm3 within 2 %); `one_hole_at_the_bottom_lets_it_out` (3 mm through the floor: none); `two_chambers_joined_higher_up_are_one_pocket` (one pocket, the sum of both).

**Done when:** test and clippy `vulcan-resin` pass.

## Wave 2

### Task 4: Bodies, spare pieces, reading a model

**Files:** as in the Lanes table. In `vulcan-cmd` and `vulcan-ui` this task only follows the changed signatures; in `vulcan-ops` and `vulcan-support` also what the steps below ask for. **Read:** sections 3.1, 3.3, 3.4. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_graph
pub enum BodyRole { Part, Cavity, Infill, Support }  // saved as part, cavity, infill, support
pub struct Body { pub mesh: Arc<Mesh>, pub placement: DAffine3, pub role: BodyRole, pub skin: Option<Arc<Skin>> }
pub struct Bodies { pub bodies: Vec<Body>, pub spare: Vec<Body>, pub supports: Option<Supports>, pub frame: DAffine3 }  // spare: pieces that are not the model any more, for an Other piece step
pub struct BodyPart { pub mesh: MeshSource, pub placement: DAffine3, pub role: BodyRole, pub skin: Option<Arc<Skin>> }  // what Evaluator::parts gives instead of a tuple
pub enum InputFrom { Step, Model }
pub struct InputDef { /* as now */ pub from: InputFrom }
pub enum PlacementUse { Nothing, Size, SizeAndUp, TurnScaleHeight, Everything }
pub trait ShapeStep { fn reads(&self, settings: &ParamValues) -> PlacementUse; /* rest as now */ }
pub struct StepCall<'a> { /* as now */ pub size: DVec3, pub up: DVec3 }
// size: plate millimetres per unit of each imported axis at the end of the model's steps. up: the plate's upward direction there, in sized coordinates, length 1. A step that does not read them gets (1, 1, 1) and +Z
pub struct PlaceFound { pub item: u32, pub state: AnchorState, pub to: Option<Spot> }  // item: the number of the setting's item; to: where the place was found
pub struct StepOutput { /* as now */ pub places: Vec<PlaceFound> }   // StepInfo gets the same field
// vulcan_graph::scene
pub const HOLLOW, HOLES, BOOLEAN, CUT, OTHER_PIECE, REPAIR, SKIN: &str;  // "step.hollow" and so on, as in the table of kinds
pub fn shape_end(document: &Document, model: ObjectId) -> Option<ObjectId>;  // the last step before the first one that stands_on_supports or edits supports; without one, the last step
pub fn tools(document: &Document, types: &StepTypes) -> BTreeSet<ObjectId>;  // the models that a Boolean that is on names
pub fn check_reads(document: &Document, types: &StepTypes, model: ObjectId, other: ObjectId) -> Result<(), Message>;  // refuses with LOOP when other is model, or reads it directly or through others
```

- [ ] **Reading 1 first.** In a scratch test: a block with Import, a test step that takes a model, and a Place that moves it 10 mm; a peg model placed by its own Place. Print where the peg's origin lands in the block's imported coordinates by `before(block, step)⁻¹ · end(peg)` and by `end(block)⁻¹ · end(peg)`, and compare with where the peg stands beside the block on the plate. Report both; build the way that matches.
- [ ] A model input: the setting is a `Ref` to `scene.model`. The evaluator reads the result of that model's `shape_end` and hands it over as if it stood, relative to this step's frame, where the model stands relative to the *first* model that holds the step, both at the end of their steps: the matrix `before(this, step) · end(first)⁻¹ · end(other) · F⁻¹` on that result as it stands on the plate, where `F` is the frame the result has after `shape_end`. So copies share one result. Support bodies never travel this way.
- [ ] The key covers the matrix as it does for other inputs, and `size` and `up` for the steps that read them (snapped like matrices). `correction` for `Size` and `SizeAndUp` is that of `Nothing`.
- [ ] A named model that does not exist fails the step with "The model it cuts with is gone."; a model input that is not set fails with "This step needs an input." The last good result stays drawn, as for any failed step.
- [ ] `spare` and `skin` go wherever `bodies` go: `moved`, `run_step`, `read_back`, `Stored`, `dropped`, `trim`, `same`, `parts`. A step hands on only the `spare` it made itself. Freezing keeps role, skin and spare: `kept_roles` gets the two new choices, and two shared settings come beside it, `kept_skins` (a list of texts, each a skin as JSON or empty) and `kept_spare` (how many of the kept meshes, from the end, are spare). No role that is read back becomes a part unless it says so.
- [ ] Repair, Supports and Edit supports pass on the roles they do not work on: Repair mends part bodies only; Supports finds, grows and clears against parts, cavities and infill together, and puts tips on parts only. For this each entry of `vulcan_support::ModelParts::parts` gets a flag that says whether tips may stand on it.
- [ ] `TEXTS` of `vulcan-ops` becomes `pub const TEXTS: &[&[(&str, &str)]]`, one list per module, and `vulcan-cmd` registers each; so later steps add one line.
- [ ] Tests, with small steps made in the test: `a_moved_or_changed_model_runs_the_step_that_reads_it` (moving the peg, and adding a step to it, each give another result; moving block and peg together runs nothing); `a_deleted_model_marks_the_step_and_undo_mends_it` (the sentence, the old bodies still drawn, then the result again); `a_later_scale_counts_and_a_later_turn_does_not` (a step that reads `Size`: a Place after it that scales by 2 runs it again with size (2, 2, 2), one that turns runs nothing); `a_frozen_step_keeps_roles_skin_and_spare_pieces`.

**Done when:** test and clippy pass for `vulcan-graph`, `vulcan-ops`, `vulcan-cmd`; `cargo check --workspace --all-targets` gives exit code 0.

### Task 5: Distance grid

**Files:** create `vulcan-shape/src/distance.rs`, `vulcan-shape/src/distance/{grid,sdf,scatter,sweep,sweep/settle,sweep/values,build,sign,shells,shells/buried,extract,csg,tests}.rs`; `temp/m4/readings/distance/`. **Read:** sections 4.1, 7, 8; `temp/m4/research/volume-findings.part2.md`, section 1. **Source:** `core-volume/src/` files of the same names. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_shape::distance
pub const MOST_CELLS: u64 = 600_000_000;  // stored cells of one grid; a fixed number, so that every machine takes the same cell size
pub struct DistanceGrid;  // the signed distance to a surface on a sparse grid near it, mm; below 0 inside
impl DistanceGrid {
    pub fn of(meshes: &[&Mesh], size: DVec3, cell_mm: f64, reach_mm: f64, task: &TaskContext) -> Result<DistanceGrid, ShapeError>;  // the solid that the meshes' shells enclose together, in sized coordinates; exact near the surface up to reach_mm on both sides. A larger cell when the grid would pass MOST_CELLS
    pub fn cell_mm(&self) -> f64;
    pub fn surface(&self, level_mm: f64, task: &TaskContext) -> Result<Mesh, Cancelled>;  // the closed surface at that distance, facing out of the lower side, sized coordinates
    pub fn at(&self, point: Vec3) -> f32;  // between the cells; clamped to the reach
}
```

- [ ] Copy the files; `cancel.rs` and `error.rs` are not copied: `TaskContext` and `ShapeError` take their place. Rayon loops become `map_chunks` or `for_chunks_mut`. What Encrust takes from its `core-geometry` comes from `vulcan-geom` (`SurfaceTree`, normals); copy `winding.rs` into `distance/` only if `sign.rs` needs it.
- [ ] From `csg.rs` keep only the operations that `hollow.rs` and `hollow/opening.rs` of the source call.
- [ ] Shells that overlap or cross count as one solid; a shell that faces inwards inside another stays a hollow.
- [ ] The reading program: takes a model file, a cell size and a reach; prints cells, cell size, seconds by stage and peak memory, with 1 worker and all. With `gap` as its first word it prints reading 4: the smallest and largest true distance, by `SurfaceTree`, from 20,000 seeded points of `surface(clearance)` to the input.
- [ ] Tests: `the_surface_at_a_distance_is_that_far_away` (a ball of radius 10, cell 0.2 mm, level -2: every corner 8 mm from the middle within 0.1 mm); `overlapping_boxes_are_one_solid_and_a_hollow_stays` (inside, in the overlap, in the hollow: signs -, -, +); `one_and_eight_workers_give_the_same_surface` (equal hash); `a_grid_that_is_too_large_takes_larger_cells` (a box of 300 mm at 0.02 mm cells: ends, and `cell_mm()` is above 0.02; checks the choice of the cell without building the grid).

**Done when:** test and clippy `vulcan-shape` pass; the reading program builds and runs on the ball.

### Task 6: Preparing solids, and the exact larger cutter

**Files:** `vulcan-shape/src/solid.rs` and `solid/tests.rs`; create `vulcan-shape/src/solid/shells.rs`, `vulcan-shape/src/larger.rs`, `larger/tests.rs`; in `vulcan-geom/src/repair.rs` and `repair/orient*` only what makes the nesting search public; `temp/m4/readings/larger/`. **Read:** sections 3.1, 4.3, 7; the trial report, sections "Most important", 5. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_shape::solid
impl Solid {
    pub fn of(tag: u32, bodies: &[&Mesh], task: &TaskContext) -> Result<Solid, ShapeError>;  // the bodies of one model: parts, cavities, infill
    pub fn pieces(&self, task: &TaskContext) -> Result<Vec<Piece>, ShapeError>;  // at most one Part and one Cavity
}
pub fn sort_shells(mesh: Mesh, from: Vec<Option<FaceFrom>>, task: &TaskContext) -> Result<Vec<Piece>, Cancelled>;  // a closed inward shell inside the part is cavity, everything else is part
pub fn crosses(mesh: &Mesh, near: &Box3, task: &TaskContext) -> Result<bool, Cancelled>;  // whether triangles of one shell pass through each other inside near
// vulcan_shape::larger
pub const EXACT_MOST_FACES: usize = 2_000;  // the session sets it from reading 3
pub struct Larger { pub solid: Solid, pub over_mm: f64 }  // over_mm: how much further than asked it may reach
pub fn exact(tag: u32, cutter: &Solid, by_mm: f64, task: &TaskContext) -> Result<Larger, ShapeError>;
```

- [ ] `Solid::of`: split all bodies into closed shells. An inward shell belongs to the smallest outward shell around it. A group whose outermost shell faces inwards is turned as a whole. Each group goes in by `of_closed`; groups are joined, so shells that overlap count once and a pattern joins the wall. A mesh that is one group skips the join. `body` in `FaceFrom` is the index in `bodies`, `face` the face there.
- [ ] Nesting: `vulcan-geom/src/repair/orient/nesting.rs` already finds which shell lies in which. Make its function public and use it here; do not write a second.
- [ ] `crosses` looks only at faces that meet `near`, by boxes from `SurfaceTree::faces_within` or the tree's own pairs; faces that share a corner count only when they pass through each other beyond it.
- [ ] `exact`: simplify by at most 0.01 mm (`Manifold::simplify`; if the wrapper lacks it, sweep the cutter as it is and say so in the report), then `minkowski_sum` with a ball of 32 segments and radius (`by_mm` + 0.01) / 0.986869, so that its flat faces reach the distance. The context for cancelling goes on its *input*. The result goes in again as a body of its own, all its faces one source. `over_mm` is the ball's corner radius plus the 0.01 mm of simplifying, less `by_mm` (0.023 for 0.2 mm, 0.087 for 5 mm).
- [ ] The reading program prints reading 3 and is held to one core by the shell's affinity setting.
- [ ] Tests: `two_overlapping_boxes_minus_a_peg_is_the_true_volume` (two 10 mm boxes that share a 5 x 10 x 10 mm part, in one mesh, minus a 2 mm square peg through the shared part: 1500 - 40 within 1e-2); `an_inside_out_box_is_turned`; `a_hollow_that_is_opened_is_part` (a box with a hollow: Part and Cavity; minus a peg into the hollow: one Part); `the_larger_cutter_is_as_far_as_asked` (an L peg, 0.2 mm: 5,000 seeded points of the result lie 0.20 to 0.23 mm from the peg, at least one on each of a corner, a slope, the floor and the ceiling); `a_box_crossing_itself_is_seen_only_where_it_does` (`near` round the crossing and away from it).

**Done when:** test and clippy `vulcan-shape` pass; the reading program builds and runs with 500 triangles.

### Task 7: Paint and skin functions

**Files:** `vulcan-geom/src/{paint,skin}.rs`; create `paint/tests.rs`, `skin/{noise,tests}.rs`. **Read:** sections 4.6, 4.7; `temp/m4/research/skin-findings.md`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_geom::paint
pub fn find_paint(marks: &[(u32, PaintMark)], body: &Surface<'_>, size: DVec3, task: &TaskContext) -> Result<(Painted, Vec<(u32, AnchorState)>), Cancelled>;  // with the number of each mark, how it fared: a stroke is lost when all its spots are, else moved by the most any found spot is off
impl Painted { pub fn covers(&self, face: u32, at: Vec3, facing: Vec3) -> bool;  // sized coordinates; the last mark that reaches the point decides
    pub fn carried(&self, from: &[Option<u32>]) -> Painted; }
// vulcan_geom::skin
impl SkinSettings { pub fn push_mm(&self, at: Vec3, middle: Vec3, half_width_mm: f32) -> f32;  // sized place to millimetres outwards, never beyond depth_mm either way
    pub fn step_mm(&self) -> f32; }  // how close points must stand to show the pattern
impl Skin { pub fn push_mm(&self, face: u32, at: Vec3, facing: Vec3) -> f32;  // with faces, paint and calm places taken into account
    pub fn carried(&self, from: &[Option<u32>]) -> Skin; }
```

- [ ] A stroke's ball covers a point within its radius where the surface faces within 90 degrees of the ball's direction, so the far side of a thin wall stays clean. Spots of one stroke stand half a radius apart; the space between two is covered as by a capsule. A fill takes the faces joined to the spot's face over edges, each within the angle of the *spot's* face.
- [ ] Noise, on lattices hashed from the seed and the cell's whole numbers by one integer hash (cite its source): Classic, values of -1 to 1 on a lattice of `point_mm`, joined straight; Perlin, gradient noise summed over `detail` octaves, each half as large in place and `roughness` times as strong, divided by the sum of strengths; Billow, the same of the absolute value times 2 less 1; Ridged, Musgrave's ridged multifractal without `roughness`, brought to -1 to 1; Cells, one value per nearest point of a jittered lattice. Cite each. The lattice of the last four is `feature_mm`.
- [ ] Ripple: the sine of `n` times the angle round the upright axis through `middle`, plus `shift` of a turn for each full `every_mm` of height above the model's box; `n` is the whole number nearest to the way round at `half_width_mm` divided by `wave_mm`, at least 1. The axis is the model's own Z, so that tilting the model for printing does not change its look.
- [ ] `step_mm`: half of `point_mm` for Classic; a quarter of the finest octave for the other noises; a sixteenth of the wave for Ripple; between 0.05 and 1 mm.
- [ ] Tests: `a_painted_wall_is_not_painted_at_the_back` (a 1 mm wall, brush 5 mm); `an_eraser_takes_away_only_what_lies_under_it`; `paint_stays_after_the_surface_is_cut_into_other_triangles` (each face of a cube split in four: the same 1,000 seeded points covered); `a_fill_stops_at_an_edge_steeper_than_its_angle` (a cube, 30 degrees: one side); `every_pattern_keeps_to_its_depth_and_repeats` (each of the six, 10,000 seeded points: within the depth, the largest above half of it, the same on a second call, another with another seed, Ripple aside).

**Done when:** test and clippy `vulcan-geom` pass.

---

## Wave 3

### Task 8: Order, halves, attached models

**Files:** as in the Lanes table. **Read:** sections 3.1 ("Spare pieces"), 3.4, 4.4, 4.5. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_graph::scene
pub fn split_off(edit: &mut Transaction<'_>, model: ObjectId, step: ObjectId, name: &str, shift: DVec3) -> Result<ObjectId, EditError>;  // a new model: the steps of model up to step, shared, then Other piece, then a Place that moves by shift, mm; colour, parent, offset and plate as model has them
pub fn other_models(document: &Document, step: ObjectId) -> Vec<ObjectId>;  // the models whose Other piece takes from step
pub fn lift_mm(document: &Document, model: ObjectId) -> f64;  // moved here from vulcan_cmd's objects/place.rs
// vulcan_graph::frames
impl Frames { pub fn level(&self, model: ObjectId) -> DAffine3; }  // the end frame without what attachments raise it by; booleans compare models by it
pub fn attached_end(parent_end: DAffine3, there: &Spot, here: &Spot, size: DVec3, turn: f64, distance_mm: f64) -> DAffine3;
pub fn start_for_end(document: &Document, types: &StepTypes, model: ObjectId, end: DAffine3) -> DAffine3;  // the start from which the model's steps end there, for the turn and place of end
```

- [ ] **Order.** `check_move_step` and a new check that `insert_step`'s callers use refuse a Hollow, Drain holes, Boolean, Cut, Repair, Skin or Other piece behind a step that stands the model on supports or edits supports, and such a step in front of one of them: "Steps that change the shape go before the supports." Import stays first; Other piece stays right behind the shared steps.
- [ ] `insert_step` sets `mark` (see "Names").
- [ ] **Halves.** Moving a step keeps every Other piece on the step it takes from: where `detach` would point it elsewhere because its own source moved, `insert_step` puts it back. `keep_other_chains` does not count `other_models` of a step in the chain among the others, so both halves follow a change of order. Removing the source step leaves the Other piece on the step before; it then fails with its own sentence.
- [ ] **Attached models** (`attach` has an item, `parent` is a model): `attached_end` puts `here` on `there`, `distance_mm` apart along the parent's direction there, the two directions opposed (a direction goes to the plate by the inverse transpose), turned by `turn` about it. The turn is counted from directions fixed in each model's own coordinates, so the child turns with its parent; its scale is its own. `Frames` gives the model the start of `start_for_end`. Its own Place steps then change its scale only.
- [ ] `start_for_end`: a placement's turn acts from the left and a frozen step replaces what came before, so the turn of the start is the product of the later turns inverted, times the wanted turn; the place follows from one more pass, since moving the start moves the end alike.
- [ ] **Lift.** The end of an attached model is raised by `lift_mm` of every parent it hangs on by attachment, and lowered by its own, which its Supports step adds again. `level` leaves both out, and the evaluator's model input uses `level` in place of `end`.
- [ ] Tests: `a_shape_step_does_not_go_behind_the_supports` (move and insert, the sentence); `both_halves_follow_when_the_cut_is_moved` (Import, Cut, Repair in the first model; Import, Cut, Other piece, Place in the second; Repair dragged before the Cut stands in both, the Cut dragged behind it keeps both on one Cut step); `an_attached_model_follows_its_parent` (parent moved, turned by 0.4 rad about X, scaled by 1.5: the two spots meet within 1e-9 mm and face each other); `an_attached_model_rises_with_the_supports_and_the_hole_stays` (parent with lift 5, child with its own lift 5: the drawn child still touches; the matrix of a boolean between the two is the same as without supports); `a_place_before_the_supports_only_scales_an_attached_model`.

**Done when:** test and clippy `vulcan-graph` and `vulcan-cmd` pass.

### Task 9: Hollowing

**Files:** create `vulcan-shape/src/hollow.rs`, `hollow/{kept,opening,tests}.rs`; `temp/m4/readings/hollow/`. **Read:** sections 4.1, 7 ("Before a boolean"). **Source:** `core-volume/src/hollow.rs`, `hollow/{kept,opening}.rs`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_shape::hollow
pub struct Hollowed { pub part: Option<(Mesh, Vec<Option<FaceFrom>>)>, pub cavity: Mesh, pub cell_mm: f64, pub coarser: bool }
// part: the outside, only when shells of it had to be joined; cavity: facing inwards, empty when no place is thick enough; coarser: the cell is larger than the wall asks for; all in imported coordinates
pub fn hollow(bodies: &[&Mesh], size: DVec3, wall_mm: f64, task: &TaskContext) -> Result<Hollowed, ShapeError>;
```

- [ ] Copy the way from distance to cavity, the pieces that are kept and the opening step that keeps thin places solid. Leave out open floors, kept-solid places, channels, automatic holes. Pieces under 14 mm3 stay solid.
- [ ] The wall is never thinner than asked. The cell follows from the wall as in the source; `DistanceGrid::of` may take a larger one, and then `coarser` is true.
- [ ] Before that, where two outward shells of the bodies overlap, the outside is `Solid::of(...)`'s part and is handed back: a layer adds up windings, and one cavity would take away only one of two shells.
- [ ] A hollow the model already has stays, and gets the wall round it too.
- [ ] The reading program prints reading 5: hollow at 2 mm by stage, `Solid::of` and a subtract of a 10 mm cube, `crosses` round that cube.
- [ ] Tests: `the_wall_is_as_thick_as_asked` (a 30 mm cube and a ball of radius 15, wall 2: from 5,000 seeded points of the cavity to the surface 2.0 to 2.2 mm); `a_model_of_two_overlapping_boxes_is_hollow` (`CutPlan` outlines of part and cavity together at half height, drawn by winding above zero: the middle of the overlap is empty); `a_thin_plate_is_left_alone` (3 mm thick, wall 2: no cavity); `a_scaled_model_gets_the_wall_in_plate_millimetres` (size (2, 2, 2), a 15 mm cube: 1.0 to 1.1 in imported units).

**Done when:** test and clippy `vulcan-shape` pass; the reading program builds and runs on the cube.

### Task 10: Plane cut, and larger from the grid

**Files:** create `vulcan-shape/src/plane.rs`, `plane/{clip,section,tests}.rs`; `vulcan-shape/src/larger.rs` and tests. **Read:** sections 4.3, 4.4, 7; the numbers of readings 3 and 4 in the brief. **Source:** `core-geometry/src/{clip,section}.rs`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_shape::plane
pub struct Halves { pub this: Vec<Piece>, pub other: Vec<Piece> }  // this: the side the normal points away from
pub fn cut(bodies: &[&Mesh], at: DVec3, normal: DVec3, task: &TaskContext) -> Result<Halves, ShapeError>;  // imported coordinates; FaceFrom::solid is 0, a cut face has None
// vulcan_shape::larger
pub fn from_grid(tag: u32, cutter: &[&Mesh], size: DVec3, by_mm: f64, task: &TaskContext) -> Result<Larger, ShapeError>;
pub fn larger(tag: u32, cutter: &[&Mesh], size: DVec3, by_mm: f64, task: &TaskContext) -> Result<Larger, ShapeError>;  // exact up to EXACT_MOST_FACES faces, from_grid above; cutter in imported, result in sized coordinates
```

- [ ] `cut`: all bodies go through the plane together, so that a cut hollow gives a ring. Only triangles the plane crosses are split; every other face keeps its corners. `sort_shells` sorts each half. An opening that cannot be closed is `NotClosed`. `temp/m4/research/our-code-findings.md` tells what our own code has for filling outlines; use it if it does the job.
- [ ] `from_grid`: cell = a quarter of `by_mm`, at most 0.05 mm, or larger when the grid says so; level = `by_mm` plus the error rule of reading 4, a named constant with the measurement in its comment; `over_mm` = twice that error.
- [ ] `EXACT_MOST_FACES` gets the number in the brief.
- [ ] Tests: `two_halves_are_closed_and_add_up` (a hollow box cut at a slant: both closed, volumes add up within 1e-3, a ring on the cut); `a_plane_through_a_corner_an_edge_and_a_face` (a cube, three planes: closed halves; the plane on the face gives the whole and nothing); `uncut_faces_are_the_same_faces` (by `from` and corners); `the_larger_cutter_from_the_grid_is_as_far_as_asked` (the L peg of the exact way's test, 0.2 mm: 0.20 to 0.23 mm, the four kinds of place included).

**Done when:** test and clippy `vulcan-shape` pass.

### Task 11: Skins on outlines and meshes

**Files:** as in the Lanes table; create `vulcan-geom/src/skin/{refine,holes}.rs`; `temp/m4/readings/skin/`. **Read:** sections 4.6, 8. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_geom::outlines
pub struct SkinToCut { pub skin: Arc<Skin>, pub smooth_below_mm: f32 }  // no push at heights under it: the first layer
pub struct SolidToCut { pub mesh: Arc<Mesh>, pub shape: DAffine3, pub places: Vec<PlateSpot>, pub skin: Option<SkinToCut> }
// vulcan_geom::skin
pub fn hole_faces(mesh: &Mesh, size: DVec3, task: &TaskContext) -> Result<FaceSet, Cancelled>;  // the faces on the walls of holes, the model standing as imported
pub fn skinned(mesh: &Mesh, skin: &Skin, shape: DAffine3, smooth_below_mm: f32, most_faces: usize, task: &TaskContext) -> Result<(Mesh, f32), Cancelled>;  // the mesh with its skin, in its own coordinates, its faces no longer than the f32, mm: Skin's step, or more to stay under most_faces
```

- [ ] Each line of a cut keeps the face it came from through `make_loops`. After the rings are closed, each side longer than `step_mm` gets points in between; every corner stays. A point goes along the level part of its face's direction, a corner along the mean of its two sides' directions, by `Skin::push_mm` at its place on the *unpushed* surface. A side that closes a gap is not pushed. A solid without a skin costs nothing more than now.
- [ ] `skinned`: splits the faces of the set until their edges are short enough, on both sides of an edge alike, so that the mesh stays closed; pushes each corner sideways along the level part of the mean direction of the upright faces round it. Faces keep their numbers. Faces with no level part to their direction push nothing.
- [ ] `hole_faces`: cut the sized model at up to 256 even heights with the lines that keep their faces. A ring that runs the other way round is a hole's. Each face takes the kind of the rings that run over it, weighed by length; a face no height crosses takes the kind of its neighbours, spread over edges in the order of the faces; what is left is outside.
- [ ] Depth and points go by plate millimetres: `shape` and `Skin::size` hold the same scale.
- [ ] The reading program prints reading 6: outlines of model A and B at 0.05 mm layers, without a skin, with Classic and with Perlin.
- [ ] Tests: `a_layer_and_the_skinned_mesh_agree` (a cylinder of radius 10 with Perlin 0.2 mm: at three heights the outline of the plain solid with a skin and the outline of the skinned mesh are nowhere more than 0.05 mm apart); `a_skin_is_the_same_with_one_and_eight_workers` (equal bytes); `corners_stay_and_the_first_layer_is_smooth` (a cube: its four corners are corners of the ring, moved by at most the depth times the root of 2; below `smooth_below_mm` the plain ring); `a_skinned_mesh_is_closed` (`open_edges` is empty, with a painted patch too); `the_wall_of_a_hole_is_told_from_the_outside` (a plate with a hole through it).

**Done when:** test and clippy `vulcan-geom` pass; `cargo check --workspace --all-targets` gives exit code 0.

---

## Wave 4

### Task 12: Steps: Hollow, Boolean, Cut, Other piece

**Files:** as in the Lanes table, each step with its tests. **Read:** sections 2.3, 3.1, 3.2, 4.1, 4.3, 4.4. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_ops, crate-visible
// made.rs
pub fn bodies(pieces: Vec<Piece>, sources: &[&Bodies], mark: u32, frame: DAffine3) -> Vec<Body>;
// sources: by FaceFrom::solid; ::body counts their parts, cavities and infill in order. A face of sources[0] keeps its number, any other gets mark. The skin of a part goes on by Skin::carried
pub fn mark(settings: &ParamValues) -> u32;
// hollow.rs, boolean.rs, cut.rs, other_piece.rs: one StepType each, kinds and settings as in "Names"
```

- [ ] **Hollow** reads `Size`. Parts stay as they are unless `Hollowed::part` replaces them; the cavity's faces get `mark | INSIDE`. Facts: "Cavity of 12.3 ml, wall 2 mm". Warnings: "Nothing was hollowed: no part is thicker than two walls."; when coarser, "Wall measured in steps of 0.4 mm". The settings of patterns come with Task 16.
- [ ] **Boolean** reads `Size` and takes `with` as a model input that is needed. Subtract with a clearance uses `larger::larger`; otherwise the other model goes in by `Solid::of`. Its skin is left out: a mesh does not change by a skin. All faces that come from the other model, and all of a larger cutter, get `mark`. Facts for a clearance from the grid: "The hole may be up to 0.03 mm wider than asked". Fails with "Nothing is left of the model."; with `NotClosed`: "This model is not closed, so it cannot be cut." or "The model it cuts with is not closed."; `Refused`: "The shapes could not be combined: " and the library's word. A warning where `crosses` is true for this model near the other's box grown by the clearance: "This model crosses itself, so the cut may be wrong there".
- [ ] **Cut** reads `Nothing`. `bodies` is the kept side; with `both` the other side is `spare`. Cut faces get `mark`. A side with nothing in it fails with "The plane does not cut the model."
- [ ] **Other piece** reads `Nothing` and gives the `spare` of its input as its bodies. None: "The step before gives no other piece."
- [ ] Every step passes on roles it does not work on, reports progress and stops when cancelled.
- [ ] Tests, each through `Evaluator` with cubes and pegs built in the test: `a_peg_placed_in_its_hole_touches_nothing` (clearance 0.2: the intersection of block and peg is empty, and the hole's points lie 0.20 to 0.23 mm from the peg); `the_hole_follows_the_peg` (the peg moved by 3 mm moves the hole by 3 mm); `join_and_intersect_give_their_volumes`; `the_faces_of_a_hole_carry_the_steps_number` (and all others the number they had); `both_halves_come_from_one_cut` (two models; volumes add up; the plane moved: both change); `a_hollow_cube_has_a_cavity_body` (roles part and cavity, the part's mesh the same `Arc`).

**Done when:** test and clippy `vulcan-ops` pass.

### Task 13: Patterns

**Files:** create `vulcan-shape/src/infill.rs`, `infill/{hive,grid,scaffold,carve,tests}.rs`. **Read:** section 4.1; `temp/m4/research/volume-findings.part2.md`, "Correction". **Source:** `core-volume/src/infill.rs` and `infill/{hive,grid,scaffold,carve}.rs`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_shape::infill
pub enum InfillPattern { Honeycomb, Grid, Struts }
pub struct InfillSettings { pub pattern: InfillPattern, pub cell_mm: f64, pub amount: f64 }  // amount: the share of the space it fills, 0 to 1
pub fn infill(cavity: &Mesh, size: DVec3, up: DVec3, settings: &InfillSettings, task: &TaskContext) -> Result<Mesh, ShapeError>;  // one closed shell that reaches 0.1 mm into the wall, imported coordinates
```

- [ ] Build the bare pattern over the cavity's box with its upright direction along `up`, join it to one solid with `Solid`, and intersect it with the cavity made larger by 0.1 mm (`DistanceGrid` surface, turned to face out).
- [ ] The openings in the walls between cells start at each cell's floor, so that no resin stands behind a sill, and reach up as high as in the source. The height of the floor is where the cavity begins under that wall.
- [ ] No wall of a pattern is thinner than 0.4 mm; `amount` sets the thickness by the source's rule, and the smallest amount that rule allows for the cell size counts where less is asked.
- [ ] Tests: `a_pattern_fills_its_share` (each of the three in a 40 mm cavity, 25 %: volume 20 to 30 %); `no_cell_is_shut_off_and_none_has_a_sill` (honeycomb and grid: the empty space of the cavity less the pattern, on level cuts 0.5 mm apart, is one piece, and at 0.5 mm above the floor it already is); `a_turned_model_gets_an_upright_pattern` (`up` = +X: the cells run along X).

**Done when:** test and clippy `vulcan-shape` pass.

### Task 14: Repair keeps numbers; Rebuild

**Files:** `vulcan-geom/src/repair.rs`, `repair/`, `weld*`; create `vulcan-shape/src/rebuild.rs` and tests. **Read:** sections 3.2, 4.2 ("Trapped resin"), 4.8. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_geom::repair
pub struct Repaired { /* as now */ pub from: Vec<u32> }  // for each face the input face it came from; a filled hole's face names a face at its rim
pub struct Flaws { /* as now */ pub cavities: usize }  // closed shells that face inwards inside another, as they should
// vulcan_shape::rebuild
pub struct Rebuilt { pub pieces: Vec<Piece>, pub off_mm: f64, pub cell_mm: f64 }  // off_mm: the furthest the new surface is from the old one, or the old from the new
pub fn rebuild(bodies: &[&Mesh], size: DVec3, fineness_mm: f64, task: &TaskContext) -> Result<Rebuilt, ShapeError>;
```

- [ ] Every stage of `repair` carries `from` along; `Repaired::mesh` carries the `origins` that follow from it. A mesh without origins and without holes costs no extra memory beyond `from`.
- [ ] `rebuild`: `DistanceGrid::of` with the fineness as cell and a reach of three cells, `surface(0)`, `sort_shells`. Pieces under 14 mm3 of hollow, and scraps under one cell across, go. Each face's `from` is the nearest input face. `off_mm` is measured at every new corner and at every old corner that is not deeper than two cells inside the new solid.
- [ ] An open mesh is rebuilt from what most directions call inside; where the grid cannot tell inside from outside at all, the error is `NotClosed`.
- [ ] Tests: `repair_keeps_the_number_of_each_face` (a cube with a number per side, one triangle missing and one corner split: every face still has its side's number, the patch that of its side); `a_box_with_a_hollow_counts_one_cavity`; `a_hollow_box_with_crossing_shells_is_closed_and_still_hollow` (two crossing boxes, one with a hollow, fineness 0.2: no open edge, one Cavity, volume within 3 %, `off_mm` at most 0.2); `a_box_without_its_lid_is_closed`.

**Done when:** test and clippy `vulcan-geom` and `vulcan-shape` pass.

### Task 15: Holes and plugs

**Files:** create `vulcan-shape/src/holes.rs` and tests. **Read:** section 4.2. **Source:** `core-volume/src/drain.rs` (bodies and depth), `plug.rs`, `plug/kept.rs`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_shape::holes
pub const PLUG_GAP_MM: f64 = 0.15;  // on each side
pub struct Hole { pub spot: Spot, pub width_mm: f64, pub sides: Option<u32>, pub plug: bool }  // sides None: round
pub struct Drill { pub mesh: Mesh, pub depth_mm: f64 }  // the body that is taken away, imported coordinates
pub fn drill(hole: &Hole, part: &Surface<'_>, cavity: Option<&Surface<'_>>, size: DVec3) -> Option<Drill>;  // None: no cavity behind it. Fast enough for the pointer
pub struct Drilled { pub pieces: Vec<Piece>, pub plugs: Vec<Piece> }
pub fn drill_all(bodies: &[&Mesh], drills: &[(Hole, Drill)], size: DVec3, task: &TaskContext) -> Result<Drilled, ShapeError>;  // tags: 0 the bodies, 1 the drills
```

- [ ] A hole runs from the spot against its direction to the first cavity wall that faces it, and on until its whole width is open to the cavity: rays at the rim give the furthest wall within the width, at most three widths deeper than the middle. It starts one width outside the surface, further where the surface rises within the width. Round is 64 sides.
- [ ] `drill_all`: the solid of all bodies minus all drills, sorted by `pieces`, so that the pattern a hole meets is cut too and a drained cavity becomes part.
- [ ] A plug is the solid inside a drill narrower by the gap on each side, cut off where the cavity begins, with the model's own surface on its outside.
- [ ] Tests: `a_hole_opens_the_cavity` (a hollow cube, 3 mm round: one Part, no Cavity, the volume less by the wall's cylinder within 1 %); `a_hole_beside_a_solid_place_has_no_cavity` (`None`); `a_plug_fits_with_its_gap` (six sides: plug and drilled part intersect in nothing; points of the plug's sides lie 0.15 mm from the hole within 0.01; its outer face lies in the cube's side); `a_slanted_wall_is_drilled_through` (a hole near the cavity's rounded corner: the whole width is open).

**Done when:** test and clippy `vulcan-shape` pass.

---

## Wave 5

### Task 16: Steps: Drain holes, pattern, Rebuild

**Files:** as in the Lanes table. **Read:** sections 2.3, 4.1, 4.2, 4.3, 4.8. **Skill:** `vulcan-codebase-graph`.

**Consumes:** `made::bodies`, `infill::infill`, `holes::{drill, drill_all}`, `rebuild::rebuild`, `Repaired::from`, `anchor::{find, state}`.

- [ ] **Hollow** gets `pattern`, `cell`, `amount`; with a pattern it reads `SizeAndUp`, without `Size`, and gives an Infill body whose faces carry `mark | INSIDE`.
- [ ] **Drain holes** (`step.holes`) reads `Size`. Each hole that is on is found by `anchor::find` on the parts, its state goes into `places`, and the hole is made where it was found. A hole with no cavity is left out with the warning "Hole 2 meets no cavity." (argument `hole`, the item's number). A lost one is left out; its state says so. The hole's walls carry `mark`. Plugs are `spare`, all as part bodies. Facts: "3 holes, 1 plug".
- [ ] **Repair** with `rebuild` on reads `Size` and works on parts and cavities together; facts: "Drawn anew in steps of 0.1 mm; at most 0.07 mm off the old surface". Its other settings are not used then. Without it, it reads `Nothing` and mends as now, and each skin and number follows `from`.
- [ ] **Boolean**: a mesh refused as not closed is repaired with the starting settings of Repair and tried once more, for either model; the numbers follow `from`. If that fails, the sentences of the step stay.
- [ ] Tests: `a_hole_drains_a_hollow_with_a_pattern` (bodies: one part, no cavity, no infill); `a_hole_that_meets_no_cavity_is_named`; `a_hole_follows_a_moved_surface_and_a_gone_one_is_lost` (a cut takes the place away: `Lost`, the other holes stay); `the_plugs_are_the_other_piece`; `a_cutter_with_a_missing_triangle_still_cuts`; `a_rebuilt_model_keeps_its_hollow`.

**Done when:** test and clippy `vulcan-ops` pass.

### Task 17: Steps: Skin, and the painted rule

**Files:** as in the Lanes table. **Read:** sections 3.2, 4.6, 4.7. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_ops::paint, crate-visible
pub fn paint_setting() -> ParamDef;                                  // "paint", items as in "Names"
pub fn paint_marks(settings: &ParamValues) -> Vec<(u32, PaintMark)>;  // the items that are on
// vulcan_support::find
pub enum Where { /* as now */ Painted }                               // the painted surface that looks down at least 10 degrees below level
pub struct Solid<'a> { /* as now */ pub skin: Option<&'a Arc<Skin>>, pub paint: Option<&'a Painted>, pub size: DVec3 }
```

- [ ] **Skin** reads `Size`, changes no mesh and puts a `Skin` on each part. `faces`: all without `INSIDE`; less `hole_faces` for `outside`; only those for `holes`. `painted` adds `find_paint` and gives `places`. A cavity and infill get none. A second Skin step replaces the first where it applies to a whole body; the later one wins. Facts: "Classic, 0.2 mm deep".
- [ ] **The rule kind `painted`** in `rule_items`. The Supports step works out its `paint` once per part, gives `places` (also when it is built from saved supports) and hands it to `find`. Finding runs as for overhangs, on the cells whose surface the paint covers. The other rules do not look at paint.
- [ ] Finding cuts the skinned outline: `Solid::skin` goes into `SolidToCut`. Supports and Edit supports hand the parts on with a `Calm` for each tip, its radius half the tip's width plus 0.2 mm.
- [ ] Rules put no tip on a face with `INSIDE` set. A tip's spot carries its face's number, and an edit finds it by that.
- [ ] Tests: `a_tip_beside_a_new_hole_stays_outside_or_is_lost` (Drain holes added before Edit supports with a hand-made support 0.3 mm beside the hole's rim, then one whose place the hole takes away: held or moved on a face numbered 0; lost); `a_painted_rule_supports_only_the_paint` (a table top 20 x 20 mm, paint 8 mm wide in one corner: every tip within 4.5 mm of its middle); `a_cut_model_keeps_its_skin_and_the_cut_is_smooth` (Skin then Cut: outlines pushed on an old side, not on the cut face); `the_skin_fades_at_a_tip` (no push within the tip's radius); `a_drained_hollow_has_no_skin_inside`.

**Done when:** test and clippy `vulcan-ops`, `vulcan-support` and `vulcan-profile` pass.

### Task 18: Slicing, checks, export

**Files:** as in the Lanes table. **Read:** sections 2.1 (2), 3.1, 4.2 ("Trapped resin"), 4.6. **Skill:** `vulcan-codebase-cmd`.

- [ ] **Slicing** takes every role and leaves out the `tools`, as it leaves out hidden models; a plate with only tools is empty and says what it says today for an empty plate. Two solids are one cut only when their skins are equal too. `smooth_below_mm` is the first layer's upper height, or 0 when the skin takes the first layer. Colours: cavity and infill as part.
- [ ] **Checks** run for each visible model that is no tool and has supports or a hollow: a Cavity body, faces with `INSIDE`, or a part whose `MeshFacts` count `cavities` above 0. The layer height is that of the plate, as now. Without supports only cups and pockets are listed, not islands.
- [ ] **Problems:** one per pocket of 5 mm3 or more, "Resin stays inside: 4.2 ml has no way out" (below 0.1 ml in mm3) with [Go to] and, when the model has no Drain holes step or the pocket is in a hollow, [Add a hole], which runs `view.tool` with `drain_hole`; the tool works on the model under the pointer. The facts "not closed" and "wrong way round" look at part, cavity and infill together, so a cavity's shell is no fault. A Repair or Boolean that fails as not closed offers [Rebuild] (`step.set` of `rebuild` on its Repair step) or [Repair] (`step.add` of `step.repair` before it).
- [ ] **Export** writes parts, cavities and infill of the chosen models, the skin by `skinned` with at most 8,000,000 faces, supports as now, and leaves tools out unless a tool itself is chosen. A pattern is one closed shell already. When the skin's step was made larger, the message after export says so in millimetres.
- [ ] Volume and resin follow from the drawn layers and need no change; prove it by the first test.
- [ ] Tests: `a_hollow_cube_is_drawn_hollow_and_an_overlapping_one_does_not_fill_it` (a hollow cube alone: the lit area at half height is the wall's; with a second hollow cube overlapping it: the area of the union, no hollow filled); `a_closed_hollow_warns_until_it_is_drilled` (the volume within 3 %; the problem goes after `step.holes`); `a_file_that_is_already_hollow_is_checked`; `a_tool_is_not_printed`; `a_skin_is_in_the_layers_and_in_the_exported_file` (the STL cut at one height agrees with the drawn layer within one pixel).

**Done when:** test and clippy `vulcan-cmd` pass.

### Task 19: Commands: boolean, cut, attach

**Files:** as in the Lanes table. **Read:** sections 2.1 (4 to 6), 2.2, 2.3, 4.3 to 4.5. **Skill:** `vulcan-codebase-cmd`.

**Produces** (parameters; every one checks that its models exist, each is one undo step, texts beside it):

| Command | Label | Parameters |
|---|---|---|
| `shape.join`, `shape.subtract`, `shape.intersect` | Join, Subtract, Intersect | `model`, `with`; Subtract also `clearance` |
| `shape.set_tool` | Change the other model | `model`, `step`, `with` |
| `shape.print_too` | Print it too | `model`, `step` |
| `shape.cut` | Cut | `model`, `at`, `normal`, `keep` |
| `shape.set_cut` | Move the cut | `model`, `step`, and any of `at`, `normal`, `keep` |
| `shape.lay_on_cut` | Lay on the cut | `model` |
| `object.attach` | Attach | `model`, `here`, `to` (a model), `there` |
| `object.set_attach` | Change the attachment | `model`, and any of `here`, `there`, `turn`, `distance` |
| `object.detach` | Detach | `objects` |

- [ ] New steps go in by the way `step.add` takes, before the supports. `check_reads` refuses loops for the first four. `step.add` refuses `step.boolean` and `step.other_piece`: they have their own commands; it offers Hollow, Drain holes, Skin.
- [ ] `shape.print_too` makes a linked copy of the other model, as `object.copy` does, and puts it beside this one, 5 mm from its box along X. The copy is no tool, since no step names it.
- [ ] `shape.cut` with `both` calls `split_off` named "<name>, other half", moved along X by the model's width plus 5 mm. `shape.set_cut` keeps the second model in step with `keep`: made when it becomes `both` and there is none, deleted when it stops being `both`.
- [ ] `shape.lay_on_cut` looks down the chain for the last Cut, takes the direction out of the cut face for the side this model holds, and does what `object.lay_flat` does with it.
- [ ] `object.attach` sets `parent` and `attach` together. The first `turn` is the one that turns the model least from how it stands. `object.detach` takes the item away and sets `offset` by `start_for_end`, so that nothing moves; deleting the parent does the same. Moving, turning or laying flat an attached model is refused: "This model is attached. Change its turn and distance, or detach it."; scaling works.
- [ ] Arranging and dropping: a tool stands still relative to the first model that uses it, so `object.arrange` moves the two together and places them by the box of the printed one; `object.drop` leaves tools and attached models alone.
- [ ] Tests: `subtract_then_print_too_leaves_a_block_a_tool_and_a_copy` (three models, one tool; a Cut added to the peg: hole and copy follow); `a_model_cannot_cut_itself_through_another`; `keep_both_then_one_then_both` (two models, one, two; one undo each); `a_half_lies_on_its_cut` (the cut face's direction is -Z on the plate); `attach_and_detach_leave_the_model_where_it_was` (after detach the same frame within 1e-6; a move of an attached model is refused with the sentence); `arranging_does_not_move_a_hole`.

**Done when:** test and clippy `vulcan-cmd` pass.

---

## Wave 6

### Task 20: Commands: holes, paint, places

**Files:** as in the Lanes table. **Read:** sections 2.1 (3, 7, 8), 2.2, 2.3, 4.2, 4.5, 4.7. **Skill:** `vulcan-codebase-cmd`.

**Produces:**

| Command | Label | Parameters |
|---|---|---|
| `shape.add_hole` | Add a hole | `model`, `spot`; `width`, `round`, `sides`, `plug` with the item's starting values |
| `shape.set_plug` | Make a plug | `model`, `step`, `item`, `on` |
| `shape.paint` | Paint | `model`, `step` (may be left out), `spots`, `size`, `erase` |
| `shape.fill` | Fill | `model`, `step` (may be left out), `spot`, `angle`, `erase` |
| `shape.clear_paint` | Clear | `model`, `step` |
| `shape.confirm_place` | Confirm place | `model`; `step` and `item`, or neither for the attachment |

- [ ] `shape.add_hole` adds to the model's last Drain holes step before the supports, or adds the step first. Moving, resizing and removing a hole are `step.set_item` and `step.remove_item`.
- [ ] `shape.set_plug` sets the item; the first plug that goes on makes the model "<name>, plugs" with `split_off`, 5 mm beside; the last that goes off deletes it.
- [ ] `shape.paint` and `shape.fill` go to the step named; without one, to the model's last Skin step; without that, they add a Skin step. A Skin step that is painted the first time gets `where` = `painted`. One pointer stroke is one item and one undo step: during a drag the item grows inside one `GestureId`.
- [ ] `shape.confirm_place` writes the place where it was found (`PlaceFound::to`) into the item. A stroke is found again spot by spot with `anchor::find` on the step's input, and so is an attachment on the results of `shape_end`; a spot that is lost goes out of the stroke.
- [ ] Tests: `the_first_hole_makes_its_step_and_the_second_joins_it`; `a_plug_makes_one_model_beside_the_part` (two plugs, one model; both off, none); `painting_a_model_without_a_skin_adds_one`; `a_place_that_moved_can_be_confirmed` (a step made in the test shifts the surface under a hole by 0.2 mm: `StepInfo::places` says moved, and held after the command).

**Done when:** test and clippy `vulcan-cmd` pass.

### Task 21: Ghosts, skinned meshes, lost places

**Files:** as in the Lanes table. **Read:** sections 2.2, 2.3, 4.5, 4.6, 5. **Skill:** `vulcan-codebase-cmd`.

**Produces:**
```rust
// vulcan_cmd::ghosts
pub struct HoleAsk { pub spot: Spot, pub width_mm: f64, pub sides: Option<u32> }
pub struct HoleGhost { pub model: ObjectId, pub ask: HoleAsk, pub drill: Option<Arc<Mesh>>, pub to_plate: DAffine3 }  // drill None: no cavity there
impl Engine {
    pub fn ask_hole(&mut self, model: ObjectId, ask: Option<HoleAsk>);
    pub fn hole_ghost(&self) -> Option<Arc<HoleGhost>>;
    pub fn attach_ghost(&self, model: ObjectId, here: &Spot, to: ObjectId, there: &Spot) -> DAffine3;  // where the model's imported coordinates would go, with the turn object.attach would choose
    pub fn tools(&self) -> &BTreeSet<ObjectId>;  // worked out once per change of the document
    pub fn skinned(&mut self, model: ObjectId) -> Vec<Option<Arc<Mesh>>>;  // for each body drawn, its mesh with the skin; None while it is made, or without a skin
}
```

- [ ] The rule "one runs, the newest waits" of `supports/ghost.rs` becomes a type of its own that the support ghost, the hole ghost and the skinned meshes share; its behaviour for supports does not change.
- [ ] The hole ghost is `holes::drill` on the drawn model's part and cavity, on `Queue::LivePreview`, with the trees of the `SurfaceCache`. What it shows is what `shape.add_hole` then makes.
- [ ] Skinned meshes are made by `skinned` with at most 2,000,000 faces, kept by mesh, skin and shape matrix, and forgotten when no model shows them. `smooth_below_mm` as in slicing, from the plate's settings.
- [ ] **Attachments are looked at in the background:** for each attached model that is visible, both spots by `anchor::find` on the results of `shape_end`, again whenever one of the two shape keys changes.
- [ ] **Problems** from `StepInfo::places` and the attachments: moved, "Hole 2 moved by 0.3 mm." with [Go to] and [Confirm]; lost, "Hole 2 has lost its place." with [Re-place] (selects the step and starts the tool) and [Remove]. The same for "Stroke 4", "Fill 1" and "The attachment of <name>", whose [Remove] is `object.detach`. "Hole 2 meets no cavity." gets [Go to] and [Remove].
- [ ] Over control and MCP a model says whether it is a tool and which model it is attached to, and a step's state lists its `places`, beside what they say now. Nothing else is needed: all changes are commands.
- [ ] Tests: `the_ghost_is_the_hole_the_click_makes` (the ghost's mesh equals the drill of the finished step); `only_the_newest_ask_is_answered`; `a_skinned_mesh_is_made_once` (asked again after a sideways move: the same `Arc`; after a new seed: another); `a_place_that_moved_or_went_is_listed` (a hole whose surface a Cut before it takes away: "has lost its place"; a parent cut at the attachment's place: the attachment too; after undo neither).

**Done when:** test and clippy `vulcan-cmd` and `vulcan-mcp` pass.

---

## Wave 7

### Task 22: Settings and lists in the window

**Files:** as in the Lanes table; create `vulcan-ui/src/shape/{mod,holes,paint,tests}.rs`. **Read:** sections 2.1, 2.2, 2.3, 4.1 to 4.8. **Skills:** `vulcan-codebase-window`, `desktop-ui:egui-rust`, `desktop-ui:creative-editor-ux-design`.

- [ ] **Object menu and "Add step":** Hollow, Join, Subtract, Intersect, Skin, in this order after what is there. Hollow and Skin run `step.add`. `shape.join`, `shape.subtract` and `shape.intersect` without `with` ask for the other model by the list that `asks.rs` has for a model.
- [ ] **Properties of a selected step:** `mark`, `kept_skins`, `kept_spare` join the names that are not shown. A model input shows the model's name, [Go to] and [Change]. Clearance is shown for Subtract only, with [Print it too] beside it. Pattern settings of Hollow are shown when there is a pattern. Skin shows only the settings its pattern uses (table in section 4.6) and [New seed], which adds 1 to the seed. Repair shows `fineness` and hides the rest when `rebuild` is on. Cut shows the plane's place and direction, `keep`, [Lay on the cut] and [Move the plane], which starts the Cut tool on it.
- [ ] **Holes** are a list under the step: number, width, shape, plug, state; a click selects the hole's item, which the view shows, Delete removes it, width and shape are edited in the row. **Paint** is a line, "4 strokes, 1 fill", with [Paint] and [Clear].
- [ ] **A model** that is attached shows "Attached to <name>", turn in degrees, distance, [Detach]. One that is a tool shows "Cuts <name>. It is not printed." with [Print it too].
- [ ] **Rule cards** (Support workspace): the kind "Painted area" with [Paint] and the state of its paint; the step's paint serves all its painted rules, and the card says so when there are two.
- [ ] **The model list** shows a tool dimmed with the word "tool", and an attached model under its parent as grouped ones are.
- [ ] Texts by `define_texts!`; a lost place is said in words, not by colour alone.
- [ ] Tests with `egui_kittest`, as the crate's others: `a_skin_shows_only_what_its_pattern_uses` (Classic: point distance, no wave; Ripple: the reverse); `a_hole_is_edited_in_its_row` (width 4 reaches the step as one undo step); `subtract_from_the_menu_asks_for_the_other_model`.

**Done when:** test and clippy `vulcan-ui` pass.

### Task 23: View: Cut, Drain hole, skins, tools

**Files:** `src/vulcan-ui/src/view3d/` (create `cut.rs`, `holes.rs`), `src/vulcan-render`. **Read:** sections 2.1 (3, 4, 6), 2.2. **Skills:** `vulcan-codebase-view`, `desktop-ui:egui-rust`, `3d-engine-development:realtime-rendering-3d`.

- [ ] Four tools join `Tool::ALL` and `view.tool`: `cut` "Cut", `attach` "Attach", `drain_hole` "Drain hole", `paint` "Paint", with buttons and bars. `attach` and `paint` get their work in Task 24; until then their buttons are not shown.
- [ ] **What is drawn:** part, cavity and infill of a model are one object for selecting. A tool is drawn see-through, as ghosts are, and can be selected. A model with a skin is drawn by `Engine::skinned` as soon as that is there, until then plain.
- [ ] **Pick another model** (`view.pick_other` with `do`): the next click on another model runs `shape.join`, `shape.subtract` or `shape.intersect` with the selected one; the bar says "Click the model to cut with" (or join, or intersect); Escape leaves it.
- [ ] **Cut tool:** a plane through the middle of the selected model's box, level at first, drawn with the cross-section's plane and its fill, an arrow along its direction and two turn rings; reuse the gizmo's handles and `section.rs`. A click on a flat face puts the plane there, as `lay.rs` finds flat faces. The bar: keep (This side, Other side, Both), [Cut]. On a selected Cut step the same handles change that step by `shape.set_cut`, one gesture per drag, and the view shows the step's input. While the tool is on, the cross-section of the view is off.
- [ ] **Drain hole tool:** `ask_hole` under the pointer with the bar's width, shape and plug; the ghost is drawn like the support ghost. A click adds it; a click on a hole's wall or its rim selects that hole; dragging moves it over the surface as one gesture; Delete removes it. Over a place with no cavity the ghost is the ring only and the bar says "No cavity here".
- [ ] A drawn frame never waits for a ghost, a skin or a step.
- [ ] Tests in the crate's form: `the_cut_tool_makes_and_moves_one_step` (press [Cut], drag the arrow by 5 mm: `at` is 5 mm further, two undo steps in all); `a_click_drills_where_the_ghost_was`; `a_hole_is_dragged_over_the_surface` (one undo step); `a_tool_is_drawn_faint_and_can_be_selected`; `clicking_the_peg_after_subtract_cuts_with_it`.

**Done when:** test and clippy `vulcan-ui` and `vulcan-render` pass.

---

## Wave 8

### Task 24: View: Attach, Paint

**Files:** `src/vulcan-ui/src/view3d/` (create `attach.rs`, `paint.rs`); in `vulcan-ui/src/builtin_tree.rs` and `asks.rs` the three entries below. **Read:** sections 2.1 (5, 7), 2.2, 4.5, 4.7. **Skills:** as Task 23.

- [ ] **Attach tool:** a mark lies on the surface under the pointer. The first click takes the spot on the model that moves, the second the spot on another model; between them the first model is drawn as a ghost at `attach_ghost`. A second click on the same model starts over. Then `object.attach` runs and the bar shows turn, distance and [Detach], and the line "Supports do not avoid each other. Join the two to support them as one." with [Join]. With an attached model selected the tool shows its bar at once; dragging the mark moves `there` in one gesture.
- [ ] **Paint tool:** a ring of the brush's size lies on the surface. Dragging paints, with Shift it erases; spots stand half a radius apart; one drag is one item in one gesture. The bar: brush size (also `[` and `]` while the tool is on), [Fill] with its angle, [Erase], [Clear], and which step is painted: the selected Skin or Supports step, or else the model's last Skin step.
- [ ] Painted places are drawn tinted while the tool or the painted step is on: the faces inside the paint as the `Marking` of the renderer, by `find_paint` and `skinned`'s way of splitting faces, worked out on the workers; the stroke in progress is drawn at once as a band of the brush's width.
- [ ] The Object menu's Join, Subtract and Intersect now run `view.pick_other` with their `do`, so that the next click names the other model; the command search keeps the list.
- [ ] A spot under the pointer comes with its `origin` from the face that is hit.
- [ ] Tests: `two_clicks_attach_one_model_to_another` (the spots meet; one undo step); `a_drag_is_one_stroke` (one item, at least three spots, one undo step; with Shift `erase` is set); `painting_the_far_side_needs_a_look_at_it` (a thin wall: every spot faces the camera).

**Done when:** test and clippy `vulcan-ui` pass.

---

## Wave 9

### Task 25: The window joined, the whole way

**Files:** `src/vulcan-ui`, `src/vulcan/tests/`. **Read:** the whole of section 2; sections 6, 8. **Skills:** `vulcan-codebase-window`, `vulcan-codebase-view`.

- [ ] Go through section 2.1 in the real window with a cube and a peg made by the test's own files, by hand over control first, and mend what does not fit together between the parts of Tasks 20 to 24. Report each thing mended.
- [ ] Look for dead code the milestone left: functions copied and not called, settings nothing reads.
- [ ] Tests in `src/vulcan/tests/serve.rs`, in the form of those there: `hollow_drill_and_save` (hollow, the pocket problem, a hole, the problem gone, the file saved with less resin than the solid cube); `a_project_with_every_new_step_opens_as_it_was_saved` (hollow, holes with a plug, boolean, cut in two, skin with paint, attached model, rebuild: after opening, the same layers, by hash); `undo_walks_back_through_all_of_it` (to the import, and redo to the same shape keys). In `window.rs`: `the_four_tools_answer_the_pointer` (each tool: one click makes its step or item).

**Done when:** test and clippy `vulcan-ui` and `vulcan` pass.

---

## Wave 10

### Task 26: End run and documents (session)

- [ ] Drive the real window over MCP through section 2.1 on models A, B and C. **Expected:** each hollow model ends without a pocket once it is drilled; a hole made with 0.2 mm measures 0.20 mm or more on every side; the attached model follows; both halves are closed; a skin looks the same in the view, in Preview and in the layer images.
- [ ] Take readings 2, 5 and 6 again on the finished program, the hole ghost and a cut besides, and compare them with the goals of section 5. The large job is hollowed once and its time reported.
- [ ] Save hollow model A with a hole and compare a middle layer with the wall drawn from the exported STL by `compare_layers`.
- [ ] Pictures for the owner in `temp/m4/`: the cross-section of a hollow model with each pattern, a hole ghost, the peg as a faint tool in its block, the cut plane with handles, two halves, an attached model, each skin, a painted patch, the pocket warning.
- [ ] `docs/PLAN.md`: take milestone 4 out. `docs/TODO.md`: gaps, plugs and skins to be settled by test prints; what the readings left open; cutting parts of 3MF and AMF files stays. The state line in `.claude/CLAUDE.md`, and there under "Project" what building needs. The parent design's crate table gets `vulcan-shape`. The guides in `.claude/skills/`: `vulcan-codebase-graph` (crate, numbers of faces, places, roles, spare pieces, model inputs, attachments, paint, skins, how to add a shape step), `-cmd` (shape commands, tools, ghosts, pockets), `-view` (four tools, skinned meshes), `-window` (holes, paint, rows of steps).
- [ ] Empty `temp/m4/readings` and `temp/provenance` with `trash`.
- [ ] The milestone report with the review of the session's own rules.

---

## Where this plan departs from the design

| Design | Plan | Reason |
|---|---|---|
| 4.5: places of an attachment are found again when a shape changes, and the model follows | The model stands by the stored places. When the surface is found elsewhere (at most 0.5 mm off), Problems says "moved" and [Confirm] takes the new place | Otherwise the place of a model would depend on finished shapes: a block that is cut by the peg attached to it would wait for itself. Following the parent's moves, turns and scale needs none of that |
| 4.5: silent on moving an attached model by hand | Refused with one sentence; turn and distance stand in the bar | A move would either break the contact or be undone at once |
| 4.5: silent on the attached model's own supports | Its own lift is taken off its place | It would otherwise rise off its parent by its lift |
| 3.3: the cutter where it stands on the plate | Compared without what supports lift | Adding supports to a block would else move its hole by the lift |
| 3.3: "the model as it now stands" | Its shape before its supports | Supports are not part of a cutter, and a change of them would run the boolean again |
| 4.7: painted areas are a new kind of setting | A list of items, `paint`, with the kinds stroke and fill, on Skin and on Supports | Items already have numbers, on and off, commands, undo and saving. As a value inside a rule it would also be saved into rule lists for other models |
| 4.7: a rule with "where: painted area" | All painted rules of one Supports step share its paint; a second area needs a second Supports step | As above; a second step takes its raft and lift from the first |
| 2.1: "Tick Print it too" | A button | Unticking would have to delete a copy the person may have changed |
| 3.2: a face carries the step that made it, or 0 | Faces that Repair fills take their neighbour's number; faces on the walls of a hollow carry one more mark | A patch on the outside is outside to the person. The mark keeps skins and tips off the inside after a hole has joined it to the part |
| 3.4: scale further down is taken into account | Hollow with a pattern also takes the turn into account, and runs again when the model is tilted | "The floor of each cell" is a direction on the plate |
| 4.6: Outside and Holes | Told apart on the model as it was imported, upright | A tilt for printing should not change which walls have a skin |
| 4.6: Ripple follows the model's upright axis | The axis of the imported model, not the plate's | The same; the look belongs to the model |
| 4.2: trapped resin for models with a cavity or supports | Also for files that come in hollow already | They hold resin just as well |
| 8: slicing may have to add up each model by itself | Not needed; instead Hollow joins shells of one model that overlap | Each whole model adds up to 0 or 1, so models cannot fill each other. Two shells of one model can fill their own cavity |
| 4.3: detect a shell that crosses itself | Looked for only round the cutter | The sentence speaks of the cut; a search of the whole of model C would use up the 3 s |
| 7: the first task measures the triangle limit | Task 6, after the crate is in CI | It needs the crate |
| 6: tests | The fixed result in CI is an ordinary test of `vulcan-shape` | CI already runs all tests on three systems |
| 5: `vulcan-shape` depends on `vulcan-geom` and `vulcan-task` | And on `vulcan-prof`; `vulcan-ops` and `vulcan-cmd` use it | Every crate has the profiler; the hole under the pointer is worked out in `vulcan-cmd` |
