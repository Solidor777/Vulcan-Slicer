# Blender study: node graph, caching, topology, booleans, undo and UI for Vulcan Slicer

Scope: questions (1) to (6) of the research brief. Source: blender (commit not recorded; no shell was available). Paths below are relative to `blender/`. `sb/` means `source/blender/`.

Labels: plain statements were read in the cited file. **Inferred:** is my reasoning. **Unverified:** was not checked.

## 0. What the existing UI study covers (not repeated here)

`Seamwright/docs/research/ui/blender-ui.md` (Blender commit 85bc19e656ff) covers: windows, areas, regions, editors, docking and workspaces (s.1); the operator system, undo types, Adjust Last Operation, event dispatch, keymaps and search (s.2); RNA data-driven UI (s.3); selection, transform, gizmos and tools, navigation, overlays, UV sync (s.4); theme, fonts, HiDPI, accessibility, input (s.5); add-ons (s.6); and a verdict table (s.7-8). It does not cover evaluation, caching, geometry nodes, booleans, repair or topology references.

## Licence

Every Blender file I checked carries `SPDX-License-Identifier: GPL-2.0-or-later`, including `sb/blenlib/BLI_implicit_sharing.hh`, `sb/functions/FN_lazy_function.hh`, `sb/geometry/intern/mesh_boolean.cc` (copyright 2001-2002 NaN Holding), `sb/geometry/intern/mesh_boolean_manifold.cc`, `sb/blenlib/intern/mesh_boolean.cc`, `sb/modifiers/intern/MOD_nodes.cc`, `sb/editors/sculpt_paint/mesh/sculpt_undo.cc`, `intern/profile/PRF_profile.hh`. Bundled library licences are declared in `build_files/build_environment/cmake/versions.cmake`: Manifold v3.5.2 Apache-2.0 (:357, :364), OpenVDB 13.0.0 MPL-2.0 (:433, :440), TBB Apache-2.0, zstd BSD-3-Clause, Tracy BSD-3-Clause, GMP 6.3.0 declared as GPL-2.0-or-later (:1004).

**Inferred:** porting Blender code (including a Rust translation) makes Vulcan GPL. "Or later" allows GPL-3.0. Apache-2.0 (Manifold) is compatible with GPL-3 but not with GPL-2 only, so choose GPL-3.0-or-later or AGPL-3.0, not GPL-2. Copying designs and ideas carries no licence duty.

## 1. How evaluation and caching work

### 1.1 Modifier stack

- `mesh_calc_modifiers` (`sb/blenkernel/intern/mesh_data_update.cc:274`) starts from the original mesh wrapped read-only (`:287`) and runs one linear loop over the modifiers.
- Phase 1 runs the leading deform-only modifiers and keeps that result for tools that need deformed positions (`:336-370`). Phase 2 runs the rest (`:373` on).
- A modifier that needs original data but sits after a topology-changing one gets an error and is skipped (`:384`).
- At the first constructive modifier it writes `CD_ORIGINDEX` layers (identity index per vertex, edge, face) so results can map back to the source (`:478-486`).
- Each modifier is timed with `ScopedModifierTimer` into `md.execution_time` (`:347`, `:432`; `sb/blenkernel/intern/modifier.cc:1584-1593`).
- **No per-modifier output cache** appears in that loop: a change re-runs the stack from the source mesh. **Inferred:** individual modifiers (for example subdivision) may hold private caches; I did not check.

### 1.2 Dependency graph

- Changes are tagged (`DEG_id_tag_update`, `sb/depsgraph/intern/depsgraph_tag.cc:844`). `deg_graph_flush_updates` walks children and sets `DEPSOP_FLAG_NEEDS_UPDATE` (`sb/depsgraph/intern/eval/deg_eval_flush.cc:308-344`).
- Evaluation is a threaded topological walk: each operation node has a `num_links_pending` atomic counter and is pushed to a task pool when it reaches zero (`sb/depsgraph/intern/eval/deg_eval.cc:122, 171, 293-298`).
- Stages: copy-on-eval first, then visibility, then threaded evaluation, then a single-threaded workaround stage (`deg_eval.cc`, `EvaluationStage`, near line 60).
- Evaluation works on copies of data blocks made with `shallow_copy` (`deg_eval_copy_on_write.cc:150`), so the original stays editable.
- **Inferred:** granularity is data-block operations (an object's geometry), not one modifier or one node.

### 1.3 Geometry sets and implicit sharing

- A `GeometrySet` holds reference-counted components (mesh, point cloud, curves, volume, instances). `GeometryComponent` derives from `ImplicitSharingMixin` (`sb/blenkernel/BKE_geometry_set.hh:69`). Copying the set is cheap. `get_component_for_write` clones only if shared (`ensure_mutable_inplace`, `sb/blenkernel/intern/geometry_set.cc:119-127`).
- `ImplicitSharingInfo` (`BLI_implicit_sharing.hh:44`): `strong_users_` (1 = mutable, more than 1 = immutable, 0 = expired), `weak_users_`, and a `version_` counter bumped before each in-place mutation (`:53-66`). Weak users cannot be upgraded to strong ones. The same mechanism shares individual attribute arrays.
- Change detection is "same pointer and same version", which costs nothing.
- Bake (disk cache) writing uses it: `BlobWriteSharing` skips arrays already written, by sharing-info version and by content hash (`sb/blenkernel/BKE_bake_items_serialize.hh:88-115`).

### 1.4 Geometry nodes and the lazy-function graph

- A node tree is converted to a graph of `LazyFunction`s (`sb/nodes/intern/geometry_nodes_lazy_function.cc`). A lazy function computes only outputs that are used, requests inputs on demand, and may run several times (a state machine; the Switch node is the documented example, `FN_lazy_function.hh` header). Input usage is `Used`, `Maybe` or `Unused`.
- The executor schedules nodes with per-node state and locks, and uses a task pool only when a node signals it is worth it (`lazy_threading::send_hint`) (`sb/functions/intern/lazy_function_graph_executor_generic.hh`, about lines 13-45, 1300, 1477).
- Outputs of ordinary nodes are not kept between evaluations: node storage is destroyed with the execution (same file, lines 508, 1054). **Inferred:** the only persistent results are bake and simulation caches, held per modifier in `bake::ModifierCache` (`MOD_nodes.cc:312-331`), loaded lazily per frame (`:951-987`).
- Some nodes have no outputs but must run (the viewer). The caller passes "side effect nodes" to the executor (`MOD_nodes.cc:434, 658`).
- Group nodes and loop zones are identified by a `ComputeContext` hash chain. Logs, viewer paths and anonymous names are keyed by it (`sb/blenkernel/BKE_compute_contexts.hh`; `MOD_nodes.cc:676-683`).

### 1.5 Evaluation log (inspection without a permanent cache)

`sb/nodes/NOD_eval_log.hh` (header comment): each thread writes to its own `NodeTreeLogger` (`:298`) with no cross-thread traffic; the log is processed only when the UI reads it. It records socket values (`:350`), node start and end times (`:322-352`), warnings and viewer data. Verbose socket logging is limited to node trees the user can currently see (`verbose_log_contexts`, `MOD_nodes.cc:1793-1802`; `geometry_nodes_lazy_function.cc:1122-1133`).

### Recommendation 1: design for instant jumping between steps

Blender's design does **not** give instant jumping: it recomputes. Copy its building blocks and add a node output cache (all of the following is **Inferred** design):

1. Immutable, shared geometry: `Arc<T>` per attribute array plus `Arc::make_mut`. Add a version or content id per array.
2. Cache key per node = hash(node type, algorithm version, parameters, input content ids, relevant profile fields). Jumping to a cached step is then a pointer swap. Re-ordering reuses every unchanged prefix.
3. Cache outputs of all expensive nodes (import, repair, hollow, boolean, support generation, slicing). Evict by LRU under a byte budget; count shared arrays once. Spill to disk as content-hashed, zstd-compressed blobs (Blender's bake pattern).
4. Keep render-ready GPU buffers per cached output, or the "instant" jump stalls on upload for multi-million-triangle meshes.
5. Depsgraph-style scheduling: dirty flags, atomic pending counters, a worker pool; parallelism inside heavy nodes. Add cancellation tokens and keep showing the previous result marked stale.
6. Lazy pull from the displayed node: downstream and unused branches are not computed.
7. Scope profiler and per-node timing from day one. Blender wraps Tracy in `PRF_scope` macros that compile to nothing when off (`intern/profile/PRF_profile.hh`). The Rust crates `tracing-tracy` or `puffin` are candidates (**Unverified**).
8. Algorithms must be deterministic (stable ordering under parallelism), or cache keys and saved references break.

## 2. Stack view plus graph view, and viewer previews

### What Blender does

- The stack and the graph are **not** two views of one thing. A Geometry Nodes modifier is one entry in the stack, and its node group is edited in a separate editor. Other modifiers cannot be opened as nodes through anything I read (**Unverified** for any conversion tool).
- Drag to reorder: each modifier is an instanced panel with `panel_type->reorder = modifier_reorder` (`sb/modifiers/intern/MOD_ui_common.cc:488`). The callback does not edit the list itself; it calls the operator `OBJECT_OT_modifier_move_to_index` with `modifier` and `index` (`:58-72`), so drag, script and undo share one path.
- Viewer node: it has no outputs and runs as a side effect (`geometry_nodes_lazy_function.cc:848-885`). It logs its input values, forced to own their data (`sb/nodes/geometry/nodes/node_geo_viewer.cc:441`), into `ViewerNodeLog` (`NOD_eval_log.hh:239`).
- A `ViewerPath` = object + modifier + group node path + viewer node (`sb/blenkernel/BKE_viewer_path.hh`). It is stored in the workspace and 3D view. The 3D viewport passes it to the depsgraph iterator, which substitutes the preview geometry for the object (`sb/draw/intern/draw_context.cc:1002`; `sb/depsgraph/intern/depsgraph_query_iter.cc:233, 292-351`). The Spreadsheet editor reads the same log.
- A second lazy function reports whether the viewer is in use, so its inputs are not computed otherwise (`geometry_nodes_lazy_function.cc:891-916`).

### Recommendation 2 (Inferred)

- One model: a DAG. The **stack view** is a projection of the chain along the primary "Model" input from the displayed node back to the import node. Secondary inputs (boolean cutter, hand-drawn support set) show as expandable child rows.
- Reorder in the stack = rewire that chain, issued as a command (`graph.move_node(id, index)`) that the graph editor, scripts, MCP and tests also call. Allow it only between nodes with matching primary in and out types; show the reason when refused.
- When the graph branches or merges in a way a list cannot express, show that row as a locked "branch" entry and send the user to the graph.
- Make "view this step" a flag on any node, like Houdini's display flag, not a separate viewer node. With cached outputs it costs nothing. Keep a second "ghost" flag to overlay an earlier step.
- Keep two histories apart: the **operation graph** (saved, editable, reorderable) and the **edit journal** (undo/redo of changes to that graph).

## 3. References to faces, edges and points when topology changes

### How geometry nodes avoid it

- Elements have no permanent identity. Index is just the current position.
- A **field** is a function evaluated on whatever geometry reaches the node ("faces whose normal points down"), so it is recomputed after any upstream change. It stores a rule, not a list.
- An **anonymous attribute** stores field results on the geometry so they survive later operations. Its name is a hash of object name, compute context, node id and output socket (`geometry_nodes_lazy_function.cc:297-303`). Static "reference lifetime" analysis decides which nodes must propagate it and when to drop it (`sb/blenkernel/BKE_node_tree_reference_lifetimes.hh`). They are removed at the modifier output (`geometry_nodes_execute.cc:669-671`).
- Operations propagate attributes through topology changes. The Manifold boolean tags each input triangle with its source face (`faceID`) and each mesh with `runOriginalID` to rebuild attributes and merge triangles back into faces (`mesh_boolean_manifold.cc:246-300, 1470, 1622`).
- Random-stable identity is an `id` point attribute, falling back to the index (`node_geo_input_id.cc`). Point scattering makes it from a hash of barycentric position and triangle index (`node_geo_distribute_points_on_faces.cc`, about line 470), so it changes if triangles change.
- Where Blender stores per-element binding data instead, it simply fails on change: "Vertices changed from %u to %u" (`sb/modifiers/intern/MOD_surfacedeform.cc:1491`; also `MOD_laplaciandeform.cc:678`, `MOD_meshdeform.cc:367`).

So Blender does not solve topological naming. It avoids it with rules and attribute propagation.

### Recommendation 3 for hand-placed supports and drain holes (Inferred; this is the key design risk)

1. **Never store a face, edge or vertex index** as the reference.
2. Store a geometric anchor in the model's local frame (before placement): tip position, surface normal, hole or support axis, local radius context, plus an optional source-face provenance id and barycentrics.
3. On each evaluation, re-bind: closest point or ray cast on the node's input, accepted within distance and normal-angle limits. Use provenance to break ties.
4. Give each anchor a state: **bound**, **moved** (snapped farther than a soft limit), **lost**. Show lost anchors in the viewport and the node; never delete or silently move them. Block export, or warn, while any are lost.
5. Keeping anchors in model space means moving or rotating the model keeps tips attached; support shafts and bases are regenerated because they depend on the build plate and gravity. A rotation can make a manual support invalid (collision); flag it.
6. Split every support set into **generator + overrides**: the generator node holds rules (fields: overhang angle, islands, density); an override node holds added anchors, removed anchors and per-support edits. Removed auto supports must also be matched by position, not by generator index.
7. Drain holes: the node stores anchors plus diameter, depth and taper; the cutter cylinder is generated, then subtracted. No face reference is needed.
8. Every mesh operation should output a per-face provenance attribute (source node, source face), from the start. It is very costly to add later.

## 4. Booleans and repair

### Solvers

`sb/geometry/GEO_mesh_boolean.hh:23-30` has three:

| Solver | Method | Needs | Notes |
|---|---|---|---|
| Exact (`MeshArr`) | Mesh Arrangements (Zhou et al.), GMP rationals; code in `sb/blenlib/intern/mesh_boolean.cc` and `mesh_intersect.cc` | GMP (`WITH_GMP`) | Best with coplanar faces; slow. Options `use_self`, `use_hole_tolerant`. Default of the modifier (`rna_modifier.cc`, `solver` default) |
| Float | BMesh floating point | nothing | "without support for overlapping geometry"; the only one with `double_threshold` ("Overlap Threshold", range 0..1 distance, default 1e-6, `DNA_modifier_types.h:1040`) |
| Manifold | Manifold library, float | `WITH_MANIFOLD` | "Fastest solver that works only on manifold meshes" |

- Input contract: operands should be piecewise-winding-number (watertight, manifold); otherwise solvers fall back to ray shooting, which "may or may not work" (`GEO_mesh_boolean.hh:75-88`).
- Manifold failure returns `NonManifold` with the offending operand indices (`mesh_boolean_manifold.cc:1857-1865`); the modifier reports "Cannot execute, non-manifold inputs" (`MOD_boolean.cc:505`). One exception: subtracting a plane from a manifold mesh is allowed (trim, `:1844`).
- It uses `Manifold::BatchBoolean` (`:1877`), returns triangles, then needs cleanup: `clean_meshgl` removes bad faces Manifold 3.2.0 sometimes produced (`:383-387`), and triangles are merged back to polygons.
- I saw no call to Manifold's vertex `Merge()` in that file.

**Tolerance:** none of these offers a fit clearance. `double_threshold` is a numerical overlap setting.

### Repair

- Built-in operators: remove doubles (`MESH_OT_remove_doubles`), fill holes, recalculate normals, delete loose, dissolve degenerate, select non-manifold (`sb/editors/mesh/editmesh_tools.cc:667, 2697, 3722, 5273, 6543`; `editmesh_select.cc:5905`), and voxel remesh via OpenVDB level sets (`sb/blenkernel/intern/mesh_remesh_voxel.cc:38-176`).
- The **3D-Print Toolbox is not in this clone**. It is only listed as a downloadable extension `print3d_toolbox` (`scripts/addons_core/bl_pkg/extensions_map_from_legacy_addons.py:69`). Its code and licence are **Unverified**.

### Recommendation 4 (Inferred)

- Use Manifold as the main boolean engine (Apache-2.0; use a Rust binding, choice **Unverified**). Do not port Blender's exact solver first: it is large, GPL and needs GMP.
- Tolerance: implement as an explicit offset of the cutter (positive = clearance) before the boolean, with min/max and a preview. Offsets of arbitrary meshes are best done on an SDF grid; drain holes can simply use radius + clearance.
- Make "Repair" its own node: weld (STL is triangle soup), remove degenerate and duplicate faces, fix winding, fill holes, resolve self-intersections; voxel/SDF rebuild as the last-resort option. Report defect counts before and after.
- For resin, slicing can tolerate overlapping closed shells by using a positive winding-number fill per layer, so supports need not be unioned as meshes. This avoids most booleans.

## 5. Sculpt and edit undo, and hand edits as graph data

- Sculpt undo is delta based (`sculpt_undo.cc` header). Each step stores per-BVH-leaf arrays (positions, mask, hidden, face sets) captured **before** the change (`struct Node`, `:133`). Undo swaps stored and live values, so the same node then serves redo.
- Positions are filtered and zstd-compressed (level 3, `:311`) on a background task pool (`PositionUndoStorage`, `:358`).
- Topology-changing operations store a full mesh before and after (`NodeGeometry`); dynamic topology keeps an operation log.
- Edit-mesh undo keeps full states but de-duplicates 64 KiB chunks across steps with `BArrayStore`, run-length encodes boolean arrays, and can work on a thread (`sb/editors/mesh/editmesh_undo.cc:54-110`; `sb/blenlib/BLI_array_store.hh`).
- **Inferred:** these are undo records, not graph nodes. In Blender, hand edits change the base mesh under the stack; they are not replayable operations.

### Recommendation 5 (Inferred)

- Store hand edits as **intent** in an edit node: a list of typed operations with stable ids (`add_support{anchor, profile}`, `move_tip{id, anchor}`, `delete{id}`, `add_hole{...}`). Replay is cheap and survives upstream changes.
- For any freeform mesh edit or paint (support blockers, enforcers), store strokes as world or model-space volumes (spheres along a path), not per-vertex arrays. Re-evaluate them as a field on the new topology.
- If a raw vertex delta is ever stored, pin it to the input content id and mark the node stale when the id changes. Do not apply it to different topology.
- Journal: record graph commands (small). Geometry undo then comes free from the output cache.
- Consecutive drags coalesce into one journal entry.

## 6. UI parts for a slicer

See the existing study for mechanisms of areas, workspaces, operators, gizmos and the redo panel. Slicer verdicts:

| Part | Recommendation |
|---|---|
| Workspaces | Adopt. Ship "Prepare" (placement, orient, hollow, holes), "Support", "Slice preview" (layer slider, island warnings), "Graph". Switching must not change the document. |
| Area splitting | Simplify: a dockable split-and-tab tree (`egui_dock` or `egui_tiles`), not Blender's vertex/edge screen. Lock the default layout against accidental drags. |
| Tool shelf | Adopt: left column of modal tools (select, move, rotate, scale, place-on-face, add support, add hole, measure) with a tool-options strip. A tool only creates or edits node data. |
| Properties editor | Adopt: schema-driven panel for the selected node; separate tabs for machine, resin or filament profile. Show the node's time, warnings and lost anchors there. |
| Modifier-style stack | Adopt as the default, beginner view (section 2). The graph editor is the advanced view. |
| Gizmos | Adopt, bound to node parameters. Blender's node gizmos (linear, dial, transform) push a viewport drag back through the graph into the source value (`node_geo_gizmo_linear.cc`; `NOD_geometry_nodes_gizmos.hh:87-132`). In Vulcan the gizmo edits the node's parameter directly. Use for hole diameter and depth, tip position, cut height. |
| Adjust Last Operation | Adopt, but simpler: with a graph, it is the new node's parameter panel shown as a floating card. No undo-and-re-execute is needed. |
| Status bar hints | Adopt: the active tool publishes its mouse and key hints (`WorkspaceStatus`, `sb/editors/include/ED_screen.hh:515`). Add background-job progress and cancel. |
| Spreadsheet | Defer. A small diagnostics table (supports, holes, islands, layer areas; click selects) gives the value. Blender's version reads the same eval log as the viewer. |
| Asset browser | Defer. Use a searchable library list for resin, filament and machine profiles and support presets. Blender's asset shelf (`AssetShelfType`, `sb/blenkernel/BKE_screen.hh:837-864`) is more than needed. |
| Viewport extras | Layer scrubber and clipping cross-section are slicer-specific and have no Blender precedent in the files read. |

## Pitfalls for the planner

- Blender recomputes the stack; do not assume copying it gives fast history scrubbing.
- Cache memory grows quickly: a 2 million triangle mesh is roughly 50-100 MB per full copy with attributes (**Inferred** estimate). Attribute-level sharing matters.
- Manifold rejects non-manifold input; repair must come before hollow and holes.
- Single precision: Manifold's MeshGL here is float; keep coordinates near the origin.
- Put an algorithm version in saved files, or an updated support generator silently changes old projects. Consider storing the last output for locked nodes.
- Make the graph command layer the only mutation path from the first commit, so UI, scripts, MCP and tests stay equal.

## UNREACHED

- Not read: Blender's exact-solver algorithm bodies (`mesh_intersect.cc`, `blenlib/intern/mesh_boolean.cc`) beyond headers; `bmesh` float solver; the body of `lazy_function_graph_executor.cc`; simulation zones; subsurf or multires internal caches; asset browser and spreadsheet UI code beyond names; the 3D-Print Toolbox (not present).

## Decisions made while researching

- The output is one file, as the dispatch named it.
- I did not repeat UI mechanisms that the existing study covers.
