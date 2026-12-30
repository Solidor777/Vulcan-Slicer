# Thick inner layers, fine outer layers (a fork of OrcaSlicer): research for Vulcan Slicer

**Question:** how the fork prints the inside of a part in thick layers and the outside in thin ones, what is finished in it, and what our filament core needs so that it can do the same.

The fork calls the feature **fine layers**. It is the owner's wish seen from the other side: the layer height you set is the thick one, for the inside, and the outer wall of each layer is split into several thin passes.

Paths below are relative to the fork's `src/libslic3r/` unless said. Units are mm. "Read" means read in the code or in the author's text. "Inferred:" is our reasoning. "The author says" marks a claim that nobody here has checked. We built and ran nothing, and printed nothing.

## 1. Source and licence

| Item | Value |
|---|---|
| Fork | https://github.com/I-changed-a-thing/OrcaSlicer |
| Commit read | `214482a113fa8d7846c513c8113024ae525436ff`, branch `fine-layers-preview`, 2026-12-29. The newest commit of its main branch for downloads |
| Newer trial, read as a difference | `7d86f4fa530281ce512855cfa32565ef7598e299`, branch `fine-layers-count-test` |
| Left OrcaSlicer at | `9b295ed069e17b1009e5244bf01ea1c6890f93c9`, 2026-12-27; later OrcaSlicer changes were merged in up to `9ecc3aa7b` |
| Licence | AGPL-3.0, the same as OrcaSlicer (`LICENSE.txt`). The files that matter carry no licence line of their own |
| Request to OrcaSlicer | https://github.com/OrcaSlicer/OrcaSlicer/pull/18751, open on 2026-12-29, without the painting tool |

The code may be translated to Rust, with a row in `docs/PROVENANCE.md` for each file.

The fork's own work is three things: the passes (`061b558a7`), a tool that paints where they go and suggests places (`c53f99af9`), and four repairs for parts of several colours and for thin parts (`42413c27a` to `b7fde651c`). The whole is a few days old. Its design is described in `docs/HLSD/fine-layers.md`.

## 2. What it does

A layer of 0.2 with a fine height of 0.05 gets an outer wall of four passes. Each pass follows the model at its own height, so a slope shows steps of 0.05. Inner walls, infill, and top and bottom surfaces keep 0.2.

**Which layers.** A layer of height H is split into `N = round(H / h)` passes of equal height, never under 0.02 each (`fine_layer_pass_count`, `Layer.hpp`). All passes together fill exactly one layer, so heights always line up again at its top. These stay as they are (`PrintObject::apply_fine_layers`):

- the first layer, and the layers shrunk against the "elephant foot";
- vase mode and belt printers;
- walls with a fuzzy skin, and parts without walls.

**Which parts.** After the normal walls are made, the model is cut again at the middle of each pass. `Layer::apply_fine_layers` then works out a **fine zone** and takes the normal walls, gap fill and infill area out of it. The rest, the **core**, stays thick. The core begins behind the outer wall.

| Shape | What becomes fine |
|---|---|
| Upright wall | The outer wall only |
| Slope that faces up | The outer wall and the steps in front of it, filled with more fine lines |
| Overhang | The outer wall, and the stretch of inner wall that a lower pass would run over |
| Part too thin for a core | All of it, solid |
| Thin part with walls of changing width, small text | The passes follow the normal walls, each with its share of the height and plastic |
| Flat top or bottom inside a layer, wider than 2 | Left to the thick top or bottom infill |

**Where it can be set.** On the whole print, an object, a part, a modifier or a painted area. With a **minimum step** above 0, only walls that would show a visible step are split. That saves the time on upright walls. The minimum step starts at 0.

**Joints.** Where fine passes end on a wall that goes on thick, the two overlap in a slanted joint, 2 long at the start. The top line runs through without a stop, and the lower passes thin out as a wedge under it.

**Bridges and overhangs.** Bridges are infill and stay thick. A pass over an overhang takes the speed and fan of the wall it replaces, measured as that wall, so that all passes of one layer print alike. The passes do not follow "make overhangs printable".

**Supports.** They are made from the layers and know nothing of the passes (read; also listed by the author as a limit).

**Limits and flow.** The thick layer keeps the usual height limit of the nozzle; the fork does not raise it. A pass is a little wider than the wall it replaces, so that it reaches the thick wall behind it. A flow ratio corrects thin lines. With speed left at 0 the passes run as fast as the outer wall. Where speed comes from plastic per second, it is worked out for the full layer height; else thin passes would run several times too fast.

**Order of printing.** `GCode::process_layer` prints the passes before the other walls and the infill of the object's layer, lowest first. The nozzle dips below the layer's height while the object's own walls and infill of that layer are not there yet. Afterwards it lifts and prints the thick rest beside passes that already stand at full height. Between passes it comes down from 0.1 above, so that play in the Z axis does not change the heights. Travels under 5 go without pulling the filament back, because each restart shows. Two options start switched off: finish all passes of one island before the next, and print the passes as one spiral without a seam.

**G-code and preview.** A pass is not a layer: no layer change, no layer number, and cooling counts the layer as one. In the preview the passes have a kind and a colour of their own ("Fine layer"), and the view by layer height shows them.

**Settings.** There are 14, in the print and filament pages; five of them are for developers only.

**The painting tool.** It colours the model by how much each face would gain, and can choose all outer walls, or only those with visible steps, up to a largest slope and a largest overhang. It can leave out faces that cannot be seen from outside. Overhangs are left out at the start. The result is ordinary paint.

## 3. What is finished, on trial or untested

| State | What |
|---|---|
| Finished, and printed by the author | One colour, PLA, one printer (Elegoo Neptune 4), 0.4 nozzle, layers of 0.2 and 0.05 |
| Finished, checked by tests in the program only | Several colours, thin features |
| On trial | A number of passes per layer in place of their height, on test branches only. The commit read still takes a height |
| The author says: untested | Other nozzles, materials and printers in print; several colours in print; the Mac program; the Linux program barely; the strength limit of the joint itself |

The author reports this in the request to OrcaSlicer. The prints were made with an earlier build of the code.

- **Better:** slopes, domes, roundings, small text, threads. **Little gain:** large letters on a straight wall. **Worse:** overhangs, which looked better with normal layers.
- One boat model with many fine layers came out slightly thin on the hull.
- 36 small beams were broken. Parts with fine walls were not weaker in any test, and none was seen to break at a joint. The author calls it a small test on a home-made machine.
- Times below are the slicer's estimates, not measured prints.

| Part | All at 0.2 | Fine on painted areas | All at 0.05 |
|---|---|---|---|
| Boat model | 49 min | 59 min | 2 h 52 min |
| Bolt and nut, M10 | 19 min | 21 min | 1 h 11 min |

No time is given for fine layers on every wall. Inferred: the outer wall then takes about N times as long, so painting or a minimum step matters.

**A risk the author does not name: the nozzle beside supports.** Supports of a layer are printed before the passes of the same layer (read in `GCode::process_layer`). Inferred: the nozzle then dips beside supports that already stand at full height, by up to 0.15 in the example. The gap to supports starts at 0.35 in OrcaSlicer, and the flat end of a nozzle is wider than its hole. It could touch. Nobody here has tried it. The author does name the same thing for a part of several colours: the passes of the second colour are printed when the first colour already stands at full height.

Other limits the author names: areas with the same number of passes and the same filament are treated as one, with the flow of the first of them; and a fine zone that is not a whole number of lines deep leaves up to half a line of gap or overlap.

## 4. How it differs from what OrcaSlicer has

| OrcaSlicer today | Difference |
|---|---|
| Infill combination | The set height is the thin one. Only sparse infill is joined over several layers; walls are still printed at every thin layer. The fork makes all of the inside thick |
| Variable layer height, height ranges | Change the whole layer, inside and outside |
| Z contouring | Bends the top line of a layer along the surface. It adds no passes |
| Sub-layers of mixed colours | Split a layer for colour, not for shape. The fork borrows their way of lowering the nozzle |

## 5. What we take, change and leave out

**Take:** passes that fill one layer exactly; cuts at the middle of each pass; the fine zone and the core; thin parts that follow the normal walls; the slanted joint; the minimum step; own speed, fan and flow; the passes first and lowest first; the spiral and the island order as options; the painting with its suggestions.

**Do better** (all inferred, none tried):

- **Say it from the person's side.** Two numbers next to each other: "Layer height 0.2 mm, inside" and "Fine layers outside: 4, 0.05 mm each". A number of passes cannot be a height that does not fit, so nothing has to be rounded. The fork's newest trial came to the same.
- **Show few settings.** The number, the minimum step and where it applies. The rest stands under "All settings".
- **Print supports of a layer after the passes beside them,** or keep the distance the nozzle needs. The G-code checker looks for the nozzle meeting plastic that already stands higher.
- **Keep skins.** Our skin moves each outline by its height, so each pass can have the skin at its own height. The fork gives up on fuzzy walls.
- **Let supports see the lowest pass** under an overhang, not only the layer.
- **Each area keeps its own flow,** also when two areas have the same number of passes.

**Leave out:** the setting as a height; reading projects of the fork's first previews; the special cases for vase mode, belt printers and mixed-colour sub-layers, which we do not have; its build and release files.

## 6. What our filament core must have ready

The FDM core comes first. These points let the feature be added later without rebuilding it. The first is partly there, and the second stands in the design.

1. **Cuts at any height.** `CutPlan` in `vulcan-geom` already cuts at any rising list of heights, with the skin (read). The filament layers must be able to ask for more cuts inside a layer, with the same size corrections as the layer.
2. **Height belongs to the path, not to the layer.** The design gives every point of a path its own X, Y, Z, width and height. The G-code writer takes them from there, and nothing assumes that all paths of a layer end at its top.
3. **The outer wall can be replaced.** Outer wall, inner walls and infill area are separate results, made from an outline and a boundary behind it. The fork cuts finished walls apart afterwards; we can set the boundary first.
4. **One place decides the order.** It knows which path must come before which, by height and by distance, also for supports. A layer is not one block.
5. **Flow, speed and time come from the size of each line.** The overhang rule can be given another width to judge by.
6. **Cooling counts a layer with its passes as one.**
7. **The checker and the preview read each bead's own height.** The checker takes nothing from the layer number. The preview shows beads in the order they are printed, inside a layer too.

## Unreached

- The code that joins the top lines (`splice_top_passes`), the spiral and the painting tool (`GLGizmoFineLayers.cpp`) was read in part.
- The fork's test file was read by the names of its tests only. None is named for infill combination together with fine layers; whether the two work together is not known.
- The author's video and pictures were not looked at.
