# PancakeSlicer non-planar FDM study (for Vulcan Slicer)

Question: how does PancakeSlicer (AGPL-3.0, OrcaSlicer engine) do non-planar FDM, and what must Vulcan's core hold so non-planar fits later.
Source: pancakeslicer (shallow clone, tag v0.5.15 present). Paths below are relative to it. `NP/` = engine/src/libslic3r/Nonplanar/, `LS/` = engine/src/libslic3r/.

## 0. Decision summary
- One idea is worth designing for: a scalar **layer field** phi(x,y,z). Layers are its level sets; z_at(xy, level) inverts it (NP/LayerField.hpp:10-48). Flat slicing is phi = z.
- Path points are already 3D (`Polyline3`, LS/ExtrusionEntity.hpp:165). Curved paths add per-point `bead_height` and `tool_axis` (LS/ExtrusionEntity.hpp:440-451).
- Head collision checking is a large subsystem of its own, and the licence of any copied code is AGPL-3.0.
- The project calls non-planar experimental (README, "Non-Planar" caution). Do not plan it before resin and flat FDM work.

## 1. Modes
Config key `nonplanar_mode`, default off (LS/PrintConfig.cpp:5572-5620). Status is the project's own wording.

| Mode (key) | What it does | Status |
|---|---|---|
| Flat layers (off) | Ordinary Orca slicing | normal |
| Auto (auto) | Fixed head: Smooth morph for one gentle curved top, else Curved tops. Rotary printers: curved layers | README lists it, no "experimental" |
| Manual (manual) | Uses the curved settings as set | no label |
| Curved tops (nonplanar_top) | Top layers (default 3) bent over gentle tops; flat tops get mid-layer Z smoothing | no label; one of two features the qualification script marks `print_qualified` |
| Smooth morph (smooth_morph) | Every layer bends from the flat base to the top; up to ~1.4x flat time | no label |
| Slant (slant) | Belt-like tilted layers on a 3-axis head; default 15 deg | experimental |
| Conformal layers (conformal_layers) | Top shells follow tops up to 20 deg at steady thickness, flat elsewhere, in height bands | experimental |
| Multiplanar (multiplanar) | Chunks of flat layers on tilted planes (max 3 planes, range 1-16) | no label; tilting needs rotary axes (inferred) |
| Rotary curved layers (field), One-shot field (oneshot) | 5-axis curved layers | "advanced"; needs two rotary axes |
| Extras: Z contouring, non-planar waves | Small Z offsets on flat layers; wave-displaced tops (NP/Wave.hpp) | listed, no label; waves are the second `print_qualified` feature |

Sub-option `nonplanar_deform` (default auto): column field; QuickCurve, Conical, Optimized field are "experimental" (PrintConfig.cpp:5720-5775). `nonplanar_continuous_top` is developer-only.
"print_qualified" is set by engine/scripts/qualification/finalize.py after automated G-code checks. I found no record of physical prints in the scope read. The README author says he daily-drives the app, not specifically each mode.

## 2. Algorithms

### 2A. Curved tops (surface projection; port of fich-l OrcaSlicer-Nonplanar v0.1)
1. Group mesh facets into top surfaces; reject by angle, area, height (NP/CurvedTopsSurface.cpp:171-235). Max angle default 30 deg, range 0-45. On collision it steps down 40,35,30,25,20,16,12 (PrintConfig.cpp:5629-5639).
2. Slice flat as usual. For each surface and each shell k < N, take the exposed part of each layer under the surface's XY projection and tag it with `distance_to_top` = k layers (LS/PrintObject.cpp:2970-3100).
3. Move those regions into temporary "shell layers". Run ordinary perimeters and infill on them in 2D (LS/PrintObject.cpp:3200-3275).
4. Project each path: split every segment where it crosses a facet edge in XY, then set z = facet height at XY minus `distance_to_top` (LS/LayerRegion.cpp:1314-1420). Bisection (32 steps) finds the facet boundary.
5. Order the curved paths after the flat ones. `plan_nonplanar_deferral` samples all paths every 0.1 mm, puts them in 0.5 mm and 2 mm grids, and defers or cuts paths whose later printing would hit earlier material (NP/CurvedTopsSchedule.cpp:430-640). Model: nozzle rings plus boxes. Defaults: contact allowance 0.1 mm, safety 0.03, bead margin 0.02, sample step 0.1 (NP/CurvedTopsSchedule.hpp:39-54).
6. Emit (section 4).

A second, height-field implementation exists for "conformal shells" (NP/ConformalShells.cpp:1684 onward; called from LS/PrintObject.cpp:898-922). It ray-casts the top into a height field S, then `head_lipschitz_minorant(S, head)` (NP/SurfaceClip.cpp:172) lowers it to a surface the head can follow. Nodes that differ by more than `max_surface_error` (default 0.05 mm) drop out. It iterates up to 16 rounds (ConformalShells.cpp, about line 2030-2075). This "clip the surface to what the head allows" step is the most reusable idea. I did not trace which user modes reach this path besides the generic "enabled" branch.

### 2B. Conformal layers (field, level sets)
Field build: `build_conformal_layer_field` (NP/ConformalLayers.cpp:202). Parameters (NP/ConformalLayers.hpp:23-38): max_angle 30 deg, shells 5, min_ramp 0.4 mm, layer_height 0.2, first_layer 0.2, flat_layers 3, grid pitch 0.25 mm, round_sigma 8 mm.
1. On an XY grid (at most about 4e6 cells), record top height T and surface normal z-component c.
2. A column follows the top if c >= cos(max_angle). Shell count there = min(shells, floor((T - base - min_ramp) * c / h)). Under 1: stays flat.
3. Remove slivers narrower than 1 mm; flood-fill connected tops, joining neighbours only if the height step fits max_angle.
4. Per column store: top T, cos c, level L at the top, ramp floor zb, shell depth d, shell floor tf, blend weight omega, ease.
5. Outside a top, fade omega with smoothstep over a distance (|L-T|/tan(max)+1, clamped 1.5-25 mm). Blur d (sigma 2) and tf (sigma 8) per top; diffuse 80 iterations in free cells.
6. phi(z): identity below zb; an eased ramp from zb to tf; linear in the top band. Local layer thickness is limited to about 0.3x-1.7x nominal. `column_z` is the closed-form inverse (ConformalLayers.cpp:47-100).
7. Slicing: `Native::extract_layers(mesh, field, levels)` returns per-layer planar pieces; roads are planned in 2D and lifted back with `lift_polyline`; `bead_height` and `tool_axis` come from the field (NP/NativeLayers.hpp; field chosen in NP/NativePrint.cpp:147-156). Inferred from signatures: I did not read NativeLayers.cpp or the NativePrint.cpp slicing body.
8. Roads are ordered in height "bands" sized to the head (NP/ConformalLayers.hpp:91-108).

### 2C. Deform-then-slice (Smooth morph; "column field")
This is the simplest to reimplement and reuses a flat slicer unchanged.
1. Ray-cast the top surface into height field S (pitch 0.5 mm) (NP/DeformSlice.cpp:565-600).
2. T = slope-capped lower envelope of S (`slope_cap_minorant`, atan(max_slope)). "Curved" cells: slope between 1 deg and max_slope, with S - T < 0.05.
3. Sweep flat base height z0 and curved thickness D to maximise the area whose stretch rho = (S - z0)/D lies in [min_ratio, max_ratio]. Keep the highest z0 reaching 97% of the best area (z0_keep).
4. Smooth rho: Lipschitz limit, blur 2 mm with 4 correction passes, clamp.
5. Field: phi = z below z0; else z0 + (z - z0)/rho(x,y). Inverse: z = z0 + (level - z0)*rho (NP/DeformSlice.hpp:31-47).
6. Deform the mesh: subdivide edges above z0 longer than 1 mm (0.5 mm for morph), then v.z = phi(v) (DeformSlice.cpp:820-885).
7. Slice the deformed mesh with the normal pipeline (DeformSlice.cpp:1055 onward). Parameters there (lines 1091-1095): planar_top = first + 2h; min_ratio 0.5; max_ratio min(1.5, 0.8*nozzle/h); max_slope = h/(0.75*nozzle) (at h=0.2, nozzle 0.4: 0.667, about 34 deg).
8. Map each path back (`map_path`, DeformSlice.cpp:204-300): resample XY every 0.5 mm (0.25 morph); z = z_at(xy, level); stretch j = (z_at(level) - z_at(level - h))/h; bead area = j * nominal mm3_per_mm; drop points with j < 0.1. Add points so no step climbs more than 0.2 mm, and keep sloped segments under 0.6 mm (lines 70-72).
9. Cut the result into height bands the head clears and schedule them onto host layers (DeformSlice.cpp:1240-1350).
Fails back for: several regions, vase mode, fewer than 3 layers, custom layer heights (DeformSlice.cpp:1070-1080). "Too flat or too saddle-shaped" also rejects.
Inferred pitfall: walls are sliced in deformed space, so XY line width holds but wall sampling on steep faces changes. The code has a separate "host outer walls" path for faces steeper than 25 deg.

## 3. Head shape and collision checks
**Format** `orca.head_envelope.v1` JSON, one file per head in engine/resources/nonplanar/heads/ (parser NP/HeadEnvelope.cpp:424-540).
- Frame: nozzle tip at origin, +X right, +Y rear, +Z up, mm.
- Fields: `schema`, `id` (required), `name`, `provenance`, `calibrated`, `nozzle{tip_flat_radius, allowance_radius, allowance_height}`, `margin`, `lateral_margin` (both default 0.3), `boxes[]{name,min[3],max[3],infinite_x,infinite_y,nozzle,block,duct}`.
- Alternative input: `side_profile` rows {height,xpos,xneg,ypos,yneg} or n-sided reach, with `side_profile_top`, `sides`. Optional `access_model` (cone slices and blocks) for the Curved tops planner.
- Everything is an axis-aligned box. A round nozzle is many thin boxes (bambu-a1.json).

**Count**: 54 JSON files (Glob), matching the README's "54 bundled head models across 32 printer families, nozzle variants, and test heads". Includes test or generic files (calibration-probe, generic-conservative, tripod, wrist, hybrid).
**Unknown head**: built-in 15 deg four-sided pyramid with 20 mm gantry (HeadEnvelope.cpp:694-718).
**Bambu A1 data** has `calibrated:false` and derives from CAD, photos and vendor presets (see its provenance string).

**Checks, three layers**
- At surface design: clip the height field with head kernel boxes (NP/SurfaceClip.cpp).
- At path ordering: deferral planner (2A step 5).
- After G-code: `verify_clearance` replays moves against `MaterialColumns`, a max-height column grid updated as beads are deposited (engine/src/libslic3r/GCode/ClearanceVerifier.hpp). Pitch 0.25 mm, sweep 0.25 mm, bead_eps 0.05. Reports hits by class (land, cone, body), penetration, G-code line.
Options (PrintConfig.cpp:5902-5990): check off/warn/block (default warn); repair passes 3 (regenerate lower surface, higher travel); collision tolerance **1 mm** (default allows nozzle/block to touch 1 mm); duct graze limit 200 moves; `ignore_duct`.
Inferred: a 1 mm tolerance is very permissive. Vulcan should default much lower.
**Calibration**: an 8-step "head clearance" print fits a head (NP/Calibration.hpp).

## 4. Flow, speed, cooling, travel
**Flow**
- Bead cross-section: h*(w - h*(1 - pi/4)); inverse `bead_height_for_area` (NP/BeadModel.cpp).
- Volume of a segment uses the length perpendicular to the tool axis (`charge_length`), i.e. XY length for a vertical nozzle, not 3D length (BeadModel.cpp).
- Height comes per point from local layer thickness.
- Extra factors: top flow 0.95, shell flow 1.0, flow-by-slope at 0/10/20/30/40 deg default all 1 (PrintConfig.cpp:5371-5402). `nonplanar_flow_mod` (default on) extrudes by the bead the nozzle can lay there.
**Speed** (`limit_feedrates`, BeadModel.cpp; `conformal_speed_caps`, GCode/ConformalEmit.cpp:591)
- v <= max_v_z / |dz/ds|; v <= max_v_xy / xy fraction.
- v <= sqrt(max_a_z / curvature), curvature = change of slope per mm.
- Junction deviation or jerk caps at shallow corners (under 45 deg).
- v <= segment_rate * segment length. Default rates (moves/s): Klipper 400, RepRap 250, Bambu 200, Marlin 120, other 100 (ConformalEmit.cpp:85-99).
- Volumetric cap; thin beads slow down (min ratio 0.5); rotary joint limits.
- Speeds are quantised in 5% steps to limit F changes.
**Conditioning**: merge points within tolerances (XY 0.01 mm, Z 0.005 mm, target length 0.15 mm, max 2 mm) (ConformalEmit.hpp ConditionParams). Ramp, taper, coast and prime at run ends.
**Cooling** (GCode/ConformalCooling.hpp): fan demand per road from share over air and downhill slope (downhill 0.087 to 0.577 rise/run), 1 s lead and hold. Short roads under 2 mm and minimum layer time are handled per curved pass.
**Travel** (GCode/ConformalTravel.cpp:143-260): leave the bead along the surface normal; detour around beads younger than 3 s; per 1 mm sample compute a safe Z over deposited material for nozzle and body; clearance default 0.4 mm; limit climb and descent by `max_grade` = clamp(0.8*max_z_speed/travel_speed, 0.05, 0.12) (LS/GCode.cpp:10093-10106); error if the path exceeds printer height.

## 5. Machine limits and firmware
Needed in the machine profile: max Z speed and acceleration, Z jerk or junction deviation, XY limits, segment rate, G-code flavor, printable height, nozzle flat radius, head envelope, gantry height, bed area.
Concerns:
- Z axis is the bottleneck (lead screw). Slope speed and Z acceleration caps follow from it.
- Short segments can starve the firmware buffer; hence segment rate.
- Arcs with Z (G2/G3 helix) are not accepted by Klipper or rotary setups (engine/scripts/qualification/scripts/nonplanar_bench/print_check.py docstring).
- End G-code must lift above the highest extrusion Z, not the last layer Z (same docstring).
- Start-up: probes mounted low (MK3S, MINI ~1.5 mm above nozzle) make curved tops nearly impossible (README table). Dual-nozzle machines also limit clearance.
- Time estimates must model firmware planning (scripts/nonplanar/firmware_sim.py: Klipper, Marlin 2, RepRapFirmware rules).
- 5-axis needs firmware RTCP or host kinematics and inverse-time feed (GCode/ToolKinematics.hpp).

## 6. Licences
| Item | Licence / header |
|---|---|
| Repo root LICENSE, engine/LICENSE.txt | GNU AGPL v3 |
| NP/CurvedTops*.{cpp,hpp} | "Curved tops port of fich-l / OrcaSlicer-Nonplanar v0.1 (AGPL-3.0)." (line 1) |
| NP/LICENSE-Atomizer.txt | BSD 3-Clause text, "Copyright (c) 2025 Xavier Chermain <address in the source file> and Inria, All rights reserved." |
| NP/Atom/* (AtomSlicer) | MIT, "Copyright (c) 2026 Giovanni Cocco and Inria"; used by CurvedTopsContinuous.cpp |
| server/support-fins/ | MIT, "Copyright (c) 2026 gittrahan", plus MANIFOLD-LICENSE |
| Head JSON files | No per-file licence seen; covered by repo AGPL (inferred). Provenance cites Bambu presets and third-party CAD and photos |

LICENSE-Atomizer.txt: I found no source file that names it. It probably covers the Atomizer-derived rotary/field code (unverified).
Other NP files read carry no header; they fall under the repo AGPL (inferred).
**Consequence**: copying or translating this code into Rust makes a derivative work, so Vulcan would need to be AGPL-3.0 (inferred; not legal advice). Writing from published ideas (level-set fields, column deformation) without the code avoids that. Note OrcaSlicer itself is AGPL-3.0, so this matches if Vulcan copies Orca code anyway.

## 7. Validation, and checking with no printer
Their method (engine/scripts/qualification/, engine/tests/):
- `qualify.py`: slice fixture cases (benchy, dome lid, wave coaster) with `--verify`; audit ("audit_checks": 71 in cases.json); require zero verifier hits; compare G-code to a reference (byte, or normalised: XYZ <= 1e-4 mm, E <= 1e-5).
- `geometry.py`: cross-platform equivalence: identical layer Z, extrusion per role per layer within 0.5% (1% internal), path length 0.5%, time 1%.
- `scripts/nonplanar_bench/`: independent Python re-implementations from G-code only. `clearance.py` (second collision sweep, shares no code with C++), `rests.py` (every bead rests on material or bed; fails on a floating cluster over 5 mm), `metrics.py` (deposited top vs analytic mesh, RMS and P99 error), `print_check.py` (axis speeds, bed bounds, E vs bead area, end lift).
- `scripts/nonplanar/firmware_check.py` and `firmware_sim.py`: firmware contracts and motion re-simulation.
- C++ unit tests: engine/tests/{libslic3r,fff_print}/*nonplanar*.
Note: scripts cite docs/nonplanar/*.md; those docs are not in this clone.

**For Vulcan with no FDM printer** (inferred design):
1. Analytic parts (dome, ramp, wave) with a height-error metric on the simulated deposit.
2. Independent G-code parser oracle: volume per segment = bead model; bounds; speed limits; no extrusion below first layer.
3. Separate collision sweep and support ("rests") check.
4. Golden G-code with numeric tolerance in CI.
5. Voxel or bead-mesh preview for eyeballing. Optionally run Klipper in simulation (unverified).
6. Differential test: flat mode vs PrusaSlicer/Orca volume and path length.
None of this proves print quality or real head clearance. Keep FDM non-planar marked experimental until someone prints.

## 8. UX ideas worth taking (README)
- **Dynamic profiles**: four intent profiles (Draft, Everyday, Fine detail, Strong) that work across printers, nozzles and layer heights; dependent values (line widths etc.) are computed by formula; printers override speeds. For Vulcan: profile = intent + derived expressions + machine/material overrides. Applies to resin too (inferred).
- Hide unused system presets.
- Central manager for filaments, printers, profiles.
- **Side-by-side slicing with surface error estimate**: maps directly onto two branches of Vulcan's node graph.
- **Version history** tied to results: each version stores a change list (label, from, to), slice statistics (time, grams, layers) and send/print outcome (server/project_versions.go; web/src/projects/versions.ts). Autosave grouping constants: idle 2 min, span 15 min, keep 40 fresh.
- Resizable, undoable, syntax-checked G-code editors; ESC closes popups.
- Show in the UI which angle or fallback was used and why (their warnings do this).
- Engine as an isolated process so crashes do not kill the app (cold start about +0.2 s).

## 9. Smallest first version, and core data model

**Put in the core from day one** (cheap now, costly to retrofit):
1. Path points as [x,y,z] in machine space. Never "layer z + 2D polyline" in the IR.
2. Per-point (or per-segment) bead height and width; extrusion amount derived, not stored as E/mm of XY.
3. Optional per-point tool axis (default +Z). Leave the slot; no 5-axis work.
4. Per path: role, order index, source surface id, shell index, flags (nonplanar, preserve_points).
5. Layer = {level: f64, field: LayerField} with trait `phi(p)`, `z_at(xy, level)`, `gradient(p)`; identity field for flat and for resin.
6. A toolpath is an **ordered sequence**, not "one layer at a time": curved runs cross layers. Do not let preview, time estimate or G-code export assume monotonic Z.
7. Preview scrubs by move index, with Z-clip as an option.
8. Machine profile: kinematic limits (Z speed/accel/jerk), segment rate, gcode flavor, optional head envelope (list of boxes, JSON).
9. A `Deposit` height-column grid service: used by travel, verifier, and support-under checks.
10. Graph nodes: MeshDeform (field) -> Slice -> Toolpath -> MapBack -> Order -> Emit, each with a preview. This fits deform-then-slice exactly.

**Smallest first non-planar release** (inferred): column-field deform-then-slice (2C), 3-axis only, one object, one material, user max angle, a conservative cone-shaped head, per-point flow and Z-speed limits, a post-hoc collision and rests check that blocks export. Skip bands (restrict curved height to the nozzle's clear height, a few mm), rotary, adaptive head libraries, automatic mode choice.
Before even that: Z contouring (small Z offsets on top layers, amplitude under one layer) is smaller and nearly collision-free (inferred; their ZAA code was not read).

**Pitfalls seen in their code**
- The bead being laid touches the flat nozzle land on downhill moves; the checker must exempt the current run (clearance.py docstring).
- Curved layers can start in mid-air under overhangs; check support order (rests.py).
- Flat paths above a curved region must still be collision-checked.
- Short segments need merging before emit.
- Complexity: about 2.5 MB of non-planar C++ plus emit, travel, cooling and repair code.

## UNREACHED
Read only in part (functions or ranges above, not whole files): DeformSlice.cpp, ConformalLayers.cpp (lines 33-130, 202-320, 490-760), ConformalShells.cpp, CurvedTopsSchedule.cpp, ConformalEmit.cpp, ConformalTravel.cpp, BeadModel (read whole), HeadEnvelope.cpp, LayerRegion.cpp, PrintObject.cpp, PrintConfig.cpp, qualification scripts (heads of files).
Not read: ClearanceVerifier.cpp, ToolKinematics.cpp, ConformalCooling.cpp, NativeLayers.cpp, NativePrint.cpp body, Multiplanar*, Slant*, OneShot*, Field*, Rotary*, AutoMode.cpp, Repair*, Wave.cpp, SubLayerWalls, ShellPaths/Seams, ConformalSupport/Bridge/Overhang/Ironing/Bottom, TiltBudget, StrengthRoads, Atom/*.cpp, LS/GCode.cpp nonplanar sections (except travel setup), engine/tests, scripts/nonplanar_bench/{gcode,geometry,heads,slice_json,_env}.py, fixtures/parts.json content, bambu-a1.json tail and the other 53 head files, web UI sources, pancake.cooking pages and video.

## Open questions for the plan
- Is AGPL-3.0 acceptable for Vulcan? It decides whether this code may be ported.
- Will anyone have an FDM printer to validate before release?
- Is 5-axis out of scope? This report assumes yes (keep only the tool_axis slot).

## Decisions made
- Treated "three most useful modes" as Curved tops, Conformal layers, Smooth morph (deform-then-slice).
- Did not fetch external pages; all facts come from the local clone.
- Single report file, no part files.
- Word count runs over the 3,000 target guidance only if tables are counted; kept planner facts over trimming.
