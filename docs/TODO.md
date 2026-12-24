# Vulcan Slicer: deferred work and open bugs

Remove an entry when it is done.

## Bugs

- **A hand-made project file can hang the program.** Steps or groups that refer to each other in a loop are not refused when the file is opened. Vulcan never writes such a file.
- **An opened step that is frozen shows no triangle count and no time** until it is worked out again.
- **Three commands are offered when they cannot run:** "Ungroup", "Replace file" and "Fold" are not greyed when the selection does not allow them. The last two say why after the click; "Ungroup" does nothing.
- **Opening the graphics card can hang on Windows with an NVIDIA card.** The graphics tests stopped for good in 4 of about 440 runs that ran one at a time, and in none of 756 that ran six at a time. The stuck call is Direct3D 12 device creation inside the NVIDIA driver, in a debug build. The cause is not known. Whether Vulcan itself can hang this way when it starts has not been measured.
- **Ctrl+C while `vulcan serve` is still opening a project** ends it the way a crash would.
- **An import that ends while a handle is dragged splits the drag** into two history entries, so Esc takes back only the second part.
- **A Place step with a pivot set by hand can shift the model** when an earlier step is turned. The axis and the angle are right.

## Resin slicing

- **Opening a saved print file in Photon Workshop** has not been tried. UVtools reads it.
- **The time of the large job from STL to saved file** is still to be measured three times on a quiet computer. The parts, timed one by one, add up to 14.5 s; the target is 82 s.
- **Every-layer comparison covers two jobs.** Three more models wait for a file from the other slicer.
- **Parts that cut holes in a 3MF or AMF file are not used.** The import says how many. They can be used once booleans exist.
- **Copies are exported as separate meshes,** so a 3MF file does not keep that they are copies.
- **A profile brought back by a failed move to the recycle bin** shows again at the next start.

## Not proven

- Dropping files from the file manager onto the window. The code path is the same as for Import, but no real drop has been tried.
- The window on macOS and Linux. The tests run there; nobody has used it there.
