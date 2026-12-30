# Exposure times for parts of a layer

**Question:** how can one print give supports (and other parts) their own exposure time, which printers and file formats can do it, and what does Vulcan need for it?

UVtools is read at commit `7793720ba646e36269a8b441dc0f35333fac9e69` (AGPL-3.0-only); its paths are written `UVtools.Core/...#Type.Member`. Other paths are Vulcan's. "(web summary)" means a page was read only as a tool's summary of it, so its wording is not quoted and needs a second look before it is relied on. "Inferred:" marks a conclusion that no source states. "Unverified:" marks what was not checked. Nothing here was run or printed.

## 1. Answers first

1. **The exact way to do what is asked** is two exposures of one layer height: one picture of everything for the shorter time, then a picture of only the part that needs longer for the rest of its time. It needs a printer that accepts two entries at one height and does not lift and rest between them in a way that spoils the print time. **No source shows that the Photon P1 Max does.** Reports for other Anycubic printers say their firmware lifts anyway (section 4).
2. **Supports that need LESS time than the model** can be done exactly in one picture, by greying the support-only pixels. This works in every format with grey pixels. Supports that need MORE cannot be done exactly this way (section 2).
3. **The newest Anycubic printers have their own way, and its form is known:** a second folder of pictures with the supports alone, and one extra time (section 4.1). **Anycubic's own slicer is reported to have "Enhanced Support Exposure" for the P1 Max** from Photon Workshop 4.3.0 (web summary). It adds time to the supports; it cannot take any away.
4. **UVtools has no tool that gives supports their own time.** It has ring-shaped double and phased exposure, a test-plate builder, and a tool that redraws supports in grey from a second, unsupported slice (section 3).
5. **Vulcan cannot tell supports from model when it draws a layer today.** The role is known where the bodies are read and dropped right after (section 8). Keeping it is a small change. Painted areas reach it only as the limit of a skin's texture (`Skin.paint`), not as a region that could get its own time.
6. **No source gives a support-to-model exposure ratio.** Do not build one in. The project rule is that no exposure value is invented (`docs/superpowers/specs/2026-12-22-vulcan-slicer-design.md:243`).
7. **"On by default" cannot yet be honest on the P1 Max.** Recommended: the support time is a resin value that starts empty (empty means the model's time), and it becomes active by default once the person enters it AND the file's way of holding it is known to work on that printer. The owner decides (section 10).
8. **Calibration plates** are best built from whole objects at different times. On Anycubic printers there is also a maker's test mode (R_E_R_F). The approved design removed "the exposure test builder" (same file, line 334); the new request reopens that.

## 2. Ways to give one part of a layer more light

| Way | How | Exact for model pixels? | Cost | Where it fails |
|---|---|---|---|---|
| A. Two or more exposures of one height | Each entry has its own picture and time; no lift between | Yes, both directions | One extra picture per layer; extra lit time; a full move and rest if the printer forces one | Printer lifts or rejects the file; format has no per-layer times |
| B. Grey in one picture | Support pixels drawn darker | Only when supports need less | None in time or wear | Grey is not linear; only part of the range cures; supports that need more would mean a longer global time and a greyed model |
| C. The maker's own feature | Anycubic "Enhanced Support Exposure"; other printers' section or partition exposure | Unknown | Unknown | Undocumented; one printer family |
| D. Own time for whole layers | Layers that hold only supports and raft get the support time | Yes (no model pixel is on them) | Only the extra lit time | Does nothing where supports stand beside the model |
| E. Thicker supports instead | Larger sizes in the support type | Yes | None | Larger marks; not an exposure feature |

**What a pixel gets when exposures overlap.** Inferred: doses at one place add, so a pixel lit for 2 s and then 1 s gets about 3 s. No source read checks this for two exposures with a gap. Cure depth is usually modelled as growing with the logarithm of the dose (https://superglobalcalculator.com/calculators/3d-printing/resin-exposure-time/, web summary), so 50 % more time does not mean 50 % thicker.

**Grey is not linear.** UVtools' wiki reports a 3 s test where flaws appear at grey 190 and nothing bonds at 160 (https://github.com/sn4k3/UVtools/wiki/Anti-aliasing). Its exposure finder models the dose of grey as `(grey/255)^3` by default (`UVtools.Core/Operations/OperationCalibrateExposureFinder.cs#CalculateBrightnessFactor`, gamma default in the same type). A projector study found cure depth rising with grey above a threshold (http://utw10945.utweb.utexas.edu/Manuscripts/2011/2011-21-Pan.pdf, web summary). So a grey value for "70 % of the time" must be measured, not calculated.

**Light bleeding and settling.** A longer exposure thickens edges and loses fine detail (https://ameralabs.com/blog/the-complete-resin-3d-printing-settings-guide-for-beginners/, web summary). No measurement of how much a longer support exposure widens a tip mark was found. How long the screen needs between two pictures was not found. UVtools sets a 2 s wait before the second exposure on G-code printers (`UVtools.Core/Operations/OperationDoubleExposure.cs`).

### 2.1 Way A, picture by picture

M = the model's pixels, U = the whole layer (model and supports together), S = U without M. tm = model time, ts = support time.

| Case | Exposure 1 | Exposure 2 | Model gets | Support-only gets |
|---|---|---|---|---|
| ts > tm | U for tm | S for ts - tm | tm | ts |
| ts < tm | U for ts | M for tm - ts | tm | ts |
| either, separate pictures | M for tm | S for ts | tm | ts |

The first two rows meet the owner's rule: where a support reaches into the model, those pixels are model pixels. The third lights the screen for tm + ts and is slower.

**Grey edge pixels** (inferred). Vulcan's edges are grey by covered share (`src/vulcan-resin/src/raster/scanline.rs:226-229`), optionally averaged over four cuts and blurred (`raster.rs:57-68`). A pixel partly model and partly support is greyer in U than in M. To give model pixels exactly what they would get alone:

- ts > tm: exposure 1 takes the grey of M wherever M is not zero, and the grey of U elsewhere; exposure 2 holds the grey of U only where M is zero.
- ts < tm: exposure 1 takes U; exposure 2 takes M. A model edge pixel then gets ts at U's grey plus (tm - ts) at M's grey, slightly more than tm at M's grey.

The other choice is to leave U as it is today (the union) and accept that pixels on the joint get a little more than the model alone would. Both differ only on the outline of the joint.

### 2.2 Way B, the grey way

- Supports need less: global time = tm; model pixels stay as they are; support-only pixels are scaled down. The model is exact.
- Supports need more: global time = ts; model pixels are scaled down to make up for it. Every model pixel is then grey, so the model's cure rests on an unmeasured grey curve. This breaks "it should use the model's exposure time" in spirit. Not recommended.

## 3. What UVtools does

| Tool (`UVtools.Core/Operations/`) | What the person sets | What it writes | Limits, defaults | Zone chosen by |
|---|---|---|---|---|
| `OperationDoubleExposure` | Two exposures, erosion per exposure, overlap | Each layer twice at one height: an eroded core, then a ring | Refused unless the format can repeat a height, set lift and set exposure; refused if heights already repeat; default range bottom layers; G-code: lift 0 and 2 s wait, else lift 0.1 mm | Erosion |
| `OperationPhasedExposure` | Two or more phases, each time and erosion | One entry per phase at one height, rings | Same refusal; times 0 to 1000 s | Erosion |
| `OperationCalibrateExposureFinder` | Features, layer heights, time table or grey list | Test objects; see section 7 | Multiple exposures turned off if the format has no per-layer times | Its own objects |
| `OperationRedrawModel` ("Redraw model/supports") | A second file sliced without supports; grey value (default 220); contact points only (default on) | Same layers with support pixels, or contact points, set to the darker of their value and the grey | Says the person must find the combination or supports can fail | Difference of the two files |
| `OperationPixelArithmetic`, `OperationPixelDimming`, `OperationMask` | Operator or pattern, grey | Changed pixels; no times | Dimming default 127 | Region, mask, or model surface and walls; no "supports" area |
| `OperationLayerArithmetic`, `OperationLayerImport`, `OperationLayerClone` | Layer operations (union, subtract, ...), keep same height | Layers; no times of their own | | Layer ranges |
| `OperationFadeExposureTime` | From and to times over a layer range | Per-layer times | Needs per-layer times | Layers |
| `OperationCalibrateGrayscale` | Grey 175 to 255 in 10 steps | One exposure; labels convert grey to time linearly | | Its own ring |
| `OperationCalibrateStressTower` | Printer test | One exposure | | |

The same-height tools give the second entry a layer thickness of 0 (`UVtools.Core/Layers/Layer.cs#RelativePositionZ`) and a lift by `FileFormat.cs#SetLiftForSamePositionedLayers`.

**What could be taken over** (both AGPL-3.0, so code may be reused with attribution): the order of the two entries and the settings UVtools gives the second one; the fields it writes per format (`UVtools.Core/FileFormats/`); the test-object shapes and labels of the exposure finder. The zone logic itself does not help: Vulcan can draw supports and model from geometry, which is exact, where UVtools must compare two files.

**UVtools' own caution.** `FileFormat#IsPerLayerSettingsAllowed` with the default mode refuses per-layer settings, and so double and phased exposure, for Anycubic files, Anycubic ZIP files (`.pwsz`, `.pp1m`), `.goo` and `.phz` (`UVtools.Core/CoreSettings.cs`, `PerLayerSettingsProblematicFileFormats`). Older Anycubic files also refuse a repeated height (`FileFormats/AnycubicFile.cs#CanUseSameLayerPositionZ`). A user can override the mode.

## 4. What the formats can hold, and what printers do

| File | Per-layer exposure | Per-layer lift | Per-layer rests | Repeated height in the format | Known printer behaviour |
|---|---|---|---|---|---|
| `.pp1m`, `.pwsz` family | yes (`layers_controller.conf`) | height and speed, one stage | no | a height and a thickness per row; 0 is what UVtools writes for a repeat | see below |
| Older Anycubic 1, 515-518 | yes (32-byte layer row) | height and speed | no | UVtools refuses it | Anycubic firmware reported to lift anyway |
| `.goo` | yes, all moves | yes | yes | a height per layer | UVtools refuses by default; not checked on a printer |
| plain `.ctb` 2 | exposure and pause in the row; UVtools offers no per-layer setting | no | pause only | a height per layer | not checked |
| plain `.ctb` 3 | yes | yes | one pause | a height per layer | UVtools allows double exposure; not checked on a printer |
| encrypted `.ctb` 4/5 (Vulcan does not write it) | yes | yes | yes | a height per layer | same |
| `.sl1` | no | no | no | no | printer uses its own settings |

Sources: `UVtools.Core/FileFormats/{AnycubicZipFile,AnycubicFile,GooFile,ChituboxFile,CTBEncryptedFile,SL1File}.cs`, their `PrintParameterPerLayerModifiers`.

**Format holds versus printer does.** A file row with a time does not show that the firmware reads it. A same-height entry needs a third thing: a lift of 0 must be obeyed. Reports:

- Maintainer of UVtools on a Photon Mono SE: the printer lifted between same-height entries, adding hours; lift 0 works "only" on G-code printers, and firmware limits the lift to a range (https://github.com/sn4k3/UVtools/issues/228, web summary).
- The same answer for Anycubic printers in https://github.com/sn4k3/UVtools/discussions/489, https://github.com/sn4k3/UVtools/discussions/519 and https://github.com/sn4k3/UVtools/discussions/748 (web summaries); the advice there is grey instead.
- Photon Mono X: per-layer times work after the bottom and transition layers; one user says same heights fail there, another that they work with no bottom layers (https://github.com/sn4k3/UVtools/discussions/328, web summary). The reports conflict.

### 4.1 The Photon P1 Max

**Nothing found settles it.** No report was found of a P1 Max given a repeated height, a lift of 0, or a test of per-layer times.

- UVtools issue 1176 reports a P1 Max print that stopped at a layer count taken from the wrong profile (https://github.com/sn4k3/UVtools/issues/1176, web summary). It shows the printer reads more than the pictures, not which values.
- **The settings file that Photon Workshop (build of 2026-12-22) installs for the P1 Max holds `separate_support_exposure_delayed` in every resin profile,** 0.0 in each (*read*). The profiles of the Photon P1, Mono 4, Mono 4 Ultra, M7, M7 Pro and M7 Max hold it too; the other machines' do not. Inferred: it is the extra time for supports, in seconds, that "Enhanced Support Exposure" sets, and the printer lights them after the rest of the layer. It does: see below.
- `slice_extpara` has a field `separate_support_exposure_delayed` (`UVtools.Core/FileFormats/AnycubicZipFile.cs`, not used by any UVtools operation). Its meaning is unknown; a format note has only seen 0 (https://gist.github.com/Xaymar/26efa376cd39b33a078d0e42895c0b05, web summary). Vulcan writes 0.
- `lcd_function.json` holds an RERF block with a list of partition exposures (`AnycubicZipFile.cs#LcdRerfFunction`): the format family has exposure by screen region. Unverified: whether it can follow a shape; the names suggest fixed parts of the plate.
- The same format note says an exposure of 0 or lower is not allowed and an odd layer thickness can drive the plate into the vat (web summary). A repeated-height test must be watched with a hand on the stop.
- Photon Workshop 4.3.0: "Enhanced Support Exposure" added for the P1 Max (https://wiki.anycubic.com/en/software-and-app-pws-update-log, search summary only; the page itself could not be read, and no date or description was seen).
- Chitubox: per-object exposure time is "not supported currently"; its workaround is grey per object (https://docs.chitubox.com/en-US/chitubox/latest/export, web summary).
- **Vulcan's per-layer list is the one Chitubox writes.** Two Chitubox files for the P1 Max, both made with bottom and transition layers, hold `use_indivi_layerpara` 0, the number of transition layers and a list whose exposures fall from layer to layer (*read*), as Vulcan's do (`layers_controller` in `src/vulcan-resin/src/print/settings.rs`). UVtools sets the switch to 1 when layers differ. So transition layers are stored as in files the printer is known to print; whether free per-layer times need the switch is open.

**How Photon Workshop writes it** (*measured* on 2026-12-30: one small part with automatic supports, sliced for the P1 Max by the build named in its files as Slicer 4.3, once with Enhanced Support Exposure off and once on with 10 s; the two files were compared entry by entry)

- With it on, the resin's `slice_extpara` holds `separate_support_img_enabled` true and `separate_support_exposure_delayed` 10.0. Off, they are false and 0.0.
- A second folder `support_images/` holds one picture for every layer, `layer_0` to the last, in the same form as `layer_images/` (`.pwszImg`, outlines). Above the last support they are empty.
- `layer_images/` does not change by a byte: its pictures still hold model and supports together. `layers_controller.conf` does not change either. So the layer is lit as always, and then the support picture alone for the extra time. That the printer does it in this order is inferred from the name "delayed" and from the time below.
- The stated print time grows by 3150 s, which is 315 times 10 s. The job has 340 layers, 10 bottom and 15 transition layers. Inferred: the extra time is not given in bottom and transition layers. 318 support pictures are not empty, so counting pictures does not explain the number.
- **The model is not taken out of the support pictures.** Where a tip reaches into the model, that spot is in both pictures and gets the extra time (drawn from the outlines of six layers). The owner's rule, model time wins, asks for support pictures without the model's pixels. The form allows that.
- The raft is in the support pictures from the first layer.
- Open: whether the printer takes `.pw0Img` pictures in `support_images/`, which is the form Vulcan writes for layers; from which firmware on it reads the folder; whether it can lift between the two. Only supports with more time fit this way, since the value adds.

**If a print is ever needed** (the project waits with test prints until the last milestone): one small supported part with a long extra time, watching whether the plate moves between the two exposures.

## 5. Other slicers

| Program | What it offers | Source (web summaries) |
|---|---|---|
| Anycubic Photon Workshop | "Enhanced Support Exposure" (4.3.0, P1 Max); an R_E_R_F calibration under Help | section 4.1; https://3dwork.io/en/anycubic-photon-p1-max-review/ |
| Formlabs PreForm (own printers) | "Supports Fill Exposure" as a dose, "to change the stiffness of your supports"; a separate touchpoint boundary setting; no defaults listed | https://formlabs.com/support/Using-the-Print-Settings-Editor/ |
| Elegoo Mars 5 Ultra | "Section-based Exposure": a time per section of a print; supports not mentioned | https://www.elegoo.com/pages/elegoo-mars-5-series |
| Chitubox | no per-object time; grey per object 0-255 | https://docs.chitubox.com/en-US/chitubox-basic/latest/ui-and-features/configure-print-parameters |
| Lychee | no built-in multi-exposure or support time found (search, not exhaustive) | https://doc.mango3d.io/doc/j3d-tech-s-guide-to-resin-printing/printer-calibration/slice-and-export-test-files/ |
| PrusaSlicer | asked for per-object exposure by extra layers without lift; closed as inactive, not built | https://github.com/prusa3d/PrusaSlicer/issues/8153 |
| NanoDLP | per-layer time formulas; no per-zone time found | https://www.nanodlp.com/forum |
| Voxeldance Tango | no support time setting found | https://voxeldance.com/newsinfo/23102710.html |

Chitubox Pro: no support time setting could be confirmed.

**Bottom layers, raft and tips in these.** UVtools' double exposure has separate settings for bottom and normal layers and no notion of a raft. Its redraw tool can grey only contact points. Formlabs sets touchpoints apart from support fill. No other description of raft or tip treatment was found.

## 6. Does a longer exposure help supports?

- Longer exposure makes supports stronger and thicker and loses fine detail; thicker supports allow shorter exposure but leave larger marks; thin ones need longer (https://ameralabs.com/blog/the-complete-resin-3d-printing-settings-guide-for-beginners/, web summary).
- If supports fail, a slight increase of exposure is advised (https://www.fauxhammer.com/featured/how-to-set-up-dial-in-your-resin-printer-why-perfect-exposure-is-often-the-worst-exposure/, web summary). This is for the whole print.
- A support test found tip size and count matter for failures and marks, with tips about 0.3 to 0.6 mm; it did not vary exposure (https://ameralabs.com/blog/experiment-3d-printing-supports/, web summary).
- **Not found:** a measurement of support breaking strength against exposure, of tip mark size against exposure, or a suggested support-to-model ratio. Anycubic's P1 Max defaults are about 2 s (https://store.anycubic.com/blogs/news/resin-settings-for-anycubic-3d-printers, search summary) with no separate support value.
- **Light from a tip into the model** (inferred): where the tip is inside the model the rule already gives model time. Just outside, the support-only picture lies against the model's skin, so its bleed lands there. The longer ts, the more.

## 7. Calibration files

| What people print | Layout | Time | Source |
|---|---|---|---|
| R_E_R_F (Anycubic) | one plate, 8 copies, each with a step more exposure; the printer knows the file by name; test files `TEST.pp1m` and `R_E_R_F.pp1m` ship from the maker | not found | https://anycubicguide.com/posts/anycubic-resin-exposure-time-settings-explained/ (community), https://wiki.anycubic.com/en/resin-3d-printer/anycubic-photon-p1-max (summary) |
| Prusa SL1 calibration | objects on one plate, each with a set step (suggested 1 s SL1S, 3 s SL1), its time built into the model from the fourth layer | not stated | https://help.prusa3d.com/article/resin-calibration-sl1-sl1s_112182 |
| AmeraLabs Town | one exposure per print; gaps, pillars, checkerboard | about 30-60 min | https://ameralabs.com/blog/town-calibration-part/ |
| Cones of Calibration | one exposure per print; cones that should and should not print | about 30-45 min | https://makers101.com/cones-of-calibration/ |
| UVtools exposure finder | generated plate of objects: stairs, holes, bars, bullseyes, text; each labelled with layer height and both times | | `OperationCalibrateExposureFinder` |

How the UVtools finder makes several times on one plate: each object with another time is its own entry at the same height with only that object, so the pictures do not overlap; base layers can be merged into one exposure; without same-height support it offers grey per object instead (one exposure, label shows the calculated time). It can also copy the person's own model across the plate.

Which matter to a home user (inferred): finding the model time for a new resin first; finding the support time only if supports fail at that time. A grey-per-object plate needs no printer feature but shows grey, not time.

## 8. Where Vulcan stands

**What exists.**

- `PrintSettings` (`src/vulcan-resin/src/print.rs:135`): model, bottom and transition values; `Moves` for bottom and normal layers. `exposure_of_layer_s` and `moves_of_layer` give each layer's values (`estimate.rs:13-32`).
- Writers already put a time per layer: `.pp1m` (`print/settings.rs`, `layers_controller`), older Anycubic (`anycubic.rs:148-161`, with a per-layer mark, `anycubic.rs:195-222`), `.ctb` 3 (`ctb.rs:133-134`, mark at `ctb.rs:252`), `.goo` (`goo.rs:189-190,215-226`).
- A way to say what a format cannot hold: `Holds` (`print/form.rs:41`) and `narrowed_to` with `LeftOut` (`print/narrow.rs`). A new "no second exposure" fits there.
- Profiles define `exposure` and `bottom_exposure` (`src/vulcan-profile/src/fields.rs:443-475`); there is no support time.

**Can the slicer tell parts apart?**

- Supports: the Supports step makes one extra body with `BodyRole::Support` (`src/vulcan-ops/src/supports.rs:317-334`). It holds tips, braces, fins and raft together (`src/vulcan-support/src/mesher.rs:131-179`). `src/vulcan-cmd/src/slice/input.rs:376-385` keeps only its colour; the slicer's `Body` and `Solid` (`input.rs:47-54,132-138`) carry no role. `CutPlan::outlines` puts all solids into one set of rings (`src/vulcan-geom/src/outlines.rs:145`).
- So it needs: the role carried into `Solid` (and into the test that merges equal meshes, `input.rs:554-585`), and two drawings per layer, the model alone and everything. Raft, fins and tips can be told apart only if the support mesh is split further.
- Imported models that already have supports in the mesh cannot be told apart (role `Part`).
- Painted areas: the Supports step reads paint to place supports (`supports.rs:166,200`), and a skin can be limited to a painted area; no painted area reaches the slicer as a region with a time of its own.
- Models on one plate: `Prepared.owners` already maps each placed solid to its model (`input.rs:119`), which a per-model time (calibration) can use.

**What assumes one picture per height.**

| Place | Assumption |
|---|---|
| `vulcan-cmd/src/slice/run.rs` `drawn`, `Writer` | one `LayerRuns` and one packed picture per layer index |
| `print/layers.rs` `LayerFile`, `Layers` | one code and one `LayerFacts` per layer |
| `estimate.rs:40` `print_time_s` | count of layers times exposure, rests, moves |
| `estimate.rs:68` `resin_ml` | sums every layer's area: a second entry would count resin twice |
| `print/settings.rs`, `scene.rs`, `anycubic.rs` (and its version 518 sub-layer table), `ctb.rs:133`, `goo.rs:219` | height = index times layer height |
| `print/reader.rs:87-103`, `compare.rs` | entry number = layer number |
| `anycubic.rs` `most_bytes` (4 GiB) | extra pictures count against it |
| Layer preview (`SeenLayer`, `z_mm` in `slice/run.rs`) | one picture per height; needs a way to show both |
| Island, cup and pocket checks (`vulcan-cmd/src/checks.rs`, `vulcan-resin/src/checks.rs`) | draw from geometry themselves; inferred: unaffected while the two exposures together cover what is drawn today |

`LayerRuns` has no subtract or combine-two-pictures operation yet (`raster/runs.rs` has `mean` and `at_least`).

## 9. By default, and on printers that cannot

**Cost on a usual supported model** (computed, inferred). Anycubic's P1 Max factory profile as recorded in `docs/research/resin-formats-and-practice.md`: 0.05 mm, 2 s, lift 5 mm at 3 mm/s, 2 s light-off. Assume equal speed down, supports on all of 2000 layers (the worst case), ts = 3 s. Today: 2 + 3.3 s moving + 2 s = 7.3 s a layer, 4.1 h.

| What the printer does for the second exposure | Added per layer | Added to print |
|---|---|---|
| nothing but lights it | 1 s | 0.6 h (+14 %) |
| adds a 2 s rest, no lift | 3 s | 1.7 h (+41 %) |
| full lift and rest | 6.3 s | 3.5 h (+86 %) |

With the ts < tm grey way the added time is zero.

**Screen wear** (inferred). Mono screens are advertised at about 2000 lit hours (https://www.liqcreate.com/supportarticles/monochrome-rgb-lcd-screen-resin/, search summary). The extra lit time is ts - tm per supported layer: at 2 s and 3 s, half as much again on those layers, although only support pixels are open during it. Unverified: whether the light or the LCD pixels wear first.

**When the file or printer cannot do it.**

| Target | Recommended behaviour |
|---|---|
| `.sl1`, `.ctb` 2 | one exposure; say in the Profiles window and at Save that the support time is not written |
| Older Anycubic | same; reports say the firmware lifts anyway |
| `.goo`, `.ctb` 3 | two exposures only if a user of that printer confirms; files for them are untried on printers |
| `.pp1m` | hold back until section 4.1 is settled |
| Any format, ts < tm | the grey way works, with a measured grey value; say that it is grey, not time |

Way D (own time for layers that hold no model) is exact on every format with per-layer times that the printer obeys, and can be the fallback. It only reaches the layers under the model, and bottom layers already have their longer time.

**Raft and bottom layers** (recommendation). In bottom and transition layers give the whole layer the bottom time; the support time starts after them. Above them, a raft, fins and tips are supports. Where a tip reaches into the model, the model's time wins (the owner's rule).

**Starting ratio.** None is sourced. Start with the field empty; the person finds the value with a test plate.

## 10. Open questions

| Question | Who settles it | Recommendation |
|---|---|---|
| Does the printer take `.pw0Img` pictures in `support_images/`? | a print, or a file of another program that does it | write the form the layers have; list it for the test print |
| Does the P1 Max accept two entries at one height without lifting? | test print (last milestone), only if the above does not answer | do not ship way A for `.pp1m` as default before it |
| Do free per-layer times on the P1 Max need `use_indivi_layerpara` 1? | a print, only if the printer's own support exposure does not serve | leave the switch as Chitubox writes it until then |
| Should the default be on with no value entered? | owner | on, but empty value = model time |
| Should supports with LESS time ship first, by grey? | owner | only if wanted; the owner's use case is longer |
| Calibration builder back in scope? | owner | yes if asked; per-object times need the same mechanism as supports |
| Are raft and fins "supports"? | owner | yes above the bottom layers |

## 11. Not checked

- Nothing was run or printed. Of print files only the settings of Chitubox files for the P1 Max were read.
- UVtools: the sub-layer tables of `AnycubicFile.cs`, `GooV5File`, and the window code were not read.
- Elegoo, Phrozen and Chitubox Pro firmware or release notes were not searched through.
- The Anycubic update log, and pages marked "(web summary)", were not read in their own words.
- Vulcan: the window code of the layer preview and `compare.rs` were not read in full.

## Decisions made while writing

- One file, written once, as the brief names one.
- "Supports" means the whole support body (tips, braces, fins, raft), since that is what the slicer could keep apart first.
- The P1 Max numbers use the factory profile, not any person's settings, and the same speed up and down.
- No ratio is proposed, because none was sourced.
