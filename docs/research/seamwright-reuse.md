# Seamwright reuse study for Vulcan Slicer

Question: what can Vulcan Slicer reuse from Seamwright, and how?
Paths are under Seamwright unless stated. "Inferred:" marks reasoning. "Unverified:" marks unchecked claims. Line counts are non-test / test lines of .rs and .wgsl files, classed by path (files under tests or fixtures count as test), so they are approximate. Nothing was built or run.

## Versions
- egui and eframe 0.37.0, wgpu 30.0.2, egui_tiles 0.18.0, rmcp 3.13.0, rayon 1.12.0, winit 0.30.13, glam 0.34.3 (Cargo.lock; declared lines in Cargo.toml).
- Rust: rust-toolchain.toml pins only channel "stable" (rustfmt, clippy). Edition 2024, resolver 3 (Cargo.toml). The exact rustc version was not checked. CI also installs nightly (.github/workflows/ci.yml, job rust).
- Licence: GPL-3.0-only for all workspace crates (Cargo.toml).
- Third-party files (docs/PROVENANCE.md): Font Awesome and Noto Sans Symbols 2 fonts under src/seamwright-ui/assets/ (OFL 1.1, CC BY 4.0), and five files in src/seamwright-sim/src/cloth_contact/ (Apache-2.0, ported from ppf-contact-solver). Only the font assets would matter to a slicer.

## 1. Crate by crate

Dependency direction (ARCHITECTURE.md:39-63): prof, geom, doc, cmd, then io/sim/render, mcp on cmd only, ui on top. Only ui and the executable may use egui; a script enforces it. seamwright-io is a stub (5 lines), so there is **no mesh or slicer file I/O to reuse**.

| Crate | Size | Verdict | Domain or workspace ties |
|---|---|---|---|
| prof | 2,296 / 1,113 | As is, after renaming | none, std only |
| mcp | 506 / 626 | As is, after renaming | cmd::control only |
| cmd core | 6,101 (excl. builtin, control) | Small changes | doc, geom |
| cmd control | 1,885 | Small to medium changes | FindPlace, ClothSettled |
| cmd builtin | 10,375 | Do not reuse (patterns, scene) | |
| doc core + native | 4,413 + 1,732 | Changes needed | cloth and pattern checks in native |
| doc domain (pattern, scene, cloth, view) | 4,922 | Only view (camera types) | |
| render view3d | 3,967 | Partial | doc::view, geom::Solid, cloth |
| render canvas | 3,325 | No (2D patterns) | |
| ui shell | 17,390 | Small to medium changes | some modules domain-bound |
| ui control | 2,422 | Small changes (find.rs rewritten) | |
| ui canvas + view3d | 10,087 | canvas no; view3d as reference | |

### seamwright-prof (src/seamwright-prof, tools/profile-viewer)
- API: `group!(SIM, "sim")`, `scope!(SIM, "name")`, `frame!()`, `site!`, `start(SessionConfig{groups, output, span_budget})`, `Session::finish`, `record_track_span` for GPU times (src/lib.rs; macro scope! at lib.rs:195).
- Compiled out completely without the `profile` feature (off.rs versus on/). Default span budget 2,000,000 spans of 24 bytes (lib.rs:98). Cost about 75 ns per recorded scope (prof SKILL.md, not re-measured).
- Viewer: plain HTML and JS, no libraries, about 1,700 lines plus 330 test lines.
- Seamwright ties are names only: tag "seamwright-timer:" (lib.rs:47), env vars SEAMWRIGHT_PROFILE and SEAMWRIGHT_PROFILE_OUT, JS global SeamwrightProfile.
- Limits: it writes a file when the window closes; there is no in-app display (prof SKILL.md). A long scope on another thread is counted whole in the frame it starts in. Toolkit timers live in ui (toolkit_timers.rs) and the GPU timer in render (gpu_timer.rs, 455 lines); copy both too.

### seamwright-cmd (src/seamwright-cmd)
- Registries: `Mod` trait, `Registrar`, `RegistryBuilder`, `Registry`; `CommandDef` (command.rs:254) with id, label, ParamSchema, enabled test plus reason, checked state, shortcut, prompt, suggest; `Tool`/`ToolDef` (state machine that ends in one command); `Keymap`; `PanelDef` (panel content as data); `FormatDef`; `Session` (session.rs:285, run at :616).
- Every change goes through `Session::run`: check enabled, resolve params against schema, run body, then update selection and clipboard. One run is one undo step (cmd SKILL.md).
- `RunFn` is a synchronous `Fn(&mut CommandContext, &ParamValues) -> Result` (command.rs:53). **There is no job, progress or cancel concept.** Slicing, hollowing, supports and repair need one.
- `ReadFn(&[u8], &Catalog) -> Loaded` and `WriteFn(&Document, History, ViewState, Catalog)` (format.rs:13-22) read and write whole documents. **They cannot import a mesh into an open project or export one node.** A second format interface is needed for STL, OBJ, 3MF, AMF, PLY, FBX, G-code.
- Also reusable: recovery.rs (670 lines, crash recovery slots), retire.rs (recycle-bin delete, temp-file-then-rename write), selection.rs.
- Rename: "seamwright.*" command ids, "seamwright-recovery" tag (recovery.rs:29).

### seamwright-mcp (src/seamwright-mcp/src/serve.rs, 496 lines)
- Streamable HTTP on 127.0.0.1, first free port 47630 to 47639 (serve.rs:40), path /mcp, bearer key of 32 random bytes, any Origin header gets 403, 64 connections, 30 s idle limit, own thread with a one-thread tokio runtime.
- Depends only on cmd's `RemoteServer` trait and `control::json`. Change the server name, and the port range so both programs can run side by side.

### seamwright-doc (src/seamwright-doc)
- Model: a flat store of `Object{id, kind, values}`; kinds are registered schemas (`ParamSchema`, `ParamType` schema.rs:50) with units, ranges, defaults, groups. Refs are `Value::Ref/RefList`. `Editor::edit` runs a `Transaction` (insert, set, remove) with rollback.
- Native file: deterministic zip, versioned manifest, one JSON section per mod namespace, unknown sections preserved, typed errors with location, robustness tests. Limits: 65,536 entries, 1 GiB per entry, 4 GiB total (native/mod.rs:58-64). The whole container is held in memory (native/container.rs).
- Changes for a slicer: `Unit` has only Dimensionless, mm, rad, N/m (value.rs), so add time, speed, temperature, volume and so on. No mesh value type; a mesh would be a `Blob` (Arc bytes, deduplicated only when the allocation is shared). native/mod.rs imports cloth and PatternGeometry (lines 28-29) and must be cut. FORMAT_TAG "seamwright" (:49). The "Catalog" and section migration code carry over.

### seamwright-render (src/seamwright-render)
- view3d camera.rs (255) and navigate.rs (orbit, pan, zoom, frame): pure, reusable; need `CameraPose`, `Projection`, `ViewCamera` from doc::view and `Ray3`, `Solid` from geom.
- gizmo.rs (1,108): move, rotate, scale and combined gizmo with hit test and snapping. Tied to `geom::Solid` and "pieces' placements" and uses canvas::Rgba. Small to medium changes. Valuable for model placement.
- pick.rs: Moller-Trumbore over triangle lists. Inferred: brute force; I saw no BVH, so million-triangle models need one.
- gpu/mod.rs (1,003) and buffers.rs: scene is `SceneSolid` (parametric primitive), `SceneCloth` (a general indexed triangle mesh with shared positions and change numbers), `ScenePin`, gizmo. SceneCloth is the closest thing to a model mesh; rename and generalise. Draws Lit, Shaded, Wireframe, ground grid; single sample, Depth32Float. No shadows, clipping plane (layer preview) or instancing seen.
- thread.rs: render-prep thread; latest-wins handover, per-document tagging. Good pattern to copy.
- gpu_timer.rs: copy as is.
- Canvas 2D: not reusable.

### seamwright-ui (src/seamwright-ui)
- Reusable with renaming: dock.rs (857, egui_tiles docking, named layouts), palette.rs (318), menu.rs (727), shortcuts.rs, prefs*.rs and settings_file.rs (never overwrites a file it could not read), strings.rs (1,238, string catalogue with strings/en.json; key tests), editors.rs (1,176, schema-driven field editors with typed arithmetic), properties.rs, invoke.rs (one invocation path and parameter prompt), ui_registry.rs (1,538), units*.rs, navigation.rs, theme.rs, icons.rs, recovery_ui.rs, frame_pacer.rs, fixtures.rs (headless test `Shell`, 2,670).
- Domain ties: prefs.rs imports `seamwright_sim::SimMode`; object_list.rs imports pattern and scene kinds; app.rs, menu_skeleton.rs, builtin_tree.rs, sections.rs, control/find.rs, canvas/, view3d/ name patterns or cloth. app.rs constructs the simulation control (ui SKILL.md). Cargo.toml of ui depends on io and sim, so ui does not compile without them until cut.
- Control input (control/input.rs, 1,276): simulated mouse and keys through `egui_inspection`, one step per frame, with a gate that blocks the real pointer. Reusable and expensive to rebuild.
- Inferred: taking ui is a fork and prune job, not a dependency.

## 2. Control layer

How it works (cmd/src/control, ui/src/control; references/control-layer.md, control-driver.md):
- `ControlRequest` (control/mod.rs:40): ListCommands, RunCommand, ListTools, SetTool, ReadProject, Select, ListControls, Mouse, Keys, FindPoint, Picture, Wait.
- A caller holds a `ControlHandle` (:723, any thread, non-blocking, reply callback). The UI thread owns the `ControlQueue` (:782) and serves it once per frame. Changing calls run one at a time in send order; reads wait for earlier changes.
- `functions()` (json.rs:94) gives 12 JSON-schema functions; the MCP server makes one tool per function. A newly registered command is reachable with no extra work through list_commands and run_command.
- Users of the same layer: MCP, compiled-in mods (`UiRegistrar::control`), window tests.
- Project rule (CLAUDE.md:133): end-to-end tests perform the tested steps with simulated input; only set-up may call commands. Each new clickable surface must be added to Find point.

Gaps for a slicer:
1. No long jobs: no progress, cancel, job id, or "wait until jobs idle". `WaitUntil` (:249) is InputDrawn, ClothSettled, Seconds (limit at most 600 s).
2. `FindPlace` (:225) is Pattern, World, Cloth. Needs World, mesh point, graph node, layer slider.
3. ReadProject returns object values; blobs are written as "{"blob": "<n> bytes"}" and cannot be sent back. There is no way to query mesh statistics, slice results or layer images. Picture captures only the window or a panel.
4. Served by the window: requests are carried out in seamwright-ui, so there is no headless server or CLI. Inferred: move command, read and select handling into a headless crate so tests and scripts can slice without a GPU.
5. Commands that open prompts or dialogs need all parameters given; `Value::Path` commands work, but saving over a file is not undoable.
6. Script access is only via MCP/HTTP or compiled Rust mods; there is no script language or dynamic plugin (ARCHITECTURE.md:133, planned for milestone 16).
7. Known holes in input cancel: drags in parameter-prompt fields and some panels are not cut short cleanly (control-driver.md).

## 3. Undo history versus an editable operation graph

Today (src/seamwright-doc/src/history.rs):
- `Op` = Insert(Object), Remove(Object), Set{id,name,old,new} (:50). A `HistoryEntry` is label + ops + sequence number (:124). `History` holds an undo deque and a redo vector (:200), default limit 256 (:16).
- It records **effects, not operations**: no command id and no parameters are stored, only a label Message.
- A new edit clears redo (`record`, :380). Old steps are dropped at the limit. Each op checks the expected prior state; a mismatch drops the whole history.
- A gesture id merges a drag into one step.
- It is saved in the project file and verified on load; a broken history is discarded with a warning.

Needed for Houdini-like behaviour (Inferred):
- Make operations first-class document objects: node kind, parameters (reuse ParamSchema), input refs, enabled/bypass flag, order or edges, and a "display" node. Mesh results are derived caches, not document truth.
- Add an evaluator: topological order, cache keyed by hash of parameters and input hashes, dirty propagation, background execution with cancel, per-node error state.
- Define how manual edits (support points, drain holes) live as node data, and how they bind to geometry that upstream changes (stable element references). This is the hardest design item and nothing in Seamwright addresses it.
- Keep the existing History as ordinary undo of graph edits (reorder, parameter change, delete). Its Set ops on node objects give this for free. Store no mesh bytes in ops.
- Add cycle and type checks for refs. Today `Transaction::remove` leaves dangling references and load does not check ref targets (doc SKILL.md). Stored Set ops are not schema-checked on load (POST_WORK_FINDINGS.md first entry; TODO.md).
- The dependency graph in ARCHITECTURE.md:64-81 is planned (PLAN.md milestone 6), not built.

## 4. Thread model

Current (ARCHITECTURE.md:203-215; docs/superpowers/specs/2026-12-14-threading-design.md):
- Named threads: window (events, egui pass, every document edit, painting and present), seamwright-sim (one per running document), seamwright-render (vertex data and GPU buffers), seamwright-mcp, file-picker.
- One rayon global pool with default thread count. Fork-join only (`par_iter`, `join`). The sole parallel loop I found is solver/mod.rs:1313.
- Rules: a task writes only its own slots; reductions run on one thread in item order; each parallel loop is tested with pools of 1, 2 and 7 threads bit for bit. A task never takes a lock the waiter holds, never reads a file. Tasks open no scope timer; the loop is one scope on the caller.
- Data crosses threads as whole Arc values or channel messages; only the window thread touches documents.
- Meshing and saving still run on the window thread (PLAN.md "Threading"). Measured stalls: save 186 ms, stop run 33 ms, start run 20 ms (threading design). A "Jobs" thread role is in the design table but not built.

What the user asked: worker threads fed queues of tasks that work through all rendering tasks, then all UI tasks, and so on.
- Seamwright has no queues, priorities or frame phases, and its UI pass and painting are single-threaded in the toolkit.
- Inferred: rayon gives the worker pool and task feeding, but not ordering by category. Vulcan needs its own layer: priority lanes (render, UI, interactive geometry, background slicing), cancellation tokens, and chunked long work. A strict "drain category A then B" order would let background work and frames block each other; priority with short chunks meets the intent. This is an architecture decision to put to the user.
- Inferred: the "no scopes inside tasks" rule conflicts with "see exactly how long that scope takes" for per-layer slicing work. Allow scopes in coarse tasks; the recorder already keeps per-thread tracks.
- Keep the determinism rule; it suits reproducible slices.

## 5. Lessons that apply

From design notes and skills:
- Measure before parallelising: parallel matrix products, energy sums and cloth vertex building were slower than one thread and were removed (threading design; render SKILL.md).
- wgpu 30 differs from older docs: push_error_scope returns a guard, get_mapped_range returns Result, pipeline layout entries are Options (render SKILL.md). Check toolkit-changes-since-0.34.md before using egui APIs from memory.
- GPU tests: one device per test process; a device per test hung 3 of 6 runs on Windows (POST_WORK_FINDINGS.md). Linux CI needs mesa-vulkan-drivers.
- Do not test rendering only offscreen: the 3D pipelines were never run against the window's depth pass (POST_WORK_FINDINGS.md). The TODO also lists no real-window end-to-end tests.
- With a frame cap above the display rate the swapchain wait (get_current_texture) is inside the frame; 70% of one run's frame time was outside any scope until toolkit timers were added.
- Name new panels carefully: adding a built-in panel makes every saved layout fall back to default (POST_WORK_FINDINGS.md). Fix this before reusing dock.rs.
- Saved keymap removals must name action and chord (CLOSED_BUGS.md). Ctrl equals Mod on Windows/Linux, not macOS.
- A pointer click must convert through the previous frame's canvas rect when a prompt changes layout (CLOSED_BUGS.md, 12.5 mm paste error).
- Primitive names based on list position shift after delete: give every node a name.
- Cut stale briefs and vague fix wording caused agent errors (POST_WORK_FINDINGS.md): write absolute paths in plans; keep the full suite per task; do not widen an owner's ruling in a brief.

## 6. CI, lint and test rules worth copying

- Gate manifest scripts/gates.toml with commit, push and CI tiers, checked against .github/workflows/ci.yml; git hooks run the commit tier (CLAUDE.md:22-68). CI matrix: ubuntu, macos, windows; jobs checks, rust, rust-release, rust-profile.
- Rust gates: fmt check; clippy -D warnings; clippy -D missing-docs and missing-docs-in-private-items; tests with timed_ tests run apart and single-threaded; doc build without warnings; doc examples; same again with the profile feature.
- Structural gates: crate dependency direction (check-crate-deps.mjs), no lint suppression without an allowlist entry, file size (warn 5,000, fail 10,000 lines), sibling test files, no debug prints, no test seams in public API, licence header and provenance list, release binary under 60 MiB (check-binary-size.mjs), profiler names absent from release binary.
- Test rules (ARCHITECTURE.md:179-189): engine crates test without window or GPU; each command test runs, undoes, compares; file formats get round-trip and malformed-input tests; end-to-end tests use simulated input.
- Cost: the gates are Node scripts and need pnpm. The comment-reference, identity and doc-sync gates are specific to the owner's workflow; copy by choice. Inferred: copy scripts wholesale, since rewriting them in Rust buys nothing at the start. Do not copy the "owner consent for every dependency" rule without asking.

## 7. Reuse options

| Option | For | Against |
|---|---|---|
| A. Copy crates into Vulcan | Free to cut domain code, rename, change APIs (jobs, formats, units). No coupling. Fastest start. | Fixes do not flow both ways. Drift. |
| B. Shared crates (new repo or workspace used by both) | One source for prof, mcp, cmd, control. | Needs cmd and control made domain-free first; changes Seamwright, its gates and crate-deps checker; every change must satisfy two programs while both APIs are unstable. |
| C. Git dependency on Seamwright | No duplicated code. | Crates are version 0.0.0, publish=false, GPL-3.0-only; names and ids are hardcoded; doc and cmd carry pattern and cloth code; upgrades break Vulcan on Seamwright's schedule; no local edits without a fork. |

**Recommendation (Inferred): A now, B later for the small leaf crates.** Copy prof and mcp nearly unchanged; copy cmd (core and control), doc (core and native), the generic ui modules and view3d camera, navigate, gizmo and gpu code with renaming and pruning. Record the source commit for each copied tree in Vulcan's provenance list, so later diffs are possible. After the job system, format interface and graph stabilise, extract prof, mcp and possibly the command registry to a shared repository.

Licence: as written, copied code keeps GPL-3.0-only, which would make Vulcan GPL-3.0-only-compatible at best. The owner can relicense their own files; the Apache-2.0 port and font assets keep their own terms. Unverified: that no other contributor holds copyright in Seamwright (git history not checked). Unverified: PrusaSlicer and OrcaSlicer are AGPL-3.0; if code is copied from them, decide Vulcan's licence (AGPL-3.0) before copying, and have the owner licence the Seamwright copies to match.

## UNREACHED
- Source of most modules: read through codebase skills, lib.rs files, Cargo.toml files and targeted searches, not line by line. Only history.rs and native/container.rs were read in full; control/mod.rs, format.rs, session.rs and value.rs in part.
- seamwright-geom and seamwright-sim sources (outside the question's scope list); seamwright-ui sources except search hits; docs/HISTORY.md; docs/research/; docs/superpowers/ except part of the threading design; other .claude skill reference files; .claude/agents; .claude/doc-truthfulness-rules.md; scripts other than check-binary-size.mjs.
- CLAUDE.md, ARCHITECTURE.md, PLAN.md, POST_WORK_FINDINGS.md and PROVENANCE.md were read; CLAUDE.md's tail may have been cut at 24,000 characters. CLOSED_BUGS, OPEN_BUGS and TODO only their first few thousand characters.

## Open questions for the plan
- Vulcan's licence (GPL-3.0 or AGPL-3.0)?
- Strict phase ordering of tasks, or priority lanes?
- Is a headless CLI required?
- Should Vulcan adopt Seamwright's consent and gate rules?

## Decisions I made
- Classed size by file path into test and non-test.
- Relied on Seamwright's codebase skills for seam descriptions where I did not read the code.
- Treated PLAN.md items as unbuilt.
