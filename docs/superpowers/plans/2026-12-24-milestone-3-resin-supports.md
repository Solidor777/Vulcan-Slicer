# Milestone 3, "Resin supports": implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: use parallel-subagent-development with this plan's Lanes section. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a model that hangs in the air gets supports from a list of rules you set up; you change any support by hand; a list shows every spot that would still print loose; and your hand edits stay when an earlier step changes.

**Architecture:** one new crate, `vulcan-support`, holds what supports are (a description) and how they are found, grown, meshed and moved. Two new steps in `vulcan-ops`, Supports and Edit supports, call it. The description travels between steps beside the bodies and is saved in the project. `vulcan-graph` gains two kinds of setting, a list of items and a spot. `vulcan-resin` gains the layer checks, which `vulcan-cmd` runs in the background. The window gains a Support workspace.

**Tech Stack:** Rust 1.99.0 (edition 2024), egui 0.38.1, wgpu 30.0.2, rmcp 3.17, parry3d 0.31. No new library; `glam` gets its `serde` feature.

**Spec:** `docs/superpowers/specs/2026-12-24-milestone-3-resin-supports-design.md` ("the design"). Section numbers below refer to it. An implementer reads the sections its task names.

**Execution method:** parallel, owned by the running session

**The request it serves:** the owner asked for standard and tree supports for resin, "automatic support generation in n stages", different supports by rules the user configures, manual support editing, the non-destructive step graph, and every operation open to scripts and MCP.

**Approved** on 2026-12-24 by the running session under the owner's authority of 2026-12-23, renewed on 2026-12-24. Reasons: every task traces to a section of the design, and the design to a request of the owner; the departures listed at the end are needed for the design to work with the code as it is, or keep the result nearer to the owner's words (an island beside a support is not taken as held). Two choices a person will notice are settled here: the peel force is shown after slicing, because the film pulls on the whole plate at once; a click on a tip or its branch selects that support, a click on a trunk or foot selects all it carries.

## Global Constraints

These go into every brief.

**Code**
- Crates live in `src/vulcan-*`. New files start with `// SPDX-License-Identifier: AGPL-3.0-only`. Only `vulcan-ui` and `vulcan` may use egui.
- Lengths are millimetres (`f64`; mesh corners and the description of supports `f32`), angles radians, times seconds. Each physical value states its unit in its name or doc comment.
- A step is a pure function: same inputs and settings, same bytes, on any worker count. The order of a `HashMap` never reaches a result.
- Heavy work runs on `vulcan-task`. No rayon: a copied rayon loop becomes `TaskContext::map_chunks` or `for_chunks_mut`. Functions that loop over a mesh, layers or supports take `&TaskContext` and return `Err(Cancelled)` when stopped.
- Every public item has a doc comment. Comments describe the code as it is: no plan, task, date, past version or project document, also not in names and texts. Cite the source of each algorithm and why it was chosen.
- Test bodies live in sibling files: `#[cfg(test)] mod tests;` with the body in `<stem>/tests.rs`. A helper for tests is behind `#[cfg(test)]` or in a `tests/` folder.
- No lint is silenced. No dead code: a copied function that nothing calls goes.
- A text shown to a person is one plain sentence: a `Message` below the window, `define_texts!` in it. Changes to the project go through commands; a drag is one `GestureId`.
- Build paths with `std::path`. All runs on Windows, macOS and Linux.
- Delete files with `vulcan_io::recycle`, in tests too.
- No guard against input the product cannot send, no feature the task does not name, no reading of project or profile files that earlier milestones wrote (nothing is released).

**Copying**
- The source is Encrust at commit `47b062e8` (AGPL-3.0-only; paths inside its `crates/`), read-only; the dispatcher gives the clone folder. Its own rule files do not apply here.
- Copy with `git -C <clone> show 47b062e8:<path> > <target>`. Do not retype or read whole files: copy, rename, compile, and read only where the compiler or a cut leads you.
- Copied files get the AGPL line and `// Copyright (c) Encrust contributors`. Encrust's comments cite its own documents ("ADR 0325", `docs/design/...`): replace each by the reason itself. `Scalar` is `f32`, `FastMap` is `HashMap`.
- Copy only tests of behaviour this plan names.
- One provenance row per copied file goes to `temp/provenance/task-<n>.md`: `| target | origin, path, commit, "changed" or "translated" | licence |`.

**Working in the shared tree**
- Several agents work in this tree at once. Write only the files your task names. Commit nothing. Do not touch the root `Cargo.toml`, a crate's `Cargo.toml` or `Cargo.lock` (only Task 1 does); if something is missing there, report it.
- Run cargo only like this, from the repository root, with your lane's letter in the folder and after `--cfg`, the same way every time so that earlier builds are reused:
  `CARGO_TARGET_DIR=target/lanes/a RUSTFLAGS="--cfg lane_a --check-cfg cfg(lane_a,lane_b,lane_c,lane_d)" node scripts/limited-cargo.mjs cargo test -p vulcan-graph -j 3`
- Below, "test `crate`" means that command for that crate. Expected: exit code 0 and every test passing. "clippy `crate`" means the same form with `cargo clippy -p <crate> --all-targets -j 3 -- -D warnings -D missing-docs`; expected: exit code 0.
- A line `#[cfg(lane_a)] pub mod x;` hides a module from the other lanes while it is written. The session adds and strips these lines. Leave them alone.
- Format with `rustfmt --edition 2024 <your files>`; `cargo fmt` would rewrite other lanes' files.
- No `grep`, `sed` or heredocs in the shell; use the Grep and Read tools. Delete with `trash`. Scratch files go in `temp/`.
- Before you write a test, run the new behaviour once end to end and put what it gave into your report. Then write the tests your task names, no more. Each fails without the code it covers. A test that needs a finished step or job waits for it and never assumes it.
- Models and print files stay in `reference-samples/`. No name, setting or value out of a print file goes into code, tests or documents.

## Review Focus

1. **An island beside a support that does not touch it:** a support's ball reaches over a gap, so an island counts as held only when a tip stands on the island itself (Task 13).
2. **An edit must never land on another support:** a rule puts a tip 0.6 mm away from where it was; the edit is lost, nothing else changes (Task 16).
3. **Opening a project after the program changed how supports are made:** the saved supports stay until the person asks (Task 9).
4. **Removing a support that others lean on:** the others stand on their own afterwards or are listed as not supported; none ends in the air (Task 14).
5. **Settings changed while a long run is going, and Stop:** the last good supports stay, the old run ends, and no result of old settings appears (Task 9).

## Lanes

Review timing of every group: phase end.

| Task | Lane | Wave | Writes | Waits on | Group | Risky |
|---|---|---|---|---|---|---|
| 1 Crates and the description of supports | a | 1 | root cargo files, `src/*/Cargo.toml`, `vulcan-support/src/{lib,set,tree,groups,buckets}.rs`, `vulcan-geom/src/{lib,spot}.rs`, `scripts/check-crate-deps*` | none | Base | no |
| 2 Search tree over triangles | b | 1 | `vulcan-geom/src/{surface*,hull*}` | none | Making | no |
| 3 Layer checks | c | 1 | `vulcan-resin/src/checks*` | none | Checks | no |
| 4 Lists and spots as settings | d | 1 | `vulcan-graph/src/{value*,schema*,eval/key.rs,project/values.rs,project/tests.rs}`, `vulcan-cmd/src/control/{json,tests}.rs`, `vulcan-ui/src/{units*,editors*}`; match arms in `vulcan-ui/src/{invoke,properties,profiles/window}.rs`, `vulcan-cmd/src/registry.rs`, `vulcan-profile/src/profile.rs` | none | Base | yes (files) |
| 5 Supports in the graph | a | 2 | `vulcan-graph/src` (not Task 4's files), `vulcan-ops/src/{import*,repair*}`, callers of `Evaluator::parts` in `vulcan-cmd/src` | 1, 2, 4 | Graph | yes |
| 6 Finding spots | b | 2 | `vulcan-support/src/find*`, `temp/m3/readings/` | 1, 2 | Making | no |
| 7 Standing, and shapes to a mesh | c | 2 | `vulcan-support/src/{placed,profile,pad,clear,clearances,column,mesher,base,raft}*` | 1, 2 | Making | yes |
| 8 Support types, rule lists, limits | d | 2 | `src/vulcan-profile`, `vulcan-cmd/src/{plate,profiles}.rs`, `vulcan-ui/src/profiles/{mod,bar}.rs` | 4 | Settings | no |
| 9 Saved results, Stop | a | 3 | `vulcan-graph/src/{eval*,project*,step.rs}`, `vulcan-cmd/src/{engine,session,files}.rs`, `vulcan-cmd/src/steps/{step,tests}.rs` | 5 | Graph | yes (files) |
| 10 The slice: colour and peel force | b | 3 | `vulcan-cmd/src/{slice*,shapes.rs,problems*}`, `vulcan-cmd/src/objects/lay.rs` | 3, 5, 8 | Checks | no |
| 11 Trees | c | 3 | `vulcan-support/src/branch*`, `temp/m3/readings/` | 7 | Making | yes |
| 12 Commands for items and new profiles | d | 3 | `vulcan-cmd/src/{steps/items*,steps.rs,profiles*}` | 4, 8 | Settings | no |
| 13 Rules and the Supports step | a | 4 | `vulcan-support/src/rules*`, `vulcan-ops/src/{lib,supports*}`, `temp/m3/readings/` | 6, 8, 9, 11 | Making | yes |
| 14 Moving by hand, and picking | b | 4 | `vulcan-support/src/{edit,pick}*` | 11 | Hand edits | yes |
| 15 The Support workspace and its keys | d | 4 | `vulcan-ui/src/{app*,dock*,shell_mod,builtin_tree,shortcuts*,prefs_window*}.rs`, `vulcan-ui/src/support/mod.rs`, `vulcan-cmd/src/{keymap*,command,registry*,session}.rs` | 9 | Window | no |
| 16 The Edit supports step | a | 5 | `vulcan-ops/src/{lib,edit_supports*}` | 13, 14 | Hand edits | yes |
| 17 Commands for rules and types | b | 5 | `vulcan-cmd/src/supports.rs`, `vulcan-cmd/src/supports/{rules,tests}.rs` | 12, 13 | Settings | no |
| 18 Live checks | c | 5 | `vulcan-cmd/src/{checks*,engine.rs,camera.rs,problems.rs,answers.rs,control*}`, `src/vulcan-mcp` | 3, 10, 13 | Checks | yes |
| 19 Commands for hand edits | a | 6 | `vulcan-cmd/src/supports.rs`, `vulcan-cmd/src/supports/{hand,tests}.rs`, `vulcan-cmd/src/{session,problems}.rs`, `vulcan-cmd/src/slice*` | 15, 16, 17, 18 | Hand edits | yes |
| 20 The ghost, and reading supports | c | 6 | `vulcan-cmd/src/supports/{ghost,read}*`, `vulcan-cmd/src/{engine.rs,answers.rs,control*}`, `src/vulcan-mcp` | 16, 17, 18 | Hand edits | no |
| 21 Rules panel | b | 6 | `vulcan-ui/src/support/{mod,rules,cards,tests}.rs`, `vulcan-ui/src/properties*`, `vulcan-ui/src/profiles/` | 15, 17, readings | Window | no |
| 22 Supports in the 3D view | a | 7 | `vulcan-ui/src/view3d/`, `src/vulcan-render` | 19, 20, 21 | Window | no |
| 23 Islands, hand edits, states | b | 7 | `vulcan-ui/src/support/{mod,islands,edits}*`, `vulcan-ui/src/{lists/,preview/,status.rs,properties.rs,app.rs}` | 19, 20, 21 | Window | no |
| 24 The window joined, the whole way | a | 8 | `src/vulcan-ui`, `vulcan/tests/` | 22, 23 | Window | no |
| 25 End run and documents | session | 9 | `docs/`, `.claude/` | all, reviews, full test run | Window | no |

Shared resources, one at a time, by the session: a timing run (the readings, Task 25) and the running Vulcan window (Task 25). Longest chain: 1, 7, 11, 13, 16, 19, 22, 24, 25. Task 15 starts only when the present work on `vulcan-ui/src/app.rs` (minimized window) is committed.

| Stop | Where | Kind |
|---|---|---|
| Reading 1 and 2 | before Task 13 | stops this lane |
| Reading 3 and 4 | before Task 21 | stops this lane |

**Lines the session adds before each wave** (and strips to a plain `mod` afterwards):

| Wave | File | Lines |
|---|---|---|
| 1 | `vulcan-geom/src/lib.rs`; `vulcan-resin/src/lib.rs` | b: `pub mod surface`; c: `pub mod checks` |
| 2 | `vulcan-support/src/lib.rs` | b: `pub mod find`; c: `pub mod placed, profile, column, mesher`, `mod pad, clear, clearances, base, raft` |
| 3 | `vulcan-support`; `vulcan-cmd/src/steps.rs` | c: `pub mod branch`; d: `pub mod items` |
| 4 | `vulcan-support`; `vulcan-ui/src/lib.rs` | a: `pub mod rules`; b: `pub mod edit`, `pub mod pick`; d: `mod support` |
| 5 | `vulcan-cmd/src/lib.rs` | b: `pub mod supports`; c: `pub mod checks` |
| 6 | `vulcan-cmd/src/supports.rs` | a: `mod hand`; c: `pub mod ghost`, `pub mod read` |

**After each wave the session:** strips the lane `#[cfg]`s; runs `cargo check --workspace --all-targets` and `cargo fmt --all`; merges `temp/provenance/*.md` into `docs/PROVENANCE.md`; runs `pnpm gate:commit`; commits. After wave 5 it also adds `SupportMod` to the program's list of mods in `vulcan-cmd/src/engine.rs`. After waves 2, 3 and 4 it runs the reading program, alone on the machine. After wave 8: one review over all groups, then `pnpm gate:push`, then Task 25.

## What the readings decide

The reading program is a small cargo project of its own in `temp/m3/readings/`, outside the workspace, that uses the crates by path. It takes a model file and prints, per stage, the time, the peak memory and the counts, once with 1 worker and once with all. It runs on models A, B, C and the large job in `reference-samples/`. Each number is a reading with no pass or fail.

| Reading | Stage written by | Taken after wave | Rule |
|---|---|---|---|
| 1 Search tree: time and memory to build; time of a million rays | Task 6 | 2 | Over 1.5 GB on the large job: the session looks for a smaller tree before Task 13 |
| 2 Finding: time for the starting rules, split into cutting, cells, sampling | Task 6 | 2 | Names the slowest part; Task 13's brief carries the numbers |
| 3 Standing, trees, mesh: time and number of supports | Task 11 | 3 | As reading 2 |
| 4 The whole Supports step, and one support alone (the ghost) | Task 13 | 4 | Goals: 3 s for A, B, C; 60 s for the large job; 16 ms for the ghost. Over a goal: the session puts one task on the slowest stage before wave 6 |

## Names every task relies on

These tables go into the briefs of Tasks 5 to 24.

**Kinds of step** (after the model's last shared Place, before its own Place):

| Kind | Settings of its own |
|---|---|
| `step.supports` | `rules`: items (below). `rule_list`: text, the name of the list they came from. `types`: items of kind `type`. `lift`: mm, 5, from 0 to 100. `raft`: `none`, `plate`, `strips`; starts at `plate`. `raft_thickness`: mm, 1, from 0.2 to 5. `braces`: `none`, `zigzag`, `cross`; starts at `zigzag`. `brace_from`: mm, 15, from 1 to 300. `on_model`: yes. `layer`: mm, 0.05, from 0.01 to 0.2, the thickness of the layers the rules look at |
| `step.edit_supports` | `edits`: items (below). `types`: items of kind `type` |

**Kinds of item in `rules`.** Every kind has `height_from`, `height_to` (mm above the model's lowest point), `area_from`, `area_to` (mm2), all 0, where 0 in a `_to` means no limit; `type` (text, "Medium"); `shape` (`vertical`, `angled`, `tree`; `tree`); `lean` (45 degrees, from 5 to 60; used by `angled`); `spacing` (mm, 4, from 0.5 to 50); `join` (yes). `lowest` has no area limits.

| Kind | Settings beside those |
|---|---|
| `islands`, `lowest` | none |
| `overhangs` | `angle_from` 45 degrees, `angle_to` 90 degrees, both from 1 to 90, measured from the vertical |
| `edges` | `of`: `overhangs`, `islands`, `both`; starts at `overhangs`. `angle_from`, `angle_to` as above |

**Kinds of item in `edits`.** A spot names a support by one of its tips.

| Kind | Settings |
|---|---|
| `add` | `spot`; `type`; `shape`; `lean` |
| `remove` | `spots`: list of spots |
| `move_tip` | `spot`; `to`: spot |
| `move_foot` | `spot`; `to`: point, imported coordinates |
| `set_type` | `spots`; `type` |
| `brace` | `first`, `second`: spots |

**Kind of item in `types`:** `type`, with `name` (text) and the fields of a support type (Task 8). A name is looked up in the types that come in with the supports, then in the step's own.

**Coordinates.** A *spot* is in imported coordinates, `f64`. The *description* is in the coordinates the step worked in: the plate's directions, millimetres, height from the plate, sideways position left out. `Supports::placement` takes it to the plate, as `Body::placement` does for a mesh. The lift raises the body's placement and stands in the description; the frame stays as it was, so a spot comes to the plate by the frame and then the lift.

---

## Wave 1

### Task 1: Crates and the description of supports

**Files:** root `Cargo.toml`, `Cargo.lock`; `src/*/Cargo.toml`; `scripts/check-crate-deps.mjs` and its test; create `vulcan-geom/src/spot.rs`, `vulcan-support/src/{lib,set,tree,groups,buckets}.rs` with tests. **Read:** sections 3, 4; "Names every task relies on". **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_geom
pub struct Spot { pub at: DVec3, pub facing: DVec3 }  // on a surface: the position, mm, and the direction it faces, length 1, both in imported coordinates
// vulcan_support; all with serde and PartialEq
pub struct SupportType { pub name: String, pub tip_mm: f32, pub tip_depth_mm: f32, pub head_mm: f32, pub trunk_mm: f32, pub foot_mm: f32, pub foot_height_mm: f32, pub widest_trunk_mm: f32, pub most_tips: u32, pub distance_mm: f32, pub steepest_lean_deg: f32, pub small_pillars: bool }
pub enum Shape { Vertical, Angled, Tree }
pub struct Group { pub size: SupportType, pub shape: Shape, pub lean_deg: f32, pub spacing_mm: f32 }  // what a tree is built to
pub enum Raft { None, Plate { thickness_mm: f32 }, Strips { thickness_mm: f32 } }
pub enum Braces { None, Zigzag { from_mm: f32 }, Cross { from_mm: f32 } }
pub struct Base { pub lift_mm: f32, pub raft: Raft, pub braces: Braces, pub on_model: bool }
pub enum Maker { Rule { pass: u16, rule: u32 }, Hand { pass: u16, edit: u32 } }  // pass: how many support steps ran before the one that made it
pub struct Tip { pub spot: Spot, pub maker: Maker }
pub struct HandBrace { pub first: usize, pub second: usize }  // two tips; the brace joins their trunks
pub enum NoStand { NoSurface, NoRoom, NothingBelow }
pub struct Unreached { pub spot: Spot, pub why: NoStand }
pub struct RuleResult { pub rule: u32, pub tips: u32, pub unreached: Vec<Unreached> }
pub enum LostWhy { NoSurface, NoSupport, NoRoom }
pub enum EditState { Held, Moved { by_mm: f32 }, Lost { lost: u32, of: u32, why: LostWhy } }
pub struct EditResult { pub edit: u32, pub state: EditState }
pub struct SupportSet {
    pub base: Base, pub passes: u16, pub types: Vec<SupportType>, pub groups: Vec<Group>,
    pub tips: Vec<Tip>, pub trees: Vec<SupportTree>, pub braces: Vec<HandBrace>,
    pub rules: Vec<RuleResult>, pub edits: Vec<EditResult>,  // what the step that gave this set found; empty in the results of other steps
    pub tree_ends: Vec<u32>,  // for each tree, where its faces end in the mesh; raft and braces follow
}
impl SupportSet { pub fn moved(&self, matrix: &DAffine3) -> SupportSet; pub fn tree_of(&self, tip: usize) -> Option<usize>; pub fn drop_unused(&mut self) }
// copied from core-supports tree, column (Landing), pad (PadCut), group: with their methods, now `pub`
pub struct SupportTree; pub struct TreeNode; pub struct Landing; pub struct PadCut;  // TreeNode::point is an index into SupportSet::tips, SupportTree::group into groups
// copied from core-geometry buckets
pub struct Buckets<T>;
```

- [ ] Make the crate `vulcan-support` in the form of `vulcan-ops`: manifest with `vulcan-prof`, `vulcan-task`, `vulcan-geom`, `glam`, `serde`; `profile` feature passed down; `doctest = false`. Give `glam` its `serde` feature in the root manifest, and `vulcan-geom` `serde` for `Spot`.
- [ ] `ALLOWED_WORKSPACE_DEPS` and the manifests: `vulcan-support` may use `prof`, `task`, `geom`; `vulcan-graph`, `vulcan-ops`, `vulcan-cmd` and `vulcan-ui` may also use `vulcan-support`; `vulcan-ops` may also use `vulcan-task`. `vulcan-graph` needs it because the description travels in `Bodies`.
- [ ] Copy `core-supports/src/tree.rs`, `Landing` from `column.rs`, `PadCut` from `pad.rs`, `core-geometry/src/buckets.rs`. Leave out `node_groups`, `renumber_groups` and `close_up_over`. `drop_unused` removes tips, groups and braces that no tree uses and renumbers the rest.
- [ ] Tests: `a_set_reads_back_from_its_json` (two trees, one with a tip of another group, a hand brace, an unreached spot: equal after `serde_json` and back); `dropping_a_tree_renumbers_its_tips` (three trees of two tips, the middle one removed: four tips left and every `point` names the tip it named before).

**Done when:** test and clippy `vulcan-support` pass; `pnpm run test:scripts` passes; `cargo check --workspace --all-targets` in the lane form gives exit code 0.

### Task 2: Search tree over triangles

**Files:** create `vulcan-geom/src/surface.rs` and tests; `vulcan-geom/src/hull.rs` and its tests. **Read:** sections 3.2, 4 ("Search tree over triangles"). **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_geom::surface
pub struct SurfaceTree;  // boxes only; the corners stay in the mesh, which every call takes
pub struct SurfaceHit { pub face: u32, pub at: DVec3, pub normal: DVec3, pub distance_mm: f64 }  // in the mesh's coordinates; normal by the winding, length 1
impl SurfaceTree {
    pub fn new(mesh: &Mesh, task: &TaskContext) -> Result<SurfaceTree, Cancelled>;
    pub fn first_hit(&self, mesh: &Mesh, from: DVec3, direction: DVec3, reach_mm: f64) -> Option<SurfaceHit>;
    pub fn nearest(&self, mesh: &Mesh, to: DVec3, reach_mm: f64, facing: Option<DVec3>) -> Option<SurfaceHit>;  // with facing: only faces within 30 degrees of it
    pub fn faces_within(&self, mesh: &Mesh, centre: DVec3, radius_mm: f64, found: &mut Vec<u32>);
}
pub struct SurfaceCache;  // one tree per mesh while the mesh lives; Sync
impl SurfaceCache { pub fn of(&self, mesh: &Arc<Mesh>, task: &TaskContext) -> Result<Arc<SurfaceTree>, Cancelled>; }
// vulcan_geom::hull
pub fn flat_hull(points: &[Vec2]) -> Vec<Vec2>;  // convex, counter-clockwise, no point on a straight side
```

- [ ] Build on `parry3d::partitioning::Bvh` over the triangles' boxes. Do not use `TriMesh`: it copies the corners, and the largest model has 11.7 million triangles. `vulcan-geom/src/repair/orient/nesting.rs` shows how this crate converts between the two `glam` releases.
- [ ] `SurfaceCache` holds `Weak<Mesh>` with the tree and forgets entries whose mesh is gone. Two callers for one mesh wait for one build.
- [ ] `flat_hull`: look first whether `outer_polygon` in `hull.rs` can serve; otherwise copy `convex_hull` from `core-geometry/src/hull.rs`. Say which in the report.
- [ ] Tests, on a 10 mm cube and a sphere of radius 5 with 20,000 faces: `a_ray_finds_the_first_face` (from z 20 downward on the cube: at z 10, normal +Z, distance 10); `the_nearest_face_that_looks_the_right_way` (0.2 mm inside the cube's top edge, facing +X: the hit is on the +X face though the top is nearer); `the_nearest_point_agrees_with_a_look_at_every_face` (200 seeded points round the sphere, the same distance within 1e-5 mm).

**Done when:** test and clippy `vulcan-geom` pass.

### Task 3: Layer checks

**Files:** create `vulcan-resin/src/checks.rs`, `vulcan-resin/src/checks/{pieces,contact,cups,pull,tests}.rs`. **Read:** section 5. **Source:** `core-analysis/src/{layer,contact,cups,pull,stack}.rs`.

**Produces:**
```rust
// vulcan_resin::checks
pub struct Cured;  // one layer's pieces, joined over their sides
pub fn cure(runs: &LayerRuns, pixels: [u32; 2], pixel_mm: [f64; 2]) -> Cured;
impl Cured { pub fn pull_n(&self) -> f64; }  // the peel force of the whole layer, newtons
pub struct LooseIsland { pub layer: u32, pub at_mm: [f64; 2], pub area_mm2: f64 }  // at_mm: from the screen's lower left corner; on the piece itself
pub struct Cup { pub layer: u32, pub at_mm: [f64; 2], pub force_n: f64, pub volume_mm3: f64 }  // layer: where it pulls hardest
pub struct Findings { pub islands: Vec<LooseIsland>, pub cups: Vec<Cup> }
pub struct Climb;  // takes layers from the lowest up; keeps the last one
impl Climb { pub fn new() -> Climb; pub fn push(&mut self, layer: Cured, thickness_mm: f64); pub fn finish(self) -> Findings; }
```

- [ ] Copy the five files and keep: pieces, their contacts with the layer below, holes, cups, `pull_n`. Cut: necks, thin runs, carried load, removing of islands, severity, the `Risk` list. The layer picture is read from our `LayerRuns::runs()`.
- [ ] A piece of the first layer is never an island. An island smaller than 0.01 mm2 is left out (Encrust's `MIN_ISLAND_MM2`). `at_mm` of an island is a pixel of the piece, the one nearest its middle, so that a ring is not marked in its hole.
- [ ] Cups below 20 mm3 are left out; the force limit is the caller's.
- [ ] Every force's doc comment says that the numbers rest on one print of one resin and are known to about a factor of three.
- [ ] Tests with layers drawn by `raster::draw`: `a_block_that_starts_in_the_air_is_an_island` (two blocks, one from layer 5: one island at layer 5 inside that block); `touching_by_a_side_is_no_island`; `a_cup_upside_down_pulls_and_a_drilled_one_does_not` (20 mm outside, 1 mm wall, closed at the top: one cup of 324 mm2 x 0.101 N within 3%; with a hole through the wall at the film side: none).

**Done when:** test and clippy `vulcan-resin` pass.

### Task 4: Lists and spots as settings

**Files:** `vulcan-graph/src/{value,schema}.rs` with tests, `vulcan-graph/src/{eval/key,project/values,project/tests}.rs`; `vulcan-cmd/src/control/{json,tests}.rs`; `vulcan-ui/src/{units,editors}.rs` with tests, and the match arms the compiler asks for in `vulcan-ui/src/{invoke,properties,profiles/window}.rs`, `vulcan-cmd/src/registry.rs` and `vulcan-profile/src/profile.rs`. **Read:** section 3.3. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_graph
pub enum Value { /* as now */ Items(Vec<Item>), Spot { at: DVec3, facing: DVec3 } }  // spot: mm and a direction of length 1, imported coordinates
pub struct Item { pub number: u32, pub kind: ParamName, pub on: bool, pub values: ParamValues }  // number: never changes and is not used twice in its list
pub enum ParamType { /* as now */ Items { kinds: Vec<ItemKind>, max_len: usize }, Spot }
pub struct ItemKind { pub id: ParamName, pub label: String, pub params: ParamSchema }
impl ParamType { pub fn new_item(&self, kind: &ParamName, given: &ParamValues, list: &[Item]) -> Result<Item, SchemaError>; }  // number = highest in list + 1; values filled up from the defaults
pub enum Unit { /* as now */ Newton, SquareMillimetre }
```

- [ ] A list of type `List` may hold spots. The settings of an item may be of any type but `Items`, `Ref`, `RefList`, `Mesh` and `Path`; `definition_fault` refuses the others.
- [ ] `check` on `Items`: a known kind, numbers above 0 that differ, values that hold exactly the kind's settings and pass its schema. A spot's direction has length 1 within 1e-6. `resolve` gives an item its missing values. The error names the item's number and the setting.
- [ ] Key: tag 13 for items (length, then number, kind, on, each value in the order of its name with that name), tag 14 for a spot (six numbers). Units take the next free numbers. The literal hashes in the tests stay as they are.
- [ ] Project JSON, one key as for the others: `{"items":[{"number":3,"kind":"overhangs","on":true,"values":{"spacing":{"mm":4}}}]}` and `{"spot":{"at_mm":[1,2,3],"facing":[0,0,-1]}}`; units `{"n":30}` and `{"mm2":1}`. Over MCP the same JSON, with a schema that lists each kind with its settings (`param_json`, `sample_value`).
- [ ] In the window an `Items` or `Spot` setting without a panel of its own shows as read-only text ("3 items", "12.5, 3.0, 8.1 mm"). Suffixes "N" and "mm²".
- [ ] Tests: `items_survive_the_project_file` (two kinds, one item off, a spot and a list of spots inside: equal after saving and opening); `an_item_keeps_its_number_when_the_list_is_reordered` (three items, the last moved first, the second taken out, one added: numbers 3, 2, 4); `an_items_value_changes_the_key`; `an_item_with_a_wrong_value_is_refused_by_number`.

**Done when:** test `vulcan-graph`, `vulcan-cmd` and `vulcan-ui`, and clippy `vulcan-graph` pass.

---
## Wave 2

### Task 5: Supports in the graph

**Files:** `vulcan-graph/src/{bodies,eval,eval/run,eval/store,eval/tests,copies,copies/tests,scene,step,lib}.rs`; `vulcan-ops/src/{import,repair}.rs` with tests; the callers and test doubles of `parts` in `vulcan-cmd/src/{engine,shapes,files/export,slice/input,jobs/tests,objects/tests,steps/tests}.rs`. **Read:** sections 3, 3.1; parent design 4.6. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
pub struct Supports { pub set: Arc<SupportSet>, pub placement: DAffine3 }  // placement takes the set's coordinates to the plate, mm
pub struct Bodies { pub bodies: Vec<Body>, pub supports: Option<Supports>, pub frame: DAffine3 }
pub enum BodyRole { Part, Support }
impl Evaluator {
    pub fn parts(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Vec<(MeshSource, DAffine3, BodyRole)>, Message>;  // Shapes::parts alike
    pub fn supports(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Option<Supports>, Message>;  // reads no mesh; Shapes::supports alike
}
// scene
pub const SUPPORTS: &str = "step.supports";  pub const EDIT_SUPPORTS: &str = "step.edit_supports";
// copies
pub fn own_place(..);     // as now for a set; also of a single model whose last step is a Place that comes after a Supports step
pub fn shared_place(..);  // as now; for a model with a Supports step, the last Place before the first of them
pub fn add_supports(edit: &mut Transaction<'_>, model: ObjectId, settings: ParamValues) -> Result<ObjectId, EditError>;  // splits the last Place unless the model has an own Place, and puts the new step just before the own Place
// step: shared settings gain
//   kept_roles: list of choices `part`, `support`, one per kept mesh
// StepCall gains: pub surfaces: &'a SurfaceCache  (the evaluator owns one)
```

- [ ] `moved`, the snapping in `run_step`, `Stored`, `read_back`, `same` and `redraw` carry `supports` and roles; a dropped result keeps its description. `same` compares the set by pointer.
- [ ] Freezing keeps roles in `kept_roles`. The description of a frozen result is found by `kept_key` among the stored results; Task 9 adds the saved ones.
- [ ] Repair leaves bodies with the role `Support` alone and hands `supports` on. It counts and reports only parts.
- [ ] The engine makes mesh facts of support bodies too, because the box round a model and "sticks out" (raft or foot outside the plate) are read from them. The problems about open edges and wrong-way faces look at parts only.
- [ ] `own_place` and `shared_place` are what the move, turn and scale commands and the handles read, so no change is needed there; check `split_target` in `vulcan-cmd/src/objects/place.rs` and report if it disagrees.
- [ ] Tests, with a fixture step that adds a support body and a set of one tree: `supports_follow_a_later_place` (move 10, 5: the set's placement and the body's move alike, the set is the same pointer and the fixture ran once); `repair_after_supports_leaves_them_alone`; `adding_supports_to_one_model_splits_its_place_and_moves_nothing` (turn 0.3, 0.4, 0.5 and move 10, 20, 5: the frame at the end differs by less than 1e-9; the chain ends Place, Supports, Place); `a_frozen_step_keeps_its_supports`.

**Done when:** test `vulcan-graph`, `vulcan-ops`, `vulcan-cmd` and clippy `vulcan-graph` pass.

### Task 6: Finding spots

**Files:** create `vulcan-support/src/find.rs`, `vulcan-support/src/find/{field,parts,detect,sample,islands,low,tests}.rs`; `temp/m3/readings/`. **Read:** sections 2.3, 4; "What the readings decide". **Source:** `core-supports/src/{field,field/parts,detect,sample,islands,low,config}.rs`; read `generate.rs` and `generate/wanted.rs` for how they are used together, but do not copy them.

**Produces:**
```rust
// vulcan_support::find
pub enum Where { Islands, Lowest, Overhangs { from_deg: f32, to_deg: f32 }, Edges { overhangs: bool, islands: bool, from_deg: f32, to_deg: f32 } }  // degrees from the vertical
pub struct Ask { pub place: Where, pub spacing_mm: f32, pub inset_mm: f32, pub height_mm: [f32; 2], pub area_mm2: [f32; 2] }  // inset: tip radius; height above the model's lowest point; the second number may be infinite
pub struct Candidate { pub at: Vec3, pub area_mm2: f32, pub island: Option<u32> }  // at: where a tip should touch; island: an index into Finds::islands
pub struct Island { /* private cells */ pub at: Vec3, pub area_mm2: f32 }
impl Island { pub fn held_by(&self, tip: Vec3) -> bool; }  // whether a tip stands on the island itself
pub struct Finds { pub by_ask: Vec<Vec<Candidate>>, pub islands: Vec<Island> }  // candidates from the lowest layer up, then by row and column
pub struct Solid<'a> { pub mesh: &'a Arc<Mesh>, pub to_plate: DAffine3 }
pub fn find(model: &[Solid<'_>], layer_mm: f64, asks: &[Ask], task: &TaskContext) -> Result<Finds, Cancelled>;
```

- [ ] Cut with `vulcan_geom::outlines::CutPlan` at the middle of each layer. Fill cells from `Outlines`: a cell is covered where the winding is above 0, which is the rule our layer pictures use.
- [ ] One climb serves all asks. Layers are read in blocks of 32 on the workers; only the block and the layers within 1 mm below it (the rise a lean is measured over) stay in memory.
- [ ] `Overhangs`: a piece that leans past `from_deg` and not past `to_deg`; 90 takes in a level face. `Edges`: the rim cells of such a piece or of an island, `inset_mm` in from the outline, thinned to the spacing. `Islands`: every island of the 0.02 mm look of at least 0.005 mm2 (Encrust's `DUST_MM2`); it is sampled on the 0.1 mm cells, and by its middle when no 0.1 mm cell lies in it. `Lowest`: `low_points`. Points on the plate itself (within 0.001 mm) are no candidates.
- [ ] Leave out: steadying, load shares, sizing by volume, painted regions, seeds.
- [ ] Write the reading program with the stages `tree` (Task 2's search tree; one million seeded rays) and `find` (the asks of section 2.6). Run it once on model A and put its output in the report.
- [ ] Tests: `each_kind_finds_its_own_spots` (a table 40 x 40 mm, 3 mm thick, on one leg, with a pin 2 mm long hanging under one corner: `Lowest` gives the pin's end, `Islands` the pin, `Overhangs` 45 to 90 the table's underside about 4 mm apart, `Edges` only points within 1 mm of its outline); `an_angle_range_leaves_out_what_is_flatter` (a wedge leaning 50 degrees beside a level ledge, asked 45 to 60: only the wedge); `limits_on_height_and_area_hold`.

**Done when:** test and clippy `vulcan-support` pass and the program has run once.

### Task 7: Standing, and shapes to a mesh

**Files:** create `vulcan-support/src/{profile,placed,pad,clear,clearances,column,mesher,base,raft}.rs` with `column/{refit,room}.rs`, `mesher/{tube,foot,head,sound}.rs` and tests. **Read:** sections 2.3 to 2.5, 4. **Source:** the files of the same names in `core-supports/src/`; `printer-profiles/src/support*` for the numbers.

**Produces:**
```rust
// vulcan_support::placed
pub struct ModelParts { pub parts: Vec<(Arc<Mesh>, Arc<SurfaceTree>, DAffine3)>, pub frame: DAffine3 }  // both already raised by the lift; frame takes imported coordinates to the description's
pub struct Placed<'a>;  // the model as the copied code asks about it
impl<'a> Placed<'a> { pub fn new(model: &'a ModelParts, clearances: &'a Clearances) -> Placed<'a>; pub fn surface_at(&self, near: Vec3, facing: Option<Vec3>, reach_mm: f32) -> Option<SurfaceHit>; }
// vulcan_support::profile
pub struct SupportProfile;  // what the copied code reads: a Group and the Base as one flat set of sizes
pub struct Profiles<'a>;    // one per group
impl SupportProfile { pub fn of(group: &Group, base: &Base) -> SupportProfile; }
// vulcan_support::column
pub struct SupportPoint { pub contact: Vec3, pub group: u16 }
pub struct Column;  // point, contact, neck and where it lands, or why it cannot stand
pub fn columns(points: &[SupportPoint], placed: &Placed<'_>, profiles: Profiles<'_>, task: &TaskContext) -> Result<Vec<Column>, Cancelled>;
// vulcan_support::mesher
pub fn mesh(set: &mut SupportSet, placed: &Placed<'_>, task: &TaskContext) -> Result<Mesh, Cancelled>;  // fills tree_ends; in the set's coordinates
```

- [ ] Copy the files. Cut: painted regions, square grids of trunks, buttresses, the skate, cone, prism and cube feet, the ball tip, the grid, saucer and rectangle rafts, meshes per group, previews. Several parts are asked in turn and the nearest answer wins. The cache of clearances is keyed by the part's index and lives for one call of a step.
- [ ] `SupportProfile::of`: sizes of the type; bottom of the trunk's flare 2.2 mm, small pillars 0.5 mm wide and up to 10 mm long, 12 sides, trunk exponent 2.5, joining distance 12 mm, longest strut 6 mm, all Encrust's defaults. Braces 0.8 mm wide, up to 12 mm across, 10 mm apart.
- [ ] **Vertical:** a straight trunk under the head, to the plate, else to the model below when `on_model`; no bending aside. **Angled** (ours, cite nothing copied): when the trunk straight down does not reach the plate, try 16 directions at 5 degree steps up to `lean_deg`; the smallest lean that is clear all the way wins, the first direction on a tie; else as Vertical.
- [ ] Raft `Plate`: one slab under all feet and the model's footprint, walls leaning in 30 degrees towards the plate, so that a scraper gets under the edge, margin 2 mm at the top. `Strips`: a pad per foot joined along the shortest network. Neither when `lift_mm` is less than the thickness.
- [ ] Every shell of the mesh is closed and faces outward. Hand braces are drawn as the automatic ones.
- [ ] Tests: `a_vertical_support_reaches_from_the_plate_into_the_model` (a plate at 20 mm: the mesh's box runs from 0 to 20.07 mm, the foot is 6 mm across); `an_angled_support_goes_round_a_ledge` (a ledge 4 mm wide under the spot: the landing is on the plate, lean not above 45 degrees; Vertical lands on the ledge); `trunks_keep_their_distance_from_an_overhang_over_a_ledge` (every strut's side at least 0.55 mm from the model outside the head); `every_shell_is_closed` (three supports, both rafts, both braces: each edge used twice, once each way, and a positive volume).

**Done when:** test and clippy `vulcan-support` pass.

### Task 8: Support types, rule lists, limits

**Files:** `vulcan-profile/src/{fields,profile,library,values,built_in,lib}.rs` with tests; create `vulcan-profile/src/support.rs`; the matches on `Kind` in `vulcan-cmd/src/{plate,profiles}.rs` and `vulcan-ui/src/profiles/{mod,bar}.rs`. **Read:** sections 2.3, 2.4, 2.6, 5; "Names every task relies on".

**Produces:**
```rust
pub enum Kind { Machine, Resin, SupportType, SupportRules }  // folders machines, resins, support-types, support-rules
pub enum Group { /* as now */ Size, More, Limits }
// vulcan_profile::support
pub fn type_item() -> ItemKind;          // kind `type`: name, then the fields of a support type
pub fn rule_items() -> Vec<ItemKind>;    // the four kinds of rule
pub const STARTING_RULES: &str = "Starting rules";
```

- [ ] First, in one go, because other lanes compile against it: the two new kinds and every match on `Kind`. A plate has only a machine and a resin, so `plate.rs` and the bar take `pub enum PlateProfile { Machine, Resin }` (in `vulcan-cmd/src/plate.rs`, with `kind()`) in place of `Kind`.
- [ ] Fields of a support type: `tip`, `tip_depth`, `head`, `trunk`, `foot`, `foot_height` with the values of section 2.4; under More `widest_trunk` 3 mm, `most_tips` 6, `distance` 0.6 mm, `steepest_lean` 45 degrees, `small_pillars` yes. The help of `tip` says: "A starting value, not yet tested by a print."
- [ ] A rule list has the fields `rules` (`rule_items()`) and `types` (`type_item()`): it carries the types it names, so a friend can import it. In a file an item is `{"kind":"overhangs","on":true,"values":{…plain values…}}`; numbers are given from 1 in order when it is read.
- [ ] Built in and not to be overwritten: Light, Medium, Heavy, and "Starting rules" with the five rules of section 2.6. Rule 1 has `join` off.
- [ ] Machine fields `peel_limit` 30 N and `cup_limit` 10 N, group Limits, from 0.1 to 1000. Their help says that forces are not calibrated for the printer.
- [ ] Tests: `a_rule_list_keeps_its_rules_and_types_in_its_file` (the starting rules with one rule changed: equal after writing and reading); `a_built_in_type_is_not_overwritten`.

**Done when:** test `vulcan-profile`, `vulcan-cmd` and `vulcan-ui`, and clippy `vulcan-profile` pass.

---
## Wave 3

### Task 9: Saved results, Stop

**Files:** `vulcan-graph/src/{step,eval,eval/key,eval/run,eval/store,eval/tests,project,project/manifest,project/tests,working_folder}.rs`, create `project/results_json.rs`; `vulcan-cmd/src/{engine,engine/tests,session,files}.rs`, `vulcan-cmd/src/steps/{step,tests}.rs`. **Read:** section 3.4; parent design 4.8. **Skills:** `vulcan-codebase-graph`, `vulcan-codebase-cmd`.

**Produces:**
```rust
trait ShapeStep { /* as now */ fn saves(&self) -> bool { false } }  // whether the project keeps its supports
pub struct StepCall<'a> { /* as now */ pub saved: Option<&'a SavedSupports> }  // made earlier for these settings and inputs: the step builds its bodies from it
pub struct SavedSupports { pub key: ShapeKey, pub version: u32, pub set: Arc<SupportSet>, pub facts: String, pub warnings: Vec<Message> }  // key: of settings and inputs, without the step's version
impl Evaluator {
    pub fn saved(&self) -> Vec<SavedSupports>;                  // of every step in the document that saves, and of frozen ones
    pub fn take_saved(&mut self, saved: Vec<SavedSupports>);    // of a project being opened; call before update
    pub fn stop(&mut self, model: ObjectId, step: ObjectId);    // ends its run; the step then says "You stopped this step."
}
pub struct StepInfo { /* as now */ pub older_version: bool }
pub struct Snapshot { /* as now */ pub results: Vec<SavedSupports> }  // Loaded alike; part results.json
```

- [ ] A step that saves uses a saved result when its key without the version is known and the record's `version` setting equals the saved version; the step's own key then carries that version. Otherwise it runs with the program's version. `older_version` is true while a result of another version is in use. The saved result reaches the step through `StepCall::saved`, so no rule runs.
- [ ] Commands: `step.update` {`step`} sets `version` to the program's ("Work it out again"), and can be undone; `step.stop` {`step`}; `step.run_again` {`step`} forgets the stop. The last two change no project data: they leave a request in the session that the engine passes on after the command. A stop holds for its key only, so a changed setting runs again.
- [ ] `results.json` is written as one line per result with `serde_json`. The recovery copy holds it too and writes it again only when the set of keys has changed. The project version goes up by one, older files are refused as today.
- [ ] A frozen step finds its description by `kept_key` among stored, then saved results.
- [ ] Tests, with a fixture step that saves and counts its runs: `a_project_opens_without_running_the_step`; `a_newer_step_keeps_the_saved_supports_until_asked` (version 1 saved, program at 2: no run, `older_version`; after `step.update`: one run, not older; after undo: the saved one again); `stop_keeps_the_last_good_result` (change a setting, stop while it runs: `drawn` gives the old bodies, not current; change it again: it runs).

**Done when:** test `vulcan-graph` and `vulcan-cmd`, clippy of both pass.

### Task 10: The slice: colour and peel force

**Files:** `vulcan-cmd/src/{slice,slice/input,slice/run,slice/tests,shapes,problems,problems/tests}.rs`, `vulcan-cmd/src/objects/lay.rs`. **Read:** sections 2.1 step 10, 5, 6. **Skill:** `vulcan-codebase-cmd`.
**Consumes:** `checks::{cure, Cured::pull_n}` (Task 3), `BodyRole` (Task 5), the machine field `peel_limit` (Task 8).

**Produces:**
```rust
pub const SUPPORT_COLOUR: [f32; 3];  // vulcan_cmd::shapes; a blue-grey that differs from every start colour of a model by more than its lightness
pub struct Peel { pub layer: u32, pub force_n: f64, pub over: Vec<Range<u32>> }  // the hardest layer; the layers over the machine's limit
pub struct SliceNumbers { /* as now */ pub peel: Option<Peel> }
```

- [ ] The plate picture and Preview draw bodies of role `Support` in `SUPPORT_COLOUR`. Lay on face looks at parts only.
- [ ] Each drawn layer of a slice is measured on its worker before it is packed. The force is of the whole plate, because the film pulls on everything at once.
- [ ] Problem for layers over the limit, one for all: "Layer 412 pulls with about 38 N, over the limit of 30 N. Not calibrated for your printer." with `ShowLayer`.
- [ ] Test: `a_wide_layer_is_reported_with_its_force` (a limit of 5 N; a cube 20 mm wide on a slab 100 x 100 x 2 mm: the hardest layer is in the slab, all its layers are over, none above).

**Done when:** test and clippy `vulcan-cmd` pass.

### Task 11: Trees

**Files:** create `vulcan-support/src/branch.rs`, `vulcan-support/src/branch/{alone,carriers,ground,harvest,merge,rescue,shortcut,small,sound,speculate,tests}.rs`; `temp/m3/readings/`. **Read:** sections 2.3, 4. **Source:** the files of the same names in `core-supports/src/branch*`.

**Produces:**
```rust
// vulcan_support::branch
pub struct Grown { pub trees: Vec<SupportTree>, pub failed: Vec<(usize, NoStand)> }  // failed: points that found no stand
pub fn grow(points: &[SupportPoint], beside: &[SupportTree], placed: &Placed<'_>, profiles: Profiles<'_>, task: &TaskContext) -> Result<Grown, Cancelled>;
pub fn grown_alone(point: SupportPoint, placed: &Placed<'_>, profiles: Profiles<'_>, task: &TaskContext) -> Result<Option<SupportTree>, Cancelled>;
```

- [ ] Copy the files but `grid.rs`. `beside` are the trees a new one may run into when its trunk is at least 0.05 mm wider (`THICKER_BY_MM`); an empty slice keeps the new trees apart. Groups of shape `Vertical` and `Angled` pass through as single trees, without joining, bending or gathering.
- [ ] No point is dropped without an entry in `failed`.
- [ ] A copied loop over speculative pairs gives the same choice on any worker count: the winner is chosen by the pair's order, not by who ends first.
- [ ] Add the stages `stand`, `grow` and `mesh` to the reading program, on the candidates of the starting rules without taking away what is held. Run it once on model A.
- [ ] Tests: `near_tips_share_a_trunk` (four tips 3 mm apart under a plate at 30 mm: one tree, four tips, no strut leaning past 45 degrees); `a_thin_tree_runs_into_a_thicker_one_only_when_asked` (Light beside a standing Heavy: `on_support` with it in `beside`, its own foot without); `the_same_trees_with_one_worker_and_eight` (300 seeded tips under a sphere: equal).

**Done when:** test and clippy `vulcan-support` pass and the program has run once.

### Task 12: Commands for items and new profiles

**Files:** create `vulcan-cmd/src/steps/items.rs` and its tests; `vulcan-cmd/src/steps.rs` (one line in the mod's registration); `vulcan-cmd/src/profiles.rs` and tests. **Read:** sections 2.2, 2.3, 7. **Skill:** `vulcan-codebase-cmd`.

**Produces** these commands, all undoable edits of one setting `setting` of `step` that holds items. They serve rules, types, hand edits and later lists:

| Command | Settings beside `step`, `setting` | Does |
|---|---|---|
| `step.add_item` | `kind`, `values` (JSON text, as `profile.set`), `at` (place from 0; -1 = the end) | adds an item |
| `step.set_item` | `item`, `name`, `value` | sets one value |
| `step.change_item` | `item`, `kind` | another kind; values of the same name and type stay |
| `step.copy_item` | `item` | a copy just after it |
| `step.move_item` | `item`, `to` | another place |
| `step.switch_item` | `item`, `on` | on or off |
| `step.remove_item` | `item` | removes it |

- [ ] An item is named by its number. An unknown number: "This list has no item 7." History texts name the kind's label ("Move Overhangs").
- [ ] The `profile.*` commands take the kinds `support_type` and `support_rules`. `profile.save_from_project` and the resin import stay for machines and resins.
- [ ] Test: `items_are_changed_by_number_and_undone` (a fixture step with two kinds; add three, move the third first, set a value, switch one off, undo all: the first list).

**Done when:** test and clippy `vulcan-cmd` pass.

---
## Wave 4

### Task 13: Rules and the Supports step

**Files:** create `vulcan-support/src/rules.rs` and tests, `vulcan-ops/src/supports.rs` and tests; `vulcan-ops/src/lib.rs`; `temp/m3/readings/`. **Read:** sections 2.3, 2.5 to 2.7, 3, 4, 8. **Skill:** `vulcan-codebase-graph`.
**Consumes:** `find::find` (6), `mesher::mesh`, `Placed`, `ModelParts` (7), `branch::grow` (11), `support::{type_item, rule_items}` (8), `StepCall::{saved, surfaces}` (5, 9).

**Produces:**
```rust
// vulcan_support::rules
pub struct Rule { pub number: u32, pub place: Where, pub height_mm: [f32; 2], pub area_mm2: [f32; 2], pub group: Group, pub join: bool }
pub fn run(model: &ModelParts, rules: &[Rule], start: SupportSet, layer_mm: f64, task: &TaskContext) -> Result<SupportSet, Cancelled>;
// vulcan_ops::supports
pub struct SupportsStep;                                        // `step.supports`, version 1, reads TurnScaleHeight, saves
pub fn model_parts(bodies: &Bodies, lift_mm: f32, surfaces: &SurfaceCache, task: &TaskContext) -> Result<ModelParts, Cancelled>;  // the bodies with the role Part
pub fn support_type(values: &ParamValues) -> SupportType;       // of an item of kind `type`
pub fn finished(input: &Bodies, model: &ModelParts, set: SupportSet, task: &TaskContext) -> Result<StepOutput, StepError>;  // meshes the set; bodies, facts, warnings
```

- [ ] `run`: finds once for all rules that are on, then takes the rules from the top. A candidate is held when it lies in the ball of a tip that stands: radius 0.75 times the spacing of that tip's group. **A candidate on an island is held only when `Island::held_by` says so for some tip.** Of the rest, each one taken holds its own ball at once. Then `grow`, with the trees so far as `beside` when `join` is on. A tip counts as standing only when it grew; a failed one goes to `unreached` and holds nothing, so a later, smaller type may still reach it.
- [ ] A tip's spot is the surface point nearest to where the tip touches, taken back to imported coordinates.
- [ ] The step raises each body by `lift` and leaves the frame. With supports coming in it is a later pass: it takes lift, raft, braces and `on_model` from them, ignores its own and starts from their tips. With `saved` it skips `run` and only calls `finished`.
- [ ] Facts: "183 supports, 4.1 ml", where one support is one tip and the volume is that of the mesh. Warnings: "3 spots could not be supported: no room for a tip." (one per reason), "The raft is left out, because the model rises less than the raft is thick."
- [ ] Progress: finding 40%, the rules 50% by candidates, the mesh 10%.
- [ ] Run it on model A and look at the mesh before the tests: export it as STL to `temp/m3/` and name the file in the report. Add the stages `rules` and `one` (one tip by `grown_alone` with its mesh) to the reading program.
- [ ] Tests on the table with a pin of Task 6, set `lift` 5: `a_second_rule_over_the_same_spots_adds_none`; `the_first_rule_gives_the_type` (Heavy then Light over the overhangs, and swapped: the type of every tip follows the first); `an_island_beside_a_support_still_gets_its_own` (two pins 1 mm apart, a rule for lowest points limited to the first pin's height, then islands: both pins have a tip); `the_same_bytes_with_one_worker_and_eight` (the starting rules: equal sets and equal mesh hashes); `a_spot_out_of_reach_is_listed` (a pin in a closed box, `on_model` off: `unreached` holds it).

**Done when:** test and clippy `vulcan-support` and `vulcan-ops` pass and the program has run once.

### Task 14: Moving by hand, and picking

**Files:** create `vulcan-support/src/edit.rs`, `vulcan-support/src/edit/{space,tip,column,give_way,held,footing,pillar,pillar/shape,riders,joint,tests}.rs`, `vulcan-support/src/pick.rs` and tests. **Read:** sections 3.2, 4, 6. **Source:** `core-supports/src/{edit*,space,pick,lost}`.

**Produces:**
```rust
// vulcan_support::edit
pub enum Refused { NoSurface, NoRoom, TooSteep, BelowTheTip }
pub fn find_tip(set: &SupportSet, spot: Spot) -> Option<(usize, f64)>;  // the nearest tip within 0.5 mm whose spot faces within 30 degrees, and how far off, mm
pub fn add(set: &mut SupportSet, spot: Spot, group: Group, maker: Maker, model: &ModelParts, placed: &Placed<'_>, task: &TaskContext) -> Result<Result<usize, Refused>, Cancelled>;  // the new tip
pub fn remove(set: &mut SupportSet, tips: &[usize], placed: &Placed<'_>, task: &TaskContext) -> Result<Vec<Unreached>, Cancelled>;
pub fn move_tip(set: &mut SupportSet, tip: usize, to: Spot, model: &ModelParts, placed: &Placed<'_>) -> Result<(), Refused>;
pub fn move_foot(set: &mut SupportSet, tip: usize, to: Vec2, placed: &Placed<'_>) -> Result<(), Refused>;
pub fn set_type(set: &mut SupportSet, tips: &[usize], size: &SupportType, placed: &Placed<'_>) -> Vec<usize>;  // those with no room for it, left as they were
pub fn brace(set: &mut SupportSet, first: usize, second: usize, placed: &Placed<'_>) -> Result<(), Refused>;
// vulcan_support::pick
pub enum Part { Tip(usize), Branch(usize), Trunk, Foot }  // a node of the tree
pub struct Grab { pub tree: usize, pub part: Part, pub along_mm: f32 }
pub fn grab(set: &SupportSet, from: Vec3, direction: Vec3, slack_mm: impl Fn(f32) -> f32) -> Option<Grab>;  // slack at a distance along the ray
pub fn tips_of(set: &SupportSet, grab: Grab) -> Vec<usize>;  // a tip or the branch under one tip: that tip; anything lower: all tips it carries
pub fn in_view(set: &SupportSet, inside: impl Fn(Vec3) -> bool) -> Vec<usize>;  // tips whose contact or trunk has a point inside
```

- [ ] Copy the solvers. Cut: riders that follow live, renaming of parts, rises, merging by hand. Every function leaves the set as it was when it refuses.
- [ ] Set type: all tips of a tree chosen: the whole tree is built to the type; some of them: only their heads. A trunk is never thinner than its type.
- [ ] Remove: a trunk goes when its last tip goes. Trees that leaned on a removed one are grown again alone; one that finds no stand goes to the list that comes back.
- [ ] Tests: `a_moved_tip_keeps_its_foot` (3 mm along a plate: the landing is the same, no strut leans past the type's limit); `a_foot_does_not_go_into_the_model` (refused, the set equal to before); `removing_a_trunk_leaves_nothing_in_the_air` (Light leaning on Heavy, Heavy removed: Light has its own foot); `a_tip_is_not_found_from_the_other_side` (a wall 0.3 mm thick with a tip on one side, asked with the direction of the other: none); `picking_takes_the_nearer_of_two_trunks`.

**Done when:** test and clippy `vulcan-support` pass.

### Task 15: The Support workspace and its keys

**Files:** `vulcan-ui/src/{app,dock,shell_mod,builtin_tree,shortcuts,prefs_window}.rs` with tests, create `vulcan-ui/src/support/mod.rs`; `vulcan-cmd/src/{keymap,command,registry,session}.rs` with tests. **Read:** sections 2.2, 2.7, 2.8. **Skills:** `vulcan-codebase-window`, `desktop-ui:egui-rust`.

**Produces:**
```rust
// vulcan_cmd
pub enum KeyLimit { Panel(PanelId), Workspace(String) }  // where a shortcut works; the workspace by its key, "support"
impl CommandDef { pub fn with_shortcut_workspace(self, workspace: &str) -> CommandDef; }
impl Keymap { pub fn lookup(&self, chord: &KeyChord, panel: Option<&PanelId>, workspace: Option<&str>) -> Option<&Action>; }  // workspace first, then panel, then everywhere
// vulcan_ui
pub enum Workspace { Prepare, Support, Preview, Graph }  // Ctrl+1 to Ctrl+4
pub(crate) struct SupportUiMod;  // panels `support.rules` (right), `support.islands`, `support.edits` (bottom), each with an empty view until its task fills it
```

- [ ] Layout as in section 2.2: right the Rules panel above the Settings panel; bottom one row of tabs Islands, Hand edits, Problems; the 3D view as in the other workspaces. A stored layout without the new workspace starts with this one's own layout.
- [ ] `B` toggles a step and Delete removes objects today. The commands of Task 19 (`B`, `N`, `Shift+N`, `M`, Delete) and the tool command of Task 22 (`S`, `V`) are limited to the workspace `support`; there they win, elsewhere the old ones stay. The preferences show the limit ("in Support") and report a clash only within the same limit.
- [ ] Tests: `a_key_limited_to_a_workspace_wins_only_there`; `every_workspace_opens_by_its_key`.

**Done when:** test `vulcan-cmd` and `vulcan-ui` and clippy of both pass.

---
## Wave 5

### Task 16: The Edit supports step

**Files:** create `vulcan-ops/src/edit_supports.rs` and tests; `vulcan-ops/src/lib.rs`. **Read:** sections 2.7, 3, 3.2, 8. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
pub struct EditSupportsStep;  // `step.edit_supports`, version 1, reads TurnScaleHeight; does not save, as it only does what a person listed
pub struct Tried { pub tree_mesh: Mesh, pub placement: DAffine3 }  // the one support that the edit changes, for a ghost
pub fn try_edit(bodies: &Bodies, edit: &Item, types: &[SupportType], surfaces: &SurfaceCache, task: &TaskContext) -> Result<Result<Tried, Message>, Cancelled>;
```

- [ ] The input's set is taken to the plate by its placement (`SupportSet::moved`), then the edits that are on run from the top. Each finds its tips by `find_tip`; a spot on the model by the surface point nearest to it within 0.5 mm that faces within 30 degrees. Up to 0.05 mm it is held, up to 0.5 mm moved, else lost.
- [ ] A lost edit changes nothing. Of an edit with several spots the found ones are done and the count of lost ones is given. `edits` in the set holds one result per edit that is on.
- [ ] On a model without supports the step gives its input and every edit but `add` is lost.
- [ ] An edit's type is looked up in the types that come in, then in its own.
- [ ] Refused texts, one sentence each: "There is no room for a support here.", "The foot would stand in the model.", "This support would lean too far.", "Point at the model."
- [ ] Tests with the real Supports step and evaluator: `hand_edits_stay_when_an_earlier_step_changes` (an add and a moved tip; then the shared Place tilts by 0.05 and a rule's spacing changes: the add is held and its spot moved with the model); `an_edit_whose_spot_is_gone_is_listed_as_lost` (the import is replaced by a mesh without the pin: lost with `NoSurface`, the others held); `an_edit_never_lands_on_another_support` (the rule's tip is 0.6 mm from the stored spot: lost with `NoSupport`, and the set equals that without the edit).

**Done when:** test and clippy `vulcan-ops` pass.

### Task 17: Commands for rules and types

**Files:** create `vulcan-cmd/src/supports.rs`, `vulcan-cmd/src/supports/{rules,tests}.rs`. **Read:** sections 2.1 steps 1 to 5, 2.4, 2.6, 3.1, 7. **Skill:** `vulcan-codebase-cmd`.

**Produces** `pub(crate) struct SupportMod { library: SharedLibrary }`, namespace `support`, which registers both step kinds and:

| Command | Settings | Does |
|---|---|---|
| `support.add` | `models` (empty = selected) | a Supports step with "Starting rules" on each model that has none, by `copies::add_supports`; `layer` is the plate's layer height, 0.05 when none is filled in |
| `support.use_rules` | `step`, `name` | the rules and types of that list in place of the step's; sets `rule_list` |
| `support.save_rules` | `step`, `name` | saves the step's rules, and the types they name, as a list |
| `support.use_type` | `step`, `item`, `name` | gives a rule this type; copies it into `types` when it is not there |
| `support.save_type` | `step`, `type`, `name` | saves a type of the step under a new name and lets the rules that used it use the new one |

- [ ] Rules are added, set, copied, moved, switched and removed by the `step.*_item` commands.
- [ ] Copies of a model share the step, so one command serves all.
- [ ] The step types are registered by `vulcan_ops::register` since Tasks 13 and 16; this mod registers their kinds. The tests hand `SupportMod` over through `EngineConfig::mods`; the session puts it into the program's list after the wave.
- [ ] Tests: `adding_supports_raises_the_model_and_one_undo_takes_it_back` (the lowest part point is at 5 mm); `moving_and_turning_on_the_plate_runs_no_step` (move 20, 10 and turn about Z by 0.7: the description is the same pointer; a tilt of 0.1 gives another); `a_changed_profile_leaves_the_project_alone` (save a type, use it, change the profile: the step's type as before).

**Done when:** test and clippy `vulcan-cmd` pass.

### Task 18: Live checks

**Files:** create `vulcan-cmd/src/checks.rs` and tests; `vulcan-cmd/src/{engine,camera,problems,answers,control}.rs`, `vulcan-cmd/src/control/{json,tests}.rs`; `src/vulcan-mcp`. **Read:** sections 2.7, 5, 7. **Skill:** `vulcan-codebase-cmd`.

**Produces:**
```rust
pub enum CheckState { Checking { progress: f32 }, Ready }
pub struct FoundIsland { pub layer: u32, pub at: DVec3, pub area_mm2: f64 }   // at: world, mm
pub struct FoundCup { pub layer: u32, pub at: DVec3, pub force_n: f64 }
pub struct ModelChecks { pub state: CheckState, pub islands: Vec<FoundIsland>, pub cups: Vec<FoundCup> }  // while checking: the last findings
impl Engine { pub fn checks(&self, model: ObjectId) -> Option<Arc<ModelChecks>>; }  // None for a model without a Supports step that is on
ControlRequest::ReadChecks { model: ObjectId }  ControlAnswer::Checks(ModelChecks)  // MCP tool `read_checks`
```

- [ ] Checked: visible models with a Supports step that is on, once their steps are ready. Task on `Queue::Background`, one model after another; a newer shape or another layer height cancels the running one. What it was made from: `shape_key`, layer height, pixel size. So a move on the plate checks nothing.
- [ ] The layers are drawn for the model alone: all bodies before its own Place, on a screen as large as their box with a margin of 4 pixels and the pixel size of the plate's machine, layer height of the plate, else of the step's `layer`. Layers are drawn and `cure`d in chunks on the workers and pushed in order.
- [ ] Problems: "Figure: 2 spots hold nothing up." with [Go to] the first; one per cup over the machine's `cup_limit`: "Figure: a hollow closed at layer 412 pulls with about 33 N. Not calibrated for your printer."; and the step's unreached spots, one per reason, with [Go to]. [Go to] runs the new command `camera.go_to` {`at`: point}: the active camera keeps its direction and looks at the point from 40 mm.
- [ ] The mod that registers the step kind is written beside this task, so the tests register `step.supports` with `register_kind` in a small mod of their own.
- [ ] Tests: `a_hanging_block_is_listed_and_a_support_takes_it_off` (a block 5 mm wide 10 mm above a slab in one mesh, Supports step with no rules: one island, at the block, at the right layer; with a rule for islands: none); `a_move_on_the_plate_checks_nothing_again` (the same `Arc`, but for the world positions, which move along).

**Done when:** test and clippy `vulcan-cmd` and `vulcan-mcp` pass.

---
## Wave 6

### Task 19: Commands for hand edits

**Files:** `vulcan-cmd/src/supports.rs`, create `vulcan-cmd/src/supports/hand.rs`; `vulcan-cmd/src/supports/tests.rs`; `vulcan-cmd/src/{session,problems}.rs`; `vulcan-cmd/src/{slice,slice/save,slice/tests}.rs`. **Read:** sections 2.1 steps 6 to 9, 2.7, 2.8, 3.2, 7. **Skill:** `vulcan-codebase-cmd`.

**Produces** these commands in `SupportMod`. `model` empty means the selected one; `spots` empty means the selected supports. Keys work in the workspace `support`.

| Command | Settings | Key |
|---|---|---|
| `support.select` (not an edit) | `model`, `spots` | |
| `support.place` | `model`, `spot`, `type`, `shape`, `lean` | |
| `support.remove` | `model`, `spots` | Delete |
| `support.move_tip`, `support.move_foot` | `model`, `spot`, `to` | |
| `support.set_type` | `model`, `spots`, `type` | |
| `support.brace` | `model`, `spots` (two) | B |
| `support.mirror` | `model`, `spots`, `across` (`left_right`, `front_back`) | M |
| `support.re_place` | `step`, `item`, `spot` | |
| `support.confirm` | `step`, `item` | |
| `support.next_island`, `support.previous_island` (not edits) | `model` | N, Shift+N |

```rust
pub struct SupportSelection { pub model: Option<ObjectId>, pub spots: Vec<Spot> }  // in the session; spots of tips
impl Session { pub fn supports(&self) -> &SupportSelection; pub fn island(&self) -> Option<(ObjectId, usize)>; }
```

- [ ] The first hand edit makes the Edit supports step before the own Place, and a Supports step with an empty rule list when the model has none, in one undo entry. Later edits go to the last Edit supports step when no Supports step follows it, else to a new one. A type that the edit names is copied into the step's `types` when neither it nor the supports that come in have it.
- [ ] Mirror: the plane stands upright through the middle of the parts' box, seen before the own Place. Each support becomes one `add` at the mirrored spot, when the surface has a point within 1 mm of it that faces within 30 degrees; else it is left out, and the status says "2 of 5 have no matching place on the other side."
- [ ] Confirm writes the place found into the edit. Re-place writes a new spot: the first spot of an `add` or `move_tip`'s target when that was lost, else the spot that names the support.
- [ ] Without a selection Remove, Set type, Brace and Mirror are off and say "Select a support first."
- [ ] A selected spot that no tip has after a run leaves the selection.
- [ ] Saving a print file with lost edits on the plate is refused with "2 hand edits lost their place. Save anyway?" unless the new setting `lost_edits` of `slice.save` gives their number, as `file.new` does for unsaved work. Problems: "Figure: 1 support lost its place." with [Go to] and [Remove].
- [ ] Tests: `the_first_edit_makes_the_step_and_one_undo_takes_it_back`; `mirroring_puts_supports_on_the_other_side` (a symmetric table: the spots differ by the sign of x within 0.05 mm); `saving_with_a_lost_edit_asks_first`.

**Done when:** test and clippy `vulcan-cmd` pass.

### Task 20: The ghost, and reading supports

**Files:** create `vulcan-cmd/src/supports/{ghost,read}.rs` with tests; `vulcan-cmd/src/{engine,answers,control}.rs`, `vulcan-cmd/src/control/{json,tests}.rs`; `src/vulcan-mcp`. **Read:** sections 4 (last paragraph), 6, 7. **Skill:** `vulcan-codebase-cmd`.
**Consumes:** `vulcan_ops::edit_supports::try_edit` (16), `Evaluator::supports` (5), `SurfaceTree::first_hit` (2).

**Produces:**
```rust
pub enum GhostAsk {  // the pointer as a ray in world coordinates; to: a point on the plate, world mm
    Add { from: DVec3, direction: DVec3, type_name: String, shape: Shape, lean: f64 },
    MoveTip { spot: Spot, from: DVec3, direction: DVec3 },
    MoveFoot { spot: Spot, to: DVec3 },
}
pub struct Ghost { pub ask: GhostAsk, pub edit: Option<Item>, pub made: Result<(Arc<Mesh>, DAffine3), Message> }  // edit: what a click or a release would add to the list; placement to the plate
impl Engine { pub fn ask_ghost(&mut self, model: ObjectId, ask: Option<GhostAsk>); pub fn ghost(&self) -> Option<Arc<Ghost>>; }
ControlRequest::FindSpot { model: ObjectId, from: DVec3, direction: DVec3 }  ControlAnswer::Spot(Option<Spot>)  // MCP tool `find_spot`: the spot that a ray meets first
ControlRequest::ReadSupports { model: ObjectId, step: Option<ObjectId>, with_tips: bool }  ControlAnswer::Supports(SupportsInfo)  // MCP tool `read_supports`
```

- [ ] `SupportsInfo`: number of supports and trees, millilitres, types; per rule its number, tips and unreached spots with why; per edit its number, state, distance and why; with `with_tips` per tip its spot, world place, type, shape, rule or edit, foot, and whether it stands on the model.
- [ ] A ghost runs on `Queue::LivePreview`: the first hit of the ray on the model's parts, then `try_edit` on the supports as they are. Only the newest ask is kept, and the last ghost stays until the next is ready. `FindSpot` is answered when its worker is done, as `ReadLayer` is.
- [ ] Tests: `a_ghost_shows_what_the_command_then_makes` (the ghost's mesh equals the faces of the tree that `support.place` adds, corner by corner within 0.01 mm); `the_supports_are_read_over_control` (count, a rule's tips, an edit's state).

**Done when:** test and clippy `vulcan-cmd` and `vulcan-mcp` pass.

### Task 21: Rules panel

**Files:** `vulcan-ui/src/support/mod.rs`, create `vulcan-ui/src/support/{rules,cards,tests}.rs`; `vulcan-ui/src/properties.rs` with tests; `vulcan-ui/src/profiles/{mod,window,rows}.rs`. **Read:** sections 2.1 to 2.7. **Skills:** `vulcan-codebase-window`, `desktop-ui:creative-editor-ux-design`, `desktop-ui:egui-rust`.

**Produces:** `pub(crate) fn rule_cards(ui: &mut Ui, cx: &mut PanelContext<'_>, model: ObjectId, step: ObjectId)`, drawn by the Rules panel and by Settings when a Supports step is selected; `pub(crate) fn pointed_rule(ctx: &egui::Context) -> Option<(ObjectId, u32)>`, the step and rule under the pointer; and in `support/mod.rs` `pub(crate) struct RePlace { pub step: ObjectId, pub item: u32, pub on_support: bool }` with `ask_re_place(ctx, Option<RePlace>)` and `asked_re_place(ctx) -> Option<RePlace>`. They are kept in the window's short-lived data, as `properties.rs` keeps the setting to fill in. Tasks 22 and 23 call them, so until then clippy calls the last three unused; that is the one finding this task may leave.

- [ ] A closed card: a grip, its place in the list, a plain sentence made from its values ("Medium tree on overhangs from 45°"), the number of its supports or "Nothing to support", on/off, copy, remove. An open card as in section 2.3; limits at their start are hidden behind "Add a condition"; "Lean up to" shows for Angled only.
- [ ] Cards are dragged to another place with the drag of `vulcan-ui/src/lists/steps.rs`. Every change is one command; a dragged number is one gesture.
- [ ] Type: the types of the step, then those of the library. "Edit type" opens its fields in the card, with "Save as a new type". A type that differs from its profile reads "Medium, changed".
- [ ] The list's drop-down above the cards: the lists, "Save as", "Profiles". A step whose rules differ from its list reads "Starting rules, changed".
- [ ] No model selected: "Select a model to support." No supports: "No supports yet" and [Add supports]. While the step runs: a bar with the share done and [Stop]. After a stop: [Run again]. `older_version`: "Made by an older version." and [Work it out again].
- [ ] Below the cards in Settings: Lift, Raft, Braces, May stand on the model, the layer thickness. For a later Supports step these are hidden and one line says "Lift, raft and braces are set by the first Supports step."
- [ ] The Profiles window gets Support types (rows as for a resin) and Rule lists (name, its rules as sentences, import, export, copy, rename, delete).
- [ ] Tests: `a_card_changes_its_rule` (open card 3, set the spacing to 3: the step's item 3 has 3 mm, one history entry); `a_dragged_card_changes_the_order`; `add_supports_fills_the_panel` (five cards after the button).

**Done when:** test `vulcan-ui` passes, and clippy but for those three.

---
## Wave 7

### Task 22: Supports in the 3D view

**Files:** `vulcan-ui/src/view3d/{mod,view,scene,picture,bars,drag,menu,tests}.rs`, create `vulcan-ui/src/view3d/supports.rs`; `src/vulcan-render` where a second colour per item or a mark needs it. **Read:** sections 2.1 steps 3, 6 to 9, 2.2, 6. **Skills:** `vulcan-codebase-view`, `desktop-ui:creative-editor-ux-design`.

- [ ] Bodies of role `Support` are drawn in `SUPPORT_COLOUR`, dimmed like the model while the step runs. Framing takes them in; Lay on face does not.
- [ ] Highlights are one second mesh, copied from the faces between `tree_ends` of the trees concerned: selected, pointed at (in the view or by a rule card), lost (red, a ball at the stored spot). It is made again only when that set of trees changes.
- [ ] In the Support workspace the rail holds Select, Add (S) and Brace; the bar shows Type and Shape for Add, Type for a selection. Picking: `pick::grab` on the ray against the model point the picture gives; the nearer one wins. A tip or its branch selects that support, a trunk or foot all supports it carries. Ctrl adds. A box selects by `pick::in_view`, also behind the model.
- [ ] Add: while the pointer is on the model a ghost shows, half see-through, or the refusal beside the pointer. A click runs `support.place` with the ghost's spot. Escape goes back to Select.
- [ ] Dragging a selected tip follows the surface, dragging a foot follows the plate, both as a ghost; the command runs once on release. The pointer never waits for the ghost.
- [ ] The three tools are the choices of one command, `view.support_tool` (keys V and S), limited to the workspace and built as `view.tool` is; `View3dUiMod::support_tool()` gives the choice. While `asked_re_place` holds something, a click on the model, or on a support when `on_support`, runs `support.re_place` and ends it; Escape ends it too. Brace: click two supports. Key B braces the two that are selected; it, Delete, M and N come from the commands.
- [ ] Islands: marks that face the viewer and keep their size, the current one larger; `next_island` moves the camera through `camera.go_to`. What is drawn joins the comparison that decides on a redraw.
- [ ] The right-click menu of a support: Remove, Type, Brace, Mirror.
- [ ] Tests (kittest, as the present ones): `a_click_adds_a_support_where_the_ghost_stands`; `a_box_takes_supports_behind_the_model`; `a_dragged_tip_is_one_edit`.

**Done when:** test `vulcan-ui` and `vulcan-render` and clippy `vulcan-render` pass; clippy `vulcan-ui` finds nothing in your files.

### Task 23: Islands, hand edits, states

**Files:** `vulcan-ui/src/support/mod.rs`, create `vulcan-ui/src/support/{islands,edits}.rs` with tests; `vulcan-ui/src/lists/{mod,problems,steps}.rs`, `vulcan-ui/src/preview/{mod,summary}.rs`, `vulcan-ui/src/{status,properties,app}.rs`. **Read:** sections 2.1 steps 6, 9, 10, 2.2, 2.7, 5. **Skills:** `vulcan-codebase-window`, `desktop-ui:creative-editor-ux-design`.

- [ ] Islands: "2 spots hold nothing up", a row each: layer, area, [Go to]. Below them the spots the rules could not reach, with the reason and [Go to]. None of either: "Every layer is held." While checking: "Checking layers, 40%" with the old rows dimmed. The tab's title carries the number.
- [ ] Hand edits: lost ones first, in red, with what was lost ("1 of 50"), [Re-place] and [Remove]; then in order: "Added, Medium", "Moved tip 1.2 mm", "Removed 12"; "moved 0.3 mm" with [Confirm]; on/off; a grip to drag. [Re-place] calls `ask_re_place`, on a support when the edit names one that is lost, else on the model; a line above the list says "Click the new place in the view." The same list shows in Settings for an Edit supports step.
- [ ] Preview's summary: "Strongest pull: layer 412, about 38 N, not calibrated for your printer" with [Show]; the cups of the plate's models.
- [ ] The status bar in the Support workspace: "183 supports, 4.1 ml". The step list shows the mark and button for `older_version`.
- [ ] Saving with lost edits opens a dialog: "2 hand edits lost their place. The print file will not have them." [Save anyway] [Show them] [Cancel].
- [ ] Tests: `a_lost_edit_comes_first_and_can_be_removed`; `go_to_brings_the_island_into_view`.

**Done when:** test and clippy `vulcan-ui` pass.

---
## Wave 8

### Task 24: The window joined, the whole way

**Files:** `src/vulcan-ui` where the parts do not fit together, `vulcan/tests/window.rs`, `vulcan/tests/serve.rs`. **Read:** sections 2 and 8. **Skills:** `vulcan-codebase-window`, `vulcan-codebase-view`.

- [ ] Go through section 2.1 with simulated input on the table with a pin, take a picture after each step, look at each, and mend what does not fit: focus, keys, texts cut off at 1280 x 720, light and dark theme.
- [ ] The status bar's hint for each of the three support tools, by `support_tool()`, beside those of the Prepare tools in `app.rs`.
- [ ] Test in `window.rs`: `supports_by_rules_and_by_hand_to_a_print_file`: add supports, change a rule, N to an island, add one by click, move a tip, tilt the model (edits held), save the project, open it (the step's time shows no new run), slice, save the file.
- [ ] Test in `serve.rs`: extend `the_whole_session_runs_over_mcp` with `support.add`, `support.place`, `read_supports` and `read_checks`.

**Done when:** test `vulcan-ui` and `vulcan`, clippy of both pass.

---
## Wave 9

### Task 25: End run and documents (session)

- [ ] Drive the real window over MCP through section 2.1 on models A, B, C and MultiBenchy (`reference-samples/`), with the starting rules. Record per model: supports, spots not reached, islands left, times. **Expected:** no island left on any of the four; hand edits held after a tilt and a repair. An island that stays is a bug in the code until shown otherwise.
- [ ] Take the four readings again on the finished program and compare them with the goals of section 4, the large job included.
- [ ] Compare one supported model's layers with those of another slicer's file by `compare_layers` where `reference-samples/` has one, to show that supports are drawn as any body.
- [ ] Pictures for the owner in `temp/m3/`: the workspace with rules, an open card, an island marked, a ghost, a lost edit, Preview with supports.
- [ ] `docs/PLAN.md`: take milestone 3 out. `docs/TODO.md`: tip strength by height, forces and sizes to be settled by test prints, what the readings left open. The state line in `.claude/CLAUDE.md`. The parent design's crate table gets `vulcan-support`. The four guides in `.claude/skills/`: `vulcan-codebase-graph` (items, spots, supports, saved results, the crate), `-cmd` (item and support commands, checks, ghost, key limits), `-view` (supports, highlights, marks), `-window` (workspace, cards, lists).
- [ ] The milestone report with the review of the session's own rules.

---
## Where this plan departs from the design

| Design | Plan | Reason |
|---|---|---|
| 4: a crate `vulcan-support`; says nothing of who uses it | `vulcan-graph` depends on it too | The description travels between steps beside the bodies and is saved with the project |
| 3.1: the split Place as copies have it | `own_place` also answers for one model with a Supports step, and the shared Place is the last one before that step | Today both need two models or more; a tilt after the supports would turn them with the model |
| 3.4, 4.6: results are saved, frozen steps keep theirs | A frozen step also keeps the role of each body and its description | Today freezing turns every body into a part |
| 2.8: a key already in use gives way | B and Delete keep both meanings: the support one in the Support workspace, the old one elsewhere | A key can be limited to a workspace with a small change; losing B and Delete would cost more |
| 5: peel force live, by model | Measured while slicing, for the whole plate | The film pulls on all models at once, and the place it is shown, Preview, shows a slice |
| 5: supported models are checked | Read as: visible models with a Supports step that is on | Checking every imported model would list hundreds of islands before anyone asked for supports |
| 3.2 as first approved: an edit of a support whose rule puts it elsewhere is lost | It follows to the nearest support a rule placed, within half the diagonal of the spacing, and shows as moved. Never to one that a hand added or moved, nor from one. This replaces "lost with `NoSupport`" in the tasks above | Approved by the running session: the roadmap says editing an earlier step keeps the hand edits, and a tilt lost every edit of a support that a rule had placed |
| 3.2: an edit names one support | Remove and change type may name several | Removing a box of 50 supports is one entry in the list, not 50 |
| 3, 11: types stand on the Supports step | Edit supports has its own list for types the rules do not have | Adding a type to the Supports step would run all rules again |
| 3: a second Supports step may follow | It takes lift, raft and braces from the first, and its own are hidden | A model has one raft and one lift |
| 4: a spot inside the ball of a standing support is held | An island is held only by a tip on the island itself | The ball reaches across gaps; an island beside a support would stay loose, and the milestone ends with none |
| 3.4: the project file keeps the results | The recovery copy keeps them too | After a crash the supports would otherwise be made again, by a newer program perhaps in another way |
| 4: one reading of the layers | A setting of the step says how thick those layers are; it starts at the plate's layer height | A step sees only its inputs and settings, not the plate |
| 2.5: lift 0 leaves the model on the plate; raft starts on | No raft when the lift is less than its thickness, and the step says so | The raft would grow into the model |
| 4: `buttress` is copied | Not copied, nor square grids, other feet, other rafts | No setting of the design turns them on |
| 7: rule commands in `support` | Items are added, set, moved and removed by `step.*_item` | The same seven commands serve rules, types, hand edits and the lists of later milestones |
| 2.7: Stop | The evaluator gets a stop per step, with [Run again] | It runs steps by itself and has no stop today |
| Parent 4.6: new faces carry the label of their surface | Not built | Up to this milestone only Import, Place and Repair come before supports; cut and boolean bring such faces in milestone 4 or later |
