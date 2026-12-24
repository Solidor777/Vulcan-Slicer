# Vulcan Slicer: deferred work and open bugs

Remove an entry when it is done.

## Bugs

- **A hand-made project file can hang the program.** Steps or groups that refer to each other in a loop are not refused when the file is opened. Vulcan never writes such a file.
- **An opened step that is frozen shows no triangle count and no time** until it is worked out again.
- **Three commands are offered when they cannot run:** "Ungroup", "Replace file" and "Fold" are not greyed when the selection does not allow them. The last two say why after the click; "Ungroup" does nothing.
- **A tall model is cut off at the top of the first view.** The first view shows the whole plate and not the height above it. Home shows everything.
- **Ctrl+C while `vulcan serve` is still opening a project** ends it the way a crash would.
- **An import that ends while a handle is dragged splits the drag** into two history entries, so Esc takes back only the second part.
- **A Place step with a pivot set by hand can shift the model** when an earlier step is turned. The axis and the angle are right.

## Before steps make new meshes

- **Graphics memory has no limit.** Every shown mesh stays on the graphics card. Import and Place never make a second mesh, but repair, hollowing and booleans will.
- **Meshes read for a cancelled import are kept** until the program closes. They never reach the saved project.
- **Turning or scaling several very large models at once** reads all their corners for every frame of the drag. How slow that is has not been measured.
- **Exporting a result that was dropped from memory reads its mesh on the window's thread,** so the window can stop for a moment with a very large model.

## Not proven

- Dropping files from the file manager onto the window. The code path is the same as for Import, but no real drop has been tried.
- The window on macOS and Linux. The tests run there; nobody has used it there.
