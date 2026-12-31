# Vulcan Slicer: deferred work and open bugs

Remove an entry when it is done.

## Bugs

- **A downloaded hollow model that cuts with its drain holes already in the file leaves its inside standing in the hole it cuts,** held by pins where the drain holes are. Only the Hollow and Drain holes steps made in Vulcan are left out of the cutter.
- **A hand-made project file can hang the program.** Steps or groups that refer to each other in a loop are not refused when the file is opened. Vulcan never writes such a file.
- **An opened step that is frozen shows no triangle count and no time** until it is worked out again.
- **Three commands are offered when they cannot run:** "Ungroup", "Replace file" and "Fold" are not greyed when the selection does not allow them. The last two say why after the click; "Ungroup" does nothing.
- **Opening the graphics card can hang on Windows with an NVIDIA card.** The graphics tests stopped for good in 4 of about 440 runs that ran one at a time, and in none of 756 that ran six at a time. The stuck call is Direct3D 12 device creation inside the NVIDIA driver, in a debug build. The cause is not known. The tests of the 3D view, while each opened a device of its own, stopped for good 3 times in about 45 runs at six at a time; with one shared device, in none of 91. Whether Vulcan itself can hang this way when it starts has not been measured.
- **Tests have crashed twice on Linux and hung once on Windows while several graphics devices opened at once.** On Windows the stacks showed the graphics driver blocking itself: one thread ended its OpenGL while another opened Vulkan. Vulcan now opens OpenGL only where nothing newer is there, and the tests open their devices in turn. Whether the Linux crashes had the same cause is not known; the next one needs a reading of its stacks.
- **Closing can be slow on Windows after a slice.** Vulcan frees the graphics device that drew the preview pictures of the print file. That took 0.1 to 0.5 seconds on a calm machine and up to 27 seconds when Windows was stalling other programs too. Nothing is lost by it: the project and the recovery copy are written before.
- **Ctrl+C while `vulcan serve` is still opening a project** ends it the way a crash would.
- **An import that ends while a handle is dragged splits the drag** into two history entries, so Esc takes back only the second part.
- **A Place step with a pivot set by hand can shift the model** when an earlier step is turned. The axis and the angle are right.
- **Saving can fail on Windows when another program holds the fresh file.** Vulcan writes a new file beside the old one and renames it; a virus scanner or the search index can have it open at that moment, and the rename is refused with "used by another process". Seen in the tests of model files on 2026-12-25: six failed in one run and none in the next three. Vulcan does not try a second time.
- **The tests leave folders behind** in the system's temporary directory, eight or more per full run.

## Resin slicing

- **Opening a saved print file in Photon Workshop** has not been tried. UVtools reads it.
- **Slicing the large job takes 24 of its 33 to 41 s** (11.7 million triangles, 2,829 layers, from STL to saved file, three runs, 2026-12-24, on a computer two thirds busy; the target is 82 s). Earlier readings of the parts, one by one, added up to 14.5 s. Measure again on a quiet computer.
- **Vulcan's print time is about 8 % longer than the other slicer states** for the same job (three models at 0.05 mm, 2026-12-26). The cause is not known.
- **Parts that cut holes in a 3MF or AMF file are not used.** The import says how many. The Subtract step could take them.
- **Copies are exported as separate meshes,** so a 3MF file does not keep that they are copies.
- **A profile brought back by a failed move to the recycle bin** shows again at the next start.
- **A model colour changed after slicing leaves the old colour in the pictures of the Summary.** The saved file has the new one.
- **The issue checks take about 1.2 times as long as before the kinds overhang, bounds and height joined them.**

## Printers and print files

- **Opening files of other slicers has low priority,** as you said on 2026-12-31. What works today stays. Later: a print file another slicer made becomes a model like any other, and print files saved by Photon Workshop for the newest Anycubic printers can be read.
- **No print file of Vulcan has been tried on a printer yet.** Those for the Photon P1 Max were compared with files of another slicer, those for nine more printers opened with UVtools. Whether the machine names inside them match what other programs write is not checked either; an import that finds no machine of that name keeps the name as it is.
- **The built-in machines added with the other formats have a layer height range of our own,** 0.01 to 0.2 mm, not the maker's.
- **A Prusa SL1 lights only the first layer at the full bottom exposure,** by its own program. A job with many bottom layers gets less light at the bottom there than it asks for. The Profiles window says so; whether prints hold on the plate needs the printer.
- **An `.sl1` file asks for the fast tilt on every layer,** where PrusaSlicer asks for the slow one on faded and large layers.
- **Which of the two way-down speeds comes first in the newest Anycubic files is not certain.** Vulcan follows a file at hand; UVtools reads them the other way round.
- **Print files saved by Anycubic's Photon Workshop for its newest printers cannot be read:** it stores the layers as outlines (`.pwszImg`). Vulcan reads those of other slicers, which hold pictures (`.pw0Img`).
- **A `.goo` file without a second lift states the second lift speed of the resin, which can be 0.** Whether a printer that estimates time divides by it is not known.
- **A `.goo` file in its light-off delay mode reads back with no rests,** so settings taken from such a file of another program lack the delay.
- **A job just under 4 GB in an older Anycubic or `.ctb` file can fail late** saying that the file could not be used instead of "larger than its format allows": the check counts the layers only.
- **After another machine is picked, the old layer in Preview is drawn with the new machine's pixel shape** until the plate is sliced again.
- **Not built:** `.ctb` version 4 (Elegoo Mars 2 and 2 Pro, UniFormation GKtwo), `.photon` and `.cbddlp` (the first Anycubic Photon), and light power as a resin setting.

## Changing the shape

- **Gaps, plug sizes, drain holes and skins are not tried in real resin.** Test prints settle them.
- **A hole with a clearance can be up to 0.25 mm wider than asked round a very large cutter,** and the step says so. It is never narrower.
- **Hollowing, joining or cutting a file of many thousand separate shells takes very long.** The large job has 24,495 of them, because its supports are in the file. Hollowing it was stopped after 17 minutes on six processors, nearly all of it on one; [Stop] ends it at once. Joining many shells at a time instead of one after the other would help.
- **Hollowing a model of 2.3 million triangles took 15.9 s on a busy computer** (one run, 2026-12-26; the goal is 10 s). Models of 23,000 and 78,000 triangles took 1.0 and 0.8 s (goal 3 s). Measure again on a quiet computer.
- **A cutter that has another shape step after its Hollow step cuts as a hollow body,** and leaves its core standing in the hole.
- **A message about a cutter that also cuts another part shows from the first moment of a drag,** not at its end.
- **Paint is hard to see on a selected model,** because both are orange, and so is a drill hole seen from straight above.
- **Two controls are named "Cut":** the tool in the 3D view and its button.
- **Choosing "both" again after one half of a cut was deleted makes no new half.**

## Resin supports

- **A change by hand to a support that a rule placed can move to a neighbour** when the rules run again, as after a tilt or a changed spacing. It shows as moved, with the distance, until it is confirmed.
- **A speck of the model's own ceiling can be listed as an island.** A strip thinner than a pixel at its ends looks loose for one layer, though it is joined. Seen once: 0.02 mm² on a tilted test model.
- **A sliver of a foot, less than 0.1 mm wide, can still hang past an edge,** because the ground is checked in eight places round the end of the foot.
- **Small helpers stand in several places:** whether a step is on, the support types a model knows, the names of support shapes, and test shapes. One of each would do.
- **Tip strength by height is not built:** every tip of a type is as strong at the bottom of a tall model as at its top.
- **Sizes, spacing, peel force and suction limits are not calibrated.** Test prints settle them.
- **A few trunks stand nearer to the model than their own radius** (3 of 816 on one test model, 23 of 4,479 on the large job). None crosses the model.
- **Our supports have not been compared with another slicer's.** No file at hand holds supports made by the same rules. What is shown is that a supported model and its exported copy give the same number of layers and the same resin.
- **Supports made by hand are not checked for islands and cups** when the Supports step is off or deleted.
- **After a check that failed, the islands of the earlier shape stay in the list,** below the line that says the check failed.
- **Supports after a frozen step can be marked as made by an older version** though nothing they depend on changed. They stay as they are until "Update" is pressed.
- **Two identical supported models can end up with the same supports** when only one of them was worked out again after an update.
- **"Support" lifts a model whose Supports step is switched off.** The support itself is added, but the Edit supports step then holds the model 5 mm above the plate. Keeping it down needs a lift setting on Edit supports, or the button must switch the step on again.
- **A sharp spike that stands on the plate can be listed as an island** at the layer where it first holds enough cured pixels.
- **Two issues of one kind nearer than 0.1 mm to each other share a key but for a number,** so the choice or a hidden one can pass to its neighbour after a new check.
- **"Support" on an island can leave an overhang on the same block,** which shows in the next check.
- **"Attach" joins an island only to a piece straight below it with at most two empty layers between,** as UVtools does.

## Support fins

- **Undoing a drawn fin can leave a neighbouring fin of a rule chosen** when the fins stand about 6 mm or more apart. Delete would then take that one; one undo brings it back.
- **Sizes of fins, the gap of their tines and fins with tines off are not tried in real resin.** A joined edge may tear the model, and a small gap may fill with half-cured resin. Test prints settle them.
- **A strip bent by up to about 2 mm along its length can get a straight fin,** which lies beside its curve.
- **A sloped strip about 5 to 6 mm wide can get no fin at a spacing under 3.3 mm,** since rows across it are too short. Trees hold it. Worked out, not tried.
- **Fins under a tall overhang use much more resin than trees:** on one test model 104 ml instead of 31 ml, since each fin is a full wall down to its foot.
- **Lines of fins can zigzag on curved surfaces.**
- **A wall keeps its distance from the model up to the start of its narrow head only,** so a lip that hangs beside it higher up can stand nearer than the type's Distance from model.
- **Moving or mirroring a curved fin that a rule placed makes it straight.**
- **The faint fin can lag the pointer on a large model:** the slowest try took 40 ms on a model of 2.25 million triangles (median 1.8 ms; the goal is 16 ms).
- **Fitting the foot strips of fins cannot be stopped** (`fins::settle_feet` takes no `TaskContext`), and its time on many fins is not measured.

## Use and looks

- **In a Rules panel narrower than about 170 points some fields reach past the edge:** "Lift", "Raft thickness", "Braces from" and "Layer read".
- **The import dialog names its file kinds by a row of over thirty endings.**
- **With shape Fin, the hint of "Fin to fin" speaks of tips.**
- **The handles of a fin do not light up under the pointer,** and one hidden by the model gives no sign that it can be taken.
- **The mark "not in file" also stands on resin settings that a format holds in changed form,** such as rests added into one pause.
- **A resin trap smaller than one dot of the screen is not coloured in the layer picture** until it is zoomed in. The list names it.
- **With "Skip empty" on and empty layers near the plate, the colours by layer kind and the lift bands of the peel graph sit a few layers off.** Only a model that floats above the plate meets this.
- **A model file that cannot be read while slicing is reported as "Could not save",** though nothing was being saved.
- **"Drain" on a shut hollow can turn it into a suction cup,** since one hole lets the resin out but no air in below it. The next check lists the cup with its own remedy.
- **The peel graph and its colours are estimates.** They are not calibrated for any printer or resin.
- **X-ray has been timed on one strong graphics card only** (0.7 ms a picture with 2.2 million triangles).

## Outside control

- **An error about a setting names its type, not the word to write:** it says `ref_list` where the call needs `{"refs": [5]}`. `list_commands` shows the right form for every setting.
- **A drawn fin that is not found again reads as `no_support`** over control, the word used for a tip.

## Not proven

- Dropping files from the file manager onto the window. The code path is the same as for Import, but no real drop has been tried.
- The window on macOS and Linux. The tests run there; nobody has used it there.
- Saving a print file through the system's file dialog with a printer other than the Photon P1 Max. The window was driven without the dialog.
- A test model of 2.25 million triangles has 125 pieces that start in the air under its supports, with fins or without. The island check lists none of them. It leaves out pieces under 0.01 mm², which may be why; their sizes were not measured.
