# Milestone 4, "Changing the shape": design

**Status: approved on 2026-12-25 by the session that runs the milestone, under the owner's standing instructions (section 9 answers their questions; section 10 lists what was decided for them).** Parent: `2026-12-22-vulcan-slicer-design.md` ("the approved design"), sections 4 and 5. Roadmap: `docs/PLAN.md`, milestone 4. It builds on the code in `src/` as milestone 3 leaves it.

Labels: *measured*, *read* (in code or a document), *inferred*. Encrust paths are inside its `crates/` at commit `47b062e`.

## 1. What this milestone delivers

You can change a model before you print it: hollow it, fill the hollow with a pattern, drill holes so the resin runs out, cut one model with another so that they fit together, fix one model to another at a point, split a model in two, give it a rough skin, paint where something applies, and mend a badly broken file. Every one of these is a step that you can edit, switch off or move later.

It serves these requests of the owner: "Hollowing models", "Adding drain holes to models", "creating infill", "Boolean operations with optional tolerance ranges", explained as "we can set an amount of clearance of extra space so that one object can fit inside the other", "Attaching models to each other at specific points", "Model repair", the cut tool (yes), and "skin options as well, for both FDM and SLA", meaning "Fuzzy skin, etc. Orca slicer supports these".

**Comes later, as the roadmap says:** skins on FDM walls (milestone 6), skin modes that change the flow (7), filaments on painted areas (8), infill as FDM lines (6).

## 2. What the person experiences

### 2.1 A session

1. **Hollow.** Select a model, press **[Hollow]**. The model is worked on in the background; then the cross-section shows a cavity with a 2 mm wall. Settings: wall, pattern inside, size and amount of the pattern.
2. **It warns.** Problems says "Resin stays inside: 4.2 ml has no way out" with **[Go to]** and **[Add a hole]**.
3. **Drill.** The Drain hole tool shows a hole under the pointer. Click. It goes through the wall into the cavity. Choose its size, round or 3 to 12 sides, and whether to make a plug. The warning goes when the resin can run out.
4. **Make a part fit.** Put a peg into a block. Select the block, choose **Subtract**, click the peg, set the clearance to 0.2 mm. The hole is 0.2 mm larger than the peg on every side. The peg turns into a tool: it stays in the scene, faint, and is not printed. Tick **Print it too** and a copy that follows its shape stands beside the block.
5. **Attach.** Choose Attach, click a point on the model that shall move, then a point on the other one. It jumps there, face to face. Turn it and set a distance. Move the parent and it comes along.
6. **Cut.** The Cut tool shows a plane with handles. Drag and turn it, choose which half to keep or both. Both halves become models. Move the plane later and both change.
7. **Skin.** Add a skin, choose the pattern and how deep. Look at the layers in Preview: they show exactly what will be printed. Or paint: choose "Painted area", take the brush and paint where the skin goes.
8. **Mend.** If Repair cannot close a file, it offers **[Rebuild]** and says how much detail that costs.
9. **Change your mind.** Click any of these steps in the list, change a number, drag it to another place or switch it off.

### 2.2 The tools

New buttons in Prepare's tool bar: **Cut**, **Attach**, **Drain hole**, **Paint**. New entries in the Object menu and the "Add step" list: **Hollow**, **Join**, **Subtract**, **Intersect**, **Skin**. A tool's settings stand in the bar over the view, as those of the support tools do.

| Tool | Pointer over the model | Click | After that |
|---|---|---|---|
| Cut | the plane with an arrow and two turn rings; the cut face is shown filled | on a flat face: puts the plane there | [Cut] makes the step; the plane stays editable when the step is selected |
| Attach | a mark on the surface | first the model that moves, then the place it goes to; before the second click it is shown there faintly | turn, distance, [Detach] |
| Drain hole | the hole, faint, as deep as the wall | adds it | click a hole to select it, drag it over the surface, Delete |
| Paint | a ring on the surface | paints; with Shift it erases | brush size, Fill up to an angle, Clear |

What the pointer shows is exactly what the click makes, as with supports.

### 2.3 States

| State | What is shown |
|---|---|
| Model too thin to hollow anywhere | "Nothing was hollowed: no part is thicker than two walls." |
| Cavity made coarser to fit in memory | The step says "Wall measured in steps of 0.4 mm" |
| A hole finds no cavity behind it | "Hole 2 meets no cavity." with [Go to] and [Remove] |
| A place on the surface is gone | held, moved, lost, with [Re-place], [Confirm] and [Remove], as for supports |
| The cutter was deleted | The Boolean step is marked "The model it cuts with is gone." The last good result stays visible; slicing waits |
| The boolean leaves nothing | "Nothing is left of the model." |
| A model cannot be cut because it is broken | The reason, with [Repair] |

## 3. What the graph gains

### 3.1 Bodies

Two more roles: **cavity** and **infill**. A cavity is a closed shell that faces inwards. Adding up windings, as slicing already does, takes it away from the part (*read*). An infill body lies inside the cavity and adds material again.

- Slicing, checks, volume and export take all roles. Supports are placed on the part's outside only: a support inside a closed cavity could never be removed.
- A step that joins a cavity to the outside (a drain hole, a cut through it) gives one closed shell, and that is part, not cavity. One rule decides after every such step: **a closed inward shell inside the part is a cavity; everything else is part.**
- Supports, Edit supports and Repair pass on roles they do not work on. Today the first two drop them (*read*).

**Spare pieces.** A step may give pieces that are not the model any more: the other half of a cut, the plugs of the holes. They travel beside the bodies and only one small step takes them: **Other piece**, the first step of the new model after the shared ones. So both halves of a cut share the Cut step itself, and one plane moves both. The graph, the project file and copies need no second kind of output.

### 3.2 Where a face came from

The approved design (4.6) asks that a support tip never settles on a face that a later step made. A mesh gets one more number per face: the step that made it, or 0 for the imported surface. A spot keeps the number of the surface it was put on, and is looked for only there. So a tip next to a new hole stays on the outside or is lost, and never slides onto the hole's wall; a tip that you put on the hole's wall is found there again.

Every step that changes a mesh passes the numbers on. The mesh's key covers them.

### 3.3 A step that reads another model

A second input names a **model**, not a step: "the model as it now stands". The evaluator can already read a step of another model and knows when to work again (*read*); naming the model means that a step added to the cutter later counts too.

- **Place.** The cutter is taken where it stands on the plate relative to this model, both at the end of their steps. A step in the middle of the list would otherwise see its own model before its last Place and cut in the wrong spot (*inferred*, to be tested first).
- Copies of the model share the result. The cutter is seen from the first model that holds the step.
- **A hole changes only when the person moves or changes the cutter, or changes the Boolean step.** Moving, turning, laying, attaching or arranging the part takes its cutter along; deleting or separating the first model leaves the holes of the others as they are. A scale of the part moves the place of the hole with it and leaves the hole's size in millimetres, so a clearance stays what it was. A model that is made separate gets a cutter of its own, a linked copy; a copy of a part together with its cutter shares the one cutter. Where a cutter that goes along also cuts another part, that part is named.
- A model that reads itself through others is refused, as loops are today.
- Deleting a cutter is allowed and marks the step. Undo brings both back.

### 3.4 Order

Hollow, holes, booleans, cuts, repair and skin go before the supports. Dragging one behind them is refused with that sentence. Lengths in these steps are millimetres on the plate: a scale further down the list is taken into account, as Supports does.

## 4. The steps

### 4.1 Hollow

| Setting | Start | Range |
|---|---|---|
| Wall | 2.0 mm | 0.3 to 20 mm |
| Pattern inside | None | None, Honeycomb, Grid, Struts |
| Cell size | 8 mm | 3 to 50 mm |
| Amount | 25 % | 5 to 90 % |

Copied from Encrust's `core-volume` (*read*): the distance to the surface in 3D on a sparse grid, and the cavity drawn from that. The model's own surface is not touched. The wall is never thinner than asked and on average about 0.1 mm thicker at 2 mm (*read*). Hollow spaces under 14 mm³ stay solid.

Two changes. The openings in the pattern's walls start at the floor of each cell: Encrust's lie up to 3.2 mm higher and hold resin back (*computed*). The pattern is one closed shell where it is exported or used in a boolean.

**Not included:** gyroid and the many FDM patterns. They come with the FDM infill in milestone 6, whose library then also serves cavities.

### 4.2 Drain holes

A list of holes; each has a place on the surface, a width (3 mm), sides (round, or 3 to 12), and a plug on or off. A hole goes straight in from the surface through the wall into the first cavity it meets. It cuts part, cavity and pattern together. Plugs have a gap of 0.15 mm on each side (*read* in Encrust, untested in print), keep the model's own surface on the outside, and become one model of their own beside the part.

**Trapped resin.** A new check on the drawn layers, copied from Encrust (*read*): empty space that is closed off below and above. It runs for each model that has a cavity or supports, and names every pocket of 5 mm³ or more, with its volume. Suction cups are then also found on hollow models without supports.

### 4.3 Boolean

Join, subtract or intersect with another model. **Clearance** (0 to 5 mm, start 0) belongs to Subtract: the cutter is first made larger by that amount.

- Larger means the true distance: every point of the hole's surface is at least that far from the cutter, and at most a few hundredths of a millimetre further (section 7). Outside corners of the cutter become slightly round in the hole, so the gap is the same in every direction. Shifting layer outlines instead would give no gap at floors and ceilings.
- Join and Intersect turn the other model into a tool too, since it is now part of this one.
- The engine is Manifold. A mesh goes in as it is; if it is refused, a repaired copy is tried; if that is refused, the step says why and offers Rebuild. Two kinds of input would give a wrong result without an error (*measured*): a mesh that is inside out, and shells that overlap. The step looks for both first and deals with them (section 7).

*The crate, how the cutter is made larger, and its limits: section 7.*

### 4.4 Cut

A plane, kept in the model's own coordinates, and "keep: this side, other side, both". The method is Encrust's (*read*): only the triangles that the plane crosses are split, the opening is closed, and hollow models get a ring. All other faces stay as they are, so supports and paint keep their places. With "both", the second half becomes a model with the steps *(shared ones)*, Other piece, Place, and is put beside the first. **[Lay on the cut]** turns a half onto its cut face.

### 4.5 Attach

Not a step but a property of the model, beside its parent: the place on this model, the place on the parent, a turn about the axis and a distance. The two surfaces face each other. The approved design puts it at scene level (4.1).

- The model follows when the parent moves, turns or scales, and when either shape changes: places are kept in imported coordinates and found again. "Moved" and "lost" show in Problems.
- If the parent stands on supports, the attached model rises with it. Today it would not (*inferred*).
- Attached models are still two models, each with its own supports, which do not avoid the other. To support them as one, **Join** them; the Attach bar says so.

### 4.6 Skin

| Setting | Start (OrcaSlicer's) | Applies to |
|---|---|---|
| Pattern | Classic | Classic, Perlin, Billow, Ridged, Cells, Ripple |
| Where | Outside and holes | Outside, Holes, Both, Painted area |
| Depth | 0.2 mm, inwards and outwards | all |
| Point distance | 0.3 mm | Classic |
| Feature size | 1.0 mm | Perlin, Billow, Ridged, Cells |
| Detail, roughness | 4, 0.5 | Perlin, Billow; Ridged takes detail only |
| Wavelength, shift, every | 2 mm, 50 %, 0.2 mm of height | Ripple |
| First layer | off | all |
| Seed | saved; [New seed] | all but Ripple |

**One function gives how far a point of the surface is pushed sideways,** from its place in the model, the direction its face looks and the seed. Slicing asks it for every point of every outline; the checks and the support rules use the same outlines; export and the 3D view ask it for a refined copy of the mesh. So all of them show the same skin. The mesh itself does not change, as the approved design says.

Where we differ from OrcaSlicer, and why:

- **Same place, same texture.** OrcaSlicer draws random numbers afresh for every slice and thread (*read*). Ours come from the seed and the place, so a project always looks the same and neighbouring layers agree. At 0.05 mm layers, independent noise would be fine stripes (*inferred*).
- **Corners stay.** OrcaSlicer drops the outline's own corners (*read*); we keep them.
- **Ripple in millimetres.** OrcaSlicer counts waves per loop and layers. At 0.05 mm layers its starting values would turn the wave over every 0.05 mm (*read*). Ours sets the length of a wave and the height after which it shifts, so it looks the same at any layer height. The phase comes from the direction round the model's upright axis, so waves do not crawl from layer to layer.
- **The patterns look alike, not number for number.** Matching the noise library's exact values has no use to a person.
- The inside of a cavity gets no skin. Round the contact of a support the skin fades out, so tips hold.

### 4.7 Painted areas

An area is a list of strokes: places on the surface, a brush size, paint or erase; and fills: one place and an angle. It is worked out again on each run, so it survives changes of the mesh, and each stroke is held, moved or lost like any other place. A stroke covers what faces the brush, not the far side of a thin wall.

It is a new kind of setting that any step can hold. In this milestone: Skin, and a new "where" of the support rules, **painted area**, as the approved design lists. Filaments use it in milestone 8.

### 4.8 Repair

Repair stays as it is: it keeps hollow interiors and refuses what it cannot close. New: **Rebuild**, a choice on the step and a button on the refusal. It draws the whole surface anew from what is inside and outside, at a fineness you set (0.1 mm to start). Shells that overlap or cross become one. Hollow interiors stay if they face inwards and are wider than twice the fineness. Sharp edges become round, by about twice the fineness (*measured*: 0.15 to 0.42 mm at 0.2 mm); the step says by how far the new surface departs at most.

## 5. In the program

- **New crate `vulcan-shape`**: distance grids, hollowing, patterns, holes, plane cut, booleans, making larger, rebuild. It depends on `vulcan-geom` and `vulcan-task`. One reason for its own crate: the C++ or large library behind booleans stays out of everything that does not need it.
- **Skin and painted areas** stand in `vulcan-geom`, below slicing, supports and the view, which all use them.
- **Places on the surface**: held, moved and lost live in `vulcan-support` today. They move to `vulcan-geom`, and supports, holes, strokes and attach points share them.
- Long steps show progress and can be cancelled. All of it is open as commands, to scripts and MCP.

**Goals, to be measured on the owner's computer:** hollow models A and B in 3 s and model C (2.3 million triangles) in 10 s; a subtract on model C in 3 s; a cut in 1 s; the hole under the pointer follows at 16 ms; a skin adds less than half to the time of slicing.

## 6. Tests

| What | Shown by |
|---|---|
| Wall | A hollow cube and ball: distance from cavity to surface is 2.0 to 2.2 mm |
| Drained | A hollow box is listed as trapped with its volume; with one hole at the bottom it is not |
| Clearance | For a clearance of 0.2 mm, sampled points of the hole lie 0.20 to 0.23 mm from the cutter, at corners, slopes, floor and ceiling; once by each of the two ways of section 7 |
| Fit | The peg placed in its hole touches the block nowhere |
| Cutter moves, changes, is deleted | The result follows, or the step is marked |
| Cut | Both halves closed; volumes add up to the whole; a hollow model gives rings; the plane through a corner, an edge and a face |
| Attach | The child follows a moved, turned and scaled parent, and a supported one |
| Skin | The outline of a layer and the refined mesh cut at that height agree; the same bytes with 1 and 8 workers |
| Paint | A painted patch stays after a repair and a hole; the back of a thin wall is not painted |
| Places | A tip beside a new hole stays outside or is lost; it never lands on the hole's wall |
| Overlapping shells | Two overlapping closed boxes in one mesh, minus a peg: the volume is that of the true solid |
| Rebuild | A hollow box with crossing shells is closed and still hollow |

**Done when** (roadmap): a hollow part has no undrained cavity, a boolean hole measures the chosen clearance on every side, an attached model follows its parent, both halves of a cut are closed solids, and a skin looks the same in the preview and the layer images. Shown in the real window, over MCP, on models A, B and C.

## 7. The library for booleans

**`manifold-csg`, pinned to an exact version, without its parallel feature.** It wraps the upstream C++ library Manifold 4.0.0 (Apache-2.0). The other candidate, the Rust port `manifold-rust`, joined the separated parts of an overlapping mesh to a wrong volume without an error (7490.67, true 7766), which rules it out. All figures below were *measured* in a trial on Windows.

- **Speed.** Model C (2.25 million triangles) minus a box: 1.1 s to read it in, 1.4 s to subtract, 1.25 GB of memory at the peak. The parallel build takes 0.5 and 0.7 s, but it brings a second pool of threads that our worker limits do not control, and one more download. That is not worth a second.
- **Same result.** One result in 10 runs, serial and parallel alike. Other machines and systems are untested: a test in CI compares a fixed result on all three.
- **Labels.** Every triangle of a boolean's result names the body and triangle it came from, correct in all cases tried. They are lost when a body is made larger, so the larger cutter goes in as a body of its own, and all its faces count as made by this step.
- **Cancelling** works within 20 ms.
- **Building** needs git, cmake, a C++ compiler and, the first time, the network. The guide for developers says so. The program grows by about 1 MB.

**Before a boolean** each mesh is split into its closed shells. A shell that faces inwards inside another is that one's cavity. A body that is inside out as a whole is turned. Shells that face outwards and overlap are joined first. A single shell that crosses itself cannot be put right this way: the step still runs, marks itself with "This model crosses itself, so the cut may be wrong there" and offers Rebuild.

**Making the cutter larger** goes one of two ways, chosen by a fixed number of triangles, never by time, so that every machine takes the same way:

1. **Exact**, for simple cutters: the cutter is first simplified by at most 0.01 mm, then swept with a ball that is larger by the same 0.01 mm. The trial's sweep never came nearer than asked (0.2000 to 0.2027 mm for 0.2). It is slow: 23,000 triangles took 43 s with 6 threads and 139 s with one. The first task measures up to which count it ends within 10 s on one thread; that count becomes the limit.
2. **From the distance grid** of Hollow, for everything above. The grid's own error is added to the distance, so the gap is never smaller than asked. The step says how much larger it can be. A grid without that addition did come too near in the trial (0.135 mm for 0.2).

## 8. Risks

| Risk | How we find out early |
|---|---|
| Making a detailed cutter larger is too slow | It is, above some thousand triangles (*measured*). The distance grid does those; its time and its largest gap are measured in the first tasks |
| The library gives other bytes on another machine | Same on one machine (*measured*); a test on all three systems in CI, in the first task |
| Building the C++ library fails on macOS or Linux in CI | The branch is tried in CI once the crate is in, before the boolean step is built on it |
| Two solids that overlap can fill each other's cavity, since windings add up | Tests with overlapping models; slicing adds up each model by itself if needed |
| Copied hollowing code is slow at 12 million triangles; no figure exists | Time it on the large job before the window work |
| Shifted outlines cross themselves in narrow places | Positive filling drops inverted loops (*read*); island check runs on the skinned layers |
| Gaps, plug sizes and skins do not fit in real resin | Said in the texts; milestone 11 |

## 9. The owner's questions

1. **Asked for?** Yes, each part traces to a request in section 1. Needs, not wishes: face origins (4.6 of the approved design), other models as input, spare pieces. The painting tool is on the roadmap and serves "painted areas" of skins and rules.
2. **Principles?** Each change is an editable step; nothing is lost silently; everything is a command.
3. **Best practice, usable, long-term?** One kind of place on a surface for tips, holes, strokes and attach points; one distance grid for hollowing, rebuild and, if needed, clearance; one function for skins.

## 10. Decisions made for the owner

- The cutter becomes a tool that is not printed; "Print it too" makes a copy that follows it. Otherwise moving the peg away to print it would move the hole.
- Cut keeps both halves to start with.
- No connectors (pegs, dowels) at cuts and no automatic drain holes: not asked for. The owner removed pegs and sockets.
- Holes go straight in from the surface; no tilt.
- Attached models do not share supports; Join does that.
- Skins use our own repeatable noise in OrcaSlicer's patterns and starting sizes.
- Manifold's C++ version, not the Rust port, for the wrong volume above. It costs developers a C++ compiler and cmake.
- Gyroid waits for the pattern library of milestone 6.
