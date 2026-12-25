# Milestone 2, "First resin slice": design

**Status: approved on 2026-12-24 by the running session under the owner's authority of 2026-12-23.** The output-error measurement is in; section 14 holds what it settled. Parent: `2026-12-22-vulcan-slicer-design.md` ("the approved design"). Roadmap: `docs/PLAN.md`, milestone 2. It builds on the code of milestone 1 as it is in `src/`.

Labels: *measured*, *read* (in code or a document), *inferred*. **[E]** marks what the output-error measurement decided; section 14 says how. Encrust paths are relative to its `crates/` at commit `47b062e`, PrusaSlicer is at `e45e1e9`, OrcaSlicer at `1a61ffd3`.

## 1. What this milestone delivers

You can take a model from a file to a `.pp1m` that the Photon P1 Max can read: load it in any of six formats, place it, copy it, repair it, slice it, look through the layers, read the time and the resin, and save.

It serves these requests of the owner: import and export of the standard formats at any node; model placement; model repair; machine and resin profiles that can be imported, exported and copied; anti-aliasing; heavy work spread over all workers; every operation open to MCP, scripts and tests; a window modelled on good 3D art programs. The owner's newest words also apply: copy from PrusaSlicer and OrcaSlicer where their code fits (section 11).

Supports are milestone 3. Until then only models that need none give a useful print. No test print is asked for.

## 2. What the person experiences

### 2.1 A session

1. **Choose the machine and the resin.** Two drop-downs sit above the 3D view. The machine is already Photon P1 Max. The resin list is empty at first and offers "Import a resin" and "New resin". Import takes a Vulcan resin file, or a `.pp1m` you made earlier with another slicer: Vulcan reads the resin values out of it.
2. **Drop files** of any of the six formats. Each object in a file becomes a model. A file with several objects becomes a group that keeps their layout.
3. **Lay it on a face.** Press F. The flat areas the model can rest on light up. Click one: the model turns so that this area lies on the plate.
4. **Make copies.** Ctrl+D asks "How many?" in the bar above the view. The copies stand beside the model. They share its steps: change a step and all copies change.
5. **Arrange.** Press A. The models move apart and onto the plate. What does not fit is set beside the plate and named in Problems.
6. **See what is out of bounds.** The part of a model outside the build volume is drawn red with stripes. Problems says "lid sticks out 3.2 mm on the right" with **[Arrange]**. Too low gives **[Drop to plate]**.
7. **Repair.** Problems says "knob is not closed: 14 open edges" with **[Repair]**. The button adds a Repair step. Its row says "2 holes filled, 14 corners joined".
8. **Slice.** Press Ctrl+R, or the Slice button at the end of the bar. The Preview workspace opens. The layer you look at appears first; the rest fills in while you look around.
9. **Look through the layers** with the slider, the wheel or Page Up and Page Down. The 3D view is cut open at the same height.
10. **Read the numbers:** "about 10 h 30 min, 591 ml, 2,829 layers".
11. **Save** with Ctrl+Shift+E. If you change the exposure first, nothing is sliced again: the layers do not depend on it.

### 2.2 Preview workspace

```
+---------------------------------------------------------------------------+
| File Edit Object Step View Help  [Prepare][Preview][Graph]    Ctrl+K find |
| Machine [Photon P1 Max v]  Resin [My grey 0.05 v] *2     [Slice] [Save]   |
+--------------------------+------------------------------+-----------------+
| LAYER 1240 of 2829       |                              |SLICE            |
| +----------------------+ |                              |Layer    [0.05]mm|
| |                      | |                              |Exposure [2.6]s <|
| |    layer picture     | |     3D VIEW, cut open  |2829|  was 2.4        |
| |  wheel zooms, drag   | |     at this layer      | |  |Edges  [smooth v]|
| |  pans; pixels show   | |                        | o  |[Changed only]   |
| |  from 4x up          | |                        | |  |-----------------|
| +----------------------+ |                        | 1  |SUMMARY          |
| Z 62.00 mm  4,120 mm2    |                              |about 10 h 30 min|
| [Fit] [1:1]              |                              |591 ml           |
+--------------------------+------------------------------+-----------------+
| PROBLEMS (1)  ! lid: 3 gaps closed, layers 40-42   [Go to] [Repair]       |
| Page Up/Down: layer. X: cross-section.   Slicing 43%, 0:31 left  [Stop]   |
+---------------------------------------------------------------------------+
```

- The slider is the right edge of the 3D view, inside its panel but beside the picture. Layers not yet sliced are hatched on it. A box takes a layer number or a height in mm.
- Layer picture and 3D view always show the same layer. If a new slice has fewer layers, the slider moves to the nearest one that exists.
- The layer picture shows real pixel values. Zoomed out, a pixel of the screen shows the brightest printer pixel under it, so thin walls never vanish.
- The numbers in the sketches are placeholders.

**Cross-section.** X opens the model in any workspace: along the layers, or along X or Y, with a handle to drag. Preview starts with it on, following the slider. The cut is filled with a flat colour, so a hollow wall is easy to see.

### 2.3 Profiles

Values are changed in two places that use the same fields:

- **The Slice settings beside the view** change this project only. A changed value is bold, with the profile's value under it and an arrow that puts it back. The `*2` beside the resin counts the changes. **[Save to resin]** writes them into the profile, or into a new one with a name you type.
- **The Profiles window** (from either drop-down, or the Edit menu) changes the saved profiles.

```
+-- Profiles -----------------------------------------------------------+
| MACHINES            | My grey 0.05        for Photon P1 Max           |
|  Photon P1 Max      | Copied from My grey on X2. 3 values to check.   |
| RESINS              | [Find a setting        ]  [x] Changed only (3)  |
|  My grey 0.05    !3 |-------------------------------------------------|
|  My grey 0.02       | EXPOSURE                                        |
|  Water clear        |  Layer height      [0.05 ] mm                   |
|                     |  Exposure          [2.6  ] s   was 2.4  <  [ok] |
| [New] [Import]      |  Bottom exposure   [     ] s   ! needed to save |
| [Copy to machine v] |  From              [test tile, 12 Dec         ] |
| [Export] [Delete]   | MOVEMENT ...  ANTI-ALIASING ...  RESIN ...      |
+---------------------+-------------------------------------------------+
|                                   [Save as new] [Undo changes] [Save] |
+-----------------------------------------------------------------------+
```

- The built-in machine cannot be overwritten. "Save" on it makes your own copy.
- **Copy to machine** makes a second resin for the other machine. The values that depend on the machine (exposures, lifts, anti-aliasing) get a "check" mark that goes when you change or confirm them.
- Closing with unsaved changes asks with three buttons that name the result: "Save to My grey", "Throw changes away", "Keep editing".
- **Choosing another resin in a project** drops the project's changes to the old one, because 2.6 s for one resin is wrong for another. The status bar says so; one undo brings both back.

### 2.4 States

| State | What the person sees |
|---|---|
| Empty plate, Preview | "Nothing to slice. Add a model in Prepare." with the button |
| No resin chosen | Slice stays off. Its hint: "Choose a resin first" |
| Resin value missing | Slicing and preview work. Save is off: "My grey has no bottom exposure. [Fill in]" |
| Reading a large file | A row in Objects at once, with the share done and Stop |
| Slicing | Share done and time left; the view and the layer slider stay usable; Stop |
| Stopped | "Stopped. [Slice again]" Any single layer can still be looked at |
| Out of date | Old layers stay in view, dimmed, under "Out of date: lid was moved. [Slice again]". Save is off |
| A change while slicing | The slice stops, since its file could not be saved: "Stopped: lid was moved. [Slice again]" |
| Model partly outside | Slice is off, with the model's name and [Arrange] |
| Model wholly beside the plate | It is left out. The summary says "2 models beside the plate are not in this slice" |
| Broken step | Slice and Save are off until it is fixed or turned off (approved design, 4.5) |
| Repair refused | The step is red: "Could not close this model: 6 open edges are left. The model was not changed. [Show them]" |
| Disk full | "Could not save: the disk is full." The slice stays, so Save elsewhere works at once |
| File not readable | Its row says why, for example "This 3MF file is protected and cannot be read." Other files still load |

### 2.5 Default keys

| Key | Does | Key | Does |
|---|---|---|---|
| F | Lay on face | Ctrl+R | Slice |
| A | Arrange | Ctrl+Shift+E | Save print file |
| End | Drop to plate | Page Up, Page Down | Next, previous layer; Shift: 10 |
| Ctrl+D | Copy | X | Cross-section on, off |

Ctrl+I and Ctrl+E now import and export every format. The workspace keys take their final order now, so that they change once: Ctrl+1 Prepare, Ctrl+2 kept for Support, Ctrl+3 Preview, Ctrl+4 Graph (today Ctrl+2). All keys can be changed.

## 3. Formats

One command imports and one exports. The file's ending picks the format, for a model or for any of its steps, as STL does today. An Import step's file can be replaced by a file of another format.

| Format | Read | Written | Units | Several models | Not kept |
|---|---|---|---|---|---|
| STL | shape | shape | none stated, taken as mm | joined into one | names, colour |
| OBJ | shape, object names, one colour per object from its material file | shape, names | none stated, taken as mm | one per `o` line | textures; faces with more than 3 corners become triangles |
| PLY | shape, text and binary | shape, binary | none stated, taken as mm | joined into one | vertex colours |
| 3MF | shape, names, colour, placement, parts by reference | shape, names, colour, placement | stated; written in mm | yes | settings and paint of other slicers, textures, supports |
| AMF | shape, names, colour, placement, plain or zipped | shape, names, colour, placement | stated; written in mm | yes | curved triangles are read as flat; mixed materials |
| FBX | shape, names, colour, placement, axes | shape, names, colour | stated; written in mm, Z up | yes | animation, bones, cameras, lights, textures |

- **Colour** means the one colour a model already has. Filament per area comes in milestone 8.
- **The same object placed several times** in a 3MF or AMF file becomes copies when the places differ only by position and turn about the vertical. Any other placement is worked into the corners, because a Place step has no shear or mirror.
- **Import says what it left behind,** as a fact on the Import step: "textures were not read". Export says it under the file name before saving.
- G-code is milestone 6.

## 4. Placement

All four are commands that write plain numbers into the model's Place step. No new kind of step is needed: section 5 of the approved design lists them as parts of Place. Each is one history entry, and "Move", "Turn" and "Scale" stay editable afterwards.

| Tool | How it works |
|---|---|
| **Lay on face** | The candidates are the flat areas of the model's convex hull (the shape of a sheet stretched round it), because a model can only rest on those. Areas under 5 mm2 or with a sharp tip are left out, as in PrusaSlicer. A click turns the area down and drops the model. A script gives a direction instead of a click |
| **Drop to plate** | Sets the height so that the lowest point is at 0 |
| **Arrange** | Packs the real outlines, not boxes, on a 1 mm raster, 3 mm apart, 2 mm from the edge, with quarter turns allowed. The bar holds the distance and the turn switch. A group moves as one piece. It runs on a worker; if a model changed meanwhile, it changes nothing and says so |
| **Copy** | See below |

**Copies.** Milestone 1 settled that a copy is a second model whose own Place step follows the shared steps. That is kept, with two rules it did not state:

- A model gains the setting `copy_of`. Without it the program cannot tell copies, where an edit is meant for all, from two models that share steps in the Graph, where milestone 1 gives each its own step when steps are moved.
- The first copy splits the last Place in two: tilt, scale and height go into a shared Place, and each model gets an own Place that holds only its position and its turn about the vertical. The own Place always stays last. A new step goes before it, for all copies. Tilt or scale with a tool goes to the shared Place.

"Make separate" gives one copy its own steps. When the first model is deleted, the oldest copy takes its place.

**Out of bounds** uses the exact box of each placed model against the machine's build volume. It is worked out whenever a result changes.

## 5. Repair

A step, added by hand or from the Problems button. Import never repairs on its own; it only checks whether the mesh is closed and says so.

Stages, in this order: drop flat and double faces; join corners within the set distance; drop loose open scraps under 1 mm2; make all shells face the right way; fill holes; check. Settings: **join distance** (0.01 mm) and **fill holes** (on). The step works in the model's own coordinates, so placing the model never runs it again.

- **Hollow interiors stay.** A shell inside another one keeps facing inward and is never filled or dropped. Test: a hollow box of 7,000 mm3 stays 7,000 mm3.
- **It refuses what it cannot repair.** At the end every edge must be walked as often in one direction as in the other. If not, the step fails, says how many open edges are left and shows them. Encrust hands back the mesh as it was without a word in that case; that is changed.
- Shells that overlap are not a fault. The slicer joins them (section 7).
- It says what it did, in numbers, on the step row.

**Slicing a mesh that is not closed** is allowed. Small gaps in an outline are closed by a straight line, and Problems names the model and the layers. The person decides whether to repair.

### What new meshes make due

Repair is the first step that makes a second mesh, so these items of `docs/TODO.md` are done here:

| Item | Answer |
|---|---|
| Graphics memory has no limit | Meshes in view always stay. Others stay up to 1 GB, least recently drawn dropped first: the rule results in memory already follow |
| Meshes of a cancelled import are kept | The job holds its meshes and hands them over only when it finishes |
| Turning several very large models reads all corners each frame | The box is taken from the corners of the convex hull, which lay on face needs anyway. The hull of a mesh is worked out once |
| Exporting a dropped result reads on the window's thread | The export job gets the mesh's name and reads it on the worker |

## 6. Profiles

**Machine:** name, maker, build size, pixels across and deep, image mirrored or not, layer height range, file format. Pixel size is worked out from size and pixels, never typed.

**Resin:** name, maker, the machine it is for, and:

| Group | Values |
|---|---|
| Exposure | layer height, exposure, bottom exposure, bottom layers, transition layers, where the values come from |
| Movement | for bottom and normal layers: two-stage lift (distance and speed of each stage) and the two speeds of the way down, which crosses the lift's distances; with a second lift of 0 there is one stage up and down, at the first speeds; rests before exposure, before lift and after lift |
| Anti-aliasing | section 8 |
| Resin | density, vat temperature, type, film |

**Layer height belongs to the resin.** An exposure time only holds for one layer height, so the two must travel together. "My grey 0.05" and "My grey 0.02" are two resins. The approved design lists layer height under "Print settings"; that third kind of profile starts with supports in milestone 3.

**Where they live.**

- *Saved profiles:* one readable JSON file each, in the program's settings folder, under `profiles/machines` and `profiles/resins`. Import and export copy that same file. Deleting moves it to the recycle bin.
- *Built in:* the Photon P1 Max (11520 x 8640 pixels, 285.5 x 214 x 300 mm, 0.02 to 0.15 mm layers, each with its source). No resin is built in: the sources found disagree (*read*: Anycubic's page gives 2 s for its standard resin, a factory profile seen by UVtools gives 3 s), and the approved design forbids invented values. Reading the resin out of an own `.pp1m` fills the gap in one step.
- *In the project:* a full copy, both as picked and as used now. So a project opens the same on a computer that has none of the profiles, and still shows what was changed. **[Save to resin]** there adds the profile to that computer.
- Saving a profile that the open project uses also updates the project, as one history entry. Other projects never change on their own.
- Projects saved by builds of milestone 1 are not converted, since nothing was released. Opening one says that its version is too old.

A profile file of a newer version, or with a value outside its limits, is refused with the field's name.

**Screen size.** The machine starts at 285.5 x 214 mm, the size the current slicer uses and Anycubic states. The build plate takes it from there; the 285.696 x 214.272 mm of milestone 1 goes. The print in milestone 11 settles it.

## 7. Slicing

### 7.1 In the graph

A plate gets steps, as a model has. This milestone has one: **Slice**. Its input is what stands on the plate; its result is Layers. Opening the plate in the Graph shows it, and the Settings panel edits it like any step. Steps now state what each input carries (bodies, a plate or layers), so a wrong wire is refused with the reason (approved design, 4.5).

Unlike other steps, Slice does not run on its own after every change. It can take a minute and fill every worker, so the person starts it.

### 7.2 From mesh to layer

1. **Outlines.** Each body is cut at the middle height of each layer. Copies are cut once; their outlines are turned and shifted into place.
2. **Pixels.** The outlines are drawn straight into runs of equal grey, never as a full picture (about 95 MB each).
3. **Packing.** Each layer is coded and zipped on the worker that drew it.

A place is solid when the outlines round it add up to more than zero. So overlapping bodies join, and a cavity, whose outline runs the other way, stays empty. Empty layers above the top are not written.

### 7.3 One interface for the outlines [E]

The owner asked whether PrusaSlicer should be the model for slicing, and said its code could be copied where it fits. The choice is between a translation of its `TriangleMeshSlicer` (`slice_mesh` with `make_loops`) and Encrust's `core-slicer`. Result 6 of the measurement decides. **Rule: PrusaSlicer's, unless it gives more wrong pixels or cannot meet the 82 s.** Reasons: it closes small gaps in bad meshes and has done so for years, and filament slicing in milestone 6 needs the rest of the same file (top and bottom surfaces, colours). Encrust's is already Rust, runs today and matches the STL's size to 0.0007% (*measured*).

Both fit behind this, in `vulcan-geom::outlines`:

```rust
/// One body to cut. `shape` holds tilt, scale and height; the result is in millimetres.
pub struct SolidToCut<'a> { pub mesh: &'a Mesh, pub shape: DAffine3, pub places: &'a [PlateSpot] }
/// Where one copy stands: a turn about the vertical in radians, then a shift in millimetres.
pub struct PlateSpot { pub turn: f64, pub shift: DVec2 }
/// Closed rings with the solid on their left, in millimetres, not yet joined with each other.
pub struct Outlines { pub points: Vec<Vec2>, pub ring_ends: Vec<u32>, pub closed_gaps: Vec<ClosedGap> }

impl<'a> CutPlan<'a> {
    pub fn new(solids: &'a [SolidToCut<'a>], heights: &[f32], task: &TaskContext) -> Result<Self, Cancelled>;
    pub fn outlines(&self, layer: usize) -> Outlines;
}
```

The resin side reads the rings as they are. Filament slicing will join them into areas first. Nothing outside the module knows which source won, and only the winner is built.

### 7.4 Workers, memory and disk

- **Queue.** `Slicing` joins the queues between live preview and background, as approved. The two screen workers never take it.
- **Order.** The layer on screen goes to the live preview queue and is cut first. The rest runs from the bottom up, one layer per piece of work, so no piece lasts long and Stop acts at once. A stopped slice drops its unfinished file.
- **Memory.** The cutting plan, a table with the place, size and area of each layer, and the pictures of the few layers last looked at. No stack of layers.
- **Disk.** Finished layers go to one file per plate in the project's working folder. That file is itself a ZIP, so saving copies the packed layers without packing them again. A new slice writes its own file and takes the place of the old one when it is finished. It is not part of the project: a reopened project is sliced again.
- **Looking before slicing.** Any single layer can be drawn on demand, with the same code, before, during or after a slice.

### 7.5 What makes a slice out of date

A slice is stored under a key, as every result is. The key holds the shape and place of each visible model on the plate, the machine's size and pixels, the layer height and the anti-aliasing values. If the key matches again, for example after an undo, the slice is good again.

Exposure, movement and resin data are not in the key. They only go into the saved file and the estimate, so changing them takes no new slice.

The result is the same with any number of workers. Whether two computers also agree is not promised, as in the approved design (4.8).

## 8. Anti-aliasing

| Setting (per resin, can be changed per project) | Start | Effect |
|---|---|---|
| Edges | smooth | A pixel's grey is the exact share of it that is covered. Off gives black and white |
| Faintest grey | 0 | Any lit pixel gets at least this. Faint grey may not cure: one test found nothing cured below 160 of 255 (*read*). The right value needs a print, so none is claimed |
| Blur | 0 mm | Softens the edge. In mm, so it means the same on every machine |
| Smooth between layers | off | Averages 4 cuts inside each layer, so shallow slopes get grey steps. Slower; reading 1 says how much |

A `.pp1m` layer carries 16 greys, so each grey is written as the step at or above it. No profile sets this.

Encrust draws with 5 cuts per layer and a formula that needs a curing depth nobody has measured for these resins. One cut, and a plain average when the setting is on, replaces that. It also gives the speed target its room: Encrust's notes give 3.9 ms per layer with 5 cuts against 0.27 ms with one, on a test disc (*read*). Whether the current slicer cuts once or several times is not known; reading 9 finds out.

## 9. The print file

`.pp1m` is a ZIP: two preview pictures, one image per layer, and text files with the settings. The layout comes from Encrust's writer, checked against UVtools and the owner's own files. Saving writes beside the target and then swaps, as every save here does. The preview pictures show the plate as the 3D view draws it.

**How the 11 settings differences are settled.** General rule: a value the person can set comes from the profile. A value they cannot set follows a file that has printed on this machine. Result 5 can change a row marked [E].

| # | Setting | Vulcan writes | Why |
|---|---|---|---|
| 1 | Screen size | the machine's 285.5 x 214 | Same as the current slicer; the difference came from the trial's own profile |
| 2 | Pixel size | worked out: 24.783 and 24.769 | Follows from 1, so the two can never disagree |
| 3 | Scene file version | 1 **[E]** | As UVtools writes. The file that prints says 3, but that layout is not known |
| 4 | Active resin | the resin's own name | A fixed name can be confused with a resin stored in the printer |
| 5 | Resin type | the resin's "type"; "standard resin normal" at first **[E]** | As in the file that prints |
| 6 | Target temperature | the resin's vat temperature; 20 at first **[E]** | The trial wrote a fixed 25 |
| 7 | Maker, resin, film and setting names | written when filled in, else left out | UVtools found that empty ones must be absent (*read*) |
| 8 | Factory resins | our resin, the same as in the user list | A printer once used the factory entry in place of the user's and stopped early (UVtools issue 1176, *read*). With equal values it cannot matter which one is read |
| 9 | Shrink factors | left out **[E]** | Vulcan does not scale the layers, and neither did the current slicer |
| 10 | Second bottom exposure | the bottom exposure **[E]** | What it does on this machine is not known; 25 against 30 s is one of the results awaited |
| 11 | Own settings per layer | 0 **[E]** | As in the file that prints, which has the same transition layers |

**Saving is refused** while a needed value is missing, the slice is out of date or a step is broken. The reason and a button to fix it are shown.

**Time and resin.** Resin is the lit area of every layer times its height. Time adds, per layer, exposure, rests and the two-stage moves. Encrust's formula is the start. It gave 42,054 s where the current slicer gave 37,796 s for the same job (*measured*), so the display says "about". Which is closer is known after a real print.

## 10. Every-layer comparison

**What it does.** It reads two `.pp1m` files and compares every layer at the printer's pixels: regions that only one file lights, and the distance between the edges of the two. It sorts edge points into straight, thin and corner. The result is one JSON report with the worst layers first. Where the files differ, the STL itself is the judge: at such a point it counts how the surfaces wind round it. The trial showed that the current slicer can be the wrong one (*measured*: its worst straight-edge difference is its own error).

**How it runs.** As an example program of `vulcan-resin`: `cargo run --release --example compare_layers -- ours theirs model report.json`. It is not in the released program, and it takes its files by path, so no real print file enters the repository. The tests run the same functions on small made-up shapes with known differences.

**What must hold.** Every layer of the test set, sliced for the same screen size. The set is the large job and the small job, the two that have a file from the current slicer, plus the models of open point 3:

- no region over 100 pixels lit by one side only, unless the STL shows that the other file is wrong;
- straight edges within 1 pixel, with the same exception;
- each group of thin and corner points over 2 pixels has a named cause **[E]**: the one remaining region, the eight small patches and the 84,174 points are results 1 to 4.

The MultiBenchy has no file from another slicer. It serves speed, several files in one drop and file names in other scripts.

## 11. Code

### 11.1 Crates

| Crate | Gains | May use |
|---|---|---|
| `vulcan-geom` | `outlines`, `repair`, `hull`, `arrange` | as today |
| `vulcan-io` | the five formats behind one reader and one writer | as today |
| `vulcan-graph` | plate steps, what an input carries, `copy_of` | as today |
| `vulcan-ops` | the Repair step; the settings of the Slice step, which `vulcan-cmd` runs | as today |
| `vulcan-resin` *(new)* | drawing, `.pp1m` in and out, estimate, comparison | prof, task, geom, io |
| `vulcan-profile` *(new)* | machine and resin fields, files, library, built-in machine | prof, graph, io |
| `vulcan-cmd` | the commands, and the slice held per plate | also resin, profile |
| `vulcan-render` | cut plane, memory limit | as today |
| `vulcan-ui` | Preview, Profiles window, tools | also profile |

`vulcan-resin` takes plain numbers and does not know profiles, so other resin formats in milestone 5 plug in beside `.pp1m`. Profile fields use the setting descriptions that steps already have, so the Settings panel, units, limits, undo and MCP are reused.

### 11.2 Copied or translated, and why that source

| Part | Source chosen | Why, and what was passed over |
|---|---|---|
| Outlines | PrusaSlicer `TriangleMeshSlicer.cpp` or Encrust `core-slicer` (`bins, contour, engine, layer, plan, plane, solid, stitch`) **[E]** | Section 7.3. OrcaSlicer's file is nearly the same as PrusaSlicer's |
| Drawing pixels | Encrust `core-raster` (`area, blur, pixels, preview, rastered, runs, scanline, settings`) | It draws straight into runs. PrusaSlicer's `AGGRaster` fills a full picture per layer, 95 MB each |
| `.pp1m` writer and reader | Encrust `format-anycubic` (`pwsz` with `settings, scene, reader`; `rle`) and the parts of `core-format` they use | Neither PrusaSlicer nor OrcaSlicer writes this format. The program name in the file becomes ours |
| Time estimate | Encrust `core-format/job.rs` (`print_time_s`) | PrusaSlicer's is for its own tilting printers |
| Repair | Encrust `core-geometry` (`mend, topology, orient` with its corrected volume sum, `triangulate`, and `repair/*`) | It keeps cavities and fills holes with well-shaped faces. One part of `mend`, `patched`, is not copied: in the boolean trial it lost material round edges that four faces share (*measured*). Such edges are split between the faces that belong together, and a test holds it: two boxes that touch along one edge keep both volumes. PrusaSlicer and OrcaSlicer repair with admesh, which fills holes with a plain fan and only runs on STL |
| Lay on face | PrusaSlicer `PlaceOnFaceGizmoPlanes.cpp` | It uses the convex hull. Encrust's `flat_faces` also offers faces that can never touch the plate |
| Arrange | Encrust `core-plate` (`arrange, aside, mask, occupied`) | Small and pure Rust. PrusaSlicer's and OrcaSlicer's need large C++ geometry libraries (libnest2d and others). They turn parts by any angle; for a resin plate quarter turns do |
| 3MF | Encrust `core-mesh-io` (`three_mf` with `model, package, parse`; `export/three_mf`), changed to keep each object apart | Already Rust, reads units, parts by reference and mirrors. PrusaSlicer's and OrcaSlicer's readers are the reference for files they write |
| AMF | OrcaSlicer `Format/AMF.cpp`, translated | PrusaSlicer has dropped AMF. OrcaSlicer converts inches only; we add the other units of the standard |
| OBJ | the `tobj` library; own writer | A maintained Rust library reads it. It has no writer, so we write our own |
| PLY, FBX | libraries; own FBX writer on `fbxcel` | OrcaSlicer reads both through Assimp, a very large C++ library, and none of the three slicers was found to write them |
| Profiles | ideas only: named profiles, changed marks (both slicers) | Their resin profiles are for Prusa's printers or do not exist. Our fields already have a schema |

Each copied file gets its `docs/PROVENANCE.md` row in the same commit. Encrust's files carry no licence line of their own; its repository is AGPL-3.0-only (*read*). Several of its geometry files run on the `rayon` library; those loops move to `vulcan-task`, so all work stays in our queues.

### 11.3 New libraries

| Library | Version | Licence | Why |
|---|---|---|---|
| tobj | 4.0.5 | MIT | OBJ and its material file |
| ply-rs-bw | 4.0.1 | MIT | PLY, text and binary |
| quick-xml | 0.43 | MIT | 3MF and AMF text |
| ufbx | 0.11.8 | MIT or Unlicense | Reads FBX. C code, built with the compiler that zstd already needs |
| fbxcel | 0.9.0 | MIT or Apache-2.0 | Writes the binary FBX container |
| parry3d | 0.31 | Apache-2.0 | Convex hull. Support placing in milestone 3 needs its ray search |
| earcutr | 0.5 | ISC | Fills long holes |
| png | 0.18 | MIT or Apache-2.0 | Preview pictures, and layer pictures for MCP |
| zip, feature for deflate | 9.10, in use | MIT | The print file, 3MF, zipped AMF |

### 11.4 Commands

Window, MCP, scripts and tests all run these. Those marked * are jobs with progress and Stop.

| Group | Commands |
|---|---|
| Files | `file.import`*, `file.export`* (they replace the two STL commands), `step.replace_file`* for all formats |
| Placement | `object.lay_flat` (a direction in the model's own coordinates), `object.drop`, `object.copy` (count), `object.separate`, `plate.arrange`* |
| Plate | `plate.set_machine`, `plate.set_resin`; single values go through the existing `step.set` |
| Profiles | `profile.new`, `profile.set`, `profile.rename`, `profile.copy_to`, `profile.import`, `profile.export`, `profile.delete`, `profile.save_from_project` |
| Slice | `slice.run`*, `slice.save`* |
| View | `view.layer`, `view.section`; tool choice "lay on face" |

Repair needs no command of its own: `step.add` adds it. MCP gains three things to read: the profiles, the state of the slice with its numbers, and one layer as a picture. The Profiles window keeps its changes until Save, which runs `profile.set`. Profiles lie outside the project, so its undo does not reach them.

## 12. Speed

Target: 82 s or less for the large job, STL to saved file. The current slicer took about 4 minutes (*the owner's timing*), so the target stays. Encrust took 81.7 s with 23 workers (*measured*). We keep two workers for the screen, which costs about 9% (*measured*). So copying alone would miss the target (*inferred*).

Where the room comes from (*inferred*, checked by the first reading): one cut per layer in place of five; layers packed by many workers at once and copied on save; reading and joining corners in parallel. The profiler gets a scope for each stage: read, close check, plan, outlines, draw, pack, save.

## 13. Readings before building

These are taken as numbers with no pass or fail, before work is built on them.

| # | Reading | Decides |
|---|---|---|
| 1 | Time of each stage on the large job, 1 cut and 4 cuts, on our worker pool | Where to spend work for the 82 s |
| 2 | Results 1 to 6 of the output-error measurement **[E]** | Section 14 |
| 3 | Size of the packed layers of the large job, and the time to copy them into the saved file | Whether saving by copying is as cheap as section 7.4 assumes |
| 4 | One layer on demand on the large job: the first, then the next | Whether the plan is built on opening Preview or on the first look |
| 5 | Convex hull and the closed check on 11.7 million triangles | Whether they run at import or when first needed |
| 6 | PLY and OBJ reading at 11 million triangles | Whether the PLY library is fast enough or a plain binary reader is needed |
| 7 | Whether the test models and the MultiBenchy are closed | Which real files show the Repair offer |
| 8 | `ufbx` and `parry3d` built on the three systems, and the size of the program | Whether the size limit holds |
| 9 | How the greys on shallow slopes change between layers in the current slicer's file | Whether "Smooth between layers" must be on for a fair comparison |

## 14. What the measurement settled [E]

The true shape is the STL cut once per layer at mid-height, worked out apart from both slicers. All numbers are *measured*.

| Result | Finding | Decision |
|---|---|---|
| 1 One region | The surface there crosses the cut within 0.002 mm; the STL says it is not solid | Our side is right. The comparison report names it a height tie |
| 2 Thin parts and corners | 83,000 of the 84,174 points come from the trial's 2-pixel blur. Before the blur its pixels match the STL | Blur starts at 0, as section 8 says. No code to correct |
| 3 Patches | The current slicer is right; the same blur hid them | The same |
| 4 Fixes | None needed | The trial's snap of a share under 2% to black and over 98% to white is dropped, since section 8 asks for the exact share |
| 5 The 11 settings | No row of section 9 is proved wrong. The scene file stays version 1, because the layout of version 3 is not known. What the second bottom exposure does is still not known | Section 9 stands |
| 6 Which slicer | On the small job PrusaSlicer without gap closing has 4,048 wrong pixels, Encrust without blur 7,550; both stay under 1 pixel everywhere. PrusaSlicer's own gap closing of 0.049 mm makes thin gaps worse | PrusaSlicer's `TriangleMeshSlicer`, without the closing radius. As whole programs PrusaSlicer took 753 s and 18 GB for the large job, Encrust 213 s and 2 GB, six threads each. Those times include joining outlines and drawing full pictures, which we do not copy. So the outlines are timed on the large job as soon as they exist; if they cannot meet 82 s, Encrust's are taken |

The current slicer cuts once per layer (*measured* on its greys on shallow slopes), so the comparison runs with "Smooth between layers" off.

## 15. Tests

One proof per behaviour. Each fails without the code it covers.

| Area | Proof |
|---|---|
| Formats | For each of the five: write two named models, read them back, same shape, size and what the table in section 3 promises. Plus: 3MF in inches with parts by reference, zipped AMF, FBX in metres with Y up |
| Copies | A change to a shared step shows on both; "Make separate" ends that; deleting the first model keeps the copy |
| Placement | A tilted wedge laid flat rests at 0. Arranged models never overlap and stay on the plate; the ones too many stand beside it; a group keeps its layout |
| Out of bounds | A model 1 mm over the edge is named and slicing refuses |
| Profiles | Change, revert, export and import give the same file. Copying to a machine marks the values. A project opens on a computer with no profiles and keeps its values |
| Repair | A cube with a hole, a double face, a flipped face and split corners comes out closed. The hollow box keeps 7,000 mm3. A mesh that cannot be closed is refused and unchanged |
| Outlines and pixels | Overlapping boxes are solid, a cavity is empty, a small gap is closed and reported, a copy gives the pixels of a separate model at the same place |
| Anti-aliasing | A half-covered pixel is half grey; the faintest grey, the blur and the average of 4 cuts give hand-worked values |
| Print file | Written and read back: same pixels and values, with a run longer than one code can hold. A missing exposure stops the save |
| Slicing | Same bytes with 1 and 8 workers. Stop and a change both leave the last good state. A new exposure keeps the slice |
| Comparison | Two made-up files with one known shift and one missing region |
| The whole way | One test drives the window from file to saved print file |

Not in CI, run on the owner's computer at the end: every layer of the comparison set, the 82 s run, and opening the files in UVtools and Photon Workshop. Both programs are installed there (*read*).

## 16. Where this differs from the approved design

| Approved | Now | Why |
|---|---|---|
| Encrust's slicer is copied | Open between it and PrusaSlicer's **[E]** | The owner's words of today |
| Copies need nothing new (milestone 1) | `copy_of` and a shared Place plus an own Place | Section 4: otherwise a tilt after copying would not reach the copies |
| Layer height is a print setting | It is part of the resin | Section 6 |
| Plate of 285.696 x 214.272 mm (milestone 1) | 285.5 x 214 mm from the machine | Same screen as the current slicer |
| Grey between layers from a curing formula (Encrust) | Plain average of 4 cuts, off at first | No measured curing depth |

## 17. Suggested, not included

- Slice by itself when Preview opens.
- Choose the unit when a file states none.
- Fill the plate with copies. Arrange at any angle.
- Read the current slicer's own resin profile files. The `.pp1m` route already brings the values.
- A test tile to find exposure and faintest grey.
- Keep the sliced layers inside the project file.
- Resin price in the summary.
- A two-handle layer slider that shows a range.

## 18. Open points

1. **No resin with exposure times is built in.** The first save needs a resin read from one of the owner's own files, or typed values. Recommended: keep it so; wrong exposure ruins prints.
2. **The comparison program** is a small tool of its own. The roadmap asks for the comparison, so it counts as asked for. It stays out of the released program.
3. **Only two jobs have a file from the current slicer.** The roadmap says "a test set of models". Recommended: the owner slices the three trial models once in Chitubox and saves the files. Until then the check rests on the two jobs, and the milestone report says so.
