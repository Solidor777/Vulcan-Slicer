# Printers that read G-code in a ZIP: design

Milestone 6d. Approved by the session that runs the milestone, under the owner's authority of 2027-01-01.

## Why

The owner: "want to support as many printers as possible", and on 2026-12-30 a yes to these printers. They are the ones whose files can light a height twice without moving the plate. Facts: `docs/research/gcode-in-zip-files.md`.

## What a person gets

1. Twenty-six more entries in the list of printers: eleven that read Chitubox's `.zip` (Phrozen, Wanhao, Kelant), ten of Nova3D (`.cws`), Wanhao D7 (`.cws`), Uniz IBEE (`.zcode`, and `.zip` with Klipper), UniFormation GKone (`.jxs`), Zortrax Inkspire (`.zcodex`).
2. Exposure of parts works with them. Where a layer is lit again, the plate stays where it is.
3. Only the resin settings each can use are shown, as for every printer.

## Approaches

| Way | For | Against |
|---|---|---|
| **One writer of G-code with a table of differences, and a small writer of the archive for each form (chosen)** | the order of a layer stands in one place; a new form adds a row and its text entries | the table has to hold all the small differences |
| A whole writer for each form | each is easy to read by itself | the same layer is written six times, and a fault is mended six times |
| Let UVtools convert | no code | another program is needed; its own writer for `.jxs` looks broken |

## Decisions

- **Order of work by printers gained:** Chitubox `.zip`, `.cws`, then the single ones.
- **The Uniz IBEE's `.zcode` files are coded with a key of its maker, which UVtools publishes in its AGPL source.** Vulcan takes the key over from there. No statement was found that allows or forbids it. The owner decided on 2027-01-01: "Unless we have reason to believe we are not, might as well", and it comes out again if the maker asks. It stands in a file of its own with its source named, so that it can be taken out without touching the other forms.
- **Left out: NanoDLP files (two printers, Concepts3D Athena).** They hold no G-code and need a study of their own. Listed in `docs/TODO.md`.
- **A second light without a move.** These forms state a repeated height with no lift and the rest before exposure, where other forms lift 0.1 mm.
- **Automatic stays at one time per layer** until somebody has tried a file on such a printer.
- **Three pixels in one.** Nova3D's single-colour screens take pictures a third as wide, with three pixels in the colours of one dot. The order of the colours follows UVtools.
- **Mirrored top to bottom.** Some of these screens are, and it is the same for every printer of one form. Top to bottom is left to right and a half turn, so the writer of such a form turns the picture of a mirrored screen by half and states the mirroring as UVtools does. The setting "Image mirrored" stays as it is.
- **Inkspire** has one time for bottom and one for normal layers and no rests of its own, so Darker grey is its only way.
- **The same ending `.zip`** stands for two forms. The printer's profile says which; a file is told apart by its entries when it is opened.

## How it is checked

- What is written is read back unchanged: settings, heights, times, every pixel.
- UVtools opens the files. It cannot read the times in `.cws` back, by its own code, so there the G-code text is compared with the lines UVtools would write for the same layers.
- A layer with a shape that is not symmetric proves the mirroring and the order of the three pixels against UVtools' picture of the same file.
- No print has tried them. The program says so when one is saved.
