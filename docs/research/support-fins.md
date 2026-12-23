# Support Fins (gittrahan/support-fins): research for Vulcan Slicer

**Question:** licence, overhang logic, fin geometry and placement, orientation scoring, user editing, booleans, resin changes, node-graph split and fixtures of support-fins.

Paths below are relative to `support-fins/`. Units are mm unless said. "Inferred:" is my reasoning. "Unverified:" was not checked.

## 1. Licences

| Part | Licence | Where |
|---|---|---|
| Engine (`web/*.js`), CLI, docs | MIT, "Copyright (c) 2026 gittrahan" | `LICENSE`, `README.md:365` |
| Blender add-on `plugins/blender/support_fins/*.py` | GPL-3.0-or-later | SPDX headers; `plugins/blender/LICENSE`; `plugins/blender/README.md:68` |
| Rhino plugin package | GPL-3.0-or-later | `plugins/rhino/build.py:84` |
| Onshape FeatureScript port | MIT, Copyright 2026 Chris Lee, Southeast Expedition Medical, LLC | `plugins/onshape/build_guide.py:321-322` |
| Native Orca experiment (external fork) | AGPL | `prototype/native-orca/README.md:222-225` |
| `vendor/manifold-3d-3.5.4` | Apache-2.0 | `license.manifold.txt` |
| `vendor/clipper-lib-6.4.2` | Boost, plus JSBN notice | `LICENSE.boost.txt`, `LICENSE.jsbn.txt` |
| `vendor/three-mesh-bvh-0.9.15` | MIT | its licence file |
| `vendor/occt-import-js-0.0.23` | LGPL-2.1 (STEP import only) | `README.md` around line 368 |
| `vendor/three` | Unverified: I saw no licence file there | |

- **The engine can be translated to Rust.** MIT allows it. Keep the copyright line and MIT text with the translated modules (Inferred: a header per file plus a third-party notices file).
- MIT code can sit inside a GPL-3 or AGPL-3 program. So this repo does not set Vulcan's licence; a PrusaSlicer or Orca borrowing would (Inferred).
- Do not copy from the Blender or Rhino folders unless Vulcan is GPL-3 compatible.
- The fin idea and base dimensions are credited to Slant3D videos (`docs/FIN-SPEC.md:3-5`, `README.md` "Credit").
- Thingiverse example models keep their own licences and are fetched, not shipped (`prototype/examples/fetch_thingi.py:2-5,47`).

## 2. Overhang detection and grouping (`web/overhangs.js`)

- Constants: `BED_EPS` 0.35 (:17), `MIN_REGION_AREA` 12 mm² (:18), `DEFAULT_THRESHOLD` 45° **from the plate** (:19), `ANGLE_EPS` 1e-4 (:29).
- `buildTopology` (:62) runs once per mesh. It welds vertices at 1e-3 mm, computes normals **from winding** (not STL normals), areas, and edge adjacency (one pair per shared edge). Both are rotation invariant.
- `analyze(topo, threshold, rot)` (:171) rotates, re-seats on z=0, then per face:
  - face top below `BED_EPS`: bed face;
  - else overhang if `n.z < -(cos(threshold) + ANGLE_EPS)`. A face exactly at the threshold is **not** an overhang.
- Grouping is union-find over adjacent overhang faces (:206). Regions under 12 mm² are dropped and the rest sorted by area. Dropped count (`rawRegionCount - regions`) is used as a "hole ceiling" signal by orientation scoring.
- Returns `{over, kept, onBed, regions:[{faces, area}], overArea, bedArea, offset, size}`.
- Extra classes (`web/fins/coverage.js`): tiny-hole ceilings (about 6 mm bore) are exempt; a near-plate strip (`PLATE_Z` 0.6) is reported apart; all other overhang is MUST. A face is "held" if a wall-top point is within R in plan and 0..1.5 below its centroid.
- **Islands** (`web/islands.js:24-31`, `findIslands` :67): local low vertices that start in mid-air but are too steep to be red. Parameters: layer 0.2, grace 0.3, minArea 0.03 mm², plateZ 0.6, merge 2.0, mergeZ 1.5, maxFaces 4000. Only the Full fill pass supports them. **This is the most useful piece for resin** (Inferred).

## 3. Fin geometry and defaults

### Wall ("prop"), `web/prop/config.js`
Shape: an inverted T. A thin vertical wall on a flat flange, tapering to a contact tip under the overhang. Two overlapping closed solids (wall and flange); the slicer unions them (`web/prop/sweep.js`, `sweep` header).

| name | default | meaning |
|---|---|---|
| `th` | 1.0 | wall thickness |
| `tip` | 0.6 | contact tip width |
| `tipH` | 1.5 | tip taper height |
| `neckDeg` | 55° | taper never flatter |
| `gap` | 0.2 | top clearance |
| `footGap` | 0.2 | bottom clearance when standing on the part |
| `sideClear` | 0.35 | flank clearance |
| `baseH` | 0.6 | flange height |
| foot half-width | `clamp(0.12*h, 1.6, min(3.0, (12-1)/2))` | `footFor` |
| `minSpan` / `minSpanShort` | 7 / 4 | shortest wall |
| `maxShortAspect` | 6 | height/length limit for short walls |
| `minHeight` / `minHeightSquat` | 1.5 / 0.6 | |
| `squatBrimH` / `squatBrimW` | 0.4 / 2.5 (half) | low wall with brim |
| `minSpanSquat`, `minSpanTube`, `minSpanPart` | 4, 3, 3 | |
| `stationStep` / `minStations` | 1.0 / 3 | contour sampling |
| `maxUnsupportedSpan` | 12 | row spacing cap |
| `edgeInset` | 0.6 | outer row in from free edge |
| `splitAgreeDeg` | 15° | patch split, against the seed normal |
| `tubeSpreadDeg` / `tubeCurvedFrac` / `tubeMinArea` | 25° / 0.4 / 300 mm² | curved-region test |
| `contourSlopeMin` / `maxWander` | 0.15 / 0.10 | run direction / straightness gate |

Weld rule (`web/prop/clearance.js:137`): if `cosUp > 0.7`, welded when `d < gap*0.675`; else when `d < 0.205`.

### Tines (horizontal grip), `web/prop/tines.js`
- One layer tall (`tineH` 0.2 = slicer layer height), `tineW` 0.5, `tineOverlap` 0.3 (scaled by tip/0.6).
- Spacing `tineStep` 2.0 dense to `tineStepSparse` 5.0; default dense. `step = min(requested, run/minGripTines)`, `minGripTines` 3.
- `tineEdgeBand` 8, `tineMidFactor` 2 (sparser mid-wall), `tineTopClear` 0.5, `tineContactOffset` -0.01.
- `tineReach` 0.5, times `min(3, max(1, layer/0.2))`, plus `tineReachTip`. The reach only gates placement. The tine **ends on the part surface** (`kissEnds`), it does not penetrate.
- Heading: nearest part face's inward horizontal normal (skip if horizontal magnitude < 0.34), snapped to the wall's four axes.

### Wedge (`web/fins/wedges.js:51`, `PERP`)
For broad leaning faces a vertical wall cannot reach: a triangular blade across the face. `th` 1.2, `gap` 0.2, `footHalf` 3.0, `footH` 0.6, `pitch` 24 (Auto passes a coverage pitch 88/55/22 at 0/0.5/1, `web/fins/config.js:31-33`), `tStep` 1.5, `minH` 2, `inset` 2, `maxRow` 14, `minArea` 500 mm², `minWidth` 22.

### Traced fins (`web/fins/traced.js:62`), the current Auto default
`spacing` 9 (sparse 12, dense 6), `thFrac` 0.6 (width 0.6 of `th`), `cell` 1, `levelMerge` 1.2, `tinyArea` 12 mm², `bandHalf` 5, `minPiece` 6, `minSpoke` 10, `edgeInset` 1, `shifts` ±2, ±4, `jump` 2.5, `maxArc` 30, `overrun` 3, `level` 0.05, `coherent` 0.3, `radial` 0.9, `groupOverlap` 0.15, `infillDeg` 60°, `wedgeHeld` 0.5, `fillShare` 0.5, `fillMin` 10 mm², `gripZ` 5. The file says it is not print tested.

### Bed pad (`web/fins/config.js:16-28`, `web/fins/pad.js:12`)
Used when bed contact < 60 mm². `padH` 0.5, `padMargin` 4, `grab` 0.05 (negative means a gap), `cell` 1.2, `brimGap` 0.12, `brimCell` 0.1, `minGripOutline` 20. Styles: light (one layer, 0.12 off the first-layer outline), sure (0.5 thick, tacked), custom, auto. The 0.12 gap exists because slicers close gaps under 0.098 (`docs/FIN-SPEC.md`, "Bed pad styles").

### Sway brace and anchor fin (`web/sway.js:45`, off by default)
Vertical rib edge-on to a side face. `maxLeanDeg` 30, `minFaceH` 30, `minTopFrac` 0.4, `minPartH` 30; thickness `1.2 + 0.004*h`, max 2.4; base depth `reach` 0.15*h clamped 8..60 (optional uncapped); `topDepth` 4, `topClear` 1, `minRibH` 20; foot `footH` 0.6, `footHalf` 3, `footPad` 3; `gap` 0.2, `tineReach` 0.3, `tineW` 0.5, `tineSpacing` 6, `tineSpanMax` 1.5, `minTines` 3, `minGripShare` 0.3; stilt limit 40 or 0.4*h (Auto only); `pitch` 100, `maxPerFace` 4, `maxFaces` 4, `minBearingSep` 60°, `clearance` 1. Anchor: `minH` 5, depth up to 200%, faces leaning up to 45°.

### Gusset (`web/gusset.js:44`, hand placed only)
Triangle off an upright side, not reaching the plate. `angle` 50° (min 45), reach 3..40, `endDepth` 2, `wallProbe` 0.5, `wallShare` 0.8, `tineSpacing` 2, `maxUpright` 30°. One side tine in the first layer and one in the top layer.

### Other options (details in `docs/FIN-SPEC.md`)
Cutouts (:114 section; diamond, triangle, arch, lattice, honeycomb; 1.2 rails, 2 end posts, 1.6 webs, roofs at 1.4:1); wavy fins (:412; amplitude 1.5/1.0/0.6, wavelength 20); tall-wall ribs (:431; over 100, or over 50 and 6x length); wall ribs (:386); rim walls (:578); downhill and curved walls (:614, :631); arc walls (:540); rounded feet (:760).

### Nozzle scaling (`web/nozzle.js:46-95`), `k = nozzle/0.4`, `m = wallLines/2` (2, 4, 6, 8)
- One-line features scale both ways: `tip`, `tineW`, sway `tineW` = base*k.
- Structural widths only grow: `PROP.th`, `PERP.th` = `min(base*max(1,k)*m, TH_MAX 6)`. Sway `thMin/thMax` = `max(base*max(1,k), PROP.th)`; `thPerMm` = base*max(1,k).
- `footMin`, `footMax`, `squatBrimW` grow by `(th-1)/2` (brim capped at 5.5). Sway `wallHalf` grows with the wedge.
- `tipH = max(1.5, ((th-tip)/2)*tan 55°)`. `tineReachTip = max(0,(tip-0.6)/2)`. `edgeInset = 0.6 + tineReachTip`.
- Heights (tine, gaps, pad) follow layer height, not nozzle. Only 0.4 is tuned.
- `pinW` and `pinTipW` are not scaled.

## 4. Placement algorithm (`buildFins`, `web/fins.js`)

1. `buildTopology` once; `analyze` for the pose.
2. Apply "tunables" into module globals (`applyTunables` :103). Set print layer boundaries (`opts.levels`).
3. Unless Draw: apply Leave-bare marks and exclude tiny holes (`automaticTargets`).
4. Branch on mode: `draw` (seating and pad only), `prop` (walls without tines), `auto`, `full`.
5. **Auto and Full default to traced fins** (`laysTraced`, `web/fins/config.js:44`; `traced.js:958`):
   a. Sample red faces on a 1 mm plan grid; grow height-field sheets from the lowest point.
   b. Classify sheet: tiny (leave to fill), band (narrow ring), area.
   c. Direction: area-weighted downhill heading; cone takes long axis; level faces cross the predicted bridge lines; funnels get spokes. Overlapping areas share one line grid.
   d. Add cross fins to tall sets; arcs along bands, never a closed loop.
   e. Each line is built with the Draw wall builder (`drawnWall`), shifted ±2/±4 if refused.
   f. Fallbacks: wedges on unheld leaning faces; fill pass under mostly bare regions. Full adds rim fins and the whole fill pass.
6. **Region-by-region path** (curved walls, separate walls, or `traced:false`):
   a. Per region, `regionPatches`: tube region gets one line under its lowest points (`tubeLine`, `tracks.js:119`); else split into patches within 15° of the seed normal (`splitRegion` :45).
   b. `patchTracks` (:327): parallel rows. Direction is downhill if fitted slope ≥ 0.15, else across the slicer bridge lines. `n = max(1, round(width/rowSpan))`; `rowSpan` maps coverage 0/0.5/1 to 30/12/6 (`prop.js:118`). Add rows at free edges and low bands.
   c. Settle each contact line: `contactLine`, `lowerSag`, `contourTop`, `settleTop` (`contact.js`), so the top is `gap` below the surface across the whole tip width. Reject lines failing straightness 0.10.
   d. Trim to the longest buildable run; test flank clearance and welds; stand on the part if a floor is below, else on the plate; try squat walls when low.
   e. Sweep the solid; emit tines (or pins).
   f. **Races**: alternative layouts (flush end rows, raster, circular, rim, downhill, curved) are built per region and kept only if they hold more (`raceAgainst`, `raster.js:224`).
   g. Wedges on broad patches no wall serves; short walls for still bare regions.
7. Full fill (`fins/fill.js`): sample uncovered red into points, group by distance, add one Draw-built wall at a time along the line that holds most area. Rows of long walls first. Islands last.
8. Sway braces (optional), then wavy fins, tall ribs, turning.
9. Output `{triangles, padTriangles, fins:[{id, kind, line, triRanges, height, span, tines}], skipped{...}, unserved, bare{area,total}, floating, seating, sagRisk}`.

The build runs in one Web Worker (`web/finworker.js`). Printability (`fins/printability.js`) slices the supports per layer and reports starts, growth over 45° and too-narrow sections.

## 5. Orientation and strength (`web/orient.js`)

- Candidates: 12 largest normal clusters (normals quantised to 1/12) plus 6 axes, deduplicated at dot > 0.996 (:98). No convex hull.
- Pass 1 (:166): `overArea + 0.25*max(0, 200-bedArea) + 2*height + 2*droppedSlivers`.
- Pass 2 builds supports (`prop` mode) for `max(top+2, 5)` finalists (:197): `overArea + 2*supportVolume/1000 + 3*height + 0.5*max(0, 300-bedArea) + 2*holes + 5*wallsInBores + 1e6 if seated on a point`.
- Confidence from score separation: >0.25 high, >0.08 medium, else low (:226-230). Over 1,000,000 faces only pass 1 runs.
- **Never auto-applied**; it returns ranked suggestions.
- Strength is qualitative, for one user-placed load direction: `cross = |load·Z|`; ≤0.5 good, ≤0.866 mixed, else poor (`loadAlignment` :327). `suggestStrengthPose` (:346) picks minimum cross among poses with bedArea ≥ 1 and print cost ≤ best+60. `layerVerdict` (:309) flags the longest span standing upright.
- The model is FDM layer anisotropy. Inferred: it does not apply to resin scoring. Resin needs peel cross-section area per layer, islands, suction cups and support marks; none of that is here.

## 6. User editing and storage

- Draw shapes: line, 3-point curve, gusset, paint (`web/ui/drawshape.js:8`), plus sway brace and anchor clicks.
- Draw wall minimum length is 2 (`draw.js:31`) against 7 for Auto. A refusal returns a readable `reason`, and `cutAt` when the wall would enter the part.
- A stored wall (`drawnWalls`, `ui/walls.js:38`): `{kind?: 'sway'|'gusset', a, b, m?, n?, under?, capped?, anchor?}`, points in **part-local** coordinates. It stores intent, not mesh, so it re-sweeps after a pose change.
- **Paint is not stored as paint.** A stroke collects faces and brush "dabs". `commitPaint` (`walls.js:875`) turns them into straight walls via `paintedLines` (`paintwalls.js:144`; `pitch` 8, `minNz` 0.1, `mergeGap` 1, `minPiece` 4, `clearance` 3, `snapDeg` 12), then pushes `{a,b,under:true}`. Right-drag erases walls under the brush (`paint.js:170-182`).
- Removing an Auto fin stores a spatial key, matched with tolerance: across 0.4, along 2.5, height 0.35, z 1, bearing 0.15 rad (`ui/finkeys.js:27-31`). Errs toward a removed fin returning.
- "Leave bare" stores points on the part, resolved to regions per pose (`fins/leavebare.js` header).
- Undo is a **snapshot stack**, max 100, not a command log (`ui/history.js:38,79,117`): quaternion, walls, load, removed keys, bare marks, settings form.
- Sessions are saved inside the exported 3MF, version `v:1` (`ui/session.js:46-75`).

## 7. manifold-3d and boolean strategy

- **Support generation uses no booleans.** It emits overlapping closed solids and relies on the slicer to union them (`README.md:355-357`).
- Manifold (3.5.4, WASM, lazy loaded, `cut.js:33`) is used to subtract 3MF negative parts (`cutNegatives` :178), to step counterbores (`counterbore-cut.js`), and to partition supports into body, tine and interface materials with no overlap (`support-materials.js:123-152`).
- Input handling in `cut.js`: weld exact points, `mesh.merge()`, flip inside-out negative shells, drop stray slivers only from negatives (`MAX_STRAY` 0.01 of area), use `reserveIDs`/`faceID` to carry colours. An open part is left uncut and the reason is reported.
- For Vulcan (Inferred): our slicer must union the overlapping support solids itself, at slice level (non-zero fill on contours, as resin rasterising naturally does) or with a manifold union node. Unverified: maturity of Rust manifold bindings.

## 8. Resin changes

### What the repo already has (untested on any resin printer)
- `tineDir:'vertical'` replaces tines with pins (`prop/pins.js`): `pinW` 0.4 square, `pinTipW` 0.25, `pinDepth` 0.1 (0.05..1), 0.3 overlap into the wall. The wall top stays `gap` 0.2 below the part; the pin is the neck.
- A pin is placed only if all four corners hit the part within `LOOK` 2.0 (`PROBE` 0.05); depth halves down to 1/4 on thin sections, else no pin.
- `footGap` forced to 0 (`fins.js`, `applyTunables`), bed feet get scraper windows: `RESIN_FOOT` pad 1.5, window 2.0, strip 0.4, 45° undercut (`prop/resinfoot.js:20`). Rounded feet ignored.
- "Separate walls" exists because resin cures touching walls into one block (`fins/config.js` comment).
- Pins go only through `emitTines`. Inferred: sway and gusset tines stay horizontal in resin mode (`sway.js` has its own tine code; `PROP.tineDir` only changes its foot rounding). Verify.

### Needed for masked SLA (all Inferred, needs coupons)
1. **Contact:** use round or conical tips with a ball or penetration option from the resin support system, not square 0.25 mm posts. Share one "contact tip" type between fin and tree supports.
2. **Peel force:** every layer is pulled off the film. A solid 1.0 mm wall adds peel area and drag. Size contact count and tip diameter from the area added per layer. Orient walls to limit long lines parallel to the peel front.
3. **Coverage:** resin needs every island and the first layers of each low point. The 12 mm span, 12 mm² region floor and 45° default are FDM numbers. Run island detection **per slice mask** at printer resolution, not only on mesh vertices.
4. **Gap:** horizontal FDM "breakaway" gaps mean little. XY bleed and Z cure-through can weld a 0.2 flank or top gap. Make gaps resin-profile values and test.
5. **Anti-aliasing and pixel size:** features must be several pixels wide. Believed printer pitch is about 25 µm (285 mm / 11520 px = 24.7 µm), so 0.25 mm is about 10 px (arithmetic on the brief's figures).
6. **Cleaning:** resin traps between close parallel walls and in cups. Require drainage: cutouts or lattice walls, minimum wall spacing, no closed arcs, no walls inside bores. Uncured resin must wash out.
7. **Base:** replace bed pad and flanges with a raft with chamfered edge. Models are usually lifted 3-5 mm, so "standing on the plate" logic should target a raft height.
8. **Removal:** snapping by bending one-layer tines relies on FDM layer lines. Resin removal is by pulling or cutting the tip, often before post-cure.
9. FDM-only: nozzle scaling, wall lines, interface material, sway braces for nozzle drag.

Recommendation (Inferred): do not make fins the first resin support. Build point and tree supports first; add resin fins later as an option using this engine's line placement with resin contact tips.

## 9. Node-graph split and fixtures

Proposed (Inferred). Every node is pure: inputs plus parameter struct gives output.

| node | inputs | output |
|---|---|---|
| `WeldTopology` | `Mesh` | `Topology` (vertices, adjacency, normals, areas) |
| `Orient` | `Mesh`, `Rotation` | `PosedMesh` + offset |
| `SuggestOrientation` | `Topology` | `Vec<PoseCandidate>` (read only) |
| `DetectOverhangs` | `PosedMesh`, threshold | `Regions`, `FaceMask` |
| `DetectIslands` | `PosedMesh`, layer | `Points` |
| `ClassifyCoverage` | `Regions`, `MarkSet` (leave bare) | `TargetMask`, keep-out volumes |
| `PlanFinLines` | `TargetMask`, strategy, spacing | `Vec<ContactPath>` |
| `EditPaths` (draw, paint, delete) | `Vec<ContactPath>`, ops with stable IDs | `Vec<ContactPath>` |
| `SweepFins` | paths, `PosedMesh`, `PrinterProfile` | `SupportSet` (solids with owner and role) + refusals |
| `ContactFeatures` (tines or resin tips) | `SupportSet`, `ContactProfile` | `SupportSet` |
| `Braces`, `Ribs`, `Pad/Raft` | `SupportSet`, `PosedMesh` | `SupportSet` |
| `HeldAreaReport`, `Printability` | `SupportSet`, `PosedMesh` | `Report` |

Design rules drawn from their pitfalls:
- Pass parameters by value. Upstream mutates `PROP`, `FIN`, `PAD`, `SWAY`, `PERP` globals and had Worker desync bugs (`applyTunables` comment, `fins.js:80-100`).
- Give each path a stable ID and provenance. Spatial re-matching (finkeys) is a workaround we can avoid, but regenerated auto paths still need a matching rule.
- Keep refusal reasons as data; upstream lost them once (`buildFinsCore` comment).
- Layer height is a graph input: tines must equal one slicer layer.
- Races multiply build cost; upstream defers orientation builds above 1M faces for time. Plan BVH queries, per-region parallelism and cancellation.

Pitfalls to keep: seed-normal splitting, not neighbour creep; straightness by RMS/chord, not arc/chord; threshold epsilon; end-loading of tines off the part edge; no closed arcs.

**Reusable fixtures** (MIT repo; per-file provenance Unverified):
- `prototype/stress/models/*.stl`: cube, sphere, torus, tube, staircase, needle, lbracket and others.
- `tests/golden/*.json`: per-scene pose, wall count, tine count, fin heights and end points. `tests/golden.test.js` states the call defaults (threshold 45, layer 0.2, coverage 50). Its geometry hash will not survive a port; compare counts and endpoints with tolerance. Auto goldens reflect traced fins.
- `tests/fixtures/`: `bowl`, `dome_ceiling`, `ball_in_ball`, `torus_flat`, `counterbore_*`, `slot_*`, `issue25_*` STLs, `negative-parts/*.3mf`, `two-bodies.step`; generators `gen_*.py`.
- `prototype/calibration/*/print/` coupons (angle, gap, grip, span, pad). These are FDM; redo for resin.
- `tests/pins.test.js`, `resinfoot.test.js`, `islands.test.js`, `gusset.test.js`, `sway.test.js` as behaviour specs.

## UNREACHED

- `docs/FIN-SPEC.md`: parts of lines 276-652 were truncated on display (joined walls, circular, tube curve, arc, level traced fins sections, and part of gussets).
- `docs/IMPLEMENTATION-PLAN.md`, `NOZZLE.md`, `PERFORMANCE-SPEC.md`, `PLUGIN-CONFIG.md`, `REVIEW-2026-07-24.md`, `ROADMAP.md`.
- Engine read only by header or grep: `fins/traced.js` (body), `fill.js`, `coverage.js`, `rows.js`, `field.js`, `seating.js`, other `fins/*.js`; most of `prop/*.js` (anchors, arc, brace, bridge, circular, curved, downhill, lattice, raster, rim, judge, squat, turn, wave, etc.); `draw.js`, `planes.js`, `sway.js` and `gusset.js` bodies; `cutout.js`, `solids.js`, `inside.js`, `kiss.js`.
- Not opened: `plugins/cli`, `plugins/mcp` (tool names `fin_part`, `fins_only` only, `server.js:70,94`), `threemf*`, UI files other than those cited, test bodies.

## Open questions for the planner

- Is Vulcan's licence GPL-3/AGPL-3? It decides whether plugin code is usable; the MIT engine works either way.
- Should fins be in the first resin milestone at all?
- Must FDM output match upstream geometry, or only its behaviour?

## Decisions I made

- Cited functions by name where I had no exact line number.
- Reported traced fins as the default because `laysTraced` says so, although `FIN-SPEC.md` mostly describes region-by-region walls.
- Listed only headline defaults for rarely used options (wavy, ribs, cutouts, rim, downhill).
- Exceeded the 3,000 word target slightly so the default tables stay complete.
