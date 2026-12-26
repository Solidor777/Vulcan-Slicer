# Milestone 3, "Resin supports": design

**Status: approved on 2026-12-24 by the running session under the owner's authority of 2026-12-23, renewed on 2026-12-24.** Where the plan (`docs/superpowers/plans/2026-12-24-milestone-3-resin-supports.md`) departs from it, the table at the plan's end holds. Parent: `2026-12-22-vulcan-slicer-design.md` ("the approved design"), sections 4.2 to 4.6, 4.8 and 5. Roadmap: `docs/PLAN.md`, milestone 3. It builds on the code in `src/` as milestone 2 leaves it.

Labels: *measured*, *read* (in code or a document), *inferred*. Encrust paths are inside its `crates/` at commit `47b062e`, PrusaSlicer is at `e45e1e9`.

## 1. What this milestone delivers

You can make a model that hangs in the air printable: Vulcan puts supports under it by a list of rules that you set up, you change any support by hand, a list shows every spot that would still print loose, and all of it stays editable when you change an earlier step.

It serves these requests of the owner: standard supports for resin; tree supports; "automatic support generation in n stages"; "the ability to apply different supports according to different rules as configured by the user", more flexible than Chitubox's three fixed stages; manual support editing; the non-destructive graph; every operation open to scripts and MCP.

**Comes later, as the roadmap says:** rules for painted areas (with the painting tool, milestone 4), fins (milestone 5), FDM supports (milestone 7), tuning sizes and limits by test prints (milestone 11).

## 2. What the person experiences

### 2.1 A session

1. **Open the Support workspace** (Ctrl+2) with a model selected. It says "No supports yet" with one button: **[Add supports]**.
2. **Press it.** The model rises 5 mm and stands on supports made by the starting rules. A bar shows how far the work is; the window stays usable.
3. **Look at the rules** on the right: a card for each. "1 Heavy, vertical, on lowest points. 12 supports." Point at a card and its supports light up in the view.
4. **Change them.** Add a rule, copy it, drag it to another place, turn it off, open it and set where it applies and what it puts there. The supports follow.
5. **Save the list as a profile** with a name, use it on the next model, export it, import one from a friend.
6. **Check the islands.** The Islands panel says "2 spots hold nothing up". Press **N**: the view flies to the first one and marks it.
7. **Fix it by hand.** Choose the Add tool, point at the model: a ghost of the support shows where it would stand. Click.
8. **Change others.** Click a support to select it. Drag its tip along the surface or its foot over the plate. Delete removes it. Choose another size for it. Drag a box round many. Brace two together. Mirror them to the other side.
9. **Go back and change the model.** Turn it a little or repair it: the rules run again and your hand edits stay. What no longer fits is listed: "1 support lost its place" with **[Re-place]** and **[Remove]**.
10. **Slice** as before. Preview shows supports in their own colour, and the checks name suction cups and the layer with the strongest pull.

### 2.2 The Support workspace

```
+---------------------------------------------------------------------------+
| File Edit Object Step View Help  [Prepare][Support][Preview][Graph]       |
| Machine [Photon P1 Max v]  Resin [My grey v]              [Slice] [Save]  |
+--------+----------------------------------------------+-------------------+
| Select |  Type [Medium v]  Shape [Tree v]             | RULES  [Figure v] |
| Add    |                                              | 1 Heavy vertical  |
| Brace  |                                              |   lowest points 12|
|        |            3D VIEW                           | 2 Medium tree     |
|        |   model, supports, marks at islands          |   over 45 deg  140|
|        |                                              | 3 Light tree      |
|        |                                              |   islands       31|
|        |                                              | [Add rule]        |
|        |                                              |-------------------|
|        |                                              | SETTINGS          |
|        |                                              | Lift, raft, braces|
+--------+----------------------------------------------+-------------------+
| ISLANDS (2)  layer 412, 0.8 mm2 [Go to]   HAND EDITS (5)   PROBLEMS       |
| N: next island. Del: remove.   183 supports, 4.1 ml       [Tasks 43%]     |
+---------------------------------------------------------------------------+
```

- The rule cards are the settings of the Supports step. The same cards show in Settings when that step is selected in any workspace.
- **Hand edits** lists what you changed, in order: "Added, medium", "Moved tip 1.2 mm", "Removed". Each has an on/off switch and can be dragged to another place, as the approved design asks (4.6). Lost ones come first.
- Islands, Hand edits and Problems are tabs of one row.
- Orbit, zoom, box select and Ctrl+click work as in Prepare. Box select takes supports here and models in Prepare.

### 2.3 A rule card, opened

```
+ 2  Medium tree on overhangs ------------------ [on] [copy] [x] +
| WHERE   [Overhangs v]                                          |
|         angle from the vertical   [45] to [90] deg             |
|         + add a condition: height, area                        |
| WHAT    Type [Medium v] [Edit type]    Shape [Tree v]          |
|         Spacing [4.0] mm   Join earlier supports [x]           |
+----------------------------------------------------------------+
```

**Where** picks one kind of spot and any number of limits on it:

| Kind of spot | Means |
|---|---|
| Islands | A part that begins in the air at some layer |
| Lowest points | A point lower than everything round it |
| Overhangs | A surface that leans further than the smaller angle and not further than the larger |
| Edges | The rim of an island or an overhang |

Limits, all of which must hold: height above the model's lowest point, from and to; area of the spot, from and to. Painted areas join this table in milestone 4.

**What** is a support type, a shape and a spacing:

| Shape | Means |
|---|---|
| Vertical | A straight trunk under each tip, to the plate or to the model below |
| Angled | A trunk that leans, up to an angle you set, to reach the plate instead of the model |
| Tree | Trunks that join on the way down |

**Join earlier supports** (Chitubox: "Merge Support"): this rule's trees may run into thicker supports of earlier rules. Off: they stay apart.

Rules run from top to bottom. A spot that an earlier rule holds is not supported again. This is the point of the list: heavy ones first where they matter, then lighter ones for what is left.

### 2.4 Support types

A type is a named set of sizes. Light, Medium and Heavy are built in and cannot be overwritten; saving a change makes your own type. Types are profiles like resins: new, import, export, delete, copy. A type belongs to no machine.

| Size, mm | Light | Medium | Heavy |
|---|---|---|---|
| Tip across | 0.25 | 0.35 | 0.45 |
| Tip depth into the model | 0.07 | 0.07 | 0.07 |
| Head length | 2.0 | 2.0 | 2.5 |
| Trunk across | 0.8 | 1.0 | 1.2 |
| Foot across | 4 | 6 | 8 |
| Foot height | 0.6 | 0.8 | 1.0 |

The tip, depth and trunk values are the miniature guide's in `docs/research/resin-formats-and-practice.md`, section 5, which fits a 24.8 micron printer better than the wider UVtools values. Head length follows its 2 to 2.5 mm. The feet are Encrust's 8 mm for Heavy, made smaller for the thinner types (my call). **All are starting values, untested on the printer until milestone 11**, and the type says so.

Also in a type, under "More": widest trunk of a tree, most tips on one trunk, distance kept from the model, steepest lean, and small pillars where only the model lies below.

### 2.5 Under the whole model

These settings stand on the Supports step, below the rules:

| Setting | Start |
|---|---|
| Lift: how far the model rises above where it was placed | 5 mm; 0 leaves it on the plate |
| Raft: none, one plate, or strips that join the feet | One plate, 1 mm thick, sloped edge |
| Braces: thin struts between tall trunks, zigzag or cross | On above 15 mm |
| Supports may stand on the model | Yes |

### 2.6 The starting rules

A new Supports step starts with the list "Starting rules", a built-in profile:

1. Heavy, vertical, on lowest points.
2. Medium, tree, on islands over 1 mm2.
3. Medium, tree, on overhangs from 45 to 90 degrees, 4 mm apart.
4. Light, tree, on edges of overhangs, 3 mm apart.
5. Light, tree, on islands of any size.

The approved design gives the pattern (section 5, example); the numbers are Encrust's defaults where it has them. The last rule exists so that nothing is left loose.

### 2.7 States

| State | What the person sees |
|---|---|
| No model selected | "Select a model to support." |
| Working | The old supports stay, dimmed, with the share done and Stop. The rest of the window works |
| A rule finds nothing | Its card says "Nothing to support" |
| A spot that cannot be reached | It stays in Islands and in Problems: "3 spots could not be supported: no room for a tip" with [Go to] |
| A lost hand edit | It stays in the list, red, with [Re-place] and [Remove]. Saving a print file asks first (approved design, 4.6) |
| A moved hand edit | Marked "moved 0.3 mm" until you confirm it |
| Raft or foot outside the plate | "lid sticks out 3.2 mm on the right" with [Arrange], as for a model |
| Checks not finished | "Checking layers, 40%". Old marks are dimmed |
| Newer version of a step | "Made by an older version. [Work it out again]" (approved design, 4.8) |

### 2.8 Keys

| Key | Does | Key | Does |
|---|---|---|---|
| Ctrl+2 | Support workspace | N, Shift+N | Next, previous island |
| S | Add tool | Del | Remove the selected supports |
| B | Brace the selected supports | M | Mirror the selected supports |

Keys that another command already uses in the Support workspace give way: the plan checks the keymap. All can be changed.

## 3. The steps

Two new kinds, in this order after the model's last shared Place:

| Step | Takes | Gives |
|---|---|---|
| **Supports** | the bodies, a rule list, the types the rules name, lift, raft, braces | the bodies, raised, and supports |
| **Edit supports** | bodies with supports, a list of hand edits | the same with the edits done |

- **Both are pure.** Running the rules again never touches the list of edits, because it stands in the other step.
- **They can be chained.** A second Supports step sees the supports that come in and treats them as already holding. So "rules, hand edits, more rules" works.
- **The first hand edit makes the Edit supports step.** On a model without supports it also makes a Supports step with an empty rule list, which holds lift, raft and types.
- **Supports are a description,** not a mesh: contacts, trunks, branches, feet, the type and the rule each came from, and hand-made braces. The step also gives one mesh of all of it, as a body with the role "support", so that slicing, export and the view need nothing new. Exporting from the step before gives the model alone; from this step, both.

### 3.1 Placing a supported model

Supports must follow the tilt, scale and height of the model, and must not be made again when it only moves sideways or turns on the plate. Milestone 2 has the answer for copies: a shared Place with tilt, scale and height, and an own Place, always last, with position and turn. **A model gets the same split when it gets its first Supports step.** The move and turn tools already know which of the two they change. So:

- moving, turning on the plate, arranging: nothing is worked out again;
- tilting, scaling, lifting: the rules run again and the hand edits are found again;
- copies share the supports; only their position differs.

### 3.2 Finding a spot again

A tip, and every hand edit, points at a **spot**: a position on the surface and the direction the surface faces, in the coordinates of the model as imported. Triangle numbers are never stored. On each run the nearest surface point that faces within 30 degrees of the direction is looked up: within 0.05 mm the spot is held, within 0.5 mm moved, else lost. These are the approved design's numbers, which passed trial 2 of milestone 0.

A hand edit names the support it changes by the spot of one of its tips. The rules choose their spots anew on each run, so after a tilt the support may stand a little further on. An edit of a support that a rule made then follows: it takes the nearest one a rule made that faces within 30 degrees and is no further away than half the diagonal of the square its spacing makes, and shows as "moved" until it is confirmed. It never takes a support made by hand, and an edit of a support made by hand never follows to another one. With none near enough the edit is lost and says so.

**Hand edits:** add (spot, type, shape), remove, move tip (new spot), move foot (new place on the plate), change type, brace two supports, mirror. Mirror is an add for each support, so nothing new has to be kept.

### 3.3 Lists as settings

Rules, types and edits are lists of items with named values, and no setting can hold that today (*read*). A new kind of setting is added below everything: **a list of items**. Each item has a fixed number that stays the same when the list is re-ordered, a kind, an on/off switch and values checked by a small schema of its own. The step's key covers it, the project file holds it as readable JSON, scripts set one item at a time. A second new kind of setting is the spot. Later milestones need both (drain holes, attach points, painted areas, filaments).

### 3.4 Saved results

The approved design (4.8) says the project saves the last result of each automatic step, and that a program update never changes your supports silently. Supports are the first step this is about, so it is built here: the project file keeps the description that each Supports step gave, with its key. Opening a project uses it instead of working it out. If the step's own version changed, the stored one stays in use and the step offers to work it out again.

## 4. How supports are made

Copied from Encrust, whose code already does heads, trunks, trees, feet, rafts and braces on our mesh sizes (*read*). PrusaSlicer's code was considered, as the owner asked. It is C++ over four libraries (NLopt, CGAL, Boost, libigl), drops points silently and is sequential (*read*, `docs/research/prusaslicer-sla.md`). Its rule for how far one tip holds, which grows with height, is the one idea not in Encrust; it is noted for milestone 11, when prints can show whether it helps.

| Part | Source | Change |
|---|---|---|
| Finding islands, overhangs, rims | `core-supports`: field, detect, sample, islands, low | Reads our outlines; gives each kind of spot on its own |
| Running the rules | ours | Encrust has one run with a fixed order |
| Heads, trunks, joining | column, branch, clear, placed, tree | Our mesh and search tree; the angled shape; joining per rule |
| Shapes to a mesh, raft, braces | mesher, raft, base, buttress | Few |
| Moving a tip or a foot | the solvers of edit | Called by our list of edits |
| Editor state, one-run driver, strengthening passes | | Not copied |

**New crate `vulcan-support`.** The approved design puts resin supports into `vulcan-resin`, but also says that tips, trunks and bases are shared with FDM. A crate of its own keeps the FDM crate from depending on the resin one.

**Rules.** The layers of the model are read once, into rows of cells 0.1 mm across, and all rules work on them. For each rule from the top: find its spots; take away what is held, where every support holds a ball whose size comes from the rule that made it; place contacts; grow the supports; go on with the next. Islands get a second look at 0.02 mm.

**Memory.** Encrust holds every outline of every layer at once. We keep only the window of layers in work: the owner's largest model has 5,507 layers.

**Search tree over triangles.** One new module in `vulcan-geom`, on parry3d, which is already in use: first hit of a ray, nearest point with its direction. It serves spots, room for a trunk, and picking. It is built once per mesh and shared.

**Goals, to be measured on the owner's computer:** models A, B and C under 3 s each with the starting rules; the large job (11.7 million triangles) under 60 s; a tip follows the pointer at the screen's speed. While you drag, only the one support is worked out and drawn as a ghost; the step runs when you let go.

## 5. Checks

Copied from Encrust's `core-analysis`, which reads layers in the form we already have (*read*).

| Check | Says | Shown |
|---|---|---|
| Islands | A piece of a layer that touches nothing below it | Islands list, mark in the view, Problems |
| Suction cups | A hollow, open to the film below and closed above, that pulls like a cup | Problems, with its layer |
| Peel force | The layer that pulls hardest, and the layers over the limit | Summary in Preview, Problems over the limit |

- **Live.** When a supported model has stopped changing, its layers are drawn and checked in the background at the plate's layer height, without a slice being asked for. A model that only moves on the plate is not checked again. Slicing MultiBenchy's 1,660 layers takes 0.5 s (*measured*), so this is quick enough to follow your edits.
- **The list comes from the drawn layers,** not from what the rules believe. So it also finds what a rule was told to skip or could not reach.
- **Limits are settings of the machine:** peel force 30 N, cup 10 N. Encrust's force numbers rest on one print of one resin and are "known to about a factor of three" (*read*). Every force is therefore shown as "about 38 N, not calibrated for your printer".

## 6. In the 3D view

- All supports of a model are one mesh, in a colour of their own. Selected, pointed-at and lost supports are drawn again as a small second mesh over it.
- Which support is under the pointer is worked out on the processor, from the description, against the point the picture gives for the model. Tens of thousands of supports need no picture numbers of their own.
- Box select takes supports with a tip or a trunk inside the box, also behind the model.
- Marks at islands always face you and keep their size.
- The cut view and Preview treat supports as any body.

## 7. Commands

Everything above is a command, so that a script or MCP client does what a person does. In the namespace `support`: add rules to a model; add, set, copy, move, turn on or off and remove a rule; use, save, import and export a rule list and a type; add, move, retype, brace, mirror and remove supports by hand; re-place or confirm a spot; next and previous island. Reading gives the supports with their spots, types and rules, the state of every edit, the islands and the checks.

## 8. Tests

| What | Shown by |
|---|---|
| Rules see each other | Two rules over the same spots: the second adds none |
| Order matters | The same two rules swapped give the other type |
| Same result on any machine | The same bytes with 1 and 8 workers |
| Hand edits stay | An earlier step changes: the edit is held; the spot is cut away: the edit is lost and listed |
| Sideways moves are free | Moving and turning on the plate runs no step |
| Islands are found and go | A hanging block is listed; a support under it takes it off the list |
| Lists in settings | A round trip through the project file, and an item's number after re-ordering |
| Saved results | A project opens without running the rules |
| No supports inside the model | Trunks keep their distance on a model with an overhang over a ledge |

**Done when** (roadmap): a rule list of at least five rules supports models A, B, C and MultiBenchy with no unheld islands, and editing an earlier step keeps the hand edits. Both are shown in the real window, over MCP.

## 9. Risks

| Risk | How we find out early |
|---|---|
| Copied code is slower than hoped on large models | Time the finding and the growing on model C and the large job as soon as each stands alone |
| Layers for the rules and layers for the checks disagree on tiny corner contacts (one joins corners, the other does not, *read*) | The done-when run on the four models; the last starting rule |
| Forces mislead | Always marked as not calibrated |
| Starting sizes do not hold | Said in the type; settled by milestone 11 |

## 10. The owner's questions

1. **Asked for?** Yes: each part traces to a request named in section 1. Two parts are needs, not wishes: lists as settings (rules cannot be stored without) and saved results (approved design, 4.8).
2. **Principles?** Every support is an editable step or item in the graph; nothing is lost silently; everything is a command.
3. **Best practice, usable, long-term?** One set of supports for resin and FDM; one kind of list for all later lists; the split of Place is the one copies use.

## 11. Decisions made for the owner

- Lift, raft and braces stand on the Supports step, not in the type, because they are for the whole model.
- Rules hold the types they use inside the project, as the plate does with resins. A changed profile does not change old projects.
- A second Supports step may follow hand edits.
- Not taken from Encrust: strengthening passes, stress in necks, thin walls. Nobody asked for them.
