# Milestone 5, "Advanced resin": implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: use parallel-subagent-development with this plan's Lanes section. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a rule or a hand puts thin walls ("fins") under an overhang, joined to the model or a gap below it on tines; and a plate is saved in the file format of 65 resin printers instead of one.

**Architecture:** fins live in `vulcan-support` beside the trees: the finder hands out each overhang as a height map, `fins` lays lines on it, finds where they can stand and builds the walls. One set holds tips and fins; rules, hand edits, picking, raft and clearances learn them. In `vulcan-resin` one description, `PrintSettings`, goes through one narrowing and then to one writer per format behind a small trait. `vulcan-profile` gets the machines as a table. The rest follows the machine: the slice, the save dialog, the count of settings a file cannot hold.

**Tech Stack:** Rust 1.99.0 (edition 2024), egui 0.38.1, wgpu 30.0.2, rmcp 3.17, parry3d 0.31, glam 0.34. No new library: `zip`, `png` and `serde_json` are in `vulcan-resin` already.

**Spec:** `docs/superpowers/specs/2026-12-26-milestone-5-advanced-resin-design.md` ("the design"). Section numbers below refer to it. An implementer reads the sections its task names.

**Execution method:** parallel, owned by the running session

**The request it serves:** the owner asked for "Support fins for both SLA and FDM print" and said: "With tines off the fins should touch the model. With tines on, the spacing from the model should be a parameter." The file formats are the approved design's and the roadmap's. On newer Anycubic printers, reading resin settings from other files and the Phrozen Sonic Mini 8K S the owner said: "Sure we can do these."

**Approval:** approved on 2026-12-26 by the running session under the owner's standing instructions: every task traces to the owner's words or the roadmap, and the riskiest assumption is tried first (stop 1). The two stops are decided by the running session.

## Global Constraints

These go into every brief.

**Code**
- Crates live in `src/vulcan-*`. New files start with `// SPDX-License-Identifier: AGPL-3.0-only`. Only `vulcan-ui` and `vulcan` may use egui.
- Lengths are millimetres (`f64`; mesh corners and the description of supports `f32`), angles radians, times seconds. Each physical value states its unit in its name or doc comment.
- A step is a pure function: same inputs and settings, same bytes, on any worker count. The order of a `HashMap` never reaches a result. The same holds for a print file: dates in it are fixed values.
- Heavy work runs on `vulcan-task`, by `TaskContext::map_chunks` or `for_chunks_mut`. No rayon. Functions that loop over a mesh, layers or supports take `&TaskContext` and return `Err(Cancelled)` when stopped.
- Every public item has a doc comment. Comments describe the code as it is: no plan, task, date, past version or project document, also not in names and texts. Cite the source of each algorithm and why it was chosen.
- Test bodies live in sibling files: `#[cfg(test)] mod tests;` with the body in `<stem>/tests.rs`. A helper for tests is behind `#[cfg(test)]` or in a `tests/` folder.
- No lint is silenced. No dead code: a translated function that nothing calls goes.
- A text shown to a person is one plain sentence: a `Message` below the window, `define_texts!` in it. Changes to the project go through commands; a drag is one `GestureId`.
- Build paths with `std::path`. All runs on Windows, macOS and Linux. Delete files with `vulcan_io::recycle`, in tests too.
- No guard against input the product cannot send, no feature the task does not name, no reading of project or profile files that earlier milestones wrote (nothing is released). A print file made by another program is input the product can send: a broken one gives an error, never a panic.

**Sources**
- Fins: support-fins at commit `cdfa245`, MIT, "Copyright (c) 2026 gittrahan", paths inside its `web/`. File formats: UVtools at commit `56aa4622a3b6d5f413853ac95762675ca30e4290`, AGPL-3.0, `sn4k3/UVtools`. PrusaSlicer `e45e1e9d` and OrcaSlicer `1a61ffd3`, AGPL-3.0, for `.sl1` only. The session clones them into `temp/m5/sources/` before wave 1; they are read-only.
- Files are translated to Rust, not copied. A translated file starts with the AGPL line, then the source's own copyright line, then "Translated from <project> (<licence>)". One provenance row per file goes to `temp/provenance/task-<n>.md`: `| target | origin, path, commit, "changed" or "translated" | licence |`.
- Translate only what the task names. The design's table in section 3.3 lists what is left out.

**Working in the shared tree**
- Several agents work in this tree at once. Write only the files your task names. Commit nothing. Do not touch any `Cargo.toml` or `Cargo.lock`; if something is missing there, report it.
- Run cargo only like this, from the repository root, with your lane's letter in the folder and after `--cfg`, the same way every time so that the lane's own modules are seen:
  `CARGO_TARGET_DIR=target/lanes/a RUSTFLAGS="--cfg lane_a --check-cfg cfg(lane_a,lane_b,lane_c,lane_d)" node scripts/limited-cargo.mjs cargo test -p vulcan-support -j 2`
- Below, "test `crate`" means that command for that crate. Expected: exit code 0 and every test passing. "clippy `crate`" means the same form with `cargo clippy -p <crate> --all-targets -j 2 -- -D warnings -D missing-docs`; expected: exit code 0. A reading program is built and run with the same folder and flags.
- Keep the disk free; the owner asked for this. When your task is done, or you stop for another reason, run `cargo clean --target-dir target/lanes/<your letter>`. Look at the size of that folder after each build; past 30 GB clean it at once. Between builds it stays.
- Change an existing file in steps that each compile, since other lanes build on it at the same time. If a file of another lane does not compile, wait two minutes and try again; do not touch it.
- A line `#[cfg(lane_a)] mod x;` hides a module from the other lanes while it is written. The session adds and strips these lines. Leave them alone.
- Format with `rustfmt --edition 2024 <your files>`; `cargo fmt` would rewrite other lanes' files.
- No `grep`, `sed` or heredocs in the shell; use the Grep and Read tools. Delete with `trash`. Scratch files go in `temp/`.
- Before you write a test, run the new behaviour once end to end and put what it gave into your report. Then write the tests your task names, no more. Each fails without the code it covers.
- Models and print files stay in `reference-samples/`. No name, setting or value out of a print file goes into code, tests or documents.

## Review Focus

1. **A fin with Tines off is one piece with the model along its whole length**, on a level, a sloped and a round underside (Task 4). This is the owner's own sentence about the source's fault.
2. **Nothing under an overhang is dropped silently.** Where no fin can stand, a normal support does or the place is listed (Tasks 8, 13).
3. **Fins never trap resin:** 2 mm free between two walls and at every opening, no closed ring (Tasks 1, 8, 13).
4. **A file says what the person entered, or the person is told.** Every value that gives way in the narrowing is in the list the bar counts (Tasks 2, 14).
5. **Projects without fins give the supports they gave before.** The tests of the rules stay as they are (Tasks 1, 5, 8).

## Lanes

Review timing of every group: phase end.

| Task | Lane | Wave | Writes | Waits on | Group | Risky |
|---|---|---|---|---|---|---|
| 1 Lines of fins, the trial | a | 1 | `vulcan-support/src/{find*,fins*}`, the `Ask` literal in `vulcan-support/src/rules.rs`, `temp/m5/readings/lines/` | none | Fins | yes |
| 2 One description for all print files | c | 1 | `vulcan-resin/src/{print*,estimate*}`, `vulcan-resin/src/compare/tests.rs`, `vulcan-cmd/src/slice/{input,run,save}.rs`, `vulcan-cmd/src/{slice,plate}.rs`, `vulcan-cmd/src/profiles/tests.rs` | none | Files | yes |
| 3 Machines, and the fin sizes of a type | d | 1 | `src/vulcan-profile/src`, `vulcan-ui/src/profiles/{rows,mod}.rs` (names of the new groups) | none | Files | no |
| 4 The wall and its contact | a | 2 | `vulcan-support/src/{groups,set*,profile}.rs`, `vulcan-support/src/fins*`, every place outside that builds a `SupportType`, `SupportSet` or `RuleResult` or matches on `Shape` | 1, 3, stop 1 | Fins | yes |
| 5 Room beside fins, and their raft | b | 2 | `vulcan-support/src/{placed,clear,clearances,pad,raft}*`, `vulcan-support/src/column/room.rs`, the call of `raft` in `vulcan-support/src/mesher.rs` | stop 1 | Fins | yes |
| 6 Older Anycubic files | c | 2 | `vulcan-resin/src/print/anycubic*` | 2 | Files | yes |
| 7 `.goo` and `.prz` | d | 2 | `vulcan-resin/src/print/goo*` | 2 | Files | no |
| 8 Rules lay fins | a | 3 | `vulcan-support/src/{rules,mesher,fins}*`, `vulcan-ops/src/supports*`, `temp/m5/readings/time/` | 4, 5 | Fins | yes |
| 9 Picking and changing a fin | b | 3 | `vulcan-support/src/{pick,edit}*`, `vulcan-support/src/fins/straight.rs`, the caller of `pick::grab` in `vulcan-ui/src/view3d/supports.rs`, the arms for `Refused` in `vulcan-ops/src/edit_supports.rs` | 4, 5 | Fins | no |
| 10 `.ctb` | c | 3 | `vulcan-resin/src/print/ctb*` | 2 | Files | yes |
| 11 `.sl1`, and newer Anycubic | d | 3 | `vulcan-resin/src/print/{sl1*,pwsz*}`, `temp/m5/readings/formats/` | 2 | Files | yes |
| 12 The Edit supports step | a | 4 | `vulcan-ops/src/edit_supports*`, `vulcan-graph/src/project/manifest*` | 8, 9 | Fins | yes |
| 13 The check: fins hold what they claim | b | 4 | `vulcan-support/tests/`, `temp/m5/readings/holds/` | 8 | Fins | yes |
| 14 Slice, save and import by machine | c | 4 | `vulcan-cmd/src/{slice*,plate*,profiles*}`, the slice in `vulcan-cmd/src/control/json.rs` | 3, 6, 7, 10, 11 | Files | yes |
| 15 Commands for drawn fins | a | 5 | `vulcan-cmd/src/{supports*,session*}`, `vulcan-cmd/src/control*`, `src/vulcan-mcp`, one match in `vulcan-ui/src/view3d/supports.rs` | 12 | Fins | yes |
| 16 Printers in the window | c | 5 | `vulcan-ui/src/{profiles/,app*,invoke*,status*}`, `vulcan-ui/src/preview/summary.rs` | 14 | Files | no |
| 17 Rule cards and hand edits | b | 6 | `vulcan-ui/src/support/` | 15, 16 | Fins | no |
| 18 View: draw and change fins | a | 6 | `vulcan-ui/src/view3d/` | 15, 16 | Fins | yes |
| 19 The window joined, the whole way | a | 7 | `src/vulcan-ui`, `src/vulcan/tests/` | 17, 18 | Fins | no |
| 20 End run and documents | session | 8 | `docs/`, `.claude/` | all, reviews, full test run | Files | no |

Shared resources, one at a time, by the session: a timing run (the readings, Task 20) and the running Vulcan window (Tasks 19 and 20). Longest chain: 1, 4, 8, 12, 15, 18, 19, 20. The file lane needs nothing from the fin lane until Task 17, so it goes on while stop 1 waits.

| Stop | Where | Kind |
|---|---|---|
| 1 Reading 1: the share that fins hold | before Tasks 4 and 5 | stops this lane, waits for the running session |
| 2 Reading 2: time of the rules | before Task 12 | stops this lane, waits for the running session |

**Lines the session adds before each wave** (and strips to plain lines afterwards):

| Wave | File | Lines |
|---|---|---|
| 1 | `vulcan-support/src/lib.rs` | a: `pub mod fins` |
| 2 | `vulcan-resin/src/print.rs` | c: `mod anycubic`; d: `mod goo` |
| 3 | `vulcan-resin/src/print.rs` | c: `mod ctb`; d: `mod sl1` |
| 3 | `vulcan-support/src/fins.rs` | b: `mod straight` and its `pub use straight::straight` |

**After each wave the session:** strips the lane `#[cfg]`s; after waves 2 and 3 adds each new format to `print/form.rs`: the variant of `Format` with its doc comment, its arm in `form_of` and its arm in `reader::open`, as the task's "Handing over" line gives them; runs `cargo check --workspace --all-targets` and `cargo fmt --all`; after wave 1 also the tests of `vulcan-cmd` and `vulcan-ui`, since the list of machines grew; merges `temp/provenance/*.md` into `docs/PROVENANCE.md`; runs `pnpm gate:commit`; commits. After wave 7: one review over all groups, then `pnpm gate:push`, then Task 20.

## What the readings decide

Each reading program is a small cargo project of its own under `temp/m5/readings/`, outside the workspace, that uses the crates by path. The builder writes it and runs it on small shapes; the session runs it alone on the machine, on models A, B and C in `reference-samples/` (given as arguments, never named in a file).

| Reading | Written by | Taken | Rule |
|---|---|---|---|
| 1 The share of each broad overhang that fins hold, on A, B and C, written to `temp/m5/fin-share.md` | Task 1 | after wave 1 | At least half of the area of the broad overhangs on each model: go on. Below half on one: the session decides anew on section 3.3 before Task 4 |
| 2 Seconds and peak memory of the Supports step with the starting rules, their overhang rule set to Fin, against today's; seconds to cut the result; faces that are not closed | Task 8 | after wave 3 | Goal 3 s for each. Over it: the session puts one task on the slowest stage before wave 6. A shell that is not closed goes back to Task 4's code before Task 12 |
| 3 Seconds to draw and pack 300 layers of model A in each format, against `.pp1m` | Task 11 | after wave 3 | Goal: at most a quarter more for the whole slice. Over it: as reading 2, on that format's coding |
| 4 The three questions of section 7 on A, B and C | Task 13 | after wave 4 | Expected yes, yes, no. A place that fails is a fault of Task 8's code and is mended before wave 6 |
| 5 Seconds for one drawn fin of 30 mm on model C, 100 places | Task 12 | after wave 4 | Goal 16 ms. Over it: the session puts one task on it before Task 18 |

## Names every task relies on

These tables go into the briefs of Tasks 4 to 19.

**A fin** is an upright wall. Its **edge** is its top, seen from the side; its **line** is its middle seen from above. A **piece** is a part of a fin between two openings. An **opening** is a stretch of the line where no wall stands. A **tine** is a small upright cone between the wall and the model. A **sheet** is one overhanging surface as a height map.

**Sizes** come from the support type, by the table in section 3.1. **Held** means: a contact within 0.75 of the spacing (`HELD_WITHIN` in `vulcan_support::rules`).

**Free room:** `CHANNEL_MM = 2.0` between two walls, at an opening, and between the end of a wall and the model. `LONGEST_PIECE_MM = 30.0`. `SHORTEST_PIECE_MM = 6.0` by rule, `SHORTEST_DRAWN_MM = 2.0` by hand. All four in `vulcan_support::fins`.

**Settings:**

| Where | Setting |
|---|---|
| support type, group Fin | `tines`: yes/no, yes; `gap`: mm, 0.6, from 0.1 to 5; `tine_distance`: mm, 4, from 0.5 to 50 |
| rule kinds `islands`, `overhangs` and `painted` | `shape` gains `fin` |
| Edit supports, new item kinds | `add_fin`: `first`, `second` (spots), `type`; `move_fin`: `first`, `second` (they name the fin), `to_first`, `to_second` |
| Edit supports, `remove` and `set_type` | gain `fins`: a list of spots, two for each fin |
| machine, group Print file | `file_type`: `pwsz`, `anycubic`, `goo`, `ctb`, `sl1`, starts at `pwsz`; `file_ending`: text, `pp1m`, without the point; `file_version`: `1`, `516`, `517`, `518`, starts at `517`, read only for `anycubic` |

**Formats:**

| `file_type` | `Format` | Endings |
|---|---|---|
| `pwsz` | `Pwsz` | `pp1m`, `pp1`, `pm4u`, `pm7`, `pm7m`, `pwsz` |
| `anycubic` | `Anycubic { version: u32 }` | `pws`, `pw0`, `pwx`, `dlp`, `dl2p`, `pwmo`, `pm3n`, `pm4n`, `pwma`, `pwms`, `pmsq`, `pwmx`, `pmx2`, `pwmb`, `px6s`, `pm3`, `pm3m`, `pm3r`, `pm5`, `pm5s`, `m5sp` |
| `goo` | `Goo` | `goo`, `prz` |
| `ctb` | `Ctb` | `ctb` |
| `sl1` | `Sl1` | `sl1`, `sl1s` |

---

## Wave 1

### Task 1: Lines of fins, the trial

This is the first row of section 8: if fins hold too little, nothing else about them is worth building. The code stays; only the reading program is thrown away.

**Files:** `vulcan-support/src/find.rs` and `find/{detect,faces}.rs`; create `find/sheets.rs`, `find/sheets/tests.rs`, `fins.rs`, `fins/{lay,band,ways}.rs`, `fins/tests.rs`; in `rules.rs` only the `Ask` literal (`sheets: false`); `temp/m5/readings/lines/`. **Read:** sections 3.3, 3.4, 4, 8 (first row). **Source:** support-fins `fins/traced.js`; `draw.js` for the length of a drawn wall. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_support::find
pub const SHEET_CELL_MM: f32 = 1.0;
pub struct Sheet { pub first: [i32; 2], pub width: usize, pub heights_mm: Vec<f32> }  // one overhanging surface seen from below, row by row; first: the plate cell of the first entry; infinite where the surface is not
impl Sheet { pub fn cells(&self) -> impl Iterator<Item = Vec3> + '_;  // the middle of each cell at its height
    pub fn area_mm2(&self) -> f32; }
pub struct Ask { /* as now */ pub sheets: bool }                 // whether the surfaces are wanted besides the spots; only Overhangs and Painted have any
pub struct Finds { /* as now */ pub sheets: Vec<Vec<Sheet>> }    // for each ask, from the lowest surface up; empty when not asked for
// vulcan_support::fins; CHANNEL_MM, LONGEST_PIECE_MM, SHORTEST_PIECE_MM, SHORTEST_DRAWN_MM as in the names above
pub struct Line { pub sheet: usize, pub points: Vec<Vec3> }      // where a fin should run, on the surface; points at most 0.5 mm apart
pub fn lay(sheets: &[Sheet], spacing_mm: f32, task: &TaskContext) -> Result<Vec<Line>, Cancelled>;  // no line on a sheet that is too small
pub struct Stick { pub from: Vec3, pub to: Vec3, pub radius_mm: f32 }
pub struct Wall { pub from: Vec2, pub to: Vec2, pub half_mm: f32 }
pub struct Busy { pub sticks: Vec<Stick>, pub walls: Vec<Wall> } // the trunks and walls that stand already
pub struct Stretch { pub points: Vec<Vec3> }                     // a part of a line where a wall can stand
pub fn stretches(line: &[Vec3], size: &SupportType, shortest_mm: f32, busy: &Busy, placed: &Placed<'_>) -> Vec<Stretch>;
```

- [ ] **Sheets.** The finder already has each layer's overhanging pieces and joins them into faces (`Faces::add` gives each piece a number). For an ask with `sheets`, count for each face and each 1 mm cell the fine cells that overhang in it, over all layers, and keep the lowest layer's height. A cell belongs to the sheet when at least half of its fine cells do. The limits of height and area hold for sheets as for spots. The spots of every ask stay exactly what they are.
- [ ] **Kind** of a sheet (`shape` in the source): under `tinyArea` 12 mm2 no line; long and no wider than 10 mm (`bandHalf` 5) one line along its middle (`layBand`, `traceBandBranch`, `bandDistances`, `bfsBand`); everything else rows. Translate `heading`, the groups that share a direction (`groupOverlap` 0.15), `layArea`, `run`, `piece`, `fingers` with the source's own constants, which are lengths in millimetres. Its spacing is the rule's.
- [ ] Two changes against the source: one row always goes through the lowest cell; a ring gets lines all the way round, which `stretches` then opens (the source leaves a quarter of it free).
- [ ] **Ways down.** Look at a point of the line every 0.5 mm. A wall can stand there when an upright beam as thick as the trunk, from the plate to Head length under the surface, keeps Distance from model to every part (use `clear` with its `Beam`), when the first surface above the plate on that upright is the one the line follows, and when the wall keeps Distance from model to each stick and `CHANNEL_MM` to each wall in `busy`.
- [ ] A run of such points becomes a stretch. Its ends stay `CHANNEL_MM` from the model along the line. A run longer than `LONGEST_PIECE_MM` is cut into equal parts with openings of `CHANNEL_MM`; a closed ring gets at least two. Parts shorter than `shortest_mm` go.
- [ ] **The reading program** `lines`: takes model files, the lift (5 mm) and the raft of a new Supports step, the Medium type, spacing 4 mm, overhangs from 45 to 90 degrees. For each sheet of 12 mm2 or more it writes area, kind, number of stretches and the share of its cells within 0.75 of the spacing of a stretch; for each model the share over all of them, weighted by area; into `temp/m5/fin-share.md`. It calls `lay` and `stretches` with the stretches laid so far as `walls`.
- [ ] Tests, on shapes built in the test: `a_sheet_is_the_surface_seen_from_below` (a block 20 x 10 mm on a 5 x 10 mm post at its left end, underside at 8 mm: one sheet of 150 mm2 within 5 %, every height 8 mm within a layer); `rows_run_downhill_and_one_goes_through_the_lowest_place` (a plate 30 x 20 mm tilted by 30 degrees about its short axis, spacing 5: every line within 5 degrees of downhill, neighbours 5 mm apart within 0.5, one line within 0.5 mm of the lowest cell); `a_narrow_strip_gets_one_line_along_its_middle` (6 x 30 mm: one line, within 0.6 mm of the middle); `a_ring_is_never_closed` (a flat ring, 20 mm inside and 30 mm outside: every stretch at most 30 mm long, at least two openings of 2 mm); `a_wall_opens_where_the_model_is_in_its_way` (a post of 4 mm under the middle of the tilted plate: no point of a stretch nearer than 2 mm to it along the line). The existing tests of `find` and `rules` pass unchanged.

**Done when:** test and clippy `vulcan-support` pass; the reading program builds and has run on the tilted plate. The session then takes reading 1, which is stop 1.

### Task 2: One description for all print files

**Files:** `vulcan-resin/src/print.rs`, `print/{layers,reader,settings,scene}.rs`; create `print/form.rs`, `print/narrow.rs`, `print/pwsz.rs`, `narrow/tests.rs`; `print/tests.rs`, `compare/tests.rs`; the callers in `vulcan-cmd` named in the Lanes table. **Read:** sections 5.1, 5.2, 5.4. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_resin::print
pub enum Format { Pwsz }  // the form of a print file. Each later format adds its variant when its writer is there
pub struct FileKind { pub format: Format, pub ending: String }  // ending: lower case, without the point
pub struct PrintSettings { /* as now */ pub file: FileKind }
pub fn pack(index: u32, runs: &LayerRuns, screen: &Screen, file: &FileKind) -> PackedLayer;
pub struct Layers { pub path: PathBuf, pub facts: Vec<LayerFacts>, pub ends: Vec<u64> }  // ends: where each layer's code ends in the file
pub fn picture_sizes(file: &FileKind) -> &'static [[u32; 2]];  // takes the place of PREVIEW_SIZES
pub fn write_print(to: &Path, settings: &PrintSettings, layers: &Layers, pictures: &[Picture], step: &mut dyn FnMut(f32) -> bool) -> Result<(), PrintError>;  // takes the place of write_pp1m
pub enum PrintError { /* as now */ TooLarge }  // "This file would be larger than its format allows."
pub enum MoveSetting { Lift1, Lift1Speed, Return1Speed, Lift2, Lift2Speed, Return2Speed, RestBeforeExposure, RestBeforeLift, RestAfterLift }
pub enum LeftOut { BottomLayers, Move { bottom: bool, setting: MoveSetting } }
pub struct Narrowed { pub settings: PrintSettings, pub left_out: Vec<LeftOut> }  // in the order of the resin's settings: bottom before normal
pub fn narrowed(settings: &PrintSettings) -> Narrowed;
// inside print
pub(super) enum Moving { Full, BottomLift, Nothing }     // BottomLift: bottom layers have their own lift and lift speed, but share the return speed. Nothing: the printer moves by itself
pub(super) enum Resting { Each, OnePause, OneBeforeExposure, Nothing }  // OnePause: one for bottom and one for normal layers. OneBeforeExposure: one for all layers
pub(super) struct Holds { pub moving: Moving, pub second_stage: bool, pub resting: Resting, pub three_full_layers: bool }
pub(super) struct Job<'a> { pub settings: &'a PrintSettings, pub layers: &'a Layers, pub pictures: &'a [Picture], pub time_s: f64, pub resin_ml: f64 }  // settings: after narrowing
pub(super) trait WriteSeek: Write + Seek {}
pub(super) trait Form {
    fn holds(&self) -> Holds;
    fn picture_sizes(&self) -> &'static [[u32; 2]];
    fn most_bytes(&self) -> Option<u64>;                       // the largest file the form can address
    fn code(&self, index: u32, runs: &LayerRuns) -> Vec<u8>;   // one layer as it goes into the file
    fn write(&self, out: &mut dyn WriteSeek, job: &Job<'_>, step: &mut dyn FnMut(f32) -> bool) -> io::Result<bool>;  // false: stopped
}
pub(super) fn form_of(file: &FileKind) -> Box<dyn Form>;
```

- [ ] **Layer file.** The file of layers becomes the codes one after another with `ends` beside them, in place of a ZIP, so that every format can use it. For `Pwsz` a layer's code stays the ZIP of its one entry, and the writer moves that entry on without deflating it again. A finished `.pp1m` has the same bytes as before.
- [ ] `write_print` narrows, sums the codes and refuses with `TooLarge` before anything is written, then calls the form through `write_beside`. `pwsz.rs` holds what is left of `write_pp1m`; its `Form` holds everything, so nothing of a P1 Max is ever narrowed. `key_suffix` becomes the ending.
- [ ] **Narrowing**, in this order, and each value that gives way goes into `left_out` if it was not 0 and differs from what is written:
  - *No second stage* and its height above 0: the first lift becomes the sum of both, its speed and the return speed the slower of the two stages. Left out: `Lift2`, `Lift2Speed`, `Return2Speed`.
  - *`BottomLift`*: both return speeds become the slower one. Left out: the `Return1Speed` that is not written.
  - *`OnePause`*: the pause, kept in `rest_before_exposure_s`, is the sum of the three rests. Left out: `RestBeforeLift`, `RestAfterLift`.
  - *`OneBeforeExposure`*: the longer of bottom and normal for both; the rests before and after the lift become 0. Left out: the shorter one, `RestBeforeLift`, `RestAfterLift`.
  - *`Nothing`*, for moves or rests: all become 0. Left out: each.
  - *`three_full_layers`*: full bottom layers become 3 and the transition bottom plus transition less three, at least 0. Left out: `BottomLayers` when it was not 3.
- [ ] **Reader.** `PrintFile::open` tells the form by the first bytes, never by the ending: `PK` is a ZIP. What a file does not hold reads back as 0, an empty text or, for the smoothing of edges, on. `PrintFile` keeps its open form in an enum, not behind a trait object: a program that never asks for a layer then carries no code that reads one. The names of the ZIP's entries tell `Pwsz` from others.
- [ ] Callers: `SliceKey` gets `file`; `plate::print_settings` fills it with `Pwsz` and `pp1m` until machines name their own (a later task reads it from the machine); saving draws one picture for each of `picture_sizes`; the time in `SliceNumbers` comes from the narrowed settings.
- [ ] Tests: `a_pp1m_is_written_as_it_was` (the existing small job: the hash of the file equals the one the test printed before the change); `what_a_form_cannot_hold_gives_way_to_the_safer_side` (one description that uses every setting: bottom 6 + 4 layers, lifts 3 + 5 mm at 1 and 3 mm/s, returns 4 and 2 mm/s, rests 0.5, 1 and 2 s; normal lifts 2 + 4 mm at 2 and 5, returns 5 and 3, rests 0.2, 0.4 and 0.8 s; as a table over `Holds` that each lack one thing of the list above: the values written and the exact list left out; expected for `OnePause`: 3.5 and 1.4 s; for the fade: 3 full and 7 fading layers); `a_file_over_the_limit_is_refused_before_it_is_begun` (`ends` of 5,000,000,000 against a form with a limit of 4,294,967,295 bytes, both made in the test: `TooLarge`, no file there).

**Done when:** test and clippy `vulcan-resin` and `vulcan-cmd` pass.

### Task 3: Machines, and the fin sizes of a type

**Files:** `vulcan-profile/src/{fields,built_in,values,support,library}.rs`; create `machines.rs`, `machines/tests.rs`; the crate's existing tests; `vulcan-ui/src/profiles/{rows,mod}.rs` for the headings of the two new groups. **Read:** sections 2.3, 3.1, 5.3, 11. **Source:** UVtools `UVtools.Core/Printer/Machine.cs` and `PrusaSlicer/printer/*.ini`; `UVtools.Core/FileFormats/AnycubicFile.cs`, `MachineName`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_profile
pub enum Group { /* as now */ Fin, PrintFile }
pub struct MachineValues { /* as now */ pub file_type: String, pub file_ending: String, pub file_version: u32 }
pub fn maker(machine: &str) -> Option<&'static str>;   // of a machine that comes with the program: "Anycubic", "Elegoo", ...
pub fn file_endings() -> Vec<&'static str>;            // each ending the built-in machines use, once, in alphabetical order
```

- [ ] The settings of a type and of a machine, and the choice `fin` "Fin", as in the names above. Labels: "Tines", "Gap", "Tine distance"; "Type", "Ending", "Version". The labels of `file_type`: "Anycubic, newer", "Anycubic, older", ".goo", ".ctb", ".sl1". Help of Tines: "Small teeth hold the model. Without them the whole edge joins it: about 15 times the area, a stronger hold and a line to sand." Gap: "The distance between the wall and the model." Tine distance: "How far apart the tines stand; never farther than the fins."
- [ ] `shape` gets `fin` only for `islands`, `overhangs` and `painted`, last in the list. The starting rules stay as they are.
- [ ] `machines.rs` is a table: maker, name, name in print files, ending, version, pixels, screen in mm, height in mm. The names are "<maker> <model>", as "Elegoo Saturn"; the Photon P1 Max keeps its name and place and stays first and the starting machine. The others follow by maker, then name. All are mirrored, layers from 0.01 to 0.2 mm, limits of peel and cup as the P1 Max has. The help of Thinnest and Thickest layer gains: "Except for the Photon P1 Max, this range is ours, not the maker's."
- [ ] The rows are those of UVtools' list with these forms, and only those:
  - *Newer Anycubic*, 5: Photon Mono 4 Ultra `pm4u`, Mono M7 `pm7`, Mono M7 Pro `pwsz`, Mono M7 Max `pm7m`, P1 `pp1`.
  - *Older Anycubic*, 22, with the version: Photon S `pws` 1, Zero `pw0` 1, X `pwx` 1, Ultra `dlp` 516, D2 `dl2p` 517; Mono `pwmo` 516, Mono 2 `pm3n` 517, Mono 4 `pm4n` 517, Mono 4K `pwma` 516, Mono SE `pwms` 516, Mono SQ `pmsq` 516, Mono X `pwmx` 516, Mono X2 `pmx2` 517, Mono X 6K `pwmb` 516, Mono X 6Ks `px6s` 517; M3 `pm3` 516, M3 Plus `pwmb` 517, M3 Max `pm3m` 516, M3 Premium `pm3r` 517; Mono M5 `pm5` 517, M5s `pm5s` 518, M5s Pro `m5sp` 518.
  - *`goo`*, 8: Elegoo Mars 4, Mars 4 DLP, Mars 4 Max, Mars 4 Ultra, Mars 5, Saturn 3, Saturn 3 Ultra, Saturn 4. *`prz`*, 1: Phrozen Sonic Mini 8K S.
  - *`ctb`*, 26: Creality LD-002H, LD-002R, LD-006; Elegoo Mars, Mars C, Saturn; EPAX E6 Mono, E10 Mono, X1, X1K 2K Mono, X10, X10 4K Mono, X133 4K Mono, X156 4K Color; Peopoly Phenom, Phenom L, Phenom Noir, Phenom XXL; Phrozen Shuffle 16, Sonic 4K, Sonic Mighty 4K, Sonic Mini 4K; QIDI I-Box Mono, S-Box, Shadow5.5, Shadow6.0 Pro.
  - *`sl1`*: Prusa SL1 `sl1`, SL1S SPEED `sl1s`.
- [ ] Where the two lists differ, the printer file wins if its pixels come out square, otherwise `Machine.cs`: the Mars 4 DLP has 2560 x 1440 pixels, the SL1S a screen of 81 x 128 mm. The Mono X2 is 260 mm high in one and 200 mm in the other; take 200, which no model can pass by mistake.
- [ ] A comment at the table cites both lists and says that no value of it has been tried on a printer.
- [ ] Tests: `every_machine_is_a_valid_profile_and_only_the_listed_have_long_pixels` (65 machines, no name twice; width and depth of a pixel differ by less than 2 %, except for nine machines that both lists give longer pixels; each ending belongs to its type in the table of names); `the_starting_machine_stays_first` (Photon P1 Max, `pwsz`, `pp1m`, no maker missing for any); `only_rules_for_areas_offer_fins`; `a_type_starts_with_tines_and_a_gap` (yes, 0.6, 4 for Light, Medium and Heavy).

**Done when:** test and clippy `vulcan-profile` pass; `cargo check --workspace --all-targets` in the lane form gives exit code 0. In the report: tests of other crates that name the list of machines, for the session.

---

## Wave 2

### Task 4: The wall and its contact

**Files:** `vulcan-support/src/groups.rs`, `set.rs` and its tests, `profile.rs`, `fins.rs`; create `fins/{contact,tines,wall,foot}.rs`, `fins/tests/contact.rs`; outside the crate only what a new field or variant asks for: find them with the Grep tool, patterns `SupportType \{`, `SupportSet \{`, `RuleResult \{`, `EditResult \{`, `Shape::Tree`. **Read:** sections 3.1, 3.2, 3.4, 3.5. **Source:** support-fins `prop/contact.js`, `prop/pins.js`, `prop/sweep.js` (`sweep`, `ribbon`). **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_support
pub enum Shape { /* as now */ Fin }
pub struct SupportType { /* as now */ pub tines: bool, pub gap_mm: f32, pub tine_distance_mm: f32 }
pub struct Fin { pub ends: [Spot; 2], pub maker: Maker, pub group: u16, pub pieces: Vec<Piece>, pub missing_mm: f32 }
// ends: the places on the model that name the fin, imported; the first and the last point of its line. missing_mm: how much of the line has no wall, beyond the openings every long fin has
pub struct Piece { pub stations: Vec<Station>, pub tines: Vec<Vec3>, pub foot_mm: f32 }  // tines: where the middle of each meets the model. foot_mm: how thick the wall is at the foot
pub struct Station { pub sides: [Vec3; 2], pub top: Vec3 }  // sides: the model's surface over the left and the right side of the edge. top: the middle of the edge itself
pub struct SupportSet { /* as now */ pub fins: Vec<Fin>, pub fin_ends: Vec<u32> }  // fin_ends: where each fin's faces end in the mesh; the fins follow the trees
pub struct RuleResult { /* as now */ pub fins: u32, pub fin_layer_mm2: f32 }       // fin_layer_mm2: the most its fins add to one layer
pub struct EditResult { /* as now */ pub missing_mm: f32 }                         // for a drawn fin what Fin::missing_mm says, else 0
// vulcan_support::fins
pub fn build(line: &[Vec3], ends: [Spot; 2], maker: Maker, group: (u16, &Group), shortest_mm: f32, busy: &Busy, placed: &Placed<'_>) -> Option<Fin>;  // None: no part of it can stand
pub fn settle_feet(fins: &mut [Fin], groups: &[Group]);
pub(crate) fn shells(fin: &Fin, group: &Group, base: &Base) -> Mesh;  // plate coordinates, closed shells that overlap
pub(crate) fn footprint(fin: &Fin) -> Vec<Wall>;                      // at the foot, for the raft and for later fins
pub fn contacts(fin: &Fin) -> impl Iterator<Item = Vec3> + '_;        // the tines, or without them the stations' tops
```

- [ ] `moved` takes the pieces along; `drop_unused` counts the groups of fins as used. A set without fins saves and hashes as its fields say; nothing else of it changes.
- [ ] **Tines off.** The edge is Tip wide. At each station the wall's top follows the surface over its left and its right side and lies Tip depth above it, but at most half the thickness of the model there. So the edge joins the model over its whole length and width.
- [ ] **Tines on.** The top is Gap under the lowest surface within half the trunk's width of the station (`contourTop`, `lowerSag`, `settleTop`). Tines stand at both ends and between them at equal distances, at most Tine distance or the rule's spacing apart, whichever is smaller. A tine is a round upright cone: Tip wide at the model, widening by the same slope as the head, sunk 0.2 mm into the wall and Tip depth into the model. It stands only where rays up from its middle and from eight points of its rim meet the model within Gap plus 0.3 mm; where they do not, it moves along the edge by up to half its distance, as `pins.js` does, or is left out. A piece on which no tine stands is no piece.
- [ ] **Wall.** From the top down over Head length it widens from Tip to the trunk's width, and from there evenly to `foot_mm`. Without a raft it ends at the plate and a strip Foot wide and Foot height high lies under it as a shell of its own; with one it ends in the middle of the raft's thickness. A ring of corners at each station and a cap at each end close it.
- [ ] `settle_feet`: a fifteenth of the piece's greatest height, at least the trunk, at most Widest trunk; where two walls then stand less than `CHANNEL_MM` apart, both shrink evenly until they do, never under the trunk's width.
- [ ] Tests, each on a level block, a ramp of 30 degrees and a ball of radius 10, cut by `CutPlan` every 0.02 mm: `without_tines_the_edge_is_one_piece_with_the_model` (at 40 places along each piece the union of fin and model has one outline that holds both, from 0.05 mm under the surface to 0.05 mm above it); `with_tines_the_gap_is_free_and_each_tine_joins_both` (Gap 0.6: between the tines the free height is 0.6 within 0.05 mm; each tine is one outline with the wall below and with the model above; a 20 mm fin at distance 4 has 6 tines); `every_shell_is_closed_and_faces_outwards` (with and without a raft, by the volume and by each edge having two faces); `feet_grow_with_height_and_leave_the_channel` (45 mm high: 3 mm; two such fins 4 mm apart: 2 mm each).

**Done when:** test and clippy `vulcan-support` pass; `cargo check --workspace --all-targets` in the lane form gives exit code 0.

### Task 5: Room beside fins, and their raft

**Files:** `vulcan-support/src/{placed,clear,clearances,pad,raft}.rs`, `column/room.rs`; create `placed/tests.rs`, `raft/tests.rs` where the crate has none. **Read:** section 3.4. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_support::placed
pub struct Obstacle;  // walls that trunks and branches keep away from, though nothing may stand on them or touch them
impl Obstacle { pub fn new(mesh: Mesh, task: &TaskContext) -> Result<Obstacle, Cancelled>; }  // plate coordinates
impl<'a> Placed<'a> { pub fn beside(self, walls: &'a Obstacle) -> Placed<'a>; }
// vulcan_support::raft
pub(crate) struct Strip { pub from: Vec2, pub to: Vec2, pub half_mm: f32 }
pub(crate) fn raft(trees: &[SupportTree], strips: &[Strip], placed: &Placed<'_>, profiles: Option<Profiles<'_>>, base: &Base, task: &TaskContext) -> Result<Option<Mesh>, Cancelled>;
```

- [ ] With `beside`, every test of free room (`clear`, `pad_clear`, `pad_cut`, `column/room.rs`) also looks at the walls, with the same distance as to the model. Everything that asks where the model is does not: `surface_at`, `may_tip`, the search for a place to stand. A trunk that would land on a wall finds nothing below there and looks beside it. The answers kept in `Clearances` are for one `Placed`; its doc comment says that walls need new ones.
- [ ] Raft: Plate takes the corners of each strip into its hull. Strips treats each wall as a pad as wide as Foot, joined to the others by the same net. `profiles` may be `None`: a set can hold fins and no tree. The edge that leans stays.
- [ ] In `mesher.rs` change only the call of `raft`, with no strips; a later task hands them over.
- [ ] Tests: `a_trunk_keeps_its_distance_from_a_wall` (a wall 20 mm high beside a spot at 0.5 mm: the grown trunk stands `distance_mm` off, and stands where it did without the wall); `nothing_lands_on_a_wall` (a spot straight over a wall: the support bends or is refused, no foot on the wall); `the_raft_takes_walls_in` (one wall and no tree: a Plate and a Strips raft each cover its footprint; the mesh is closed). The existing tests of rafts and columns pass unchanged.

**Done when:** test and clippy `vulcan-support` pass.

### Task 6: Older Anycubic files

**Files:** create `vulcan-resin/src/print/anycubic.rs`, `anycubic/{tables,planes,tests}.rs`. **Read:** sections 5.2, 5.4, 11. **Source:** UVtools `UVtools.Core/FileFormats/AnycubicFile.cs`; `BitPlaneRle.cs` and `PixelPairRleCodec.cs` beside it. Not `AnycubicPhotonSFile.cs`, another, older form. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_resin::print::anycubic
pub(super) struct Anycubic { pub version: u32, pub on_off: bool }  // on_off: the ending is pws; a layer is 8 pictures of lit and dark
impl Form for Anycubic;
pub(super) struct AnycubicFile;                                    // an opened one: file, where each layer lies, how it is coded
pub(super) fn open(file: BufReader<File>, name: &str) -> Result<(PrintSettings, u32, AnycubicFile), PrintError>;
impl AnycubicFile { pub fn layer(&mut self, index: u32) -> Option<Vec<Run>>; }
```

- [ ] Holds: version 1: `BottomLift` (through the layer list), no second stage; from 516 `Full` with a second stage; all versions `OneBeforeExposure`. The version decides how many tables the file has (4, 5, 8, 9 or 11 in the source) and which fields each has.
- [ ] A layer is coded by `print::code::encode`, which writes `EncodePW0`'s code already; for `on_off` translate `EncodePWS` with 8 pictures. The layer list gives each layer its own exposure (`exposure_of_layer_s`) and lift (`moves_of_layer`). Pictures: 224 x 168, from 518 also 330 x 190, as 16-bit colours. `most_bytes` is 4,294,967,295.
- [ ] Weight is millilitres times density; the reader divides back and rounds to 0.01 g/ml when both are above 0. Texts the source fills from its own program name say "Vulcan Slicer".
- [ ] `open` reads versions 1, 515, 516, 517 and 518 with the magic "ANYCUBIC", offsets checked against the file's length. The machine's name comes from the Machine table, and is empty in version 1.
- [ ] Tests: `each_version_reads_back_as_it_was_narrowed` (a job of 12 layers of 64 x 40 pixels that uses every setting, in versions 1, 516, 517 and 518: `open` gives `narrowed(..).settings`, floats within 1e-4, and each layer the drawn pixels after rounding to 16 greys); `a_photon_s_layer_is_eight_pictures_added_up` (greys 0 to 255 in one row: read back within 32 of each, 0 stays 0 and 255 stays 255); `a_broken_file_is_refused` (cut off at half, and a layer list that points past the end: `NotAPrintFile`).

**Handing over:** in the report: variant `Anycubic { version: u32 }`, its arm in `form_of` (`on_off` from the ending) and in `open` (the eight bytes "ANYCUBIC").

**Done when:** test and clippy `vulcan-resin` pass.

### Task 7: `.goo` and `.prz`

**Files:** create `vulcan-resin/src/print/goo.rs`, `goo/{code,tests}.rs`. **Read:** sections 5.2, 5.4, 11. **Source:** UVtools `UVtools.Core/FileFormats/GooFile.cs`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_resin::print::goo
pub(super) struct Goo { pub differences: bool }  // whether a layer may code a pixel by its difference from the last; prz files may not
impl Form for Goo;
pub(super) struct GooFile;
pub(super) fn open(file: BufReader<File>, name: &str) -> Result<(PrintSettings, u32, GooFile), PrintError>;
impl GooFile { pub fn layer(&mut self, index: u32) -> Option<Vec<Run>>; }
```

- [ ] V3.0, numbers with the high byte first. Holds everything (`Full`, second stage, `Each`): use the mode in which each rest has its own field, not the single light-off delay. Lengths of both return stages follow the lifts: the second return is the slow one near the film, as `Moves` has it; check the order against the source's doc of `RetractHeight2`.
- [ ] A layer is `EncodeRle` with 256 greys, its magic byte and its checksum; the chunk kind of `useColorDifferenceCompression` only with `differences`. Each layer's own entry holds its exposure and moves. Pictures: 116 x 116 and 290 x 290, 16-bit. The name of the resin goes into `ProfileName`, cut to the field's length on a letter's edge. `FileCreateTime` is "2000-01-01 00:00:00". Light power is 255 for both. `most_bytes` is `None`.
- [ ] The reader takes both endings, since the file says nothing about its own; it reads all chunk kinds. Machine, resin name, density (weight by volume, rounded to 0.01) and every setting come back.
- [ ] Tests: `a_goo_file_reads_back_unchanged` (the job of 12 layers that uses every setting: settings within 1e-4, nothing left out, every pixel equal in all 256 greys); `a_prz_layer_holds_no_differences` (a soft ramp of greys: no chunk of that kind in the code, the same pixels back; the `goo` code of the same layer has one); `a_damaged_layer_is_noticed` (one byte changed: `None`).

**Handing over:** variant `Goo`, its arm in `form_of` (`differences` unless the ending is `prz`) and in `open` (the bytes of the source's magic after the version).

**Done when:** test and clippy `vulcan-resin` pass.

---

## Wave 3

### Task 8: Rules lay fins

**Files:** `vulcan-support/src/{rules,mesher,fins}.rs` and their tests; `vulcan-ops/src/supports.rs` and its tests; `temp/m5/readings/time/`. **Read:** sections 3.3 (step 6), 3.4, 4. **Skill:** `vulcan-codebase-graph`.

**Consumes:** `fins::{lay, build, settle_feet, shells, footprint, contacts, Busy}`, `Finds::sheets`, `Obstacle`, `Placed::beside`, `raft` with `Strip`s.

**Produces:**
```rust
// vulcan_support::fins
pub fn busy(set: &SupportSet) -> Busy;                                                   // the sticks of its trees, the feet of its fins
pub fn walls(set: &SupportSet, task: &TaskContext) -> Result<Option<Obstacle>, Cancelled>;  // None: the set has no fins
// rules::run and mesher::mesh keep their signatures. mesh() expects a Placed that stands beside walls(set)
```

- [ ] A rule whose group has `Shape::Fin`, Islands among them, asks for `sheets` besides its spots and gets two groups: its own for the fins, and the same with `Shape::Tree` for what they leave over.
- [ ] Order inside the rule: `lay` on its sheets; for each line `build` with `busy`, which grows by each new fin; a line whose every point a standing contact holds is passed over; `settle_feet`; new `walls` and with them a new `Clearances` and `Placed`; the contacts of the fins join `Standing` with the rule's spacing. Then the spots go through the rounds of today, which leave out what is held. What stands in none of them is listed as unreached, as today. Fins that came in with `start` are in `Standing` and in `walls` from the first rule on.
- [ ] A set without fins takes the path of today, with the same `Placed` throughout.
- [ ] The end of a fin gets its `Spot` by `tip_spot`, as tips do. `fin_layer_mm2`: for heights 1 mm apart the sum of length times thickness of the rule's pieces there; the largest.
- [ ] `mesh`: the fins' shells after the trees, with `fin_ends`; `raft` gets their footprints; braces keep clear of walls through `placed`.
- [ ] The Supports step: `rule` reads `fin`; `calmed` fades a skin out round each contact of a fin too, with half of Tip plus the margin; the facts say "9 fins, 4 supports, 2.1 ml", and as today without fins.
- [ ] **The reading program** `time`: a model file; the starting rules, then the same with `fin` on the overhang rule; prints for each the seconds of finding, laying, growing and meshing, peak memory, the count of fins, tips and unreached places, edges that do not have two faces, and the seconds `CutPlan` takes for model and supports at 0.05 mm.
- [ ] Tests: `fins_hold_a_ledge_and_supports_the_rest` (a ledge of 40 x 20 mm at 15 mm with a corner of 2 x 5 mm that a post cuts off: fins under the ledge, at least one tip in the corner, nothing unreached, every sheet cell within 3 mm of a contact); `a_later_rule_leaves_a_fin_alone` (a second overhang rule for tips over the same ledge: 0 tips); `trunks_and_fins_keep_apart` (tips first, then fins: every wall `distance_mm` from every trunk; fins first, then the Islands rule: the same); `one_and_eight_workers_give_the_same_fins` (the mesh hash and the saved set). In `vulcan-ops`: `the_step_counts_fins_and_supports` (the facts; a skin is smooth along a joined edge). The existing tests of the rules pass unchanged.

**Done when:** test and clippy `vulcan-support` and `vulcan-ops` pass; the reading program builds and has run on the ledge. The session then takes reading 2, which is stop 2.

### Task 9: Picking and changing a fin

**Files:** `vulcan-support/src/pick.rs`, `edit.rs` and their tests; create `edit/fin.rs`, `edit/fin/tests.rs`, `fins/straight.rs`; the one caller of `pick::grab` in `vulcan-ui/src/view3d/supports.rs`; in `vulcan-ops/src/edit_supports.rs` only the arms that `Refused::TooShort` asks for, beside `NoRoom`. **Read:** section 3.5. **Source:** support-fins `draw.js` (`drawnLine`). **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_support::pick
pub enum FinPart { End(usize), Middle }  // End: 0 or 1, the place in Fin::ends
pub enum Grabbed { Support(Grab), Fin { fin: usize, part: FinPart, along_mm: f32 } }
pub fn grabbed(set: &SupportSet, from: Vec3, direction: Vec3, slack_mm: impl Fn(f32) -> f32, beyond_mm: impl Fn(Vec3) -> f32) -> Option<Grabbed>;  // takes the place of grab, which becomes private
pub fn fins_in_view(set: &SupportSet, inside: impl Fn(Vec3) -> bool) -> Vec<usize>;
// vulcan_support::fins
pub fn straight(ends: [Vec3; 2], placed: &Placed<'_>) -> Vec<Vec3>;  // the line from the first place towards the second, on the surface, as far as the surface goes on
// vulcan_support::edit
pub enum Refused { /* as now */ TooShort }
pub fn find_fin(set: &SupportSet, ends: [Spot; 2], frame: &DAffine3) -> Option<(usize, f64)>;  // the fin whose two ends are there, in either order, and how far off the farther one is, mm
pub fn follow_fin(set: &SupportSet, ends: [Spot; 2], chosen: &[[Spot; 2]], frame: &DAffine3) -> Option<(usize, f64)>;
pub fn add_fin(set: &mut SupportSet, ends: [Spot; 2], group: Group, maker: Maker, model: &ModelParts, placed: &Placed<'_>) -> Result<usize, Refused>;
pub fn move_fin(set: &mut SupportSet, fin: usize, to: [Spot; 2], model: &ModelParts, placed: &Placed<'_>) -> Result<(), Refused>;
pub fn remove_fins(set: &mut SupportSet, fins: &[usize]);
pub fn set_fin_type(set: &mut SupportSet, fins: &[usize], size: &SupportType, placed: &Placed<'_>) -> Vec<(usize, Refused)>;
```

- [ ] `grabbed`: a ray meets a wall as a sheet of its thickness, with the slack of today. Of what it meets first the nearer wins, support or fin. The last 3 mm at each end of the line, or a third of a short one, are the end.
- [ ] `follow_fin` is `follow_tip` for two ends: first the fin at the ends; else, when they named a fin of a rule, the fin of the same rule whose two ends are nearest in sum, each within half the group's spacing, and that no other edit has chosen.
- [ ] `straight` is `drawnLine` for two points: a point every 0.5 mm, its height the surface nearest to the line between the two places; it stops where the surface jumps by more than 2.5 mm. The rest up to the second place is added to `missing_mm`.
- [ ] `add_fin` and `move_fin` use `straight`, `build` with `SHORTEST_DRAWN_MM` and `busy` without the fin itself, then `settle_feet`. Refusals: ends nearer than 2 mm `TooShort`; no part can stand `NoRoom`; no surface `NoSurface`. A refused change leaves the set as it was. `set_fin_type` builds the fin again on its own line, also a bent one.
- [ ] In the view the caller goes on with `Grabbed::Support` only.
- [ ] Tests: `a_ray_takes_the_end_or_the_middle_of_a_fin` (three rays; one that passes a trunk in front takes the trunk); `a_fin_is_moved_stretched_and_removed` (on the ledge: the middle by 5 mm, both ends follow; one end by 10 mm, the length grows by 10; removed: no fin and no group left); `an_edit_follows_the_nearest_fin_of_its_rule` (rows shifted by 1.5 mm at spacing 4: the same fin; by 2.5 mm: none); `a_fin_over_a_post_opens_there` (`missing_mm` is the post's width plus 4 mm within 1); `a_drawn_line_ends_where_the_surface_does` (over the rim of the ledge: `missing_mm` is the rest within 0.5 mm).

**Done when:** test and clippy `vulcan-support` pass; `cargo check -p vulcan-ui --all-targets` in the lane form gives exit code 0.

### Task 10: `.ctb`

**Files:** create `vulcan-resin/src/print/ctb.rs`, `ctb/{code,tests}.rs`. **Read:** sections 5.2, 5.4, 11, 12. **Source:** UVtools `UVtools.Core/FileFormats/ChituboxFile.cs`, `CtbRleCodec.cs`; `UVtools.Core/Operations/OperationCalculator.cs` (`LightOffDelayC`). **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_resin::print::ctb
pub(super) struct Ctb;  impl Form for Ctb;
pub(super) struct CtbFile;
pub(super) fn open(file: BufReader<File>, name: &str) -> Result<(PrintSettings, u32, CtbFile), PrintError>;
impl CtbFile { pub fn layer(&mut self, index: u32) -> Option<Vec<Run>>; }
```

- [ ] Version 3 only, with the tables that version has: header, two pictures (400 x 300 and 200 x 125, the source's 15-bit run code), print parameters, slicer info, machine name, layer list with its longer entries. No version 4 table and no notice text.
- [ ] Holds: `BottomLift`, no second stage, `OnePause`. The pause in the file is the narrowed pause plus the time of the move itself, by the source's formula; the reader takes that time off again, at least 0.
- [ ] Layers: 128 greys, scrambled with a key that is written openly in the header. The key is one fixed number in the code, with a comment that says why it is fixed: the same project gives the same file. Offsets over 4 GB go by the source's page number; `most_bytes` is `None`. Times and dates are 0.
- [ ] `open` takes versions 2 and 3 of the ctb magic number; version 4 and the encrypted form are `NotAPrintFile`.
- [ ] Tests: `a_ctb_file_reads_back_as_it_was_narrowed` (the job of 12 layers that uses every setting: settings within 0.01, each pixel within 2 greys, 0 and 255 exact); `two_files_of_one_project_are_equal` (byte for byte); `a_page_begins_after_four_gigabytes` (the function that turns a place in the file into page and offset, for 4,294,967,296 + 100: page 1, offset 100); `version_4_is_refused`.

**Handing over:** variant `Ctb`, its arms in `form_of` and in `open` (the magic number of the source, low byte first).

**Done when:** test and clippy `vulcan-resin` pass.

### Task 11: `.sl1`, and newer Anycubic

**Files:** create `vulcan-resin/src/print/sl1.rs`, `sl1/tests.rs`; `print/pwsz.rs`, `print/settings.rs`, `print/scene.rs`; create `pwsz/tests.rs`; `temp/m5/readings/formats/`. **Read:** sections 5.2, 5.4, 8 (the `.sl1` row), 11. **Source:** PrusaSlicer `src/libslic3r/Format/SL1.cpp`; OrcaSlicer, the same file and `src/libslic3r/SLA/` for the fade; UVtools `UVtools.Core/FileFormats/SL1File.cs` and `AnycubicZipFile.cs`. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// vulcan_resin::print::sl1
pub(super) struct Sl1;  impl Form for Sl1;
pub(super) struct Sl1File;
pub(super) fn open(zip: ZipArchive<BufReader<File>>, name: &str) -> Result<(PrintSettings, u32, Sl1File), PrintError>;
impl Sl1File { pub fn layer(&mut self, index: u32) -> Option<Vec<Run>>; }
// vulcan_resin::print::pwsz
pub(super) struct Pwsz { pub ending: String }  // the ending picks what the file calls the machine and the sizes of its pictures
```

- [ ] `.sl1`: a ZIP with `config.ini`, `prusaslicer.ini` with the values UVtools and the printer read, the pictures 400 x 400 and 800 x 480 under `thumbnail/`, and one 8-bit grey PNG a layer, stored without deflating again. Names inside follow the job: the file's stem. Holds: `Nothing` for moves and rests, `three_full_layers`. `numFade` is the narrowed transition. The creation time is a fixed value. No file of tilt settings.
- [ ] The picture lies as PrusaSlicer writes it for a screen in portrait. Work out from its code which corner of the plate is the first pixel, and say it in the comment.
- [ ] Newer Anycubic: read `AnycubicZipFile.cs` for what differs between `pm4u`, `pm7`, `pwsz`, `pm7m`, `pp1` and `pp1m` (the machine's keys, picture sizes, kind of layer image) and write that, as a small table by ending. For `pp1m` the bytes stay.
- [ ] **The reading program** `formats`: a model file and a layer height; draws 300 layers from the middle of the model on the P1 Max screen, packs them in every format of a list at its top (yours at first; the session adds the others after the wave), prints seconds for drawing, for packing and the bytes.
- [ ] Tests: `an_sl1_file_reads_back_as_it_was_narrowed` (settings; every pixel); `the_marked_corner_lies_where_prusa_puts_it` (one lit block at the plate's front left: its place in the PNG, against the place worked out from PrusaSlicer's code and written in the test); `each_newer_anycubic_ending_names_its_machine` (six endings: the suffix in the file, two pictures of the listed sizes, reads back unchanged).

**Handing over:** variant `Sl1`, its arms in `form_of` and in `open` (a ZIP with `config.ini`).

**Done when:** test and clippy `vulcan-resin` pass; the reading program builds and has run on a cube. The session then adds the variants and takes reading 3.

---

## Wave 4

### Task 12: The Edit supports step

**Files:** `vulcan-ops/src/edit_supports.rs` and its tests; `vulcan-graph/src/project/manifest.rs`; `temp/m5/readings/time/` gets a second program `drawn`. **Read:** sections 2.2, 3.5, 6. **Skill:** `vulcan-codebase-graph`.

**Consumes:** `edit::{find_fin, follow_fin, add_fin, move_fin, remove_fins, set_fin_type}`, `fins::walls`, `Placed::beside`, `EditResult::missing_mm`.

- [ ] The item kinds and settings of the names above. `fins` of `remove` and `set_type` holds two spots a fin and may be empty, as `spots` may now be; labels "Draw fin", "Move fin", "Fins". The step's version becomes 3; `VERSION` and `OLDEST_READER` of the project become 5.
- [ ] **Parts of an edit**, for `lost` and `taken`: of `add_fin` its two ends; of `move_fin` 0 the fin, 1 and 2 the places it goes to; of `remove` and `set_type` first the spots, then one part for each fin.
- [ ] A drawn fin: both ends on the surface within `HELD_MM` held, within `REACH_MM` moved, else lost with the reason, by `off_surface` as for tips. `missing_mm` goes into the result; a fin of which something stands is not lost.
- [ ] Trunks added, moved or grown again keep clear of fins: the `Placed` an edit works with stands beside `walls`; it is made anew only after an edit that changed a fin. `try_edit` and `try_adds` do the same and mesh the fins an edit changes as they mesh its trees: `Applied` names changed fins beside changed tips.
- [ ] Texts: "The two ends are too close together." (`TooShort`), "No fin stands here." (a name that finds none), "No wall can stand between these two places." (`NoRoom`).
- [ ] `drawn`: model C, 100 places on its overhangs, one `try_edit` of a 30 mm fin each; prints the median and the slowest.
- [ ] Tests: `a_drawn_fin_is_held_moved_or_lost` (a ledge; the model lowered by 0.03 mm: held; its surface 0.3 mm higher: moved by 0.3; its end cut away: lost, the reason no surface; after a tilt by 5 degrees held and rebuilt upright); `an_edit_of_a_rules_fin_follows_it` (Spacing 4 to 5: the removed fin stays removed; its neighbours stand); `a_trunk_added_beside_a_drawn_fin_keeps_clear`; `what_is_tried_is_what_is_made` (`try_edit`'s mesh equals the fin's shells after the step).

**Done when:** test and clippy `vulcan-ops` and `vulcan-graph` pass; `drawn` builds and has run on the ledge.

### Task 13: The check: fins hold what they claim

**Files:** create `vulcan-support/tests/fins.rs`, `tests/holds/{mod,shapes}.rs`; `temp/m5/readings/holds/`, which takes `tests/holds/mod.rs` in by `#[path]`. **Read:** sections 4, 7. **Source:** the source's test set for the five shapes' sizes. **Skill:** `vulcan-codebase-graph`.

**Produces:**
```rust
// tests/holds/mod.rs; uses only what vulcan_support, vulcan_geom and vulcan_task offer to all
pub struct Held { pub unheld: Vec<Vec3>, pub loose_contacts: Vec<Vec3>, pub in_the_air: Vec<Vec3>, pub narrowest_mm: f32 }
pub fn check(model: &ModelParts, sheets: &[Sheet], set: &SupportSet, supports: &Mesh, spacing_mm: f32, layer_mm: f64, task: &TaskContext) -> Result<Held, Cancelled>;
```

- [ ] Cut model and supports apart, every 0.05 mm, by `CutPlan`, on cells of 0.05 mm. Going up, a joined area of the two together is *carried* when it lies on the plate or over a carried one below it.
  - `unheld`: a cell of a sheet, not within 0.75 of the spacing of a place listed as unreached, with no contact (`fins::contacts` or a tip) within 0.75 of the spacing.
  - `loose_contacts`: a contact near which, within Gap plus 0.3 mm of height, no layer has a support area that is carried and joined to the model.
  - `in_the_air`: an area that lies over nothing, and is not within the spacing of a place listed as unreached.
  - `narrowest_mm`: the least free distance between two walls that are apart, over all layers above the foot, and across every opening.
- [ ] Tests, one for each of a low ledge, a ramp, a ball, a lying tube and a lying ring, with the rules lowest, overhangs as fins at 4 mm, islands, on Tines on and off: `unheld`, `loose_contacts` and `in_the_air` empty; `narrowest_mm` at least 1.95. One more: `the_check_sees_a_fault` (the ledge with one fin taken out of the mesh and the set, then out of the mesh alone: the first list, then the second, is not empty).
- [ ] A fault it finds is not yours to mend: name the shape, the place and the numbers in the report, and leave the test failing.
- [ ] The reading program: model files; the three lists' lengths and first ten places, `narrowest_mm`, and by `vulcan_resin::checks` the pockets and cups with and without supports.

**Done when:** test and clippy `vulcan-support` pass, or the report names each failure; the reading program builds and has run on the ball. The session then takes readings 4 and 5.

### Task 14: Slice, save and import by machine

**Files:** `vulcan-cmd/src/{slice,plate,profiles}.rs`, `slice/{input,run,save}.rs` and their tests; the slice in `control/json.rs`. **Read:** sections 2.1 (6, 7), 2.2, 5.1, 5.2, 5.4, 11. **Skill:** `vulcan-codebase-cmd`.

**Consumes:** `MachineValues::{file_type, file_ending, file_version}`, `narrowed`, `LeftOut`, `PrintFile`, `file_endings`.

**Produces:**
```rust
// vulcan_cmd::plate
pub fn left_out(document: &Document, plate: ObjectId) -> Vec<ParamName>;             // the resin settings in use that the machine's files cannot hold, in the order of the settings
pub fn left_out_of(machine: &Profile, resin: &Profile) -> Vec<ParamName>;            // the same for a resin as it is saved
pub fn file_ending(document: &Document, plate: ObjectId) -> Option<String>;          // of the plate's machine
pub fn tried(machine: &Profile) -> bool;                                             // whether files for it were compared with its maker's: true for pp1m only
// vulcan_cmd::slice
pub struct SliceNumbers { /* as now */ pub at_least: bool }                          // whether time_s leaves the printer's own moves out
```

- [ ] `print_settings` reads the machine's Print file settings. Share its body with `left_out_of`: one function over a machine profile and a way to look a resin setting up. `LeftOut` maps to the resin's setting names (`bottom_lift_2_speed` and so on).
- [ ] Another ending, type or version is another slice key: the slice is out of date with the reason of today, "the machine was changed".
- [ ] `slice.save`: the endings of its `path` are `file_endings()`. A path whose ending is not the machine's is refused before anything is written, with "This printer reads .{ending} files." `TooLarge` shows its own sentence.
- [ ] `profile.import` takes `json` and the endings of `file_endings()` without `sl1` and `sl1s`; everything but `json` goes to `resin_from_print`. The resin is called as asked, else as the file calls it, else as the file's stem. `edges` and the rest are set as today; what the file does not hold is 0 or empty and stays unfilled. Machine: a built-in or own one with that name in print files, as today.
- [ ] Control: the slice gives `ending`, `at_least` and `left_out` (names).
- [ ] Tests: `a_plate_is_saved_as_its_machine_reads_it` (one machine of each type, for `goo` the Elegoo Saturn 3, whose pixels are longer than wide: the lit pixels of a layer are 2 mm by 2 mm in its own pixels; a cube of 2 mm at 0.05 mm: sliced, saved, opened by `PrintFile`, 40 layers, exposure as entered; for the Elegoo Saturn a path ending in `.goo` gives the sentence and no file); `what_a_file_cannot_hold_is_counted` (a resin with two-stage moves and one rest of each kind on the Elegoo Saturn: exactly the names of `narrowed`; on the P1 Max none); `another_machine_makes_the_slice_old` (Photon M3 Plus to a copy of it with version 516); `a_resin_is_read_from_each_kind_of_file` (`goo`, `ctb`, an older Anycubic file, each written by the test: exposure, lifts and the machine are there; density is there; film and maker are empty; without a name in the file the resin is called as the file).

**Done when:** test and clippy `vulcan-cmd` pass.

---

## Wave 5

### Task 15: Commands for drawn fins

**Files:** `vulcan-cmd/src/supports.rs`, `supports/{hand,ghost,read}.rs` and their tests, `session.rs`, `control/json.rs`, `control/` where commands name supports, `src/vulcan-mcp`; in `vulcan-ui/src/view3d/supports.rs` only the arm that names the command of a ghost (`support.place_fin`, `support.move_fin`). **Read:** sections 2.1 (3 to 5), 2.2, 3.5. **Skill:** `vulcan-codebase-cmd`.

**Produces:**
```rust
// vulcan_cmd
pub struct SupportSelection { /* as now */ pub fins: Vec<[Spot; 2]> }
pub enum GhostAsk { /* as now */
    AddFin { first: Option<Spot>, from: DVec3, direction: DVec3, type_name: String, cut: Option<CutAway> },  // first: the place of the first click
    MoveFin { ends: [Spot; 2], part: FinPart, grabbed_at: DVec3, from: DVec3, direction: DVec3, cut: Option<CutAway> } }
pub struct SupportsInfo { /* as now */ pub fins: usize, pub fin_list: Option<Vec<FinInfo>> }  // fin_list: asked for together with the tips
pub struct FinInfo { pub ends: [Spot; 2], pub at: [DVec3; 2], pub type_name: String, pub maker: Maker, pub tines: usize, pub missing_mm: f32 }  // tines: 0 where the edge joins the model
```

| Command | Parameters | What it does |
|---|---|---|
| `support.place_fin` "Draw fin" | `model`, `first`, `second`, `type` | adds an `add_fin` and selects the fin |
| `support.move_fin` "Move fin" | `model`, `first`, `second`, `to_first`, `to_second` | adds a `move_fin`; a second move of the same fin changes the edit it has, as `support.move_tip` does |
| `support.select` | gains `fins`, a list of spots, two a fin | |
| `support.remove`, `set_type`, `mirror`, `re_place`, `confirm`, `remove_lost` | as now | work on the fins of the selection too; the mirror of a drawn or a rule's fin is an `add_fin` |

- [ ] Follow how the commands for tips are built: the same table of texts, `record`, `push_edits`, `follow_supports`, which keeps the selection on a fin that a rule laid anew by `follow_fin`. The mirror looks for room beside `fins::walls`.- [ ] `AddFin` without `first` shows a fin of `SHORTEST_DRAWN_MM` from the place under the pointer along the plate's X axis, so that a person sees where it would stand. With `first` it shows the whole fin and `Ghost::edit` holds the `add_fin`. `MoveFin` of an end moves that end to the place under the pointer; of the middle it shifts both ends by the way the pointer went since `grabbed_at`, and each lands on the nearest surface on its upright. `FinPart` comes from `vulcan_support::pick`.
- [ ] Control and MCP: `supports_json` gives `fins`, the fin list and, for each rule, `fins` and `fin_layer_mm2`, for each edit `missing_mm`; `"fin"` is a shape. No new tool in MCP: commands go through the one that runs them.
- [ ] Tests: `a_fin_is_drawn_stretched_moved_and_removed_by_commands` (each one undo step; after four undos the model has none); `the_faint_fin_is_the_one_the_click_makes` (the ghost's mesh equals the fin's); `mirror_and_delete_take_tips_and_fins_together`; `a_selected_fin_of_a_rule_stays_selected` (Lift from 5 to 8 mm); `the_answers_list_fins` (over control: two fins, one with `missing_mm`).

**Done when:** test and clippy `vulcan-cmd` and `vulcan-mcp` pass.

### Task 16: Printers in the window

**Files:** `vulcan-ui/src/profiles/{bar,rows,window,mod,tests}.rs`, create `profiles/machines.rs`; `vulcan-ui/src/{app,invoke,status}.rs` and their tests, `vulcan-ui/src/preview/summary.rs`; `src/vulcan/src/dialogs.rs` only if it filters by more than the endings it is given. **Read:** sections 2.1 (6, 7), 2.2, 2.3, 5.2, 5.3, 5.4. **Skills:** `vulcan-codebase-window`, `desktop-ui:egui-rust`, `desktop-ui:creative-editor-ux-design`.

**Consumes:** `vulcan_profile::maker`, `plate::{left_out, left_out_of, file_ending, tried}`, `SliceNumbers::at_least`.

- [ ] **Machine list** (`machines.rs`, used by the bar and by the Profiles window): a search field on top that has the focus when the list opens; then the Photon P1 Max; then the person's own machines under "Yours"; then a heading for each maker, in the library's order. Each entry shows its name and, weak and to the right, its ending with the point. The search looks in maker, name and ending, ignores case and takes the words in any order. Without a match: "Not here? Printers with encrypted files are not supported." Arrow keys and Enter choose. The list scrolls at 400 points high.
- [ ] **Bar:** when `left_out` is not empty: "{count} resin settings are not in .{ending} files", for one "1 resin setting is not in .{ending} files"; the hint names them by their labels, with "Bottom" and "Normal" where both exist, and for `.sl1` adds "The printer moves by its own settings. It counts three full bottom layers, then fades."
- [ ] **Profiles window:** a resin's rows that `left_out_of` names for the plate's machine carry a weak mark with the hint "Not in .{ending} files". A machine's page: group Print file; Version only for the older Anycubic type; under it, unless `tried`, the weak line "Files for this printer have not been tried on a real one." A support type's group Fin: Gap and Tine distance grey while Tines is off, with "Switch Tines on to use this."; under the group the weak line "Sizes not yet tried in resin".
- [ ] **Saving:** a picker opened for `slice.save` offers the plate's `file_ending` alone and suggests the project's name with it, in both places that ask (`app.rs` and `invoke.rs`); a name typed without an ending gets it. After saving, the status bar says "Saved. Files for this printer have not been tried on a real one." unless `tried`; then what it says today.
- [ ] The print time shows "at least" before it when `at_least` is set, in the summary and in the bar's hint.
- [ ] Tests with `egui_kittest`: `a_machine_is_found_by_part_of_its_name` ("satu 3" leaves Saturn 3 and Saturn 3 Ultra under Elegoo; "mars 5 ultra" gives the sentence); `the_bar_counts_what_a_file_leaves_out`; `the_save_dialog_offers_the_machines_ending` (Elegoo Saturn: `["ctb"]`, `name.ctb`); `gap_is_grey_without_tines`.

**Done when:** test and clippy `vulcan-ui` pass.

---

## Wave 6

### Task 17: Rule cards and hand edits

**Files:** `vulcan-ui/src/support/{cards,rules,edits,mod,tests}.rs`. **Read:** sections 2.1 (1, 2), 2.2, 2.3, 3.5. **Skills:** `vulcan-codebase-window`, `desktop-ui:egui-rust`, `desktop-ui:creative-editor-ux-design`.

- [ ] **Card:** Shape lists Fin for every rule; in Lowest points and Edges it is grey with the hint "Fins need an area. Use Islands, Overhangs or a painted area." With Fin chosen: Spacing reads "Fin to fin"; "Join earlier supports" gets the hint "Whether the supports that fill in may run into earlier ones."; Lean stays hidden; under Shape the weak line "Sizes not yet tried in resin".
- [ ] **The sentence of a card** with Fin: "9 fins, 4 supports. Fins add up to 41 mm2 to a layer." with the raised 2 as elsewhere in the window, numbers from `RuleResult`, singular forms for 1, whole square millimetres; without tips "9 fins." and the rest. The unreached places follow as today.
- [ ] The sizes of a type shown with the rules have the group Fin with the same greying as in the Profiles window; use the function of `profiles/rows.rs`.
- [ ] **Hand edits list:** "Draw fin", "Move fin", with the state in words; a fin with `missing_mm` above 0.5 adds "{length} mm of it has no room"; [Re-place], [Confirm], [Remove] as for supports. A click on an entry selects its fin.
- [ ] Tests: `fin_is_offered_only_for_areas`; `the_card_counts_fins_and_supports` (9 fins, 1 support, 40.6 mm2: "9 fins, 1 support. Fins add up to 41 ..."); `a_drawn_fin_that_lost_an_end_can_be_put_back`.

**Done when:** test and clippy `vulcan-ui` pass.

### Task 18: View: draw and change fins

**Files:** `vulcan-ui/src/view3d/supports.rs`, `view3d/supports/kept.rs`, `view3d/{bars,tests}.rs`; create `view3d/supports/fins.rs`. **Read:** sections 2.1 (3 to 5), 2.2, 2.3, 3.5. **Skills:** `vulcan-codebase-view`, `desktop-ui:egui-rust`, `desktop-ui:creative-editor-ux-design`.

- [ ] **Add tool:** Shape in its bar gains Fin. The first click takes the first place, and a small ring marks it; the second runs `support.place_fin`. Press, drag more than the click distance and let go does the same with the two places. Escape after the first click takes it back and stays in the tool; a second Escape leaves the tool as today. Another shape, another model or another tool forgets the first place. The bar says "Click where the fin begins" and then "Click where it ends".
- [ ] The faint fin is `AddFin`'s ghost, drawn as the ghost of a support; where nothing can stand its reason shows beside the pointer.
- [ ] **Selecting:** a click or a box takes fins and tips together (`grabbed`, `fins_in_view`), Ctrl adds and takes away as today. A chosen fin is marked by its faces (`fin_ends`) as chosen supports are, with a round handle at each end and one in the middle.
- [ ] **Dragging** an end or the middle asks `MoveFin`; letting go runs `support.move_fin` with the ghost's ends, one undo step. Delete, M and the menu's types work through the commands. The menu of a fin leaves out Brace and Move foot.
- [ ] A drawn frame never waits for a ghost.
- [ ] Tests in the crate's form: `two_clicks_draw_the_fin_that_was_shown` (one undo step; also by press, drag, release); `escape_takes_the_first_click_back`; `an_end_is_dragged_and_the_other_stays`; `a_box_takes_fins_and_supports`.

**Done when:** test and clippy `vulcan-ui` pass.

---

## Wave 7

### Task 19: The window joined, the whole way

**Files:** `src/vulcan-ui`, `src/vulcan/tests/{serve,window}.rs`. **Read:** the whole of section 2; sections 6, 7. **Skills:** `vulcan-codebase-window`, `vulcan-codebase-view`.

- [ ] Go through section 2.1 in the real window with a ledge the test builds, over control first, then by hand, and mend what does not fit together between the parts of Tasks 15 to 18. Report each thing mended. Ask the session for the window first: it is a shared resource.
- [ ] Look for what the milestone left behind: functions nothing calls, settings nothing reads, texts nothing shows.
- [ ] Tests in `serve.rs`, in the form of those there: `fins_hold_a_ledge_and_the_file_is_saved_for_an_elegoo` (rule to Fin, Tines off, one drawn fin, machine Elegoo Saturn, slice, save `.ctb`, read back by `PrintFile`; the island check finds none, the trapped-resin check none); `a_project_with_fins_opens_as_it_was_saved` (the same layers by hash; undo back to the import). In `window.rs`: `a_fin_is_drawn_and_deleted_with_the_pointer`.

**Done when:** test and clippy `vulcan-ui` and `vulcan` pass.

---

## Wave 8

### Task 20: End run and documents (session)

- [ ] Drive the real window over MCP through section 2.1 on models A, B and C: overhang rule to Fin, Tines off and on, Gap 0.6 and 1.5, a drawn fin, stretched, moved, removed; a tilt by 20 degrees; machine Elegoo Saturn; slice; save. **Expected:** no island, no pocket, no new cup; the drawn fin is found again or listed; with Tines off a layer picture just under the surface shows wall and model as one.
- [ ] Take readings 2, 3 and 5 again on the finished program and compare them with the goals of section 6.
- [ ] **UVtools, by hand:** one small job with every setting used, saved for one machine of each form and version: Photon S, Mono X (516), Mono X2 (517), M5s (518), Mars 5, Sonic Mini 8K S, Elegoo Saturn, SL1, Mono M7. For each: `UVtoolsCmd print-properties` gives the narrowed values, `UVtoolsCmd extract` the layers, and `compare_layers` finds no pixel that differs by more than the form's step of grey. Convert one file with UVtools from each form and read it back with `PrintFile`. A difference is a fault in our writer or reader until shown otherwise. For `.sl1` also compare `config.ini` key by key with one PrusaSlicer writes, if it runs here; else say that it was not done.
- [ ] Pictures for the owner in `temp/m5/`: fins under each of the three models, the joined edge and the tines close by, a drawn fin while it is stretched, the card, the machine list with a search, the bar's count.
- [ ] `docs/PLAN.md`: take milestone 5 out; fins for filament stay in milestone 7. `docs/TODO.md`: sizes of fins, the gap and every new printer to be settled by test prints; what section 12 leaves out; what the readings left open. The state line and the milestone's sentence in `.claude/CLAUDE.md`. The parent design's table of formats. The guides in `.claude/skills/`: `vulcan-codebase-graph` (sheets, fins, walls as obstacles, the forms of print files and how to add one, the machine table), `-cmd` (fin commands, the ending, settings left out), `-view` (drawing fins), `-window` (machine list, cards). `docs/PROVENANCE.md`: every translated file has its row and its licence line.
- [ ] `pnpm docs:api:rust`, then the full test run, then `pnpm gate:push` on a clean tree. **Expected:** exit code 0 for each.
- [ ] Empty `temp/m5/readings`, `temp/m5/sources` and `temp/provenance` with `trash`; `cargo clean` for each lane's folder.
- [ ] The milestone report with the review of the session's own rules. It says plainly: no fin and no file of a new printer has been tried on a printer.

---

## Where this plan departs from the design

| Design | Plan | Reason |
|---|---|---|
| 1, 5.3: 58 more machines; 11: five newer Anycubic printers and the Sonic Mini 8K S | 64 more machines, 65 in all | Section 11 was added later |
| 1, 5, 6: readers are for tests and the comparison only | What reads settings from `.goo`, `.ctb` and older Anycubic files is in the program | Section 11 wins, as it says |
| 6, 11: what reads layers stays in tests and the example | `PrintFile::layer` stays a public function of `vulcan-resin` that nothing in the program calls, as today for `.pp1m` | A feature switch would be a second way to build the crate. Nothing calls it, so the linker leaves it out; an enum instead of a trait object makes sure of that |
| 11: resin settings from three kinds of file | The settings of `.sl1` can be read by the same function, but Import does not offer it | One function opens all forms; the owner did not ask for `.sl1` here |
| 5.2: what each file holds, with "in one pause" and "as one fade" | One rule for what is counted: a value counts when it is not 0 and differs from what is written | The count must mean the same in every format |
| 5.2: rests that share a field are added | Older Anycubic files have one rest, before exposure; the rests round the lift are left out and named, not added | The design's own table says they are not held. A rest at the top of the lift does not serve at the bottom |
| 11: plain `.ctb` is read | Versions 2 and 3; version 4 is refused as not readable | Section 12 keeps version 4 out until the owner says otherwise |
| 5.3: the hint of a machine says that its layer range is ours | The help of the two settings says it for all machines but the P1 Max | A help text belongs to a setting, not to one profile |
| 2.3: the machine list is grouped by maker | The maker comes from the built-in table; a person's own machines stand under "Yours" | No setting for a value that only sorts a list |
| 5.3: UVtools' list gives the values | Screens of two machines and the height of one come from the other of its two lists | The two lists differ; pixels that are not square would stretch every print |
| 3.3: the area as one height map for each surface | Cells of 1 mm | The source works on such cells; a wall is about 1 mm thick |
| 3.3: cut at 30 mm | Also for drawn fins, with openings of 2 mm | Section 3.5 says so; the width is that of section 4 |
| 3.4: neighbouring foot strips may run together | Allowed; only walls keep 2 mm | As the design says; section 4 asks for free room between fins, so the check starts above the foot |
| 5.3, as first planned: every machine has square pixels | Nine have longer ones | Both of the source's lists give them so. Slicing for one of them is tested with saving |
| 2.1: "Before each click the fin is shown faintly" | Before the first click a fin of 2 mm | One place gives no line; the shortest fin shows where it would stand |
| 3.5: move by dragging the middle | Both ends move by the same way and land on the surface above or below | Two ends cannot follow one pointer in any other way that keeps the line |
| 7: "holds what it claims" on five models and on A, B and C | The five in the crate's tests; A, B and C by a reading program with the same code | Models A, B and C are not in the repository |
| 8: the first task lays lines only | It also builds what the lines need and keeps it: height maps, layout, ways down | The trial would otherwise be written twice |
| 7: UVtools at the end | Nine files, one for each form, version and way of coding | One small job in each proves the form; 65 machines differ only in numbers |
