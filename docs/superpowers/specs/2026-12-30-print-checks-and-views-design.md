# Print checks, repairs and views: design

**Status: written on 2026-12-30 for milestone 5b. Approved on 2026-12-30 by the session that runs the milestone, for the owner, who gave it that authority. Nothing is built.** Parent: `2026-12-22-vulcan-slicer-design.md`, sections 6, 8, 9 and 11. Pattern: `2026-12-26-milestone-5-advanced-resin-design.md`.

Labels: *read* (in Vulcan's or UVtools' code), *computed*, *inferred*, *my call* (no source settles it). UVtools is at commit `7793720ba646e36269a8b441dc0f35333fac9e69` (AGPL-3.0).

## 1. In short

- One panel, **Issues**, lists all that can spoil a print: islands, overhangs, resin traps, suction cups, touching bounds, print height, empty layers. It fills by itself, before slicing.
- Each issue has buttons that mend it. A button adds or changes an editable step where it can. Changes to layers are three settings of the slice, off at the start.
- An issue stands out everywhere at once: in the list, in the 3D view, on the layer slider and in the layer picture.
- **X-ray** shows the real model as glass. Issues, supports and holes stand out in it.
- **Peel** is a graph under the 3D view: the pull of every layer, its peak, sudden growth and the machine's limit. The model can wear the same colours.
- The other views of UVtools follow: layer comparisons, outlines, rulers, measuring, balance, colours of the model, playing the layers.

## 2. What the owner asked for

| Words of 2026-12-30 | Sections |
|---|---|
| (a) "I would like to add these features from UV tools to the resin slicing options", then seven checks, each with its remedies | 3, 4, 5 |
| (b) "They also have a visualizer for many of these issues we can borrow" | 6 |
| (c) "They also have an x-ray view we can harvest." | 7 |
| (d) "The peel force layers visualizer should also be harvested" | 8 |
| (e) "Generally, anything they have a visualizer for, I would like to include." | 9, 10, 13 |
| (f) "Names should generally be kept brief. Longer descriptions belong in tooltips and hover text." | all sketches |
| (g) "The features we build should work generically, including for printers from other brands" | 3, 8 |

## 3. The checks

**One finder.** The code that reads layers in order today (`Climb`, *read*) finds islands, cups and pockets. It is extended; there is no second one. It reads each model alone, in the background, for the pixel size of the machine and the layer height of the resin. So every number holds for every brand and file kind (g).

**Every visible model is checked**, not only those with supports or a hollow as today. UVtools checks all, and a person wants to see the trouble before adding supports.

**Before slicing, not after.** The checks do not wait for a slice, and a slice makes no second list. One list, always current, has nothing to contradict it. *My call.* The price: two models that hold each other up are judged apart, as they are today.

| Issue | Found when | Start values | Size shown |
|---|---|---|---|
| Island | a piece of a layer rests on nothing below, or on less than 0.012 mm² **and** less than 25 % of itself | UVtools' 10 pixels at its 35 µm, and its 25 % (*read*); smallest 0.01 mm² (Vulcan's today) | mm² |
| Overhang | cured farther than the reach from anything cured in the layer below | reach 1.5 mm (UVtools' 49 pixels are 1.7 mm at 35 µm, *computed*); smallest 0.01 mm² | mm² |
| Resin trap | dark space closed on every side | 5 mm³ (Vulcan's today) | ml or mm³ |
| Suction cup | a hollow open to the film and closed towards the plate | 20 mm³ (Vulcan's today); marked strong over the machine's limit, 10 N | N |
| Touching bounds | a model reaches within 5 pixels of the edge of the screen, or over it | 5 pixels (UVtools) | mm |
| Print height | a model reaches above the machine's height | 0 mm to spare (UVtools) | layers |
| Empty layers | a layer below the top of the plate's models in which no model cures anything | none | layers |

- An island has more than one pixel, whatever its area. On the two coarsest built-in screens (0.115 and 0.137 mm) one pixel is larger than 0.01 mm², and lone pixels at the rim of a model were reported as islands although the saved layer joined them to it (*measured* over all 65 machines).
- Both parts of the island rule must hold. The share alone would call every wide first layer on thin tips an island.
- Vulcan keeps its rule for cups (volume and force). UVtools' rule by pixels changes with the screen.
- Bounds and height come from the box of the placed model, which is exact there and needs no layers.
- Reach and margin are not settings at first: none of the owner's words asks for one. They stand as named constants. *My call.*
- **The checks are of the present shape or say that they are not.** While one runs, the panel shows its progress.

**Each issue keeps where it is.** A finding holds its layers and its cells: squares of whole pixels, at least 0.2 mm wide, in steps of at least 0.2 mm of height. From this one record come the box, the shape in the 3D view, the slider mark and the marks in the layer picture. A cup 40 mm wide and 50 mm tall takes about 50,000 runs of cells, under 1 MB (*computed*: 200 rows, 250 steps).

## 4. The Issues panel

It takes the place of the Islands panel of the Support workspace, and stands at the bottom in Prepare, Support and Preview. Words served: (a), (b), (f).

```
 Issues (14) | Hand edits | Problems
 [<] 6 / 14 [>]   Kind: All v   Sort: Layer v              2 hidden  [Show all]
 ------------------------------------------------------------------------------
 o Island      Dragon   Layer 212      0.8 mm²   [Support] [Attach]        (x)
 o Island      Dragon   Layer 214      0.02 mm²  [Support] [Remove]        (x)
 o Overhang    Dragon   Layer 380-396  42 mm²    [Support]                 (x)
 o Suction cup Vase     Layer 12-900   31 N      [Vent] [Fill]             (x)
 o Resin trap  Vase     Layer 40-80    1.2 ml    [Drain] [Fill]            (x)
 o Bounds      Base     -              0.4 mm    [Move in] [Arrange] [Scale] (x)
 o Height      Tower    Layer 3301-3400  100     [Scale]                   (x)
 o Empty       -        Layer 90-95    6         [Skip] [Drop]             (x)
```

- The dot has the colour of the kind. The name of the kind stands beside it, so colour is never the only sign.
- A click chooses the issue: the camera, the layer and the layer picture go to it. **N** and **Shift+N** step through the list, as they do for islands today, now in every workspace.
- (x) hides one issue. "Show all" brings them back. Hidden issues are saved with the project and can be undone. An issue is known again by its kind, its model and its place to 1 mm on the model, not by its number.
- With "Kind: Island" chosen, a button **Support all** stands in the head.
- An empty list says "No issues." While checking: "Checking, 40 %." Without a printer: "Choose a printer." with a button.
- **The Problems panel stays** for what stops or damages work (a lost support, an open mesh, a model outside). It no longer repeats single islands, cups and traps. It has one line for a model: "Dragon: 5 issues", with "Show them". Whoever only looks at Problems still hears of them. For a model without supports that line does not count islands and overhangs: they are expected until supports are added.

## 5. The remedies

Each is a command: it can be undone and is open to scripts and MCP. A button that cannot help is not shown.

| Issue | Button | What it does | Kept as |
|---|---|---|---|
| Island, overhang | **Support** | a support under the spot farthest from what holds it | an entry in Edit supports; the step is added if missing |
| Island | **Remove** (up to 0.25 mm²) | sets "Remove specks" just above its size | setting of the slice |
| Island | **Attach** (cured no more than 2 layers below) | sets "Join gaps" to the layers between | setting of the slice |
| Suction cup | **Vent** | a 3 mm hole the shortest way out near the closed end | a hole in Drain holes |
| Resin trap | **Drain** | the same, near the end that hangs lowest in the vat | a hole in Drain holes |
| Suction cup, resin trap | **Fill** | the hollow becomes solid | an entry in the new step **Fill** |
| Bounds | **Move in** | the shortest move that brings the model 5 pixels inside | the model's place |
| Bounds | **Arrange** | today's command | the models' places |
| Bounds, height | **Scale** | the largest even scale that fits, never above 1; the foot stays on the plate | the model's scale |
| Empty layers | **Skip** | sets "Skip empty" | setting of the slice |
| Empty layers | **Drop** (where a model floats) | today's "Drop to plate" | the model's place |

**Vent and Drain.** From a point in the hollow they try the way down (up for a trap) and 16 level directions. They take the shortest wall whose outside is at least 1 mm clear of the plate: a hole onto the plate would be shut by it. The hole is an ordinary drain hole: move it, resize it, give it a plug. If no way out is found, the button says so and changes nothing. A trap needs a second hole to let air in; the hover text says so.

**Fill** is a new step with a list of places, like Drain holes. For each place it takes a box from the lowest point of the hollow up to the height where resin would run out, cuts the model out of it, keeps the one piece that holds the place, and joins that piece to the model. The booleans are exact and exist (*read*, `Solid`). A closed cavity and an open bowl are one case. If the piece reaches the side of the box, the hollow is not closed there: the step warns and leaves the model as it is. A place that no longer fits is reported as lost, as with holes.

**The layer settings** stand in "Slice settings", group **Repair**:

```
 Repair
   Remove specks   [ 0    ] mm²     largest loose speck that is left out; 0 leaves all
   Join gaps       [ 0    ] layers  0 to 2
   Skip empty      [ ]
```

(The words at the right are hover texts.)

- All three are off at the start. Then the file is the same as today, byte for byte.
- They belong to the project's slice, not to the resin: they mend this model.
- The work runs from the plate up. A speck that rested on a removed speck is found on the next layer, so UVtools' four passes are not needed.
- "Join gaps" adds the pixels of a loose piece to the empty layers under it, only where something cured lies within the gap. It cannot tell a wanted gap from an unwanted one: parts that move against each other with less than two layers between them would join. The hover text says so. Such a gap (about 0.1 mm) mostly fuses in the print anyway (*inferred*).
- "Skip empty" leaves the empty layers out of the saved file. What is above comes down by as much.
- **What changed is shown.** The layer picture draws removed pixels red and added ones green. The summary says "12 specks removed, 3 gaps joined, 6 layers skipped", with a button to the first. The checks read the mended layers, so a mended issue leaves the list.

## 6. An issue in the views

Words served: (b).

- **3D view, every workspace:** each issue is drawn as its own shape in the colour of its kind, full in front and faint (0.28) through walls. The chosen one has a yellow box round it, always on top, 8 % wider than the issue and at least 0.4 mm. Under it a small bar: name, size, the same buttons as in the list, and arrows.
- A switch **Issues** in the view's Show menu turns them off. It starts on in Support and Preview and off in Prepare, where the model itself is worked on. *My call.*
- **Layer slider:** a tick for each layer with an issue, in its colour. The strongest kind wins where they meet. The hover text gives layer, height, share and time to print up to there.
- **Layer picture:** the pixels of an issue have its colour, the chosen one brighter with four lines to it. A click on one chooses it in the list. The picture moves to the chosen one.

| Kind | Colour (UVtools', *read*) |
|---|---|
| Island | yellow 255 255 0 |
| Overhang | pink 255 105 180 |
| Resin trap | orange 255 165 0 |
| Suction cup | light blue 180 235 255 |
| Bounds, height | red 255 60 60 |
| Empty | grey 160 160 160 (*my call*: UVtools has none) |

They stand in one table beside the colour of supports, so milestone 6 can move them into the themes.

## 7. X-ray

Words served: (c). Key **Shift+X**; X is Cross-section today (*read*). A button **Look** in the view's bar holds Solid, X-ray and Wireframe.

- It draws the real mesh, in Prepare, Support and Preview. UVtools builds a model from layers for this; Vulcan has the better one already.
- First the depth of the solid model, then every triangle from both sides with strength 0.18 and without a depth test, in any order. The numbers are UVtools'. The result of any order is close enough for one colour; that is why no sorting is needed.
- Supports have strength 0.6, so that they read as supports. Holes and issues are drawn in full colour. *My call.*
- Picking, handles, the cross-section and the layer cut work in it as before.
- **Limit: 33 ms a frame for 2.2 million triangles** at 1920 × 1080. The first task measures it. If it takes longer: first one sample for each pixel in place of four, then half the width and height while the camera moves. If neither holds the limit, the task stops and reports.

## 8. Peel

Words served: (d), (g). A new tab **Peel** beside Issues, at the bottom in Preview. It needs a slice; until then it says "Slice to see the pull." with the button.

```
 Issues (14) | Peel | Problems
 Show: Pull v      Layer 212: 14.2 N     Peak: 27.9 N, layer 640   [Go to]
  N |                         . o peak
 30 |- - - - - - - - - - - - -/-\- - - - - - - - limit 30 N - - - - - -
    |            |           /   \___
 15 |     ____   |          /        \__        cups: light blue bars
    |____/    \__|_________/            \______________
    +------------^------- sudden growth ---------------> layer
```

- **Show** offers Pull (the start, newtons), Area (mm²), Area change (%), Shift (mm: how far the middle of the layer moves), Risk.
- **Pull** is Vulcan's own estimate, which the summary uses already. Its hover text: "An estimate, not calibrated for your printer." The machine's limit is a dashed line.
- **Sudden growth** is marked with a line and a dot: the layer below has more than 0.05 mm², growth is more than 4 mm² and at least 35 % (UVtools, *read*).
- **Risk** joins 0.6 of the area change and 0.4 of the shift. Each is divided by the value that 95 % of the changes of this print stay under, and capped at 5. Levels at 1, 2 and 3 (UVtools, *read*). It compares layers of one print only; the hover text says so.
- A click or a drag in the graph moves the layer. The layer on show has a line and a dot. The arrow keys step by layers while the graph has the focus.
- **Two warnings of UVtools** are bands under the curve: a lift faster than 90 mm/min where the area is over 40 % of the peak, and a lift under 2.5 mm where it is over 45 %. They read the movement of the resin, bottom and normal apart. Machines that move by themselves state none, and get no band.
- **On the model:** Colours > Peel paints each height with the value chosen in the graph. Five steps, with a legend in the view: under 25 % of the peak blue, to 55 % green, to 80 % amber, over that red, and sudden growth pink. The steps are named in the legend by their values.
- The numbers come with `read_slice` over MCP.

## 9. Looks and colours of the model

Words served: (e). They stand in the view's bar, with x-ray.

```
 Look: Solid | X-ray | Wireframe     Colours: Model | Peel | Overhang | Zones | Contact     Show v
```

- **Overhang:** faces that look down: red from 45° and flatter, fading to yellow at 60° (UVtools' 0.7071 and 0.5, *read*).
- **Zones:** bottom layers, transition layers, the rest. From the resin in use.
- **Contact:** what the first layer cures on the plate.
- **Light** (in Show): Camera (as today), Studio, Flat.
- **Show** also has: Issues, Box with sizes, Balance, Cut part.
- **Balance:** the middle of the weight of all models with a line down to the plate, and the area that touches it. Yellow where the line falls inside the area or within 1 mm of it, red where not. Hover text: "Printing pulls the plate up. A model that leans far needs a wider foot." A guide, not a check; UVtools treats it so.
- **Cross-section** gains Flip and Slab (a slice of chosen thickness), and "Cut part" draws what is cut away faintly (0.12).

## 10. Layer picture, layers and view aids

Words served: (e). The layer panel's bar gets three menus. Each holds one choice or switches; all start off.

| Menu | Holds |
|---|---|
| **Compare** | Below, Above, Both, Shared (difference and likeness to the neighbours); Onion skin with 3 to 7 layers; Split with -10, -1, +1, +10 and a line to drag |
| **Outlines** | Bounds, Pieces, Hollows, Middles, Circles, Triangles |
| **View** | Turn, Flip, Rulers (with scale bar), Map, Edges, Distance, Skeleton |

- A **Measure** button: two clicks give the distance in mm; a click inside a wall gives its thickness.
- Under the picture, one line: place and grey of the pixel under the pointer, cured area, bounds, zoom.
- **Summary** gains: Smallest and Largest layer (jump), a table of layers (height, area, pull, time, exposure), used up to this layer and left (resin, time), the pictures the file carries, and **All layers**: one picture in which brighter means cured in more layers.
- **View aids in 3D:** Measure (two clicks), Play (1× to 50×), Turntable, a cube that shows and sets the direction, the zoom in %, and "Save picture". A double click on the model in Preview goes to that layer.

## 11. What the code needs

| Where | What is new |
|---|---|
| `vulcan-resin` | `checks`: overhangs, weak islands, cells of a finding (`extent`); `figures`: area, middle, pull, growth, shift, risk; `repair`: the three layer repairs |
| `vulcan-shape`, `vulcan-ops` | `fill` and the step Fill |
| `vulcan-geom` | the volume and middle of a closed mesh |
| `vulcan-cmd` | `issues`: one record for all kinds, its key, fixes and commands; the remedies; repairs and figures in the slice |
| `vulcan-render` | looks, colours by layer and by slope, light, slab, cut part |
| `vulcan-ui` | Issues and Peel panels; issues in slider, picture and 3D view; the menus of sections 9 and 10 |

- **The slice** draws and measures in parallel and writes in order today. With a repair on, drawing goes in groups of 64 layers, the repair runs through them in order, and packing is parallel again. With all repairs off, the present path stays as it is.
- **Colours by layer** are a table the graphics card reads by height: one entry a layer. A new choice changes the table, not the mesh.
- **Commands and MCP:** `read_issues` joins the functions that read the project. `read_checks` goes: it told less of the same. The looks are view commands like the others, so an agent can take the same pictures.
- **Exposure of parts (6b)** also changes the slice. It comes later and finds the repair as one step between drawing and packing. An added pixel belongs to the part of the piece it carries; its plan says so.

## 12. Licences

Rules, numbers and colours are translated; drawing is written anew, since UVtools draws with other libraries. No icon, picture or text of UVtools is copied. Its pictures stay out of git.

| File in Vulcan | From UVtools (AGPL-3.0) |
|---|---|
| `vulcan-resin/src/checks/figures.rs` | `UVtools.Core/Layers/LayerMechanicalAnalysis.cs` |
| `vulcan-resin/src/checks/overhangs.rs`, change to `checks/contact.rs` | `UVtools.Core/Managers/IssueManager.cs`, `Layers/LayerIssueConfiguration.cs` |
| `vulcan-resin/src/repair.rs` | `UVtools.Core/Operations/OperationRepairLayers.cs` |
| `vulcan-ui/src/preview/peel.rs` | `UVtools.UI/Controls/LayerAreaPeelCurveControl.cs` (levels and warnings) |
| `vulcan-ui/src/view3d/issues.rs`, `facts.rs` | `UVtools.UI/Controls/LayerModel3DView.cs`, `MainWindow.Layer3DPreview.cs` (colours, sizes of box and balance mark) |

## 13. Left out, and why

| Of UVtools | Why |
|---|---|
| Previews of the tools for lithophanes, circuit boards, masks, layer import, calibration | Vulcan has no such tools; there is nothing to preview |
| Region, mask and pixel editor | they choose pixels to edit; Vulcan changes models. Not views |
| Compare with the layer before the last edit | no edits of pixels exist. The red and green marks of a repair do this job |
| G-code text | the file kinds written today have none. It fits milestone 6d |
| 3D model built from layers and its quality setting | the real mesh is drawn |
| Moving picture files (GIF) | a file to export, not a view, and needs a new library. Play and Turntable show the same in the window |
| "Detect" button | the checks run by themselves |
| Cost of the resin | in milestone 6 by the owner's words; not built twice |

## 14. How it is proven

- **Known shapes.** Each check has a small model whose answer is known by hand: a bar over air, a cup, a shut box, two blocks with a gap. Nothing is claimed about real prints: all start values are untested on a printer.
- **Against UVtools:** the numbers of area change, shift and risk for a short list of areas, worked out by hand from its formula.
- **Nothing changed by accident:** with repairs off, the layer file is the same byte for byte.
- **Time:** x-ray and solid with 2.2 million triangles; the checks and the slice of the largest sample before and after, one reading each on an idle machine.
- **In the real window:** every remedy is pressed once on a real model, with pictures for the owner.

## 15. Best practice

- **Code quality, re-use, modularity.** One finder, one issue record, one table of kinds and colours, one function that draws remedy buttons. The Islands panel and its marks are replaced, not kept beside the new ones. Fill uses the booleans and places that exist, Vent the drain holes, Scale and Move in the placing commands. Doubt: the checks and the slice both draw layers. Joining them would make the checks wait for a slice.
- **Use.** Trouble, place and remedy stand in one row. The same issue looks the same in four views. Names are one to three words; explanations are on hover. No new window. Doubt: with everything on, the 3D view is full. That is why all but Issues start off.
- **Long term.** Remedies are steps, so a changed model keeps its mending. All numbers follow the machine and the resin. A new check needs one entry in the table of kinds. The Fill step and the colour table serve FDM later too.

## Names

Some names above clash with tools and steps that exist (Attach, Join, Repair) or are longer than they need. The names a person sees, with their hover texts, stand in the plan under "Names in the window"; they are the ones to build.
