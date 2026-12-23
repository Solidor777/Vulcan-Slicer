# Vulcan Slicer: history and interface design research

Date: 2026-12-22. Scope: history model, graph presentation, user complaints, resin support editing, main window, onboarding, FDM ironing.

Skills used: desktop-ui:creative-editor-ux-design (with its Playbooks 8 and 9) and desktop-ui:desktop-ux-design.
Reading note: web pages were read through WebFetch and WebSearch, which return model summaries. Nothing here is an exact web quotation. Source code was read directly.
Markers: "Inferred:" is my reasoning. "Unverified:" is a claim I could not check at a primary source.

## 1. Houdini SOP networks

| Feature | Behaviour | Source |
|---|---|---|
| Display flag (R, blue) | Picks the node shown in the viewport | [flags](https://www.sidefx.com/docs/houdini/network/flags.html) |
| Render flag (T, purple) | Picks the node used for output. It follows the display flag unless separated | same |
| Bypass (Q or B, yellow) | Input passes straight to output | same |
| Lock (red) | Freezes the output geometry. No recook | same |
| Template (E, maroon) | Shows a node as visible, snappable reference geometry without displaying it | same |
| Re-wire | Click a connected output, then a new input. Delete a wire, or cut with Y-drag. Shake a node to disconnect it | [wiring](https://www.sidefx.com/docs/houdini/network/wire.html) |
| Drop on wire | Dragging a node onto a wire inserts it. Also select wire then Tab | same |
| Parameter panel | Shows the selected node. Several panes allowed. Pin holds a pane on one node | [parameters](https://www.sidefx.com/docs/houdini/network/parms.html) |
| Spreadsheet | Table of point, vertex, primitive and detail attributes, with filters | [geometry spreadsheet](https://www.sidefx.com/docs/houdini/ref/panes/geosheet.html) |
| Digital assets | A network wrapped as a reusable node, with versioning | [assets](https://www.sidefx.com/docs/houdini/assets/index.html) |
| Takes | Named, hierarchical sets of parameter overrides. Parameters must be included in a take to change there | [take list](https://www.sidefx.com/docs/houdini/ref/panes/takes.html), [forum](https://forums.odforce.net/topic/29648-how-to-apply-global-settings-in-takes/) |
| Caching and badges | Badges: error, warning, has data, needs cook, locked, unload, time dependent, "has take data" | [badges](https://www.sidefx.com/docs/houdini/network/badges.html) |
| Cook time | Performance monitor gives Cook, Cook (Self), count, average, min, max | [perfmon](https://www.sidefx.com/docs/houdini/ref/panes/perfmon.html) |

I found no documented always-on cook-time badge for SOP nodes. Unverified: the middle-click node info window shows cook time. Drop-on-wire can be turned off in a menu ([nodes](https://www.sidefx.com/docs/houdini/network/nodes.html), search summary).

What users find hard: display versus render flag is the recurring confusion. A typical case is geometry that shows in the viewport but not in the render ([forum search: odforce](https://forums.odforce.net/topic/18764-pyro-not-rendering-but-visible-in-viewport/); [flag course](https://thenodeinstitute.org/courses/introduction-to-visual-programming-with-touchdesigner/lessons/getting-to-know-the-software/topic/different-states-of-nodes/?v=a4b7f41804b0)). Unverified: this evidence is thin.

Inferred, for Vulcan: keep one "shown step" marker and one fixed "Output" end. Do not expose a second movable render flag. Keep bypass (call it "Turn off"), lock ("Freeze") and template ("Show as ghost"). Show per-step time from the scope profiler on the step row. That is better than Houdini, where it sits in a separate pane.

## 2. History in other editors, and broken steps

| Program | Model | When a move or edit breaks a later step |
|---|---|---|
| Fusion 360 | Linear timeline with a draggable rollback marker. A feature can move only between its parents and children | Affected features are recomputed and marked yellow (warning) or red (failed). Fix by reselecting references ([lesson](https://www.varsitytutors.com/learner/subjects/autodesk-fusion-360/lessons/editing-timeline-features), third party). Steps after the marker are not computed, so errors stay hidden until you roll forward ([Autodesk University article](https://medium.com/autodesk-university/debugging-your-fusion-360-design-827f8ecd9b62), search summary) |
| FreeCAD | Dependency tree | Topological naming: an edit renames Face13 to Face14 and a sketch jumps to the wrong face. Version 1.0 added a naming algorithm that (1) flags the broken reference, (2) suggests a replacement, (3) repairs only when confident. It does not fix every case. Advice remains: attach to datum planes, not faces ([wiki](https://github.com/FreeCAD/FreeCAD-documentation/blob/main/wiki/Topological_naming_problem.md)) |
| Onshape | Feature list with rollback bar. Separate immutable versions, branches, merge, restore | Failed features turn red; hovering shows the reason ([forum](https://forum.onshape.com/discussion/29258/extruded-feature-fails-to-generate-what-is-this-red-thing), search summary). A Repair panel shows where a lost reference was, lets you replace it and propagate, and can show the "healthy moment" ([repair](https://cad.onshape.com/help/Content/Document/repairing.htm), [versions](https://cad.onshape.com/help/Content/versionmanager.htm)) |
| Plasticity | Direct modeler with no parametric feature history ([review](https://digitalproduction.com/2023/10/04/plasticity-3d-cad-for-artists/), search summary) | Not applicable. Unverified: undo only |
| Grasshopper | Node graph | Orange is warning, red is error, a balloon holds the message. Disabled is dull grey and stops data. Preview-off is a separate state ([primer](http://grasshopperprimer.com/en/1-foundations/1-2/1_grasshopper-object-types.html)) |
| Blender | Linear modifier stack with per-modifier viewport and render toggles and "pin to last" | The error text draws inside the modifier panel (blender/source/blender/modifiers/intern/MOD_ui_common.cc:90-95). Illegal moves are refused with a reason, for example "Cannot move above a modifier requiring original data" (blender/source/blender/editors/object/object_modifier.cc:432-503). Applying a disabled modifier is refused (object_modifier.cc:871) |
| Affinity | Live filter layers | Drag to reorder or to scope a filter to one layer; double-click to edit; mask it ([help](https://affinity.help/photo2/en-US.lproj/pages/Layers/livefilters.html)) |
| Photoshop | Adjustment layers and Smart Filters (need a Smart Object). Reorder, toggle, mask | Order changes the result; there is no failure state to report ([search: Adobe help](https://helpx.adobe.com/photoshop/desktop/effects-filters/smart-filters/apply-and-manage-smart-filters.html), fetch blocked) |

Licence: the Blender file read is GPL-2.0-or-later (MOD_ui_common.cc:1-3). Copy ideas freely. Copying code affects Vulcan's licence.

### Design rules for Vulcan (Inferred)

1. The hard part for a slicer is the same as topological naming. Manual supports, drain holes and painted regions point at a surface that upstream steps can change (rescale, hollow, repair, boolean).
2. Never store a triangle index alone. Store an anchor: {object id, position and normal in object space, barycentric point, source-mesh hash, triangle provenance id}.
3. On recompute, re-project each anchor. Accept if distance and normal angle are under tolerance. Otherwise mark it Lost. Never silently move it. Follow FreeCAD's "identify, suggest, repair only if confident".
4. Step status: OK, Warning, Failed, Stale (needs recompute), Off, Frozen. Use icon plus text, not colour alone.
5. A failed step keeps the rest visible: show the last good result, grey the later steps as "blocked by step N", and offer "Go to problem".
6. Refuse impossible moves at drag time with a sentence, as Blender does. Allow legal but risky moves, then report.
7. Recompute through the end after every reorder, in the background, so errors do not hide as they can behind a rollback marker.
8. A blocked or stale result must never be exportable without a clear warning.

## 3. What to show hobby users

| Option | Good | Bad |
|---|---|---|
| Plain step list | Familiar (Blender stack, Fusion timeline, layers). Order reads top to bottom | Cannot show branches, shared inputs or booleans well |
| Node graph | Shows everything; instancing and branches | Flags, wires and layout are a skill to learn (section 1) |
| One data set, two views | Beginner sees a list; expert opens the graph | Needs one rule for how branches appear in the list; two UIs to test |

Recommendation: one data set, two views. Ship the list first. Make the graph a separate "Graph" workspace.

- Data: a directed acyclic graph. Node = {stable UUID, type, typed parameters, input ports, enabled, frozen, label, schema version}. Cached outputs are keyed by hash(node type + version + parameters + input hashes). The graph, not the list, is saved.
- List view: the chain that ends at the selected object's Output, in evaluation order. A side input (boolean cutter, attached model) is an indented, collapsible sub-list. A node used twice shows a "shared" mark.
- Machine, resin and filament profiles are inputs to the Slice step. Inferred: this lets "change printer" recompute only what depends on it.

### Undo log versus operation graph

They are two different things and need two different panels.

| | Operation steps (the graph) | Undo history (the log) |
|---|---|---|
| Answers | How is this part made? | What did I just do? |
| Contents | Nodes and parameters | Transactions on the document: add node, set value, reorder, delete |
| Jump | Move the "shown step" marker. Changes nothing | Restore an earlier document state |
| Re-arrange | Drag a step. This edits the graph | Not re-orderable. A reorder is one new log entry |
| Saved | Yes, in the project file | Optionally, with named snapshots |

"Jump to any point in the history" has both meanings. Offer both: click a step to preview it (a blue bar says "Showing step 3 of 7. Supports and slice are not shown. [Show final]"), and click a log entry to go back in time. "Re-arrange history" means re-ordering steps. Do not let users re-order the undo log; entries depend on each other.

Also provide named versions ("Save version", read-only, restorable), as Onshape does. Defer branches and merge. Takes map to "variants" (for example two support setups); defer them too, but keep parameters addressable by (node id, parameter name) so they can be added.

One gesture, a slider drag or a support brush stroke, is one log entry. A live preview that is cancelled leaves no entry (skill Playbook 8). Every entry is a serialisable command, which is also the script, MCP and test surface.

## 4. Documented complaints

**Settings are hard to find or to compare**
- Cura: asks for an "only modified" filter ([#12669](https://github.com/Ultimaker/Cura/issues/12669), [#3713](https://github.com/Ultimaker/Cura/issues/3713)); slow hunting for settings, closed as won't do ([#696](https://github.com/Ultimaker/Cura/issues/696)).
- OrcaSlicer: changed values only marked orange, no view of saved value; asks for a "Modified" tab ([#15271](https://github.com/OrcaSlicer/OrcaSlicer/issues/15271)).
- Bambu: parameter organisation hard to learn ([forum](https://forum.bambulab.com/t/lets-talk-about-my-ideal-version-of-bambu-studio/213135)).

**Profiles and unsaved-change dialogs**
- PrusaSlicer: linked print, filament and printer profiles are non-obvious; padlock inheritance unclear; a profile can vanish when its linked printer is deleted ([#14635](https://github.com/prusa3d/PrusaSlicer/issues/14635)).
- OrcaSlicer: "Transfer / Discard" with "Old / New value" columns; direction and source unclear; some users lost settings ([#4422](https://github.com/OrcaSlicer/OrcaSlicer/issues/4422), [#9477](https://github.com/OrcaSlicer/OrcaSlicer/issues/9477), [#11487](https://github.com/OrcaSlicer/OrcaSlicer/issues/11487)). #11487 was closed after tooltips and a wiki page were added.

**Panels cover the model, wasted space, extra clicks**
- Bambu: cut and support tool panels sit over the model and cannot be moved ([forum](https://forum.bambulab.com/t/bambu-studio-ui-over-model-problem/215036)).
- OrcaSlicer: redesign added clicks, hid fan and status data, large printer thumbnails ([#11148](https://github.com/OrcaSlicer/OrcaSlicer/issues/11148)).

**Missing direct manipulation**
- Bambu: no area-limited support blocking, no per-region settings, modifiers float above the plate ([#7081](https://github.com/bambulab/BambuStudio/issues/7081)).

**Consistency and look**
- Bambu: dated look, many pop-ups, overlapping File and Edit menus, mixed terms (same forum thread, 213135).

**Speed**
- PrusaSlicer: slow settings tab switching and scrolling on Windows ([#13173](https://github.com/prusa3d/PrusaSlicer/issues/13173)).

**Money and ads (resin)**
- Lychee: ads on export in the free tier; Pro removes them ([review search: 3dprinterly](https://3dprinterly.com/best-slicer-software-for-resin-3d-printers/)). Reviews disagree on when ads appear. Unverified.
- Chitubox: free tier limited; Pro is an account-bound licence that needs internet ([account doc](https://docs.chitubox.com/en-US/chitubox-pro/v1.4.1/setting-up/manage-your-account-and-license), search summary). A third-party post says Pro auto supports can fail on sharp overhangs ([post](https://theindustrialmaker.com/software-digital-tools/slicer-software/three-chitubox-pro-auto-support-failures-and-how-to-fix-them)).

Gap: I found no solid forum or tracker evidence about the Chitubox or Lychee interface itself. Cura's forum pages returned 403.

Lessons (Inferred): show changed values with the old value beside them and a revert button; dock tool options outside the viewport; replace jargon dialogs with sentences ("Keep my 0.05 mm" / "Use the file's 0.03 mm").

## 5. Lychee and Chitubox support editing

**Lychee**
- Flow: preset (Light, Medium, Heavy), then manual placing. Drag a tip or a base to move it; moving the tip leaves the base ([manual supports](https://sites.google.com/mango3d.io/lycheesliceredu/manual-supports)).
- Ctrl+Alt places a mini support; Alt+Shift copies; Alt places a parent link or brace.
- Right-click: Recalculate, Make Vertical, Make Straight, Make Pillar.
- Parameters by segment ([components](https://sites.google.com/mango3d.io/lycheesliceredu/support-components)): global shape and tip diameter; Tip (cone, cylinder, cube, cross; penetration; length; break-point ball); Mid (shape, top and base diameter); Base (shape, diameter, thickness, adaptive base); Base tip; mini supports. Much of this needs Pro.
- Auto Support Plus 7.5.0: sorts islands into Small, Medium, Large by user thresholds; four categories with own tabs (Islands, Reinforcement, Overhang, Stabilization); show or hide each; navigation to unsupported points; keeps manual supports ([changelog](https://lychee.co/changelogs/lychee-slicer-7-5-0)). It is a paid feature.

**Chitubox**
- Presets Light, Medium, Heavy, plus custom with import and export. Z lift default 5 mm. Parameters grouped Top, Middle, Bottom, Raft ([parameters](https://docs.chitubox.com/en-US/chitubox-basic/latest/ui-and-features/configure-support-parameters)). The page says it is not the latest version.
- Modes: A add, D delete (click marks red), E edit; Ctrl+drag box select; Esc leaves.
- Island detection runs after slicing; a list grouped by layer, island pixels red. Separate overhang detection runs before slicing and flies the camera to each spot; the docs recommend it ([risk detection](https://docs.chitubox.com/en-US/chitubox-pro/latest/risk-detection)).

**Vulcan should match or beat (Inferred)**
- Auto first, then manual, and auto never overwrites manual or edited supports. In graph terms: an "Auto supports" step followed by a "Support edits" step.
- Edits stored as an ordered override list (add, remove by stable support id, move, resize). Stable ids are needed or a re-run of auto loses edits. Ids can be derived from the surface anchor.
- A live island list, computed in the background on layer masks without a full slice. Columns: size, layer, Z, status. Click flies there and sets the layer slider. Keys N and Shift+N step through.
- Hover ghost tip before click. Drag tip on the surface. Escape cancels a drag.
- "Show only supports near this layer" and X-ray model.

## 6. Proposed main window

Areas: menu bar plus command palette (Ctrl+K); workspace tabs; left tool strip; option bar across the top of the viewport for the active tool; 3D viewport; right dock (Objects, Steps, Properties); right-edge layer slider; bottom issue list and status (task progress, cancel, times). Tool panels never float over the model.

Workspaces: **Prepare**, **Support**, **Preview**, **Graph**. Each is a saved layout over one document.

Tools: Select, Move, Rotate, Scale, Place on face, Arrange, Attach, Cut/Boolean, Hollow, Drain hole, Repair, Measure, Supports. FDM adds Paint and Fixture. Hide tools the printer type cannot use; grey tools blocked by state and say why.

Selection: click; Shift adds; Ctrl toggles; drag box; the Objects list and viewport share one selection. Support workspace selects supports and anchors, not objects.

Proposed default keys (with a remappable keymap): V select, W move, E rotate, R scale, F place on face, A arrange, H hollow, O drain hole, S supports, X cross-section, Home frame selection, Tab workspace cycle, PageUp/PageDown layer (Shift for 10), Ctrl+Z/Ctrl+Y, Ctrl+K palette. In Support: A add, D delete, E edit (Chitubox habit), so those keys are context-scoped.

Layer slider: two handles (range) or one (cross-section); numeric layer and mm entry; red ticks at islands, clickable. When a re-slice shortens the range, clamp the handles (skill Playbook 8). Cross-section: X toggles a capped clip plane in any workspace, so hollow walls and drain holes are visible before slicing.

Profiles: Printer, Resin (or Filament), Print settings, each a drop-down with a modified dot. An overridden value is bold, shows the parent value and a revert arrow. A "Changed (n)" filter lists all overrides. Levels: factory, user preset, project, object; show the inherited value above the edited one. A greyed option says what to enable.

```
PREPARE
+-----------------------------------------------------------------------------+
| File Edit View Object Help        [Prepare][Support][Preview][Graph]  Ctrl+K|
| Printer: Photon P1 Max v | Resin: Standard Grey v* | Quality: 0.05 mm v     |
+----+--------------------------------------------------+---------------------+
|Sel | Hollow: wall [2.0] mm  infill [none v]  [Apply]  | OBJECTS             |
|Move|                                                  |  > dragon.stl   ! 1 |
|Rot |                                                  | STEPS               |
|Scal|               3D VIEW: build volume              |  1 Import       ok  |
|Face|                                                  |  2 Repair       ok  |
|Holw|                                                  |  3 Hollow    1.8 s  |
|Hole|                                                  |  4 Drain holes  !   |
|Supp|                                                  | PROPERTIES (step 4) |
+----+--------------------------------------------------+---------------------+
| ISSUES  ! Hole 2 lost its surface after step 3 changed   [Go] [Re-place]    |
| Ready                                                       [ Slice > ]     |
+-----------------------------------------------------------------------------+

SUPPORT
+----+--------------------------------------------------+----------------+----+
|Add | Preset [Medium v] tip [0.4] mm  [Auto supports]  | ISLANDS (3)    |412 |
|Del |                                                  | L212  0.4 mm2  | -  |
|Edit|     model (X-ray optional) with tips and rafts   | L340  0.1 mm2  | |  |
|Brac|                                                  | L388  ok       | o  |
|    |                                                  | SUPPORT        |-x- |
|    |                                                  | tip/mid/base   | |  |
+----+--------------------------------------------------+----------------+ 1 -+
| Auto: 142   Manual: 6   Edited: 3        [Re-run auto keeps manual edits]   |
+-----------------------------------------------------------------------------+

PREVIEW
+----------------------+----------------------------------+--------------+----+
| Summary              |                                  | 2D LAYER MASK|1240|
| time, resin ml, cost |   3D: sliced to current layer    | (pan, zoom,  | |  |
| Colour by: part /    |   islands in red                 |  pixel grid, | o 212
| islands / area       |                                  |  AA levels)  | |  |
+----------------------+----------------------------------+--------------+ 1 -+
| Layer 212  Z 10.60 mm  area 4120 mm2            [Back]     [ Export file ]  |
+-----------------------------------------------------------------------------+
```
The time, area and size values in the sketches are placeholders.

Issue list: one list for mesh, placement, island, suction-cup, lost-anchor and profile problems. Each row has severity, object, step, a sentence, and a fix button (skill Playbook 9).

## 7. Beginner onboarding (Inferred)

1. First run: pick a printer. Offer Photon P1 Max: 285.5 x 214 x 300 mm, 11520 x 8640 pixels, about 24.8 um, layer 0.02 to 0.15 mm ([liqcreate](https://www.liqcreate.com/supportarticles/anycubic-photon-p1-max-resin-3dprinter/), third party, via search; the brief's 285 mm differs by 0.5). Confirm against the real machine and its file format.
2. Pick a resin from a list. Do not invent exposure values: ship vendor or tested values, else start a guided exposure test.
3. Drop a file. Vulcan adds Import, Repair-if-needed and Center steps automatically and says what it did.
4. Three big buttons in order: "Add supports", "Slice", "Export". Hollow is a suggestion card on large solid parts, not automatic (it changes the part and needs holes).
5. Defaults: Medium supports, auto orientation offered not forced, anti-aliasing on at a modest level, 0.05 mm layer. Unverified: these numbers need test prints.
6. Before export, run checks (islands, suction cups, trapped resin, out of bounds) and offer fixes.
7. The Steps list is collapsed to a one-line breadcrumb; the Graph tab is present but never needed.
8. Simple settings show about six values; "All settings" plus search shows the rest.
9. Autosave and crash recovery from the start.

## 8. FDM ironing

Source A: [Sovol3D article](https://www.sovol3d.com/blogs/news/ironing-in-3d-printing-settings-for-smoother-top-surfaces) (WebFetch summary).

Ironing is a second pass at the same Z over a top surface, with very little flow and tight spacing.

| Setting | Sovol recommendation |
|---|---|
| Flow | 8 to 12 percent (limits 5 to 15). Under 5: grooves. Over 15: ridges and blobs |
| Speed | 15 to 25 mm/s (table says 10 to 30). Over 35 too fast; under 10 heat marks |
| Line spacing | 0.08 to 0.15 mm (20 to 30 percent of nozzle). 0.10 for 0.4 mm nozzle; 0.15 to 0.18 for 0.6 |
| Pattern | Rectilinear or zig-zag; monotonic order reduces banding |
| Angle | About 45 degrees to top infill |
| Inset | 0.25 to 0.35 mm (0.30 to 0.35 fixes edge bulges) |
| Top solid layers | 4 to 5 for calibration; 5 or more to avoid dragging |
| Scope | "Topmost surface only" for most exterior work |
| Fan | PLA 100 percent; PETG 30 to 50; ABS 0 to 20 (text suggests 10 to 20); ASA 10 to 20 |

| Material | Flow % | Speed mm/s | Spacing mm |
|---|---|---|---|
| PLA | 10-12 | 20-25 | 0.10 |
| PETG | 5-8 | 15-20 | 0.10-0.12 |
| ABS | 8-10 | 20-25 | 0.10-0.15 |
| ASA | 8-10 | 20-25 | 0.10-0.15 |

Use it: flat horizontal tops (badges, coasters, lids, plates, text backgrounds, surfaces to be painted). Avoid it: curved or sloped tops, fine raised text, small pins, tall thin parts, hidden faces, tight schedules (a large area can add 30 to 90 minutes).

Calibration: print 30 x 30 x 4 mm tiles at 0.2 mm layers with 4 to 5 top layers, speed 20, spacing 0.10, flow 6, 9, 12, 15 percent. View under a low lamp. Dull and gaps means flow too low; ridges at turns means too high. Repeat per filament. Fixes: scratchy, raise flow 2 to 3 percent or spacing 0.08; blobs, lower flow 3 to 5 and increase inset; smearing, speed up 5 mm/s and lower temperature 5 C; gouging, use 5 or more top layers and relevel.

Defaults in code:

| Parameter | OrcaSlicer (src/libslic3r/PrintConfig.cpp) | PrusaSlicer (src/slic3r-shared/src/Slic3r/Biz/Config/Legacy/PrintConfig.cpp) |
|---|---|---|
| Enable / type | ironing_type, default none (:5163-5177) | ironing off (:2109-2114); ironing_type TopSurfaces (:2166-2176) |
| Flow | ironing_flow 10 %, 0-100 (:5191-5200) | ironing_flowrate 15 % (:2178-2186) |
| Spacing | ironing_spacing 0.1 mm, 0-1 (:5202-5210) | 0.1 mm (:2188-2195) |
| Inset | ironing_inset 0 = half nozzle diameter, 0-100 mm (:5212-5220) | not found by my search |
| Speed | ironing_speed 20 mm/s, min 1 (:5222-5229) | 15 mm/s (:2197-2204) |
| Angle | ironing_angle 0 deg offset, 0-359; ironing_angle_fixed bool (:5231-5244) | not found |
| Fan | ironing_fan_speed -1 (min -1, max 100) (:4179-4188) | not found |
| Filament override | filament_ironing_flow, nullable (:4191-4201) | not found |

Orca also offers pattern rectilinear or concentric and types none, top, topmost, solid ([Orca wiki](https://www.orcaslicer.com/wiki/print_settings/quality/quality_settings_ironing)).
Secondary sources give Cura 10 %, 0.1 mm, speed about 20 mm/s derived from top/bottom speed ([slicerguide](https://slicerguide.com/posts/ironing-top-surface-quality/), [makers101](https://makers101.com/cura-ironing-settings/)). Unverified.

Conflicts
- Angle: Sovol says about 45; Orca default offset is 0.
- Inset: Sovol 0.25 to 0.35 mm; Orca's automatic value is 0.2 mm on a 0.4 nozzle.
- Flow: Sovol 8 to 12; PrusaSlicer 15; Lyramaker 10 to 15 ([guide](https://lyramaker.com/guides/ironing/), search summary).
- Orca wiki allows spacing up to nozzle diameter; Sovol says 20 to 30 percent.
- Flow and spacing interact: halving spacing roughly doubles material at equal flow (secondary source; Unverified, depends on how the slicer computes flow). Vulcan should define its flow formula and state it in the tooltip.

Vulcan: copy Orca's parameter set, default off, flow 10 %, spacing 0.1, speed 20, inset auto, plus a built-in tile test. PrusaSlicer and OrcaSlicer are AGPL-3.0 (their LICENSE files). Copying their ironing code would make Vulcan AGPL-3.0.

## Decisions I made
- One graph with list and graph views; list ships first.
- One movable "shown step" marker instead of separate display and render flags.
- Defer branches, merge and variants.
- Key bindings and default values are proposals, not researched standards.

## Unreached
- Autodesk, Blender manual, Adobe and UltiMaker forum pages (403 or not found); Lychee doc.mango3d.io manual page (TLS error; the sites.google.com version was read); FreeCAD PartDesign Body page (bot block).
- Seamwright was not read; this report's questions did not need it.
- No hands-on test of any slicer.

## Open questions for the plan
1. Exact printer model and its slice file format?
2. Is AGPL-3.0 acceptable? It decides how much slicer code can be copied.
3. Is the FDM user interface needed before FDM hardware exists to test it?

## Corrections
- Section 1, "What users find hard": the "flag course" link (thenodeinstitute.org) is a TouchDesigner course, not Houdini. Disregard it for Houdini. The display-versus-render confusion then rests only on the odforce thread, which I saw as a search summary (Unverified).
- Section 5, Chitubox island detection: the page I read is https://docs.chitubox.com/en-US/chitubox/latest/risk-detection. The chitubox-pro link given above was only seen in search results.
