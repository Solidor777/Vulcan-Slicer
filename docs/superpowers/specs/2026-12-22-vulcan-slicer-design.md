# Vulcan Slicer: design

**Status: approved by the owner on 2026-12-22.**

Marks used below: **You asked** = in your request. **My call** = I chose it and you can change it. **Decided** = you ruled on it; see section 14.
Facts come from the reports in `docs/research/`. The roadmap is `docs/PLAN.md`.
Sections 2, 4.6, 5, 6, 11, 13 and 15 were changed on 2026-12-23 after the trials in `docs/research/milestone-0-results.md`. The session decided those changes under the authority you gave that day.

## 1. What we are building and why

An open-source 3D-print slicer in Rust for resin and FDM printers, on Windows, macOS and Linux.

It differs from today's slicers in three ways:

1. **Nothing is baked in.** Every operation stays as a step you can open, change, turn off, move or preview later. Return to a file you sliced last month, change one number, and slice again.
2. **It feels like a 3D art program.** Tools, gizmos, docked panels, workspaces and a command search, not a settings form with a 3D view beside it.
3. **Everything can be driven from outside.** Scripts, MCP tools, tests and add-ons use the same commands as the buttons.

**Would count as failure, even if it slices:** losing hand-placed supports without saying so; a saved project that gives a different result after an update; an operation the window can do and a script cannot; a screen that freezes while slicing.

**Not included (my call, because you did not ask for them):** cloud accounts, sending jobs over the network, printer cameras, a browser version, 5-axis printing.

## 2. The main choice: how to start

| | A. Copy chosen Encrust parts, build our own core | B. Fork all of Encrust | C. Write all of it fresh |
|---|---|---|---|
| What it is | Take its tested geometry, support, hollowing and file-writing crates. Build our own step graph, task system, profiler and window | Start from the whole program and change it | Use PrusaSlicer as a guide |
| Good | Early first print. The core fits your design from day one | Fastest first print | Full control |
| Bad | We depend on young code we must check | Its centre is one changeable plate with 64 undo snapshots. We would replace that and a window of about 97,000 lines built on it | Slowest. Rewrites C++ by hand that already exists in Rust |

**Decided: A.**

Encrust is a Rust resin slicer, first released in October 2026 (AGPL-3.0). It was not on your list; I found it during research. Its geometry crates do not depend on its document or window code, so they can be lifted out. It has no FDM, no step graph, no scope profiler and no task queues. It writes your printer's `.pp1m` format, but its own notes say that was never tried on that printer.

What comes from where:

| Source | What we take | Licence |
|---|---|---|
| Encrust | Mesh basics, slicing, rasterising, hollowing, resin supports, print checks, Anycubic files | AGPL-3.0-only |
| Manifold | Booleans | not yet checked |
| Seamwright (yours) | Scope profiler, MCP server, command registry, control layer, window shell, gizmos, camera | GPL-3.0-only |
| support-fins | Fin placement and shape rules | MIT |
| PrusaSlicer, OrcaSlicer | FDM walls, infill, supports, G-code, ironing, profile import | AGPL-3.0 |
| pancakeslicer | Non-planar methods and printer-head shapes | AGPL-3.0 |
| Blender | Ideas only: shared mesh data, tool layout | none copied |
| mslicer | Ideas only: fast layer rasterising. Its own notes raise doubts about where some code came from | none copied |

**Slicing is copied with its import step corrected.** The published code summed each shell's volume in 32-bit numbers about the world origin, turned small sound shells inside out and left material out. With a 64-bit sum about a corner of the shell, 195 missing regions in 200 layers became 1. That region and errors at thin parts and corners are still unexplained.

**Booleans use the Manifold library, not Encrust's,** which lost material with no error on damaged meshes.

## 3. Licence

**Decided: AGPL-3.0-only.**

Code translated from an AGPL program stays AGPL, and PrusaSlicer, OrcaSlicer, pancakeslicer, UVtools and Encrust are all AGPL-3.0. GPL-3.0 code from Seamwright may be combined with it (section 13 of both licences). In practice: anyone may use, sell or change Vulcan, but must share their source. This is my reading of the licences, not legal advice.

Every copied file records its origin, commit and licence in `docs/PROVENANCE.md` in the same commit.

## 4. The step graph

### 4.1 One graph, two views

- **Step list (default).** The chosen object's steps, top to bottom, like Blender's modifier stack. Drag to re-order.
- **Graph (own workspace).** The same data as nodes and wires, like Houdini. Needed when things branch, such as one cutter used on three models. It follows your picture (`docs/research/images/houdini-graph.png`): flow from top to bottom, small nodes with the name beside them, on/off, frozen and shown switches on the node, a clear mark on the shown step, and one line of useful facts such as time or support count.

Both edit the same data through the same commands. Most people never need to open the graph.

**The graph has two levels**, following your second Houdini picture (`docs/research/images/houdini-scene-level.png`):

- **Scene level.** Each node is a whole model or a group. A wire from parent to child means "moves with". Groups can hold models and other groups. Attaching one model to another at a point makes the same parent link, with the point added. The Objects list shows this level as a tree.
- **Step level.** Open a model to see the steps that make it. The step list shows this level.

At both levels you can colour nodes, fold a group into one node, and tidy the layout with one command. Parent links that form a loop are refused.

### 4.2 What a step holds

A permanent id, a type and type version, typed settings with units, its inputs, a label, and three switches: **on/off**, **frozen** (keep the last result), and **shown** (preview the model at this point).

A step is a pure function: the same inputs and settings always give the same result. It never changes its input.

**When a tool adds a step (my call).** Move, turn and scale share one "Place" step while it is the last one, so five drags do not make five steps. The edit history still records each drag. Every other tool adds a step. Clicking an existing step edits it.

**Copies (my call).** Copies of a model share its steps; only its position on the plate and its turn about the vertical belong to each copy, because a different tilt would need different supports. Change a support on one and all change. "Make separate" splits one off.

**Plates (my call).** A project can hold several plates, each with its own machine. The same model can sit on a resin plate and an FDM plate, and shared steps are used by both.

### 4.3 What travels along the wires

| Data | Meaning |
|---|---|
| Bodies | Closed meshes, each with a role: part, cavity, hole, support, infill, fixture. Kept separate so resin and FDM can each combine them correctly. Each body, and each painted area on it, can name a filament |
| Supports | Editable description: contact tips, trunks, walls, base. Turned into bodies when needed |
| Plate | Placed objects plus the chosen machine |
| Layers | Outlines per layer |
| Paths | FDM moves. Every point has its own X, Y, Z, width and height, and every path its filament, from the start, so non-planar and multi-material fit later |
| Print file | The finished job |

### 4.4 Speed

Each result is stored under a key made from the step type, version, settings and input keys. If the key matches, the stored result is used. So:

- jumping to a computed step is a lookup, not a re-run;
- changing step 5 re-runs step 5 and later steps only;
- moving a model sideways does not rebuild its supports, because sideways position is not part of their key.

Results stay in memory up to a limit, then go to disk. Meshes are shared, not copied.

### 4.5 Re-ordering

A step can move anywhere its input type fits. "Hollow" can go before or after "Boolean". "Slice" cannot go before "Import"; the drop is refused with the reason.

If a later step breaks, it is marked in place with a plain sentence, the last good result stays visible, and export is blocked until it is fixed or turned off.

### 4.6 Hand edits must survive

This is the hardest part of the design. A support tip points at a spot on the surface. If an earlier step changes the mesh, triangle numbers change too.

- Store the **position and direction** of the spot, never a triangle number.
- On each re-run, find the spot again and mark it **held**, **moved** (within a set distance) or **lost**.
- Lost items stay in the list with "Re-place" and "Remove" buttons. They never vanish or jump silently. Export asks you to confirm while any are lost (my call).
- Automatic and hand supports are two steps. Re-running the automatic step keeps your hand edits, which are a list of add, move, resize and remove.
- Each hand edit in that list can be turned off or re-ordered on its own.
- A spot is stored as position and direction. Found again within 0.05 mm it is **held**, within 0.5 mm **moved**, else **lost**. Only faces within 30 degrees of the stored direction count.
- A tip rides along when an earlier step moves, turns or scales its model.
- Mesh operations pass on which original surface each new face came from. Faces made by later operations carry that label, so a tip does not settle on a new face.
- "Moved" tips are always shown to you.

### 4.7 Two kinds of history

| | Steps | Edit history |
|---|---|---|
| Answers | How is this part made? | What did I do, and when? |
| Jump | Preview any step; nothing changes | Return the project to any earlier moment |
| Re-order | Yes | No. Each entry depends on the one before |
| Saved in the project | Yes | Yes |

If you go back and then make a new edit, the old future is kept as a side branch, not deleted.

**Different from your words:** you asked to re-arrange history. Steps and hand edits can be re-arranged. The time log cannot, because "undo a move before it happened" has no meaning. **Decided: this split is fine.**

### 4.8 The project file

A ZIP holding readable JSON for the graph, edit history and settings, with source meshes as separate entries. 

**After a program update (my call):** the project always saves the last result of each automatic step, such as generated supports. If an update changed how that step works, the saved result stays in use and the step shows "newer version available". It is recomputed only when you accept that or change something it depends on. Exact matches between different computers are not promised until measured.

## 5. Operations

**Shared by resin and FDM:** import, export, place (move, turn, scale, lay on face, arrange), repair, cut, boolean, attach, hollow, drain hole, infill, skin, tree supports, fin supports, support edits.

| Operation | How it works |
|---|---|
| Import / export | Any step that gives bodies can be exported, and a file can enter the graph anywhere. STL, OBJ, PLY, 3MF, AMF, FBX. G-code is covered below |
| Repair | Stages: join points, drop bad faces, fix direction, fill holes, and an optional rebuild for badly broken meshes. Keeps hollow interiors. Reports what it changed; a mesh it cannot repair is refused with an error, never silently changed |
| Boolean | Join, subtract, intersect, with a **clearance** amount. Cut a hole using a peg, set 0.2 mm, and the hole is 0.2 mm larger than the peg on every side, so the peg fits. Uses Manifold: a mesh goes in as it is, and repair runs only when Manifold refuses it |
| Attach | Pick a point on each model and they join there. Turn and offset can be adjusted. The attached model follows when the other moves or changes. Points are stored like support tips (4.6), so they survive earlier edits |
| Cut | Split a model with a plane you place in the view. Keep both halves or one. Each half becomes its own model in the scene and stays linked to the cut, so moving the plane updates both |
| Skin | See below |
| Hollow | Even wall thickness measured in 3D. The cavity stays a separate body |
| Infill | One pattern library. Resin gets solid walls inside a cavity, open so resin drains. FDM gets the same pattern as lines |
| Drain hole | Click to place; round or many-sided; optional plug. Warns about any cavity that cannot drain |
| Supports | Contact tips, trunks and bases are shared. Resin and FDM have their own rules and presets |

**Automatic supports by rules (decided).** You build a list of rules of any length. Chitubox's version (`docs/research/images/chitubox-magic-support.png`) is the reference; ours is open-ended.

Each rule has two halves:

- **Where:** islands, lowest points, overhangs in an angle range, edges, area size, height range, or an area you painted. Conditions can be combined.
- **What:** any support type, including ones you made yourself; shape (vertical, angled, tree, fin); tip, trunk and base sizes; spacing.

Rules run in order, and each sees what earlier rules already hold. Add, remove, copy, turn off and re-order them freely. Save the list as a named profile, and import or export it. "Merge supports" can be set per rule. Hovering over a rule highlights the supports it made. Resin and FDM use the same rule list with their own support types.

Example: heavy vertical at the lowest points, then medium trees on overhangs over 45 degrees, then light on islands under 1 mm².

**Skin (decided: fuzzy skin and similar textures, as in OrcaSlicer).** A surface texture on the outside of a part, for both printer types. We match OrcaSlicer's options:

- **Patterns:** classic random fuzz, Perlin, billow, ridged, Voronoi cells and ripple.
- **Where:** outer walls, holes, both, all walls, or painted areas only. First layer on or off.
- **Settings:** depth, point distance, feature size, detail levels, and ripple count and offset. Starting values from OrcaSlicer: 0.2 mm depth, 0.3 mm point distance, 1 mm feature size.
- **FDM only:** make the texture by moving the nozzle, by changing the flow, or both. OrcaSlicer's flow modes need variable-width walls, so those two arrive with them in milestone 8.

How it works here:

- One step serves both. It shifts the outline of each layer: FDM walls follow it, resin images show it. The mesh changes only if you export it from that step.
- It uses a saved random seed, so the same project always gives the same texture. OrcaSlicer's random fuzz does not do this.
- Support contact spots stay smooth, so tips still hold (my call).

**Multi-material, FDM only (you asked).**

- Set a filament per model, per body, per painted area, for infill, for supports and for the support layer that touches the part.
- Machines with one nozzle and a filament changer, and machines with several tools.
- Filament order is chosen to reduce changes. Purge amounts can be set per pair of filaments. A purge tower is included, and purging into infill or supports is an option.
- Colours and filaments are read from and written to 3MF.
- Interlocking edges between materials, so they hold together.
- OrcaSlicer has working code for all of this to translate.

**G-code.** Export is the FDM result. Import shows the paths and can turn them into solid beads for viewing. It cannot recover the original model, because G-code does not contain it.

**Resin only:** resin profiles, exposure, layer images, anti-aliasing, island, suction and peel checks, rafts.
**FDM only:** filament profiles, multi-material, walls, top and bottom layers, grid supports, ironing, non-planar, print fixtures, G-code.

**Print fixtures** follow the method in your video: print half the part and a holder, pause, turn the half over into the holder, and print the rest on its flat face. See `docs/research/flip-fixtures.md`.

## 6. Resin output

- Layers are drawn on the CPU straight into the compressed form. One full image is about 95 MB, so images are never all held at once. Your existing jobs run to 5,507 layers.
- Anti-aliasing: exact edge coverage to grey levels, optional vertical smoothing between layers, optional blur in mm, and a minimum grey per resin. Faint grey may not cure at all.
- First format: `.pp1m`, for your Anycubic Photon P1 Max (11520 x 8640, 24.8 micron pixels). Your own files confirm the model and the layer coding.
- Then the other Anycubic files, `.goo`, plain `.ctb` and `.sl1`:

| Format | Endings | Printers |
|---|---|---|
| Anycubic PWSZ | `.pp1m`, `.pp1`, `.pm4u`, `.pm7`, `.pm7m`, `.pwsz` | Newer Anycubic |
| Older Anycubic | one per machine, `.pws` to `.m5sp` | Older Anycubic |
| `.goo` | `.goo`, `.prz` | Elegoo; `.prz` for one Phrozen |
| `.ctb`, version 3 | `.ctb` | Those that Chitubox slices for without encryption |
| `.sl1` | `.sl1`, `.sl1s` | Prusa |

- **Encrypted `.ctb` is left out (my call).** It needs a vendor's hidden keys and carries a notice against reverse engineering.
- The screen size is a machine profile value. Anycubic states both 24.8 micron pixels (285.696 x 214.272 mm) and 285.5 x 214 mm. Chitubox and Encrust use the second, UVtools the first. The two differ by 0.07% in width and 0.13% in depth. Files cannot settle which is right; a measured print does, in milestone 12.

## 7. FDM output

Pipeline: outlines, surface types, walls, infill, supports, path order, G-code. Classic walls come first; variable-width walls after.

**Thick inner layers (you asked).** The layer height you set is for the inside: inner walls, infill, and flat tops and bottoms. The outer wall of each layer can be split into several fine layers, each following the model at its own height, so slopes look like a fine print and the inside prints fast. It can be set for a model or a painted area, or only where a thick layer would show a step. The way is that of a fork of OrcaSlicer; see `docs/research/thick-inner-layers.md`. Heights therefore belong to each path and never to the layer alone, and the order of printing keeps the nozzle clear of what already stands higher.

**No FDM printer is available, so FDM stays marked "experimental" until someone prints with it.** Until then:

- a separate checker reads only the G-code and tests amounts, limits, bounds and unsupported beads;
- results are compared with PrusaSlicer and OrcaSlicer on the same models.

This finds wrong output. It does not prove print quality.

## 8. Profiles

- **Machine:** build size, resolution, layer height range, limits, output format.
- **Resin** and **filament:** each belongs to a machine and can be copied to another machine of the same kind. Copying lists the values that may need re-testing.
- **Print settings:** layer height, supports and similar.
- All can be imported and exported as readable files. OrcaSlicer JSON is the first outside format.
- A changed value shows in bold with the original beside it and a revert arrow. "Changed only" filters the list.
- No invented exposure values. A resin value names its source, or the field is left empty for you to fill in.

## 9. Window

egui and wgpu, as in Seamwright, using the design rules in `docs/research/history-and-ux.md`, which has sketches of each screen.

- **Workspaces:** Prepare, Support, Preview, Graph.
- **Left:** tools. **Top:** options for the current tool. **Right:** objects, steps, settings. **Right edge:** layer slider. **Bottom:** problems list and running tasks.
- Panels never cover the model.
- Ctrl+K finds any command. Every key can be changed.
- Every tool shows a live preview and its keys in the status bar.
- The problems list covers mesh, islands, suction, lost anchors and profiles. Each row has "Go" and, where possible, a fix button.
- A beginner can go printer, resin, drop file, supports, slice and export without seeing the graph.

## 10. Commands, scripts and MCP

- **A command is the only way to change a project.** Each has an id, typed settings and a handler. Buttons, keys, scripts, MCP and tests all call it.
- New commands appear in MCP and search with no extra work.
- Long work returns a job id with progress, cancel and wait. Seamwright's version lacks this, so it is new.
- It runs with no window, so scripts and tests can slice on a plain server.
- Outside programs connect on this computer only, with an access key, and it is off until turned on.
- **Add-ons.** First, any language through the JSON interface, or a Rust crate built in. Later, small scripts inside the program using Rhai, a script language written in Rust.

## 11. Worker threads

**You asked** for workers that finish all rendering tasks, then all UI tasks, and so on. The design does that:

- One pool of workers and an ordered set of queues: **render, interface, live preview, slicing, background**.
- A free worker takes from the first queue that has work, so later queues wait until earlier ones are empty.
- Long work is cut into short pieces, and each worker looks at the render queue again between pieces.
- Two workers are kept for the render and interface queues (one on small processors), and the rest run at lower priority. Queue order alone made frames stutter badly, because a running piece cannot be interrupted. With these two measures the trial still missed some frames, for a reason not yet known.
- Every job can be cancelled. Out-of-date results are dropped.
- Results do not depend on the number of workers. Tests compare one, two and seven workers exactly.

**Limit:** window events, the egui pass and the final screen update stay on the main thread, because the window toolkits need it. The interface queue does the work that feeds them.

The Encrust crates we would copy contain about 200 uses of rayon, a library with no priorities. Those loops move to our pool as each crate is copied. Two pools would fight over the same cores.

## 12. Profiling

From the first commit:

- one line declares a named scope; scopes nest and work inside worker tasks;
- every step and task gets one automatically;
- each step shows its last run time in the step list;
- a Profiler panel shows frames, workers and queues, and saves a file;
- detailed scopes are compiled out of release builds. Step times always stay on.

Start from `seamwright-prof`. Its rule against scopes inside tasks is dropped, because per-layer times matter here.

## 13. Program layout

| Crate | Holds |
|---|---|
| `vulcan-prof` | Scopes |
| `vulcan-task` | Workers, queues, cancel, progress |
| `vulcan-geom` | Meshes, places on a surface, painted areas, skins, 2D outlines, slicing to outlines |
| `vulcan-shape` | Booleans, distance grids, hollowing, patterns, drain holes, plane cut, making a cutter larger, rebuild. Depends on `vulcan-geom`, `vulcan-task` and `vulcan-prof` |
| `vulcan-graph` | Steps, evaluator, stored results, edit history, project file |
| `vulcan-profile` | Machine, resin, filament and print profiles |
| `vulcan-ops` | Shared operations |
| `vulcan-support` | Resin supports: finding spots, rules, trees, braces, rafts, changes by hand |
| `vulcan-resin` | Layer images, checks, print files |
| `vulcan-fdm` | Walls, infill lines, FDM supports, paths, G-code |
| `vulcan-io` | Mesh formats |
| `vulcan-cmd` | Command registry, jobs, control interface |
| `vulcan-mcp` | MCP server |
| `vulcan-render` | 3D view, gizmos |
| `vulcan-ui` | Window and panels |
| `vulcan` | The program, with or without a window |

Slicing is copied from Encrust with the corrected import step (section 2).

Only `vulcan-ui` and `vulcan` may use egui. Continuous integration checks this and runs every test on all three systems.

Versions seen in December 2026: egui 0.38, which needs wgpu 30 rather than 31. FBX reading uses `ufbx`, a small C library, so a C compiler is needed to build. Booleans use the Manifold library, so building also needs CMake and a C++ compiler.

## 14. Your decisions (2026-12-22)

1. **Licence:** AGPL-3.0-only.
2. **Starting point:** copy chosen Encrust parts and build our own core.
3. **History:** steps and hand edits can be re-ordered; the time log can only be jumped through.
4. **Automatic supports:** a list of rules of any length. You configure which supports apply where. More flexible than Chitubox.
5. **Attachment:** models join each other at specific points.
6. **Boolean tolerance:** one clearance amount, so one object fits inside a hole made from it.
7. **Test prints:** after the rest of the software works. You already have resin profiles.
8. **Added:** skin options for FDM and resin, and multi-material for FDM.

9. **Skins** means fuzzy skin and similar textures, as OrcaSlicer has.
10. **Cut tool:** yes.

Removed as a result: pegs and sockets, clearance test series, and the exposure test builder.

On 2026-12-29:

11. **Thick inner layers:** added, after a fork of OrcaSlicer that prints the inside in thicker layers than the outside.
12. **Order:** usability, themes and updates of the window come before the work on FDM, because there is no FDM printer yet.

## 15. Biggest risks

| Risk | How we find out early |
|---|---|
| Resin output does not print correctly, and we learn it late because test prints come last | Compare every layer with the same model sliced by Chitubox or Photon Workshop, pixel by pixel, from milestone 0 on. This finds format and shape errors. It cannot find problems with support strength, exposure or the true screen size. The first trial found and fixed one shape error; small ones are left to explain |
| Hand edits get lost when steps move | The trial passed, but no edit in it remeshed or smoothed a surface, and Manifold's face labels are untested. Test both when those operations are built |
| Large models are slow | Target: your largest job from STL to saved file in 82 s or less on your computer, or Chitubox's time if faster (not yet timed) |
| The screen stutters while slicing | Kept-back workers reduce it. Find where the main thread's time goes in the missed frames |
| Repair fills a hollow part, or there is no repair that works | No repair in our language has passed yet, and the trial one filled cavities. Write our own, test it with a hollow box and a damaged dense mesh |
| FDM looks right but prints badly, multi-material most of all | Marked experimental; needs a volunteer with a printer |
| Encrust changes licence later | We copy one fixed commit, which stays AGPL-3.0 |
