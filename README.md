<img src="assets/icon/vulcan-slicer.svg" alt="Vulcan Slicer icon: a volcano made of print layers" width="128">

# Vulcan Slicer

Vulcan Slicer is an open-source slicer for resin and filament 3D printers, written in Rust for Windows, macOS and Linux.

**Status: early.** The program turns a model file into a print file for a resin printer. 78 printers of Anycubic, Creality, Elegoo, EPAX, Peopoly, Phrozen, Prusa and QIDI are built in, and you can add your own if it reads the same kinds of file: Anycubic's newer and older formats, `.goo`, unencrypted `.ctb`, `.sl1`, or Creality's `.cxdlp` and `.cxdlpv4`. The layers of every kind of file agree with those of another slicer, compared pixel by pixel. No print made with it has been tested yet. It places, hollows, drills, cuts, joins and attaches models, gives them skins, adds supports, lists what can spoil a print (islands, overhangs, trapped resin, suction cups and more) with a fix for each, slices by itself when you open Preview, and shows every layer, also as a solid body in 3D. Views by colour show the estimated pull on the film, the contact with the plate, overhangs and where the weight falls. Models and steps can be copied and pasted, and problems and findings stand in one list. A new resin starts from values that no print has tested. It has a light and a dark theme, and you can make your own. Supports and each model can have an exposure time of their own, where the printer's files or grey pixels allow it, and an exposure test makes a calibration plate; no print has tried either. It does not slice for filament printers yet, and there is nothing to download. To try it, build it from source.

## What it will do

- Prepare models for resin and filament printers in one program, with the same infill, hollowing, holes and supports for both.
- Keep every operation as an editable step. Go back to any step, change it, re-order it, or preview the model at that point.
- Place supports by rules you write, then edit them by hand.
- Let scripts and other programs do everything a person can do in the window.

The full design is in `docs/superpowers/specs/2026-12-22-vulcan-slicer-design.md`, the order of work in `docs/PLAN.md`, and the studies behind them in `docs/research/`.

## Working on it

You need Node.js 22 and pnpm. `pnpm install` also sets up the git hooks. `pnpm gate:commit` runs the quick checks and `pnpm gate:push` runs all of them. `cargo run --release` builds and starts the program.

Building also needs git, CMake and a C++ compiler (Visual Studio Build Tools, the Xcode command line tools, or gcc or clang), because the library that cuts and joins solids is written in C++. The first build also needs the network to fetch that library. You can instead name a prebuilt library in `MANIFOLD3D_LIB_DIR`.

## Licence

Vulcan Slicer is licensed `AGPL-3.0-only`. The full text is in `LICENSE`. You may use, sell and change it, and you must share the source of what you distribute or offer over a network.

## Attribution

`docs/PROVENANCE.md` lists every file copied or translated from another project, with its origin and licence. Copied files keep their original licence line. The checks under `scripts/` come from Seamwright, licensed `GPL-3.0-only`.
