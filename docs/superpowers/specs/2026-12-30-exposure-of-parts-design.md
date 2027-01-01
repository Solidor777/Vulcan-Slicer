# Exposure of parts: design

**Status: answered by the owner on 2026-12-30 (section 11). Built; nothing is tried on a printer.** Parent: `2026-12-22-vulcan-slicer-design.md` ("the approved design"), sections 6 and 8. Study: `docs/research/exposure-zones.md` ("the study").

Labels: *measured*, *read* (in code, a file or a page), *computed*, *inferred*, *my call* (no source settles it). UVtools is at commit `7793720b` (AGPL-3.0). Prusa's printer program is sla-fw at commit `410b115c`. "Reports" are what people wrote on UVtools' pages; nobody here checked them on a printer.

## 1. In short

You set a time for the supports. The model keeps its own time, also where a support reaches into it. A model can have a time of its own too, which makes calibration plates possible.

**There are two ways to put this in a file.**

| | UVtools' way | Anycubic's way |
|---|---|---|
| What it does | lights the same height again, with a second picture and time | lights a second picture for an extra time |
| How many times in a layer | any number | two; the second only adds |
| On by default in UVtools, of the machines in Vulcan's list | **26 of 65**, all with `.ctb` files | none; UVtools does not use it |
| Machines in Vulcan's list whose files have it | 41 of 65 can hold it (26 `.ctb`, 9 `.goo`, 6 newer Anycubic) | 6 of 65 |

**You asked to prefer UVtools' way if it works for more machines. The evidence is mixed, so the choice is yours (section 11, question 1).** It reaches more machines than Anycubic's way: 26 against 6. But it does not reach most: 26 of 65 is 40 %. UVtools itself says it does not work on Anycubic printers, and yours is one.

**Any part, not only supports.** Two models on one plate can have two times, with or without supports. Every way below carries that, Anycubic's too: its second picture can hold any pixels, though Anycubic uses it for supports only (*inferred*; a print has to show that the printer does not care).

**Chosen:** UVtools' way is the main one, used wherever UVtools allows it. Anycubic's way stands in on the six newer Anycubic machines, the P1 Max among them. That serves 32 of 65 without a switch, and 41 with one. The other 24 take one exposure in each layer. A third way, off until chosen, draws the part that needs less light in a darker grey (section 6).

## 2. What the owner asked for

- "Different exposure durations for different parts of the model. The use case is so that supports can have a longer exposure duration to cure more reliably, or so that users can create calibration files."
- "By default I would like for a feature to cure the supports at a different exposure time. Where supports intersect with the model, it should use the model's exposure time."
- "The number of bottom layers and transition layers should be configurable." Both are settings of each resin today. This design keeps them in force.
- "I would like this feature to be generic enough for printers that support it. Ideally we want to support every printer with the slicer rather than building everything primarily for the p1max"
- "If UV tools and anycubic use different methods, prefer the uv tools method, provided it works generically for more machines"

- "we 1. want to support as many printers as possible, and 2. would prefer if this wasn't limited to supports. For example, if we are printing 2 objects, we might want different exposure times for object 1 than for object 2."

## 3. Does UVtools' way work for more machines?

UVtools allows a repeated height when the file form has a height, a lift and a time for each layer (`OperationDoubleExposure#ValidateSpawn`). It keeps a list of forms where settings per layer "can cause unexpected printing issues": both Anycubic forms, `.goo` and `.phz` (`PerLayerSettingsProblematicFileFormats`). Those are off until the user overrides it. For older Anycubic files it refuses always (`AnycubicFile#CanUseSameLayerPositionZ`). All *read*.

| Files | Machines in Vulcan | UVtools | What people report |
|---|---|---|---|
| `.ctb` version 3 | 26: Creality 3, Elegoo 3, EPAX 8, Peopoly 4, Phrozen 4, QIDI 4 | allowed | UVtools' list of printers known to work [1] names 21 of them, and two more under a near name. Not named: EPAX X1, EPAX X10 4K Mono, Phrozen Shuffle 16. It asks for up-to-date firmware |
| `.goo`, `.prz` | 9: Elegoo 8, Phrozen 1 | off, can be forced | A Saturn 4 froze [2]. A Phrozen Mega 8K S started several mm too high; the maintainer blames the mark that turns on settings per layer [3]. Vulcan's `.goo` files leave that mark off; two times in a layer would need it on |
| newer Anycubic (ZIP) | 6: P1 Max, P1, Mono 4 Ultra, M7, M7 Pro, M7 Max | off, can be forced | "not compatible with anycubic machines due [to] their firmware", the maintainer, 2022 [4]. No report on these six was found |
| older Anycubic | 22 | refused | Mono X: prints fail right after the bottom layers [5]. Mono SE: lifts each time [6] |
| `.sl1`, `.sl1s` | 2: Prusa | not possible | the file has no settings per layer |

**The plate still moves a little.** The maintainer writes that, as far as he knows, only printers driven by G-code can stay still; others force a lift, so UVtools asks for 0.1 mm [6][7]. A Saturn owner saw the movement [7]. The supports still get their time; the print takes longer.

**UVtools' whole list** has 154 printer definitions. By their file form (*computed* from the two rules above): 79 are allowed by default (51 %), 15 more can be forced, 60 cannot. Anycubic's way is known for 7 machines, by the profiles of its own slicer (the study, section 4.1). The seventh, the Mono 4, reads the older form in Vulcan, so it is not among the six.

**So:** more machines than Anycubic's way, yes. Most machines, no for Vulcan's list, and about half of UVtools' list.

## 4. What the person sees

**Support exposure**, a setting of each resin, beside Exposure. In seconds. It can be changed for one plate in the slice settings like every other resin setting.

- **It starts empty and reads "Same as the model".** No source gives a value or a ratio (the study), and the approved design forbids invented exposure values. Until you type a number, supports are lit as long as their model.
- **It shows the whole time, not the extra.** You type 3 s; beside it stands "1 s more than Exposure". The same number then means the same on every printer, and changing the model's time does not change the supports'. Vulcan works out the extra time that Anycubic's form wants (*my call*).
- It covers tips, trunks, braces, fins and the raft. Supports that are part of an imported file count as model, because the file does not tell them apart.

**Exposure of a model**, a setting of each model: "Same as the resin", or a number, beside which stands how much more or less than the resin it is. Several models chosen at once take one number. Its supports use Support exposure; if that is empty, they use the model's own time.

**Times per layer**, a setting of each machine, under Print file. It starts at "Automatic":

| Choice | Offered for | Automatic takes it for |
|---|---|---|
| Automatic | all | |
| One time only | all | `.goo`, `.prz`, older Anycubic, `.sl1` |
| Light again | `.ctb`, `.goo`, `.prz` | `.ctb` |
| Second picture | newer Anycubic | newer Anycubic |
| Darker grey | all | none |

Someone who knows their Elegoo can do it chooses Light again in their own machine profile, with the warning from section 3 beside it. A choice the file form cannot hold is greyed and says why. A later form of file adds a row here and nothing else for the person to learn.

**What it says when it cannot:**

- One time only: the bar counts Support exposure with the other settings that do not fit ("1 resin setting is not in .goo files"), and a typed time is marked "Not used": "This printer gives every part the same time."
- Three or more times, on Anycubic's way: the supports keep theirs first, then the models in turn. A model that loses its time says "This printer can use two times in a layer. The model *name* keeps the resin's time."
- Darker grey, two times on one grey: "Comes out the same as the model on this printer." or "... as another part ...".
- Vulcan has tried none of this on a printer. Once parts have different times, the note for untried printers shows, for the P1 Max too.

**Preview** tints what gets more light and lists the times of the layer: "2.0 s everything, then supports to 3.0 s", or with Darker grey "3.0 s everything, supports darker for 1.5 s". Print time counts every exposure. A slice that is out of date keeps showing the times and print time of the settings its file was written with.

## 5. The rule for each pixel

1. Each pixel gets one time. The model wins over supports. Where two models overlap, the longer time wins (*my call*: too little light is the worse fault).
2. **A pixel that holds any of the model is a model pixel,** also a grey one on the edge where a support joins. It keeps today's grey and gets the model's time. Without this, the joint would have a ring of pixels with too little light.
3. The times are sorted. The first picture is today's picture, lit for the shortest time. Each further picture holds only the pixels that need more, lit for the difference.

| | Support 3 s, model 2 s | Support 1.5 s, model 2 s |
|---|---|---|
| First picture | everything, 2 s | everything, 1.5 s |
| Second picture | supports without model pixels, 1 s | model pixels, 0.5 s |
| Model gets | 2 s | 2 s, in two parts |

Inferred: light in two parts cures like light in one. The study found no measurement. It matters only when supports get less.

**Bottom and transition layers get one time for everything,** by the numbers and times you set. The other times begin in the first layer after them. Transition layers step down to the time of the first picture. Three reasons: these layers already get far more light; some printers fade by themselves by counting layers, and a repeated height would upset the count; and Photon Workshop does the same, by its stated print time (*inferred* in the study). A raft that ends within them gets no extra time.

**Anycubic's own slicer leaves the overlap in:** a tip inside the model gets the extra time (*measured*, the study). Vulcan takes the model's pixels out of the second picture, as you asked. The form allows it.

## 6. How each file carries it

**`.ctb`, and `.goo`/`.prz` when switched on.** The layer's row comes twice with the same height. The second has its own picture, the added time and a lift of 0.1 mm, as UVtools writes it. The header counts rows, not heights. A layer without a second time has one row.

**Newer Anycubic (six machines).** As Photon Workshop writes it (*measured*): a folder `support_images/` with one picture per layer, `separate_support_img_enabled` true and the added seconds in `separate_support_exposure_delayed`. `layer_images/` and the layer list do not change. Unknown until a print: whether the printer takes these pictures in the form Vulcan writes (`.pw0Img`; Workshop writes `.pwszImg`), and from which firmware on.

Workshop adds the extra time to all 315 layers after the transition, also those with an empty support picture (*computed* from the numbers in the study). Vulcan's print time does the same.

**Older Anycubic and Prusa.** One exposure.

**Darker grey: the way for printers with one exposure in a layer** (22 older Anycubic, 2 Prusa, and `.goo` without Light again); every form of file offers it. The layer is lit once, for the longest time, and what needs less is drawn darker. Automatic never picks it, and it is marked as not tried, because grey does not cure in proportion (the study). One number of the resin, **Half-time grey**, says which grey hardens as much as white does in half the time. It starts at 202, the grey for half the light at the gamma of 3 that UVtools' dose model starts with. A file holds only some greys: the times shown are those of the greys it holds, and times that fall on one grey become one.

**What others offer:** Elegoo's Mars 5 Ultra has "Section-based Exposure" to find the best time [8]; its files are encrypted and Vulcan does not write them. Prusa's printers can make a calibration plate themselves: `calibrateRegions` and `calibrateTime` in `config.ini` make the printer copy one object into up to ten fields, each lit longer than the last (*read* in sla-fw, `project.py`). For Creality's, EPAX', Peopoly's, Phrozen's and QIDI's printers no way of the maker's own was found in the sources read.

**Forms Vulcan does not write that would matter** (counts from UVtools' definitions):

| Form | Printers | Why it matters |
|---|---|---|
| encrypted `.ctb` | 21, such as Elegoo Mars 3, Saturn 2, Saturn 4 Ultra, Phrozen 8K | allowed by UVtools. Left out by the approved design |
| G-code in a ZIP (`.zip`, `.cws`, `.jxs`, `.zcode`) | 25, such as Nova3D, Phrozen Shuffle and Transform | the only ones said to need no lift |
| `.ctb` 4 | 3: Elegoo Mars 2, Mars 2 Pro, UniFormation GKtwo | allowed. Left out in milestone 5 |
| Creality `.cxdlpv4` | 3 Halot | allowed |
| `.goo` version 5 | 1: Elegoo Jupiter 2 | allowed |

## 7. Calibration plates

**One command, "Exposure test".** Choose a model. Give the Shortest time, the Time step and the number of Copies (2 to 20). It makes linked copies, gives each its time, places them in order of their times and lays a flat tag in front of each. One undo entry. It works from the window, a script and MCP.

- After that they are normal models: change a time, remove one, slice again. The time is a setting of the model, not a step, because copies share their steps. Each copy and its tag are a group, such as "Test 2.5 s".
- The tag states the time the file gives its copy. It lies within the bottom layers, so it prints readable even where the copy's time is too short. Vulcan has no text shapes; the digits are built from seven bars each.
- It works where a layer can have many times: Light again and Darker grey. **On the P1 Max, with its second picture, it can test only two times at once.** The prompt says so, and a test with more is refused. So is one on a printer with one time, one whose times fall on one grey, and one whose copies do not all fit.
- Where the plate is lit again, eight copies mean eight exposures in a layer, so such a plate prints slowly. The command says the print time.

**Left out:** a library of test objects (bring your own model), Anycubic's test file with eight fixed copies, a plate of greys that finds Half-time grey, Prusa's own calibration, a time for painted areas, separate times for tips, raft or fins. None is in your words; each can be added later on the same base.

## 8. Approaches

| | A. One general list of exposures (my pick) | B. Supports only | C. A tool that changes a finished file |
|---|---|---|---|
| Idea | each height has a list of pictures and times; each file form writes the list its own way | a second picture for supports beside each layer | like UVtools: open the saved file, add exposures |
| Serves | supports, models with own times, calibration, later forms | supports | what can be found in pictures |
| Cost | the layer store, five writers and the readers learn "several per height" | about two thirds of A (*inferred*) | smallest |
| Against it | most work | calibration needs a second mechanism later | a finished file no longer knows what is support, so the model's time cannot be kept at the joint |

A, because both uses you named come from one mechanism, and because Anycubic's way and UVtools' way are then two ways to write one list.

## 9. Where it lives in the code

- **`vulcan-profile`:** `support_exposure` and `half_grey` among the resin settings, `times_in_layer` among the machine's.
- **`vulcan-graph`:** `exposure` on the model kind. The project version went up.
- **`vulcan-resin`:** `plan_times` says which time each part gets. A layer has one whole picture and later pictures of what needs more light; each form of file writes them its own way. `print_time_s` adds all exposures; `resin_ml` counts a height once.
- **`vulcan-geom`, `outlines.rs`:** the outlines say which solid and place each ring belongs to, so parts are drawn apart without cutting twice.
- **`vulcan-cmd`, `slice/input.rs`:** the times of the bodies are planned here. `SliceKey` holds their order, the greys and the first layer that can be split, not the seconds: changing 3 s to 4 s needs no new slice, unless the order changes.
- **Reading back:** `PrintFile` joins rows of one height and gives the brightest of them as the layer; the single exposures can be asked for. It reads `support_images/` too.
- **MCP:** `read_slice` lists the times and the way; `read_layer` can return one exposure.

Parts are drawn apart only when there is a second time. Otherwise slicing costs what it did without this.

## 10. How it is proven without a print

1. With no second time set, every form's file is the same, byte for byte, as before the change.
2. With one set, for more and for less: the sum of light on each model pixel is the model's time, on each support pixel the support's, and all pictures together give today's picture. Checked at a joint with grey edges.
3. Bottom and transition layers have one exposure each, with the times they have today.
4. Each file reads back with its heights, times and pictures. UVtools opens a `.ctb` and a `.goo` with repeated heights and shows the same.
5. The P1 Max file has the entries and settings of the owner's Workshop sample. Its pictures cannot be compared pixel by pixel, because the two programs build different supports.

**One print, in the last milestone, on the P1 Max:** a small supported part with a long extra time. Watch that the second picture is lit, and whether the plate moves between. **`.ctb` cannot be tried here;** ask people who own such a printer after the release.

**Cost in print time** at 2000 layers and 1 s more for supports (*computed* in the study): 0.6 h if only the light is added, 1.7 h with a 2 s rest between, up to 3.5 h where a printer makes its full lift.

**Place in the roadmap:** a milestone of its own after "Use and looks" and before filament. It changes the slice, the store and every resin writer, which "Use and looks" should not carry, and the filament work does not touch it.

## 11. The owner's decisions

**The answers of 2026-12-30:** 1 was left to the session, with two aims: as many printers as possible, and any part, not only supports. Chosen: **a**, both, by the printer, plus grey for the printers with one exposure in a layer; `.goo` keeps its switch, off at the start, since people report freezing and wrong heights. 2: starts as the model's time. 3: yes, the exposure test. 4: yes, a later milestone of its own. The questions as they were asked:

1. **Which way is the main one?** UVtools' way works on more machines than Anycubic's, but by UVtools' own rules on 26 of our 65, not on most, and not on your P1 Max.
   - **a. Both, chosen by the printer (recommended):** UVtools' way for `.ctb` printers, Anycubic's for its six newer machines. 32 of 65 work without a switch.
   - b. UVtools' way only: 26 of 65. Your P1 Max gives every part the same time.
   - c. As a, and also on by default for the nine `.goo` printers: 41 of 65, but people report freezing and wrong heights there.
2. **What should Support exposure start at?** You asked for a different time by default, but no source gives a number. **Recommended: it starts as "Same as the model"** and you type a number. Or name a number you trust, and it becomes the start value, marked untested.
3. **Do you want the calibration command in this size?** The approved design had dropped an exposure test; your new words bring calibration back. **Recommended: yes**, copies of your own model with rising times and number tags. On the P1 Max it can compare only two times at once. Its files also have a place for a test with a time per field (`rerf_function`). If Photon Workshop can save such a test for your printer, one sample file would show whether Vulcan can offer more there.
4. **Should Vulcan write G-code files in a ZIP later?** UVtools lists 25 printers that read them, and they are the only ones said to light a height twice without moving. **Recommended: a later milestone of its own**, not part of this one.

## Sources from the web, read on 2026-12-30

1. UVtools wiki, "Printer compability with per layer settings and advanced tools": https://github.com/sn4k3/UVtools/wiki/Printer-compability-with-per-layer-settings-and-advanced-tools
2. https://github.com/sn4k3/UVtools/issues/997 (the cause was not found)
3. https://github.com/sn4k3/UVtools/issues/1040
4. https://github.com/sn4k3/UVtools/discussions/489; the same in discussion 748 (2023)
5. https://github.com/sn4k3/UVtools/discussions/328
6. https://github.com/sn4k3/UVtools/issues/228
7. https://github.com/sn4k3/UVtools/discussions/519
8. https://www.elegoo.com/pages/elegoo-mars-5-series

In 4 and 7 the quoted words are the maintainer's; "[to]" mends a typing error.

## With the repairs of layers

A repair of the slice can add pixels under a loose piece ("Join gaps", `2026-12-30-print-checks-and-views-design.md`). Such a pixel belongs to the part whose piece it carries, and takes that part's exposure.
