---
name: vulcan-codebase-cmd
description: Use before reading, planning, writing or reviewing code under src/vulcan-cmd/ or src/vulcan-mcp/, or the vulcan serve program, or any work on Vulcan Slicer commands, mods, the registry, the session, jobs, the engine, slicing and saving print files, supports, island and cup checks, plates and profile commands, problems and fixes, import and export, placing, copying and arranging models, outside control or MCP. Says what lives where, the rules that bite and how to add a command.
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
| `vulcan-cmd/src/{objects,steps,files.rs,files,camera.rs}` | History, selection, object (move, lay, drop, copy, arrange), step, graph, file (import, export) and camera commands |
| `vulcan-cmd/src/slice.rs`, `slice/` | The slice of each plate: `SliceInfo`, `Refusal`, `look_at`, `slice.run`, `slice.save`, `PlatePictures` |
| `vulcan-cmd/src/supports.rs`, `supports/` | `support.` commands: `rules` (add, rule lists and types to and from profiles), `hand` (place, move, remove, brace, islands), `ghost` (the support a click would make), `read` (`read_supports`, `find_spot`) |
| `vulcan-cmd/src/checks.rs` | `ModelChecks`: each supported model drawn alone and checked in the background; `CheckState` |
| `vulcan-cmd/src/plate.rs`, `profiles.rs` | The machine and resin of a plate (`print_settings`, `plate.` commands), `profile.` commands |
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

## Rules that bite

- Items of a list (rules, support types, hand edits) are changed by the `step.*_item` commands. A new list needs no commands of its own.
- A hand edit is tried on a worker on the supports as they are (`try_edit`) before it is recorded, so one that cannot be done is refused with its reason and leaves no history entry.
- A shortcut can be limited to a workspace or a panel (`KeyLimit`): B and Delete act on supports in the Support workspace only.
- A check that failed is `CheckState::Failed` and says so; it never reads as "no islands".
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

1. Pick the mod of its namespace: `object`, `edit`, `history`, `select` in `objects/`, `step` and `graph` in `steps/` (`step.replace_file` in `files.rs`), `file` in `files.rs`, `slice` in `slice.rs`, `profile` in `profiles.rs`, `plate` in `plate.rs` (`plate.arrange` in `objects/arrange.rs`). A new namespace is a new `Mod`, added to the list in `Engine::new`; a window-only command belongs to a mod in `vulcan-ui` (see `vulcan-codebase-window`).
2. Build a `CommandDef` with `CommandDef::new(id, label, run)`, or `CommandDef::job` for slow work (check `JobStart`, return `JobWork` with its `Queue`). Add `with_params`, `with_enabled` or `with_enabled_because`, `with_shortcut`, `internal` as needed. A default on a `ParamDef` means the prompt does not ask for it.
3. Register it with `Registrar::command`, and its messages with `Registrar::message`.
4. Place a built-in command in a menu in `register_builtin_tree` (`src/vulcan-ui/src/builtin_tree.rs`). A command that no mod placed and that is not internal shows in a namespace submenu of the Object menu.
5. MCP and scripts need no change.
6. Tests go in the sibling `tests.rs`.

## Check

`node scripts/limited-cargo.mjs cargo test -p vulcan-cmd` (also `-p vulcan-mcp` or `-p vulcan` when touched), then `pnpm gate:commit`.
