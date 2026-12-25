---
name: vulcan-codebase-graph
description: Use before reading, planning, writing or reviewing code under src/vulcan-graph/, src/vulcan-ops/, src/vulcan-io/, src/vulcan-geom/, src/vulcan-task/, src/vulcan-resin/, src/vulcan-support/ or src/vulcan-profile/, or any work on Vulcan Slicer steps, supports, records, history, evaluation, linked copies, meshes and their repair, outlines, arranging, model file formats, layers, print files, machine and resin profiles, the project file or the worker pool. Says what lives where, the rules that bite and how to add a step.
---

# Vulcan codebase: graph, steps, meshes, layers, profiles and workers

None of these crates uses egui. Load `vulcan-codebase-cmd` for the commands that edit the graph.

## What lives where

| Crate | Holds |
|---|---|
| `vulcan-graph` | Records and history (`Document`, `Object`, `Editor`, `Transaction`, `History`), schemas (`Catalog`, `KindSchema`, `ParamSchema`, `ParamDef`, `Value`, `Unit`, `Message`), and the modules `scene`, `step`, `copies`, `frames`, `eval`, `project`, `working_folder`, `layout`, `history_list` |
| `vulcan-ops` | The step types (Import, Place, Repair, Supports, Edit supports, Slice), `register`, `new_project` and the message texts `TEXTS` |
| `vulcan-io` | STL, OBJ, PLY, 3MF, AMF and FBX (`Format`, `read_models`, `write_models`), `read_stl`, `write_stl`, the mesh files (`MeshStore`), `write_beside`, `recycle` |
| `vulcan-geom` | `Mesh`, `MeshHash`, `Box3`, `weld`, `repair` (`repair`, `open_edges`, `flaws`), `hull` (`convex_hull`, `flat_areas`), `outlines` (`CutPlan`), `arrange` (`Footprint`, `arrange`), `surface` (`SurfaceTree`, `SurfaceCache`: rays and nearest points), `spot` (finding a place on a surface again), camera types in `view` |
| `vulcan-resin` | `raster` (rings to `LayerRuns` pixels), `print` (`PrintSettings`, layer packing, `write_pp1m`, the reader `PrintFile`), `estimate` (time, resin), `compare` (two print files, pixel by pixel), `checks` (loose islands, suction cups, peel force, read from drawn layers) |
| `vulcan-support` | `SupportSet` (the description of all supports of a body: tips, trees, braces, results of rules and edits), `find` (spots that want support), `rules` (`run`), `branch` (trees), `column` (heads, landings), `edit` (changes by hand), `mesher`, `pick`, `placed` (the model the supports meet) |
| `vulcan-profile` | `Profile`, `Library` (saved and built-in), `fields` (the settings of a machine or resin), `photon_p1_max`, `MachineValues` |
| `vulcan-task` | `Pool`, `Queue`, `Task`, `TaskContext`, parallel loops over fixed chunks |

Dependencies point one way. `ALLOWED_WORKSPACE_DEPS` in `scripts/check-crate-deps.mjs` is the table and `pnpm lint:crate-deps` enforces it.

## Model

- Everything in a project is a record (`Object`) of a kind, holding named `Value`s. Kind ids are in `scene`: `MODEL`, `GROUP`, `PLATE`, `FOLD`, `IMPORT`, `PLACE`, `SLICE`, `SUPPORTS`, `EDIT_SUPPORTS`.
- A model names its last step. Each step names the one before it in its `input` setting. Read a chain with `scene::steps_of`; change it with `scene::insert_step` and `scene::remove_step`; ask `check_move_step`, `check_connect` or `check_parent` before a move or a link.
- Linked copies are models that name the first of their set in `copy_of` and share their steps, all but a last Place of their own (`copies`: `add_copies`, `separate`, and `hand_over` before the first model is removed).
- The plate of a new project (`new_project`) has a Slice step. It is `Work::OnCommand`: the evaluator leaves it alone and `slice.run` does its work. Its settings are the resin fields of `vulcan_profile::fields`.
- `Editor::edit` runs a closure over a `Transaction` and records it as one history entry. Edits that share a `GestureId` join one entry. History branches: undo followed by an edit keeps the old branch.
- `Evaluator` takes the document and the shown steps (`update`), runs shape steps on the pool, and takes results in on `pump`. Read them with `drawn`, `state`, `bodies`, `frames`.
- `Evaluator::parts` names a mesh that is not in memory (`MeshSource::Stored`) without reading it. `shape_key` tells one shape of a model from another, whatever its placement.
- `Bodies` is what flows between steps: meshes, each with a placement and a `BodyRole`, plus the frame from imported coordinates to the plate.
- `Bodies::supports` carries the `SupportSet` beside the meshes, in coordinates of its own with a placement. Edit supports changes the description and meshes it again; it never edits the support mesh.
- A step that `saves` (Supports) has its result written with the project (`SavedSupports`). Edit supports is worked out again on it. A project made by an older version keeps those supports, marked, until `step.update`.
- A tilt goes to the Place before the supports (`copies`, `stands_on_supports`), so the rules run again on the tilted model.
- A project file is a ZIP written by `project::save` and read by `project::open`. `write_small_files` and `read_small_files` do the same for the working folder of a run (`WorkingFolder`).

## Rules that bite

- A step is a pure function: the same inputs and settings give the same bytes on any worker count. Anything random takes a saved seed. A step never changes its input.
- A result's key hashes the step type's id, `StepType::version`, the type's own settings, the input keys and the part of the placement that `ShapeStep::reads` declares. Anything a result depends on must be one of these. Raise `version` when the same settings would give another result.
- A shape step is given only the placement it declares in `PlacementUse`. The rest is applied to its result afterwards.
- The key has its own byte encoding, and a test holds a literal hash. Do not hash `Debug` text.
- Records refer to each other by `ObjectId`, never by position. A setting that lies on a surface is stored as an anchor, never as a triangle number. `Value::Spot` (a place and the way its surface looks) is that anchor; an edit whose spot no longer fits is reported in `EditResult` as lost, never dropped.
- A list a person edits (rules, support types, hand edits) is a `ParamType::Items`: each `Item` has a number that stays its own, a kind with a schema, and an on switch.
- A foot on the model needs the surface under its whole end (`stands_whole`), and a landing past an edge is refused. Every new way to land a support goes through `landing_within` or asks this too.
- Every physical value states its unit: lengths millimetres (`f64`, mesh corners `f32`), angles radians. `ParamType::Number` carries a `Unit`. The world is Z up and the plate lies on z = 0.
- A kind the program does not know is kept on load. A known kind is checked against its schema, so once a release has written projects, a setting added to a known kind also needs `VERSION` and `OLDEST_READER` raised in the project manifest, or an older program reports the file as damaged instead of newer.
- A file is deleted only into the recycle bin with `vulcan_io::recycle`, in tests too. The one exception, which the owner approved: the layer files of slices, in `WorkingFolder::slices`, are deleted for good. Never call the `trash` crate directly: on Windows its use from threads that end kills the process.
- Loops over large data use `TaskContext::map_chunks` or `for_chunks_mut` and call `check()` so a cancel is honoured. No rayon.
- `weld::join_equal_corners` expects every index in range. The import job runs it on every mesh `read_models` returns.
- `write_models` writes beside the file and renames, so a failed or stopped write leaves the file as it was. What a read leaves behind is listed in `ReadFile::not_read`.
- `Library::delete` and `Library::rename` return the old file for the caller to recycle, without the library locked.
- `Pool` clones its waker out of the lock and calls it without the lock.
- Copied code keeps its copyright and licence lines and gets a row in `docs/PROVENANCE.md`.

## Add a step

1. Write `src/vulcan-ops/src/<name>.rs` with a type that implements `StepType`: `schema` (kind id `step.<name>`, label, its own `ParamDef`s), `version`, `inputs` (`InputDef`; the first is named `input`), `makes` (`Carries`) and `work`.
   - `Work::Shape`: implement `ShapeStep` (`reads`, `run`). `run` gets a `StepCall` (settings, inputs, `MeshStore`, `TaskContext`) and returns `StepOutput` (bodies, a one-line `facts`, warnings) or `StepError` (`FailedAt` adds lines that show where).
   - `Work::Placement`: implement `PlacementStep::matrix`; it runs at once and is never stored. `Place` is the example; `Import` and `Repair` are shape steps.
   - `Work::OnCommand`: a command does the work. `Slice` is the example.
2. Add it in `vulcan_ops::register`. `StepTypes::add_kinds` then adds the settings every step has (name, colour, on, fold, node, version, frozen and the kept result) and one link per input; do not declare those yourself.
3. A new message needs a key `ops.<name>` and its English in `vulcan_ops::TEXTS` (the array length is part of its type).
4. Nothing else is wired by hand for a built-in step: `StepMod` registers the kind, the evaluator gets the type from `Engine::new`, the Steps panel's "Add step" menu offers every `step.` kind that has an `input` except Slice, and the settings form is drawn from the schema. A step type from another mod goes in `EngineConfig::steps`, and that mod registers its kind.
5. Tests go in `<name>/tests.rs`, declared with `#[cfg(test)] mod tests;`.

## Workers and timers

- Submit with `Pool::submit(queue, name, work)`. `Queue::Render` is for what the next picture waits for, `Interface` for what a panel waits for, `LivePreview` for what is on screen, `Background` for the rest. Dropping a `Task` cancels it.
- Time work with `vulcan_prof::scope!(GROUP, "crate.name")`; a crate declares its group with `vulcan_prof::group!`. Without the `profile` feature these are empty.

## Check

`node scripts/limited-cargo.mjs cargo test -p <crate>`, then `pnpm gate:commit`. The code graph in `graphify-out/` answers "what calls this": `graphify explain "StepType"`, `graphify affected "insert_step"`; refresh it with `graphify update .`.
