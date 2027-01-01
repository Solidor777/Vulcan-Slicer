# More resin printers: design

Milestone 6c. Approved by the session that runs the milestone, under the owner's authority of 2027-01-01.

## Why

The owner: "want to support as many printers as possible", "Ideally we want to support every printer with the slicer rather than building everything primarily for the p1max". The audit of 2026-12-30 counted 65 of the 154 printers UVtools knows. This milestone adds 13 of Creality and a setting, light power, that several kinds of file hold and Vulcan always wrote as full.

Facts about the files: `docs/research/creality-files-and-light-power.md`.

## What a person gets

1. Thirteen more printers in the list, all of Creality: ten that read `.cxdlp` and three that read `.cxdlpv4` (Halot Mage, Mage Pro, X1). They can make a printer of their own with these files too.
2. Two resin settings beside Exposure: "Light power" and "Bottom light power", in percent, 100 at the start. A printer whose files have no place for it does not show it.
3. Files of every kind compared with those of another slicer, pixel by pixel.

## Approaches

| Way | For | Against |
|---|---|---|
| **Write each form in Vulcan, as the forms it has (chosen)** | one way for all printers; works without another program; exposure of parts works at once | two writers and readers more |
| Save `.sl1` and let UVtools convert it | no new code | needs another program; no exposure of parts; two steps for a person |
| Port UVtools' file library whole | every form at once | brings its own model of layers and settings, which Vulcan has already; most forms have one or two old printers |

## Decisions

- **Two forms.** `.cxdlp` version 3 and `.cxdlpv4`. Version 1, which UVtools does not offer, and version 2 are left out.
- **No scrambling.** Files are written with key 0. A file with another key is refused with a plain sentence when it is opened.
- **The HALOT-X1 has a picture code of its own** with 8 greys. It is chosen by the screen of 15120 by 6230 pixels, as UVtools does, so a copy of that printer gets it too.
- **Whole numbers of `.cxdlp`.** Bottom exposure in whole seconds, exposure in tenths, lifts in whole millimetres, speeds in whole mm/s (at least 1), the rest before exposure in whole seconds and at least 1, as UVtools notes that a smaller one does not print. Settings are rounded before the print time is worked out, so the window, the table and the file agree, and the bar names each setting that changed.
- **Exposure of parts.** `.cxdlp` holds no height of a layer, so Darker grey is its only way. `.cxdlpv4` can hold the same height twice: Light again is offered. Automatic stays at one time for both, as nobody has tried either on such a printer.
- **The printer's name inside the file** is the one UVtools would write. Which name each printer accepts is not known; it is a setting of the printer's profile already, so an owner can change it.
- **Light power in percent,** because a person thinks of full and half. The files hold 0 to 255; the value is rounded to the nearest step. It is the share of time the light is on, not a measured brightness, and the hover text says so in plain words. Lowest 1 percent.
- **A printer shows only the resin settings it can use.** (The owner's words of 2027-01-01.) What its files have no place for is not shown in the Slice settings or the Profiles window, and the bar does not name it. The value stays in the resin. A setting that only the chosen way of Times per layer needs (Half-time grey) shows with that way; Support exposure and a model's Exposure stay where another way of the printer would give them, as the text there says where to look. Where a file joins two settings into one, as a lift in two stages into one, a copy of the resin for that printer is joined once and marked to check, so that a new resin has no hidden value that changes a print. In an older resin such a value shows for as long as it takes part in what is written. The bar counts the settings that the file changes, such as rounded ones.
- **No light power for supports or single models.** A time of their own does that job.

## Not in this milestone

Encrypted files. Printers that read G-code in a ZIP (milestone 6d). A light power per layer.

## How it is checked

- Each form reads back what was written: settings, every layer's pixels, pictures.
- UVtools opens each file and shows the same layers, times and light power.
- One model is sliced by PrusaSlicer for the screen of a printer of each form, converted by UVtools to that form, and compared layer by layer with Vulcan's file. Edges may differ by the two programs' ways of smoothing; the report gives the share of pixels that differ and by how much.
- No print has tried the new files. The program says so when one is saved, as for the others.
