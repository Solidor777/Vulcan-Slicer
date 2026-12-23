# Milestone 0 Trials Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Answer milestone 0's five risky questions with measured numbers.

**Architecture:** Each trial is a throwaway program plus a judge script that knows the true answer another way. Only the results document and the design and roadmap edits last.

**Tech Stack:** Rust, Encrust, Python with numpy and scipy, winit 0.30, wgpu 30, UVtools.

**Spec:** `docs/superpowers/specs/2026-12-22-vulcan-slicer-design.md`; "Milestone 0" in `docs/PLAN.md`

## What the owner does, once

1. **Agree to the pass lines marked "Proposed"** in the table below.
2. **Pick the large job.** (Done, see Decisions.) Suggested: your saved job with the most layers. From one Chitubox scene, export the plate as one STL, supports included, and save the `.pp1m`. If that fails, pick a job whose STL already had supports. Copy both files to `reference-samples/large/`.
3. **Time that STL in Chitubox, twice,** with other programs closed. Note the time to open, slice and save, and the version.
4. **Leave the computer alone** when asked, for the timing runs. Trial 3 takes 10 minutes; keep its window visible.

Trial 1 can start without you. No test prints.

## Order, pass lines and what a failure changes

| Trial | Question | Pass line | If it fails |
|---|---|---|---|
| 1. Output (Tasks 2, 3) | Is Encrust's output right for the P1 Max? | **Proposed:** every settings difference has a known reason. Edges within 1 pixel of Chitubox's (the milestone 2 limit) at 99.9% of edge points, and never over 2. Size within 0.01% of the STL, about one pixel across the plate. UVtools opens the file and reads the same layers | Settings: fix them when copying. Shape: that part is not copied as it is, and design section 2 goes back to the owner |
| 2. Hand edits (Tasks 4, 5) | Do support tips survive changes to earlier steps? | From `PLAN.md`: every loss is reported, and at least 95% survive where the surface did not change. **Proposed:** the 95% holds for each model alone, and no tip jumps elsewhere | We design a guided re-placing tool before milestone 3 |
| 3. Queues (Task 6) | Do ordered queues keep the screen smooth while slicing? | **Proposed:** 99% of frames within 16.7 ms and none over 33 ms. 99% of render tasks start within 2 ms, none later than 8 ms | Try the two changes in Task 6. If both fail, design section 11 goes back to the owner |
| 4. Speed (Task 7) | How fast is fast enough? | None: this sets a target. **Proposed target:** slice and save the large job as fast as the faster of Chitubox and Encrust | If Encrust is the slower one, speeding up its slicing joins milestone 2 |
| 5. Booleans (Task 8) | Are the copied booleans strong enough? | **Proposed:** all clean cases right; at least 90% of broken cases right, the rest refused with an error, none silently wrong | Use Manifold, which needs CMake and a C++ compiler to build |

What could change the most comes first: copying Encrust at all, then milestones 1, 2 and 4.

**At the same time:** after Task 1, four lines can run together: Tasks 2 then 3, Tasks 4 then 5, Task 6, Task 8. Task 7 follows Task 2. Timing runs (Tasks 6 and 7) run alone, with no build going. Task 9 is last.

## Global Constraints

Each task's brief carries these rules and its table row.

- Trial code and downloads go in `temp/milestone-0/`, real models and print files in `reference-samples/`. Git ignores both, so reviewers read the folder, not a diff, and only Task 9 commits. Nothing goes in `src/`. Below, a path like `output/x` means `temp/milestone-0/output/x`.
- The repository is public: no real file name, user name or local path in a tracked file. Say "model A".
- Run commands from the repository root. Run cargo as `node scripts/limited-cargo.mjs cargo ... --manifest-path <file>`.
- Delete only with `trash`.
- Write only the checks the number needs. Lengths are in mm.
- Never change a pass line after seeing a result.
- Each trial ends with an `answer.md`: question, numbers, commands, pass or fail, limits. Mark each claim measured, read or inferred.

## Review Focus

- The comparison misses errors: Task 3 must first find a known size error.
- The tip judge passes anything: Task 5 feeds it a false sheet, which must fail.
- An edited mesh is wrong and the tips get the blame: Task 4 checks every edited mesh.
- The queues had too little work: Task 6 also runs one plain queue, which must be worse.
- A boolean gives a closed but wrong shape: Task 8 tests points against the undamaged shapes.

---

### Task 1: Set up

**Files:** Create `common/mesh.py`, `inputs.md`

**Produces**, with vertices float64 `(n,3)` and triangles int `(m,3)`:
- `read_stl(path) -> (vertices, triangles)`, identical corners merged; `write_stl(path, vertices, triangles)`
- `read_vmsh(path) -> (vertices, triangles, labels)`; `write_vmsh(path, vertices, triangles, labels)`. Little-endian: u32 vertex count, u32 triangle count, 3 f32 per vertex, 3 u32 per triangle, u8 label per triangle
- `is_closed(triangles) -> bool`: every directed edge occurs as often as its reverse
- `nearest(points, vertices, triangles) -> (distances, surface_points, triangle_numbers)`
- `inside(points, vertices, triangles) -> bool array`: winding number above 0.5

- [ ] **Step 1:** `git switch -c milestone-0`. Check tools: `rustc --version` (1.96 or newer), `python -c "import numpy, scipy"`, `UVtoolsCmd --version`, `trash --version`. If one is missing, ask.
- [ ] **Step 2:** Get Encrust:

```bash
git init temp/milestone-0/encrust
git -C temp/milestone-0/encrust fetch --depth 1 https://github.com/vvvlladimir/Encrust 47b062e85194ca59650fcbbeedf2f1d7c7034636
git -C temp/milestone-0/encrust checkout FETCH_HEAD
```

- [ ] **Step 3:** Build it: `node scripts/limited-cargo.mjs cargo build --release --locked -p encrust-cli --bin encrust --manifest-path temp/milestone-0/encrust/Cargo.toml`. Stay in the root: inside its folder Encrust asks for Rust 1.99.0, though its minimum is 1.96. Ask before installing another Rust. Below, `encrust` is `encrust/target/release/encrust`.
- [ ] **Step 4:** Write `mesh.py`. Check on a 10 mm cube: closed, but not with one triangle removed; the centre is inside; a point 1 mm above the top is outside and 1 mm away.
- [ ] **Step 5:** Choose files, copy them to `reference-samples/`, and list them in `inputs.md`:
  - **Job A:** a Chitubox `.pp1m` and its STL, where layers x layer height equals the STL height to within one layer (so no lift and no supports). Take the widest without mirror symmetry.
  - **Models A, B, C:** three closed STLs. A is mechanical with flat faces and B is curved, both under 100,000 triangles. C has over 1,000,000.

### Task 2: Trial 1, settings

**Files:** Create in `output/`: `pp1m.py`, `p1max.toml`, `resin.toml`, `fields.md`

**Produces:** `read_settings(path) -> dict[str, value]` (flat names); `layer_count(path) -> int`; `read_layer(path, index) -> uint8 array (8640, 11520)`, greys 0 to 15. The two `.toml` files, for Tasks 3 and 7.

- [ ] **Step 1:** Write `pp1m.py` from "The .pp1m format" in `docs/research/resin-formats-and-practice.md`; section 2.6 has the layer coding. Raise an error unless a layer totals 99,532,800 pixels.
- [ ] **Step 2:** Check the reader against UVtools: `UVtoolsCmd extract <job A> temp/milestone-0/output/uvtools -c Layers`. First, middle and last layers must be equal once our greys are multiplied by 17. Record and undo any whole-image turn or mirror UVtools applies.
- [ ] **Step 3:** Copy `assets/profiles/printers/anycubic-photon-p1-max.toml` from the clone to `p1max.toml`. Under `[display]` set `width_mm = 285.696` and `height_mm = 214.272` (pixels x 0.0248 mm). The design names only the width error.
- [ ] **Step 4:** Write `resin.toml` with job A's own values. The field names are in `MaterialProfile` in `encrust/crates/printer-profiles/src/material.rs`. The print file uses mm/s; Encrust uses mm/min.
- [ ] **Step 5:** Slice: `encrust slice <job A STL> --profile output/p1max.toml --material output/resin.toml --center --anti-alias --blur <job A blur_level> -o output/a.pp1m`, with full paths.
- [ ] **Step 6:** Compare every field of every JSON and binary entry except the layer images. List each in `fields.md` as same, different or only in one, with a reason. Accepted reasons: program name or version; a preview; an estimate; a value readers ignore, with the source. Anything else fails. Watch rest times: Encrust uses only light-off waits here.
- [ ] **Step 7:** `UVtoolsCmd print-properties output/a.pp1m`. Expected: no error, 11520 x 8640, `layer_count` layers. Repeat the Step 2 layer check on this file.

### Task 3: Trial 1, layer images

**Files:** Create in `output/`: `layers.py`, `answer.md`

**How layers are lined up.** The judge trusts neither slicer. It cuts the STL itself to get the true outline. For each file it finds one placement: quarter turn, mirror, sideways shift, and the height within a layer where the slicer cuts. Half a layer moves the edge of a 45-degree slope by one pixel. All layers share the placement, so a bad layer cannot hide.

**How anti-aliasing is told from shape.** Anti-aliasing and blur soften a straight edge but leave its half-grey line in place. If that line moved, the shape differs. If only the greys around it differ, that is anti-aliasing. Sharp corners and parts under 5 pixels wide are counted apart: blur moves the line there.

- [ ] **Step 1:** Write `true_outline(vertices, triangles, z) -> segments (n,2,2)` and `edge_points(layer) -> points (n,2)`. Edge points are where grey crosses 7.5 along rows and columns, interpolated, at 0.0248 mm per pixel.
- [ ] **Step 2:** Write `fit(path, stl) -> Placement` from 20 layers spread over the height. Keep the placement with the smallest median distance to the true outline. Try cutting heights in quarter-layer steps, one layer either way. Report the size error in X and Y as a percentage; do not correct it. If no placement fits, choose another job A.
- [ ] **Step 3: Prove the judge sees errors.** Slice job A again with Encrust's profile unchanged and fit it. Expected: about +0.07% in X and +0.13% in Y. If not, find out why first.
- [ ] **Step 4:** Fit job A's Chitubox file. A size error here suggests a shrinkage setting.
- [ ] **Step 5:** Move the STL so Encrust draws it on the same pixels and heights as Chitubox. Slice with the corrected profile, without `--center`. The leftover shift must be under 0.05 pixel. This file's size error is the one judged.
- [ ] **Step 6:** Compare all layers. Sort every differing pixel (more than one grey step) into **shape** (over 3 pixels from the true outline, or the two half-grey lines there are over 1 pixel apart) or **anti-aliasing** (the rest). Report edge distance at 50%, 99%, 99.9% and maximum, and pixel counts by kind. Look at the ten worst layers. One top layer more or less is noted, not failed.
- [ ] **Step 7:** Check that both files mirror the STL the same way. If not, the trial fails.
- [ ] **Step 8:** When the large job is there, repeat Steps 4 to 7 on 50 evenly spread layers. Write `answer.md`. Limit: this cannot show that the file prints well.

### Task 4: Trial 2, models, edits and the true answers

**Files:** Create in `anchors/`: `make.py`, `Cargo.toml`, `src/bin/edit.rs`, `truth.csv`

**Produces:** per model, `before.vmsh`, `tips.csv` (`tip,x,y,z`), `edits.json` and one `.vmsh` per edit (label 0 = the model's own surface, 1 = new). For all, `truth.csv` (`model,edit,tip,truth,x,y,z`), with truth `same`, `shifted` or `gone`.

True answers come from each edit's own numbers, before any anchor code exists. Task 5 must not change them.

- [ ] **Step 1:** Centre each model at x 142, y 107, starting 5 mm up. Get tip positions with `encrust estimate <stl> --supports medium --json`, list `contacts_at_mm` under `supports`. Move each tip to the nearest surface point; drop any over 0.1 mm away. Under 100 tips: choose another model. Over 300: keep an even 300.
- [ ] **Step 2:** Make eleven edits per model. The **centre tip** is the one with the most tips within 5 mm. Size each cutting edit to hit about 20% of tips.

| Edit | True answer |
|---|---|
| 1. Split each triangle in four, shuffle the order (Python) | all same |
| 2. Remove 10 single triangles that hold no tip, then `core_geometry::mend` | all same |
| 3. Drill an upright 64-sided hole at the centre tip (boolean) | inside the hole: gone |
| 4. Join a block around the centre tip and its neighbours (boolean) | inside the block: gone |
| 5. Cut off the bottom at the 20% tip height (boolean) | below the cut: gone |
| 6. Hollow to a 2 mm wall, `core_volume::hollow` | all same |
| 7, 8. Push in a dent of 5 mm radius at the centre tip, 0.3 and 2 mm deep (Python) | shifted if `nearest` puts the new surface over 0.05 mm from the old place; else same |
| 9. Scale to 102% (Python) | all same, at the scaled place |
| 10. Edits 1, 3, 5 in turn. 11. Edits 5, 3, 1 in turn | gone if any step removes it |

  Edits 2 to 6 are `edit <before.vmsh> <edits.json> <out folder>` in Rust. The booleans use `boolmesh`, at the commit in Encrust's `Cargo.toml`: `Manifold::<f64>::new_with_values` with 0 on every corner of the model and 1 on the cutter, then `compute_boolean`. A new triangle's label is `vals[hs[3 * triangle].prop]`, rounded. In edit 6, `Hollowed.cavity` triangles get label 1. For dents, first split nearby triangles to sides of 1 mm or less.
- [ ] **Step 3:** Write `truth.csv` in Python from `edits.json` and `nearest`. Edits 3, 4, 5, 10 and 11 need at least 10 gone and 50 same. If not, change 20% to 10% or 30%.
- [ ] **Step 4:** Check the edited meshes with `nearest`: every `same` tip lies within 0.01 mm of the surface at its true place (0.05 mm for dents), and no `gone` tip does. A failure is the edit's fault: record it for Task 8 and replace that edit.

### Task 5: Trial 2, the anchor rule and the count

**Files:** Create in `anchors/`: `src/bin/find.rs`, `judge.py`, `answers.csv`, `answer.md`

**The rule under test** (design section 4.6; the numbers are **Proposed**). An anchor stores a position and a direction. To find it again, take the nearest point on triangles facing within 30 degrees of the stored direction. Up to 0.05 mm away it is **held**. Up to 0.5 mm it is **moved**. Otherwise it is **lost**. If a step moves, turns or scales the model, the anchor first gets the same matrix. Rule **A** is as above. Rule **B** looks only at the model's own surface (label 0).

- [ ] **Step 1:** Write `store(before: &Mesh, tip: Vec3) -> Anchor` and `find(after: &Mesh, labels: &[u8], anchor: &Anchor, own_surface_only: bool) -> Answer`, where `Answer` is `Held(Vec3)`, `Moved(Vec3)` or `Lost`. Write `answers.csv`: `model,edit,tip,rule,answer,x,y,z,label`. This program must not read `truth.csv`.
- [ ] **Step 2:** Write `judge.py`, which shares no code with `find.rs`. It counts:

| True answer | Tip's answer | Counted as |
|---|---|---|
| same | held or moved, within 0.05 mm of the true place | survived |
| same | held or moved, elsewhere / lost | jumped / needless loss |
| shifted or gone | moved or lost / held | reported / **silent loss** |

  Every tip needs exactly one answer per edit and rule.
- [ ] **Step 3: Prove the judge can fail.** Give it a sheet that says "held, at the old place" for every tip. It must report silent losses.
- [ ] **Step 4:** Run the judge. Pass, for each model, under A or B: no silent losses, no jumps, and survived is at least 95% of same. Also report, unjudged: tips moved onto new surface; tips that differ between edits 10 and 11.
- [ ] **Step 5:** Write `answer.md`. If only B passes, milestone 1 needs surface labels.

### Task 6: Trial 3, queues and a smooth screen

**Files:** Create in `queues/`: `Cargo.toml`, `src/main.rs`, `src/pool.rs`, `numbers.py`, `answer.md`

**Interfaces:** `enum Queue { Render, Interface, LivePreview, Slicing, Background }`; `Pool::new(workers: usize, ordered: bool)`; `Pool::submit(&self, queue: Queue, task: Box<dyn FnOnce() + Send>)`. The pool logs each task's queue, submit, start and end. `ordered: false` makes it one first-come queue.

- [ ] **Step 1:** Write the pool. A free worker takes from the first queue that has work. Check: hold one worker busy, submit 10 slicing then 10 render tasks, release it; the render tasks start first.
- [ ] **Step 2:** Write slicing as pieces, using `core-slicer` and `core-raster` from the clone. Split the mesh into slabs of 16 layers. One piece cuts a slab to outlines (`PlaneSliceEngine::slice_at`); another draws and packs one layer. Encrust uses rayon, so give each worker its own one-thread pool (`ThreadPoolBuilder::num_threads(1).use_current_thread()`). Check: 20 layers match a cut of the whole mesh, pixel for pixel.
- [ ] **Step 3:** Write the window: 1920 x 1080, `PresentMode::AutoVsync`, the model turning once every 6 seconds, partly out of view. Each frame submits render tasks, one per 65,536 triangles, to find the visible groups of 128, and one interface task to build a progress line. The main thread waits for them, then draws.
- [ ] **Step 4:** Run `queues <mesh> --mode idle|ordered|single --seconds 60` on the large job (model C until it arrives), three times per mode, after 5 seconds of warm-up. Workers: logical processors minus one. Slicing starts over if it finishes early.
- [ ] **Step 5:** Report per run: frame time and render wait, at 50%, 99% and maximum; longest piece of each kind; layers per second. All three `ordered` runs must pass. If `single` is not clearly worse, the load was too light: use a larger model.
- [ ] **Step 6:** On a miss, try 4-layer slabs, then one worker kept for rendering. Write `answer.md`. Limits: no egui pass, and one fast computer.

### Task 7: Trial 4, speed

**Files:** Create in `speed/`: `time.ps1`, `answer.md`

- [ ] **Step 1:** With no build running, slice the large job with the Task 2 command and its two `.toml` files, into `speed/large.pp1m`. One warm-up run, then three timed with `Measure-Command`. Time `encrust inspect` on the same STL as the reading time.
- [ ] **Step 2:** UVtools must open the result, and the layer count must be within one of Chitubox's.
- [ ] **Step 3:** Compare Chitubox slice plus save with Encrust's total minus its reading time. List every run. Write `answer.md` with the target in seconds and layers per second.

### Task 8: Trial 5, booleans

**Files:** Create in `booleans/`: `Cargo.toml`, `src/main.rs`, `cases.py`, `judge.py`, `answer.md`

**How the true answer is known.** Broken meshes are damaged copies of good ones; the good one is the truth. A point is in "A minus B" when it is in good A and not in good B. The judge uses `mesh.py`, not Encrust.

- [ ] **Step 1:** Write `boolean-case <a.vmsh> <b.vmsh> <union|difference|intersection> <out.vmsh>`. It calls `core_volume::combine` and prints JSON: `voxel_mm` (empty when the cut was exact), `error`, `seconds`. One process per case. A crash, or over 120 seconds, counts as wrong.
- [ ] **Step 2:** Make 39 clean cases: 13 pairs x 3 operations. Ten made pairs: boxes crossing; boxes sharing a face; sharing an edge; one box inside another; identical boxes; boxes apart; box and 64-sided cylinder; two spheres; a 0.05 mm thin wall and a cylinder; two boxes with faces 1 degree apart. Three real pairs: models A, B and C, each with a cylinder through the middle.
- [ ] **Step 3:** Make 48 broken cases: 8 kinds of damage x 3 shapes (models A and B, and a made sphere) x union and difference with a clean cylinder. Damage: one triangle missing; a patch of 1% missing; corners unjoined and shifted by 0.001 mm; 5% of triangles flipped; 5% doubled; zero-area triangles on 1% of edges; two overlapping copies in one mesh (truth: both joined); a loose open sheet added inside.
- [ ] **Step 4:** Judge each with 500 fixed-seed points (100 for model C): half anywhere in the box, half 0.1 to 0.5 mm from an input surface. Skip points within 0.1 mm of a surface (0.4 mm when `voxel_mm` is set) or in a removed patch. **Right:** closed, and every point agrees. If the true answer is empty, an empty mesh or a "nothing left" error is right. **Refused:** an error. **Wrong:** anything else. Clean cases must also be exact. Prove the judge can fail: give it a union called a difference.
- [ ] **Step 5:** Write `answer.md`: right, refused, wrong and grid-rebuilt (rounded edges) per kind; model C times.

### Task 9: Results, design and roadmap

**Files:** Create `docs/research/milestone-0-results.md`. Modify the research index, the design, `docs/PLAN.md`, `.claude/CLAUDE.md`

- [ ] **Step 1:** Write the results from the `answer.md` files. Per trial: question, one-sentence answer, numbers against the pass line, method, limits, what changes. Follow `.claude/doc-truthfulness-rules.md`. Add it to `docs/research/README.md`.
- [ ] **Step 2:** Show the owner the results and the design changes. For a failed trial, wait for a yes before changing direction.
- [ ] **Step 3:** Update design sections 2 and 13 (boolean library), 4.6 (anchor rule), 6 (both screen sizes, other fixes), 11 (piece size, workers) and 15 (risks answered). Update `docs/PLAN.md`: remove milestone 0, and put the speed target in milestone 2. Update the state line in `.claude/CLAUDE.md`. Put any deferred work in `docs/TODO.md`.
- [ ] **Step 4:** `pnpm gate:commit`; every gate must pass. Commit with the repository's own identity, no session link.
- [ ] **Step 5:** Once the owner has read the results: `trash temp/milestone-0`.

## Decisions

The owner approved this plan on 2026-12-23 and gave the session authority to decide the rest.

- The pass lines marked "Proposed" stand as written.
- A support tip rides along when an earlier step moves, turns or scales its model. Task 9 adds this to the design.
- If the booleans fail, the same cases run through Manifold before any switch.
- Booleans with clearance wait for milestone 4.
- Job A and the large job are the same: a plate-filling job of 2829 layers whose STL and Chitubox file were already at hand. The two Chitubox timings are still the owner's to take; until then the speed target comes from Encrust alone.
- The judges use libigl (Python) for nearest points and winding numbers: it is a proven library and independent of Encrust.

Execution method: parallel, with one review of all trials at the end, as the owner asked.

## Lanes

| Lane | Tasks | Writes | Waits on |
|---|---|---|---|
| Output | 2, 3 | `output/` | 1 |
| Anchors | 4, 5 | `anchors/` | 1 |
| Queues | 6 | `queues/` | 1 |
| Booleans | 8 | `booleans/` | 1 |
| Speed | 7 | `speed/` | 2 |
| Results | 9 | tracked documents | all |

All lanes form one review group, reviewed at the end. Timing runs and heavy batches run one at a time.
