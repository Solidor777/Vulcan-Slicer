# Vulcan Slicer: deferred work and open bugs

Remove an entry when it is done.

## Bugs

- **A downloaded hollow model that cuts with its drain holes already in the file leaves its inside standing in the hole it cuts,** held by pins where the drain holes are. Only the Hollow and Drain holes steps made in Vulcan are left out of the cutter.
- **A hand-made project file can hang the program.** Steps or groups that refer to each other in a loop are not refused when the file is opened. Vulcan never writes such a file.
- **An opened step that is frozen shows no triangle count and no time** until it is worked out again.
- **Three commands are offered when they cannot run:** "Ungroup", "Replace file" and "Fold" are not greyed when the selection does not allow them. The last two say why after the click; "Ungroup" does nothing.
- **Opening the graphics card can hang on Windows with an NVIDIA card.** The graphics tests stopped for good in 4 of about 440 runs that ran one at a time, and in none of 756 that ran six at a time. The stuck call is Direct3D 12 device creation inside the NVIDIA driver, in a debug build. The cause is not known. The tests of the 3D view, while each opened a device of its own, stopped for good 3 times in about 45 runs at six at a time; with one shared device, in none of 91. Whether Vulcan itself can hang this way when it starts has not been measured.
- **The tests of the 3D view crashed once on Linux** with a memory fault, on a computer that draws in software, while several of them opened a graphics device at once. The next run passed. They share one device now. Whether that was the cause is not known; a second such crash needs a reading of its stacks.
- **Closing can be slow on Windows after a slice.** Vulcan frees the graphics device that drew the preview pictures of the print file. That took 0.1 to 0.5 seconds on a calm machine and up to 27 seconds when Windows was stalling other programs too. Nothing is lost by it: the project and the recovery copy are written before.
- **Ctrl+C while `vulcan serve` is still opening a project** ends it the way a crash would.
- **An import that ends while a handle is dragged splits the drag** into two history entries, so Esc takes back only the second part.
- **A Place step with a pivot set by hand can shift the model** when an earlier step is turned. The axis and the angle are right.
- **Saving can fail on Windows when another program holds the fresh file.** Vulcan writes a new file beside the old one and renames it; a virus scanner or the search index can have it open at that moment, and the rename is refused with "used by another process". Seen in the tests of model files on 2026-12-25: six failed in one run and none in the next three. Vulcan does not try a second time.
- **The tests leave folders behind** in the system's temporary directory, eight or more per full run.

## Resin slicing

- **Opening a saved print file in Photon Workshop** has not been tried. UVtools reads it.
- **Slicing the large job takes 24 of its 33 to 41 s** (11.7 million triangles, 2,829 layers, from STL to saved file, three runs, 2026-12-24, on a computer two thirds busy; the target is 82 s). Earlier readings of the parts, one by one, added up to 14.5 s. Measure again on a quiet computer.
- **Every-layer comparison covers two jobs.** Three more models wait for a file from the other slicer.
- **Parts that cut holes in a 3MF or AMF file are not used.** The import says how many. The Subtract step could take them.
- **Copies are exported as separate meshes,** so a 3MF file does not keep that they are copies.
- **A profile brought back by a failed move to the recycle bin** shows again at the next start.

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
- **Supports after a frozen step can be marked as made by an older version** though nothing they depend on changed. They stay as they are until "Work it out again" is pressed.
- **Two identical supported models can end up with the same supports** when only one of them was worked out again after an update.

## Outside control

- **An error about a setting names its type, not the word to write:** it says `ref_list` where the call needs `{"refs": [5]}`. `list_commands` shows the right form for every setting.

## Not proven

- Dropping files from the file manager onto the window. The code path is the same as for Import, but no real drop has been tried.
- The window on macOS and Linux. The tests run there; nobody has used it there.
