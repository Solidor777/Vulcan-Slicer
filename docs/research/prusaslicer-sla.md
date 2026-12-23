# PrusaSlicer 3.0.0-beta1: resin (SLA) printing

Scope: how PrusaSlicer handles resin printing. (1) pipeline and invalidation, (2) support points, (3) support trees, (4) hollowing and drain holes, (5) pad, (6) raster and corrections, (7) what can be translated to Rust, with dependencies and licences. Research input for Vulcan Slicer.

Paths: `L/` = src/libslic3r/src/libslic3r/. `Defs` = src/slic3r-domain/src/Slic3r/Domain/ConfigDefsSLA.cpp. All under PrusaSlicer. "Inferred:" marks my reasoning. "Unverified:" marks claims I did not check.

## Planner summary

- Slices are made by 2D booleans per layer. Hollow interior and drain holes are CSG parts. No mesh boolean is needed for print output.
- Steps form a fixed linear chain per object. It is not a graph. Vulcan needs its own design here.
- There is no resin infill code in L/SLA (a search for "infill" found nothing).
- Organic supports are not implemented for SLA.
- This SLA path does not write Anycubic formats.
- The SLA code is AGPL-3.0. Copying or translating it makes Vulcan a derivative work (Inferred, not legal advice).

## 1. Pipeline and invalidation

Object steps run in this order (L/SLAPrintSteps.cpp:1700-1712; L/SLAPrint.cpp:1153-1180), then two print steps.

| Step | Function (SLAPrintSteps.cpp) | Reads | Writes |
|---|---|---|---|
| Assembly | mesh_assembly :518-529 | model volumes, transform | CSG part list (positive, negative, splits); clears later data |
| Hollowing | hollow_model :531-577 | CSG list, hollowing_* | interior mesh, added as a Difference part |
| DrillHoles | drill_holes :580-595 | drain holes | cylinder CSG parts; preview mesh |
| ObjectSlice | slice_model :652-724 | CSG list, layer heights, corrections, elevation | 2D model slices; slice index; support generator data (:621-642) |
| SupportPoints | support_points :787-923 | slices, preview mesh, blockers/enforcers | list of support points |
| SupportTree | support_tree :925-957 | points, mesh, config | support triangle mesh |
| Pad | generate_pad :959-1001 | support mesh, model mesh | pad mesh |
| SliceSupports | slice_supports :1006-1031 | support and pad meshes, heights | support slices |
| Merge | merge_slices_and_eval_stats :1372-1581 | all objects' slices, instances | merged layers, area, volume, print time |
| Rasterize | rasterize :1609-1678 | merged layers | one encoded file per layer |

Layers. The first layer is initial_layer_height thick and starts at bbox minZ minus elevation. Its slice plane is at half height. Later layers step by layer_height, also sliced mid-layer (:659-681). Slicing uses slice_closing_radius and a mode: Regular, EvenOdd, CloseHoles (:708).

CSG slicing (L/CSGMesh/SliceCSGMesh.hpp:50-129). Each part is sliced alone. Per layer, union appends polygons; difference and intersection use Clipper. A stack handles grouped operations. A final union cleans each layer. Layers run in parallel.

Preview mesh (:414-516) is separate. It tries a union, then CGAL booleans, then a legacy hollow and drill path, then a voxel preview (:386-411).

Print time per layer = tilt or peel time plus exposure. Initial exposure fades to normal over faded_layers. A layer is "fast" if its area is at most display area times area_fill (:1372-1581).

### Invalidation

- L/SLAPrint.cpp:425-504: invalidating an object step also invalidates every later object step and both print steps. Merge invalidates Rasterize. :506-524 adds dependants.
- :551-677 maps option keys to the first dirty step. :681-691 looks up each changed key with `.at`, so an unknown key throws.
  - ObjectSlice: layer_height, faded_layers, slicing_mode, slice_closing_radius, supports_enable, support_tree_type, support_object_elevation, pad_enable, pad_around_object, pad_around_object_everywhere, pad_wall_thickness.
  - SupportPoints: support_points_density_relative, support_enforcers_only.
  - SupportTree: most support_* and branchingsupport_* keys, pad_object_gap.
  - Hollowing: hollowing_*. Pad: other pad_*.
  - Merge: exposure, display, tilt.
  - All steps: gamma_correction, material_correction* (:589, :599-602).
- Changed support points dirty SupportPoints; changed drain holes dirty DrillHoles (:375-386). Instance changes dirty only Merge (:776-784). A transform change other than XY shift or Z rotation recreates the object (:196-206, :346).

Inferred: caching is per object and per step. There is no per-layer cache.

## 2. Support points (L/SLA/SupportPointGenerator.{hpp,cpp})

Inputs: 2D slices per layer and their heights; density_relative; head_diameter (0.4 mm); a support curve; island sampling config; max_allowed_distance 1 mm; permanent (manual) points.

### Preparation (parallel), cpp:973-1089

1. One LayerPart per ExPolygon per layer.
2. Link each part to parts above and below by bbox overlap plus polygon intersection. Any overlap counts.
3. Remove small parts (minimal_bounding_sphere_radius 0.2 mm, :1042).
4. Sample overhang outline: current minus previous parts, every 2 mm (:419-491).
5. Find peninsulas (:577-692). peninsula_min_width 2 mm, self_supported_width 1.5 mm. If part minus (below offset 2 mm) is not empty, the peninsula is part minus (below offset 1.5 mm). Edges are tagged as outline or land.
6. extend_shape = part offset by removing_delta 5 mm.

### Generation (sequential, bottom up), cpp:1479-1570

1. Each live point gets an influence radius from the curve and the height above it.
2. A part with nothing below is an island: sample it with uniform_support_island.
3. Otherwise merge the point grids of the parts below (:227-251). Drop points outside extend_shape, so the same XY can be supported again later.
4. Sample peninsulas.
5. Overhangs (:261-295), greedy: for each outline sample, if no point's current radius covers it, add a point (type slope).
6. Remove permanent points from the output at the end.

Curve (radius mm, height mm), linear between: (3.2, 0), (4, 3.9), (5, 15), (6, 40). Radius is divided by sqrt(density) (:1462-1473).

After generation, points move to the mesh: ray up and down, take the nearer hit if within one layer height, else the closest surface point (:1572-1625). Then enforced points are kept, blocked points removed (SLAPrintSteps.cpp:733-783). If the user edited the points, generation is skipped and theirs are used (:810-817).

Pitfall: cpp:588 `assert(below_self_supported.empty());` looks inverted (Inferred).

### Island sampling (L/SLA/SupportIslands/)

UniformSupportIsland.cpp:2658-2803:
1. Simplify the outline (0.05 mm).
2. If it fits within the head radius, place one centre point.
3. Build a Voronoi diagram of the edges (boost::polygon). On failure, place one centre point.
4. Build a skeleton graph and its longest path. One and two point cases use the length limits below.
5. Split into thin and thick parts by width, with hysteresis (:1768-1803). Thin parts get points along the skeleton (:678-780). Thick parts get outline points plus an inner field (:1642-1660).
6. Relax iteratively, Lloyd style (:414-570), with a variant for permanent points. Cells come from CGAL Voronoi (include at :36).

Peninsulas use outline plus inner sampling, then the same relaxation (:2804-2843).

SampleConfigFactory, with head diameter d = 0.4:

| Value | Rule | mm |
|---|---|---|
| one point max length | pi*(d/2)^2*2.9 + 1.3 | 1.66 |
| two point max length | 3.9 x one | 6.49 |
| thin_max_width | 2.5 x one | 4.16 |
| thick_min_width | 2.15 x one | 3.58 |
| thin_max_distance | 0.8 x two | 5.19 |
| thick_inner_max_distance | two | 6.49 |
| thick_outline_max_distance | 0.75 x two | 4.87 |
| min_distance_from_outline | head radius | 0.2 |

Also minimal_move 0.1 mm, count_iteration 30, max_align_distance = two/2, min_part_length = thin_max_distance. apply_density clamps density to 0.1 or more; it divides thin and outline distances by density and inner by sqrt(density). The mm column is my arithmetic.

## 3. Support trees

Dispatch: L/SLA/SupportTree.cpp:27-63. Default, Branching, and Organic (an empty TODO at :45-48, produces nothing). The UI lists only Default and "Branching (experimental)" (Defs:541-548).

### Data structures (L/SLA/SupportTreeBuilder.hpp)

- Junction {r, pos}.
- Head {dir, pos, r_back, r_pin, width, penetration, pillar_id, bridge_id}. Full width = 2 r_pin + width + 2 r_back - penetration. Junction = pos + (fullwidth - r_back) * dir.
- Pillar {height, r_start, r_end, endpt, starts_from_head, start_junction_id, bridges, links}. Always vertical.
- Pedestal {pos, height, r_bottom, r_top}. Anchor = reversed head on the model. Bridge {r, startp, endp}. DiffBridge adds end_r.
- The builder holds one vector per type behind a spin mutex, plus a mesh cache.

Meshing (SupportTreeMesher) emits spheres, cylinders (45 steps), pinheads and cones into one triangle soup. Inferred: overlaps are only unioned when sliced.

### Collision test

A beam is a ring of 8 or 16 rays on a cone surface, cast against an AABB mesh tree; the nearest hit wins (L/SLA/SupportTreeUtils.hpp:115-191). Pinhead test uses 16 rays (:193-279).

### Default tree (L/SLA/DefaultSupportTree.cpp:57-167)

1. add_pinheads (:382-523): merge points closer than 0.1 mm; take surface normals; skip normals with polar angle below 180 - 150 deg; clamp to at least 180 deg - critical angle. If the head collides, a genetic optimiser (NLopt, seed 0) searches polar, azimuth and width. Then retry with the smaller fallback radius. A point that still fails is dropped silently.
2. classify (:525-572): a head with a clear ray down is a ground head. Others go to the model, or are invalid if buildplate_only. Ground heads cluster when XY distance < 2 x base radius and 3D distance < max_bridge_length.
3. routing_to_ground (:574-644): the cluster's central head gets a pillar. Others bridge to it at no less than the critical angle (:279-360), else find another pillar, else get their own.
4. routing_to_model (:756-785, parallel): nearby pillar, else route to ground (:261-297 optimises two angles), else pillar with an anchor on the model (:666-717), else warn and drop.
5. interconnect_pillars (:787-998): link each pillar to up to 3 neighbours within max_pillar_link_distance (scaled by radius) with zigzag bridges, or crosses. Pillars over 15 mm need 1 link, over 35 mm need 2; otherwise add up to 3 helper pillars.
6. Zero elevation: create_ground_pillar angles outward to keep clear of the model (L/SLA/SupportTreeUtilsLegacy.hpp:97-220). Long thin pillars are widened (:36-89).

### Branching tree (L/SLA/BranchingTreeSLA.cpp:370-440; L/BranchingTree/)

1. Merge points within 0.1 mm. Place heads in parallel. Head junctions are leaves.
2. Build a point cloud: mesh surface samples and bed samples (spacing 0.5; bed is model bbox + 10 mm). Mesh samples are empty if buildplate_only. Mesh sampling uses igl::random_points_on_mesh (PointCloud.cpp:59).
3. Pre-compute a way down for each leaf (deepsearch_ground_connection, SupportTreeUtils.hpp:599-721: NLopt MLSL + Subplex over polar, azimuth, length; 5000 global and 100 local iterations).
4. build_tree (BranchingTree.cpp:18-175): priority queue, highest leaf first. Query K nearest (K = 5, doubling). Choose: ground bridge to bed; anchor to mesh; merge with another node at a computed merge point (new junction goes back in the queue); or join a lower node with a free child. If nothing works, try ground, else discard the subtree.
5. Node {id, left, right, pos, Rmin, weight}: a binary tree. Spatial index is a boost::geometry R-tree. Distance rules at PointCloud :155-199: a merge is rejected below ground + 2 Rmin or past max_bridge_length.
6. Radius = Rmin + 0.05 x widening_factor x weight (:46-53). Bridges are rejected above max_weight_on_model (:274-304). Merge point maths: SupportTreeUtils.hpp:874-944.

Bug: calculate_anchor_placement (SupportTreeUtils.hpp:833-858) computes `ret` but ends with `return anchor;`. It returns an anchor even when optimisation failed. The caller still runs a collision check (BranchingTreeSLA.cpp:287-301). Do not port this as is.

### Defaults (Defs, loop at :1072; "branching" prefix gives the same set)

| Parameter | Default | Line |
|---|---|---|
| head_front_diameter | 0.4 mm | 1084 |
| head_penetration | 0.2 mm | 1097 |
| head_width | 1.0 mm | 1111 |
| pillar_diameter | 1.0 mm | 1125 |
| small_pillar_diameter_percent | 50% | 1140 |
| max_bridges_on_pillar | 3 (branching 2) | 1155 |
| max_weight_on_model | 10 | 1173 |
| pillar_connection_mode | dynamic (zigzag, cross, dynamic) | 1187 |
| buildplate_only | false | 1203 |
| pillar_widening_factor | 0.5 (0..1) | 1220 |
| base_diameter | 4 mm | 1234 |
| base_height | 1 mm | 1247 |
| base_safety_distance | 1 mm (0.5 used if about 0) | 1264 |
| critical_angle | 45 deg | 1278 |
| max_bridge_length | 15 mm (branching 5) | 1291 |
| max_pillar_link_distance | 10 mm | 1308 |
| object_elevation | 5 mm | 1323 |

Also supports_enable true (:531), support_points_density_relative 100% (:571).

Compile-time (SupportTree.hpp): normal cutoff 150 deg; safety distance 0.5 mm; max solo pillar 15 mm; max dual pillar 35 mm; optimiser 2000 iterations, tolerance 1e-10; cascade neighbours 3. The C++ struct defaults differ from the UI ones; the UI values win through make_support_cfg (SLAPrint.cpp:72-150).

## 4. Hollowing and drain holes (L/SLA/Hollowing.{hpp,cpp}, L/OpenVDBUtils.cpp)

Library: OpenVDB (11.0.0 in deps).

Settings: hollowing_enable false; min_thickness 3 mm (1..10, Defs:757); quality 0.5 (0..1, :769); closing_distance 2 mm (0..10, :787).

Voxel scale, voxels per mm (Hollowing.cpp:642-670):
- divider = max(1, volume / 500000 mm3)
- min = max(3.5 / thickness, 1)
- max = max(min, 8 / divider)
- scale = min + (max - min) x quality

Inferred: a small model at defaults gets about 4.6 voxels/mm (0.22 mm voxels).

Algorithm (Hollowing.cpp:86-134; Hollowing.hpp):
1. Voxelise the CSG with 3-voxel bandwidths. Mesh to grid splits the mesh into parts, drops zero-volume ones, runs meshToVolume on each and unions them (OpenVDBUtils.cpp:108-169).
2. Rebuild the level set at 0.
3. Dilate the narrow band (dilateSdf, :209-244).
4. With closing distance D > 0: rebuild at -(t + D), dilate, then take iso D. This shrinks by t + D and grows by D, rounding the cavity. With D = 0, iso = -t.
5. volumeToMesh, adaptivity 0. Then lossless decimation and vertex merge (SLAPrintSteps.cpp:531-577).

Combination: the interior is a Difference CSG part; holes are more Difference parts; section 1 slicing combines them in 2D.

Drain hole (src/slic3r-domain/include/Slic3r/Domain/SLA/DrainHole.hpp:8-25): pos, normal, radius 5.0, height 10.0, failed; 32 steps; 1 mm stick-out. It is a plain cylinder. Unverified: the UI may use other defaults.

A legacy path (Hollowing.cpp:704-792) cuts holes with CGAL for preview. It jitters position and normal with random_device. Also :297 onwards trims triangles inside the interior.

## 5. Pad (raft) (L/SLA/Pad.cpp)

Defaults: pad_enable true (Defs:581); wall_thickness 2 mm (:594); wall_height 0 (:611); brim_size 1.6 (:625); max_merge_distance 50 (:640); wall_slope 90 deg, 45..90 (:663); around_object false (:697 area); object_gap 1 mm; connector stride 10, width 0.5, penetration 0.3 (:709-734).

Algorithm:
1. Blueprint: slice the lowest part of the support mesh (and model, if needed) every 0.1 mm, simplify at 0.1 mm, union (:484-522; SupportTree.cpp:65-100). The model is included only with supports off or embedded-object mode.
2. Three modes (:464-480):
   - Below: concave hull of support and model outlines, then a rounded outward offset.
   - Around object: hull, minus the model offset by object_gap, with break-off sticks cut into that outline (:65-132). Keep only parts that touch a support.
   - Around everywhere: same, but keep all parts.
3. Hull merge distance = 3.6 x wall_thickness + max_merge_distance (:151). Outer offset = brim + wall_height / tan(slope) (:146).
4. Extrude: sloped outer walls with bottom inset (thickness + wall_height) / tan(slope); optional raised-rim cavity (:365-393); triangulated top and bottom; straight inner walls (:395-444).
5. PadConfig::validate rejects a brim too small for the slope (:534-544).

"Zero elevation" means pad_enable and pad_around_object both true (SLAPrint.cpp:66-69).

## 6. Raster, anti-aliasing, corrections

### Raster (L/SLA/AGGRaster.hpp, RasterBase.{hpp,cpp}, L/Format/SL1.cpp:40-68)

- AGG scanline rasteriser, 8-bit grey, white on black, contour plus holes, one render pass per ExPolygon.
- One full width x height buffer per layer. Encoded to PNG with miniz.
- Pixel size = display size / pixel count; swapped for portrait. Trafo handles orientation and mirror.
- Display defaults: 120 x 68 mm, 2560 x 1440, mirror_x true, mirror_y false, portrait (Defs:61-123).
- Anti-aliasing is AGG's XY edge coverage only. I saw no Z anti-aliasing, blur or grey-level range setting.
- gamma_correction 1.0, range 0..1 (:269). Value > 0 applies a power curve. Value 0 gives a hard threshold at 0.5, that is, no anti-aliasing. The code's middle branch for gamma = 1 can never run.
- Inferred: at 11520 x 8640 each buffer is 99.5 MB. Parallel layers will use gigabytes. Vulcan should rasterise by tiles or spans and encode run-length directly.
- Formats (SLAPrintSteps.cpp:1583-1652): sl1, sl1s, zip write PNG; sl1svg writes SVG; pwmo, pwmx and similar throw UnsupportedOutputFormat.

### Corrections (SLAPrintSteps.cpp:347-384)

Order, applied to slices:
1. relative_correction {x,y} and z (default 1) times material_correction scale the model transform earlier (SLAPrint.cpp:1376-1390 area; Defs:187).
2. absolute_correction (0 mm, Defs:233): polygon offset on every layer.
3. Elephant foot: first faded_layers layers (10, range 3..20). Amount fades linearly from elefant_foot_compensation to 0. min width = elefant_foot_min_width / 2 (0.2, Defs:244). L/ElephantFootCompensation.cpp:557-610 shrinks by a variable amount based on local width: none below the minimum width, full on wide areas, smoothed in between.
4. Z (cure-through) correction, model slices only: zcorrection_layers (0, Defs:254). Each layer becomes its intersection with the N layers below (L/SLA/ZCorrection.cpp:12-17, hpp:30-80). A depth-in-mm variant with a depth map also exists (cpp:19-60).

Pitfall: :349 returns early for support slices once the support mesh tree exists, so supports and pad get none of these (Inferred from the condition).

Exposure defaults: exposure_time 10 s, initial_exposure_time 15 s (Defs:394-437). layer_height default 0.3 (ConfigCommon.cpp:137-148), slice_closing_radius 0.049 mm. Presets likely override these (Unverified).

## 7. Porting to Rust, dependencies, licences

Root LICENSE is AGPL-3.0. A search of L/SLA and L/BranchingTree found no per-file licence headers.

| Part | Ease (Inferred) | Depends on |
|---|---|---|
| Z correction | very easy | 2D booleans |
| Elephant foot | easy to moderate | Clipper, EdgeGrid |
| Raster | easy; rewrite | AGG, miniz |
| Pad | moderate | Clipper offsets, own ConcaveHull, triangulation |
| CSG layer slicing | easy once a mesh slicer exists | TriangleMeshSlicer, Clipper, TBB |
| Support point generator | moderate | Clipper, boost small_vector, AABBMesh |
| Island sampling | hard; large | boost::polygon Voronoi, CGAL Voronoi, own graph code |
| Default tree | moderate to hard | NLopt, Eigen, AABBMesh (igl::Hit type), TBB |
| Branching tree | moderate; most self-contained tree | NLopt, boost R-tree, libigl sampling |
| Hollowing | algorithm easy, library hard | OpenVDB; CGAL only for preview |

| Dependency | Version in repo | Licence |
|---|---|---|
| AGG | 2.4 (bundled_deps/agg/agg/copying) | own permissive text or modified BSD (read) |
| miniz | bundled | MIT (read) |
| CGAL | 5.6.2 | Unverified: GPL-3.0+ or LGPL-3.0+ by package |
| OpenVDB | 11.0.0 | Unverified: MPL-2.0 |
| Boost | 1.86.0 | Unverified: BSL-1.0 |
| NLopt | 2.5.0 | Unverified: MIT and LGPL mix |
| libigl | not pinned in the files I searched | Unverified: MPL-2.0 |
| Eigen | 3.4.0 | Unverified: mostly MPL-2.0 |
| oneTBB | 2021.12.0 | Unverified: Apache-2.0 |
| Qhull | 8.1-alpha3 | Unverified: own permissive |

(Versions from deps/+*/*.cmake.) The Voronoi wrapper uses boost::polygon (slic3r-biz-cgal-algorithms Voronoi.hpp:19, :36); VoronoiDiagramCGAL.cpp:4-8 uses CGAL.

Rust replacements (all Unverified): Clipper2 bindings or i_overlay for 2D booleans; boostvoronoi for segment Voronoi; a BVH crate such as parry3d for ray casts; rayon for TBB; a small own optimiser for NLopt; an own sparse signed distance field, or vdb-rs style bindings, for OpenVDB.

### Design lessons for Vulcan (Inferred)

- Make hollow, holes and supports graph nodes that output geometry or CSG parts. The CSG list is a good model for both resin and FDM.
- Determinism matters for history replay. Fix every seed. Watch: libigl random sampling, random_device in preview drilling, and parallel appends to the support builder.
- Keep manual points and holes as node data, apart from generated output.
- Cache per node and per layer range.

## UNREACHED

Not read, or read only as search hits:
- L/SLA: SupportTreeBuilder.cpp, SupportTreeMesher, ConcaveHull.{hpp,cpp}, Clustering, SpatIndex, RasterToPolygons, ZCorrection.hpp beyond the interface and the rest of ZCorrection.cpp.
- L/SLA/SupportIslands: most of UniformSupportIsland.cpp (only entry points and signatures), SampleConfigFactory beyond its values, SupportIslandPoint.
- L/CSGMesh: VoxelizeCSGMesh and the other headers except SliceCSGMesh.hpp.
- L/OpenVDBUtils.cpp outside lines 105-339.
- L/BranchingTree/PointCloud.cpp sampling details.
- SupportTreeUtils.hpp pinhead optimisation body (about :300-418).
- ElephantFootCompensation.cpp (searched only), SL1 archive writer beyond the rasteriser, SL1 SVG writer.
- UI code (gizmo defaults for holes and support editing), vendor presets.
- Licence texts of CGAL, OpenVDB, Boost, NLopt, libigl, Eigen, TBB, Qhull.
No code was built or run.

## Open questions

1. Is AGPL-3.0 acceptable for Vulcan? It decides whether to translate or to write from the ideas only.
2. Which file format does the user's printer need? Unverified: the Photon P1 Max model and its format. It needs its own research (for example UVtools).
3. Should resin infill (lattice) be designed? PrusaSlicer gives no starting point.
4. Are Z anti-aliasing and grey-level controls required? They would be new work.

## Decisions I made

- One output file, not numbered parts, because the task names one file.
- mm values in the sampling table and the raster buffer size are my own arithmetic.
- "Organic" SLA supports were not studied in the FDM code; that is outside this resin scope.
