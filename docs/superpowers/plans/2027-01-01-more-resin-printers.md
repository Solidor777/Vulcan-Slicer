# More resin printers: plan

**Spec:** `docs/superpowers/specs/2027-01-01-more-resin-printers-design.md`. **Facts:** `docs/research/creality-files-and-light-power.md`.
**Execution method:** parallel. Approved by the session under the owner's authority of 2027-01-01.

## Global constraints

- Translated code keeps UVtools' copyright and licence lines and gets a row in `docs/PROVENANCE.md` with commit 7793720ba646e36269a8b441dc0f35333fac9e69.
- With no light power set and no new printer chosen, every file is the same byte for byte as before.
- Names in the window are brief; longer text goes into the hover text; every text goes through the text table.
- One test for each situation; each fails without the change.

## Lanes

| Task | Files | Waits on |
|---|---|---|
| 1 `.cxdlp` | vulcan-resin/src/print: new cxdlp.rs, form.rs, print.rs, reader.rs, narrow.rs, bytes.rs | - |
| 2 `.cxdlpv4` | vulcan-resin/src/print: new cxdlpv4.rs and its picture code; form.rs, print.rs, reader.rs | 1 |
| 3 Light power | vulcan-profile fields and start values; print.rs, narrow.rs, ctb.rs, goo.rs, cxdlp.rs; vulcan-cmd plate.rs, profiles.rs; the bar in vulcan-ui | 1 |
| 4 Printers | vulcan-profile machines; the choice of file kind in profiles; vulcan-cmd plate.rs | 2, 3 |
| 5 Comparison and documents | docs | 4 |

Group review after tasks 1 to 4, one fix round, then task 5.

## Task 1: `.cxdlp`

Produces `Format::Cxdlp` and its form.
- [ ] Tests: the worked run of the study (`03 20 31 C1 2C FF`), the checksum of `123456789` (0x2DFD2D88), a plate written and read back with equal pixels and settings, rounding named as left out with the print time of the rounded values.
- [ ] Writer and reader by the study, parts A2 and A3. Three pictures: 116, 290, 290.
- [ ] `Holds` says that the form keeps whole numbers; `narrowed` rounds and notes what changed.

## Task 2: `.cxdlpv4`

Produces `Format::CxdlpV4` with whether it uses the pixel-pair code.
- [ ] Tests: the pair example (`BF 03`), both codes written and read back, the same height lit twice has two rows at one height and a lift of 0.1 mm between them, a file with a key is refused.
- [ ] Writer and reader by the study, parts A4 and A5. The seven-bit code, the preview code and the scrambling exist in `print/ctb/code.rs`: share them, do not copy them.

## Task 3: Light power

- [ ] Tests: 50 percent gives 128 in `.ctb`, `.goo` and `.cxdlp`, for bottom and normal layers; a file read back gives the setting; with Anycubic and `.sl1` files it is not shown and not named; the bytes of a file at 100 percent are those of today.
- [ ] Two fields after Bottom exposure: "Light power", "Bottom light power", percent, 1 to 100, start 100.

## Task 3b: Only the settings a printer can use

Files: vulcan-resin narrow.rs; vulcan-profile profile.rs; vulcan-ui profiles and properties; vulcan-cmd plate.rs, json.rs. Waits on 3; runs beside 4.
- [ ] Tests: for one printer of each kind of file, the settings shown are those its file holds; a resin with a lift in two stages copied to a printer with one stage has the sum in stage 1, marked to check, and nothing in stage 2; a hidden value changes no byte of the file; the bar counts the settings that the file changes.

## Task 4: Printers

- [ ] The 13 rows of part A8 with a layer height range as the other machines have, `.cxdlp` and `.cxdlpv4` as kinds of file for a printer of one's own, the pair code for a screen of 15120 by 6230.
- [ ] Test: the table test of the machines covers the new rows; a slice for the X1 is written with pairs.

## Task 5: Comparison and documents

- [ ] The check of the design's last section, in the running program; then `docs/PLAN.md`, `docs/TODO.md`, `docs/PROVENANCE.md`, `README.md`, the state line of `.claude/CLAUDE.md`, the skill of the graph.
