---
name: vulcan-codebase-window
description: Use before reading, planning, writing or reviewing code under src/vulcan-ui/ (other than the 3D view) or src/vulcan/, or any work on Vulcan Slicer panels, menus, docking, dialogs, settings, the Support and Preview workspaces, rule cards, the settings of the shape steps, lists of drain holes, painted areas, the Profiles window, the machine and resin bar, the graph panel, strings, themes, the profiler panel or simulated input. Says what lives where, the rules that bite and how to add a panel.
---

# Vulcan codebase: the window

Load the desktop UI skills for design (`desktop-ui:desktop-ux-design`, `desktop-ui:creative-editor-ux-design`) and `desktop-ui:egui-rust` for egui. Load `vulcan-codebase-view` for the 3D view and `vulcan-codebase-cmd` for commands.

## What lives where (`src/vulcan-ui/src`)

| Place | Holds |
|---|---|
| `app.rs` | `ShellApp`, `ShellConfig`, `run`, `default_slots`; applies what panels ask |
| `ui_registry.rs` | `UiMod`, `UiRegistrar`, `UiRegistry`, `PanelView` |
| `panel_context.rs` | `PanelContext` (what a panel reads and asks), `PanelEffect` |
| `dock.rs` | The Prepare, Support and Preview workspaces and their saved layouts |
| `shell_mod.rs`, `shell_ui_mod.rs` | Window commands (`workspace`, `layout`, `app` namespaces), panel show and hide, the Settings panel |
| `builtin_tree.rs`, `menu_skeleton.rs`, `menu.rs`, `sections.rs` | Menus |
| `lists/` | Objects, Steps, History, Issues, Tasks (`ListsUiMod`). Issues is the one list of problems and issues: `problems.rs` draws the row of a problem, `issues::issue_buttons` the buttons of an issue, `fix_button` a `Fix` |
| `preview/` | `PreviewUiMod`: the layer, Slice settings and summary panels; `Follow` asks `Engine::look_at` for the layer picture again when the layer, the revision, the state of the slice or the layer count changes |
| `shape/` | What the Settings panel and the lists add for the shape steps (drain holes, fills, painted areas), attached models and tools |
| `support/` | `SupportUiMod`: the Rules panel and its cards, the Hand edits panel |
| `profiles/` | The machine and resin bar (`plate_bar`, in every workspace) and `ProfilesWindow` (`app.profiles`) |
| `pictures.rs` | `ViewPictures`, the preview pictures of print files, on the one graphics device they share |
| `graph.rs`, `graph/` | The graph panel (`GraphUiMod`) |
| `properties.rs`, `editors.rs`, `units.rs` | The settings form drawn from schemas, and display units |
| `strings.rs` | `define_texts!`, `Strings` |
| `theme.rs`, `theme/` | Colour roles (`roles.rs`), the stock themes (`stock.rs`), own themes and their files (`files.rs`), the `theme.` commands, contrast |
| `prefs_window/themes.rs` | The Appearance page: choose, copy and edit themes |
| `import_unit.rs` | The question about the unit of an STL, OBJ or PLY file |
| `icons.rs`, `prefs.rs`, `prefs_window.rs`, `settings_file.rs`, `dirs.rs` | Look, preferences and the files they are kept in |
| `asks.rs`, `invoke.rs`, `recovery_ui.rs`, `palette.rs`, `shortcuts.rs` | What a command asks for before it runs, prompts and pickers, dialogs, command palette, keys |
| `status.rs`, `labels.rs` | The status bar, and the names of commands, keys and steps |
| `control/` | Simulated mouse and keys, the control list, window pictures |
| `profiler/` | The profiler panel (`profile` feature only) |

`src/vulcan` is the program: `main.rs`, the native file dialogs (`NativeFileDialogs`), logging and `serve`.

## Rules that bite

- Only `vulcan-ui` and `vulcan` use egui. Anything a person can do here, a script or MCP client can do too, so a change to a project is a command, never code in a view.
- Per-frame work that needs no drawing goes in `ShellApp::logic`, not `frame`: only `logic` runs while the window is minimized or covered, so calls, jobs and close requests are served there.
- A panel never changes anything itself. It reads through `PanelContext` and queues `run_command`, `invoke`, `cancel_gesture` or `cancel_job`. `invoke` asks for missing settings first, as a menu does.
- A person can complete every command that the menus, the search and the keys offer: a command that needs a setting its schema cannot ask for gets it in `asks.rs`, and a command only a program or a panel runs is marked `internal` in its definition.
- No shortcut acts behind an open question, the palette, the Profiles window or the Preferences window (`keys_blocked`).
- The profile and `plate.set_` commands are `internal`: the bar and the Profiles window run them. Starting `slice.run` in the window shows Preview.
- `PanelContext::library` returns a lock guard over the profiles.
- A drag is one history entry: one `GestureId` for all its runs, `cancel_gesture` on Escape.
- The interface thread does not wait. Slow work goes to the pool (`PanelContext::pool`, `Queue::Interface`), as the graph layout does.
- Fixed text is declared with `define_texts!` in the module that shows it; command labels and messages come from the registry. An error shown to a person is one plain sentence.
- Outside programs find controls by name, so a control needs a name that says what it does.
- `UiRegistry::build` takes one `UiMod` per namespace, and a mod gives views only to panels of its own namespace that the engine registry already holds.
- A type that is both `vulcan_cmd::Mod` and `UiMod` (`ListsUiMod`, `View3dUiMod`, `PreviewUiMod`, `ProfilerUiMod`) goes into both lists in `ShellApp::new`. `GraphUiMod` is only a `UiMod`; its panel `graph.view` is registered by `GraphMod` in `vulcan-cmd`.
- Settings files are written through `SettingsFile`. Paths are built with `std::path` from `AppDirs`.
- Times shown to a person are local time.

## Themes

- Every colour is a role (`theme/roles.rs`); read it with `theme::colour`. A new colour is a new role with a name, a help text and a colour in both stock themes.
- A stock theme cannot be changed. An own theme is a file in the folder `themes` beside the preferences and holds only what differs from its stock theme.
- The `theme.` commands are `internal` and make no history entry.
- The marks on the layer picture keep their contrast against black and white (`preview/layer/marks.rs`).

## The steps that change the shape

- Their settings form comes from the schema. `shape::unused` leaves out what the chosen option does not use; `shape::under_field` puts a button under a field; `HIDDEN` in `properties.rs` names what the form never shows.
- What the form cannot draw is added around it in `properties.rs`: the Boolean card (`shape::with_row`: the other model, with buttons to go to it and change it; "Print it too" stands under Clearance), the list of holes (`holes::list`), the painted area of a Skin step (`paint::line`: how many strokes and fills, Paint, Clear), the buttons of a Cut, and on a model what it is attached to or cuts (`model_notes`).
- A painted support rule's card has the Paint button (`paint::on_card`): it selects the step, shows Support and turns the tool on. All painted rules of a step share one area, and the card says so.
- Join, Subtract and Intersect from the menus take the other model from the next click in the view (`asks::menu_effect`, `view.pick_other`).
- The "Add step" list leaves out the kinds that come with what they read (`asks::addable_kinds`).

## Fins and printers

- A rule card (`support/cards.rs`) offers Fin, greyed with its reason for rules that find no area, labels Spacing "Fin to fin", and writes what the rule made (`made_line`). A type's Fin sizes are greyed while Tines is off (`profiles::off_without_tines`, shared with the Profiles window).
- The Hand edits list (`support/edits.rs`) names drawn and moved fins; a click on one chooses that fin.
- A resin made from start values is marked as not tested in the bar and in the lists (`untested` in `profiles/mod.rs`).
- The machine list (`profiles/machines.rs`) serves the bar and the Profiles window: grouped by `maker`, with search, each with its ending. "Files for this printer have not been tried on a real one." shows where `vulcan_cmd`'s `tried` is false.
- Preview draws long pixels at their true shape, from `MachineValues::pixel_mm`.

## Exposures by part

- Support exposure and a model's Exposure are drawn by the settings form (`properties.rs`, `PartTimes`, `OwnTime`); Support exposure also by the Profiles window (`profiles/rows.rs`). Both use `time_difference`; a sentence about Support exposure belongs in both.
- The form writes them by the usual commands; 0 reads as empty ("Same as the model" or "resin").
- The line under the layer (`exposure_line` in `preview/layer.rs`) reads `slice_exposures` and `slice_way`, never `exposures`.

## Add a panel

1. In the mod of its namespace, register a `PanelDef` (`id`, `label`, `default_dock`) with `Registrar::panel`. `ListsUiMod` and its `PANELS` table are the pattern.
2. Implement `PanelView::ui(ui, cx)`. State the view keeps between frames lives in the view; state of the project does not.
3. Implement `UiMod::register_ui`: `panel_view(&id, factory)`, and `menu_item` for its commands.
4. Add the mod to `mods` and `ui_mods` in `ShellApp::new`, or pass it with `ShellConfig::with_mod` and `with_ui_mod`.
5. Give it a place in the `default_slots` of each workspace that shows it and a row in `TOGGLES` (`shell_mod.rs`) for its show and hide command.
6. Test it with `PanelBench` from `fixtures.rs` (`new`, `import`, `run`) in the sibling `tests.rs`; whole-window behaviour goes in `app/tests.rs`.

A window command (it changes what the window shows, not the project) lives in a mod of `shell_mod.rs`, which posts a `WindowRequest` for `ShellApp` to carry out.

## Check

`node scripts/limited-cargo.mjs cargo test -p vulcan-ui`, again with `--features profile` if the change touches timers or the profiler, then `pnpm gate:commit`. Look at the running window for anything visual: build `-p vulcan`, drive it over MCP and take pictures with the `picture` tool. Only one Vulcan window is driven at a time; close only the process you started.
