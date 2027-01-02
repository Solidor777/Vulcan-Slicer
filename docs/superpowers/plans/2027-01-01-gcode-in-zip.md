# Printers that read G-code in a ZIP: plan

**Spec:** `docs/superpowers/specs/2027-01-01-gcode-in-zip-design.md`. **Facts:** `docs/research/gcode-in-zip-files.md` (called "the study" below).
**Execution method:** parallel. Approved by the session under the owner's authority of 2027-01-01.

## Global constraints

- Translated code keeps UVtools' copyright and licence lines and gets a row in `docs/PROVENANCE.md` with commit 7793720ba646e36269a8b441dc0f35333fac9e69.
- With no new printer chosen, every file is the same byte for byte as before.
- Names in the window are brief; longer text goes into the hover text; every text goes through the text table.
- One test for each situation; each fails without the change.

## Lanes

| Task | Files | Waits on |
|---|---|---|
| 1 G-code and Chitubox `.zip` | vulcan-resin/src/print: new gcode.rs (one builder, one reader of layers), archive.rs (entry, grey PNG written and read, moved out of sl1.rs), chitubox.rs; form.rs, print.rs, reader.rs, narrow.rs, settings of a layer lit again | - |
| 2 `.cws` | new cws.rs, packed.rs (three pixels in one, and RGBA) | 1 |
| 3 `.jxs` and `.zcodex` | new jxs.rs, zcodex.rs | 1 |
| 4 Klipper `.zip` and `.zcode` | new klipper.rs, zcode.rs, zcode_key.rs | 1 |
| 5 Printers | vulcan-profile machines, start values, the choice of file kind; vulcan-cmd plate.rs; texts | 1 to 4 |
| 6 Comparison and documents | docs | 5 |

Tasks 2, 3 and 4 run at once; each adds its own lines to form.rs, print.rs and reader.rs. Group review after task 5, one fix round, then task 6.

## Task 1: G-code and Chitubox's `.zip`

Produces `Format::ChituboxZip`; `gcode::Words`, the table of section 5.2 of the study (positions, unit of speed, word of a move, word and first number of a picture, word of a wait, waits after moves, word and range of the light, comments, word that clears); `gcode::write(words, job) -> String` and `gcode::layers(words, text)`, which gives each layer's height, moves, rests, exposure and light; `archive` with what every ZIP form shares.
- [ ] Tests: the two layers of section 5.3 word for word; the same height lit twice has a second picture, rest and light and no move; a plate written and read back with equal pixels, heights, times, lifts in two stages and light power; a ZIP without `run.gcode` is refused with a plain message.
- [ ] `Holds` says whether a layer lit again moves the plate. Where it does not, the second light has no lift and keeps the rest before exposure.
- [ ] The files of `.sl1` are the same byte for byte after its helpers moved.

## Task 2: `.cws`

Produces `Format::Cws` with its kind of picture: grey, three in one, or colour for the Wanhao D7.
- [ ] Tests: the CWS example of section 5.3; the number after `;<Delay>` read as the time; three pixels packed in the order of UVtools and unpacked; a screen whose width is no multiple of three, as UVtools treats it; the picture of a mirrored screen turned by half; each of the three kinds read back.
- [ ] `slice.conf`, and for the D7 `manifest.xml` and its slicing profile, by section 4.1.

## Task 3: `.jxs` and `.zcodex`

Produces `Format::Jxs` and `Format::Zcodex`.
- [ ] Tests: the `action_list` of section 5.3; both read back; `.zcodex` holds one time for bottom and one for normal layers, no light power, and only Darker grey as a way of Times per layer.
- [ ] `control.json` is written from the actions, not as UVtools' writer does (section 4.5).

## Task 4: Klipper's `.zip` and `.zcode`

Produces `Format::KlipperZip` and `Format::Zcode`.
- [ ] Tests: the Klipper lines of section 5.3; the block for `M106 S300;` and a coded line turned back into its text; speeds in centimetres a minute; both read back; a `.zip` is told apart as Chitubox's or Klipper's by its entries.
- [ ] The key stands alone in zcode_key.rs, with where it comes from and that it is the maker's. Before a library for the big numbers is added: is one in the lock file already?

## Task 5: Printers

- [ ] The 26 rows of section 7 (all but NanoDLP), start values from their definitions, the kinds of file for a printer of one's own.
- [ ] Automatic stays at one time per layer for all of them.
- [ ] Test: the table test of the machines covers the new rows; for one printer of each form the settings shown are those its file holds.

## Task 6: Comparison and documents

- [ ] The check of the design's last section, in the running program; then `docs/PLAN.md`, `docs/TODO.md` (NanoDLP), `docs/PROVENANCE.md`, `README.md`, the state line of `.claude/CLAUDE.md`, the skill of the graph.
