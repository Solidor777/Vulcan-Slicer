# Vulcan Slicer: roadmap

**Status: approved on 2026-12-22. Design: `docs/superpowers/specs/2026-12-22-vulcan-slicer-design.md`.**

Resin comes first, because that is the only printer available. Within that, the order follows your priority list, except where noted at the end.

Rules for every milestone:

- It ends with a program you can run, passing tests on Windows, macOS and Linux.
- No milestone waits for a test print. All prints are in milestone 11. Until then, resin output is checked by comparing it with other slicers, pixel by pixel.
- Every new operation arrives complete: command, step, on-screen tool, MCP access, profiler scope, undo and tests.
- We walk through its design together, then a task-by-task plan is written for that milestone only.
- Copied code gets its `docs/PROVENANCE.md` line in the same commit.

## Milestone 0: Answer the risky questions

Throwaway trials and measurements. No product code is kept.

1. **Is Encrust's output right for the P1 Max?** Build Encrust, slice a model, and compare it with the same model from Chitubox or Photon Workshop: every settings field, and every layer image. Open it in UVtools as a second check.
2. **Do hand edits survive?** Place supports on three real models, change earlier steps, and count held, moved and lost. Pass: every loss is reported, and at least 95% survive when the surface under them did not change. If it fails, we design a guided re-placing tool before milestone 3.
3. **Do the queues keep the screen smooth?** Slice a large model while turning the view. Record frame times and how long render tasks wait.
4. **How fast is fast enough?** Time your largest real job in Chitubox and in Encrust. These set our speed targets.
5. **Are the copied booleans strong enough?** Run a set of clean and broken meshes through them. If they fail too often, use the Manifold library instead.

**Done when:** each question has a measured answer, and the design is updated to match.

## Milestone 1: The core

The parts that are costly to add later.

- Build and test runs for the Rust code on all three systems. The repository, licence, provenance list and script checks exist.
- Rust checks from Seamwright, added with the first crate: formatting, clippy, documentation, crate directions, test layout, debug code, timing tests, binary size, profiler compiled out.
- Codebase skills, project agents and a code graph, once there are crates for them to describe.
- Profiler, worker pool with queues, cancel and progress.
- Scene graph with groups and parent links, step graph for each model, stored results, edit history with side branches, project file, autosave and crash recovery.
- Command registry, job interface, MCP server, running with no window.
- Window: docking, workspaces, 3D view, gizmos, command search, changeable keys.
- App icon from `assets/icon/`: the window, the taskbar and the Windows program file.
- Step list with drag to re-order, on/off, freeze and preview.
- Graph workspace with both levels: scene and steps.
- First steps: import STL, move, turn, scale. Export STL is a command that works from any step.

**Done when:** you can import models, group them, stack steps, re-order them, preview each one, jump through the edit history, save and reopen. The same session also runs from an MCP client with no window.

## Milestone 2: First resin slice

- **Formats:** OBJ, PLY, 3MF, AMF and FBX, in and out, from any step.
- **Placement:** lay on face, arrange, drop to plate, copies, out-of-bounds warning.
- **Machine and resin profiles:** edit, import, export, copy to another machine.
- **Repair:** the basic stages, since slicing needs closed meshes.
- **Slicing:** layers, anti-aliasing, exposure settings, `.pp1m` export.
- **Preview workspace:** layer slider, layer image, cross-section, time and resin estimate.

**Done when:** a test set of models gives layer images that match your current slicer's within one pixel at the edges, and the files open correctly in UVtools and Photon Workshop.

## Milestone 3: Resin supports

- Standard resin supports with light, medium and heavy presets, rafts and bracing.
- Tree supports for resin. The code we would copy already makes both kinds.
- Automatic supports by rules: any number, your own conditions and support types, saved as profiles.
- Manual editing: add, delete, drag tip or base, resize, brace, box select, mirror.
- Live island list with "next" and "previous".
- Print checks: islands, suction cups, peel force. Limits start as "not calibrated" for your printer.

**Done when:** a rule list of at least five rules supports the test models with no unheld islands, and editing an earlier step keeps the hand edits.

## Milestone 4: Changing the shape

- Hollowing, with infill inside the cavity.
- Drain holes, with plugs and trapped-resin warnings.
- Booleans with clearance.
- Model attachment at chosen points.
- Cut tool: split a model with a plane.
- Skins: OrcaSlicer's fuzzy skin patterns, on whole models or painted areas. The painting tool is built here and reused by support rules and multi-material.
- Full repair, including the rebuild for badly broken meshes.

**Done when:** a hollow part has no undrained cavity, a boolean hole measures the chosen clearance on every side, an attached model follows its parent, both halves of a cut are closed solids, and a skin looks the same in the preview and the layer images.

## Milestone 5: Advanced resin

- Support fins for resin. The source project's sizes are for FDM and its authors have not tested its resin mode, so starting sizes come from our normal supports and are marked untested until milestone 11.
- Other resin files: older Anycubic, `.goo`, plain `.ctb`, `.sl1`. Tested by reading them back and with UVtools, since those printers are not here.

**Done when:** fins hold every overhang they claim to in the test models, and each file format reads back unchanged.

## Milestone 6: FDM core (experimental)

- FDM machine and filament profiles, with OrcaSlicer profile import.
- Walls, top and bottom layers, infill from the shared library, bridges, seams, brim and skirt.
- Cooling, retraction, time estimate, G-code for Marlin and Klipper.
- G-code import and path preview.
- The separate G-code checker, and comparison with PrusaSlicer and OrcaSlicer.
- Skins on FDM walls, using the step from milestone 4.
- Ironing. It is small and fits with top layers. Starting values: 10% flow, 0.1 mm spacing, 20 mm/s, off by default.

**Done when:** a set of test models passes the checker and matches the other slicers within stated limits. A volunteer print is needed to remove "experimental".

## Milestone 7: FDM supports

- Standard grid supports with easy-release top layers.
- Tree and organic supports.
- Support fins, starting from the source project's FDM sizes and test models. Its sizes are tuned for a 0.4 mm nozzle only, and its newest automatic layout is marked as not print tested.
- Automatic rules and manual editing, reused from milestone 3.
- Variable-width walls, and the skin modes that change flow.

**Done when:** the checker finds no unsupported beads across the test models.

## Milestone 8: Multi-material FDM

- Filament per model, body, painted area, infill, supports and support contact layer.
- Filament changers and multi-tool machines.
- Filament order, purge amounts, purge tower, purging into infill or supports.
- Interlocking edges between materials.
- Colours in 3MF, in and out.

**Done when:** the checker confirms each area gets its filament and every change is purged, and the change count is compared with OrcaSlicer on the same models.

## Milestone 9: Non-planar and fixtures

- Printer-head shapes and a collision check that blocks export.
- Non-planar, first method: bend the model, slice it flat, bend the paths back. Three axes only.
- Non-planar, second method: curved top surfaces.
- Print fixtures: find the best cut, split with the cut tool, build the holder, and make one print job with a pause.

**Done when:** all test jobs pass the collision and support checks. Both stay experimental until someone prints them.

## Milestone 10: Add-ons

- Scripts inside the program, with a script editor.
- Guide and examples for writing a new operation, panel or file format.
- A stable, versioned interface for add-ons.

**Done when:** a person or agent new to the project adds an operation using only the guide.

## Milestone 11: Test prints and first release

- Resin prints on your P1 Max with your own profiles: size, supports, hollow and drained parts, clearance fits, skins and fins. Fix what they show.
- Tune support sizes and the peel and suction limits from the results.
- Look for a volunteer with an FDM printer.
- Installers for all three systems, with the app icon, and a user guide.

**Done when:** the resin prints pass, and the release says plainly what is still experimental.

## Where each request lands

| You asked for | Milestone |
|---|---|
| Step graph, history, re-ordering, previews | 1 |
| Import and export at any step | 1, 2 (G-code in 6) |
| Model placement | 1, 2 |
| Supports for SLA | 3 |
| Supports for FDM | 7 |
| Support fins | 5 (resin), 7 (FDM) |
| Tree / organic supports | 3 (resin), 7 (FDM) |
| Automatic supports by rules | 3, 7 |
| Manual support editing | 3, 7 |
| Hollowing, drain holes | 4 |
| Infill | 4 (resin), 6 (FDM) |
| Anti-aliasing | 2 |
| Model attachment | 4 |
| Model repair | 2 basic, 4 full |
| Booleans with tolerance | 4 |
| Ironing | 6 |
| Machine profiles | 2 (resin), 6 (FDM) |
| Resin profiles | 2 |
| Filament profiles | 6 |
| Skins | 4 (resin), 6 and 7 (FDM) |
| Cut tool | 4 |
| Multi-material | 8 (its data fields in 1) |
| Non-planar slicing | 9 |
| Print fixtures | 9 |
| Good UX | every milestone |
| Worker threads, profiling | 1 |
| Tool interface, MCP, scripts | 1, then 10 |
| Test prints | 11 |
| Open source, cross-platform | 1 |

Where this departs from your order, and why:

- **Earlier:** anti-aliasing, machine and resin profiles, and basic repair. The first resin slice needs them.
- **Later:** resin support fins. They reuse the contact tips built for standard supports.
- **Later:** everything FDM. There is no FDM printer to test it.
- **Your two additions** had no place in the order. Skins sit with the other surface work. Multi-material follows FDM supports, because it includes support filaments.
