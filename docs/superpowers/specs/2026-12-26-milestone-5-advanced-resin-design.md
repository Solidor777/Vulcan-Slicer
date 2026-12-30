# Milestone 5, "Advanced resin": design

**Status: approved on 2026-12-26 by the session that runs the milestone, under the owner's standing instructions, because every part traces to the owner's words or the roadmap and the riskiest assumption is tried first (section 8, first row). Section 9 answers the owner's questions; section 10 lists what was decided for them; section 11 holds what was left out.** Parent: `2026-12-22-vulcan-slicer-design.md` ("the approved design"), sections 5, 6 and 8. Roadmap: `docs/PLAN.md`, milestone 5. It builds on the code in `src/` as milestone 4 leaves it.

Labels: *measured*, *read* (in code or a document), *inferred*, *my call* (a choice no source settles). "The source" is support-fins at commit `cdfa245` (its engine is MIT); its paths are inside `web/`. UVtools is at commit `56aa462` (AGPL-3.0). Prusa's writer is read in PrusaSlicer at `e45e1e9d`, its fading in OrcaSlicer's copy of the same code at `1a61ffd3`.

## 1. What this milestone delivers

**Support fins.** A fin is a thin upright wall under an overhang. It holds a line where a normal support holds a point, and it stands by itself. You ask for fins in a rule, or draw one by hand. Their edge either joins the model, or stops short of it and holds it with small tines.

**More resin printers.** The bar offers 58 more machines. Saving writes the file that machine reads: the older Anycubic files, `.goo`, plain `.ctb` or `.sl1`.

It serves these requests of the owner: "Support fins for both SLA and FDM print", and on the source project: "turning off the tines and having the fines touch and connect to the model. Currently if you turn off the tines the supports are disconnected. Our own version should fix this. With tines off the fins should touch the model. With tines on, the spacing from the model should be a parameter." The file formats are the approved design's (section 6) and the roadmap's.

**Comes later, as the roadmap says:** fins for filament printing, with the source's own sizes (milestone 8); test prints (12). Encrypted `.ctb` stays out.

## 2. What the person experiences

### 2.1 A session

1. **Ask for fins.** Open the Overhangs rule in the Support workspace and set Shape to **Fin**. The view shows rows of thin walls where the tips were. The card says "9 fins, 4 supports. Fins add up to 41 mm² to a layer."
2. **Choose the contact.** Under the type's sizes, **Tines** is on. Switch it off: the edge of each fin now touches the model and joins it. Switch it on and change **Gap**: the fins move away from the model and the tines get longer.
3. **Draw one.** Take the Add tool, choose Fin in the bar, click a place under the model, then a second one. Before each click the fin is shown faintly, as it will be.
4. **Change it.** Select a fin. Drag an end to stretch it, drag its middle to move it, press Delete to remove it.
5. **Tilt the model.** The rule lays its fins anew. A fin you drew is found again at its two ends, or listed as lost.
6. **Choose the printer.** Pick "Elegoo Saturn" in the bar. The bar says "5 resin settings are not in .ctb files". The hint names them.
7. **Slice and save.** The file is offered as `name.ctb`. After saving, the status bar says "Saved. Files for this printer have not been tried on a real one."

### 2.2 States

| State | What is shown |
|---|---|
| Part of an overhang where no fin fits | Normal supports of the same type stand there; the card counts them |
| A place that neither can reach | Listed with the rule and the reason, as today |
| Shape Fin in a rule for points or rims (Lowest points, Edges) | The entry is grey: "Fins need an area. Use Islands, Overhangs or a painted area." |
| A drawn fin lost an end | Held, moved or lost, with [Re-place], [Confirm] and [Remove], as for supports |
| The model is in the way of a drawn fin | The faint fin shows only the stretch that can stand; with none, the reason stands beside the pointer |
| The resin has settings the file cannot hold | A count in the bar, the names in its hint; those rows are marked in the Profiles window |
| A path with another ending | "This printer reads .goo files." Nothing is written |
| A file would pass 4 GB in a format that cannot hold it | "This file would be larger than its format allows." Nothing is written |

### 2.3 Where things stand

A new person sees no change: the starting rules keep today's supports, and fins are one more entry under Shape. They take no new panel, tool button or key.

- **On the card:** Type, Shape and Spacing. With Fin chosen, Spacing is the distance from fin to fin. "Join earlier supports" then speaks of the normal supports that fill in. Lean stays hidden, as it is today for shapes without it.
- **In the type's sizes:** a group Fin with Tines, Gap and Tine distance. Gap and Tine distance are grey while Tines is off, with "Switch Tines on to use this."
- **In the bar of the Add tool:** Type and Shape, as today.
- **Machine list:** grouped by maker, with a search field on top. Each entry shows its file ending. No printer comes first and none is chosen at the start; a new project takes the one picked last.
- **Untested, said once per place, in weak text:** under Shape when Fin is chosen ("Sizes not yet tried in resin"), on the machine's page in the Profiles window, and in the status bar after saving. No dialog, no warning colour, nothing in Problems: the person can do nothing about it there.

## 3. Fins

### 3.1 Shape, type and rule

A rule's Shape gains a fourth choice beside Vertical, Angled and Tree. The sizes come from the support type, so one type serves tips and fins and a change of the type changes both.

| Part of the fin | Taken from the type | Light, Medium, Heavy |
|---|---|---|
| Thickness of the wall | Trunk | 0.8, 1.0, 1.2 mm |
| Width of the edge, and of a tine, at the model | Tip | 0.25, 0.35, 0.45 mm |
| Height over which the wall narrows to its edge | Head length | 2.0, 2.0, 2.5 mm |
| How deep the edge or a tine goes into the model | Tip depth | 0.07 mm |
| Strip it stands on without a raft | Foot, foot height | 4, 6, 8 by 0.6, 0.8, 1.0 mm |
| Room to the model at its sides | Distance from model | 0.6 mm |

New settings of a type:

| Setting | Start | Range | Why this start |
|---|---|---|---|
| Tines | on | on, off | Marks the model no more than the tips it replaces |
| Gap | 0.6 mm | 0.1 to 5 mm | The type's Distance from model. The source's 0.2 mm is one FDM layer |
| Tine distance | 4 mm | 0.5 to 50 mm | The spacing of today's rules. Tines are never farther apart than the fins |

**Every size is a starting value, untested in resin until milestone 12.** The source's sizes are not used: they are for filament, and its resin mode says "Untested on a resin printer" (*read*, `prop/pins.js`).

### 3.2 Contact

```
  Tines off                       Tines on

  ################  model         ################  model
  ##============##  joined by     ##=####=####=###  tines go in by Tip depth
    ||||||||||||    Tip depth       V    V    V     Gap
    ||||||||||||                    ||||||||||||
    ||||||||||||  wall              ||||||||||||    wall
  ================  raft          ================  raft
```

**Tines off.** The top edge follows the model's surface and lies inside it by Tip depth, over its whole length and width. That is the difference from the source, whose wall always stops the gap below the surface, with or without tines (*read*, `draw.js`, `prop/sweep.js`). A joined edge touches about 15 times the area of the tips it replaces (0.35 mm² for each millimetre, against 0.096 mm² every 4 mm; worked out from Medium). So it holds harder and leaves a line to sand. The hint of Tines says that.

**Tines on.** The wall ends Gap below the surface. A tine is a small upright cone, part of the same narrowing head as the edge: Tip wide at the model, wider towards the wall. It is sunk into the wall below and into the model above. The source's normal tines are flat strips one layer high that reach sideways, for a filament bead. For resin it has upright square pins instead: 0.4 mm wide, 0.25 mm at the model, 0.1 mm deep (*read*, `prop/pins.js`). We translate the pins' placing and give them our tip's round shape and sizes.

Both kinds of contact are checked, not assumed, as the pins are: a tine stands only where its whole tip meets the model; in a thin part it goes in by at most half the thickness, as our tips do.

### 3.3 From overhang to fins

The rule finds its overhang on the layers as today. Today it hands out points; it will also hand out the area, as one height map for each surface. Then, for each surface:

1. **Kind.** Under 12 mm²: normal supports. Long and no wider than 10 mm: one fin along its middle. Everything else: rows.
2. **Direction.** Rows run downhill, weighted by area. On a level surface, or a cone where downhill points everywhere, they run along its longer side. Surfaces above each other share one direction, so that their fins line up.
3. **Rows.** One row passes through the lowest place, since that is where the surface starts to print. The others follow at the rule's spacing, and one more goes along an edge that would hang too far out.
4. **Ways down.** A fin is upright and stands on the raft or the plate. Where the model is below or beside it, or a trunk is in the way, the fin gets an opening.
5. **Pieces.** No piece is longer than 30 mm (the source's limit for arcs) and none is shorter than 6 mm.
6. **The rest.** Every place of the overhang that no contact holds gets a normal Tree support of the same type, by today's rule. "Held" keeps today's meaning: a contact within 0.75 of the spacing.

| In the source | Here |
|---|---|
| `fins/traced.js`: height maps, kinds, direction, shared direction, arcs along a band, one fin along a strip left over | **Translated.** It is the source's default and lays a few long fins, "the way a person draws them by hand" |
| `draw.js`: one wall along a given line | **Translated** for one fin, by rule or by hand, with our contact |
| `prop/contact.js`, `prop/pins.js`: fitting the edge to the surface, checked pins | **Translated**; the edge goes into the model instead of stopping below it |
| `traced.js`: cross fins that tie tall ones, spokes under funnels, rows in between | Left out: they close or narrow the channels that resin must run out of |
| `traced.js`: a quarter of a ring left without fins | Left out: that quarter would hang. We leave short openings |
| `traced.js` and `prop/bridge.js`: fins across the predicted bridge lines | Left out: filament bridging |
| `prop/tracks.js`, `regions.js`, `place.js`: the older way, patch by patch | Left out: the source replaced it because its walls "scatter short stubs at random angles". Its rule that a round underside is held along its lowest line lives on in step 3 |
| `fins/fill.js`, `wedges.js`: walls that fill what is left, leaning walls | Left out: our normal supports do that, and also reach where no wall can stand |
| `prop/sweep.js`: walls that stand on the model | Left out: a second long scar. Normal supports may stand there, if the step allows it |
| `prop/resinfoot.js`: windows in the foot | Left out: they help to pry a foot off the plate. Our raft has a leaning edge for that |
| `prop/clearance.js`, `tines.js`; wall lines, nozzle scaling, sway braces, wavy walls | Left out: our own clearance code, and filament |

### 3.4 Together with tips, trunks, raft and lift

- Fins and normal supports stand in one set. Rules run in their order; each sees what stands already. A fin counts as a line of contacts, so a later rule leaves alone what a fin holds. The last starting rule still picks every island.
- Trunks and branches keep their distance from fins, as from the model.
- **Lift** raises the model; fins just get taller. **Raft:** the wall passes into the plate or the strips, and the raft's outline takes the fins in. Without a raft each fin stands on its foot strip; neighbouring strips may run together into one flat sheet.
- **Tall fins** grow thicker towards the foot by the rule for trunks: a fifteenth of the height, at most Widest trunk. They stop growing where less than 2 mm would stay free between two fins.
- Fins get no braces.
- In the mesh a fin is a closed shell that overlaps its neighbours, as trunks are. Slicing already unites such shells (*read*).

### 3.5 By hand

A drawn fin is an item of the Edit supports step, like any hand edit: two places on the model and a type. It is straight in plan and follows the surface in height. It obeys the same limits as those of rules, except that it may be as short as 2 mm (the source's limit). If it is longer than 30 mm it gets openings.

| Action | How |
|---|---|
| Add | Two clicks, or press, drag, let go. Escape after the first click takes it back |
| Stretch or turn | Drag an end |
| Move | Drag the middle. Both ends slide over the surface |
| Change type, mirror, remove | As for supports, with the same keys |

Each action is also a command for scripts and MCP.

**After a change of the model.** The two ends are places on the surface and follow the rule for tips: held within 0.05 mm, moved within 0.5 mm, else lost. The line between them is worked out afresh. If the surface there is gone or there is no room, that stretch stays open and the edit says how much is missing. An edit on a rule's fin names it by its ends; when the rule lays its rows anew, the nearest fin of any rule is taken, each end within half of that fin's spacing, as is done for tips.

## 4. What resin asks of fins

The source's engine has nothing on washing, draining or trapped resin (*read*, by a word search); its "Separate walls" setting exists because resin cures touching walls into one block (*read*).

| Need | What the design does | What proves it |
|---|---|---|
| **Wash-out** | At least 2 mm stays free between fins, and at every opening (*my call*, untested) | Measured on the drawn layers of the test models |
| **No closed pockets** | Fins never cross or meet, and a ring is never closed. Ends stay 2 mm from the model's walls | The trapped-resin check and the cup check, which run on every supported model |
| **Peel** | A fin adds thickness times length to every layer it is in: 30 mm² for a Medium fin of 30 mm. The card gives the largest sum | The peel estimate already counts every lit pixel. For that fin its formula gives about 0.06 N against the limit of 30 N (*inferred*; the formula is known to a factor of three) |
| **Islands under a span** | A low place between two fins starts in the air. The Islands rule after the fins gives it a tip | The island check on the drawn layers |

No new check is needed. All four look at drawn layers, and fins are in them.

## 5. Print files

### 5.1 One description

`PrintSettings` in `vulcan-resin` already holds all that a writer needs: screen, layers, exposures, both stages of every move, rests, greys and the resin's names. It becomes the one description that all writers take, with the layers, the pictures and the estimate beside it. A writer only turns it into bytes.

A layer is coded on the worker that drew it, in the format of the machine. Saving stays a copy, so a second save takes no second slice. The format joins the slice key: another format means slicing again, as another machine does today.

A machine gets three settings under **Print file**: Type (the five formats), Ending, and, for older Anycubic files, Version. They are part of the profile, so a person can add a machine that we do not ship.

### 5.2 The formats

All rows are *read* in UVtools, those of `.sl1` also in PrusaSlicer.

| | Older Anycubic | `.goo` | plain `.ctb` | `.sl1` |
|---|---|---|---|---|
| Endings | one per machine, `.pws` to `.m5sp` | `.goo` | `.ctb` | `.sl1`, `.sl1s` |
| Printers | Anycubic Photon S, Zero, X, Ultra, D2, Mono and M3 families, M5 family | Elegoo Mars 4 and 5, Saturn 3 and 4 families, without those that read encrypted files | Creality LD, Elegoo Mars and Saturn (first ones), EPAX, Peopoly Phenom, Phrozen, QIDI | Prusa SL1, SL1S |
| Version written | 1, 516, 517 or 518, by machine | V3.0 | 3 | none |
| Greys in a layer | 16; Photon S: 8 on-off pictures added up | 256 | 128 | 256 (PNG) |
| Pictures | 224 x 168; from 518 also 330 x 190 | 116 x 116, 290 x 290 | 400 x 300, 200 x 125 | 400 x 400, 800 x 480 |
| Size limit | 4 GB | none met | none met: the layer table counts pages of 4 GB | none met |

And what they hold of our resin settings:

| Setting | Older Anycubic | `.goo` | `.ctb` 3 | `.sl1` |
|---|---|---|---|---|
| Layer height, exposure, bottom exposure | yes | yes | yes | yes |
| Bottom and transition layers | yes | yes | yes | as one fade, see below |
| Second stage of lift and return | from 516 | yes | no | no |
| Separate moves for bottom layers | from 516; before, the lift only through the layer list | yes | lift only | no |
| Rest before exposure | one for all layers | yes | in one pause | no |
| Rest before lift, rest after lift | no | yes | in one pause | no |
| Density | as grams | as grams | as grams | no |
| Resin's name | no | as the profile's name | no | yes |
| Maker, resin type, film, vat temperature | no | no | no | no |

The count in the bar covers only filled in settings that steer the print; names and notes are not counted.

**What does not fit is narrowed to the safer side, in one place for all formats, and named to the person.** Two stages become one with the summed height and the slower speed. Rests that share one field are added. A single value for bottom and normal layers takes the longer one. In `.ctb` 3 the pause also covers the time of the move itself, as UVtools computes it (*read*).

Notes on each:

- **Older Anycubic.** The layer code is the one of our `.pp1m` files, except for the Photon S. Versions follow UVtools' machine list. It gives none for the Mono 4; we write 517, as for the Mono 2 (*inferred*).
- **`.goo`.** Version 5, which the Jupiter 2 reads, is another format and is not written. The mark that makes each layer's own entry count is off: the header says the same, and a printer was reported to start at a wrong height with it on (*read*, https://github.com/sn4k3/UVtools/issues/1040).
- **`.ctb`.** The list gives no version for the first Elegoo Mars; it gets 3 like the others (*inferred*). Layers are scrambled with a number that stands openly in the file. UVtools draws it at random; ours is fixed, so that the same project gives the same file. **Version 4 is not written:** UVtools' writer puts the vendor's notice against reverse engineering into every such file (*read*), and the approved design left out encrypted `.ctb` partly for such a notice.
- **`.sl1`.** The printer tilts its vat and moves by its own settings, so our lifts and rests have no place. The printer lights only the first layer at the full bottom exposure and fades from there, in even steps, until the normal exposure is reached at the last layer of a given number (*read*, in Prusa's own printer program). We write bottom plus transition layers, plus one, as that number, so that every layer meant to be lit longer is; the hint says so. The file states the printer's model code, which the printer checks, and not the name of the machine profile. Newer versions of PrusaSlicer also write the tilt settings; we have no such values and leave that file out. The time shown is the exposures alone, with "at least".
- **Light power** has a field in `.goo` and `.ctb`, and we have no setting for it. Full power is written, UVtools' own value.

### 5.3 Machines

Built in are the machines of UVtools' printer list that read one of these formats: 22 older Anycubic, 8 for `.goo`, 26 for plain `.ctb`, 2 Prusa. The list gives pixels, screen size, height, mirroring, format and mostly the version (*read*). Two limits:

- **Layer heights.** The list has no range for them. These profiles get 0.01 to 0.2 mm, and their hint says that the range is ours, not the maker's (*my call*).
- **Exposures.** None are built in, as the approved design rules. A person enters those of their resin.

A person whose printer reads encrypted `.ctb` finds no entry. The search field then says "Not here? Printers with encrypted files are not supported."

### 5.4 Saving

The name offered is the project's, with the machine's ending. The file dialog shows only that ending. Everything else stays: out of date slices and lost edits are refused as today, the file is written beside the target and then swapped, the pictures come from the 3D view. Date fields get a fixed value, so equal projects give equal files.

## 6. In the program

- **`vulcan-support`**: a new part for fins (from area to lines, the wall and its contact). The set gains a list of fins; finding, clearances, picking, raft and edits learn them. A project with fins cannot be read by older programs, so the file version goes up. Projects without fins give the same supports as before.
- **`vulcan-resin`**: one writer per format under `print`, beside the one of today.
- **`vulcan-profile`**: the new settings and the machines, as a table.
- **`vulcan-cmd`, `vulcan-ui`**: the item for a drawn fin, its ghost and handles, the ending of the save dialog, the count of settings left out, the grouped machine list.
- Translated files keep the source's licence lines and get their rows in `docs/PROVENANCE.md`. No new library is needed (*inferred*): ZIP and PNG are written today.
- **Readers** of the new formats are built for tests and the comparison example only. They are not in the program that people get.

**Goals, to be measured on the owner's computer:** models A (23,000 triangles), B (78,000) and C (2.25 million) under 3 s each with the starting rules set to fins, as for today's supports; the faint fin follows the pointer at 16 ms; slicing takes at most a quarter longer in any format than in `.pp1m`.

## 7. Tests

| What | Shown by |
|---|---|
| Contact, tines off | On a level, a sloped and a round underside, every layer picture through the joint shows fin and model as one piece along the whole length |
| Contact, tines on | The free height between wall and model is Gap; each tine is one piece with both; the number of tines is as asked |
| Holds what it claims | The check below, on five models from the source's test set (low ledge, ramp, sphere, tube, ring) and on A, B and C |
| Wash-out | On the same models: no trapped resin, no new cup, at least 2 mm between fins on every layer |
| Rows and arcs | Direction and count on the ramp and the ring |
| By hand | Add, stretch, move, remove; after a tilt and after a repair the fin is held, moved or lost as said |
| Same result | The same bytes with 1 and 8 workers |
| Each format | One small job, written and read back by our reader: same settings after narrowing, same pixels after the format's greys |
| Each format, by another program | The same file in UVtools' command line, which runs on the owner's computer (*measured*): its settings, and its layers against ours with the comparison example. By hand at the end of the milestone, not in CI |
| Narrowing | One resin that uses every setting, in each format: the values written and the names listed |

**"Holds every overhang it claims to" as a check.** A rule claims each place that it does not list as unreached. A program goes through the drawn layers and the overhang cells of the rule, and asks three things: is a contact within 0.75 of the spacing of each claimed cell; does each contact touch both the model and something that goes down to the plate, in the pictures and not only in the plan; does any piece of a layer start in the air, apart from places listed as unreached. The answers must be yes, yes and no. The check does not say whether resin is strong enough. Only a print does (milestone 12).

**Done when** (roadmap): fins hold every overhang they claim to in the test models, and each file format reads back unchanged. Shown in the real window and over MCP.

## 8. Risks

| Risk | How we find out early |
|---|---|
| Rows, openings and 2 mm channels leave so much to normal supports that fins are pointless | First task: lay the lines only, on A, B and C, and count the share that fins hold. Below half on the parts with broad overhangs, the design comes back to the session |
| A joined edge tears the model or cannot be removed | Unknown without a print. Said in the hint; tines are the start |
| A gap of 0.6 mm fills with half-cured resin | Unknown. Milestone 12; it is a setting |
| Uniting long thin shells is slow or leaves slivers | The mesh check for supports runs on the first fins of model C |
| A printer refuses a file that UVtools reads: a name, a version or a date it checks | Cannot be found out here. Said in the program. The machine's name in the file is a setting |
| UVtools, our source, is also our checker, so a shared mistake passes | `.sl1` is also compared with PrusaSlicer's writer. For the others no second source is at hand |
| The picture of an `.sl1` stands on its side | Worked through on paper: PrusaSlicer's turned picture and UVtools' upright plate give the same picture (*read*). A test holds a shape with one marked corner against it |
| Changing how areas are found changes today's supports | The existing tests of the rules must pass unchanged |

## 9. The owner's questions

1. **Asked for?** Yes: section 1. The openings, channels and the fall back to normal supports are needs, not wishes: without them a fin traps resin or claims what it does not hold.
2. **Principles?** Fins are part of two steps that exist, can be edited and never drop a thing silently. All is open to commands. Nothing invented is passed off as known: sizes, ranges and formats say what is untested.
3. **Best practice, usable, long-term?** One set, one contact rule and one meaning of "held" for tips and fins; milestone 8 adds sizes for filament, not a second system. One description for all print files, so a new format is one writer and rows in a table.

## 10. Decisions made for the owner

- Tines are on at the start. Off is one click away and joins the model as asked.
- Tines, Gap and Tine distance belong to the support type, not to the rule, like every other size of a contact.
- Fins stand on the raft or the plate, not on the model.
- What fins cannot hold gets normal supports in the same rule.
- Fins are offered only for areas: Islands, Overhangs and painted areas. A level underside that begins in the air counts as an island in the program, and it is where a fin helps most. The first reading showed it: without islands, fins held 95 % and 99 % of the overhangs of two models and 1 % of the third, whose level underside is an island and whose other overhangs lie above its own base (*measured*).
- Drawn fins are straight. The source also bends one through a third point; nobody asked for it.
- The starting rules do not use fins, since their sizes are untested.
- `.ctb` is written in version 3, not 4.
- The format is a value of the machine, not a choice when saving: a printer reads one format.

## 11. Added by the owner

On 2026-12-26 the owner agreed to these. They are part of the milestone.

1. **Newer Anycubic printers:** Mono 4 Ultra, M7, M7 Pro, M7 Max, P1. They use the format we write already; only the ending and the machine values differ (*read* in UVtools).
2. **Resin settings read from a `.goo`, plain `.ctb` or older Anycubic file,** as today from `.pp1m`. Settings only, no layers. This part of the readers is in the program; what reads layers stays in the tests and the comparison example. A setting the file does not hold stays empty.
3. **`.prz`** for the Phrozen Sonic Mini 8K S: `.goo` under another ending, with one kind of layer code left out.

## 12. Not built unless the owner says so

1. **`.ctb` version 4** for the Elegoo Mars 2 and Mars 2 Pro and the UniFormation GKtwo. Every such file carries the vendor's notice against reverse engineering.
2. **`.photon` and `.cbddlp`** for the first Anycubic Photon and its time.
3. **Light power** as a resin setting for `.goo` and `.ctb`.

The layer heights of the new machines keep our own range, marked as ours.
