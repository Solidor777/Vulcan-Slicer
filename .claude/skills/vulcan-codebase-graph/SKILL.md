---
name: vulcan-codebase-graph
description: Use before reading, planning, writing or reviewing code under src/vulcan-graph/, src/vulcan-ops/, src/vulcan-io/, src/vulcan-geom/ or src/vulcan-task/, or any work on Vulcan Slicer steps, records, history, evaluation, meshes, the project file or the worker pool. Says what lives where, the rules that bite and how to add a step.
---

# Vulcan codebase: graph, steps, meshes and workers

None of these crates uses egui. Load `vulcan-codebase-cmd` for the commands that edit the graph.

## What lives where

| Crate | Holds |
|---|---|
| `vulcan-graph` | Records and history (`Document`, `Object`, `Editor`, `Transaction`, `History`), schemas (`Catalog`, `KindSchema`, `ParamSchema`, `ParamDef`, `Value`, `Unit`, `Message`), and the modules `scene`, `step`, `frames`, `eval`, `project`, `working_folder`, `layout`, `history_list` |
| `vulcan-ops` | The step types (Import and Place), `register` and the message texts `TEXTS` |
| `vulcan-io` | STL (`read_stl`, `write_stl`), the mesh file (`read_mesh`, `write_mesh`), `MeshStore` |
| `vulcan-geom` | `Mesh`, `MeshHash`, `Box3`, `weld::join_equal_corners`, camera types in `view` |
| `vulcan-task` | `Pool`, `Queue`, `Task`, `TaskContext`, parallel loops over fixed chunks |

Dependencies point one way. `ALLOWED_WORKSPACE_DEPS` in `scripts/check-crate-deps.mjs` is the table and `pnpm lint:crate-deps` enforces it.

## Model

- Everything in a project is a record (`Object`) of a kind, holding named `Value`s. Kind ids are in `scene`: `MODEL`, `GROUP`, `PLATE`, `FOLD`, `IMPORT`, `PLACE`.
- A model names its last step. Each step names the one before it in its `input` setting. Read a chain with `scene::steps_of`; change it with `scene::insert_step` and `scene::remove_step`; ask `check_move_step`, `check_connect` or `check_parent` before a move or a link.
- `Editor::edit` runs a closure over a `Transaction` and records it as one history entry. Edits that share a `GestureId` join one entry. History branches: undo followed by an edit keeps the old branch.
- `Evaluator` takes the document and the shown steps (`update`), runs shape steps on the pool, and takes results in on `pump`. Read them with `drawn`, `state`, `bodies`, `frames`.
- `Bodies` is what flows between steps: meshes, each with a placement and a `BodyRole`, plus the frame from imported coordinates to the plate.
- A project file is a ZIP written by `project::save` and read by `project::open`. `write_small_files` and `read_small_files` do the same for the working folder of a run (`WorkingFolder`).

## Rules that bite

- A step is a pure function: the same inputs and settings give the same bytes on any worker count. Anything random takes a saved seed. A step never changes its input.
- A result's key hashes the step type's id, `StepType::version`, the type's own settings, the input keys and the part of the placement that `ShapeStep::reads` declares. Anything a result depends on must be one of these. Raise `version` when the same settings would give another result.
- A shape step is given only the placement it declares in `PlacementUse`. The rest is applied to its result afterwards.
- The key has its own byte encoding, and a test holds a literal hash. Do not hash `Debug` text.
- Records refer to each other by `ObjectId`, never by position. A setting that lies on a surface is stored as an anchor, never as a triangle number; no step holds such a setting yet.
- Every physical value states its unit: lengths millimetres (`f64`, mesh corners `f32`), angles radians. `ParamType::Number` carries a `Unit`. The world is Z up and the plate lies on z = 0.
- A kind the program does not know is kept on load. A known kind is checked against its schema, so once a release has written projects, a setting added to a known kind also needs `VERSION` and `OLDEST_READER` raised in the project manifest, or an older program reports the file as damaged instead of newer.
- A file is deleted only into the recycle bin with `vulcan_io::recycle`, in tests too. Never call the `trash` crate directly: on Windows its use from threads that end kills the process.
- Loops over large data use `TaskContext::map_chunks` or `for_chunks_mut` and call `check()` so a cancel is honoured. No rayon.
- `weld::join_equal_corners` expects every index in range. The import job runs it on what `read_stl` returns, which is a triangle soup.
- Copied code keeps its copyright and licence lines and gets a row in `docs/PROVENANCE.md`.

## Add a step

1. Write `src/vulcan-ops/src/<name>.rs` with a type that implements `StepType`: `schema` (kind id `step.<name>`, label, its own `ParamDef`s), `version`, `inputs` (`InputDef`; the first is named `input`) and `work`.
   - `Work::Shape`: implement `ShapeStep` (`reads`, `run`). `run` gets a `StepCall` (settings, inputs, `MeshStore`, `TaskContext`) and returns `StepOutput` (bodies, a one-line `facts`, warnings) or `StepError`.
   - `Work::Placement`: implement `PlacementStep::matrix`; it runs at once and is never stored. `Place` is the example, `Import` the example of a shape step.
2. Add it in `vulcan_ops::register`. `StepTypes::add_kinds` then adds the settings every step has (name, colour, on, fold, node, version, frozen and the kept result) and one link per input; do not declare those yourself.
3. A new message needs a key `ops.<name>` and its English in `vulcan_ops::TEXTS` (the array length is part of its type).
4. Nothing else is wired by hand for a built-in step: `StepMod` registers the kind, the evaluator gets the type from `Engine::new`, the Steps panel's "Add step" menu offers every `step.` kind that has an `input`, and the settings form is drawn from the schema. A step type from another mod goes in `EngineConfig::steps`, and that mod registers its kind.
5. Tests go in `<name>/tests.rs`, declared with `#[cfg(test)] mod tests;`.

## Workers and timers

- Submit with `Pool::submit(queue, name, work)`. `Queue::Render` is for what the next picture waits for, `Interface` for what a panel waits for, `LivePreview` for what is on screen, `Background` for the rest. Dropping a `Task` cancels it.
- Time work with `vulcan_prof::scope!(GROUP, "crate.name")`; a crate declares its group with `vulcan_prof::group!`. Without the `profile` feature these are empty.

## Check

`node scripts/limited-cargo.mjs cargo test -p <crate>`, then `pnpm gate:commit`. The code graph in `graphify-out/` answers "what calls this": `graphify explain "StepType"`, `graphify affected "insert_step"`; refresh it with `graphify update .`.
