# What UVtools shows about a print, and what Vulcan Slicer shows

The question: has Vulcan Slicer every view of a print that UVtools has, as good to look at and use, so that a UVtools user need not switch programs?

## How this was read

- UVtools: commit `7793720ba646e36269a8b441dc0f35333fac9e69`, branch master. Its code and the three pictures in `docs/research/images/` named `uvtools-*.png`. UVtools was not run.
- Vulcan: the code of the working tree on 2026-12-31, with changes not yet committed. Vulcan was not run; some older pictures of it were looked at.
- Everything below is read from code unless it says **seen** (in a picture) or **inferred**. "None found" means a search found nothing, which is not proof that there is nothing.
- UVtools paths are under `UVtools.UI/` unless they start with `UVtools.Core/`. Vulcan paths are under `src/`.
- Verdicts: **same**, **better**, **weaker**, **missing**, **differs** (neither better nor worse).

## The two named views

### X-ray with problems inside the model

| Point | UVtools | Vulcan |
|---|---|---|
| The glass model | The voxel mesh of the sliced layers, every face at opacity 0.18, lit, with no depth test (`Controls/LayerModel3DView.cs:3925-3945`, `:406`). **Seen**: fine stripes of the layers all over (`uvtools-x-ray.png`). | The model's own mesh, every face at 0.18, rising toward 0.75 where a face is seen edge on; supports at 0.6 (`vulcan-render/src/gpu/xray.rs:16-24`, `gpu/mesh.wgsl` `glass_fs`). **Better**: outlines read clearly and no layer stripes (**inferred** from the shader). |
| A problem buried in the model | Drawn twice: opacity 0.28 with no depth test, then full where nothing is in front (`:4072-4119`). The depth written first hides the second pass, so a buried problem is faint (**inferred**). | The same two passes (`vulcan-render/src/gpu.rs:1174-1184`, `mesh.wgsl` `hidden_fs`). Faces are not culled, so near and far faces of the shape add up (**inferred**). **Same**. |
| Outlines round cups and traps | A wire box with cross lines round each suction cup (orange) and resin trap (red-orange), opacity 0.9, over everything (`:3510-3735`, `MainWindow.Layer3DPreview.cs:1210-1243`). | A box only round the chosen issue (`vulcan-ui/src/view3d/issues.rs:85-107`, `view3d/view.rs:1390-1394`). **Missing**: in x-ray the other cups and traps have only the faint shape. |
| The chosen problem | Yellow box over everything; the camera zooms to it, or only centres, by a setting (`:3737-3754`, `Layer3DPreview.cs:1288-1348`). | Box over everything, 8 % wider and at least 0.4 mm; the camera stands 40 mm from the point whatever the issue's size (`view3d/issues.rs:31-34`, `vulcan-cmd/src/camera.rs:53-79`). **Differs**. |
| Which problems have a shape | Island, overhang, resin trap, suction cup, touching bounds; not empty layer or print height (`UVtools.Core/Voxel/VoxelPreviewIssueMeshBuilder.cs:28-36,202`). | Island, overhang, resin trap, suction cup (`vulcan-cmd/src/issues.rs:275-312`). Bounds and height have none; the part of a model outside the build space is painted in stripes instead (`mesh.wgsl` `outside`). **Same**. |

### Colouring the model by peel or suction force

| Point | UVtools ("Peel force & area risk") | Vulcan (Colours: Peel) |
|---|---|---|
| Number that colours | The layer's cured area as a share of the largest layer's area; layers with a sudden rise in pink (`Controls/LayerModel3DView.cs:3399-3496`). No force, lift speed, suction cup or risk score takes part. | The value chosen in the Peel panel: Pull (estimated newtons), Area, Area change, Centre shift or Risk; sudden growth in pink (`vulcan-ui/src/view3d/colours.rs:42-70`, `preview/peel.rs:152-210`). Pull is computed from each piece's area and shape and summed over the layer (`vulcan-resin/src/checks/pull.rs:15-31`, `checks/pieces.rs:99-101`). The force of a suction cup is not added to it (`checks/figures.rs:77-92`). **Better**. |
| Scale | Share of this print's peak area. | For Pull, the share of the printer profile's peel limit, else of this print's peak; for the others, of the peak; Risk has steps at 1, 2 and 3 (`peel.rs:78,121-150,186-204`). **Better**. |
| Colours | A blend without steps: blue to cyan below 25 %, green to 55 %, amber to 80 %, red above; spike pink. **Seen** in `uvtools-peel-force.png`. | Four flat colours with the same three boundaries (25, 55, 80 %), and pink (`theme/stock.rs:56-60`). **Weaker** to look at: hard bands, no shading from one level to the next. |
| Which parts | Whole layers, by height. | Whole layers across the whole plate, supports included (`mesh.wgsl` `painted`). **Same**. Neither colours only the part that pulls. |
| Legend | Card with five rows in percent of peak and a warning line (`MainWindow.axaml:3381-3455`). | Card with the value's name, four rows in its unit and "Sudden growth", each with help on hover; "Old" when the plate has changed since slicing (`colours.rs:75-165`). **Better**. |
| When | After loading a sliced file. | After slicing; the menu entry is greyed with "Slice first." (`view3d/look.rs:394-400`). **Same**. |

## All views

### 3D view

| UVtools view: what and how | UVtools source | Vulcan | Vulcan source |
|---|---|---|---|
| Voxel model of the sliced layers, quality Fast, Balanced, Detailed; built on demand | `UVtools.Core/Voxel/VoxelPreviewMesh.cs:25-84` | **Differs**: the model's own mesh, sharp at any zoom, but it does not show what slicing cured | `vulcan-render/src/gpu.rs` |
| Solid | `Controls/LayerModel3DView.cs` | **Same** | `view3d/look.rs:148-163` |
| X-ray | above | see above | `gpu/xray.rs` |
| Wireframe with hidden lines removed | `:3946-3965` | **Differs**: edges only; no pass that hides back edges first | `gpu/wire.rs`, `gpu.rs:1157-1166` |
| Light: Camera, Studio, Flat | `:3971-3998` | **Same** (Headlight, Studio, Flat) | `look.rs:199-212` |
| Colour: one colour | `:416` | **Better**: each model its own | `look.rs:165-197` |
| Colour: overhang heatmap; yellow to red for faces looking down | `:98-113` | **Better**: same angles; supports and the face on the plate are left out | `mesh.wgsl` `painted` |
| Colour: layer zones; bottom colour blending into the model colour over the transition | `:115-126` | **Differs**: flat blue bottom layers, flat light blue transition layers, legend | `look.rs:349-356` |
| Colour: peel force and area risk | above | see above | `view3d/colours.rs` |
| Colour: bed adhesion footprint; green faces on the plate, bottom and transition zones, low unsupported undersides orange-red; legend; base contact in mm² and % of peak with a rating (Excellent, Adequate, Weak, Critical) | `:132-158`, `Layer3DPreview.cs:3372-3397`, `axaml:3458-3520` | **Weaker**: "Plate contact" colours only the first layer orange; no zones, low undersides, number or rating | `look.rs:357-359` |
| Parts outside the build space painted red, and a warning card with how far out per axis | `:91-96`, `:1594-1622`, `axaml:3344-3378` | **Same**: stripes, and Bounds and Height issues with a length or a layer count | `mesh.wgsl`, `vulcan-cmd/src/issues.rs:375-398` |
| Clip top, clip bottom, slab; the cut face filled from the layer's pixels | `:2485-2506`, `:3836-3886` | **Same**: cross-section, Flip, Slab; face from the mesh, not from pixels | `view3d/section.rs`, `gpu/cut.rs` |
| Cutaway across X or Y with a position and invert | `:81-88`, `axaml:3610-3660` | **Same**: cross-section across X or Y, Flip | `section.rs:434-440` |
| Ghost of the clipped part (opacity 0.12), on by default | `:3756-3787` | **Same**: Show > Cut part, off by default | `mesh.wgsl` `cut_part_fs`, `look.rs:78` |
| Issue shapes in type colours | `:4072-4119` | **Same** method. Colours differ for traps (brown-orange against orange) and cups (stronger blue against pale blue) | `theme/stock.rs:41-46` |
| Boxes round all cups and traps | `:3510-3735` | **Missing** | |
| Box round the chosen issue | `:3737-3754` | **Same** | `view3d/issues.rs:85-107` |
| Issue card: "i / n", type, layer, size or resin volume, previous and next, Solidify and Drill Drain | `Layer3DPreview.cs:1733-1869` | **Better**: bar beside the issue with kind, size, the fixes for that kind, arrows and Close; position shown in the Issues panel | `view3d/issues.rs:384-415`, `lists/issues.rs` |
| Click on the model goes to that layer | `Layer3DPreview.cs:1191-1208` | **Weaker**: double click, in Preview only. A single click on an issue mark chooses the issue | `view3d/view.rs:1026-1031`, `issues.rs:300-375` |
| Centre of mass: cross, octahedron, plumb line, landing mark; text with coordinates, base contact and "Stable" or "High peel/tilt risk" | `:3073-3231`, `Layer3DPreview.cs:1510-1715` | **Weaker**: Show > Balance draws cross, line, ring and contact rectangle, green or red; no words or numbers | `view3d/facts.rs:115-137` |
| Volume, weight, cost | `Layer3DPreview.cs:1510-1715` | **Same** after slicing, in the summary (ml, grams, price) | `preview/summary.rs` |
| Bounding box with sizes | key B | **Same** | `facts.rs:61-113` |
| Plate grid and build volume | key G | **Same** for the grid; a switch to hide it was not found | `gpu/overlay.rs` |
| Measure between two points: distance, dx, dy, dz | `Controls/LayerModel3DView.cs:1798` | **Weaker**: distance only | `view3d/measure.rs`, `preview/layer/measure.rs` |
| Orientation cube, orthographic, fit, six views, zoom factor | `Controls/LayerModelOrientationCube.cs`, keys 1-6, F, P | **Same** | `view3d/cube.rs`, `view3d/mod.rs:695-770` |
| Turntable | `:2449-2473` | **Same** | `view3d/play.rs` |
| Play the layers, 1 to 50 layers per 33 ms step, looping | `Layer3DPreview.cs:1900-1965` | **Differs**: 10 layers a second times the chosen speed, so slower at the top end | `view3d/play.rs:23-33` |
| Keys for modes, clipping, views, layers up and down, orbit and zoom | `:4963-5145` | **Weaker**: Shift+X for x-ray and tool keys; far fewer (other view shortcuts not listed here) | `look.rs:286`, `view3d/mod.rs:618-702` |
| Status line: layer, height, triangles | `Layer3DPreview.cs:509` | **Differs**: layer and height stand by the slider and layer picture; triangle count not found | |
| Copy or save a picture of the view | keys Ctrl+C, F12 | **Weaker**: save to a file; no copy to the clipboard found | `view3d/save.rs` |
| Save cross-section picture, turntable GIF, mesh (whole or clipped), copy model numbers | `Layer3DPreview.cs:978-1069,1969,2015-2381` | **Missing** (none found; the layer table can be copied) | `preview/table.rs` |
| Select, move, duplicate, delete objects inside a sliced file (editing) | `MainWindow.Layer3DObjects.cs` | **Differs**: models are edited before slicing | |

### Layer picture

| UVtools view: what and how | UVtools source | Vulcan | Vulcan source |
|---|---|---|---|
| Layer image; rotate, flip, automatic turn to the best view, real pixel shape | `axaml:2141-2420` | **Same** for turn, flip and pixel shape; an automatic turn was not looked for | `preview/layer.rs` |
| Issues coloured in their pixels, chosen one highlighted; switch to turn it off | `MainWindow.LayerPreview.cs:1738-1821` | **Weaker**: islands, overhangs, traps and cups are coloured; Bounds is not (UVtools reds the touching pixels); no off switch found | `preview/layer/marks.rs:66-95` |
| Crosshairs at each issue | `axaml:2141-2420` | **Differs**: four lines to the chosen issue only | `preview/layer.rs:885-905` |
| Ctrl+click or double click on a mark selects the issue | `LayerPreview.cs:2347-2427` | **Better**: a plain click | `preview/layer.rs:800-816` |
| Difference, similarity, onion skin 3 to 7 layers; compare -10, -1, +1, +10 with a draggable split | `MainWindow.LayerOnionSkin.cs:39-46`, `MainWindow.LayerCompare.cs` | **Same**: Below, Above, Both, Shared, Onion 3, 5, 7, Split -10 to +10 | `preview/layer/compare.rs` |
| "Before the last operation" | Compare menu | **Differs**: what the layer fixes removed and added is coloured | `marks.rs:98-115` |
| Outlines: print volume box, layer box, piece box, enclosing circles, hollows, centres, triangles | `MainWindow.LayerOverlays.cs:125-374` | **Weaker**: piece boxes, borders, hollows, centres, circles, triangles; no box round the whole print or layer. The edge of the build area is drawn | `preview/layer/outlines.rs`, `layer.rs:907-909` |
| Edge view, distance map, skeleton | Outline menu | **Same** | `preview/layer/filters.rs` |
| Rulers, scale bar, minimap | `axaml:2141-2420` | **Same** | `preview/layer/rulers.rs` |
| Readouts: cured pixels and volume, bounds in px and mm, zoom and pixel size, screen size, render time; pixel under the pointer with Ctrl | `axaml:2663-2716`, `LayerPreview.cs:740-839` | **Differs**: height, area in mm², width and depth, zoom; X, Y and grey under the pointer without a key. No pixel count or volume of the layer | `preview/layer.rs:50-60,555-565` |
| Measure: distance in mm and px, dx, dy, angle | `LayerPreview.cs:422-463` | **Differs**: distance only (weaker), and one click gives the wall thickness (better) | `preview/layer/measure.rs` |
| Regions of interest, masks, pixel editor (editing) | `LayerPreview.cs:2306-2427` | **Missing**, editing only | |
| Split view: layer picture and 3D together | `axaml:2092-2109` | **Same** (**inferred**: panels dock side by side) | |

### Layer slider

| UVtools view: what and how | UVtools source | Vulcan | Vulcan source |
|---|---|---|---|
| Slider, wheel, first and last, typed layer number | `axaml:1950-2065` | **Better**: two ends for a range; a height in mm can be typed | `view3d/slider.rs:69-99,241-300` |
| Label beside the thumb: height, layer, percent, print time | `LayerPreview.cs:704-719` | **Weaker**: shown only when pointing at an issue tick | `slider.rs:232-238`, `issues.rs:178-207` |
| Issue ticks in type colours or red | `MainWindow.Issues.cs:803-865` | **Better**: hover text, strongest kind wins where ticks meet | `issues.rs:110-175` |
| Buttons to the smallest and largest bottom layer and normal layer | `axaml:1950-2065` | **Weaker**: Smallest and Largest of the whole print, in the summary | `preview/summary.rs` |

### Graphs, lists and other panels

| UVtools view: what and how | UVtools source | Vulcan | Vulcan source |
|---|---|---|---|
| Peel graph: Area, Area change, Centre drift, Risk score; needle, hover line, peak, spikes, lift-speed and lift-height bands, click or drag to a layer | `Controls/LayerAreaPeelCurveControl.cs:21-34,101-154,347-375` | **Better**: the same and Pull in newtons with the limit line, arrow keys, "Go to" the peak | `preview/peel.rs` |
| The same graph laid over the layer picture and the 3D view | `axaml:3525-3600` | **Differs**: a panel of its own | `preview/peel.rs` |
| Spike rule: rise of at least 35 % and 4 mm²; risk mixes area change and centre drift | `UVtools.Core/Layers/LayerMechanicalAnalysis.cs:61-111,202-207` | **Same** | `vulcan-resin/src/checks/figures.rs:17-31,96-146` |
| Issue list: type, layers, area; grouped and sortable; previous and next; hide; kinds island, overhang, resin trap, suction cup, touching bounds, print height, empty layer | `axaml:875-1068`, `MainWindow.Issues.cs:438-466` | **Better**: the same kinds, size in the unit that fits (mm², ml, N, mm), filter by kind, sort, Hide and Show all, a fix button on each row, warning on a cup over the limit | `lists/issues.rs` |
| Detect button, a switch for each check and their thresholds | `UserSettings.cs:939-1093` | **Differs**: checks run by themselves; no switches for single checks found in the panel | `lists/issues.rs` |
| Issue list saved to a file | `MainWindow.Issues.cs:641` | **Missing** (none found) | |
| Table of each layer's settings: height, exposure, lifts, speeds, waits, light power, material | `MainWindow.Information.cs:448-537` | **Weaker**: height, area, pull, time, exposure; no lifts, speeds or waits | `preview/table.rs` |
| All properties of the file; thumbnails to view, save, replace | `axaml:600-800` | **Weaker**: preview pictures are shown; no property list or replacing | `preview/summary.rs` |
| Status bar: layers, exposure, lift, waits, print time, ml, cost, material, machine | `axaml:480-565` | **Differs**: split over the summary and the profile settings | `preview/summary.rs` |
| Heat map of all layers (an exported image) | `MainWindow.axaml.cs:170-178` | **Better**: "All layers" picture in the window | `preview/all_layers.rs` |
| Suggestions: bottom layer count, layer height, model position, transition layers, waits before and after cure | `UVtools.Core/Suggestions/` | **Missing** | |

## Missing or weaker

Most useful to a person first.

1. **The colour on the model shows where the print is pulled hardest, suction included.** Today whole layers take one colour and a suction cup's force does not count, so a cupped part looks calm. The walls of a strong cup and the parts that pull should stand out. This goes past UVtools, which colours whole layers by area only; there is no source to translate.
2. **In x-ray, every suction cup and resin trap inside the model is plain to see**, not only the chosen one. Translate the boxes with cross lines: `Controls/LayerModel3DView.cs:3510-3735`, `MainWindow.Layer3DPreview.cs:1210-1243`.
3. **Balance says what it found**: stable or at risk, in words, with the contact area in mm². Translate `Layer3DPreview.cs:1510-1715`.
4. **Plate contact tells whether the print will hold**: contact area, share of the largest layer and a rating, plus bottom and transition zones and low unsupported undersides in colour. Translate `LayerModel3DView.cs:132-158`, `Layer3DPreview.cs:3372-3397`.
5. **Peel colours blend smoothly** from level to level. Translate `LayerModel3DView.cs:3399-3496`.
6. **After slicing, the 3D view can show what will really be cured**, layer steps and layer fixes included. Translate `UVtools.Core/Voxel/VoxelPreviewMesh.cs`. The design `docs/superpowers/specs/2026-12-30-print-checks-and-views-design.md` left this out.
7. **One click on the model shows that layer.** Translate `Layer3DPreview.cs:1191-1208`.
8. **The slider always says where you are**: height, share and print time beside the thumb, and jumps to the smallest and largest bottom and normal layer. Translate `MainWindow.LayerPreview.cs:704-719`.
9. **The layer picture marks a model that touches the screen's edge, and can box the whole layer and the whole print.** Translate `LayerPreview.cs:1738-1821`, `MainWindow.LayerOverlays.cs:125-374`.
10. **Measuring also gives the across, deep and up parts** (and the angle in the layer). Translate `LayerModel3DView.cs:1798`, `LayerPreview.cs:446-463`.
11. **The 3D view can be driven from the keyboard**: layers up and down, views, colours, clip. Translate `LayerModel3DView.cs:4963-5145`.
12. **Pictures and lists leave the program**: copy the view, save a cross-section or a turning animation, save the issue list. Translate `Layer3DPreview.cs:978-1069,2015-2381`, `MainWindow.Issues.cs:641`.
13. **The layer table shows lifts, speeds and waits.** Translate `MainWindow.Information.cs:448-537`.

## Better in Vulcan

- The issue checks and the Issues list work on the models before any slice.
- Pull is told in estimated newtons against the printer's limit, in the graph, the table and the 3D colours. The estimate is not calibrated.
- The 3D colours follow the value chosen in the graph, with a legend in that unit.
- Each issue has its fixes on the row and in the bar in the 3D view.
- The 3D view draws the real mesh, so it stays sharp when zoomed.
- Overhang colours skip supports and the face on the plate.
- X-ray keeps edges and supports readable.
- The layer slider shows a range and takes a height in mm.
- A click on a mark chooses the issue, in the layer picture and in 3D.
- With Measure on, one click in the layer picture gives a wall thickness.

## Other things a UVtools user opens UVtools for after slicing

Names from `MainWindow.axaml.cs:120-178`. The tools were not read beyond their names.

| UVtools | What it does | In Vulcan |
|---|---|---|
| Open a sliced file of any slicer | Look at and check other slicers' files | No; a print file is read only to take resin settings (`vulcan-cmd/src/profiles.rs:631`) |
| Convert | Save as another format | No, none found |
| Edit print parameters | Change times and lifts in a file | Only before slicing, in the resin profile |
| Repair layers and issues | Fix islands, traps and specks in pixels | Partly: remove specks, close gaps, skip empty layers, vent, fill, support |
| Move, Resize, Rotate | Change the sliced image | On models before slicing |
| Flip | Mirror | No mirror of a model found |
| Solidify | Fill closed hollows | Yes: Fill |
| Morph | Grow or shrink pixels (size compensation) | No, none found |
| Raft relief | Cut relief into the raft | No; supports have raft settings |
| Redraw model/supports | Give supports another grey | No; planned in `docs/PLAN.md` as own exposure times |
| Layer arithmetic, Pixel arithmetic, Mask | Combine or mask layers | No |
| Light bleed compensation | Dim pixels against light bleed | No, none found |
| Infill | Fill a hollow with a pattern | Yes, in hollowing |
| Blur | Smooth edges | Yes: resin setting |
| Pattern | Copy an object in a grid | Yes, on models: copies and arrange |
| Fade exposure time | Ramp exposure | Yes: transition layers |
| Phased exposure | Light a layer in phases | No |
| Dynamic lifts, Dynamic layer height | Vary by layer | No, none found |
| Adjust layer height | Change a file's layer height | Change the profile and slice again |
| Raise platform on print finish | Lift the plate at the end | No, none found |
| Change print resolution | Move a file to another screen | Choose the printer and slice again |
| Timelapse | Add camera pauses | No |
| Lithophane, PCB exposure | Make layers from a picture or board files | No |
| Stir resin | Moves to mix the resin | No |
| Scripting | Run scripts on a file | Outside control by `vulcan serve` and MCP; no scripts inside yet |
| Calculator | Exposure and size sums | No |
| Pixel editor | Draw on layers | No |
| Calibration: exposure finder | Test plate for exposure | No; a calibration plate is planned in `docs/PLAN.md` |
| Calibration: elephant foot, XYZ accuracy, lift height, blooming, tolerance, grayscale, stress tower, external tests | Test prints | No, none found |
| Layer actions: import, clone, remove | Edit the layer stack | No |
| Layer exports: images, GIF, HTML, skeleton, heat map, mesh | Save layers out | No; the all-layers picture and the layer table are shown |
| G-code view and edit | Read the printer's instructions | No |
| "I printed this file" | Count resin use and screen hours | No, none found |

The owner's decision: Vulcan checks and repairs what it slices itself. A file of another slicer may be opened, and then becomes a model like any other: it is checked and repaired as such, not as a finished print file.

## Not read

- UVtools: the body of `Controls/LayerModelOrientationCube.cs`; the drawing code of `Controls/LayerMeasure2DOverlayControl.cs` beyond its labels; the bodies of the export functions; the File menu; the GCode, Log and Pixel editor tabs; the dialogs of the tools.
- Vulcan: `view3d/cube.rs`, `view3d/save.rs` beyond a search; `preview/summary.rs`, `all_layers.rs`, `compare.rs`, `filters.rs`, `rulers.rs` and `outlines.rs` beyond their words and names; the checks in `vulcan-resin/src/checks` other than pull and layer figures.
- Neither program was run, so how anything looks is inferred from code except where marked seen.

## Open questions

- Should the force colour mark the pulling part of a layer, or the whole layer with cups drawn stronger?

## Judgment calls made here

- "UV slicer" is read as UVtools.
- "Suction force" is taken to include suction cups, though UVtools colours by area only.
- Editing tools appear in the last table and are not ranked as missing views.
- "Missing or weaker" is ordered by a judgment of what a person checking a print needs first.
