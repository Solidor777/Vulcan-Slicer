---
name: vulcan-codebase-cmd
description: Use before reading, planning, writing or reviewing code under src/vulcan-cmd/ or src/vulcan-mcp/, or the vulcan serve program, or any work on Vulcan Slicer commands, mods, the registry, the shape commands, attaching, ghosts, the session, jobs, the engine, slicing and saving print files, supports, island and cup checks, plates and profile commands, problems and fixes, import and export, placing, copying and arranging models, outside control or MCP. Says what lives where, the rules that bite and how to add a command.
---

# Vulcan codebase: commands, engine and outside control

Headless: no egui. Load `vulcan-codebase-graph` for the records that commands edit.

## What lives where

| Place in `src/` | Holds |
|---|---|
| `vulcan-cmd/src/registry.rs` | `Mod`, `Registrar`, `Registry`, `MessageDef` |
| `vulcan-cmd/src/command.rs` | `CommandDef`, `CommandContext`, `CommandError`, prompts |
| `vulcan-cmd/src/session.rs` | `Session`: project, selection, shown steps, view state, keymap |
| `vulcan-cmd/src/engine.rs` | `Engine`: session, evaluator, jobs, autosave; the built-in mods |
| `vulcan-cmd/src/jobs.rs` | `Jobs`, `JobStart`, `JobWork`, `JobKind`, `JobFinish` |
| `vulcan-cmd/src/{objects,steps,files.rs,files,camera.rs}` | History, selection, object (move, lay, drop, copy, arrange, attach, `clipboard.copy`, `cut` and `paste` in `objects/clipboard.rs`, `plate.fill` in `objects/fill.rs`, and `object.move_in` and `object.scale_to_fit` in `objects/fit.rs`), step, graph (folds, connect, tidy), file (import, export) and camera commands |
| `vulcan-cmd/src/clip.rs` | `Clip`: what Copy and Cut hold for Paste, models or steps |
| `vulcan-cmd/src/slice.rs`, `slice/` | The slice of each plate: `SliceInfo`, `Refusal`, `look_at`, `slice.run`, `slice.save`, `PlatePictures`; `slice/body.rs` the mesh of the sliced layers (`want_body`, `BodyState`) |
| `vulcan-cmd/src/balance.rs` | Where the weight of each model falls and what it touches the plate with, weighed on workers (`Engine::balance`) |
| `vulcan-cmd/src/supports.rs`, `supports/` | `support.` commands: `rules` (add, rule lists and types to and from profiles), `hand` (place, move, remove, brace, and `support.place_fin`, `support.move_fin`), `ghost` (the support or fin a click would make), `read` (`read_supports`, `find_spot`), `under` (`support.place_under`, and `support.place_all`, the button "Support all") |
| `vulcan-cmd/src/shape.rs`, `shape/` | `ShapeMod`: `shape.join`, `subtract`, `intersect`, `set_tool`, `print_too`, `cut`, `set_cut`, `lay_on_cut`, `add_hole`, `set_plug`, `paint`, `fill`, `clear_paint`, `vent` (a drain or vent hole), `fill_hollow`, and `confirm_place` (a moved place is written where it is found) |
| `vulcan-cmd/src/ghosts.rs`, `skinned.rs`, `attached.rs` | The drain hole and attach ghosts and `Engine::tools`; the meshes with their skin that the view draws; how the places of attachments fared |
| `vulcan-cmd/src/checks.rs` | Each model drawn alone and checked in the background for islands, overhangs, cups and trapped resin; `CheckState` |
| `vulcan-cmd/src/issues.rs`, `issues/` | `Engine::issues`: the `IssueList` of a plate with each issue's buttons; `issue.next`, `previous`, `go_to`, `hide`, `show_all`, `close`, `show_small`, `show_kind`, `sort`; `issues/rows.rs` the one list of a plate (`Engine::list_rows`); `issues/fixes.rs` the buttons; `read_issues` over control |
| `vulcan-cmd/src/plate.rs`, `profiles.rs` | The machine and resin of a plate (`print_settings`, `plate.` commands), `profile.` commands, among them `profile.new_from_start` |
| `vulcan-cmd/src/shapes.rs`, `mesh_facts.rs`, `problems.rs` | `Shapes`, `Problem`, `Fix`, `FixAct`; `MeshFacts` (hull, open edges, inward shells); problem texts and buttons |
| `vulcan-cmd/src/control`, `answers.rs` | `ControlRequest`, `ControlAnswer`, their JSON form, the server trait; `Engine::answer` |
| `vulcan-mcp` | `McpServer`: the control functions as MCP tools over local HTTP |
| `vulcan/src/serve.rs` | `vulcan serve [project]`, the program with no window |

## Seams

- `Mod` and `Registrar` are the one way to register kinds, commands, panels and messages; built-ins use it too. `Engine::new` lists the built-in mods and then `EngineConfig::mods`.
- A project changes only through a command: `Engine::run(command, settings, gesture)`. Inside, `CommandContext::edit` is one history entry.
- The owner of an `Engine` calls `pump` to finish jobs, take in results, layer pictures and mesh facts and save the recovery copy, and sets `set_waker` to learn when.
- `EngineConfig::pictures` draws the preview pictures of print files; the window and `vulcan serve` pass `ViewPictures` of `vulcan-ui`.
- A job command returns `Ran::Job`. Its `JobWork` runs on a worker and yields a `JobFinish` that edits on the session's thread. A finish for a project that is no longer open changes nothing. `JobKind` says how jobs run beside each other: a new `Replace` cancels the one before, and `Save`s run one at a time.
- Every command is reachable from outside through `ControlRequest::RunCommand`, internal ones included. `Engine::answer` serves the requests that need no window, among them `ReadProfiles`, `ReadSlice` and `ReadLayer` (a layer picture drawn on a worker and sent from a later `pump`).

## Changing the shape

- A step with only an input and settings, such as Hollow or Skin, is added with `step.add` and set with `step.set`. Join, Subtract, Intersect and Cut come from `shape.` commands, which also see to what belongs to them: the loop check, the second model of a cut. Attaching is `object.attach`, `set_attach` and `detach`.
- Holes are items of the Drain holes step, changed by the `step.*_item` commands too. The plugs of a step are one model beside the part, made with the first plug and deleted with the last (`Plugs`): a new way to change that list goes through it.
- A **tool** is a model that a Boolean which is on cuts with (`scene::tools`). It is not printed: slicing, the checks and arranging leave it out, and export writes it only when it is named or selected. A cut changes only when the person moves the cutter, changes it, or changes the Boolean step. A Boolean places its cutter as seen from the first model that holds the step, so a command that moves models, or changes which model is first, takes `Cutters::of` ahead of its edit and ends the edit with `Cutters::keep` (`objects/cutters.rs`): move, turn, scale, lay, drop, arrange, `object.set`, attaching, delete, Make separate and the step commands do; `edit_keeping` does both for a plain edit. A scale of the part takes the cutter's point of it along and leaves the cutter's size. Where a cutter that moved along cuts another part differently, the person is told. Make separate gives the model a linked copy of a cutter it shared, and a copy of a part with its cutter shares both.
- Work that follows the pointer or the picture runs one at a time, and only the newest ask waits (`Latest`): the hole ghost, the skinned meshes. The last answer stays meanwhile.
- Places that moved or were lost, from the steps' `StepOutput::places` and from attachments, are problems. A test that reads the exact list on a plate with a resin waits for the checks first.
- `Engine::skinned` gives none for a body until its mesh is made; export makes its own, with its own face limit.

## Problems and issues

- A person sees one list, Issues. `Engine::list_rows` orders it: the problems first, those that stop the slice before the others, then the issues, then the overhangs under `SMALL_MM2` as one row. An issue that a problem of its model already tells is left out (`told` in `issues/rows.rs`).
- A remedy is a button that runs a command: `support.place_under`, `support.place_all`, `object.move_in`, `object.scale_to_fit`, `object.drop`, `plate.arrange`, `step.set`.
- What prints is one rule, `beside_plate` in `slice/input.rs`, for the slice and the list: a model beside the plate has no issues and hides no gap.
- A model with a failed step is not checked; `IssueList::unchecked` names it and the plate is ready without it.
- With "Skip empty" on, empty layers are not listed. `Issue::layer` and `Issue::layers` count the layers of the models, those the slice leaves out too, at the layer height of the check.
- A slice out of date keeps its own layer height: `LayerHeights::shown` (`Engine::layer_heights`) gives the layer a view shows for an issue's layer.
- A key names kind, model and place (a model against the edge: its place on the plate, so a hidden one returns once moved); a repeated key is numbered from `:2`.
- While a model is checked anew, its findings in the layers have no buttons. The model changed last is checked first.
- `support.place_under` on a model without supports that stands on the plate adds a Supports step with no lift.
- An overhang counts as held where a support contact stands within a tip radius plus the widest reach at the overhang spacing of it (`checks.rs`).
- A new support under each of several places, of one model or several, is one change (`supports/under.rs`).
- The cached list is rebuilt when the checks or the project change; a progress step only writes the new state into it (`restate`).

## Fins and print files

- `support.place_fin` draws a fin between two spots; `support.move_fin` names a fin by its two ends. `support.remove` and `support.set_type` take `fins`, two spots to a fin. The chosen fins are `SupportSelection::fins`.
- A ghost is asked as `GhostAsk::AddFin` or `MoveFin`; the window shows the newest answer.
- `slice.save` writes the form of the plate's machine (`MachineValues::file_type`, `file_ending`, `file_version`) and refuses another ending. A person's own ending is normalised where `MachineValues` reads it.
- A new project has no printer: `machine(document, plate)` is None until one is chosen, `plate::lacking` names what a chosen one still lacks, and slicing and the checks say so. The machine picked last is kept for the next new project.
- `plate::left_out` names the resin settings the form cannot hold; `plate::tried` is false for machines whose files have not been compared, and `read_slice` answers it as `tried`.
- The format is part of the slice: layers are coded for it on the workers, so another format means slicing again.

## Exposures by part

- Times are planned in `slice/input.rs`: `part_times` (a model's `exposure`, else the resin's; a support `support_exposure`, else its model's; supports first) and `give_times`. `plate::print_settings` gives only the way (`times_way`).
- `SliceKey` holds the order of the times (ranks), greys and `split_from`, not the seconds.
- `SliceInfo::exposures` and `way` are the plate as it is now; `slice_exposures` and `slice_way` are what is shown, those of the file when the slice is out of date.
- `plate.exposure_test` (`objects/exposure_test.rs`) plans with the same `part_times`, and its tags state the time the file gives. It knows its groups by the name "Test ... s".

## Clip, folds and templates

- The clip keeps records as values, apart from the project, so it pastes into another project. A paste of an unchanged model makes a linked copy; of a changed or removed one it inserts the records anew. Frozen and kept results are dropped.
- A step pasted after a step of a closed fold goes after the whole fold.
- `graph.open_fold` and `step.template` change view state, not the project.

## Slicing by itself

- The window slices by itself in Preview when the preference is on (`slice_by_itself` in `vulcan-ui/src/app.rs`, command `app.auto_slice`): once for each revision of a project, so a stopped or failed run waits for a change.- While a drag runs, `Engine::hold_results` keeps results of jobs waiting, so that they do not split the drag's history entry.

## Rules that bite

- Items of a list (rules, support types, hand edits) are changed by the `step.*_item` commands. A new list needs no commands of its own.
- A hand edit is tried on a worker on the supports as they are (`try_edit`) before it is recorded, so one that cannot be done is refused with its reason and leaves no history entry.
- A shortcut can be limited to a workspace or a panel (`KeyLimit`): B and Delete act on supports in the Support workspace only.
- A check that failed is `CheckState::Failed` and says so; it never reads as "no issues". Without a printer it is `CheckState::NoPrinter`, without a resin `CheckState::NoResin`.
- A mod registers ids only in its own namespace (the part before the dot), for kinds, commands, panels and messages alike.
- Every command or kind with settings must have them grouped (`ParamSchema::with_groups` or `grouped_as_options`), else registration fails with `UngroupedParams`.
- A command's id is also a message key and its label the English, so no message may share it. Labels are also history labels.
- A refusal or error a person sees is one plain sentence, sent as `CommandError::Failed(Message)`. A `Message` is a key and arguments; register its English with `Registrar::message`.
- A command that selects, shows a step or moves a camera makes no history entry.
- A command reads shapes (frames, bounds) through the `Shapes` the engine passes; do not evaluate inside a command.
- A setting a person cannot type (a gesture value, a list of positions) means the command is `internal()`: no menu, palette or keymap entry.
- A setting's type is what outside programs see in `list_commands`. Give it the narrowest type that describes it.
- A step or object is changed through its own command (`step.set`, `object.set` and their siblings), which hold the checks. Do not write records around them.
- The engine holds a slice per plate; it is not part of the project. `SliceKey` holds what the pixels depend on (screen, build height, layer height, edges, smoothing, and each model's `ShapeKey` and frame): anything new that changes pixels goes there, with its reason in `difference`. The other values are read anew for the numbers and the print file. A run whose plate no longer fits its key is cancelled (`Slices::refresh`).
- `Shapes::parts` names a mesh that is not in memory (`MeshSource::Stored`) without reading it; slicing, export and `FactStore` read it on a worker. The hull, open edges and inward shells of a mesh are worked out there too (`Engine::mesh_facts` gives none until then). `Shapes::bounds` takes the hull once it is known.
- A plate holds the text of its machine and resin profiles, and its Slice step the resin values in use. Picking another resin drops the changes and says so.
- `Engine::library` returns a lock guard: drop it before running a command.
- Wakers are cloned out of their lock and called without it (`Engine::wake_at`, the control queue).
- What a person can do about a problem or a refusal is a `Fix`: a button with a `FixAct`.
- `plate.arrange` checks in its finish that the models are as it read them; a job that reads models and edits later needs such a check.
- The session test `src/vulcan/tests/serve.rs` drives a whole session over MCP from the list in `tests/common`.
- `McpServer` needs a key on every call and tries ports 47640 to 47649.

## Add a command

1. Pick the mod of its namespace: `object`, `edit`, `history`, `select` in `objects/`, `step` and `graph` in `steps/` (`step.replace_file` in `files.rs`), `file` in `files.rs`, `slice` in `slice.rs`, `shape` in `shape/`, `profile` in `profiles.rs`, `plate` in `plate.rs` (`plate.arrange` in `objects/arrange.rs`). A new namespace is a new `Mod`, added to the list in `Engine::new`; a window-only command belongs to a mod in `vulcan-ui` (see `vulcan-codebase-window`).
2. Build a `CommandDef` with `CommandDef::new(id, label, run)`, or `CommandDef::job` for slow work (check `JobStart`, return `JobWork` with its `Queue`). Add `with_params`, `with_enabled` or `with_enabled_because`, `with_shortcut`, `internal` as needed. A default on a `ParamDef` means the prompt does not ask for it.
3. Register it with `Registrar::command`, and its messages with `Registrar::message`.
4. Place a built-in command in a menu in `register_builtin_tree` (`src/vulcan-ui/src/builtin_tree.rs`). A command that no mod placed and that is not internal shows in a namespace submenu of the Object menu.
5. MCP and scripts need no change.
6. Tests go in the sibling `tests.rs`.

## Check

`node scripts/limited-cargo.mjs cargo test -p vulcan-cmd` (also `-p vulcan-mcp` or `-p vulcan` when touched), then `pnpm gate:commit`.
