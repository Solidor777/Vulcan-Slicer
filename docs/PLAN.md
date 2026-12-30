# Vulcan Slicer: roadmap

**Status: approved on 2026-12-22. Order changed on your word on 2026-12-29. Design: `docs/superpowers/specs/2026-12-22-vulcan-slicer-design.md`.**

Resin comes first, because that is the only printer available. How the program is used and how it looks comes next. Filament (FDM) follows, since there is no filament printer yet. Within that, the order follows your priority list, except where noted at the end.

Rules for every milestone:

- It ends with a program you can run, passing tests on Windows, macOS and Linux.
- No milestone waits for a test print. All prints are in milestone 12. Until then, resin output is checked by comparing it with other slicers, pixel by pixel.
- Every new operation arrives complete: command, step, on-screen tool, MCP access, profiler scope, undo and tests.
- We walk through its design together, then a task-by-task plan is written for that milestone only.
- Copied code gets its `docs/PROVENANCE.md` line in the same commit.

## Milestone 5b: Print checks, repairs and views

The design is `docs/superpowers/specs/2026-12-30-print-checks-and-views-design.md`, the plan `docs/superpowers/plans/2026-12-30-print-checks-and-views.md`. (Your words of 2026-12-30.)

- One list of all that can spoil a print: islands, overhangs, resin traps, suction cups, touching bounds, print height, empty layers. Each with its remedies.
- Three repairs of the layers, off at the start: remove specks, join gaps, skip empty layers.
- X-ray and wireframe. Issues, supports and holes stand out in them.
- A graph of the peel force of each layer, and the model in its colours.
- The other views of UVtools: comparisons, outlines, rulers and measuring in the layer picture; colours by overhang and layer kind, balance, box, play and turntable in the 3D view; a table and one picture of all layers.

**Done when:** each of the seven kinds is found on a model made for it, each remedy works and can be undone in the window, a file without repairs is the same byte for byte as before, and x-ray draws 2.2 million triangles in 33 ms or less.

## Milestone 6: Use and looks

You asked for this before the work on filament. It needs no printer. Where each point comes from stands in brackets.

**Themes**

- Theme editing in the settings window. The stock dark and light themes are the starting points: copy one, change its colours and see the change at once, then save it under a name. (Your words, 2026-12-25.)
- One theme colours the whole program, the graph, the layer picture and the 3D view too, where some colours are still fixed in the code. (This roadmap; it was milestone 10 in the old order.)
- Marks that can be told apart: paint and a drill hole on a selected model are both orange today. (`docs/TODO.md`, "Changing the shape".)

**Use**

- Go through the whole program as a newcomer would, in the real window: from choosing a printer to a saved print file, then every tool, panel and dialog. Hold it against section 9 of the design and the rules and complaints in `docs/research/history-and-ux.md`. List every place where a person has to guess, search, wait or click too often, or where things that belong together look different. Go through the list with you if you are there, then mend it. (Your words of 2026-12-29; "good UX" in your first message.)
- Names in the window are brief, and longer descriptions stand in the hover text. Go through every text once. (Your words of 2026-12-30.)
- Commands that cannot run are greyed and say why: "Ungroup", "Replace file", "Fold". (`docs/TODO.md`, "Bugs".)
- Two controls are no longer both named "Cut". (`docs/TODO.md`, "Changing the shape".)
- A message about a cutter that also cuts another part waits for the end of a drag. (`docs/TODO.md`, "Changing the shape".)
- Choosing "both" again after one half of a cut was deleted brings the half back. (`docs/TODO.md`, "Changing the shape".)
- After a check that failed, the islands of the earlier shape no longer stand in the list as if they were true. (`docs/TODO.md`, "Resin supports".)
- A frozen step shows its triangle count and time after opening a project. (`docs/TODO.md`, "Bugs".)
- An import that ends during a drag leaves the drag one entry in the history. (`docs/TODO.md`, "Bugs".)
- The import dialog names its file kinds in words, not by a row of over thirty endings. (Review of milestone 5.)
- Dropping files from the file manager onto the window, tried for real. (`docs/TODO.md`, "Not proven".)
- An import asks for the unit where the file does not say it: millimetres, centimetres or inches. It starts at millimetres. (Your words of 2026-12-29.)
- Save the project under any name and in any place, as often as you like, and any step's result as any file kind we write. "Save as" and "Export" do this today; the walk checks that nobody has to search for them. (Your words of 2026-12-29.)
- A layer slider with two ends, to look at a range of layers. (Your words of 2026-12-29.)
- Slicing starts by itself when Preview opens, and again after each change while it is open. It runs in the background, and a new change stops the old run. A setting switches this off; it starts switched on. (Your yes of 2026-12-29.)
- Fill the plate with copies of a model. (Your words of 2026-12-29.)
- The price of the resin a print uses, shown where the resin has a price in its profile. Without one, nothing is shown. (Your words of 2026-12-29.)

**The graph, after Houdini's**

- Template a step: a switch on its node shows that step's result faintly in the 3D view, beside the step you are working on. (Your words of 2026-12-29; `docs/research/history-and-ux.md`.)
- Copy, cut and paste steps in the graph, within a model and from one model to another, with their settings and the wires between them. (Your words of 2026-12-29.)
- Neighbouring steps already fold into one named node. That node can be copied and pasted as one, and opened again after. (Your words of 2026-12-29.)

**Speed**

- The view stays smooth while slicing. Find where the time goes in the frames that are still missed. (The design, sections 11 and 15.)

**Done when:**

- You copy the stock dark theme, change a colour, and see every panel, the graph and the 3D view follow at once. After a restart the theme is still there.
- In both stock themes all text and marks can be read: contrast of at least 4.5 for text and 3 for marks, measured.
- A person or agent new to the program gets from a model file to a saved resin print file with nothing but the window, and never needs the graph.
- You fold three steps of one model into a node, paste it onto another model, and it works there with the same settings. A step switched to template is seen faintly while you change a later one.
- Each fault above is gone when you try it in the window, and the list of the walk has no open entry.
- While the largest job slices, no frame of the view takes longer than 33 ms, the limit set for the first trials.

## Milestone 6b: Exposure of parts

The design is `docs/superpowers/specs/2026-12-30-exposure-of-parts-design.md`. You answered its questions on 2026-12-30.

- Supports get an exposure time of their own. Where a support reaches into the model, the model's time counts. Bottom and transition layers keep one time. (Your words of 2026-12-30.)
- Any part can have a time of its own, not only supports: two models on one plate can be lit for two different times. (Your words of 2026-12-30.)
- One command makes the plate for calibration: copies with rising times and number tags. (Your words of 2026-12-30.)
- As many printers as possible. The machine's profile says how: the same height lit again (`.ctb`; `.goo` with a switch), Anycubic's second picture, or a darker grey where a printer takes only one exposure in a layer. The last is off at the start and needs a test with each resin. (Your words of 2026-12-30.)

**Done when:** with no second time set, every file is the same byte for byte as before; with one set, each pixel of the model gets the model's time and each other support pixel the supports'; UVtools opens the files with repeated heights.

## Milestone 6c: More resin printers

From the audit you asked for on 2026-12-30: 65 of the 154 printers UVtools knows are served.

- Files for Creality's Halot printers (`.cxdlp`, `.cxdlpv4`): 13 more printers, the most any one family adds. Encrypted files stay out.
- Light power as a setting of a resin. `.goo` and `.ctb` files get full power today.
- Print files saved by Photon Workshop for the newest Anycubic printers can be opened.
- For each kind of file, layers compared pixel by pixel with those of another slicer. Only files for the P1 Max were.

**Done when:** each new kind of file reads back unchanged and opens in UVtools, and the comparison holds for every kind that another slicer here can write.

## Milestone 6d: Printers that read G-code in a ZIP

Your yes of 2026-12-30. UVtools lists 25 resin printers that read such files (Nova3D, some Phrozen and others). They are said to be the only ones that can light a height twice without moving the plate.

- Write and read these files, with machine profiles for the printers.
- Exposure of parts works with them from the start.

**Done when:** the files read back unchanged and open in UVtools.

## Milestone 7: FDM core (experimental)

- FDM machine and filament profiles, with OrcaSlicer profile import.
- Walls, top and bottom layers, infill from the shared library, bridges, seams, brim and skirt.
- Cooling, retraction, time estimate, G-code for Marlin and Klipper.
- G-code import and path preview.
- The separate G-code checker, and comparison with PrusaSlicer and OrcaSlicer.
- Skins on FDM walls, using the step from milestone 4.
- Ironing. It is small and fits with top layers. Starting values: 10% flow, 0.1 mm spacing, 20 mm/s, off by default.
- Ready for thick inner layers, which come in milestone 8, so that nothing here is built twice. The height belongs to each path, not to the layer. Outer wall, inner walls and infill are separate results. One place decides what is printed before what. The checker and the preview read each line's own height. The list is section 6 of `docs/research/thick-inner-layers.md`.

**Done when:** a set of test models passes the checker and matches the other slicers within stated limits. A layer that holds lines of two heights is written, checked and shown right. A volunteer print is needed to remove "experimental".

## Milestone 8: FDM supports and thick inner layers

- Standard grid supports with easy-release top layers.
- Tree and organic supports.
- Support fins, starting from the source project's FDM sizes and test models. Its sizes are tuned for a 0.4 mm nozzle only, and its newest automatic layout is marked as not print tested.
- Automatic rules and manual editing, reused from milestone 3.
- Variable-width walls, and the skin modes that change flow.
- Thick inner layers, after the fork of OrcaSlicer you named (`docs/research/thick-inner-layers.md`):
  - You set the layer height for the inside, and how many fine layers the outer wall gets in each. The window shows the height of both. It starts switched off.
  - Each fine layer follows the model at its own height. Inner walls, infill, and flat tops and bottoms stay thick.
  - For a whole model or a painted area, or only where a thick layer would leave a visible step. A tool shows where it gains most and can paint those places.
  - Thin parts and small text stay whole. Where fine meets thick on one wall, the two join in a slant.
  - Own speed, fan and flow. Skins work with it.
  - Fine layers are printed before the thick rest, lowest first. Supports beside them are printed after them or stand far enough away for the nozzle.

**Done when:** the checker finds no unsupported beads across the test models. With thick inner layers on, an upright wall, a slope, a dome, an overhang on supports, small text and a half-painted model also pass: the nozzle meets nothing that already stands, the plastic adds up to the volume of the same model without them within the limit of milestone 7, and the steps on the slope are as small as those of a print that is fine all through. The preview shows both heights, and the time stands beside that of the all-fine print. It stays untested in print here; the author of the fork reports prints with one material on one printer.

## Milestone 9: Multi-material FDM

- Filament per model, body, painted area, infill, supports and support contact layer.
- Filament changers and multi-tool machines.
- Filament order, purge amounts, purge tower, purging into infill or supports.
- Interlocking edges between materials.
- Thick inner layers on parts of several filaments: each filament prints the fine layers of its own walls.
- Colours in 3MF, in and out.

**Done when:** the checker confirms each area gets its filament and every change is purged, and the change count is compared with OrcaSlicer on the same models.

## Milestone 10: Non-planar and fixtures

- Printer-head shapes and a collision check that blocks export.
- Non-planar, first method: bend the model, slice it flat, bend the paths back. Three axes only.
- Non-planar, second method: curved top surfaces.
- Print fixtures: find the best cut, split with the cut tool, build the holder, and make one print job with a pause.

**Done when:** all test jobs pass the collision and support checks. Both stay experimental until someone prints them.

## Milestone 11: Scripts and add-ons

- Scripts inside the program, with a script editor.
- Guide and examples for writing a new operation, panel or file format.
- A stable, versioned interface for add-ons.

**Done when:** a person or agent new to the project adds an operation using only the guide.

## Milestone 12: Test prints and first release

- Resin prints on your P1 Max with your own profiles: size, supports, hollow and drained parts, clearance fits, skins and fins. Fix what they show.
- Tune support sizes and the peel and suction limits from the results.
- Measure a printed part to settle the screen size in the P1 Max profile.
- One small supported part with a long extra time for supports: is the second picture lit, and does the plate move between?
- Look for volunteers with an FDM printer, an Elegoo that reads `.goo`, and a printer that reads `.ctb`.
- Installers for all three systems, with the app icon, and a user guide.

**Done when:** the resin prints pass, and the release says plainly what is still experimental.

## Where each request lands

| You asked for | Milestone |
|---|---|
| Step graph, history, re-ordering, previews | 1 |
| Import and export at any step | 1, 2 (G-code in 7) |
| Model placement | 1, 2 |
| Supports for SLA | 3 |
| Supports for FDM | 8 |
| Support fins | 5 (resin), 8 (FDM) |
| Tree / organic supports | 3 (resin), 8 (FDM) |
| Automatic supports by rules | 3, 8 |
| Manual support editing | 3, 8 |
| Hollowing, drain holes | 4 |
| Infill | 4 (resin), 7 (FDM) |
| Anti-aliasing | 2 |
| Model attachment | 4 |
| Model repair | 2 basic, 4 full |
| Booleans with tolerance | 4 |
| Ironing | 7 |
| Machine profiles | 2 (resin), 7 (FDM) |
| Resin profiles | 2 |
| Filament profiles | 7 |
| Skins | 4 (resin), 7 and 8 (FDM) |
| Cut tool | 4 |
| Multi-material | 9 (its data fields in 1) |
| Thick inner layers | 8 (made ready in 7, several filaments in 9) |
| Non-planar slicing | 10 |
| Print fixtures | 10 |
| Theme editing, stock dark and light themes | 6 (the two stock themes exist since 1) |
| Good UX | every milestone |
| Usability, looks and updates of the window before filament | 6 |
| Worker threads, profiling | 1 |
| Tool interface, MCP, scripts | 1, then 11 |
| Test prints | 12 |
| Open source, cross-platform | 1 |

Where this departs from your order, and why:

- **Earlier:** anti-aliasing, machine and resin profiles, and basic repair. The first resin slice needs them.
- **Later:** resin support fins. They reuse the contact tips built for standard supports.
- **Later:** everything FDM. There is no FDM printer to test it. On your word of 2026-12-29, usability, themes and updates of the window come before it.
- **Late:** scripts and add-ons. Their interface is to stay the same from version to version, and filament still adds new kinds of data (paths, filaments, G-code). Fixed earlier, it would have to be broken. Until then, any program can already drive Vulcan from outside.
- **Your additions** had no place in the order. Skins sit with the other surface work. Multi-material follows FDM supports, because it includes support filaments. Thick inner layers come with FDM supports: they need finished walls and the variable-width walls of that milestone, and supports must know about them.
