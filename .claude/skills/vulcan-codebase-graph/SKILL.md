---
name: vulcan-codebase-graph
description: Use before reading, planning, writing or reviewing code under src/vulcan-graph/, src/vulcan-ops/, src/vulcan-shape/, src/vulcan-io/, src/vulcan-geom/, src/vulcan-task/, src/vulcan-resin/, src/vulcan-support/ or src/vulcan-profile/, or any work on Vulcan Slicer steps, supports, records, history, evaluation, linked copies, hollowing, drain holes, booleans, cuts, attachments, skins, painted areas, places on a surface, meshes and their repair, outlines, arranging, model file formats, layers, print files, machine and resin profiles, the project file or the worker pool. Says what lives where, the rules that bite and how to add a step.
---

# Vulcan codebase: graph, steps, shapes, meshes, layers, profiles and workers

None of these crates uses egui. Load `vulcan-codebase-cmd` for the commands that edit the graph.

## What lives where

| Crate | Holds |
|---|---|
| `vulcan-graph` | Records and history (`Document`, `Object`, `Editor`, `Transaction`, `History`), schemas (`Catalog`, `KindSchema`, `ParamSchema`, `ParamDef`, `Value`, `Unit`, `Message`), and the modules `scene`, `step`, `bodies`, `copies`, `frames`, `eval`, `project`, `working_folder`, `layout`, `history_list` |
| `vulcan-ops` | The step types (Import, Place, Repair, Hollow, Drain holes, Boolean, Cut, Other piece, Skin, Supports, Edit supports, Slice), what the shape steps share (`made`), the painted area as a setting (`paint`), `register`, `new_project` and the message texts `TEXTS` |
| `vulcan-shape` | Closed solids and their booleans (`solid`, on the Manifold library), `hollow`, `infill` patterns, `holes` and plugs, `plane` cut, `larger` (a cutter with clearance), `rebuild`, `distance` grids. It reads no records |
| `vulcan-io` | STL, OBJ, PLY, 3MF, AMF and FBX (`Format`, `read_models`, `write_models`), `read_stl`, `write_stl`, the mesh files (`MeshStore`), `write_beside`, `recycle` |
| `vulcan-geom` | `Mesh`, `MeshHash`, `Box3`, `weld`, `repair` (`repair`, `open_edges`, `flaws`), `hull` (`convex_hull`, `flat_areas`), `outlines` (`CutPlan`), `arrange` (`Footprint`, `arrange`), `surface` (`SurfaceTree`, `SurfaceCache`: rays and nearest points), `anchor` (finding a place on a surface again), `paint` (painted areas), `skin` (the texture and the refined mesh), `FaceSet`, camera types in `view` |
| `vulcan-resin` | `raster` (rings to `LayerRuns` pixels), `print` (`PrintSettings`, layer packing, `write_print`, one writer for each form, the reader `PrintFile`), `estimate` (time, resin), `compare` (two print files, pixel by pixel), `checks` (loose islands, overhangs, suction cups, peel force and the pull of each cell of the plate, read from drawn layers), `body` (the cured layers as one mesh) |
| `vulcan-support` | `SupportSet` (the description of all supports of a body: tips, trees, braces, results of rules and edits), `find` (spots that want support, and `Sheet`, an overhanging surface as a height map), `fins` (lines on sheets, walls, tines, feet), `rules` (`run`), `branch` (trees), `column` (heads, landings), `edit` (changes by hand), `mesher`, `pick`, `placed` (the model the supports meet) |
| `vulcan-profile` | `Profile`, `Library` (saved and built-in), `fields` (the settings of a machine or resin), `support` (those of support types and rules), `photon_p1_max`, `machines` (the other built-in machines), `start_values` (a resin to start from), `MachineValues` |
| `vulcan-task` | `Pool`, `Queue`, `Task`, `TaskContext`, parallel loops over fixed chunks |

Dependencies point one way. `ALLOWED_WORKSPACE_DEPS` in `scripts/check-crate-deps.mjs` is the table and `pnpm lint:crate-deps` enforces it.

## Model

- Everything in a project is a record (`Object`) of a kind, holding named `Value`s. Kind ids are in `scene`: `MODEL`, `GROUP`, `PLATE`, `FOLD`, `IMPORT`, `PLACE`, `SLICE`, `SUPPORTS`, `EDIT_SUPPORTS`, `HOLLOW`, `HOLES`, `BOOLEAN`, `CUT`, `OTHER_PIECE`, `REPAIR`, `SKIN`.
- A model names its last step. Each step names the one before it in its `input` setting. Read a chain with `scene::steps_of`; change it with `scene::insert_step` and `scene::remove_step`; ask `check_move_step`, `check_connect` or `check_parent` before a move or a link.
- Linked copies are models that name the first of their set in `copy_of` and share their steps, all but a last Place of their own (`copies`: `add_copies`, `separate`, and `hand_over` before the first model is removed).
- The plate of a new project (`new_project`) has a Slice step. It is `Work::OnCommand`: the evaluator leaves it alone and `slice.run` does its work. Its settings are the resin fields of `vulcan_profile::fields`.
- A fold is a `FOLD` record; a step names its fold in the `fold` setting. Which folds are open is view state, and so is which steps are templates (`view.templates`). Both are saved with the project.
- A template is a step the view draws faintly and unpickable beside the model. `Evaluator::update` takes the templates and holds their results as it holds those of shown steps.
- `Editor::edit` runs a closure over a `Transaction` and records it as one history entry. Edits that share a `GestureId` join one entry. History branches: undo followed by an edit keeps the old branch.
- `Evaluator` takes the document and the shown steps (`update`), runs shape steps on the pool, and takes results in on `pump`. Read them with `drawn`, `state`, `bodies`, `frames`.
- `Evaluator::parts` names a mesh that is not in memory (`MeshSource::Stored`) without reading it. `shape_key` tells one shape of a model from another, whatever its placement.
- `Bodies` is what flows between steps: meshes, each with a placement, a `BodyRole` and maybe a skin, the spare pieces, and the frame from imported coordinates to the plate. Roles: `Part` is printed; `Cavity` is a closed shell that faces inwards and takes a hollow out of the parts; `Infill` adds material inside a cavity; `Support`. A step that makes the shape anew passes the support bodies on (`made::passed_on`).
- `Bodies::supports` carries the `SupportSet` beside the meshes, in coordinates of its own with a placement. Edit supports changes the description and meshes it again; it never edits the support mesh.
- A step that `saves` (Supports) has its result written with the project (`SavedSupports`). Edit supports is worked out again on it. A project made by an older version keeps those supports, marked, until `step.update`.
- A tilt goes to the Place before the supports (`copies`, `stands_on_supports`), so the rules run again on the tilted model.
- Steps that change the shape (`SHAPE_KINDS` in `scene`) go before the support steps; `scene` refuses the other order.
- A project file is a ZIP written by `project::save` and read by `project::open`. `write_small_files` and `read_small_files` do the same for the working folder of a run (`WorkingFolder`).

## Changing the shape

- **Where a face came from.** `Mesh::origins` holds a number per face: 0 for the imported surface, else the `mark` of the step that made it (`scene::insert_step` sets it to the step's id). The bit `INSIDE` says the face lies on the wall of a hollow. `made::bodies` carries the numbers, and the skin, over to a result.
- **Places.** A `Value::Spot` holds a point, a facing and that face number. `anchor::find` looks for it on faces with the same number, so a place beside a new hole does not slide onto the hole's wall. `AnchorState`: `Held` (where it was put), `Moved` (found elsewhere within reach), `Lost` (nothing fits), `Partly` (some places of one stroke are found, some not). A step says how its places fared in `StepOutput::places`.
- **Spare pieces.** Cut (the other half) and Drain holes (the plugs) put what is no longer the model in `Bodies::spare`. Other piece takes it: the first own step of a second model that shares the steps before (`scene::split_off`), so one plane moves both halves. While the step it takes from leaves none, as when that is switched off, the second model is empty.
- **Reading another model.** A Boolean's second input is `InputFrom::Model`: the evaluator takes that model as it stands before its supports, placed relative to this one by `Frames::level`. For Subtract `scene::read_end` goes back over the Hollow and Drain holes steps at the end of the cutter's shape steps, so the socket is the same with them or without; Places and steps that are off are passed over, and any other step ends the way back. So a cut follows any change of the first holder's or the cutter's level frame; the commands put the cutter back (`vulcan-cmd`, `objects/cutters.rs`). A missing model fails the step. `check_reads` refuses loops; `scene::tools` names the models that are cutters.
- **Attachments** are settings of a model (`parent`, `attach`), not a step. `Frames` holds the model to its place on the parent (`attached_end`), and `Frames::level` leaves out what a supported parent raises it by.
- **Skin** changes no mesh: `Body::skin` describes it. Slicing, the checks and the support rules push the outlines (`outlines::CutPlan`); the view and export refine a copy of the mesh (`skin::refine::skinned`). Supports fades the skin out round its tips.
- **Painted areas** are a list of strokes and fills in the setting `paint` (Skin, Supports). `paint::find_paint` works them out on the mesh on each run.
- **Closed solids.** `solid::Solid::of` takes the bodies of one model and sorts their shells by how they lie; `pieces` gives back parts and cavities (`sort_shells`: a closed inward shell inside the part is a cavity). A step that needs a closed mesh wraps its work in `made::or_repaired`. A cutter of at most `EXACT_MOST_FACES` faces is made larger by a swept ball, a bigger one from a distance grid.

## Support fins

- A fin (`fins::Fin`) is an upright wall in `SupportSet::fins`: pieces of `Station`s between openings, and tines. Its sizes come from the `Group`'s `SupportType` (`tines`, `gap`, `tine_distance` and the tip and trunk sizes).
- `fins::lay` gives lines for sheets, `fins::stretches` where a wall can stand, `fins::build` the fin, `fins::settle_feet` the foot widths after fins change. Free room is `CHANNEL_MM`; piece lengths are bounded by `LONGEST_PIECE_MM`, `SHORTEST_PIECE_MM` (rules) and `SHORTEST_DRAWN_MM` (by hand).
- Trees, braces and later fins keep away from walls: `fins::busy` for the walls, `fins::walls` (an `Obstacle`) with `Placed::beside` for trunks and braces. Rebuild the obstacle after the fins change. Nothing stands on a wall or touches it.
- What a fin holds is its `fins::contacts`, points on the surface, the same meaning as for tips; `HELD_WITHIN` in `rules` times the spacing holds.
- A rule of fins (`rules`) lays fins under its sheets and grows trees under what they leave. Where a fin keeps a trunk from a listed place, the rules run once more with that tree grown first.
- A fin is named by the spots of its two ends; a ring (`edit::is_ring`) has both at one place and cannot be moved or mirrored. `edit` adds, moves, removes, retypes and `follow_fin`s. A drawn fin is straight seen from above.
- Offered for the rule kinds Islands, Overhangs and Painted (`vulcan_profile::support`). A support at one place takes `added_shape`, which has no Fin.

## Print files and machines

- `PrintSettings` is the one description every writer takes. `narrowed` turns it into what a form holds (`Holds`), to the safer side, and names what gave way (`LeftOut`). `without_place` lists the settings a form never holds: both forms of settings hide them.
- A writer implements `Form` (`print/form.rs`): `holds`, `picture_sizes`, `most_bytes`, `code` for one layer on a worker, `write`. Shared byte and field helpers are in `print/bytes.rs`.
- The movement between layers has two stages (`Moves::stages`), the one next to the layer first. The settings are named by stage ("lift speed stage 2", `fields`), and a second lift distance of 0 makes the whole movement one stage.
- `PrintFile::open` tells the form by the first bytes, never the ending. A broken file is an error, never a panic.
- Dates in a print file are fixed values.
- **Add a form:** a `Format` variant, its `Form` and its arm in `form_of`, its reader and arm in `PrintFile`, then the `file_type` choice in `fields`, its mapping in `vulcan-cmd` (`plate.rs`), and a test that writes and reads it back.
- **Add a machine:** one row of `MACHINES` in `vulcan-profile/src/machines.rs`. `Screen::pixels` is in the order the form takes (see its doc comment). A machine holds no exposures. The resin to start from is a row of `vulcan-profile/src/start_values.rs`, looked up by `machines::start` with the machine's print name; a printer without a row gets `OTHER_PRINTER`. `start_values` marks every value it sets to be checked and names its origin "Start values, not tested". A test lists the machines with long pixels by name.

## Exposures by part

- `print/times.rs`: `plan_times` gives each part its time for a `TimesWay` (`Second` holds two, kept in the order the parts come in); `TimePlan::hold_greys` turns `Grey` times into those of the greys the file holds. `Form::ways` says what a form can do.
- A layer has one whole picture and later pictures of what needs more light (`raster::later_picture`; `dimmed` for greys). Checks, figures, x-ray and the 3D body take the whole picture.
- Layers below `first_full_layer` (bottom and transition) are lit once. With no second time a file must not change: `every_form_is_written_as_it_was`.

## Rules that bite

- The cutting library (`manifold-csg`) answers a failed operation with a solid that carries a bad status, not with an error. Ask the status of every answer, as `evaluate` in `solid` does (it also honours a cancel), and turn an error into `ShapeError`.

- A step is a pure function: the same inputs and settings give the same bytes on any worker count. Anything random takes a saved seed. A step never changes its input.
- A result's key hashes the step type's id, `StepType::version`, the type's own settings, the input keys and the part of the placement that `ShapeStep::reads` declares. Anything a result depends on must be one of these. Raise `version` when the same settings would give another result.
- A shape step is given only the placement it declares in `PlacementUse`. The rest is applied to its result afterwards.
- The key has its own byte encoding, and a test holds a literal hash. Do not hash `Debug` text.
- Records refer to each other by `ObjectId`, never by position. A setting that lies on a surface is stored as an anchor, never as a triangle number. `Value::Spot` (a place and the way its surface looks) is that anchor; an edit whose spot no longer fits is reported in `EditResult` as lost, never dropped.
- A list a person edits (rules, support types, hand edits) is a `ParamType::Items`: each `Item` has a number that stays its own, a kind with a schema, and an on switch.
- The sliced body (`vulcan_resin::body`) is meshed from the cells of the same pixels as the print file. Its cells are larger than a pixel on a large screen (`Body::gaps_mm`), so a narrower gap does not show.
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
4. Nothing else is wired by hand for a built-in step: `StepMod` registers the kind, the evaluator gets the type from `Engine::new`, the Steps panel's "Add step" menu offers every `step.` kind that has an `input` except Slice, Boolean and Other piece, and the settings form is drawn from the schema. A step type from another mod goes in `EngineConfig::steps`, and that mod registers its kind.
5. Tests go in `<name>/tests.rs`, declared with `#[cfg(test)] mod tests;`.

## Add a shape step

1. Put new geometry in `vulcan-shape`, working on meshes and returning `Piece`s with their `FaceFrom`.
2. In the step's file use `made`: `kind` with `mark_def`, `input`, `shape_bodies`, `or_repaired`, `bodies`, `passed_on`, `failed`. Keep the frame and the supports' description of the input. Lengths are millimetres on the plate: declare `PlacementUse::Size` and use `StepCall::size`.
3. Add its kind to `scene` and to `SHAPE_KINDS`, the type to `register`, its texts to `TEXTS`.
4. A step that takes a link, a place or a list needs commands (`vulcan-cmd/src/shape`); a list a person edits is a `ParamType::Items`.

## Workers and timers

- Submit with `Pool::submit(queue, name, work)`. `Queue::Render` is for what the next picture waits for, `Interface` for what a panel waits for, `LivePreview` for what is on screen, `Background` for the rest. Dropping a `Task` cancels it.
- Time work with `vulcan_prof::scope!(GROUP, "crate.name")`; a crate declares its group with `vulcan_prof::group!`. Without the `profile` feature these are empty.

## Check

`node scripts/limited-cargo.mjs cargo test -p <crate>`, then `pnpm gate:commit`. The code graph in `graphify-out/` answers "what calls this": `graphify explain "StepType"`, `graphify affected "insert_step"`; refresh it with `graphify update .`.
