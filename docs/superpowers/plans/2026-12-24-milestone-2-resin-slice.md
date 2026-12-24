# Milestone 2, "First resin slice": implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: use parallel-subagent-development with this plan's Lanes section. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a program in which you load a model in any of six formats, place, copy, arrange and repair it, slice it for a resin printer, look through the layers, read time and resin, and save a `.pp1m` file that the Photon P1 Max can read.

**Architecture:** two new crates. `vulcan-resin` draws outlines into runs of grey and reads and writes the print file; `vulcan-profile` holds machine and resin values. The cutting, repair, hull and packing maths join `vulcan-geom`, the formats join `vulcan-io`. The plate gets a Slice step, which `vulcan-cmd` runs on command, one layer per piece of work. The window gains a Preview workspace and a Profiles window.

**Tech Stack:** Rust 1.99.0 (edition 2024), egui 0.38.1, wgpu 30.0.2, rmcp 3.17; new: tobj 4.0.5, ply-rs-bw 4.0.1, quick-xml 0.43, ufbx 0.11.8, fbxcel 0.9.0, parry3d 0.31, earcutr 0.5, png 0.18.

**Spec:** `docs/superpowers/specs/2026-12-24-milestone-2-resin-slice-design.md` ("the design"). Section numbers below refer to it. An implementer reads the sections its task names.

**Execution method:** parallel, owned by the running session

**Approved** on 2026-12-24 by the running session under the owner's authority of 2026-12-23. Reasons: every task traces to a section of the design; the changes it makes to the design (the crate table, a cutting plan that owns its meshes, preview pictures supplied by the window crate, the slice held per plate) are needed for the design to work and stay as small as they can; the libraries are the ones the design names.

**The request it serves:** the owner asked for an open-source slicer for resin and filament with a non-destructive step graph. This milestone makes the first file their resin printer can read. Their newest words: copy code from PrusaSlicer and OrcaSlicer where it fits.

## Global Constraints

These go into every brief.

**Code**
- Crates live in `src/vulcan-*`. New files start with `// SPDX-License-Identifier: AGPL-3.0-only`. Only `vulcan-ui` and `vulcan` may use egui.
- Lengths are millimetres (`f64`; mesh corners `f32`), angles radians, times seconds. Each physical value states its unit in its name or doc comment.
- A step is a pure function: same inputs and settings, same bytes, on any worker count.
- Heavy work runs on `vulcan-task`. No rayon: a copied rayon loop becomes `TaskContext::map_chunks` or `for_chunks_mut`. Functions that loop over a mesh take `&TaskContext` and return `Err(Cancelled)` when stopped.
- Every public item has a doc comment. Comments describe the code as it is: no plan, task, date, past version or project document, also not in names and texts. Cite the source of each algorithm and why it was chosen.
- Test bodies live in sibling files: `#[cfg(test)] mod tests;` with the body in `<stem>/tests.rs`. A helper for tests is behind `#[cfg(test)]` or in a `tests/` folder.
- No lint is silenced. No dead code.
- A text shown to a person is one plain sentence: a `Message` below the window, `define_texts!` in it. Changes to the project go through commands; a drag is one `GestureId`.
- Build paths with `std::path`. All runs on Windows, macOS and Linux.
- Delete files with `vulcan_io::recycle`, in tests too.
- No guard against input the product cannot send, no feature the task does not name.

**Copying**
- Sources, all read-only; the dispatcher gives the clone folders. Encrust at `47b062e` (AGPL-3.0-only; paths inside its `crates/`), PrusaSlicer at `e45e1e9` (AGPL-3.0), OrcaSlicer at `1a61ffd3` (AGPL-3.0).
- Copy with `git -C <clone> show <commit>:<path> > <target>`. Do not retype or read whole files: copy, rename, compile, and read only where the compiler or a cut leads you. Read C++ in ranges.
- Copied Encrust files get the AGPL line and `// Copyright (c) Encrust contributors`. A translated file keeps the copyright and licence lines of its source under our first line.
- Encrust's comments cite its own documents ("ADR 0088", `docs/design/...`): replace each by the reason itself. Its `tracing` calls go, unless they report a fault. `Scalar` is `f32`, `FastMap` is a `HashMap`.
- Copy only tests of behaviour this plan names.
- One provenance row per copied or translated file goes to `temp/provenance/task-<n>.md`: `| target | origin, path, commit, "changed" or "translated" | licence |`.

**Working in the shared tree**
- Several agents work in this tree at once. Write only the files your task names. Commit nothing. Do not touch the root `Cargo.toml`, a crate's `Cargo.toml` or `Cargo.lock` (only Task 1 does); if something is missing there, report it.
- Run cargo only like this, from the repository root, with your lane's letter in the folder and after `--cfg`, the same way every time so that earlier builds are reused:
  `CARGO_TARGET_DIR=target/lanes/a RUSTFLAGS="--cfg lane_a --check-cfg cfg(lane_a,lane_b,lane_c,lane_d)" node scripts/limited-cargo.mjs cargo test -p vulcan-graph -j 3`
- Below, "test `crate`" means that command for that crate. Expected: exit code 0 and every test passing. "clippy `crate`" means the same form with `cargo clippy -p <crate> --all-targets -j 3 -- -D warnings -D missing-docs`; expected: exit code 0.
- A line `#[cfg(lane_a)] pub mod x;` in a `lib.rs` hides a module from the other lanes while it is written. The session adds and strips these lines. Leave them alone.
- Format with `rustfmt --edition 2024 <your files>`; `cargo fmt` would rewrite other lanes' files.
- No `grep`, `sed` or heredocs in the shell; use the Grep and Read tools. Delete with `trash`. Scratch files go in `temp/`.
- Write the tests your task names, no more. Each fails without the code it covers. **A test that needs a finished step or job waits for it** (`PanelBench::wait_for_steps`, `Window::settle`, or pumping the engine until the job has ended) and never assumes it.
- Real print files stay in `reference-samples/`. No name, setting or value out of them goes into code, tests or documents.

## Review Focus

1. **A repair must not lose material:** the hollow box keeps 7,000 mm3, two boxes touching along one edge keep both volumes, and a mesh that stays open comes back unchanged (Task 7).
2. **A change while a slice runs, and Stop:** the last good slice stays, the unfinished file goes, and Save is refused for anything out of date (Task 15).
3. **Files from strangers:** a protected 3MF, a part by reference, mirrored places, inches (Task 12), and metres with Y up in FBX (Task 16).
4. **One edit on copies reaches all of them,** also after a tilt, and deleting the first copy loses nothing (Tasks 4 and 13).
5. **A disk that is full or a folder that is gone while saving:** the old file is untouched and the slice stays (Task 9 for the file, Task 15 for the slice).

## Lanes

Review timing of every group: phase end.

| Task | Lane | Wave | Writes | Waits on | Group | Risky |
|---|---|---|---|---|---|---|
| 1 Libraries, crates, shared names | a | 1 | root cargo files, `src/*/Cargo.toml`, `src/vulcan-{resin,profile}/src/lib.rs`, `scripts/check-crate-deps*`, unit and queue lines (listed in the task) | none | Base | no |
| 2 Reading program: slicing | b | 1 | `temp/m2/readings/slice/` | none | Readings | no |
| 3 Reading program: meshes and greys | c | 1 | `temp/m2/readings/meshes/` | none | Readings | no |
| 4 Plate steps, links, copies | a | 2 | `src/vulcan-graph`, `vulcan-ops/src/place.rs`, `vulcan-cmd/src/{steps/graph,shapes,engine}.rs`, `vulcan-render/src/gpu/tests.rs` | 1 | Graph | no |
| 5 Profiles | b | 2 | `src/vulcan-profile` | 1 | Profiles | yes (files) |
| 6 Drawing pixels | c | 2 | `vulcan-resin/src/raster*` | 1 | Slicing | no |
| 7 Repair | d | 2 | `vulcan-geom/src/repair*` | 1 | Shapes | yes |
| 8 Outlines | a | 3 | `vulcan-geom/src/outlines*` | 1, readings | Slicing | yes |
| 9 Print file and estimate | b | 3 | `vulcan-resin/src/{print,estimate}*` | 6 | Slicing | yes (files) |
| 10 Repair step, Slice step | c | 3 | `src/vulcan-ops`, `vulcan-cmd/src/files.rs` (one function) | 4, 5, 7 | Graph | no |
| 11 Hull, flat areas, arrange | d | 3 | `vulcan-geom/src/{hull,arrange}*` | 1 | Shapes | no |
| 12 One reader and writer, 3MF, AMF | a | 4 | `src/vulcan-io` | 1 | Formats | yes (files) |
| 13 Placement commands and copies | b | 4 | `vulcan-cmd/src/objects*` | 4, 11 | Placement | no |
| 14 Profile and plate commands | c | 4 | `vulcan-cmd/src/{profiles,plate}*` | 5, 9, 10 | Profiles | no |
| 15 The slice held per plate | d | 4 | `vulcan-cmd/src/{slice*,engine.rs,shapes.rs,session.rs}`, builders of `EngineConfig` and `Problem` | 6, 8, 9, 10 | Slicing | yes |
| 16 OBJ, PLY, FBX | a | 5 | `src/vulcan-io` | 12 | Formats | yes (files) |
| 17 File commands for all formats | b | 5 | `vulcan-cmd/src/{files.rs,files/,engine/tests.rs}`, callers of the STL commands | 4, 10, 12 | Formats | yes |
| 18 Mesh facts, problems, MCP reads | c | 5 | `vulcan-cmd/src/{engine.rs,mesh_facts*,problems*,answers.rs,control*,plate.rs,lib.rs}`, `src/vulcan-mcp`, `vulcan-ui/src/panel_context.rs` | 11, 13, 14, 15 | Slicing | yes |
| 19 Cut view, stripes, memory limit | d | 5 | `src/vulcan-render`, `vulcan-ui/src/{view3d/picture.rs,pictures.rs}`, `vulcan/src` | 4, 15 | View | yes |
| 20 Preview workspace, layer picture | a | 6 | `vulcan-ui/src/{app*,dock*,shell_mod.rs,shell_ui_mod.rs,builtin_tree.rs,sections.rs,preview/}` | 15, 17, 18, 19 | Window | no |
| 21 Tools and layer slider in the 3D view | b | 6 | `vulcan-ui/src/view3d/` | 13, 18, 19 | View | no |
| 22 Profiles window and plate bar | c | 6 | `vulcan-ui/src/{profiles/,editors*}` | 14, 18 | Window | no |
| 23 Settings, problems, plate in the graph | d | 6 | `vulcan-ui/src/{properties*,lists/,graph*,labels*,asks.rs}` | 15, 18 | Window | no |
| 24 The window joined, the whole way | a | 7 | `src/vulcan-ui`, `vulcan/tests/` | 16, 20 to 23 | Window | no |
| 25 Every-layer comparison | b | 7 | `vulcan-resin/src/compare*`, `vulcan-resin/examples/` | 9, 12 | Slicing | no |
| 26 End run and documents | session | 8 | `docs/`, `.claude/` | all, reviews, full test run | Readings | no |

Shared resources, one at a time, by the session: a timing run (readings 1, 3 to 6; Task 26) and the running Vulcan window (Task 26). Longest chain: 1, 4, 10, 15, 18, 20, 24, 26.

| Stop | Where | Kind |
|---|---|---|
| Which outline source is copied: the output-error measurement, result 6 | before Task 8 | stops this lane |
| Readings 1 and 4 | before Task 8 | stops this lane |
| Outline time on the large job after Task 8: if all stages together cannot meet 82 s, the rule of section 7.3 turns the choice | before Task 15 | stops this lane |
| Reading 6: PLY library or own binary reader | before Task 16 | stops this lane |
| Results 1 to 5 of the measurement | corrections come in with the copied files of Tasks 6 and 8; values with Task 9 | stops nothing: a late result is a small fix after the wave |

**Lines the session adds before each wave** (and strips to a plain `mod` afterwards):

| Wave | File | Lines |
|---|---|---|
| 2 | `vulcan-resin/src/lib.rs`; `vulcan-geom/src/lib.rs` | c: `pub mod raster`; d: `pub mod repair` |
| 3 | `vulcan-geom`; `vulcan-resin` | a: `pub mod outlines`; d: `pub mod hull`, `pub mod arrange`; b: `pub mod print`, `pub mod estimate` |
| 4 | `vulcan-cmd` | c: `mod profiles`, `pub mod plate`; d: `pub mod slice` |
| 5 | `vulcan-cmd`; `vulcan-ui` | c: `pub mod mesh_facts`, `mod problems`; d: `pub mod pictures` |
| 6 | `vulcan-ui` | a: `mod preview`; c: `mod profiles` |
| 7 | `vulcan-resin` | b: `pub mod compare` |

**After each wave the session:** strips the lane `#[cfg]`s; runs `cargo check --workspace --all-targets` and `cargo fmt --all`; merges `temp/provenance/*.md` into `docs/PROVENANCE.md`; runs `pnpm gate:commit`; commits. After wave 1 it also runs the two reading programs, alone on the machine, and writes the numbers into the briefs that wait for them. After wave 7: one review over all groups, then `pnpm gate:push`, then Task 26.

## What the readings decide

Each is a number with no pass or fail. The rule is fixed here, so no brief is written twice.

| Reading (section 13) | Taken by | Rule |
|---|---|---|
| 1 Stage times, 1 and 4 cuts | Task 2, session | Names the slowest stage; its task spends its work there: reading a file 12, outlines 8, the rest 15 |
| 2 The output errors | runs already | Section 14 of the design |
| 3 Size of the packed layers, time to copy | Task 2, session | Over 5 s: the session looks at saving again before Task 9 |
| 4 One layer on demand, first and next | Task 2, session | The plan is kept after the first look in any case. Over 1 s for the first: the layer picture says "Reading the shape" meanwhile (Task 20) |
| 5 Hull and closed check at 11.7 million triangles | Task 3, session | Together under 3 s: both when a mesh first appears. Else the hull only at the first need (Task 18) |
| 6 PLY and OBJ at 11 million triangles | Task 3, session | PLY slower than twice our STL reader: own reader for binary PLY, the library for text (Task 16) |
| 7 Which test models are closed | Task 3 | Names the model Task 26 repairs |
| 8 Libraries on three systems, program size | Task 1 here, CI at the first push | Over 60 MiB: a stop for the session |
| 9 Greys on shallow slopes in the current slicer's file | Task 3 | Whether Task 26 compares with "Smooth between layers" on |

## Record kinds and settings

Tasks 4 to 24 rely on these names; their briefs carry this table. Settings that are not listed stay as they are.

| Kind | New or changed settings |
|---|---|
| `scene.model` | `copy_of`: optional reference to the first model of its set. The first has none |
| `scene.plate` | `last`: optional reference to its last step. `machine`: text of the machine's profile file. `resin`: text of the resin's profile file as picked, empty when none is. `size` starts at 285.5, 214, 300 and is only written together with `machine` |
| `step.import` | `not_read`: text, what the file held and the import left behind |
| `step.repair` | `join_distance`: mm, 0.01, from 0 to 1. `fill_holes`: yes |
| `step.slice` | one input, `input`, that carries a plate and stays empty, since the step stands on its plate; one setting per resin field of Task 5, holding the value in use |

A resin or machine value of 0 means "not filled in" for the fields that Task 5 marks as such. The file of a profile leaves these out.

---
## Wave 1

### Task 1: Libraries, crates and shared names

**Files:** root `Cargo.toml`, `Cargo.lock`; `src/*/Cargo.toml`; create `src/vulcan-resin/src/lib.rs`, `src/vulcan-profile/src/lib.rs`; `scripts/check-crate-deps.mjs` and its test; `vulcan-task/src/pool.rs` and tests; `vulcan-graph/src/{value,project/values,eval/key}.rs`; `vulcan-ui/src/{units,editors}.rs`.

**Produces:**
```rust
// vulcan_task: the order workers read them; screen workers still take only Render and Interface
pub enum Queue { Render, Interface, LivePreview, Slicing, Background }
// vulcan_graph
pub enum Unit { Dimensionless, Millimetre, Radian, Second, MillimetrePerSecond, Celsius, GramPerMillilitre }
```

- [ ] Add the libraries of section 11.3 at the versions given there: `tobj`, `ply-rs-bw`, `quick-xml`, `ufbx`, `fbxcel` for `vulcan-io`; `parry3d`, `earcutr` for `vulcan-geom`; `png` for `vulcan-resin`; `zip` with its `deflate` feature for `vulcan-io` and `vulcan-resin`. Take a library already in the lock file at the version it has there when that fits the design's version.
- [ ] Make the two crates in the form of `vulcan-ops`: manifest, `profile` feature passed down, `doctest = false`, licence line, one `//!` sentence.
- [ ] Set `ALLOWED_WORKSPACE_DEPS` and the manifests to section 11.1, with one row changed: `vulcan-ops` may also use `vulcan-profile`. The Slice step's settings are the resin fields, and `step.set` checks them against the step's own schema. So: resin [prof, task, geom, io]; profile [prof, graph, io]; ops [prof, graph, geom, profile]; cmd adds resin and profile; ui adds profile.
- [ ] Add the queue and the units. Text forms in project files and MCP: `s`, `mm_per_s`, `celsius`, `g_per_ml`, in the form the existing units have. In the window: "s", "mm/s", "°C", "g/ml", no factor; drag steps 0.05 s, 0.1 mm/s, 1 °C, 0.01 g/ml.
- [ ] Extend the pool's order test: with one worker held busy, Slicing work starts before waiting Background work and after waiting LivePreview work. A screen worker leaves Slicing alone.
- [ ] Reading 8, this computer: `cargo build --release` and `pnpm lint:binary-size`. The new libraries are not linked in before code uses them, so also build one throwaway program in `temp/m2/readings/size/` that calls `ufbx` and `parry3d`, and report its size with and without them.

**Done when:** `cargo check --workspace --all-targets`, `pnpm lint:crate-deps`, `pnpm run test:scripts`, test `vulcan-task`, `vulcan-graph` and `vulcan-ui` pass. Report resolved versions that differ from the design.

### Task 2: Reading program for slicing

Throwaway code under `temp/m2/readings/slice/`, its own cargo workspace, never committed. It uses `vulcan-task`, `vulcan-io`, `vulcan-geom` by path and Encrust's `core-slicer`, `core-raster` and `format-anycubic` from its clone by path.

- [ ] One program, `slice-times <model.stl> <cuts per layer: 1 or 4>`, on our pool with its default workers, 0.05 mm layers, the P1 Max screen (11520 x 8640 over 285.5 x 214 mm). It prints milliseconds for: read, join corners, closed check, plan, outlines, draw, code and deflate, write. Outlines, draw and pack run one layer per piece of work; print their summed worker time and the wall time.
- [ ] It writes the packed layers into one ZIP, prints its size, and times copying every entry into a second ZIP with `raw_copy_file` (reading 3).
- [ ] It times one layer at 40% of the height with nothing prepared, then the next one with the plan kept (reading 4).
- [ ] Try it on a generated sphere of 100,000 triangles only. The session does the timed runs on the large job.

**Done when:** both cut counts print all numbers for the sphere. Hand over the exact command.

### Task 3: Reading program for meshes and greys

Throwaway code under `temp/m2/readings/meshes/`, in the same way.

- [ ] `mesh-times <model.stl>`: times `parry3d`'s convex hull over the corners, and a closed check that counts directed edges without a partner, on our pool (reading 5). It writes the mesh as binary PLY, text PLY and OBJ into `temp/` and times `ply-rs-bw` and `tobj` reading them, with our STL reader beside them (reading 6). It prints corners and faces of the hull, and the open edges.
- [ ] Run the closed check on every STL in `reference-samples/` and on the three trial models named in `docs/research/milestone-0-results.md` (reading 7). Report counts by neutral names ("large job", "small job", "MultiBenchy part 3").
- [ ] Reading 9, with the Python scripts in `temp/milestone-0/output/`: in the current slicer's file of the small job, on slopes under 30 degrees, how the grey of a pixel changes from layer to layer, against the exact covered share at one cut and the mean of 4 cuts. Report which of the two is nearer and by how much.

**Done when:** readings 7 and 9 are reported and `mesh-times` runs on a generated sphere. The session takes readings 5 and 6.

## Wave 2

### Task 4: Plate steps, what a link carries, copies

**Skill:** `vulcan-codebase-graph`. **Read:** sections 4 (Copies), 6 (In the project), 7.1.
**Files:** `vulcan-graph/src/{scene,step,eval,frames,project,bodies}.rs` and their folders, create `copies.rs`; the `InputDef` and call sites in `vulcan-ops/src/place.rs`, `vulcan-cmd/src/steps/graph.rs`; `Shapes` in `vulcan-cmd/src/shapes.rs` with its implementers; the plate size in `vulcan-render/src/gpu/tests.rs`.

**Produces:**
```rust
// step
pub enum Carries { Bodies, Plate, Layers }
pub struct InputDef { pub name: ParamName, pub label: String, pub needed: bool, pub carries: Carries }
trait StepType { /* as now */ fn makes(&self) -> Carries; }
pub enum Work<'a> { Placement(&'a dyn PlacementStep), Shape(&'a dyn ShapeStep), OnCommand }  // OnCommand: runs when a person asks; the evaluator leaves it alone
pub enum StepError { Cancelled, Failed(Message), FailedAt { why: Message, marks: Vec<[Vec3; 2]> } }  // marks: lines in the input's own coordinates, mm
// eval
pub struct StepInfo { /* as now */ pub marks: Arc<[[DVec3; 2]]> }  // lines in world mm; empty unless the step failed with marks
impl Evaluator { pub fn shape_key(&self, model: ObjectId) -> Option<blake3::Hash> }  // the key of the model's final bodies without their placement
trait Shapes { /* as now */ fn shape_key(&self, model: ObjectId) -> Option<blake3::Hash>; }  // vulcan_cmd
// scene
pub fn new_document_with(catalog: &Catalog, plate: ParamValues, step: &KindId, settings: ParamValues) -> Document;  // as new_document, with these plate settings and this one step on it
pub fn check_connect(document: &Document, types: &StepTypes, from: ObjectId, to: ObjectId, input: &ParamName) -> Result<(), Message>;
// copies
pub struct CopySpot { pub turn: f64, pub shift: DVec3 }  // from the first model: a turn about the vertical through its pivot, radians, then a shift, mm
pub fn set_of(document: &Document, model: ObjectId) -> Vec<ObjectId>;  // the first model, then its copies, oldest first; only the model itself when it has none
pub fn own_place(document: &Document, model: ObjectId) -> Option<ObjectId>;  // of a model with copies
pub fn shared_place(document: &Document, model: ObjectId) -> Option<ObjectId>;
pub fn add_copies(edit: &mut Transaction<'_>, model: ObjectId, spots: &[CopySpot]) -> Result<Vec<ObjectId>, EditError>;
pub fn separate(edit: &mut Transaction<'_>, model: ObjectId) -> Result<(), EditError>;
pub fn hand_over(edit: &mut Transaction<'_>, first: ObjectId) -> Result<(), EditError>;  // call before the first model is removed
// project
pub struct Section { pub axis: SectionAxis, pub at_mm: f64 }  pub enum SectionAxis { Layers, X, Y }
pub struct ViewState { /* as now */ pub layer: u32, pub section: Option<Section> }  // layer: from 0, the lowest
```

- [ ] The plate's settings of the table above. `steps_of`, `insert_step`, `remove_step` and `check_move_step` take a plate where they take a model. A plate's Slice step is not removed: refuse with "A plate needs its Slice step."
- [ ] `check_connect` compares `makes` of the source with `carries` of the input and refuses with "{from} makes {what}, but {to} needs {what}." A link from a step of an unknown kind stays allowed. The two callers in `steps/graph.rs` pass the step types their mod registers.
- [ ] `add_copies` on a model without copies splits its last Place step. Turn is applied X, then Y, then Z, so the split is exact: the shared Place keeps `turn` X and Y, the scales, the pivot and `move` Z; the own Place gets `turn` Z, `move` X and Y and the same pivot. The own Place goes to the end of the chain, also when other steps follow the Place. A model without a Place step gets an own Place with no change.
- [ ] In a set the own Place stays last: `insert_step` after it, or at the end, puts the step before it and links every own Place of the set to it. `keep_other_chains` treats a set as one user of a shared step, so moving or removing a shared step changes all copies.
- [ ] `separate` gives the model its own copies of the shared steps and clears `copy_of`. When one model is left in a set, its links stay as they are. `hand_over` makes the oldest copy the first.
- [ ] Project version 2, oldest reader 2. An older file is refused: `ProjectError::Older`, "This project was saved by an early test version of Vulcan and cannot be opened." The view file holds `layer` and `section`.
- [ ] Tests: `a_shared_step_changed_shows_on_both_copies` (scale the shared Place by 2; both world boxes double, both stay where they stand); `splitting_a_place_moves_nothing` (turn 0.3, 0.4, 0.5, scale 1.5, move 10, 20, 5: the matrix before and after differs by less than 1e-9); `a_new_step_goes_before_every_own_place`; `a_separated_copy_keeps_its_shape_and_ignores_later_edits`; `removing_the_first_model_keeps_the_copy`; `a_link_that_carries_layers_is_refused_by_a_bodies_input`. Evaluator tests wait until `is_settled`.

**Done when:** test `vulcan-graph`, `vulcan-ops` and `vulcan-cmd`, and clippy `vulcan-graph` pass.

### Task 5: Machine and resin profiles

**Files:** create `vulcan-profile/src/{lib,fields,profile,values,library,built_in}.rs` and tests. **Read:** sections 2.3, 6, 8.
**Consumes:** `vulcan_graph::{ParamDef, ParamType, ParamName, ParamValues, Value, Unit, SchemaError}`, `vulcan_io::{write_beside, recycle}`.

**Produces:**
```rust
pub enum Kind { Machine, Resin }
pub enum Group { Exposure, Movement, AntiAliasing, Resin }
pub struct Field { pub def: ParamDef, pub group: Option<Group>, pub of_machine: bool, pub zero_is_empty: bool, pub needed: bool }
pub fn fields(kind: Kind) -> &'static [Field];
pub struct Profile { pub kind: Kind, pub name: String, pub values: ParamValues, pub to_check: BTreeSet<ParamName>, pub copied_from: Option<String> }
impl Profile {
    pub fn new(kind: Kind, name: &str) -> Profile;
    pub fn from_text(text: &str) -> Result<Profile, ProfileError>;  pub fn to_text(&self) -> String;  // the JSON of its file
    pub fn set(&mut self, field: &ParamName, value: Value) -> Result<(), ProfileError>;  // clears its check mark
    pub fn missing(&self) -> Vec<&'static Field>;  // needed and empty
    pub fn for_machine(&self, machine: &Profile, name: &str) -> Profile;  // marks of_machine values that are filled in
}
pub struct MachineValues { pub name: String, pub maker: String, pub size_mm: DVec3, pub pixels: [u32; 2], pub mirrored: bool, pub layer_mm: [f64; 2], pub greys: u32, pub format: String }
impl MachineValues { pub fn of(profile: &Profile) -> MachineValues; pub fn pixel_mm(&self) -> [f64; 2] }
pub struct Library;
impl Library {
    pub fn open(folder: &Path) -> Library;  // folder/machines, folder/resins; a file that cannot be read is listed, not fatal
    pub fn all(&self, kind: Kind) -> &[Profile];  pub fn get(&self, kind: Kind, name: &str) -> Option<&Profile>;
    pub fn faults(&self) -> &[(String, ProfileError)];  pub fn is_built_in(&self, kind: Kind, name: &str) -> bool;
    pub fn free_name(&self, kind: Kind, wanted: &str) -> String;
    pub fn save(&mut self, profile: Profile) -> Result<(), ProfileError>;  pub fn rename(&mut self, kind: Kind, from: &str, to: &str) -> Result<(), ProfileError>;
    pub fn delete(&mut self, kind: Kind, name: &str) -> Result<(), ProfileError>;
    pub fn import(&mut self, file: &Path) -> Result<String, ProfileError>;  pub fn export(&self, kind: Kind, name: &str, to: &Path) -> Result<(), ProfileError>;
}
pub enum ProfileError { Newer, Field { label: String, reason: String }, NotAProfile, BuiltIn, NameTaken { name: String }, Io { reason: String } }
```

- [ ] Machine fields: `maker`, `size` (mm), `pixels_x`, `pixels_y`, `mirrored`, `layer_min`, `layer_max` (mm), `greys`, `format` (choice, `pp1m`).
- [ ] Resin fields, in display order. *Exposure:* `layer_height` (mm, up to 0.3), `exposure`, `bottom_exposure` (s, up to 600), `bottom_layers`, `transition_layers` (whole, up to 200), `light_power` (share, starts at 1), `values_from` (text). *Movement*, once with `bottom_` and once with `normal_` before the name: `lift_1`, `lift_2`, `return_1`, `return_2` (mm, up to 50), each with `..._speed` (mm/s, up to 30), and `rest_before_exposure`, `rest_before_lift`, `rest_after_lift` (s, up to 60). *Anti-aliasing:* `edges` (choice `smooth`, `off`), `faintest_grey` (0 to 255), `blur` (mm, up to 0.5), `smooth_between_layers` (no). *Resin:* `density` (g/ml, up to 5), `vat_temperature` (°C, starts at 20, up to 80), `resin_type` (text, starts as "standard resin normal"), `film`, `maker` (text). Plus `machine` (text, the machine's name).
- [ ] `zero_is_empty`: layer height, both exposures, light power, the first lift and return with their speeds, density. `needed`: the same without density, plus second-stage speeds when their height is not 0. `of_machine`: the groups Exposure and Anti-aliasing, and Movement, without `layer_height` and `values_from`.
- [ ] File: `{"vulcan": "resin", "version": 1, "name": ..., "values": {...}}`, values as plain numbers in the field's unit, empty ones left out, keys sorted. A newer version is refused; a value outside its limits is refused with the field's label. The file name is the profile's name with the characters no system allows replaced by "-", numbered when taken.
- [ ] Built in: "Photon P1 Max" with the values and sources of section 6. It is never written or deleted.
- [ ] Tests: `change_revert_export_import_gives_the_same_file` (bytes equal); `a_copy_for_another_machine_marks_what_depends_on_it` (exposure marked, density not; setting it clears the mark); `a_value_outside_its_limits_names_the_field` ("Exposure" in the text); `the_built_in_machine_cannot_be_overwritten`.

**Done when:** test and clippy `vulcan-profile` pass.

### Task 6: Drawing outlines into runs of grey

**Files:** create `vulcan-resin/src/raster.rs` and `vulcan-resin/src/raster/*`. **Read:** sections 2.2 (layer picture), 7.2, 8.
**Copy:** Encrust `core-raster/src/{area,blur,pixels,preview,rastered,runs,scanline,settings,rasterizer,mask}.rs`, `tests/analytic_areas.rs` and the tests of `runs`. `rasterizer.rs` is not in the design's list but holds the fill itself. Leave out `steps.rs`, supports, held layers and the grey ladder between layers.

**Produces:**
```rust
pub struct Screen { pub pixels: [u32; 2], pub size_mm: [f64; 2], pub mirrored: bool }
pub struct Edges { pub smooth: bool, pub faintest_grey: u8, pub blur_mm: f64 }
pub struct Rings<'a> { pub points: &'a [Vec2], pub ring_ends: &'a [u32] }  // mm, solid on the left, may overlap
pub struct LayerRuns;  // rows of equal grey, 0 to 255
impl LayerRuns { pub fn width(&self) -> u32; pub fn height(&self) -> u32; pub fn runs(&self) -> impl Iterator<Item = Run>; pub fn lit_px(&self) -> u64;
                 pub fn area_px(&self) -> f64;  // greys count by their share
                 pub fn picture(&self, from_px: [f64; 2], px_per_dot: f64, size: [u32; 2]) -> Vec<u8> }  // brightest pixel under each dot
pub struct Run { pub length: u32, pub grey: u8 }
pub fn draw(cuts: &[Rings<'_>], screen: &Screen, edges: &Edges) -> LayerRuns;  // several cuts: the plain mean of their covered shares, then faintest grey, then blur
```

- [ ] Nonzero rule: solid where the winding is above 0. Pixel rows run as the `.pp1m` layer images do in Encrust's writer; `mirrored` flips x.
- [ ] `picture` never builds the full layer. At more than one dot per pixel it repeats pixels.
- [ ] Tests, hand-worked on a screen of 8 x 4 pixels of 1 mm: `a_half_covered_pixel_is_half_grey` (128); `edges_off_gives_only_black_and_white`; `the_faintest_grey_lifts_a_faint_pixel` (a 5% pixel at faintest 100 becomes 100, an empty one stays 0); `a_blur_of_one_pixel_spreads_an_edge` (three values written out); `four_cuts_give_their_mean` (a pixel covered in 3 of 4 cuts: 191); `overlapping_rings_are_solid_and_a_cavity_is_empty`; `a_zoomed_out_picture_keeps_a_one_pixel_wall` (4 pixels to a dot: the wall is 255). Keep `analytic_areas`.

**Done when:** test and clippy `vulcan-resin` pass.

### Task 7: Repair

**Files:** create `vulcan-geom/src/repair.rs` and `vulcan-geom/src/repair/*`. **Read:** section 5.
**Copy:** Encrust `core-geometry/src/{mend,topology,orient,orient/nesting,triangulate}.rs`, `repair/{duplicates,edit,flat,holes,seams,shells,triangulation}.rs`, and the parts they call of `validate`, `region`, `buckets`, `hash` and ring areas. The corrected volume sum of `orient.rs` is not in the commit: the dispatcher gives it as a patch file. For rays use `parry3d`'s triangle mesh in place of Encrust's `bvh` and `ray`; long holes use `earcutr`.

**Produces:**
```rust
pub struct RepairSettings { pub join_distance_mm: f64, pub fill_holes: bool }
pub struct Repaired { pub mesh: Mesh, pub holes_filled: usize, pub corners_joined: usize, pub faces_dropped: usize, pub shells_dropped: usize, pub shells_turned: usize }
pub enum RepairError { Cancelled, StillOpen { edges: Vec<[Vec3; 2]> } }
pub fn repair(mesh: &Mesh, settings: &RepairSettings, task: &TaskContext) -> Result<Repaired, RepairError>;
pub fn open_edges(mesh: &Mesh, task: &TaskContext) -> Result<Vec<[Vec3; 2]>, Cancelled>;  // edges walked more often one way than the other
```

- [ ] Stage order: drop flat and double faces; join corners; drop open scraps under 1 mm2; make shells face the right way; fill holes; check with `open_edges`. Drop the `MendMethod` choice and `mend`'s `patched`. An edge that four faces share is split between the faces that belong together.
- [ ] The check replaces "keep the mesh as found": any open edge left is `StillOpen`. With `fill_holes` off, holes count as open edges too.
- [ ] Tests: `a_broken_cube_comes_out_closed` (one face missing, one double, one flipped, corners split by 0.005 mm: volume 1,000 mm3 within 0.1, no open edge); `a_hollow_box_keeps_its_cavity` (7,000 mm3 within 0.1); `two_boxes_touching_along_one_edge_keep_both_volumes`; `an_open_sheet_is_refused_with_its_edges` (fill off: 4 edges in the error); `the_result_is_the_same_on_1_and_7_workers` (mesh hashes equal).

**Done when:** test and clippy `vulcan-geom` pass.

## Wave 3

### Task 8: Outlines

**Source (the session fills in this one line from the measurement, result 6):** ______ PrusaSlicer `TriangleMeshSlicer.cpp`, or Encrust `core-slicer`. Until then the rule of section 7.3 stands: PrusaSlicer's. The interface, steps and tests below hold for both. **Also filled in:** readings 1 and 4, and corrections from results 1 to 4.

**Files:** create `vulcan-geom/src/outlines.rs`, `outlines/{lines,rings}.rs` and tests. **Read:** sections 7.2, 7.3.
**Translate (PrusaSlicer, `src/libslic3r/src/libslic3r/TriangleMeshSlicer.cpp`), only these ranges:** the intersection types 103-206, `slice_facet` 236-420, `slice_facet_at_zs` and `slice_make_lines` 436-530, `remove_tangent_edges` 949-1009, the chaining of lines into rings 1010-1617, `slice_mesh` 1947-2053. **Or copy (Encrust `core-slicer/src/`):** `bins, contour, engine, layer, plan, plane, solid, stitch`, without supports.

**Produces:**
```rust
pub struct SolidToCut { pub mesh: Arc<Mesh>, pub shape: DAffine3, pub places: Vec<PlateSpot> }  // shape: tilt, scale, height; the result is in mm
pub struct PlateSpot { pub turn: f64, pub shift: DVec2 }  // a turn about the vertical through the origin, radians, then a shift, mm
pub struct Outlines { pub points: Vec<Vec2>, pub ring_ends: Vec<u32>, pub closed_gaps: Vec<ClosedGap> }  // rings with the solid on their left
pub struct ClosedGap { pub solid: usize, pub place: usize, pub from: Vec2, pub to: Vec2 }
pub struct CutPlan;  // owns what it needs, so it can be kept between looks
impl CutPlan {
    pub fn new(solids: Vec<SolidToCut>, heights: &[f32], task: &TaskContext) -> Result<CutPlan, Cancelled>;  // heights in mm, rising
    pub fn outlines(&self, cut: usize) -> Outlines;
}
```

- [ ] `CutPlan` owns its solids through `Arc`. The design's borrowed form cannot be kept in the engine between two looks at a layer.
- [ ] The plan holds, for each height, the faces that cross it, built with `map_chunks`. `outlines` works on one height alone and is called from many workers at once. A copy costs only the turn and shift of the finished rings.
- [ ] A corner exactly on a cut gives one ring, not two or none. Gaps in a ring close by a straight line, up to the source's own limit, and are reported.
- [ ] Profiler scopes `slice.plan` and `slice.outlines`.
- [ ] Tests: `a_box_gives_one_ring_of_its_size_at_every_height` (also at a height through its corners); `overlapping_boxes_and_a_cavity_keep_their_winding` (the winding number at three points: 2, 1, 0); `a_small_gap_is_closed_and_reported` (one face missing: one ring, one gap); `a_copy_gives_the_rings_of_a_separate_model` (turn 0.7, shift 12, 5: points within 0.0005 mm); `the_outlines_are_the_same_on_1_and_7_workers`.

**Done when:** test and clippy `vulcan-geom` pass. The session then runs the slicing reading once with this module on the large job.

### Task 9: Print file and estimate

**Files:** create `vulcan-resin/src/print.rs`, `print/{code,settings,scene,reader,layers}.rs`, `estimate.rs` and tests. **Read:** sections 7.4 (Disk), 9.
**Copy:** Encrust `format-anycubic/src/{pwsz,rle}.rs`, `pwsz/{settings,scene,reader}.rs`, and from `core-format` the parts they use (`Fields`, the PNG encoder) and `job.rs`' `print_time_s` and `time_through_s`.

**Produces:**
```rust
pub struct Travel { pub height_mm: f64, pub speed_mm_s: f64 }
pub struct Moves { pub lift: [Travel; 2], pub back: [Travel; 2], pub rest_before_exposure_s: f64, pub rest_before_lift_s: f64, pub rest_after_lift_s: f64 }
pub struct PrintSettings { pub machine: String, pub screen: Screen, pub build_height_mm: f64, pub layer_mm: f64, pub exposure_s: f64, pub bottom_exposure_s: f64,
    pub bottom_layers: u32, pub transition_layers: u32, pub light_power: f64, pub bottom: Moves, pub normal: Moves, pub edges: Edges, pub smooth_between_layers: bool,
    pub resin: String, pub resin_maker: String, pub resin_type: String, pub film: String, pub density_g_ml: f64, pub vat_celsius: f64 }
pub struct LayerFacts { pub lit_px: u64, pub area_mm2: f64 }
pub struct PackedLayer;  pub fn pack(index: u32, runs: &LayerRuns, screen: &Screen) -> PackedLayer;  // coded and deflated; runs on the worker that drew it
pub struct LayerFile;  // a ZIP of finished layers
impl LayerFile { pub fn create(path: &Path) -> Result<LayerFile, PrintError>; pub fn add(&mut self, layer: PackedLayer) -> Result<(), PrintError>;  // in order
                 pub fn finish(self) -> Result<Layers, PrintError> }
pub struct Layers { pub path: PathBuf, pub facts: Vec<LayerFacts> }
pub struct Picture { pub size: [u32; 2], pub rgba: Vec<u8> }  pub const PREVIEW_SIZES: [[u32; 2]; 2] = [[224, 168], [336, 252]];
pub fn write_pp1m(to: &Path, settings: &PrintSettings, layers: &Layers, previews: &[Picture; 2], step: &mut dyn FnMut(f32) -> bool) -> Result<(), PrintError>;
pub struct PrintFile;  impl PrintFile { pub fn open(path: &Path) -> Result<PrintFile, PrintError>; pub fn settings(&self) -> &PrintSettings; pub fn layers(&self) -> u32; pub fn layer(&mut self, index: u32) -> Result<LayerRuns, PrintError> }
pub enum PrintError { NotAPrintFile { file: String }, DiskFull, Io { file: String, reason: String }, Stopped }
pub fn print_time_s(settings: &PrintSettings, layers: u32) -> f64;  pub fn resin_ml(layers: &[LayerFacts], layer_mm: f64) -> f64;
pub fn layer_png(runs: &LayerRuns, longest_side: u32) -> Vec<u8>;
```

- [ ] The 11 rows of section 9 as written there; the program name in the file is "Vulcan Slicer". What the measurement changes in a row marked [E], the brief states. Everything else follows Encrust's writer for this printer, including its build-platform and wait fields.
- [ ] `pack` makes a ZIP of one entry in memory, named as in the print file; `add` and `write_pp1m` move entries with `raw_copy_file`, so nothing is deflated twice. Saving writes beside the target and swaps, as `write_stl` does. A full disk is `DiskFull`: "Could not save: the disk is full."
- [ ] Greys are 4 bits: 0 stays 0, and a lit pixel never becomes 0. The estimate follows Encrust's formula, with the transition layers between the two exposures.
- [ ] Tests: `a_print_file_reads_back_the_same` (3 layers of 11520 x 8640, one all black, one with a white run of 10,000 pixels, one with greys: equal pixels after the 16-grey step and equal settings); `empty_names_are_left_out`; `the_time_adds_exposure_rests_and_moves` (2 bottom and 3 normal layers, total worked out by hand); `a_save_that_cannot_be_written_keeps_the_old_file`.

**Done when:** test and clippy `vulcan-resin` pass.

### Task 10: Repair step and Slice step

**Skill:** `vulcan-codebase-graph`. **Files:** create `vulcan-ops/src/{repair,slice}.rs` and tests; modify `vulcan-ops/src/{lib,import}.rs`; `new_editor` in `vulcan-cmd/src/files.rs`.
**Consumes:** `vulcan_geom::repair`, `vulcan_profile::{fields, Kind, Library}`, Task 4's step types.
**Produces:** kinds `step.repair` and `step.slice` as in the settings table; `pub fn new_project(catalog: &Catalog) -> Document`, which calls `scene::new_document_with` with the built-in machine's text and size and one Slice step; `new_editor` uses it.

- [ ] Repair reads `PlacementUse::Nothing` and repairs each body. Facts: "2 holes filled, 14 corners joined", with only what is not 0, or "Nothing to repair". `StillOpen` becomes `FailedAt`: "Could not close this model: {count} open edges are left. The model was not changed."
- [ ] Slice: `Work::OnCommand`, makes `Layers`, one input that carries `Plate`; its settings are `fields(Kind::Resin)` grouped as there. `step.add` does not offer it.
- [ ] Import gains `not_read`; its facts read "11,700,000 triangles; textures were not read".
- [ ] Tests: `repair_fills_a_hole_and_says_so`; `a_model_that_stays_open_fails_with_its_edges` (marks not empty, last good result still drawn); `moving_a_model_does_not_repair_it_again` (same body `Arc` after a Place change). Each waits until the evaluator is settled.

**Done when:** test `vulcan-ops` and `vulcan-cmd`, and clippy `vulcan-ops` pass.

### Task 11: Hull, flat areas and arrange

**Files:** create `vulcan-geom/src/{hull,arrange}.rs`, `arrange/{aside,mask,occupied}.rs` and tests. **Read:** section 4.
**Translate:** PrusaSlicer `src/slic3r-shared/src/Slic3r/App/Plater/PlaceOnFaceGizmoPlanes.cpp` (272 lines). **Copy:** Encrust `core-plate/src/{arrange,aside,mask,occupied}.rs`, `arrange/tests.rs`, and what they call of `place.rs` (`all_clear`) and `turn.rs` (`turn_about`).

**Produces:**
```rust
pub struct Hull { pub points: Vec<Vec3>, pub faces: Vec<[u32; 3]> }
pub fn convex_hull(mesh: &Mesh) -> Hull;  // parry3d
impl Hull { pub fn bounds(&self, placement: &DAffine3) -> Option<Box3> }  // equals the box of the whole mesh
pub struct FlatArea { pub normal: DVec3, pub outline: Vec<DVec3>, pub area_mm2: f64 }  // hull coordinates with `shape` applied; the outline drawn slightly inside the area
pub fn flat_areas(hull: &Hull, shape: &DAffine3) -> Vec<FlatArea>;  // largest first
pub struct Footprint;  impl Footprint { pub fn of(parts: &[(Arc<Mesh>, DAffine3)], task: &TaskContext) -> Result<Footprint, Cancelled> }  // 1 mm cells
pub struct ArrangeSettings { pub gap_mm: f64, pub edge_mm: f64, pub turns: bool }  // default 3, 2, true
pub struct Moved { pub index: usize, pub quarter_turns: u8, pub about: DVec2, pub shift: DVec2, pub beside: bool }
pub fn arrange(items: &[Footprint], plate_mm: DVec2, settings: &ArrangeSettings, task: &TaskContext) -> Result<Vec<Moved>, Cancelled>;
```

- [ ] Flat areas: join hull faces whose normals differ by less than 0.001 per axis; leave out areas under 5 mm2 or with an inner angle under 10 degrees.
- [ ] Arrange keeps Encrust's rules: the better of two packings; a plate whose models already stand clear is left alone only when packing leaves some out; what does not fit goes past the right edge. `turns: false` allows no quarter turn.
- [ ] Tests: `the_hull_has_the_box_of_its_mesh` (turned by 0.3 about each axis, within 0.001 mm); `a_wedge_offers_its_faces_and_no_sliver` (a wedge with a 1 mm2 facet: 5 areas); `arranged_models_never_overlap_and_stay_on_the_plate` (12 L-shapes on 100 x 100 mm: every pair of masks clear, all inside); `the_ones_too_many_stand_beside_the_plate`.

**Done when:** test and clippy `vulcan-geom` pass.

## Wave 4

### Task 12: One reader and one writer, 3MF and AMF

**Files:** create `vulcan-io/src/{models,three_mf,amf}.rs`, `three_mf/{model,package,parse,write}.rs` and tests; modify `{lib,error,stl}.rs`. **Read:** section 3.
**Copy:** Encrust `core-mesh-io/src/three_mf.rs`, `three_mf/{model,package,parse}.rs`, `export/three_mf.rs`, without textures. **Translate:** OrcaSlicer `src/libslic3r/Format/AMF.cpp` (1604 lines; read the parser context and the writer, skip its presets and config).

**Produces:**
```rust
pub enum Format { Stl, Obj, Ply, ThreeMf, Amf, Fbx }
impl Format { pub const ALL: [Format; 6]; pub fn of(path: &Path) -> Option<Format>; pub fn extensions(self) -> &'static [&'static str]; pub fn not_written(self) -> &'static str }  // for example "names and colours", or empty
pub struct ReadModel { pub name: String, pub colour: Option<[u8; 3]>, pub mesh: Mesh, pub copies: Vec<ReadCopy> }  // mm, first placement worked in, corners not joined
pub struct ReadCopy { pub turn: f64, pub shift: DVec3 }  // about the vertical through the file's origin, then a shift
pub struct ReadFile { pub models: Vec<ReadModel>, pub not_read: Vec<NotRead> }
pub enum NotRead { Textures, VertexColours, OtherSettings, Supports, Curves, MixedMaterials, Animation, Lights }  impl NotRead { pub fn text(self) -> &'static str }
pub fn read_models(path: &Path, step: &mut dyn FnMut(f32) -> bool) -> Result<ReadFile, MeshIoError>;
pub struct WriteModel { pub name: String, pub colour: Option<[u8; 3]>, pub parts: Vec<(Arc<Mesh>, DAffine3)> }
pub fn write_models(path: &Path, models: &[WriteModel], step: &mut dyn FnMut(f32) -> bool) -> Result<(), MeshIoError>;
// MeshIoError gains: UnknownFormat { file }, Protected { file }, Malformed { file, format, reason }
```

- [ ] Each object of a file stays apart. Places of one object that differ only by a turn about the vertical and a shift become `copies`; any other place, also a mirror, becomes its own model with the place worked into its corners and its faces turned back.
- [ ] `Protected`: "This 3MF file is protected and cannot be read." A model without a name takes the file's. AMF reads millimeter, inch, feet, meter and micron, plain or zipped, told apart by content.
- [ ] OBJ, PLY and FBX are matched by `Format::of`; until their readers exist `read_models` answers `UnknownFormat` for them.
- [ ] Tests: `three_mf_keeps_names_colours_and_places` and `amf_keeps_names_colours_and_places` (two named, coloured boxes written and read back: corners within 0.0001 mm); `three_mf_in_inches_with_parts_by_reference` (a 1 inch box is 25.4 mm); `the_same_object_placed_twice_is_a_copy_and_a_mirrored_one_is_not`; `a_zipped_amf_reads`; `a_protected_3mf_says_so`.

**Done when:** test and clippy `vulcan-io` pass.

### Task 13: Placement commands and copies

**Skill:** `vulcan-codebase-cmd`. **Files:** `vulcan-cmd/src/objects.rs`, `objects/{object,place,select,tests}.rs`; create `objects/{lay,copy,arrange}.rs`. **Read:** section 4.
**Consumes:** Tasks 4 and 11; `Shapes::{bodies, world_box, end_frame}`; `placed_bounds`.

**Produces:** `pub(crate) fn arrange_command() -> CommandDef` (Task 18 registers it; the tests here do so in a small mod), and

| Command | Settings | Key |
|---|---|---|
| `object.lay_flat` | `object`, `direction`: a point used as a direction in the model's own coordinates | none; the tool has F |
| `object.drop` | `objects`, else the selection | End |
| `object.copy` | `objects`, else the selection; `count` 1 to 1,000 | Ctrl+D |
| `object.separate` | `objects`, else the selection | none |
| `plate.arrange` (job) | `plate`, `gap` 3 mm, `turns` yes | A |

- [ ] `place_target` on a model with copies: a sideways move and a turn about the vertical go to its own Place; height, any other turn and scale go to the shared Place. A drag that holds both parts writes both in one entry.
- [ ] Lay flat turns the direction down and drops the model; the smallest turn that does it. Drop reads all bodies of the model, and of a group as one piece.
- [ ] Copies stand in a row to the right of the model, 3 mm apart. Copying a group copies the group and its models. `object.delete` calls `hand_over` first.
- [ ] Arrange: a group is one footprint. The work runs on `LivePreview`; its finish compares `shape_key` and placement of every model with those it started from and, if one differs, changes nothing and says "A model changed while arranging, so nothing was moved."
- [ ] `object.set` refuses `size` on a plate: "The plate takes its size from the machine."
- [ ] Tests: `a_tilted_wedge_laid_flat_rests_at_0` (lowest point within 0.0001 mm, the chosen normal points down); `a_tilt_after_copying_reaches_every_copy`; `arranging_keeps_the_layout_of_a_group`; `a_change_while_arranging_moves_nothing`. Each pumps until steps and job have ended.

**Done when:** test `vulcan-cmd` and clippy `vulcan-cmd` pass.

### Task 14: Profile and plate commands

**Skill:** `vulcan-codebase-cmd`. **Files:** create `vulcan-cmd/src/{profiles,plate}.rs` and tests. **Read:** sections 2.3, 6, 11.4.
**Consumes:** `vulcan_profile::*`, `vulcan_resin::print::PrintFile`.
**Produces:**
```rust
pub(crate) type SharedLibrary = Arc<Mutex<Library>>;  // held by the mods, as FileMod holds SharedRuns
pub(crate) struct ProfileMod { pub(crate) library: SharedLibrary }  pub(crate) struct PlateMod { pub(crate) library: SharedLibrary }
pub fn picked_resin(document: &Document, plate: ObjectId) -> Option<Profile>;  pub fn machine(document: &Document, plate: ObjectId) -> Option<Profile>;
pub fn changes(document: &Document, plate: ObjectId) -> Vec<ParamName>;  // values in use that differ from the picked resin
pub fn print_settings(document: &Document, plate: ObjectId) -> Option<PrintSettings>;
pub(crate) fn resin_from_print(file: &Path, name: &str) -> Result<Profile, Message>;
```

- [ ] `plate.set_machine` and `plate.set_resin` take `plate` and `name`. They write the profile's text, the plate size, and all values into the Slice step, in one entry. Another resin drops the project's changes and says "2 changes to My grey were dropped." when there were any.
- [ ] `profile.*` of section 11.4. All take `kind` and `name`; `profile.set` also `values`, the `values` object of a profile file as text, so one Save is one command; `rename` and `copy_to` take the new name, `copy_to` the machine; `import` and `export` a path; `save_from_project` a plate and a name, which may be new.
- [ ] Setting a profile the plate uses also updates the plate, as one entry: values the project had changed stay changed. Undo does not reach the saved profile. Setting the built-in machine makes a copy named "My Photon P1 Max" and picks it.
- [ ] Import takes a profile file or a `.pp1m`; for the latter, name and values come from the file and `values_from` says "read from {file}".
- [ ] Tests: `choosing_another_resin_drops_the_changes_and_one_undo_brings_both_back`; `saving_a_resin_in_use_updates_the_project_in_one_entry`; `a_project_keeps_its_values_without_the_profiles` (saved, library emptied, opened); `a_resin_reads_out_of_a_print_file` (written by the test).

**Done when:** test and clippy `vulcan-cmd` pass.

### Task 15: The slice held per plate

**Skill:** `vulcan-codebase-cmd`. **Files:** create `vulcan-cmd/src/slice.rs`, `slice/{input,run,save}.rs` and tests; modify `engine.rs`, `shapes.rs`, `session.rs`, and every place that builds an `EngineConfig` or a `Problem`. In `engine/tests.rs` the test that sets the plate's size sets its name instead. **Read:** sections 2.4, 7, 9, 12.
**Consumes:** `CutPlan`, `draw`, `pack`, `LayerFile`, `write_pp1m`, `Evaluator::shape_key`. Read the plate's machine text and the Slice step's settings with `vulcan_profile`; Task 14 is written in this same wave.

**Produces:**
```rust
pub struct Fix { pub label: Message, pub act: FixAct }
pub enum FixAct { Run { command: CommandId, params: ParamValues }, Select { model: ObjectId, step: Option<ObjectId> }, FillIn { setting: ParamName }, ShowLayer(u32) }
pub struct Problem { /* as now */ pub fixes: Vec<Fix> }
pub struct Refusal { pub why: Message, pub fix: Option<Fix> }
pub enum SliceState { Nothing, Running, Stopped { why: Option<Message> }, Ready, OutOfDate { why: Message } }
pub struct SliceInfo { pub state: SliceState, pub layers: u32, pub layer_mm: f64, pub done: Vec<Range<u32>>, pub job: Option<JobId>, pub beside: usize, pub cannot_slice: Option<Refusal>, pub cannot_save: Option<Refusal>, pub numbers: Option<SliceNumbers>, pub gaps: Vec<LayerGaps> }
pub struct SliceNumbers { pub time_s: Option<f64>, pub resin_ml: f64, pub weight_g: Option<f64> }
pub struct LayerGaps { pub model: ObjectId, pub count: usize, pub layers: Range<u32> }
pub struct SeenLayer { pub index: u32, pub z_mm: f64, pub area_mm2: f64, pub runs: LayerRuns, pub old: bool }
impl Engine { pub fn slice(&self, plate: ObjectId) -> SliceInfo; pub fn look_at(&mut self, plate: ObjectId, layer: u32); pub fn seen_layer(&self, plate: ObjectId) -> Option<Arc<SeenLayer>> }
pub trait PlatePictures: Send + Sync { fn draw(&self, bodies: &[(Arc<Mesh>, DAffine3, [f32; 3])], plate_mm: DVec3, size: [u32; 2]) -> Option<Vec<u8>>; }  // RGBA
pub struct EngineConfig { /* as now */ pub pictures: Option<Arc<dyn PlatePictures>> }
// commands slice.run (job, Ctrl+R) and slice.save (job, Ctrl+Shift+E): plate; save also path
```

- [ ] Input: every visible model on the plate, exact box against the build volume. Wholly beside the plate: left out and counted. Partly outside, a failed step, no resin, or no layer height: `cannot_slice`. Bodies with one mesh whose placements differ only by a turn about the vertical and a shift are one `SolidToCut`.
- [ ] Key: `blake3` over shape key and placement of those models, screen, layer height and the four anti-aliasing values. `sync` compares it on every document change, so undo makes a slice good again. The reason in `OutOfDate` names the first difference: "lid was moved", "the layer height was changed".
- [ ] Run: `JobKind::Export` on `Queue::Slicing`, `map_chunks` with one layer per chunk: cut (4 heights when smoothing between layers), draw, pack. Packed layers go into the file in order behind one lock, early ones waiting in a map. Cuts are at the middle of each layer; empty layers above the top are not written. A new file takes the old one's place only when it is finished; Stop, a fault or a change of the key drops the unfinished one. On a change the job is cancelled and the state is `Stopped` with the reason.
- [ ] Look: `look_at` cuts and draws one layer on `LivePreview` with a plan kept per key, and keeps the last 8 pictures. The plan of an outdated slice stays until a new one is asked for, with `old: true`.
- [ ] Save: `cannot_save` for a needed value that is missing ("My grey has no bottom exposure.", `FillIn`), an outdated or missing slice ([Slice again]) or a broken step. Pictures come from `pictures`; without one, plain pictures in the view's background colour. A failed save leaves the slice.
- [ ] Profiler scopes for section 12: `slice.read`, `slice.check`, `slice.draw`, `slice.pack`, `slice.save`.
- [ ] Tests, on a 10 mm box with a small machine text of 200 x 200 pixels; each pumps until the job has ended: `the_layers_have_the_same_bytes_with_1_and_8_workers`; `stop_and_a_change_leave_the_last_good_slice`; `undo_makes_the_slice_good_again`; `a_new_exposure_keeps_the_slice`; `a_model_1_mm_over_the_edge_is_named_and_not_sliced`; `a_missing_exposure_stops_the_save`; `a_save_into_a_missing_folder_keeps_the_slice`.

**Done when:** test `vulcan-cmd`, ten times in a row, and clippy `vulcan-cmd` pass.

## Wave 5

### Task 16: OBJ, PLY and FBX

**Files:** create `vulcan-io/src/{obj,ply,fbx}.rs` and tests; modify `models.rs`. **Read:** section 3. **The session fills in:** reading 6, so whether binary PLY gets its own reader.

- [ ] OBJ with `tobj`, faces cut into triangles, one model per `o`, one colour from the material file; own writer. PLY with `ply-rs-bw`, joined; writes binary little-endian. FBX read with `ufbx`, which turns axes to Z up and units to mm on load; written with `fbxcel` as binary 7.4: one mesh, one material and one node per model, units and axes stated.
- [ ] Say what was left behind with `NotRead`.
- [ ] Tests, two named boxes written and read back, corners within 0.0001 mm and what the table promises: `obj_keeps_shape_and_names`, `ply_keeps_the_shape` (and a text file), `fbx_keeps_names_and_colours`. Plus `an_fbx_in_metres_with_y_up_reads_upright_in_mm` (a 1 x 2 x 3 m box: 3,000 mm high along its own up).

**Done when:** test and clippy `vulcan-io` pass.

### Task 17: File commands for all formats

**Skill:** `vulcan-codebase-cmd`. **Files:** `vulcan-cmd/src/files.rs` (move import and export into `files/{import,export}.rs`), `engine/tests.rs`; callers of the two STL commands: `vulcan-ui/src/{app,builtin_tree,fixtures}.rs`, `lists/objects.rs`, `view3d/{bars,menu}.rs`, `vulcan/tests/{serve.rs,common/mod.rs}`.
**Consumes:** `read_models`, `write_models`, `Format`, `copies::add_copies`, `join_equal_corners`.
**Produces:** `file.import` (Ctrl+I) and `file.export` (Ctrl+E) with the settings of today's STL commands, which go, and `step.replace_file` for every format.

- [ ] A file with one model gives a model; with several, a group named after the file that keeps their layout, on the plate and centred as a whole. Colours and `not_read` are stored; `copies` become copies.
- [ ] Replacing a file that holds several models joins them into one mesh.
- [ ] The job holds its meshes and adds them to the store in its finish, so a cancelled import leaves none. The export job reads dropped meshes on its worker; the command passes hashes and placements.
- [ ] A full disk reads "Could not save: the disk is full."
- [ ] Tests: `a_file_with_two_objects_becomes_a_group_in_one_entry`; `a_broken_file_beside_a_good_one_is_named`; `a_cancelled_import_leaves_no_mesh`. Each pumps until the job has ended.

**Done when:** test `vulcan-cmd`, `vulcan-ui` and `vulcan` pass.

### Task 18: Mesh facts, problems, and what MCP reads

**Skill:** `vulcan-codebase-cmd`. **Files:** create `vulcan-cmd/src/{mesh_facts,problems}.rs` and tests; modify `engine.rs`, `answers.rs`, `control.rs`, `control/json.rs`, `plate.rs` (one line), `lib.rs`, `vulcan-mcp/src/serve.rs`, `vulcan-ui/src/panel_context.rs`. **The session fills in:** reading 5.

**Produces:**
```rust
pub struct MeshFacts { pub hull: Hull, pub open_edges: usize }
impl Engine { pub fn mesh_facts(&self, mesh: &Arc<Mesh>) -> Option<Arc<MeshFacts>>; pub fn world_box(&self, model: ObjectId) -> Option<Box3>; pub fn library(&self) -> MutexGuard<'_, Library> }
impl PanelContext<'_> { /* the same three, and */ pub fn slice(&self) -> SliceInfo; pub fn seen_layer(&self) -> Option<Arc<SeenLayer>> }  // vulcan_ui; of the project's plate
// ControlRequest gains ReadProfiles, ReadSlice { plate }, ReadLayer { plate, layer, longest_side }; tools read_profiles, read_slice, read_layer
```

- [ ] Register `ProfileMod` and `PlateMod`, the latter also with `arrange_command()`. The library's folder is `profiles` in `EngineConfig::data`.
- [ ] Facts of a mesh are worked out once on `Background` after it first appears and live as long as the mesh. `world_box` uses the hull, and all corners only until it is there.
- [ ] Problems, each with its fixes: not closed ("knob is not closed: 14 open edges", [Repair], which runs `step.add`); out of bounds ("lid sticks out 3.2 mm on the right", [Arrange]; too low, [Drop to plate]); beside the plate; closed gaps ("lid: 3 gaps closed, layers 40-42", [Go to], [Repair]); a failed repair ([Show them], a `Select`); an unreadable profile file.
- [ ] `read_layer` answers a PNG without a window. A wait for `steps_ready` also waits for facts.
- [ ] Tests: `an_open_model_offers_repair_and_the_offer_works`; `a_model_over_the_edge_says_side_and_distance` (1.0 mm, right); `profiles_slice_and_layer_are_read_over_control`. Each waits for steps, facts and jobs.

**Done when:** test `vulcan-cmd` and `vulcan-mcp`, and clippy for both and `vulcan-ui`, pass.

### Task 19: Cut view, stripes, memory limit, pictures

**Skills:** `3d-engine-development:realtime-rendering-3d`, `vulcan-codebase-view`. **Files:** `vulcan-render/src/gpu.rs`, `gpu/{blocks,overlay}.rs`, new `gpu/cut.rs`, shaders, `gpu/tests.rs`; `vulcan-ui/src/{view3d/picture,pictures}.rs`; `vulcan/src/{main,serve}.rs`.

**Produces:**
```rust
pub struct CutPlane { pub normal: DVec3, pub at: DVec3 }  // keeps the side against the normal
pub struct Scene<'a> { pub items: &'a [SceneItem], pub plate: DVec3, pub handles: &'a GizmoDrawing, pub cut: Option<CutPlane>, pub mark_outside: bool }
impl ViewRenderer { pub fn new(device: &Device, queue: &Queue, memory_bytes: u64) -> ViewRenderer; pub fn draw(&mut self, camera: &Camera, size: [u32; 2], scene: &Scene<'_>) -> &TextureView }
pub const MESH_MEMORY_BYTES: u64 = 1 << 30;
pub fn picture(device: &Device, queue: &Queue, camera: &Camera, size: [u32; 2], scene: &Scene<'_>) -> Vec<u8>;  // RGBA
// vulcan-ui
pub struct ViewPictures;  // implements vulcan_cmd::slice::PlatePictures on a device opened at the first save
```

- [ ] The cap follows the slicer's rule: a first pass adds +1 for each back face and -1 for each front face that the cut leaves, into a signed float picture; the plane is then drawn in one flat colour where the sum is above 0, at its own depth. So cavities stay open and overlapping bodies join. Picking leaves out what is cut away.
- [ ] Outside the build volume a model is red with stripes in world space, never by colour alone.
- [ ] Meshes in view always stay; others go, least recently drawn first, once all together pass the limit.
- [ ] Tests, on one shared device: `a_cut_hollow_box_shows_a_flat_cap_and_an_open_middle`; `the_part_outside_the_plate_is_marked`; `a_mesh_out_of_view_goes_when_memory_is_short`.

**Done when:** test `vulcan-render` and `vulcan-ui`, and clippy for both pass.

## Wave 6

All four: **skills** `desktop-ui:egui-rust`, `desktop-ui:creative-editor-ux-design`, `vulcan-codebase-window`. **Read:** sections 2.1 to 2.5. Texts are those of the design, through `define_texts!`. Tests use `PanelBench` and wait for steps and jobs. **Done when:** test and clippy `vulcan-ui` pass.

### Task 20: Preview workspace and layer picture

**Files:** `vulcan-ui/src/{app,dock,shell_mod,shell_ui_mod,builtin_tree,sections}.rs`; create `preview/{mod,layer,summary}.rs` and tests.

- [ ] `Workspace::{Prepare, Preview, Graph}`; `Dock` holds three `Slots`. Keys Ctrl+1, Ctrl+3, Ctrl+4; Ctrl+2 stays free. Preview: left `preview.layer`, centre the 3D view, right `preview.settings` (the Slice step through `object_fields`) over `preview.summary`, bottom Problems and Tasks. A saved layout file of two workspaces still loads.
- [ ] Layer picture: `look_at` for `ViewState::layer`, a texture built from `LayerRuns::picture` on `Queue::Interface`; wheel zooms at the pointer, drag pans, pixel grid from 4x, [Fit], [1:1], Z and mm2; an old layer is dimmed. Arrow keys pan and + and - zoom when it has the focus.
- [ ] Summary and state line: every row of section 2.4 for slicing, with its button; the numbers with "about"; share done, time left, Stop.
- [ ] `slice.run` started from the window opens Preview. File, Object and Step menus gain the new commands.
- [ ] Tests: `a_slice_run_opens_preview_and_shows_the_numbers`; `an_empty_plate_says_so_and_a_change_marks_the_slice_old`.

### Task 21: Tools and layer slider in the 3D view

**Skill, also:** `vulcan-codebase-view`. **Files:** `vulcan-ui/src/view3d/*`; create `view3d/{lay,slider,section}.rs`.

- [ ] Tool `lay_on_face` (F): the flat areas of the selected model light up, the one under the pointer brighter; a click runs `object.lay_flat`; Esc leaves. Areas come from the hull once per model and shape.
- [ ] Bar: Copy asks "How many?" in the bar, Enter makes them; Arrange with distance and turn switch. The handles write through the same commands as before.
- [ ] Commands `view.layer` (a number, or a step of 1 or 10; Page Up, Page Down, with Shift 10) and `view.section` (on, axis, position; X). Both write `ViewState`. In Preview the section starts on, along the layers, at the layer shown; elsewhere off, with a handle to drag.
- [ ] Layer slider at the right edge of the panel, beside the picture: layers not yet sliced hatched, a box for a number or a height in mm, and the nearest layer that exists after a new slice.
- [ ] `Bounds::exact` gives way to `PanelContext::world_box`. The marks of a selected failed step are drawn as lines.
- [ ] Tests: `a_click_on_a_flat_area_lays_the_model_on_it`; `the_slider_and_the_cut_show_the_same_layer` (`layer` 5 at 0.05 mm: cut at 0.275 mm).

### Task 22: Profiles window and plate bar

**Files:** create `vulcan-ui/src/profiles/{mod,bar,window,rows}.rs` and tests; `editors.rs`.
**Produces:** `pub(crate) fn plate_bar(ui: &mut Ui, cx: &mut PanelContext<'_>) -> Option<OpenProfiles>`, `pub(crate) struct ProfilesWindow` with `open(&mut self, at: OpenProfiles)` and `show(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>)`.

- [ ] Bar: machine and resin drop-downs with "Import a resin", "New resin", "Profiles..."; `*2` for the changes; [Slice], [Save], off with the reason as hint.
- [ ] Window as in section 2.3. Changes stay in the window until Save, which runs `profile.set` once. Closing asks with the three named buttons. A `zero_is_empty` field at 0 shows an empty box, and "needed to save" when it is needed. A check mark goes with [ok] or a change.
- [ ] Tests: `a_changed_value_shows_its_old_one_and_the_arrow_brings_it_back`; `closing_with_changes_offers_three_named_ways`.

### Task 23: Settings, problems, and the plate in the graph

**Files:** `vulcan-ui/src/properties.rs`, `lists/{objects,steps,problems}.rs`, `graph.rs`, `graph/{level,draw,input}.rs`, `labels.rs`, `asks.rs`.

- [ ] On a Slice step the value under a changed setting, and the arrow, come from `picked_resin` in place of the setting's default; [Save to resin] runs `profile.save_from_project` and asks for a name.
- [ ] Problems and failed step rows draw a button per `Fix`. `FillIn` puts the focus into the field.
- [ ] Copies carry a mark with the hint "Shares its steps with 2 models"; the menu has Copy, Make separate, Drop to plate. The export dialog says under the file name what the format leaves out.
- [ ] Opening the plate in the Graph shows its models leading into Slice. A wrong wire shows the refusal.
- [ ] Tests: `the_repair_button_adds_a_step_and_its_row_says_what_it_did`; `a_changed_exposure_shows_the_profile_value_under_it`.

## Wave 7

### Task 24: The window joined, and the whole way

**Skills:** `desktop-ui:egui-rust`, `vulcan-codebase-window`. **Files:** `vulcan-ui/src/{app,shell_mod}.rs`, fixes in `src/vulcan-ui`; `vulcan/tests/{window,serve}.rs`.

- [ ] Draw `plate_bar` under the menus in Prepare and Preview, and `ProfilesWindow` over the dock; "Profiles..." in the Edit menu.
- [ ] Test `from_a_file_to_a_saved_print_file` in `window.rs`, driven by names, clicks and keys, with `settle` after every action: new resin with values, import a 10 mm box with one face missing, [Repair], F and a click, Ctrl+D with 2, A, Ctrl+R, wait for the slice, Page Up, change the exposure, Ctrl+Shift+E. The numbers say 200 layers at 0.05 mm and 3.0 ml within 1% (three boxes), and `profile.import` of the saved file gives a resin with the new exposure. It uses a small machine profile, so the run stays short.
- [ ] The MCP session test gains `slice.run`, `read_slice` and `slice.save`.

**Done when:** test `vulcan-ui` and `vulcan` pass, ten times in a row for `vulcan`.

### Task 25: Every-layer comparison

**Files:** create `vulcan-resin/src/compare.rs`, `compare/{edges,truth}.rs` and tests, `vulcan-resin/examples/compare_layers.rs`. **Read:** section 10. Ideas from the trial's scripts in `temp/milestone-0/output/`.

**Produces:** `pub fn compare(ours: &mut PrintFile, theirs: &mut PrintFile, model: &Mesh, task: &TaskContext) -> Result<Report, CompareError>`; `Report` holds the shift between the files, totals, and per layer the one-sided regions (pixels, place, who the model proves right) and the edge distances of straight, thin and corner points.

- [ ] One shift for the whole file, found on the middle layers. The judge counts the winding of the mesh round the point. Layers are compared in parallel, never more than one full picture pair per worker.
- [ ] Test `a_known_shift_and_a_missing_region_are_found`: two files of 5 layers, one shifted by 3 pixels, one region of 150 pixels missing on layer 3; the report gives 3.0 pixels within 0.05, layer 3 first, and the model as proof.

**Done when:** test `vulcan-resin` passes and the example writes its report for the two files of the test.

## Wave 8

### Task 26: End run and documents (the session)

Uses the running window and the timing runs, one at a time. Real files stay in `reference-samples/`; pictures go to `temp/pictures/`.

- [ ] Drive section 2.1 from step 1 to 11 in the real program over MCP: a resin read out of one of the owner's own files, the open model named by reading 7 for Repair. One picture per step for the owner, with one plain line each.
- [ ] Time the large job, STL to saved file, with the profiler, three runs: target 82 s. Then all MultiBenchy files in one drop. Report the stages either way.
- [ ] Run `compare_layers` on the large and the small job. Judge by section 10; name the cause of each group over 2 pixels.
- [ ] Open the saved files in UVtools and Photon Workshop and read size, layers, resin and times there.
- [ ] Remove the finished items from `docs/PLAN.md` and `docs/TODO.md` (the whole part "Before steps make new meshes"); add what is open. Update the state line of `.claude/CLAUDE.md`, its MCP and crate facts, and the four `vulcan-codebase-*` skills. Add the settled [E] rows to the design.
- [ ] Empty `temp/m2/readings` and `target/lanes` with `trash`. Review the rules the session set for itself.

**Done when:** `pnpm gate:push` passes on a clean tree and the milestone report lists every number beside its target.
