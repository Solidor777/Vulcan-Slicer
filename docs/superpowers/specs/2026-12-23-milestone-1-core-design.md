# Milestone 1, "The core": design

**Status: approved on 2026-12-23 by the running session, under the owner's authority of the same day.** Parent: `2026-12-22-vulcan-slicer-design.md` ("the approved design"). Roadmap: `docs/PLAN.md`, milestone 1.

**[Q]** and **[A]** mark what depended on the queue and anchor trials; both have reported (`docs/research/milestone-0-results.md`). [Q]: two workers are kept for the screen, the rest run at lower priority. [A]: no label per triangle in this milestone. Labels: *measured*, *read*, *inferred*. Seamwright paths are relative to its `src/` folder at commit `503432f`; Encrust paths are relative to `crates/` at commit `47b062e`.

## 1. What this milestone delivers

You can import STL models, group them, stack steps on them, re-order and preview the steps, jump through every edit ever made, save, crash without losing work, and reopen. An outside program can run the same session with no window.

It serves the owner's requests for a non-destructive graph, workers with ordered queues, scope profiling from day 1, every operation open to MCP, scripts and tests, and usability modelled on 3D art programs.

Only two kinds of step exist here: **Import** and **Place** (move, turn, scale). The rest is the frame that later operations plug into.

## 2. What the person experiences

### 2.1 A session

1. **Open the program.** The Prepare workspace shows an empty build plate and "Drop STL files here".
2. **Drop three STL files.** Three rows appear at once in Objects with "Reading 43%". When all are read they stand side by side on the plate, 5 mm apart, selected. This is one history entry. Each model has two steps: Import, which keeps the file's own coordinates, and Place, which holds the shift onto the plate. Reverting that Move gives the file's own position back.
3. **Group two of them.** Select both, Ctrl+G, type a name. Moving the group moves both. In Objects, a model dropped onto another model also moves with it.
4. **Move, turn, scale.** Press W, E or R and drag a handle, or type numbers in the bar above the view. Five drags change one Place step and make five history entries. Esc during a drag puts everything back and leaves no entry.
5. **Stack a second step.** "Add step", Place. Turn 90 degrees about X in the first and about Z in the second. Drag one row above the other: the model turns differently at once.
6. **Preview a step.** Click the eye on step 2. The view shows the model at that point, and a blue bar says "Showing step 2 of 3. New steps go here. [Show final]". Nothing in the project changed.
7. **Jump back.** In History, click "Group". The whole project returns to that moment. Later entries turn grey but stay.
8. **Make a side branch.** Rename a model now. The grey entries fold into "4 edits on a side branch". Click any of them to go back there.
9. **Save** with Ctrl+S. The window stays usable while the file is written.
10. **Crash** after two more edits.
11. **Recover.** On the next start: "Vulcan did not close properly. 'Kit' has unsaved changes from 09:41. [Recover] [Discard]". Recover brings back both edits and the whole history. Discard moves the copy to the recycle bin.
12. **Reopen** the saved file. Steps, side branches, names, colours and the shown step are as they were.

### 2.2 Prepare workspace

```
+---------------------------------------------------------------------+
| File Edit Object Step View Help   [Prepare] [Graph]    Ctrl+K find  |
+----+--------------------------------------------+-------------------+
|Sel | Move X [ 12.00] Y [ 0.00] Z [ 0.00] mm     |OBJECTS | HISTORY  |
|Move| Showing step 2 of 3. New steps go here.    |v Kit        (o)   |
|Turn| [Show final]                               |    base     (o)   |
|Scal|                                            |    lid      (o)   |
|    |               3D VIEW                      |  knob       ( )   |
|    |         plate, grid, models,               |-------------------|
|    |            handles, axes                   |STEPS of base      |
|    |                                            |:: 1 Import  84k   |
|    |                                            |:: 2 Place  <eye>  |
|    |                                            |:: 3 Place         |
|    |                                            |[+ Add step]       |
|    |                                            |-------------------|
|    |                                            |SETTINGS: 2 Place  |
|    |                                            |Turn X [90.0] deg  |
+----+--------------------------------------------+-------------------+
| PROBLEMS (1)  ! lid, step 1: its mesh is missing        [Go to]     |
| Drag a handle. Ctrl: snap. Esc: cancel.  Saving 60% [Stop]          |
+---------------------------------------------------------------------+
```

- Panels sit beside the view, never over the model. They can be moved, tabbed and hidden, and reset.
- Each step row holds: drag grip, number, icon, name, one fact line, time of its last run, and switches for on/off, freeze and show. Unused switches appear on hover or keyboard focus. State is an icon with a word in the tooltip, never colour alone.
- **Click a row to edit that step; click its eye to preview it.** So editing step 1 can be watched on the final model.
- **A tool acts on what you see.** While step 2 is shown, a new step goes after step 2. If the shown or selected step is a Place, the handles edit it. Otherwise, and when the last step is not a Place, a new Place is added.
- A changed value is bold, with its default beside it and a revert arrow.
- Scale works along the model's own axes, so a model is never skewed. Its three numbers are linked by default. Zero is refused.
- Turn and scale use a pivot stored in the step. It starts at the model's centre and does not drift when an earlier step changes the shape. Several selected models turn about their common centre, as one history entry.

### 2.3 Graph workspace

The 3D view stays on the left, the graph is in the middle, Settings on the right. A path at the top shows the level: "Scene" or "Scene > base". Double-click a model to open its steps; Backspace goes up.

```
 Scene level                           Scene > base

       Group                                o
    [/ (##) \] Kit                       [| (#)  ] Import
         o                                  o      base.stl, 84,120 tri.
    +----+-----+                            |
    o          o           o                o
 [|(#)|]    [|(#)|]     [|(#)|]          [| (#) #] Place     <- shown: ring
  Model      Model       Model              o      turn X 90    and blue edge
  base       lid         knob               o
                                         [: (#)  ] Place     <- off: dashed
```

- As in the owner's pictures: top to bottom, small flat nodes, name beside the node, groups in their own shape, one line of facts.
- Switches are on the node: left edge on/off (visible, for objects), right edge shown. A snowflake marks a frozen step. The selected node has an outline; the shown node has a ring.
- Drag a wire from one node to another to connect. Drop a node on a wire to insert it. While dragging, allowed targets light up and refused ones say why.
- "Tidy" lays out the level without crossing names. Nodes moved by hand keep their place until the next Tidy, and Ctrl+Z undoes a Tidy.
- Nodes can be coloured. A group folds into one node at scene level. At step level, neighbouring steps can be folded under a name; the step list shows it as a heading.

### 2.4 States

| State | What the person sees |
|---|---|
| Empty | Plate, "Drop STL files here", buttons Import and Open project, recent projects. An empty group says "Drag models here" |
| Loading | Rows with real progress and Stop. The rest of the program works |
| Busy | After 0.3 s the step row shows a spinner. The last picture stays, labelled "Updating" |
| Step failed | Red mark and one plain sentence on the row and in Problems. Later rows say "waiting for step 2". The last good result stays visible. Export is refused with the same sentence and a "Go to" button |
| Import failed | "knob.stl ends too early. It may be a broken download." The other dropped files still come in |
| Refused | A blocked drop shows the reason at the pointer: "Import must stay first: it has nothing before it." A greyed command gives its reason in the tooltip, in search and to outside programs |
| Save failed | "Could not save: the disk is full. Your work is safe in the recovery copy. [Save as]" |
| Closing with changes | Save, Don't save, Cancel |

### 2.5 Default keys

All can be changed in Settings, except mouse drags in the view. Cmd replaces Ctrl on macOS.

| Key | Does | Key | Does |
|---|---|---|---|
| V / W / E / R | Select, Move, Turn, Scale | Ctrl+K | Find any command |
| Ctrl+Z / Ctrl+Y | Back / forward one edit | Ctrl+N, O, S, Shift+S | New, open, save, save as |
| Ctrl+I / Ctrl+E | Import / export STL | Ctrl+G / Ctrl+Shift+G | Group / ungroup |
| Home | Frame the selection, or all | F2, Delete | Rename, delete |
| P | Show the selected step; again: show final | B | Selected step on/off |
| Alt+Up / Alt+Down | Move the selected step | Ctrl+1 / Ctrl+2 | Prepare / Graph |
| Right-drag, middle-drag, wheel | Orbit, pan, zoom at the pointer | Left-drag on empty space | Box select |

Tab still moves the focus. A right-click without a drag opens the menu.

## 3. Data model

### 3.1 One flat store

The project is a flat list of **records**: a number that is never reused, a kind, and typed settings checked against the kind's schema. This is Seamwright's `Document` and `Object`, copied. It gives every record undo, saving, a settings panel and MCP access.

| Kind | Settings |
|---|---|
| `scene.model` | name, colour, visible, parent, offset to parent, plate, **last step** |
| `scene.group` | name, colour, visible, parent, offset to parent, plate, move, turn, scale (one number), pivot |
| `scene.plate` | name, size in mm |
| `step.*` | label, colour, on, kept result (when frozen), fold, input or inputs, type version, then the type's own settings |
| `graph.fold` | name and colour of a folded run of steps |

All kinds except folds also store a node position once a person has moved the node.

- **A step points to the step before it.** Re-ordering changes these links in one edit. A side output, such as one cutter used by three models, needs nothing new.
- **Links must not form a loop,** for parents or steps. Such a command is refused.
- **Copies** need no new kind. A copy is a second `scene.model` whose own Place step has the same input as the first model's, so all earlier steps are shared. Duplicate arrives in milestone 2, as planned.
- **Plates.** The data allows several; milestone 1 offers one. Its size starts at 285.696 x 214.272 x 300 mm, the owner's printer (height from a third-party source in `history-and-ux.md`). Milestone 2 takes it from the machine profile.
- **What a parent passes on:** move and turn, and for a group also its scale. A scaled model does not resize models attached to it. The offset is recorded when the link is made, so linking never moves anything.
- **Deleting** a group deletes what is in it. Ungroup keeps the contents in place. Deleting a model that others move with frees them, in place.

**Units:** a number setting carries its unit in the schema (mm, radians, plain factor). Angles show as degrees. Each later unit is one new line.

### 3.2 What travels between steps

```rust
pub struct Bodies { pub bodies: Vec<Body>, pub frame: DAffine3 } // frame: imported coordinates -> plate, mm
pub struct Body {
    pub mesh: Arc<Mesh>,
    pub placement: DAffine3,  // mesh coordinates -> plate, mm
    pub role: BodyRole,  // only Part here; each later operation adds its role
}
pub struct Mesh { pub vertices: Vec<Vec3>, pub faces: Vec<[u32; 3]> }  // [A]
```

- **Placing never rewrites a mesh.** A Place step changes only the matrix, so a drag costs microseconds at any mesh size (*inferred*). The mesh is baked only on export or when an operation needs it. Rejected: rewriting corners at each Place step, which is slow and piles up rounding errors.
- All values are in plate space; the parent's placement enters at the first step. So a support step sees the model as it really stands, also inside a tilted group.
- Meshes use 32-bit numbers and stay in their own coordinates. Matrices use 64-bit numbers.

### 3.3 What anchors will need **[A]**

Anchors are built in milestone 3. `frame` lets an anchor stored in imported coordinates follow every Place step. If the trial shows that anchors must look only at the original surface, `Mesh` gains `origin: Vec<u32>`, one label per triangle, and the mesh file one more section. Nothing else changes.

### 3.4 The step trait

```rust
pub trait StepType: Send + Sync {
    fn schema(&self) -> &KindSchema;  // id, name, settings with unit, range, default, help text
    fn version(&self) -> u32;  // raised when the same settings would give another result
    fn inputs(&self) -> &[InputDef];  // name, data type, needed or optional
    fn work(&self) -> Work<'_>;
}
pub enum Work<'a> {
    Placement(&'a dyn PlacementStep),  // settings + frame in -> matrix; runs at once, never stored
    Shape(&'a dyn ShapeStep),  // runs on the workers; its result is stored
}
pub trait ShapeStep: Send + Sync {
    fn reads(&self) -> PlacementUse;  // Nothing | TurnScaleHeight | Everything
    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError>;
}
```

`StepCall` holds the settings, the inputs, the mesh store, and a `TaskContext` (progress, cancel, parallel loops). `StepOutput` holds the `Bodies`, the fact line and any warnings.

**`reads` cannot lie.** The evaluator removes what a step does not declare before calling it, and puts it back afterwards. A support step declares `TurnScaleHeight`; it is handed the model with its sideways position removed, so moving sideways cannot change its result or its key.

**Example: Repair in milestone 2.** One new file in `vulcan-ops`:

```rust
impl StepType for Repair {
    // schema: "step.repair", join distance in mm, fill holes on or off
    // version: 1.  inputs: one Bodies.  work: Work::Shape(self)
}
impl ShapeStep for Repair {
    fn reads(&self) -> PlacementUse { PlacementUse::Nothing }
    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> { /* the copied repair code */ }
}
```

plus one line in `vulcan_ops::register`. That gives it a row in "Add step", a settings panel, search, MCP, undo, saving, stored results, progress, cancel, a profiler scope and both graph views. Only a special on-screen tool needs code in `vulcan-ui`. A test registers such a mesh-changing step from outside the core to prove this.

## 4. Evaluation

**Key.** A stored result's key is a BLAKE3 hash of: step type, type version, settings, the keys of its inputs, and the parts of the placement it declared. The Import key uses the hash of the mesh.

**What runs, and when.** After each edit the evaluator works out placements and keys for every visible model, at its shown step or its end. Stored results are used at once. Missing ones become live-preview tasks, each starting when its inputs are ready. Steps after the shown one then run in the background queue, so a later error is not hidden.

| Situation | What happens |
|---|---|
| Changed setting | That step and later ones get new keys. Earlier results are reused |
| Re-ordered | The unchanged start of the chain is reused |
| Off | The step passes its input on. Its key is its input's key. Import cannot be off; hide the model instead |
| Frozen | The step keeps the result it had, whatever happens before it. If earlier steps have changed since, its row says so. The result is saved in the project, relative to the parent, so a frozen model still follows its group |
| Shown | Picks what the view draws. It is saved with the project but is not an edit, so previewing never adds a history entry |
| Overtaken | A newer edit cancels tasks no longer wanted. A late result is stored under its own key, so it is never drawn as the current one |
| Failed | The error is kept under the key, so it is not retried until something changes. Later steps wait. The last good result stays on screen |
| Crash inside a step | The worker survives. The step shows "This step stopped unexpectedly" and the details go to the log |

**Memory.** Results stay in memory up to a limit: a quarter of the computer's memory by default, changeable. Shared meshes count once. The least recently used go first; anything on screen is never dropped. A dropped result is written to the project's working folder (section 6) and read back when wanted. Graphics buffers go with their result.

**After a program update.** Each step saves its type version. The "newer version available" choice arrives with the first automatic step in milestone 3; it uses the same saved-result path as frozen steps.

## 5. Edit history

- **An entry holds** a number, the entry before it, the time, a label ("Move base"), and the changes: records added, removed, or one setting from old to new. Meshes appear only as a hash.
- **History is a tree.** Seamwright keeps an undo and a redo list and drops redo on a new edit. Ours are entries that know their parent; a new edit after a jump starts a branch.
- **Jumping** walks back to the shared ancestor and forward to the target. No step runs unless its result is not stored.
- **Forward (Ctrl+Y)** follows the branch used last.
- **A drag is one entry.** Changes made under one gesture merge; cancelling removes them. The same holds for dragging a number field.
- **Everything saved in the project is an edit,** except the camera, the selection, the shown step and which folds are open.
- **Growth.** There is no limit on entries (Seamwright stops at 256). At a few hundred bytes each, 10,000 edits are about 3 MB before compression (*inferred*). The real cost is the meshes of deleted models, which must stay so that a jump back works. "Clear history" says how much space it frees, asks first, and is the only way entries are ever removed.

## 6. Project file, autosave, recovery

**The file** ends in `.vulcan` and is a ZIP:

| Entry | Holds |
|---|---|
| `manifest.json` | format name, version, oldest version that can read it, program version |
| `graph.json`, `history.json`, `view.json` | records; entries; camera, shown steps, open folds |
| `meshes/<hash>.mesh` | corners and triangles, zstd-compressed, in tagged sections **[A]** |

**The working folder.** Opening a project copies its meshes into a folder for this run, in the user's application data. The original file is then only touched when saving, so a removed USB stick cannot hurt an open project. Meshes are stored by hash and written once. Imported meshes, kept results and results dropped from memory all live there.

**Autosave** writes only the three small JSON files to the working folder, at most 2 s after an edit, on a worker. A crash loses at most about 2 s. Seamwright rewrites the whole project every 120 s; that would copy every mesh each time.

**Save** takes a snapshot, writes a new file beside the old one on a background worker, then swaps them. Mesh entries are already compressed and are copied as they are. A failed save leaves the old file whole.

**Recovery** uses Seamwright's rule: each run locks its own folder. A folder that nobody holds and that is not marked closed belongs to a crash, so a second running copy is never mistaken for one. A normal close removes the folder.

**Other versions and damaged files**

| File | Result |
|---|---|
| Newer, still readable | Opens. Step types this program does not know show as "Unknown step", keep their settings when saved, and block export of that model |
| Newer, not readable | "This project needs a newer Vulcan." Nothing is opened or changed |
| A mesh is missing or damaged | The project opens. That Import step fails with a "Choose file" button. Everything else works |
| `graph.json` damaged | Refused, naming the part that cannot be read |
| `history.json` damaged | Opens with an empty history and says so |

**One project per window.** Seamwright's several open documents are cut, since nobody asked for them. Two copies of the program can run at once.

## 7. Commands, jobs and outside access

### 7.1 One path

A command has an id, a name, typed settings, an "available, or why not" test, a default key and a body. Buttons, menus, keys, search, MCP and tests all call `Engine::run`. `Engine` (in `vulcan-cmd`) owns the project, the evaluator and the jobs. The window calls `Engine::pump` once per frame; without a window, a plain loop does. In Seamwright the window crate does this; moving it down is the main change there.

**Quick commands** finish at once. **Job commands** have two parts: work on a worker, with no access to the project; then a short finish on the owning thread, which makes one history entry. They return a job number. A job has progress, cancel and a result. A cancelled job changes nothing.

### 7.2 Commands in this milestone

| Area | Commands (jobs marked *) |
|---|---|
| File | `file.new`, `open`*, `save`*, `save_as`*, `import_stl`*, `export_stl`* |
| Edit | `edit.undo`, `redo`; `history.jump`, `clear`; `select.set`, `all`, `none` |
| Object | `object.rename`, `delete`, `group`, `ungroup`, `set_parent`, `set_visible`, `set_colour`, `move`, `turn`, `scale` |
| Step | `step.add`, `remove`, `move`, `set`, `set_on`, `freeze`, `unfreeze`, `show`, `rename`, `set_colour`, `replace_file`* |
| Graph | `graph.connect`, `move_nodes`, `tidy`, `fold`, `unfold` |
| Window only | `view.frame`, `view.side`, `view.projection`, `workspace.show`, `layout.reset`, `app.find`, `app.settings` |

- **Export** writes the selected models, or all visible ones, or one model at a named step, into one binary STL. It can start from any step row.
- **Export is a command, not a step.** The roadmap lists it among the "first steps", but a step that writes files would overwrite them on each re-run.
- **Replace file** swaps the STL inside an Import step and keeps every later step.

### 7.3 MCP and scripts

Seamwright's 12 functions carry over (commands, tools, project, selection, controls, mouse, keys, find a point, picture, wait). New: `list_jobs`, `cancel_job`, `read_history`, and `read_result` (size, triangle count, facts, time and errors of a step). `wait` gains "job finished" and "all steps up to date". With no window, the functions that need one answer "No window is open".

- **Off by default.** Settings has one switch, "Let programs on this computer control Vulcan". The first time it is turned on it makes a random 32-byte key, shown with Copy and New key buttons. The status bar shows a connected program.
- The server listens on this computer only (127.0.0.1), on the first free port from 47640 to 47649. Seamwright uses 47630 to 47639, so both can run. Requests without the key, or from a web page, are refused.
- **No window:** `vulcan serve [project]` starts the same engine. Typing it is the consent for that run. It prints the address and which file holds the key, never the key itself.
- Scripts in any language use this same door. A script language inside the program is milestone 10.

## 8. Workers and profiler

### 8.1 Workers **[Q]**

`vulcan-task` is one pool with one thread fewer than the processor offers, at least one. A free worker takes from the first queue that has work.

| Queue | Work in this milestone |
|---|---|
| Render | Building the pieces of a mesh that go to the graphics card |
| Interface | Facts shown in panels: size, triangle counts, graph layout |
| Live preview | Steps for what is on screen; reading imported files |
| Background | Later steps, saving, autosave, writing dropped results |

The slicing queue joins between the last two in milestone 2, with the slicer.

- Long work is cut into pieces of a few milliseconds. Two workers are kept for the render and interface queues (one on small processors), and the others run at a lower operating-system priority. In the queue trial this cut missed frames from about one in eight to one in two hundred while slicing.
- **Parallel loops** split a list into fixed chunks, each writing its own slot. The caller works on its own chunks while it waits, so a loop inside a task cannot lock up the pool. Chunk borders never depend on the worker count, so results do not either.
- Cancel is checked between pieces.
- The main thread keeps window events, the egui pass, the final draw and all project edits. The MCP server has its own small thread.
- Rayon is not used; copied loops move to this pool.

### 8.2 Profiler

- `scope!(GEOM, "weld")` times a block. Scopes nest, and work inside worker tasks. Every task and every shape step gets one automatically.
- Step times use a plain clock and are in every build.
- Detailed scopes exist only in builds with the `profile` feature. The Profiler panel is part of those builds: frames, workers, queue lengths and waits, the slowest scopes, and "Save profile". The file opens in the copied viewer page. A normal build would have nothing to show there.

## 9. 3D view

- Drawn into its own picture with 4x edge smoothing and shown in the panel. It is redrawn only when the scene, camera or size changes, so hovering over a button does not redraw 11.7 million triangles (the largest sample job, *measured*).
- Meshes go to the graphics card as shared corners plus triangle numbers, in blocks of 65,536 triangles. Blocks outside the view are skipped. Flat shading is worked out on the card, so no normals are stored. At 11.7 million triangles this is about 210 MB (*inferred*). **[Q]**
- **Picking:** a second hidden picture holds the object number and depth of each pixel. It gives click, hover, box select and orbit about the point under the pointer, at any mesh size, without a search tree. Encrust's tree (`bvh.rs`) comes when an operation needs exact surface hits.
- Handles have one drag threshold, keep the grab offset, and show live numbers. Ctrl snaps to 1 mm, 15 degrees or 10%.

## 10. Crates

| Crate | Exposes | May use |
|---|---|---|
| `vulcan-prof` | scopes, sessions | nothing |
| `vulcan-task` | `Pool`, `Queue`, `TaskContext`, parallel loops | prof |
| `vulcan-geom` | `Mesh`, 3D box, corner joining, mesh facts | task |
| `vulcan-io` | STL reading and writing, the `.mesh` format | geom, task |
| `vulcan-graph` | records, schema, step trait, evaluator, results, history, project file | io, geom, task |
| `vulcan-ops` | Import, Place, `register` | graph, geom |
| `vulcan-cmd` | commands, jobs, `Engine`, control requests, recovery | ops, graph, io, geom, task |
| `vulcan-mcp` | the MCP server | cmd |
| `vulcan-render` | camera, 3D drawing, picking, handles | geom, task |
| `vulcan-ui` | window, panels, simulated input | cmd, render, graph, geom, task |
| `vulcan` | the program, with or without a window | ui, mcp, cmd |

Every crate may use `vulcan-prof`. Only `vulcan-ui` and `vulcan` may use egui. The other approved crates are created when they have content.

## 11. What is copied

Copied files keep their licence line and get a `docs/PROVENANCE.md` row; "seamwright" names change. *Read:* a search of the files marked "as is" found no clothing, simulation or 2D-pattern code.

### 11.1 From Seamwright

| Files | Change |
|---|---|
| `seamwright-prof/src` (all), viewer page in `tools/profile-viewer` | Names. Add reading a running session for the panel. Drop the rule against scopes inside tasks |
| `seamwright-doc/src`: `catalog`, `document`, `editor`, `message`, `name`, `object` | As is |
| same: `schema`, `value` | Cut 2D point, byte blob and N/m. Add mesh reference |
| same: `history`, `native/history_json` | Two lists become a tree; add time; no limit |
| same: `native/container`, `manifest`, `mod`, `sections`, `values`, `file` | Cut cloth and pattern checks. Meshes stream to disk; Seamwright holds the whole file in memory |
| same: `view/mod`, `native/view_json` | Camera types only, plus shown steps and open folds |
| `seamwright-cmd/src`: `delete`, `ids`, `keymap`, `keys`, `panel`, `retire`, `selection` | As is |
| same: `command`, `registry`, `session` | Add job commands; one project; clipboard, 2D tools and document formats out |
| same: `control/mod`, `control/json`, `control/server` | Cloth and pattern places out; jobs, history and results in |
| same: `recovery` | Folder rule kept; contents as in section 6 |
| `seamwright-mcp/src/serve.rs` | Names, ports |
| `seamwright-render/src`: `gpu_timer`, `view3d/camera`, `navigate`, `screen`, `gizmo` | Take a 3D box in place of its `Solid` shape |
| same: `view3d/gpu` | Grid, handle and camera drawing kept; mesh drawing rewritten as in section 9 |
| `seamwright-ui/src`: every top-level file not named in the next row or under "Not taken" | Mostly names. In `dock`, a new panel must not reset saved layouts (a known fault there). `units` keeps mm, degrees and percent |
| same: `app`, `builtin_tree`, `lib`, `menu_skeleton`, `prefs`, `prefs/json`, `sections`, `shell_mod`, `shell_ui_mod`, `status`, `strings` | Cut simulation, canvas and pattern parts. `strings` keeps one English table |
| same: `control/*` | Input, picture and control list kept. Command, read and wait handling moves to `vulcan-cmd`. `find` rewritten for world points and graph nodes |
| same: `fixtures` (test window) | Clothing set-up out |
| `seamwright/src`: `main`, `dialogs`, `logging` | Add `serve` and the icon |

Not taken: patterns, cloth, simulation, scene commands, the 2D canvas, `tool.rs` (2D drawing), `format.rs`, the render thread (the pool does its work), and `pick.rs`, which tests every triangle. From the window crate: `canvas/`, `view3d/`, `clipboard`, `document_area`, `object_list`, `scene_ui_mod`, `unit_overrides`, `view_mod`.

### 11.2 From Encrust

| Files | Change |
|---|---|
| `core-geometry/src/mesh.rs` | Its box type comes from a physics library (parry3d); ours is a small own type |
| `core-geometry/src/weld.rs`: only the exact-match part | Rayon's sort becomes: divide by position key into buckets, sort each as a piece |
| `core-mesh-io/src/stl.rs`, `export/stl.rs`, `error.rs` | Add progress and cancel; header text |

**Import joins only corners that are exactly equal.** That changes no shape. Joining nearly equal corners is Repair's job in milestone 2. Triangles with two equal corners hold no surface; they are left out and counted in the fact line.

### 11.3 New

The pool and its loops; the step trait, evaluator and result store; history branches; the `.mesh` format and working folder; jobs and `Engine`; the Objects, Steps, History, Problems, Tasks, Graph and Profiler panels; mesh drawing and pixel picking.

The graph is drawn with egui's own painter; the ready-made `egui-snarl` 0.13.0 needs egui 0.37 (*read*).

## 12. Libraries

Versions and licences *read* from crates.io on 2026-12-23.

| Library | Version | Licence | Why |
|---|---|---|---|
| eframe, egui; egui_tiles | 0.38.1; 0.19.0 | MIT or Apache-2.0 | Window, docking. Seamwright is on 0.37; the copy moves up at once |
| egui_inspection; egui_kittest (tests) | 0.38.1 | MIT or Apache-2.0 | Simulated input; window tests |
| wgpu | 30.0.2 | MIT or Apache-2.0 | eframe 0.38 needs 30, not 31 |
| glam | 0.34 | MIT or Apache-2.0 | Vectors; both sources use it |
| stl_io | 0.11.1 | MIT | STL reading, binary and text |
| blake3 | 1.8.9 | CC0-1.0 or Apache-2.0 | Result keys and mesh hashes |
| zip; zstd | 9.10; 0.14 | MIT; BSD-3-Clause | Project file; mesh compression. zstd needs a C compiler to build |
| rmcp, with tokio and hyper | 3.17; 1 | Apache-2.0; MIT | MCP server, as in Seamwright |
| rfd; trash | 0.18; 5.4 | MIT | File dialogs; recycle bin |
| sysinfo | 0.40 | MIT | Memory size for the result limit |
| winresource (Windows build) | 0.1.34 | MIT | Program icon |

Carried over with the copied code: serde, serde_json, thiserror, tracing, base64, getrandom, http-body-util, hyper-util. Rust is pinned to 1.99.0, the version the Encrust files are built with.

## 13. Checks

Copied from Seamwright's `scripts/`, with entries in `scripts/gates.toml` and CI jobs on all three systems:

| Tier | Checks |
|---|---|
| Commit | formatting; crate directions; test bodies in sibling files; module docs; debug code; test helpers in public code |
| Push | clippy with no warnings; docs on every public item; documentation build; all tests; release build; program size; no profiler names in the release build; clippy and tests with `profile` on |
| CI only | timing tests |

Not taken: worked examples for every public item and docs on every private item. The owner asked for lean tests.

## 14. Tests

One proof per behaviour. During the work, only the changed crate's tests run.

| Behaviour | Proof |
|---|---|
| The whole session | Through a real MCP client against `vulcan serve`: import, group, add, re-order, preview, jump, branch, save, reopen, export. The exported corners are as expected |
| The same in the window | The same session with simulated mouse and keys gives an equal project |
| Re-use of results | Count runs: change step 3 of 5, only 3 to 5 run; jump back, nothing runs; move sideways, a `TurnScaleHeight` step does not run |
| Off, frozen, failed, overtaken | One evaluator test each |
| New operation needs no core change | The mesh-changing test step of section 3.4 |
| History | After random edits and jumps, a jump to each entry gives the project of that time |
| Crash | Kill a running `vulcan serve` after an edit; the next start recovers it |
| File | Round trip with side branches and a frozen step; newer version; missing mesh; unknown step kept |
| Same result on any worker count | Loops and corner joining with 1, 2 and 7 workers, byte for byte |
| Queue order | Render work starts before waiting background work **[Q]** |
| Likely STL trouble | Text file; binary file starting with "solid"; cut-short file; empty file |
| Drawing and picking | One offscreen picture of a cube, and the object found at three pixels |
| MCP access | No key, wrong key and a web page are refused; off by default |

**How the window is tested.** Mostly in `egui_kittest`: the real window code without a screen, on all three systems. Offscreen tests missed faults of the real window in Seamwright (*read* in its notes). So the milestone ends with one run of the real program, driven through MCP, with pictures for the owner.

## 15. Departures and open points

**Departures from the approved text:** export is a command, not a step (7.2); the Profiler panel is only in profiling builds (8.2); the slicing queue is added with the slicer (8.1); the Support and Preview workspaces appear when they have content.

**Copies, settled here:** copies share supports but have their own placement, and a copy tilted differently would need different supports. So a copy's own placement is limited to position on the plate and turning about the vertical. Tilt and scale stay in the shared steps, and "Make separate" splits off a copy that needs its own.

**Filament per body** joins `Body` in milestone 8, with the code that uses it.

## 16. Suggested, not included

- Unit choice on import, for files made in inches or metres.
- "Show as ghost": see an earlier step through the current one.
- Named versions of a project.
- Copy and paste of steps between models.
