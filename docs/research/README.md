# Research

Written for the design in `docs/superpowers/specs/2026-12-22-vulcan-slicer-design.md`. The first studies are from 2026-12-22, later ones say their date, and no slicer was built or run for them; the milestone 0 results are from trials that did. Each report marks what was read, inferred or not checked.

| Report | Covers |
|---|---|
| `encrust-and-mslicer.md` | Two Rust resin slicers as code sources |
| `resin-formats-and-practice.md` | The Photon P1 Max, its file format, other resin formats, supports and profiles |
| `prusaslicer-sla.md` | Resin printing in PrusaSlicer |
| `fdm-pipeline.md` | FDM slicing in PrusaSlicer and OrcaSlicer |
| `pancakeslicer-nonplanar.md` | Non-planar slicing |
| `support-fins.md` | Support fins |
| `thick-inner-layers.md` | Thick layers inside and fine layers outside, from a fork of OrcaSlicer. Written on 2026-12-29 |
| `exposure-zones.md` | Exposure times for parts of a layer: supports with their own time, calibration files, what files and printers can take. Written on 2026-12-30 |
| `uvtools-views.md` | Every view of a print in UVtools beside those of Vulcan. Written on 2026-12-31 |
| `flip-fixtures.md` | Print fixtures, from the video transcript |
| `seamwright-reuse.md` | What to reuse from Seamwright |
| `blender-graph-and-ui.md` | Node evaluation, caching and editor layout in Blender |
| `history-and-ux.md` | Editable history, slicer complaints, window sketches, ironing settings |
| `reference-images.md` | Chitubox support rules and the Houdini graph, from the owner |
| `rust-libraries-and-formats.md` | Rust libraries, mesh formats, licences |
| `milestone-0-results.md` | Trials of Encrust output, support anchors, task queues, speed and booleans |

Where reports disagree, the design document holds the decision.

## Source versions

Every repository that was read, with the commit it was read at. When one is updated, fetch it and compare with that commit: `git diff <commit>..origin/<branch> -- <file>`. `docs/PROVENANCE.md` names the file behind each copied or translated part, so its paths say which changes matter here. A source that is read again at a newer commit gets a new row, and the row before it stays as long as code or a report comes from it.

| Source | Commit |
|---|---|
| Seamwright (the owner's own project) | 503432f442aaf81814ac06009831b9bc0d582bff |
| gittrahan/support-fins | cdfa245dda444eba070980aa5263929c51744d97 |
| prusa3d/PrusaSlicer | e45e1e9d08781ef3aac1bfaed6af4be1e14b23fb (3.0.0-beta1) |
| OrcaSlicer/OrcaSlicer | 1a61ffd32ed215eb724ae706a20c9b139754b48e |
| I-changed-a-thing/OrcaSlicer | 214482a113fa8d7846c513c8113024ae525436ff (fork, branch fine-layers-preview) |
| blender | f0e5cc322b7db46af1ebbfea0ffecbaa04959c52 |
| zimengxiong/pancakeslicer | 703a3680f53aa2ab9114c4e8872f96ba36942a13 |
| sn4k3/UVtools | 56aa4622a3b6d5f413853ac95762675ca30e4290 (print file forms) |
| sn4k3/UVtools | 7793720ba646e36269a8b441dc0f35333fac9e69 (exposure-zones.md, uvtools-views.md, the checks, repairs and views built from them, and the start values of resins) |
| vvvlladimir/Encrust | 47b062e85194ca59650fcbbeedf2f1d7c7034636 (scratch clone, removed) |
| prusa3d/sl1/sla-fw (gitlab.com) | 410b115cd4d00f857bf6c3d2653be9c0489d7220 (read online; the printer program of the Prusa SL1) |
| connorslade/mslicer | 83cfcda62b0392e6dec52408bf9976a86db21e9a (scratch clone, removed) |
