# Milestone 1, "The core": implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: use parallel-subagent-development with this plan's Lanes section. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a program in which you import STL models, group them, stack and re-order steps, preview any step, jump through every edit, save, survive a crash and reopen; and the same session run by an outside program with no window.

**Architecture:** eleven Rust crates in one direction, from `vulcan-prof` up to `vulcan`. One command path (`Engine::run`) serves window, keys, search, MCP and tests. A caching evaluator works out shapes on one worker pool with ordered queues. Much code is copied from Seamwright and Encrust.

**Tech Stack:** Rust 1.99.0 (edition 2024), egui 0.38.1, wgpu 30.0.2, rmcp 3.17; Node 22 and pnpm for the check scripts.

**Spec:** `docs/superpowers/specs/2026-12-23-milestone-1-core-design.md` ("the design"). Section numbers below refer to it; an implementer reads the sections its task names.

**Execution method:** parallel, owned by the running session

**Approved** on 2026-12-23 by the running session, under the owner's authority of the same day. Also approved: lanes sharing a crate behind temporary `cfg` lines, the added commands of tasks 12, 13, 16 and 24, and `windows-sys`.

**The request it serves:** the owner asked for a non-destructive step graph like Houdini's, workers fed by ordered queues, scope profiling from day 1, and every operation open to MCP, scripts, tests and other developers.

## Global Constraints

These go into every brief.

**Code**
- Crates live in `src/vulcan-*`. New files start with `// SPDX-License-Identifier: AGPL-3.0-only`. Only `vulcan-ui` and `vulcan` may use egui.
- Lengths are millimetres (`f64`; mesh corners `f32`), angles radians. Each physical value states its unit in its name or doc comment.
- A step is a pure function: same inputs and settings, same bytes, on any worker count. Nothing random without a saved seed.
- Every public item has a doc comment. No `# Examples` sections. Comments describe the code as it is: no plan, task, date, past version or project document. Cite the source of each algorithm.
- Test bodies live in sibling files: `#[cfg(test)] mod tests;` with the body in `<stem>/tests.rs`. Test helpers are behind `#[cfg(test)]` or in a `tests/` folder.
- No lint is silenced. Delete dead code.
- An error shown to a person is one plain sentence, a `Message`.
- Build paths with `std::path`. All runs on Windows, macOS and Linux.
- Files are deleted into the recycle bin (`trash`), in tests too.
- No rayon. No guard against impossible input, no feature the task does not name.

**Copying**
- Sources: Seamwright at commit `503432f` (GPL-3.0-only; paths below are inside its `src/`) and Encrust at `47b062e` (AGPL-3.0; paths inside its `crates/`). The dispatcher gives both clone folders. They are read-only.
- Copy with `git -C <clone> show <commit>:<path> > <target>`, not from the clone's working tree, which has unrelated edits. Do not retype or read whole files: copy, rename, compile, and read only where the compiler or a cut leads you.
- Renames: `seamwright_doc` becomes `vulcan_graph`, its `view` camera types become `vulcan_geom::view`, every other `seamwright_x` becomes `vulcan_x`, the product name in texts becomes "Vulcan Slicer". Remove `# Examples` blocks with one scripted replace (`node -e`), not by hand.
- A copied Seamwright file keeps its GPL-3.0-only first line. A copied Encrust file gets the AGPL line and a copyright line naming the Encrust authors as its licence file does.
- Copy only tests of behaviour we keep.
- Write one provenance row per copied file to `temp/provenance/task-<n>.md`, in the form of `docs/PROVENANCE.md`: `| target | origin, path, commit, "changed" if so | licence |`.

**Working in the shared tree**
- Write only the files your task names. Commit nothing. Do not touch `Cargo.toml` files or `Cargo.lock`; if a dependency or feature is missing, report it.
- Run cargo only like this, from the repository root, with your lane's letter in both places, in every wave, so earlier builds are reused:
  `CARGO_TARGET_DIR=target/lanes/a RUSTFLAGS="--cfg lane_a" node scripts/limited-cargo.mjs cargo test -p vulcan-graph -j 3`
- Below, "test `crate`" means that command for that crate. Expected: exit code 0 and every test passing.
- A line `#[cfg(lane_a)] pub mod scene;` in a `lib.rs` hides a module from every other lane while it is being written. The session adds these lines before a wave and removes the `#[cfg]` after it. Leave them alone; the compiler's "unexpected cfg" warning is expected.
- Format with `rustfmt --edition 2024 <your files>`; `cargo fmt` would rewrite other lanes' files.
- No `grep`, `sed` or heredocs in the shell; use the Grep and Read tools. Delete with `trash`. Scratch files go in `temp/`.
- Write the tests your task names, no more.

## Review Focus

1. **One broken file among several dropped:** the good ones come in as one entry, the broken one is named (task 16).
2. **A save that cannot be written** (folder gone, disk full): the old file is untouched and the project still counts as changed (task 16).
3. **New or Open while an import still runs:** the late result changes nothing in the new project (task 16).
4. **Esc in the middle of a drag:** every value returns and no history entry stays (task 5).
5. **Names with spaces and non-English letters,** in files and models (task 23 uses `Größe 2.stl` and `Mein Kit.vulcan`).

## Lanes

Review timing of every group: phase end.

| Task | Lane | Wave | Writes | Waits on | Group | Risky |
|---|---|---|---|---|---|---|
| 1 Workspace, profiler, basic shapes | a | 1 | root cargo files, `src/*/Cargo.toml`, `src/*/src/lib.rs`, `src/vulcan-prof`, `src/vulcan-geom` | none | Base | no |
| 2 Rust gates and CI | b | 1 | `scripts/`, `package.json`, `.github/` | none | Scripts | no |
| 3 Worker pool, corner joining | a | 2 | `src/vulcan-task`, `src/vulcan-geom/src/weld*` | 1 | Base | yes |
| 4 STL and mesh files | b | 2 | `src/vulcan-io` | 1 | Base | no |
| 5 Records and history | c | 2 | `src/vulcan-graph` | 1 | Graph | no |
| 6 Camera and handle maths | d | 2 | `src/vulcan-render` | 1 | View | no |
| 7 Scene, step types, Import, Place | a | 3 | `vulcan-graph/src/{scene,step,frames}*`, `src/vulcan-ops` | 3, 4, 5 | Graph | no |
| 8 Project file | b | 3 | `vulcan-graph/src/project*` | 4, 5 | Graph | no |
| 9 Command core | d | 3 | `src/vulcan-cmd` | 3, 4, 5 | Commands | no |
| 10 Tidy, history list, working folder | c | 3 | `vulcan-graph/src/{layout,history_list,working_folder}*` | 5 | Commands | yes (locks) |
| 11 Evaluator | a | 4 | `vulcan-graph/src/eval*` | 7 | Graph | yes |
| 12 Edit, selection and object commands | b | 4 | `vulcan-cmd/src/objects*` | 7, 9 | Commands | no |
| 13 Step and graph commands | e | 4 | `vulcan-cmd/src/steps*` | 7, 9 | Commands | no |
| 14 Control requests, MCP server | c | 4 | `vulcan-cmd/src/control*`, `src/vulcan-mcp` | 9, 10 | Commands | yes (access) |
| 15 Window: leaf files | d | 4 | `src/vulcan-ui` | 6, 9 | Window | no |
| 16 Engine and file commands | a | 5 | `vulcan-cmd/src/{engine,files,answers}*` | 8, 10 to 14 | Commands | yes |
| 17 Mesh drawing and picking | e | 5 | `vulcan-render/src/gpu*` | 3, 6 | View | yes |
| 18 Window: menus, bars, panel frame | d | 5 | `src/vulcan-ui` | 11, 14, 15 | Window | no |
| 19 Window: docking, prompts, settings | d | 6 | `vulcan-ui/src/{dock,invoke,prefs_window,recovery_ui,toolkit_timers}*` | 16, 18 | Window | no |
| 20 3D view panel | e | 6 | `vulcan-ui/src/view3d/` | 16, 17, 18 | View | no |
| 21 List panels | b | 6 | `vulcan-ui/src/lists/` | 16, 18 | Window | no |
| 22 Graph workspace | c | 6 | `vulcan-ui/src/graph/` | 10, 16, 18 | Window | no |
| 23 `vulcan serve` and the session test | a | 6 | `src/vulcan` | 16 | Commands | yes |
| 24 The window itself | d | 7 | `vulcan-ui/src/{app,shell_mod,shell_ui_mod,builtin_tree,control}*`, `vulcan/src/{main,dialogs}.rs`, `vulcan/build.rs` | 19 to 23 | Window | yes |
| 25 Profiler panel and viewer page | e | 7 | `vulcan-ui/src/profiler/`, `vulcan-prof/src/on/`, `tools/profile-viewer/` | 18 | View | no |
| 26 The session in the window | d | 8 | `vulcan/tests/`; fixes in `src/vulcan-ui` | 24 | Window | no |
| 27 Project skills, agents, code graph | b | 8 | `.claude/skills/`, `.claude/agents/` | 24, 25 | Scripts | no |
| 28 End run and documents | session | 9 | `docs/`, `.claude/CLAUDE.md` | all, reviews, full test run | Scripts | no |

Shared resource: the running Vulcan window, used only by task 28. Longest chain: 1, 5, 9, 15, 18, 19, 24, 26, 28.

| Stop | Where | Kind |
|---|---|---|
| None left: both trials have reported | | |

**Lines the session adds before each wave** (and strips to a plain `mod` afterwards):

| Wave | File | Lines |
|---|---|---|
| 2 | `vulcan-geom/src/lib.rs` | a: `pub mod weld` |
| 3 | `vulcan-graph/src/lib.rs` | a: `pub mod scene`, `step`, `frames`; b: `pub mod project`; c: `pub mod layout`, `history_list`, `working_folder` |
| 4 | `vulcan-graph`; `vulcan-cmd` | a: `pub mod eval`; b: `pub mod objects`; e: `pub mod steps`; c: `pub mod control` |
| 5 | `vulcan-cmd`; `vulcan-render` | a: `pub mod engine`, `mod files`, `mod answers`; e: `pub mod gpu` |
| 6 | `vulcan-ui` | d: `mod dock`, `invoke`, `prefs_window`, `recovery_ui`, and with the `profile` feature `toolkit_timers`; e: `mod view3d`; b: `mod lists`; c: `mod graph` |
| 7 | `vulcan-ui` | d: `mod app`, `shell_mod`, `shell_ui_mod`, `builtin_tree`, `control`; no lane: `#[cfg(feature = "profile")] mod profiler` |

**After each wave the session:** strips the lane `#[cfg]`s; runs `cargo check --workspace --all-targets` and `cargo fmt --all`; merges `temp/provenance/*.md` into `docs/PROVENANCE.md`; runs `pnpm gate:commit`; commits. After wave 8: one review over all groups, then `pnpm gate:push`, then task 28.

## Record kinds and settings

Tasks 7 to 26 rely on these names; their briefs carry this table. `node` is a list of 0 or 2 numbers: empty means the automatic layout places it. `offset` is a list of 0 or 12 numbers, a matrix by columns: empty means none.

| Kind | Settings (type, default) |
|---|---|
| `scene.model` | `name` text; `colour` text `#rrggbb` or empty; `visible` yes; `parent` optional reference to a model or group; `offset`; `plate` reference; `last` reference to its last step; `node` |
| `scene.group` | as model without `last`, plus `move` (mm), `turn` (rotation), `scale` (one factor, 1, from 0.0001 to 10000), `pivot` (mm) |
| `scene.plate` | `name`; `size` point, default 285.696, 214.272, 300 mm. The plate covers x 0 to width, y 0 to depth, z = 0 |
| every `step.*` | `label` text; `colour`; `on` yes; `fold` optional reference; `node`; `version` whole number; `frozen` no; `kept_meshes` list of meshes; `kept_frames` list of numbers (12 for the frame, then 12 per mesh); `kept_key` text; one optional reference per input, named as in `inputs()` (the first is `input`) |
| `step.import` | `file_name` text; `mesh` mesh; `left_out` whole number; `reference_point` (mm, in imported coordinates: the middle of the mesh's box, written at import, kept by "Replace file"; attached models follow it). No inputs |
| `step.place` | `move` (mm); `turn` (rotation about X, then Y, then Z); `scale_x`, `scale_y`, `scale_z` (1, from 0.0001 to 10000); `scale_linked` yes; `pivot` (mm, in imported coordinates, so earlier steps carry it along) |
| `graph.fold` | `name`, `colour` |

---
## Wave 1

### Task 1: Workspace, profiler and basic shapes

**Files:** create `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, and for each of `vulcan-prof`, `-task`, `-geom`, `-io`, `-graph`, `-ops`, `-cmd`, `-mcp`, `-render`, `-ui`, `vulcan`: `src/<crate>/Cargo.toml` and `src/<crate>/src/lib.rs` (`main.rs` for `vulcan`).
**Copy:** `seamwright-prof/src/**`; Encrust `core-geometry/src/mesh.rs`; `seamwright-doc/src/view/mod.rs` (camera types only: `ViewCamera`, `Projection`, `PoseFault`, `CameraPose`).

**Produces:**
```rust
// vulcan_prof: as in Seamwright. Macros group!, scope!, frame!; Session, start, start_from_env; feature "profile"; NAME_TAG = "vulcan-timer:"
// vulcan_geom
pub struct Mesh { pub vertices: Vec<Vec3>, pub faces: Vec<[u32; 3]> }  // [A]
impl Mesh { pub fn new(vertices: Vec<Vec3>, faces: Vec<[u32; 3]>) -> Mesh; pub fn is_empty(&self) -> bool;
            pub fn corners(&self, face: usize) -> [Vec3; 3]; pub fn bounds(&self) -> Option<Box3>; pub fn hash(&self) -> MeshHash;
            pub fn bytes(&self) -> u64 }  // memory held
pub type MeshHash = blake3::Hash;
pub struct Box3 { pub min: DVec3, pub max: DVec3 }
impl Box3 { pub fn of(points: impl IntoIterator<Item = DVec3>) -> Option<Box3>; pub fn union(self, other: Box3) -> Box3; pub fn centre(self) -> DVec3;
            pub fn size(self) -> DVec3; pub fn corners(self) -> [DVec3; 8]; pub fn transformed(self, by: &DAffine3) -> Box3 }
pub fn placed_bounds(mesh: &Mesh, placement: &DAffine3) -> Option<Box3>;  // exact, reads every corner
pub mod view { ViewCamera, Projection, PoseFault, CameraPose }
```

- [ ] Write the workspace manifest (resolver 3, edition 2024, version 0.0.0, AGPL-3.0-only, `publish = false`) with every library of section 12 at the version given there, with the features Seamwright's manifest uses. Also the "carried over" list, `tracing-subscriber`, `log`, `profiling`; `trash` also for `vulcan-graph`. zip with no default features: mesh entries are stored, not packed again. tokio also gets `signal`. rmcp for `vulcan`'s tests also gets its client with the reqwest HTTP transport. `windows-sys` (feature `Win32_System_Console`) for `vulcan` on Windows only: see task 23. Optimise `blake3` and `zstd` in the dev profile.
- [ ] Write the crate manifests with the "may use" column of section 10, plus `vulcan-prof` everywhere. Each crate passes a `profile` feature down. Libraries set `[lib] doctest = false`.
- [ ] `rust-toolchain.toml`: channel `1.99.0`, components rustfmt and clippy.
- [ ] Copy the profiler with its tests. Remove the rule against scopes inside tasks. Environment names start with `VULCAN_`.
- [ ] Write `vulcan-geom` (`mesh.rs`, `box3.rs`, `view.rs`). The hash covers corner bytes and then triangle bytes, both little-endian, each led by its count. Keep Encrust's box tests that still apply.
- [ ] Every other `lib.rs` holds the licence line and a `//!` sentence; `main.rs` an empty `main`.

**Done when:** `cargo check --workspace --all-targets`, test `vulcan-prof` (also with `--features profile`) and test `vulcan-geom` pass. Report resolved versions that differ from section 12.

### Task 2: Rust gates and CI

**Files:** modify `scripts/gates.toml`, `package.json`, `.github/workflows/ci.yml`.
**Copy** from Seamwright `scripts/`, each with its `.test.mjs`: `check-crate-deps`, `check-inline-tests`, `check-module-docs`, `check-debug-code`, `check-test-seams`, `cargo-doc-strict`, `check-binary-size`, `check-profile-compiled-out`.

- [ ] Copy and rename. `ALLOWED_WORKSPACE_DEPS` holds the table of section 10 (every crate also `vulcan-prof`); interface crates are `vulcan-ui` and `vulcan`. Size limit 60 MiB. Timer tag `vulcan-timer:`.
- [ ] Remove the worked-examples mode from `cargo-doc-strict`, with its nightly toolchain and tests.
- [ ] Add the `package.json` entries `lint:crate-deps`, `lint:inline-tests`, `lint:module-docs`, `lint:debug-code`, `lint:test-seams`, `docs:api:rust`, `lint:binary-size`, `lint:profile-compiled-out`. `test:scripts` also runs `tools/`.
- [ ] Add CI jobs `rust`, `rust-release`, `rust-profile` as in Seamwright, on all three systems, with `dtolnay/rust-toolchain@1.99.0` and the Mesa driver step on Linux, and a manifest entry for each step. Commands: `cargo fmt --all -- --check` (commit); `cargo clippy --all-targets -- -D warnings -D missing-docs`, `cargo test --all -- --skip timed_`, `pnpm docs:api:rust`, `cargo build --release`, the size and profile checks, and clippy and tests with `--features vulcan/profile` (push); the `timed_` tests (CI only). No lint for private items.

**Done when:** `pnpm run test:scripts` and `pnpm lint:gate-manifest` pass.

## Wave 2

### Task 3: Worker pool and corner joining

**Result of the queue trial:** ordered queues alone dropped about one frame in eight, because long pieces held every worker. Keeping workers back for the screen and running the others at a lower operating-system priority brought it to about one in two hundred. So:
- `screen_workers` take only Render and Interface work, at normal priority. Default: 2 with 8 or more workers in all, 1 with 2 to 7, 0 with a single worker.
- All other workers read every queue in order and run at below-normal thread priority (crate `thread-priority` 3, already in the manifest). When the system refuses the change, log it once and go on.
- Pieces of 2 to 4 ms are still the aim for loops, so that cancel and the queue order act quickly.
**Files:** create `vulcan-task/src/{lib,pool,task,loops,stats}.rs`, `vulcan-geom/src/weld.rs` and tests.
**Copy:** Encrust `core-geometry/src/weld.rs`, only `point_key`, `first_copies` and the face renumbering. The trial's `temp/milestone-0/queues/src/pool.rs` is throwaway code: ideas only.

**Produces:**
```rust
pub enum Queue { Render, Interface, LivePreview, Background }  // the order workers read them
pub struct PoolConfig { pub workers: usize, pub screen_workers: usize }  // default: processors - 1, at least 1
#[derive(Clone)] pub struct Pool;
impl Pool {
    pub fn new(config: PoolConfig) -> Pool;
    pub fn submit<T: Send + 'static>(&self, queue: Queue, name: &'static str, work: impl FnOnce(&TaskContext) -> T + Send + 'static) -> Task<T>;
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static);  // called whenever a task ends
    pub fn stats(&self) -> PoolStats;  // per queue: waiting, running, longest wait; per worker: task name
}
pub struct Task<T>;
impl<T> Task<T> { pub fn try_take(&mut self) -> Option<TaskEnd<T>>; pub fn wait(self) -> TaskEnd<T>; pub fn cancel(&self); pub fn progress(&self) -> f32 }
pub enum TaskEnd<T> { Done(T), Cancelled, Panicked(String) }
pub struct Cancelled;
impl TaskContext {
    pub fn set_progress(&self, share: f32);
    pub fn check(&self) -> Result<(), Cancelled>;
    pub fn map_chunks<T: Sync, R: Send>(&self, items: &[T], chunk: usize, f: impl Fn(usize, &[T]) -> R + Sync) -> Result<Vec<R>, Cancelled>;
    pub fn for_chunks_mut<T: Send>(&self, items: &mut [T], chunk: usize, f: impl Fn(usize, &mut [T]) + Sync) -> Result<(), Cancelled>;
}
// vulcan_geom::weld
pub struct Joined { pub mesh: Mesh, pub left_out: usize }
pub fn join_equal_corners(soup: &Mesh, context: &TaskContext) -> Result<Joined, Cancelled>;
```

- [ ] Write the tests, see them fail, then the code:
  - `render_work_starts_before_waiting_background_work`: one worker held busy; submit ten Background, then ten Render; the first ten to start are Render.
  - `loops_give_the_same_bytes_on_any_worker_count`: `map_chunks` and `join_equal_corners` on a generated soup of 200,000 triangles, with 1, 2 and 7 workers; `assert_eq!` on results and on `mesh.hash()`.
  - `a_loop_inside_a_task_finishes_on_one_worker`; `a_panic_in_a_task_leaves_the_worker_alive` (the end is `Panicked`, the next task runs); `cancel_stops_a_loop_between_chunks`; `a_screen_worker_leaves_background_work_alone`: with two workers of which one is kept back and the other held busy, a Background task waits while a Render task runs.
  - `a_triangle_with_two_equal_corners_is_left_out`: `left_out == 1`, and `-0.0` joins with `0.0`.
- [ ] Loops: the caller claims chunks from an atomic counter and works on them itself. Helpers are extra tasks in the caller's queue; each registers under a lock and leaves at once if the loop has closed. The caller closes the loop and waits for registered helpers before it returns or passes on a panic. That wait makes the one `unsafe` lifetime cast sound; its `SAFETY` comment says so. Chunk borders depend only on `chunk`.
- [ ] A dropped `Task` is cancelled. Each task opens a profiler scope and records its wait and run time.
- [ ] Corner joining: divide by position key into a fixed 256 buckets, sort each as one chunk, number corners by first use in triangle order.

**Done when:** test `vulcan-task` and `vulcan-geom` pass, ten times in a row for `vulcan-task`.

### Task 4: STL and mesh files

**Result of the anchor trial:** no label is needed. `Mesh` stays as task 1 built it, and the mesh file has no such section. The label joins with the first operation that makes new faces.
**Files:** create `vulcan-io/src/{lib,stl,mesh_file,mesh_store,error}.rs` and tests.
**Copy:** Encrust `core-mesh-io/src/{stl.rs,export/stl.rs,error.rs}`.
**Consumes:** `vulcan_geom::{Mesh, MeshHash}`. `vulcan-task` is written in this same wave, so long functions take `step: &mut dyn FnMut(f32) -> bool`: it is given the share done and returns false to stop.

**Produces:**
```rust
pub fn read_stl(path: &Path, step: &mut dyn FnMut(f32) -> bool) -> Result<Mesh, MeshIoError>;  // corners not joined
pub fn write_stl(path: &Path, bodies: &[(Arc<Mesh>, DAffine3)], step: &mut dyn FnMut(f32) -> bool) -> Result<(), MeshIoError>;  // one binary file; ".part" beside it, then renamed
pub fn write_mesh(out: &mut dyn Write, mesh: &Mesh) -> io::Result<()>;
pub fn read_mesh(input: &mut dyn Read) -> Result<Mesh, MeshIoError>;
pub struct MeshStore;  // a folder of <hash>.mesh files, each written once
impl MeshStore {
    pub fn new(folder: PathBuf) -> MeshStore;
    pub fn add(&self, hash: MeshHash, mesh: Arc<Mesh>);  // held in memory until written; cheap
    pub fn write_waiting(&self) -> Result<(), MeshIoError>;  // call on a worker
    pub fn get(&self, hash: MeshHash) -> Result<Arc<Mesh>, MeshIoError>;  // checks the hash; shares a mesh still in use
    pub fn has(&self, hash: MeshHash) -> bool; pub fn file(&self, hash: MeshHash) -> PathBuf;
}
pub enum MeshIoError { TooShort { file: String }, NoTriangles { file: String }, NotStl { file: String }, Missing { hash: MeshHash }, Damaged { hash: MeshHash }, Io { file: String, reason: String }, Stopped }
```

- [ ] Tests: `a_text_file_reads`; `a_binary_file_that_starts_with_solid_reads` (two triangles out); `a_cut_short_file_says_so` (text is exactly "knob.stl ends too early. It may be a broken download."); `an_empty_file_says_so` ("knob.stl has no triangles."); `a_mesh_file_round_trips_and_a_changed_byte_is_damaged`.
- [ ] STL: `stl_io::create_stl_reader` already tells text from binary by size. The 80-byte header we write is "Vulcan Slicer". Normals are worked out from the corners.
- [ ] Mesh file: magic `VMSH`, version 1, then sections of tag (4 bytes), length (u64), zstd level 3 data: `VERT` (f32 triples), `FACE` (u32 triples). Unknown tags are skipped.

**Done when:** test `vulcan-io` passes.

### Task 5: Records and history

**Files:** create `vulcan-graph/src/{lib,catalog,document,editor,history,message,name,object,schema,value,bodies}.rs` and tests.
**Copy:** the files of those names from `seamwright-doc/src`, with the tests of `editor`, `schema`, `catalog`, `value` that still apply.

**Produces** (unlisted items keep Seamwright's names and signatures):
```rust
pub enum Unit { Dimensionless, Millimetre, Radian }
pub enum Value { Bool, Int, Number{..}, Text, Choice, Point3, Rotation, Ref, RefList, Path, Mesh(blake3::Hash), List }  // ParamType gets Mesh too
pub struct ParamDef { /* as Seamwright */ pub help: String }
pub struct EntryId(u64);
pub struct Entry;  impl Entry { pub fn id(&self) -> EntryId; pub fn parent(&self) -> Option<EntryId>; pub fn time_ms(&self) -> u64; pub fn label(&self) -> &Message }  // Unix time
impl History { pub fn entry(&self, id: EntryId) -> Option<&Entry>; pub fn entries(&self) -> impl Iterator<Item = &Entry>;  // oldest first
               pub fn current(&self) -> Option<EntryId>; pub fn next(&self) -> Option<EntryId>; pub fn meshes(&self) -> HashSet<blake3::Hash> }
impl Editor { pub fn jump(&mut self, to: Option<EntryId>) -> Result<(), EditError>;  // None is the start of the project
              pub fn clear_history(&mut self); /* edit, undo, redo, cancel_gesture, is_modified, mark_saved stay */ }
impl Document { pub fn insert_unknown(&mut self, id: ObjectId, kind: KindId, values: ParamValues); pub fn meshes(&self) -> HashSet<blake3::Hash> }
// bodies.rs, as section 3.2
pub struct Bodies { pub bodies: Vec<Body>, pub frame: DAffine3 }
pub struct Body { pub mesh: Arc<Mesh>, pub placement: DAffine3, pub role: BodyRole }   pub enum BodyRole { Part }
```

- [ ] Copy, rename, cut: 2D point, blob, N/m, `OpaqueSection`, `SectionSchema` and all per-section versions. All records go in one `graph.json`, so sections have no use.
- [ ] Records of an unknown kind stay in the document and may be removed, but `set` on one is refused with `EditError::UnknownKind`.
- [ ] History: entries know their parent; no limit. A new edit after a jump starts a branch. `next` is the child used last. `jump` walks back to the shared ancestor, then forward, and changes nothing if any step of the walk does not fit. "Saved" is an entry, so jumping back to it makes the project unmodified again.
- [ ] Tests: `a_jump_to_any_entry_gives_the_project_of_that_time` (seeded: 300 random edits and jumps; keep a copy of the document after each edit; then jump to every entry and compare `content()`); `a_cancelled_gesture_restores_every_value_and_leaves_no_entry`; `five_edits_in_one_gesture_are_one_entry`.

**Done when:** test `vulcan-graph` passes.

### Task 6: Camera and handle maths

**Skill:** `3d-engine-development:realtime-rendering-3d`.
**Files:** create `vulcan-render/src/{lib,camera,navigate,screen,gizmo,gpu_timer}.rs` and tests. **Copy** `seamwright-render/src/gpu_timer.rs` and `view3d/{camera,navigate,screen,gizmo}.rs` with the tests that still apply.

**Produces:** as in Seamwright: `Camera`; `navigate::{orbit, pan, zoom, frame, side_camera}`; `screen::{ScreenRect, screen_move}`; `GpuTimer`; `Gizmo`, `Handle`, `GizmoPointer`, `GizmoDrawing`, `GizmoSnap`. Changed: `GizmoMode { Move, Turn, Scale }` and
```rust
impl Gizmo { pub fn drag(&self, handle: Handle, pointer: GizmoPointer, camera: &Camera, viewport: DVec2) -> GizmoChange }
pub enum GizmoChange { Move(DVec3), Turn { axis: DVec3, angle: f64 }, Scale(DVec3) }  // since the drag began; world mm, radians, factors along the handle axes
```

- [ ] Replace `Solid` by `Box3` or by nothing where only a centre is used. Remove 2D, cloth, pin and combined-mode parts, and pivot modes: orbit turns about the point the caller gives.
- [ ] Snaps while Ctrl is held: 1 mm, 15 degrees, 10%. Scale never reaches 0; linked scaling gives equal factors.

**Done when:** test `vulcan-render` passes.

## Wave 3

### Task 7: Scene, step types, Import and Place

**Files:** create `vulcan-graph/src/{scene,step,frames}.rs`, `vulcan-ops/src/{lib,import,place}.rs` and tests.
**Consumes:** `vulcan_graph::{Document, Transaction, Catalog, KindSchema, Bodies, Message}`, `vulcan_task::{TaskContext, Cancelled}`, `vulcan_io::MeshStore`.

**Produces:**
```rust
// step.rs: StepType, Work, ShapeStep exactly as section 3.4, and
pub struct InputDef { pub name: ParamName, pub label: String, pub needed: bool }  // every input carries Bodies
pub enum PlacementUse { Nothing, TurnScaleHeight, Everything }
pub trait PlacementStep: Send + Sync { fn matrix(&self, settings: &ParamValues, frame: DAffine3) -> DAffine3; }  // plate to plate, applied to every body and to the frame
pub struct StepCall<'a> { pub settings: &'a ParamValues, pub inputs: &'a [Option<Arc<Bodies>>], pub meshes: &'a MeshStore, pub context: &'a TaskContext }
pub struct StepOutput { pub bodies: Bodies, pub facts: String, pub warnings: Vec<Message> }
pub enum StepError { Cancelled, Failed(Message) }
pub struct StepTypes;   impl StepTypes { pub fn new() -> Self; pub fn add(&mut self, step: Arc<dyn StepType>); pub fn get(&self, kind: &KindId) -> Option<&Arc<dyn StepType>>;
    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn StepType>>; pub fn add_kinds(&self, catalog: &mut Catalog) -> Result<(), CatalogError> }  // adds the common settings and one reference per input
// scene.rs
pub const MODEL: &str; GROUP; PLATE; FOLD; IMPORT; PLACE  // the kind ids
pub fn add_scene_kinds(catalog: &mut Catalog) -> Result<(), CatalogError>;
pub fn new_document(catalog: &Catalog) -> Document;  // one plate
pub fn steps_of(document: &Document, model: ObjectId) -> Vec<ObjectId>;  // first to last, along the first input
pub fn members(document: &Document, parent: Option<ObjectId>) -> Vec<ObjectId>;
pub fn insert_step(edit: &mut Transaction, model: ObjectId, step: ObjectId, after: Option<ObjectId>) -> Result<(), EditError>;
pub fn remove_step(edit: &mut Transaction, step: ObjectId) -> Result<(), EditError>;  // joins its neighbours, in every model that uses it
pub fn check_move_step(document: &Document, catalog: &Catalog, step: ObjectId, after: Option<ObjectId>) -> Result<(), Message>;
pub fn check_connect(document: &Document, catalog: &Catalog, from: ObjectId, to: ObjectId, input: &ParamName) -> Result<(), Message>;
pub fn check_parent(document: &Document, node: ObjectId, parent: Option<ObjectId>) -> Result<(), Message>;
// frames.rs
pub struct Frames;   impl Frames { pub fn of(document: &Document, types: &StepTypes) -> Frames; pub fn start(&self, node: ObjectId) -> DAffine3;  // what the parent passes on, times the offset
    pub fn before(&self, model: ObjectId, step: ObjectId) -> DAffine3; pub fn end(&self, model: ObjectId) -> DAffine3; pub fn passed(&self, node: ObjectId) -> DAffine3 }
// vulcan_ops
pub fn register(types: &mut StepTypes);
```

- [ ] Place: with the frame split as turn R0 times scale S0 and pivot p moved into the plate by the frame, the result is `p + move + R · R0 · S · inverse(R0) · (x - p)`. So scale works along the model's own axes and never skews. R turns about X, then Y, then Z.
- [ ] A group passes on its whole frame. A model passes on only the move and turn of its end frame. A frozen step's frame is `start` times its first kept frame. A step that is off, or of an unknown kind, leaves the frame alone.
- [ ] Import: a shape step that reads `PlacementUse::Nothing` and returns one body with its mesh from the store. Fact line: "84,120 triangles", plus ", 3 left out" when `left_out` is not 0. A missing mesh fails with "The mesh of base.stl is missing."
- [ ] Refusals, exact texts: "Import must stay first: it has nothing before it."; "This link would form a loop."
- [ ] Tests: `two_turns_in_the_other_order_give_another_matrix` (90 degrees about X then Z against Z then X, compared with matrices written out); `a_scale_after_a_turn_does_not_skew`; `a_parent_loop_and_a_step_loop_are_refused`; `a_model_in_a_scaled_group_follows_it_and_a_model_on_a_scaled_model_does_not_resize`.

**Done when:** test `vulcan-graph` and `vulcan-ops` pass.

### Task 8: Project file

**Files:** create `vulcan-graph/src/project.rs` and `project/{container,manifest,records_json,history_json,view_json,values}.rs` with tests. **Copy** the files of those names from `seamwright-doc/src/native` (`sections.rs` becomes `records_json.rs`) and `file.rs`.
**Consumes:** task 5's types; `vulcan_io::MeshStore`; `vulcan_geom::view::*`.

**Produces:**
```rust
pub const FILE_EXTENSION: &str = "vulcan";
pub struct ViewState { pub active: ViewCamera, pub cameras: BTreeMap<ViewCamera, CameraPose>, pub shown: BTreeMap<ObjectId, ObjectId>, pub open_folds: BTreeSet<ObjectId> }  // shown: model to step
pub struct Snapshot { pub document: Document, pub history: History, pub view: ViewState }
pub struct Loaded { pub snapshot: Snapshot, pub warnings: Vec<LoadWarning> }
pub enum LoadWarning { UnknownStep(ObjectId), MeshMissing(MeshHash), HistoryLost, ViewLost }
pub fn save(path: &Path, project: &Snapshot, meshes: &MeshStore, step: &mut dyn FnMut(f32) -> bool) -> Result<(), ProjectError>;
pub fn open(path: &Path, catalog: &Catalog, meshes: &MeshStore, step: &mut dyn FnMut(f32) -> bool) -> Result<Loaded, ProjectError>;  // copies the meshes into the store's folder
pub fn write_small_files(folder: &Path, project: &Snapshot) -> Result<(), ProjectError>;  // graph.json, history.json, view.json, each written beside and swapped
pub fn read_small_files(folder: &Path, catalog: &Catalog) -> Result<Loaded, ProjectError>;
```

- [ ] Layout and results for newer or damaged files: section 6, both tables. Manifest: `format: "vulcan"`, `version: 1`, `oldest_reader: 1`, `program`. Refuse when `oldest_reader` is above our version, with "This project needs a newer Vulcan."
- [ ] Values are one-key objects that name their type and unit, so a record of an unknown kind reads without a schema. A known kind is checked against its schema; a setting it lacks takes its default.
- [ ] Mesh entries are stored as they are and streamed from and to disk. A save holds every mesh the document or the history names. It writes `<name>.part` beside the target, flushes it, then renames. On any failure the target is untouched and the part file goes to the recycle bin.
- [ ] Tests: `a_project_with_side_branches_and_a_frozen_step_round_trips` (document, every entry, view equal); `a_newer_file_that_we_can_read_keeps_its_unknown_step` (open, save, open: the settings are equal); `a_newer_file_that_we_cannot_read_is_refused`; `a_project_with_a_missing_mesh_opens_with_a_warning`.

**Done when:** test `vulcan-graph` passes.

### Task 9: Command core

**Files:** create `vulcan-cmd/src/{lib,command,registry,session,jobs,shapes,ids,keys,keymap,panel,selection,delete,retire}.rs` and tests. **Copy** the files of those names from `seamwright-cmd/src`.

**Produces** (unlisted items keep Seamwright's names):
```rust
pub enum Action { Command(CommandId), Choice { command: CommandId, option: String } }  // Choice sets the command's one choice setting
pub enum CommandBody { Quick(RunFn), Job(JobFn) }
pub type JobFn = Arc<dyn Fn(&JobStart<'_>, &ParamValues) -> Result<JobWork, CommandError> + Send + Sync>;
pub struct JobStart<'a> { pub session: &'a Session, pub shapes: &'a dyn Shapes, pub meshes: &'a Arc<MeshStore> }
pub struct JobWork { pub queue: Queue, pub parts: Vec<String>, pub work: Box<dyn FnOnce(&JobProgress, &TaskContext) -> Result<JobFinish, CommandError> + Send> }
pub type JobFinish = Box<dyn FnOnce(&mut CommandContext<'_>) -> Result<(), CommandError> + Send>;  // runs on the owning thread; one history entry
impl JobProgress { pub fn part(&self, index: usize, share: f32); pub fn fail_part(&self, index: usize, reason: Message) }
pub struct JobId(u64);   pub struct JobInfo { pub id: JobId, pub command: CommandId, pub label: Message, pub progress: f32, pub parts: Vec<JobPart>, pub state: JobState }
pub enum JobState { Running, Done, Failed(Message), Cancelled }   pub struct JobPart { pub name: String, pub progress: f32, pub error: Option<Message> }
pub struct Jobs;   impl Jobs { pub fn start(&mut self, pool: &Pool, project: u64, command: CommandId, label: Message, work: JobWork) -> JobId; pub fn cancel(&mut self, id: JobId) -> bool;
    pub fn take_ended(&mut self) -> Vec<(JobId, u64, Result<JobFinish, CommandError>)>; pub fn iter(&self) -> impl Iterator<Item = &JobInfo> }  // keeps the last 50 ended jobs
pub trait Shapes { fn world_box(&self, model: ObjectId) -> Option<Box3>; fn start_frame(&self, node: ObjectId) -> DAffine3; fn frame_before(&self, model: ObjectId, step: ObjectId) -> DAffine3;
    fn end_frame(&self, model: ObjectId) -> DAffine3; fn passed_frame(&self, node: ObjectId) -> DAffine3; fn kept(&self, model: ObjectId, step: ObjectId) -> Result<ParamValues, Message>;
    fn bodies(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Arc<Bodies>, Message>; }  // what commands read from the evaluated shapes
pub struct Problem { pub text: Message, pub model: Option<ObjectId>, pub step: Option<ObjectId> }
pub struct Session;  // one project: editor(), project() -> u64 (new number for each New or Open), path(), selection(), selected_step(), shown(), open_folds(), camera poses, registry(), keymap()
impl CommandContext<'_> { pub fn session(&self) -> &Session; pub fn shapes(&self) -> &dyn Shapes; pub fn edit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> Result<R, CommandError>) -> Result<R, CommandError>;
    pub fn editor_mut(&mut self) -> &mut Editor; pub fn set_selection(&mut self, s: Selection); pub fn select_step(&mut self, step: Option<ObjectId>); pub fn show_step(&mut self, model: ObjectId, step: Option<ObjectId>) }
impl Registry { pub fn text(&self, message: &Message) -> String }  // English, with its values filled in
```

- [ ] Cut: several documents, clipboard, 2D tools (`ToolDef`, `ToolId`, tool input), formats, sections, the pending edit, suggestions. `CommandDef` gains `body` and `with_choice_shortcut(option, chord)`. The tool modes are one window command with a choice, so `Action::Tool` becomes `Action::Choice`.
- [ ] Selection, shown step, folds and camera are not edits. A disabled command and a failed one both give a `Message`.
- [ ] Tests: the kept ones for keys, keymap and registry, and `a_job_cancelled_before_it_ends_changes_nothing`.

**Done when:** test `vulcan-cmd` passes.

### Task 10: Tidy layout, history list, working folder

**Files:** create `vulcan-graph/src/{layout,history_list,working_folder}.rs` and tests. **Copy** the slot, lock and state rules of `seamwright-cmd/src/recovery.rs` into `working_folder.rs`. It sits beside the project file so this lane does not wait for task 9.

**Produces:**
```rust
pub struct LayoutNode { pub id: ObjectId, pub size: DVec2, pub label_width: f64, pub fixed: Option<DVec2> }
pub fn tidy(nodes: &[LayoutNode], wires: &[(ObjectId, ObjectId)]) -> BTreeMap<ObjectId, DVec2>;  // top to bottom; same input, same output
pub enum HistoryRow { Entry { id: Option<EntryId>, label: Message, time_ms: u64, place: RowPlace }, SideBranch { first: EntryId, count: usize, open: bool } }
pub enum RowPlace { Past, Current, Future, Side }  // the row with id None is the start of the project
pub fn history_rows(history: &History, open_branches: &BTreeSet<EntryId>) -> Vec<HistoryRow>;
pub struct WorkingFolder;   impl WorkingFolder { pub fn open(root: &Path) -> Result<(WorkingFolder, Vec<CrashedRun>), FolderError>; pub fn path(&self) -> &Path; pub fn meshes(&self) -> PathBuf;
    pub fn set_project(&mut self, name: &str, original: Option<&Path>, changed: bool) -> Result<(), FolderError>; pub fn close(self) -> Result<(), FolderError> }
pub struct CrashedRun { pub id: String, pub project: String, pub original: Option<PathBuf>, pub time_ms: u64 /* + its held lock */ }
impl CrashedRun { pub fn path(&self) -> &Path; pub fn discard(self) -> Result<(), FolderError> }  // to the recycle bin
```

- [ ] Tidy: rank by longest path, order a rank by the median of the neighbours above (Sugiyama and others 1981; Gansner and others 1993), space columns by node plus label width. Fixed nodes stay put.
- [ ] A crashed run is a folder nobody has locked, that is not marked closed and whose project had changes. Unlocked folders without changes go to the recycle bin.
- [ ] Tests: `names_never_overlap_after_tidy` (a 12-node tree with long labels); `a_new_edit_after_a_jump_folds_the_old_entries` (4 undone edits, one new: one `SideBranch` with `count: 4`); `a_folder_held_by_a_running_program_is_not_a_crash`.

**Done when:** test `vulcan-graph` passes.

## Wave 4

### Task 11: Evaluator

**Files:** create `vulcan-graph/src/eval.rs`, `eval/{key,store,run}.rs` and tests. **Read first:** section 4; it is the specification.
**Consumes:** `StepTypes`, `Frames`, `scene` (task 7), `Pool`, `MeshStore`.

**Produces:**
```rust
pub struct Evaluator;
impl Evaluator {
    pub fn new(pool: Pool, types: Arc<StepTypes>, meshes: Arc<MeshStore>, limit_bytes: u64) -> Evaluator;
    pub fn update(&mut self, document: &Document, shown: &BTreeMap<ObjectId, ObjectId>);  // after every edit and change of the shown step
    pub fn pump(&mut self) -> bool;  // takes ended tasks; true when something changed
    pub fn drawn(&self, model: ObjectId) -> Option<Drawn>;  // Drawn { bodies: Arc<Bodies>, current: bool }: the last good result
    pub fn state(&self, model: ObjectId, step: ObjectId) -> StepInfo;  // StepInfo { state: StepState, facts: String, warnings: Vec<Message>, time: Option<Duration>, kept_is_old: bool }
    pub fn bodies(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Arc<Bodies>, Message>;
    pub fn frames(&self) -> &Frames;  pub fn is_settled(&self) -> bool;
    pub fn kept(&self, model: ObjectId, step: ObjectId) -> Result<ParamValues, Message>;  // the kept_* settings
}
pub enum StepState { Ready, Running { progress: f32 }, WaitingFor(ObjectId), Failed(Message), Off, Unknown }
```

- [ ] Placement steps run at once inside `update` and never enter the store. The key of a chain passes through them unchanged.
- [ ] A shape step's key is BLAKE3 over kind, type version, its own settings (never label, colour, fold, node), input keys, and what `reads` declares: nothing; the frame with x and y set to 0; or the whole frame. Later inputs add their frame relative to the first.
- [ ] Before a run, undeclared placement is taken off every input: `TurnScaleHeight` removes the first frame's x and y, `Nothing` applies its inverse. The stored result stays in that space; it is put back when read.
- [ ] Shown chains go to LivePreview, later steps to Background. One key runs once, however many models want it. A task no model wants any more is cancelled. A result is stored under its own key.
- [ ] The store drops least recently used results above the limit, never one on screen, counts a shared mesh once, and writes a dropped result through `MeshStore` first.
- [ ] Tests use a step type defined in the test file, outside the crate's core, that changes the mesh and counts its runs in an `AtomicUsize`:
  - `changing_step_three_of_five_runs_three_to_five`; `a_jump_back_runs_nothing`; `a_sideways_move_does_not_run_a_turn_scale_height_step` and a move in z does.
  - `an_off_step_passes_its_input_on`; `a_frozen_step_keeps_its_result_and_says_when_it_is_old`; `a_failed_step_is_not_retried_and_the_last_good_result_stays`; `an_overtaken_result_is_never_drawn_as_current`.
  - `a_new_step_type_needs_no_core_change`: register, evaluate, and see its mesh, facts and settings schema.

**Done when:** test `vulcan-graph` passes, ten times in a row.

### Task 12: Edit, selection and object commands

**Files:** create `vulcan-cmd/src/objects.rs`, `objects/{edit,select,object,place}.rs` and tests.
**Consumes:** task 9's types; `vulcan_graph::scene`.

**Produces:** `pub struct ObjectMod; impl Mod for ObjectMod`; `pub fn place_target(session: &Session, model: ObjectId) -> PlaceTarget` with `enum PlaceTarget { Edit(ObjectId), NewAfter(Option<ObjectId>) }`. Commands (settings; "objects" defaults to the selection):

| Command | Settings and rule |
|---|---|
| `edit.undo` Mod+Z, `edit.redo` Mod+Y | |
| `history.jump` | `entry` whole number, 0 is the start |
| `history.clear` | |
| `select.set` | `objects`, `step` optional; `select.all`, `select.none` have none |
| `object.rename` F2 | `object`, `name` (1 to 200 characters) |
| `object.delete` Delete | a group takes its contents along; models that others move with free them, in place |
| `object.group` Mod+G, `object.ungroup` Mod+Shift+G | `objects`, `name`; contents stay in place |
| `object.set_parent` | `objects`, `parent` optional; refusals from `check_parent` |
| `object.set_visible`, `object.set_colour` | `objects` and the value |
| `object.move` | `objects`, `by` mm |
| `object.turn` | `objects`, `by` rotation, `centre` optional |
| `object.scale` | `objects`, `x`, `y`, `z` factors, `centre` optional |

- [ ] `place_target`: the shown step, else the selected step, if it is a Place; otherwise a new Place after the shown step; with none shown, the last step if it is a Place, else a new one at the end. A new Place's pivot is the model's box centre in imported coordinates.
- [ ] Turning several objects uses their common centre: `p` being the pivot in the plate and `c` the centre, the new turn is `R · old turn` and the new move is `c + R · (p + move - c) - p`. Scale does the same with its factors. A group's own settings follow the same rule; a group accepts only three equal factors.
- [ ] Linking or freeing keeps things in place: the new offset is `inverse(passed_frame(new parent)) · start_frame(node)`.
- [ ] Tests, with a small stand-in for `Shapes`: `five_drags_change_one_place_and_make_five_entries`; `grouping_and_ungrouping_move_nothing` (frames equal within 1e-9).

**Done when:** test `vulcan-cmd` passes.

### Task 13: Step and graph commands

**Files:** create `vulcan-cmd/src/steps.rs`, `steps/{step,graph}.rs` and tests.
**Produces:** `pub struct StepMod; impl Mod for StepMod`. ("model" and "step" default to the selected ones.)

| Command | Settings and rule |
|---|---|
| `step.add` | `model`, `kind`, `after` optional: default the shown step, else the end. A setting named `pivot` starts at the model's centre |
| `step.remove` | `step`; Import is refused |
| `step.move` | `step`, `to`: whole number from 1. Alt+Up and Alt+Down are `step.up` and `step.down`, which move by one |
| `step.set` | `step`, `name`, `value` |
| `step.set_on` | `step`, `on`; Import is refused: "Import cannot be off. Hide the model instead." `step.toggle` (B) flips it |
| `step.freeze`, `step.unfreeze` | freeze stores `Shapes::kept` |
| `step.show` | `model`, `step` optional; no history entry. `step.toggle_shown` (P): the selected step, or the final result again |
| `step.rename`, `step.set_colour` | |
| `graph.connect` | `from`, `to`, `input`; refusals from `check_connect`. At scene level a wire is a parent: use `object.set_parent` |
| `graph.move_nodes` | `nodes`, `by` (list of two numbers), `from` positions: stores `node` |
| `graph.tidy` | `model` optional: empties `node` for that level, so the automatic layout takes over |
| `graph.fold`, `graph.unfold` | `steps` (must be neighbours), `name`; unfold removes the fold record |

- [ ] `step.up`, `step.down`, `step.toggle` and `step.toggle_shown` exist because a key carries no settings.
- [ ] Test: `a_step_shown_puts_the_next_new_step_after_it`.

**Done when:** test `vulcan-cmd` passes.

### Task 14: Control requests and MCP server

**Files:** create `vulcan-cmd/src/control.rs`, `control/{json,server}.rs`, `vulcan-mcp/src/{lib,serve}.rs` and tests. **Copy** `seamwright-cmd/src/control/*` and `seamwright-mcp/src/*`.

**Produces:** `ControlRequest`, `ControlAnswer`, `ControlHandle`, `ControlQueue`, `control_channel()`, `functions()`, `RemoteServer`, `McpServer` as in Seamwright, with these changes:
- `FindPlace { World([f64; 3]), Node(ObjectId) }`; `WaitUntil { InputDrawn, StepsReady, JobDone(u64), Seconds(f64) }`; no simulation state; one project in `ProjectState`, which also lists `crashed: Vec<{ id, project, time_ms }>`, `shown` and `problems`.
- New requests: `ListJobs`; `CancelJob { job }`; `ReadHistory` (the rows of `history_rows` with all branches open); `ReadResult { model, step: Option }` answering size in mm, triangle count, facts, time in ms, warnings, error, and whether it is up to date. `CommandRan` gains `job: Option<u64>`.
- `ControlRequest::needs_window()` is true for controls, mouse, keys, find point, picture, tools and `InputDrawn`.

- [ ] Ports 47640 to 47649 on 127.0.0.1. The 12 function names stay; new ones: `list_jobs`, `cancel_job`, `read_history`, `read_result`.
- [ ] Tests: keep `vulcan-mcp`'s tests that a request with no key, a wrong key, and a browser `Origin` header are each refused; keep the JSON round trips of requests we still have.

**Done when:** test `vulcan-cmd` and `vulcan-mcp` pass.

### Task 15: Window, leaf files

**Skill for tasks 15, 18 to 22 and 24 to 26:** `desktop-ui:egui-rust`. It covers egui 0.34 to 0.36; for 0.38 trust the compiler and the crate source in the cargo registry.
**Files:** create in `vulcan-ui/src`: `lib`, `arithmetic`, `units`, `editors`, `strings`, `labels`, `icons`, `theme`, `shortcuts`, `navigation`, `settings_file`, `dirs`, `prefs` (with `prefs/json`), `frame_pacer`, `gpu`, `status`, `prof`; `assets/` (both fonts with licences). **Copy** the same names from `seamwright-ui/src` with the tests that still apply.

**Produces:** Seamwright's public items of these files, and:
```rust
pub trait TextKey: Copy { fn key(self) -> &'static str; fn english(self) -> &'static str; }
macro_rules! define_texts  // define_texts! { pub enum Text { /// doc
  //     AppTitle => "app.title" = "Vulcan Slicer", } }
impl Strings { pub fn text(&self, key: impl TextKey) -> &str; pub fn message(&self, message: &Message) -> String }
```

- [ ] English text stands in the `define_texts!` declaration, not in a JSON file; each later window module has its own `texts.rs`, so lanes never share one. Drop unused texts; use the wording of section 2.
- [ ] `units` keeps mm, degrees and percent. Remove `unit_overrides`, the 2D point editor, simulation preferences and language choice. Preferences gain `memory_limit_bytes: Option<u64>` (none means a quarter of the computer's memory). `Action::Tool` becomes `Action::Choice`. Default navigation: right-drag orbits, middle-drag pans, wheel zooms.
- [ ] `dirs` finds the per-user folders from the environment, name "Vulcan Slicer".

**Done when:** test `vulcan-ui` passes.

## Wave 5

### Task 16: Engine and file commands

**Files:** create `vulcan-cmd/src/{engine,files,answers}.rs` and tests. For `answers.rs` copy from `seamwright-ui/src/control/{commands,read,wait}.rs`.

**Produces:**
```rust
pub struct EngineConfig { pub data: PathBuf, pub pool: PoolConfig, pub memory_limit_bytes: Option<u64>, pub mods: Vec<Box<dyn Mod>>, pub steps: Vec<Arc<dyn StepType>> }
pub enum Ran { Done, Job(JobId) }
impl Engine {
    pub fn new(config: EngineConfig) -> Result<Engine, EngineError>;  // registers vulcan_ops, ObjectMod, StepMod, the file commands, then the given ones
    pub fn run(&mut self, command: &CommandId, settings: &ParamValues, gesture: Option<GestureId>) -> Result<Ran, CommandError>;
    pub fn pump(&mut self) -> bool;  // ended jobs, evaluator, autosave; true when something changed
    pub fn answer(&mut self, call: PendingCall) -> Option<PendingCall>;  // hands back a call that needs a window
    pub fn session(&self) -> &Session; pub fn evaluator(&self) -> &Evaluator; pub fn jobs(&self) -> &Jobs; pub fn crashed(&self) -> &[CrashedRun]; pub fn pool(&self) -> &Pool;
    pub fn problems(&self) -> Vec<Problem>;  // failed steps, failed jobs, load warnings
    pub fn cancel_job(&mut self, id: JobId) -> bool; pub fn cancel_gesture(&mut self, gesture: GestureId) -> bool;
    pub fn clearable_bytes(&self) -> u64; pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static); pub fn close(self) -> Result<(), EngineError>;
}
```

| Command (jobs *) | Settings and rule |
|---|---|
| `file.new` Mod+N, `file.open`* Mod+O | `path`; both refuse unsaved changes unless `discard` is yes |
| `file.save`* Mod+S, `file.save_as`* Mod+Shift+S | `path` |
| `file.import_stl`* Mod+I | `paths`. Read and join on LivePreview, one job part per file. The models stand in a row along x, 5 mm apart, on z = 0: centred on an empty plate, else 5 mm right of what is there. Each gets Import and a Place holding the shift. All are selected |
| `file.export_stl`* Mod+E | `path`, `models` (default: selected, else all visible), `step` optional. A model with a failed or unknown step refuses with that step's sentence |
| `step.replace_file`* | `step`, `path` |
| `file.recover`*, `file.discard_recovery` | `run` |

- [ ] Autosave, at most 2 s after an edit: `write_small_files` and `MeshStore::write_waiting` on Background. A failed save leaves the project changed and says "Could not save: <reason>. Your work is safe in the recovery copy."
- [ ] Tests: `one_broken_file_of_three_is_named_and_two_come_in_as_one_entry`; `a_save_into_a_missing_folder_leaves_the_project_changed`; `an_import_that_ends_after_new_changes_nothing`.

**Done when:** test `vulcan-cmd` passes.

### Task 17: Mesh drawing and picking

**Skill:** `3d-engine-development:realtime-rendering-3d`.
**Files:** create `vulcan-render/src/gpu.rs`, `gpu/{blocks,pick,overlay}.rs`, shaders and tests. **Copy** the grid, handle and camera drawing of `seamwright-render/src/view3d/gpu/*`.

**Produces:**
```rust
pub struct MeshBlock;   pub fn block_count(mesh: &Mesh) -> usize;   pub fn build_block(mesh: &Mesh, index: usize) -> MeshBlock;  // 65,536 triangles, own corners and box; runs on a Render task
pub struct SceneItem { pub object: u32, pub mesh: Weak<Mesh>, pub placement: DAffine3, pub colour: [f32; 3], pub selected: bool, pub faded: bool }
impl ViewRenderer { pub fn new(device: &Device, queue: &Queue) -> Self; pub fn missing_blocks(&self, items: &[SceneItem]) -> Vec<(Arc<Mesh>, usize)>; pub fn add_block(&mut self, mesh: &Arc<Mesh>, index: usize, block: MeshBlock);
    pub fn draw(&mut self, camera: &Camera, size: [u32; 2], items: &[SceneItem], plate: DVec3, handles: &GizmoDrawing) -> &TextureView;  // 4x edge smoothing; same input, no redraw
    pub fn request_pick(&mut self, pixels: ScreenRect); pub fn take_pick(&mut self) -> Option<Vec<PickHit>> }  // PickHit { object: u32, point: DVec3 }; answered a frame or two later
```

- [ ] Flat shading from screen-space derivatives. Skip blocks outside the view. Buffers go when their mesh is dropped.
- [ ] Test, offscreen: `a_cube_is_drawn_and_found_at_three_pixels`: its middle pixel has the cube's colour, a corner is background; picks give the cube at its middle and near an edge, and nothing beside it.

**Done when:** test `vulcan-render` passes.

### Task 18: Window, menus, bars and panel frame

**Files:** create in `vulcan-ui/src`: `ui_registry`, `sections`, `menu_skeleton`, `menu`, `panel_context`, `slots`, `button_row`, `top_bar`, `palette`, `property_heading`, `properties`, `generic_panel`; `fixtures` (tests only). **Copy** the same names from `seamwright-ui/src`; keep tests of menus, palette and properties.

**Produces:** `PanelView`, `UiMod`, `UiRegistrar`, `UiRegistry` as in Seamwright. `PanelContext` gives `session()`, `evaluator()`, `jobs()`, `problems()`, `clearable_bytes()`, `pool()`, `gpu()`, `strings()`, `units()`, `run_command(command, settings, gesture)`, `cancel_gesture(gesture)`, `cancel_job(id)`. Tests get `fixtures::PanelBench`: one panel, a session and an evaluator in `egui_kittest`.

- [ ] Menus: File, Edit, Object, Step, View, Help. `tool_bar.rs` is not copied: it draws 2D tools.
- [ ] The settings panel shows a changed value bold, its default beside it and a revert arrow; dragging a number is one gesture.

**Done when:** test `vulcan-ui` passes.

## Wave 6

### Task 19: Window, docking, prompts and settings

**Copy** `seamwright-ui/src/{dock,invoke,prefs_window,recovery_ui,toolkit_timers}.rs` with the tests we still need. **Produces** their Seamwright items.

- [ ] A saved layout that lacks a new panel gets that panel at its default side; it is not thrown away. Two workspaces, Prepare and Graph, each with its own layout. Test: `a_new_panel_keeps_a_saved_layout`.
- [ ] Settings: keys, theme, memory limit, "Let programs on this computer control Vulcan" with Copy and New key. Recovery text as in section 2.1, step 11.

**Done when:** test `vulcan-ui` passes.

### Task 20: 3D view panel

**Skills:** as tasks 15 and 17. **Read** `seamwright-ui/src/view3d/{view,grab,paint,readout}.rs` and copy what fits.
**Produces:** `pub struct View3dUiMod` (panel `view.view3d`); window commands `view.tool` (select V, move W, turn E, scale R), `view.frame` (Home), `view.side`, `view.projection`; `pub fn screen_point(world: DVec3) -> Option<Pos2>` for find point.

- [ ] Submit missing blocks to the Render queue, one task each. Keep the last picture, labelled "Updating", until the new one is ready.
- [ ] Section 2.2: number bar, blue "Showing step 2 of 3" bar, empty state. Section 9: click, hover, box select, orbit about the point under the pointer. A drag is one gesture of `object.move`, `turn` or `scale`; Esc cancels it.

**Done when:** test `vulcan-ui` passes.

### Task 21: List panels

**Skill also:** `desktop-ui:creative-editor-ux-design`. **Produces:** `pub struct ListsUiMod` with panels Objects, Steps, History, Problems, Tasks.

- [ ] Rows, switches, states and texts of sections 2.1, 2.2 and 2.4. Clicking a row selects; clicking its eye previews. Dragging asks `check_move_step` or `check_parent` and shows a refusal at the pointer. "Clear history" names `clearable_bytes` and asks first.

**Done when:** test `vulcan-ui` passes.

### Task 22: Graph workspace

**Skill also:** as task 21. **Produces:** `pub struct GraphUiMod` (panel `graph.view`), drawn with egui's painter.

- [ ] Section 2.3 whole: both levels, path, node shapes and switches, wires, drop on a wire, refusals from `check_connect`, Tidy, colours, folds. Positions come from `layout::tidy` with moved nodes fixed, worked out on the Interface queue.

**Done when:** test `vulcan-ui` passes.

### Task 23: `vulcan serve` and the session test

**Files:** create `vulcan/src/{main,serve,logging}.rs` (copy `seamwright/src/logging.rs`), `vulcan/tests/serve.rs`, `vulcan/tests/common/mod.rs` (the session as a list of commands, and the expected records).

- [ ] `vulcan serve [project]` starts `Engine` and `McpServer`, prints the address and the path of the key file (`serve.key` in the data folder, 32 random bytes, made once), and pumps until Ctrl+C, which closes the working folder. A Windows release build has no console, so it first attaches to its caller's.
- [ ] Tests, against the real program with rmcp's client and per-user folders set by environment: `the_whole_session_runs_over_mcp` (section 14, row 1; exported corners within 1e-4 mm); `a_killed_program_is_recovered_at_the_next_start` (edit, wait 3 s, kill, start, `file.recover`; records and history equal).

**Done when:** test `vulcan` passes.

## Wave 7

### Task 24: The window itself

**Copy** `seamwright-ui/src/{app,shell_mod,shell_ui_mod,builtin_tree}.rs`, `control/{mod,input,picture,find,controls}.rs` and `seamwright/src/dialogs.rs`; tests of closing and of simulated input. **Produces:** `ShellConfig`, `ShellApp`, `run` as in Seamwright.

- [ ] `ShellApp` owns an `Engine` and pumps it each frame. Calls from outside go to `Engine::answer` first; the window answers what comes back. Window commands: `workspace.show` (Mod+1, Mod+2), `layout.reset`, `app.find` (Mod+K), `app.settings`.
- [ ] Dropped STL files import; a dropped `.vulcan` file opens. Closing with changes asks Save, Don't save, Cancel. The status bar shows jobs with Stop, and a connected program. Icon from `assets/icon` for the window, and in the Windows program file through `build.rs`.
- [ ] Test: `outside_control_is_off_until_turned_on`.

**Done when:** test `vulcan-ui` passes and `cargo build -p vulcan` succeeds.

### Task 25: Profiler panel and viewer page

**Copy** `tools/profile-viewer/` (names). **Files** as in Lanes; build with `--features profile`.

- [ ] `vulcan_prof::live() -> LiveProfile` (recent frames, slowest scopes) reads the running session. Panel `ProfilerUiMod`: frames, workers, queue lengths and waits from `Pool::stats`, slowest scopes, "Save profile".

**Done when:** test `vulcan-prof` and `vulcan-ui` pass with the feature, and `pnpm vitest run tools/` passes.

## Wave 8

### Task 26: The session in the window

- [ ] `vulcan/tests/window.rs`: `the_same_session_with_mouse_and_keys_gives_an_equal_project`, in `egui_kittest`, against `tests/common`. Fix wiring faults it finds in `vulcan-ui`; report any in other crates.

**Done when:** test `vulcan` passes.

### Task 27: Project skills, agents and code graph

- [ ] Skills `vulcan-codebase-{graph,cmd,window,view}`, each under 20,000 characters: what lives where, the rules that bite, how to add a step, command or panel. Agents `vulcan-coder` and `vulcan-reviewer`, naming those skills and the gates. Build the code graph into `graphify-out/` (ignored by git) if its tool is installed; otherwise report it.

**Done when:** `pnpm gate:commit` passes.

## Wave 9

### Task 28: End run and documents (session)

- [ ] After the reviews and `pnpm gate:push`: run the release program, drive section 2.1 through MCP, and take a picture at steps 1, 2, 4, 6, 8, 11 and in the Graph workspace for the owner.
- [ ] Remove milestone 1 from `docs/PLAN.md`; put deferred work, if any, in `docs/TODO.md`; in `.claude/CLAUDE.md` update State, the gates table, and Skills and Agents.

**Done when:** the pictures match section 2, and `pnpm gate:push` passes on a clean tree.
