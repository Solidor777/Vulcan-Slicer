<img src="assets/icon/vulcan-slicer.svg" alt="Vulcan Slicer icon: a volcano made of print layers" width="128">

# Vulcan Slicer

Vulcan Slicer is an open-source slicer for resin and filament 3D printers, written in Rust for Windows, macOS and Linux.

**Status: early.** The program opens, places and groups STL models, keeps every change as an editable step, and saves projects. It does not slice yet, and there is nothing to download. To try it, build it from source.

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
