# FDM slicing pipeline: PrusaSlicer and OrcaSlicer

Scope: how both slicers turn a mesh into G-code, and what a Rust slicer should port first. Read from local clones; defaults are the compiled-in ones, not vendor profile values.

Path shorthands:
- P = PrusaSlicer/src/libslic3r/src/libslic3r
- O = OrcaSlicer/src/libslic3r
- PC = PrusaSlicer/src/slic3r-shared/src/Slic3r/Biz/Config/Legacy/PrintConfig.cpp
- OC = O/PrintConfig.cpp

Note: this PrusaSlicer clone is a refactored tree (libslic3r, slic3r-domain, slic3r-biz-*, libpgcode, YAML presets). It does not look like the older 2.x layout.

## Licences
- Both repos ship GNU AGPL v3 (PrusaSlicer/LICENSE, OrcaSlicer/LICENSE.txt).
- Arachne (P/Arachne/WallToolPaths.cpp:1-2) and Lightning infill (P/Fill/Lightning/*:1-2) carry "Copyright (c) Ultimaker B.V." and "AGPLv3 or higher".
- Organic/tree support: "Tree supports by Thomas Rahm, losely based on Tree Supports by CuraEngine", AGPLv3 or higher (P/Support/TreeSupport.cpp:1-7).
- Inferred: translating any of this to Rust makes a derived work, so the program would have to be AGPL-3.0.
- Unverified: licences of third-party parts (Boost.Polygon is BSL-1.0; Clipper, libigl, CGAL differ) were not checked in the tree.

## 1. Pipeline, steps, invalidation, data

### Order (PrusaSlicer)
Print::process (P/Print.cpp:1485):
1. Per object, objects in parallel (tbb): make_perimeters (calls slice first), infill (calls prepare_infill first), ironing.
2. Sequential: generate_support_spots, then "supports needed" alert.
3. Per object in parallel: generate_support_material, estimate_curled_extrusions, calculate_overhanging_perimeters, calculate_extrusion_speed_limits.
4. Print-wide: wipe tower / tool ordering, then skirt and brim, then conflict check.
5. G-code export is a separate call (Print::process_gcode).

Step enums (PrusaSlicer/src/libslic3r/include/libslic3r/PrintSteps.hpp:8-47):
- Object: posSlice, posPerimeters, posPrepareInfill, posInfill, posIroning, posSupportSpotsSearch, posSupportMaterial, posEstimateCurledExtrusions, posCalculateOverhangingPerimeters, posCalculateExtrusionSpeedLimits.
- Print: psWipeTower, psAlertWhenSupportsNeeded, psSkirtBrim, psGCodeExport.
- SLA already has its own list: slaposAssembly, Hollowing, DrillHoles, ObjectSlice, SupportPoints, SupportTree, Pad, SliceSupports; slapsMergeSlicesAndEval, slapsRasterize.

prepare_infill order (P/PrintObject.cpp:317-453): detect_surfaces_type, prepare_fill_surfaces, discover_vertical_shells, process_external_surfaces, discover_horizontal_shells, bridge_over_infill, combine_infill.

make_perimeters also first adds extra perimeters where the layer above would fall into a gap (P/PrintObject.cpp:217-297).

OrcaSlicer object steps add posContouring, posSimplifyPath, posSimplifySupportPath, posDetectOverhangsForLift, posSimplifyWall, posSimplifyInfill (O/Print.hpp:123-130).

### Invalidation model
- Each step has a state Fresh / Started / Done / Dirty (P/PrintState.hpp:11). set_started/set_done wrap each step; cancel is checked with throw_if_canceled.
- Prusa: a config key maps to steps in a static table, and each step expands to a hand-written list of dependents (P/StepsInvalidation.cpp:20-135, table from :160). Example: posSupportMaterial invalidates curled estimate, speed limits, skirt/brim, wipe tower, export, but not perimeters or infill.
- Orca: same idea inside PrintObject::invalidate_step (O/PrintObject.cpp:1875). A code comment there records a real bug caused by a missed propagation entry (stale support paths after re-slice).
- cleanup() frees data of dirtied steps (P/PrintObject.cpp:990-1005).
- Inferred: this is a fixed DAG with cache flags. It is the wrong shape for a user-editable node graph. Vulcan should derive invalidation from declared node inputs and hashed parameters, never from hand lists.
- Pitfall: steps mutate shared layer data. Perimeters restore "untyped slices" before re-running (P/PrintObject.cpp:211-216, 328-336). Inferred: immutable per-node outputs avoid this.

### Main data structures
- Coordinates: integer, SCALING_FACTOR = 0.000001 mm per unit (P/libslic3r.h:57).
- PrintObject -> Layer[] (slice_z, print_z, height, upper/lower links, lslices = merged ExPolygons; P/Layer.hpp:153-190) -> LayerRegion per PrintRegion (P/LayerRegion.hpp:84-160): slices (surfaces typed top/bottom/bridge/internal), fill_surfaces, fill_expolygons, thin_fills, perimeters, fills.
- Output is a tree of ExtrusionEntity: ExtrusionPath, ExtrusionLoop, ExtrusionEntityCollection (P/ExtrusionEntity.hpp:45,195,335). Each path has a role, mm3_per_mm, width, height.
- Support layers are a separate list on PrintObject.

## 2. Mesh slicing and gap closing
Files: P/TriangleMeshSlicer.cpp; params in .../libslic3r/include/libslic3r/TriangleMeshSlicer.hpp.
1. Transform vertices: XY scaled to integers, Z left as float (:1931-1945 area, make_trafo_for_slicing).
2. For each facet, intersect with each Z in its range (slice_facet :237, slice_facet_at_zs :437), in parallel, giving IntersectionLines per layer.
3. Rule for horizontal faces on the plane: upward faces count as on the plane, downward faces do not (header comment).
4. make_loops (:1458): chain by triangle connectivity; then chain_open_polylines_exact (same direction, then reversed); then chain_open_polylines_close_gaps with a hard-coded max_gap = 2 mm (:1536-1538), longest chains first, nearest-endpoint lookup. A loop closes early only if the closing distance is under 30% of the chain length (:1362-1366).
5. make_expolygons (:1820): union with a fill rule, then morphological closing: offset +closing_radius, then -(closing_radius - extra_offset).

Settings:
- slice_closing_radius 0.049 mm in both (PC:3288, OC:7282).
- resolution (contour simplify) 0 mm (PC:2752). elefant_foot_compensation 0 mm (PC:396). xy_size_compensation is applied per region (P/PrintObjectSlice.cpp:183, 924-1024).
- SlicingMode: Regular (NonZero), EvenOdd, Positive (closes holes), PositiveLargestContour (vase mode).

This stage is shared with resin. Inferred: port it first; it is small and self-contained. Flag 2 mm gap closing to the user, since it can silently alter a broken mesh.

## 3. Walls

### Flow model (needed by both generators)
spacing = width - height*(1 - PI/4) (P/Flow.cpp:111-121). Volume per mm = height*(width - height*(1 - PI/4)) (:136). INSET_OVERLAP_TOLERANCE = 0.4 (P/libslic3r.h:63).

### Classic (P/PerimeterGenerator.cpp:1206)
- Onion loop i = 0..perimeters. First inset = ext_width/2; next inset = averaged external/internal spacing; then perimeter spacing (:1283-1325).
- With thin_walls, use offset2 (shrink then grow) and run medial_axis on what is lost, min width nozzle/3 (:1292-1303).
- Gaps = diff(offset(last, -d/2), offset(new, +d/2)); gap fill uses medial_axis (P/Geometry/MedialAxis.cpp).
- Contours and holes are then nested into an ordered loop tree.

### Arachne (P/PerimeterGenerator.cpp:996; P/Arachne/)
- WallToolPaths::generate (P/Arachne/WallToolPaths.cpp:490-570): clean outline (open/close offsets, simplify, fix self-intersections, remove degenerate and collinear points, drop small areas, Clipper union) -> BeadingStrategyFactory -> SkeletalTrapezoidation -> stitch -> remove small lines -> split inner contour -> simplify.
- BeadingStrategy stack: Distributed, Redistribute, Widening, OuterWallInset, Limited.
- Output: ExtrusionLine of junctions, each with its own width.
- Depends on a segment Voronoi diagram from boost::polygon (BC = PrusaSlicer/src/slic3r-biz-cgal-algorithms; BC/include/Slic3r/Biz/CGAL/Algorithms/Voronoi.hpp). Parabolic edges are discretised at 0.8 mm (SkeletalTrapezoidation).
- Pitfall: Boost can return broken diagrams (missing vertex, edge crossing input, etc). The wrapper detects six issue types and retries with rotated input (BC/src/.../Voronoi.cpp:44-75, 377). The outline cleaning comment says self-intersections are "absolutely" not allowed.
- Unverified: a Rust port of the Boost algorithm exists (crate boostvoronoi). Its robustness was not checked.

Defaults (same in both unless noted): generator Arachne (PC:4004, OC:8631); wall count Prusa 3 (PC:2640), Orca 2 (OC:5968); wall_transition_length 100%; wall_transition_angle 10 deg; wall_transition_filter_deviation 25% (Prusa); wall_distribution_count 1; min_feature_size 25%; min_bead_width 85% (PC:4018-4090, OC:8667-8750). thin_walls default true in Prusa (PC:3719), detect_thin_wall false in Orca (OC:8094). Orca wall_sequence default InnerOuter (OC:2756).

## 4. Surfaces and infill

### Surface detection (P/PrintObject.cpp:1017-1200)
Per layer and region:
- top = slices - upper layer lslices, then opening by ext_width/10.
- bottom = slices - lower layer lslices (same opening). This is the bridge type; with interface_shells, parts resting on other regions are plain bottom.
- No upper layer: all top. No lower layer: all bottom. Where top and bottom overlap (thin membrane), bottom wins except for very narrow slivers.
- The rest is internal.

Then: process_external_surfaces grows top/bottom by EXTERNAL_INFILL_MARGIN = 3 mm (P/libslic3r.h:66) and runs BridgeDetector for direction (P/LayerRegion.cpp:484-800). discover_vertical_shells / discover_horizontal_shells turn internal area near skins into solid for N layers (P/PrintObject.cpp:1373, 2919).

Defaults: Prusa top/bottom solid layers 3/3; Orca 4/3. Density 20% both. Prusa sparse pattern ipStars (compiled default), top/bottom ipMonotonic, fill_angle 45 deg, infill_overlap 25%, solid_infill_below_area 70 mm2 (PC:1607-3100). Orca sparse default ipCrossHatch (OC:3808). ensure_vertical_shell_thickness enabled.

### Infill engine
Fill::new_from_type (P/Fill/FillBase.cpp:46-67; O/Fill/FillBase.cpp:68-101). group_fills merges surfaces with equal parameters (P/Fill/Fill.cpp:153-362); Layer::make_fills (:484-520) sets bounding box, layer_id, z = print_z, angle. Direction = base angle + per-layer angle (rectilinear alternates 0/90; honeycomb 0/60/120) (P/Fill/FillBase.cpp:136-175, FillBase.hpp:168). The bounding box is the common anchor that keeps layers aligned.

### Which patterns can fill a hollow resin part
Pure functions of (region polygon, z or layer index, spacing, angle, common bbox):
- Rectilinear, AlignedRectilinear, Monotonic, MonotonicLines, Line, ZigZag: angle from layer index.
- Grid, Triangles, Stars: fixed line sets (P/Fill/FillRectilinear.cpp:3019-3050).
- Cubic: line shift dx = sqrt(0.5)*z (:3052-3060).
- Honeycomb: layer index mod 3. 3DHoneycomb: z and layer_id (P/Fill/Fill3DHoneycomb.cpp:150-175).
- Gyroid: z (P/Fill/FillGyroid.cpp:127, 185).
- Concentric: region only. Hilbert, Archimedean chords, Octagram: region and bbox.
- Orca only: CrossHatch (z, O/Fill/FillCrossHatch.cpp:211), TPMS-D, TPMS-FK (z). Orca Gyroid/TPMS can also take an optional mesh-derived adaptive field (O/Fill/FillGyroid.cpp:319).

Need precomputation over the whole object (not pure):
- AdaptiveCubic, SupportCubic: octree built from the mesh (P/Fill/FillAdaptive.cpp:1477).
- Lightning: a generator over all layers, queried by layer_id (P/Fill/FillLightning.cpp:13-40).
- Ensuring uses Arachne.

Inferred: all output is centre lines with a width. For resin, thicken them by offset into polygons and union with the shell. Gyroid and TPMS are better evaluated directly as implicit fields on the resin pixel or voxel grid. Sparse lines that are self-supporting in FDM may still trap resin, so drain paths must be checked (2D-line patterns form closed cells).

## 5. Supports

### Grid / snug (PrintObjectSupportMaterial::generate, P/Support/SupportMaterial.cpp:260-435)
1. top_contact_layers: overhang = layer - expand(lower_layer, d). d = 0.5*ext width when threshold is 0 (auto); else layer_height / tan(threshold+1 deg); 0 for enforced layers (:1173-1280). Bridges are removed; optionally build-plate only.
2. bottom_contact_layers: project contacts downward to where they land on the model.
3. Intermediate layer heights, then trim by object with Z gaps and XY gap.
4. generate_base_layers, trim tops by bottoms.
5. generate_interface_layers, raft, support layers, toolpaths.
Grid style: rotate by support angle, rasterise onto a grid of the support spacing with oversampling up to 8, seed-fill and trace contours (:530-640). Snug style: use the polygons directly, closed by support_material_closing_radius.

### Organic / tree (Prusa and Orca "organic")
Dispatch: P/PrintObject.cpp:3257-3275. generate_support_areas (P/Support/TreeSupport.cpp:3434-3600):
1. TreeModelVolumes: precompute collision and avoidance polygons per radius and layer.
2. generate_overhangs, then generate_initial_areas (tips plus roof interface) (:1237).
3. create_layer_pathing: propagate "influence areas" downward, merging branches; "inherently serial" (:2432).
4. create_nodes_from_area: pick a point in each area going back up (:2676).
5. Organic: organic_draw_branches (P/Support/OrganicSupport.cpp:1032). Smooth centre lines with 100 iterations of Laplacian/bilaplacian smoothing (:341-460), nudge spheres away from the model using AABB trees (max 0.5 nudge, :715-930), build branch tube meshes, slice them. smsTree style uses draw_areas instead.
6. Interface layers and toolpaths are shared with grid supports.

### Orca's own tree (slim / strong / hybrid)
TreeSupport::generate (O/Support/TreeSupport.cpp:1901): detect_overhangs -> contact nodes -> plan_layer_heights -> drop_nodes -> smooth_nodes -> draw_circles -> toolpaths. Tip radius grows at 45 deg, then by diameter angle (calc_branch_radius). Organic style there calls generate_tree_support_3D (the port of the Prusa code, TreeSupport3D.cpp). Styles: smsDefault, Grid, Snug, TreeOrganic, TreeSlim, TreeStrong, TreeHybrid (O/PrintConfig.hpp:363).

### Defaults

| Setting | Prusa | Orca |
|---|---|---|
| Enabled | None | false |
| Style | grid | default (auto type normal) |
| Overhang threshold | 0 = auto | 30 deg |
| Top Z gap | 0.2 mm | 0.2 mm |
| Bottom Z gap | 0 (compiled) | 0.2 mm |
| XY gap | 50% of width | 0.35 mm |
| Base spacing | 2.5 mm | 2.5 mm |
| Interface top / bottom layers | 3 / -1 (same as top) | 3 / 0 |
| Interface spacing | 0 | 0.5 mm |
| Organic branch angle / slow angle | 40 / 25 deg | 40 deg |
| Tip diameter | 0.8 mm | 0.8 mm |
| Branch diameter / growth angle | 2 mm / 5 deg | 2 mm organic, 5 mm other / 5 deg |
| Branch distance | 1 mm | 1 mm organic, 5 mm other |
| Top rate | 15% | not read |
| Double wall above diameter | 3 mm | wall count 0 |

Sources: PC:3310-3690; OC:6092-7961. Orca reads "-1" for bottom layers as "same as top" in vendor files (Unverified for code).

Inferred for resin: these generators emit per-layer polygons sized for extrusion. The Organic sphere-and-tube mesh stage and the collision/avoidance volumes are reusable for resin tree supports. Resin still needs its own tip sizing and support point placement (the SLA support code is outside this report).

## 6. Ironing
Algorithm, both (P/Fill/Fill.cpp:765-975; O/Fill/Fill.cpp:1707-1920):
1. Pick regions with ironing on: TopSurfaces (top layers > 0), TopmostOnly (no layer above), or AllSolid.
2. Group by equal parameters. Area = union of top surfaces (AllSolid also adds bottom and internal solid; whole slice if fully solid). Bridges are never ironed.
3. Inset the layer outline by 0.5*nozzle (Orca: ironing_inset if non-zero).
4. Fill with monotonic rectilinear at density 1, link_max_length 3*spacing, unsorted.
5. Flow: extrusion_height = layer_height * flow% * spacing / nozzle; mm3/mm = nozzle * extrusion_height. Role Ironing.

Differences: Prusa angle = fill_angle + 45 deg; uses the default layer height. Orca has a pattern choice, fixed or relative angle, per-filament overrides, and separate support ironing.

| Setting | Prusa | Orca |
|---|---|---|
| Enabled | false | type NoIroning |
| Type | TopSurfaces | (none) |
| Flow | 15% | 10% |
| Spacing | 0.1 mm | 0.1 mm (max 1) |
| Speed | 15 mm/s | 20 mm/s |
| Inset | nozzle/2 | 0 = nozzle/2 |
| Angle | +45 deg | 0 (added to top angle) |
| Pattern | rectilinear | rectilinear |

Sources: PC:2109-2197; OC:5163-5231, 7977-8009.

## 7. G-code
- Export is a tbb parallel_pipeline with 12 tokens, all stages serial in order: path smoothing -> generator (process_layer) -> spiral vase -> pressure equaliser -> cooling buffer -> find/replace -> file (P/GCode.cpp:1470-1570). Inferred: maps well to a Rust channel pipeline.
- Flavours: Prusa enum in slic3r-domain/GCodeFlavor.hpp (RepRapSprinter, RepRapFirmware, Repetier, Teacup, MakerWare, ... plus MarlinFirmware, PrusaFirmwareBuddy, Klipper). Orca: MarlinLegacy (default), Klipper, RepRapFirmware, Repetier, MarlinFirmware, ... (O/PrintConfig.hpp:52). Flavour changes temperature, acceleration, fan and retract commands in GCodeWriter (P/GCode/GCodeWriter.cpp:73-720).
- Templates: start_gcode, end_gcode, before_layer_gcode, layer_gcode, filament start gcode, processed by PlaceholderParser, a small language with {if}/{elsif} and array variables (P/GCode.cpp:1192, 1397, 1673). Temperature commands are auto-added unless the start template already sets them (:1184-1196). Compiled default start: "G28 ; home all axes / G1 Z5 F5000 ; lift nozzle"; end: M104 S0, G28 X0, M84 (PC:1055, 3205).
- Cooling (P/GCode/CoolingBuffer.cpp): if layer_time < slowdown_below_layer_time, fan = max and moves are slowed to stretch the layer, down to min_print_speed; if < fan_below_layer_time, fan interpolates between max and min; off for first N layers; ramp to full_fan_speed_layer; bridge fan separate (:914-1130, 1160-1220). External perimeters can be kept from slowing first.
  - Defaults Prusa: fan_below 60 s, slowdown_below 5 s, fan 35-100%, min speed 10 mm/s, fan off 3 layers. Orca: 60 s, 5 s, 20-100%, 10 mm/s, 1 layer.
- Seams: aligned (default both), nearest, random, rear; Orca adds aligned_back and scarf seams (default off). Prusa's placer raycasts surface visibility from mesh samples, adds convex/concave angle modifiers, and handles overhang points and painted enforcers (P/GCode/SeamPlacer.hpp, SeamAligned.cpp:193-204, ModelVisibility.hpp:31-52).
- Retraction: skipped for travels shorter than retract_before_travel (P/GCode.cpp:3796-3803); other conditions exist in that function (not read in full). _retract handles firmware G10/G11 and volumetric E (P/GCode/GCodeWriter.cpp:526-600). Defaults Prusa: 2 mm, 40 mm/s, lift 0, travel 2 mm. Orca: 0.8 mm, 30 mm/s, z_hop 0.4 mm. use_relative_e_distances compiled default false (Prusa).
- Time estimate: libpgcode re-parses the G-code and runs a firmware-like planner (TimeMachine, TimeBlock trapezoids with entry/cruise/exit, acceleration, jerk, junction deviation; TimeBlock.cpp:14-70, TimeProcessor.cpp:75-100). machine_limits_usage default TimeEstimateOnly.
- Preview is driven by comment tags in the G-code (";TYPE:", ";LAYER_CHANGE", width/height tags; libpgcode/include/Slic3r/Biz/libpgcode/Types.hpp:296-316). The processor's result feeds the viewer.
- Inferred: for Vulcan, preview from the in-memory toolpath, and keep a G-code parser only for imports and time.

## 8. Profiles

### OrcaSlicer (JSON) - easiest to import
- Layout: resources/profiles/<Vendor>.json (name, version, machine_model_list with sub_path, plus process/filament/machine lists) and <Vendor>/{machine,filament,process}/*.json.
- Keys: type (machine|filament|process), name, inherits (single parent name), from (system|user), setting_id, filament_id, instantiation ("false" = abstract base), include, renamed_from (O/Preset.hpp:55-90).
- Values are strings; per-extruder values are arrays of strings ("nozzle_diameter": ["0.4"]). Only overrides are stored.
- Compatibility: compatible_printers (list of printer preset names) wins; if empty, evaluate compatible_printers_condition, e.g. 'printer_notes=~/.*MK4S.*/ and nozzle_diameter[0]==0.4'. A parse error means "compatible". A user printer also matches its parent's list (O/Preset.cpp is_compatible_with_printer). Process has compatible_prints_condition on filaments.
- Machine holds build and step-height limits: min_layer_height, max_layer_height, nozzle, start/end G-code, retraction.

### PrusaSlicer in this tree (YAML)
- resources/presets/prusa-research-fff/PrusaResearch/*.yaml plus vendor.yaml and .idx; SLA under prusa-research-sla.
- A file has kind (print|filament|sla_material|...), id, name, inherits (list, '*name*' = abstract), features, values, and recursive variants, each with a condition expression such as tool.nozzle_diameter == 0.4, printer.base_model == "MK3", print.layer_height == 0.05, and unconditional_inherits.
- In code: PresetNode tree with ConditionMatchMode FirstMatch/AllMatches, origin System/User/Runtime (slic3r-domain/include/Slic3r/Domain/Preset/PresetTree.hpp). Hardware is a separate HwConfig (tools, feeders, slots) (HwConfig.hpp).
- SLA resin profiles use the same scheme (exposure_time, initial_exposure_time per printer and layer height).

### Older INI format
Prusa's legacy INI bundles use [printer:name]/[filament:name]/[print:name] sections with inherits and the same condition keys. Unverified: no INI bundle or INI loader was opened in this study.

Inferred design for Vulcan: store machine-tied profiles natively (material carries machine IDs or a condition), single "inherits" plus overrides. Import Orca JSON first. A Prusa YAML importer needs a condition-expression evaluator. Copying a profile to another machine = flatten, then retarget.

## 9. Port order
Inferred throughout. Resin comes first, so build shared geometry first.

First (also serves resin):
1. Integer polygon core: union, difference, offset, offset2, ExPolygon nesting. Everything depends on Clipper-like operations. Unverified: check robustness of Rust options (clipper2 bindings, i_overlay).
2. Triangle slicer with loop chaining, gap closing and closing radius.
3. Surface classification by layer difference (about 100 lines of logic).
4. Pure-function infills: rectilinear/monotonic, grid, cubic, gyroid.

Minimum FDM slicer:
5. Flow maths, classic walls without thin walls and gap fill at first.
6. Solid top/bottom shells (simple N-layer propagation).
7. Path ordering, GCodeWriter for Marlin and Klipper, simple templates, retraction, nearest/rear/aligned seam, skirt and brim.
8. Cooling slowdown and fan; trapezoid time estimate.
9. Orca JSON profile import.

Later:
- Arachne: large (skeletal trapezoidation, beading stack, Voronoi repair). Classic walls work without it.
- Gap fill and thin walls: need medial axis, so also Voronoi.
- Bridge detection and bridge_over_infill; vertical-shell heuristics.
- Grid/snug supports, then organic (collision volumes and influence areas are complex). Resin supports are separate work.
- Ironing: small once rectilinear fill and top surfaces exist; a cheap early feature after step 7.
- Visibility seams, scarf, pressure equaliser, arc fitting, adaptive cubic, lightning, multi-material and wipe tower.

## Open questions for the plan
- Is AGPL-3.0 accepted? Porting requires it.
- Which G-code flavour and FDM printer should be the first test target? The user has none, so FDM output can only be checked by preview, a simulator, or comparison with Orca.
- Should Vulcan import Prusa YAML or only Orca JSON?

## Not read
SLA support generation and pad; support toolpath generation and SupportParameters; bridge detector internals; discover_vertical_shells and bridge_over_infill bodies; beading strategy internals; PlaceholderParser grammar; pressure equaliser; wipe tower; full retraction conditions; Prusa preset loader code; legacy INI loader.

## Decisions made
- Reported compiled defaults, not vendor profile values.
- Read PrusaSlicer as the primary source and Orca where it differs.
- Did not run either slicer.
