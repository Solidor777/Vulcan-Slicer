# Vulcan Slicer: Agent Instructions

## Project
- Vulcan Slicer is an open-source slicer for resin and filament (FDM) 3D printers. Its users are people who print models at home.
- Every operation is an editable step in a graph. Any step can be changed, re-ordered or previewed later.
- Built to be driven by others: everything a person can do in the window, a script, a test or an MCP client can do too.
- Stack: Rust, wgpu, egui. Licence: AGPL-3.0-only.
- State: milestones 0 to 6c done. A model file becomes a resin print file: import, repair, placement, hollowing, drain holes, booleans with clearance, cuts, attachment, skins, painted areas, supports and support fins by rules and by hand, one list of print issues (islands, overhangs, resin traps, suction cups, bounds, height, empty layers) with remedies and layer repairs, x-ray, peel graph and the other views of UVtools, profiles with untested start values for a new resin, slicing (by itself in Preview), preview and saving for the Photon P1 Max and other resin printers (older Anycubic files, `.goo`, plain `.ctb`, `.sl1`, Creality's `.cxdlp` and `.cxdlpv4`), each showing only the resin settings it can use, in the window and over MCP. Themes of one's own, copy and paste of models and steps, templates and folds in the graph, and the sliced layers as a 3D body. No file of Vulcan has been tried on a printer yet; the layers of every kind of file were compared with another slicer's. Supports and each model can have an exposure time of their own, with an Exposure test to calibrate. Milestone 6d (printers that read G-code in a ZIP) is next.
## Reference Docs
| Doc | Role |
|---|---|
| `docs/superpowers/specs/2026-12-22-vulcan-slicer-design.md` | Source of truth: what is built and why. Section 14 holds the owner's decisions |
| `docs/PLAN.md` | Roadmap: only unbuilt work. Remove items when they are done |
| `docs/TODO.md` | Deferred work and open bugs |
| `docs/PROVENANCE.md` | Every file copied or translated from another project |
| `docs/research/README.md` | Index of the studies of other slicers, formats and tools, with source commits |
| `docs/superpowers/plans/` | Task plans, one per milestone |

## Validation
- Work is done only when `pnpm gate:commit` passes. Before a push, `pnpm gate:push` must pass on a clean tree; it runs the commit gates and records the receipt the push hook checks.
- A change under `scripts/` also needs `pnpm run test:scripts` before its commit; otherwise those tests run at the push.
- `scripts/gates.toml` lists every gate. A new CI step needs an entry there.

| Gate | Fails when |
|---|---|
| `pnpm lint:gate-manifest` | a CI step has no entry in `scripts/gates.toml`, or an entry has no step |
| `pnpm lint:allowances` | code silences a lint without an entry in `.claude/suppression-allowlist.toml`, or an entry is stale |
| `pnpm lint:file-size` | a code file passes 5,000 lines without an entry in `.claude/file-size-allowlist.toml`, or passes 10,000 lines |
| `pnpm lint:comments` | a comment, string, name or file name in code refers to a work item, a project document, a date or past versions of the code |
| `pnpm lint:settings-privacy` | a tracked file under `.claude/` holds a user path, an email address or a credential |
| `pnpm lint:license-headers` | a source file does not start with the licence line and is not listed in `docs/PROVENANCE.md` |
| `pnpm lint:identity` | a commit or tracked file identifies the author or their machine |
| `pnpm run test:scripts` | a test of the check scripts fails, or a tracked script deletes permanently |
| `pnpm lint:module-docs` | a `mod` line carries a `///` comment; a module is documented by `//!` in its own file |
| `pnpm lint:inline-tests` | a Rust test body is not in a sibling `tests.rs` |
| `pnpm lint:debug-code` | debug output or a debugging macro is left in the code |
| `pnpm lint:test-seams` | a public item named like a test helper is not behind `#[cfg(test)]` |
| `pnpm lint:crate-deps` | a crate depends on one that the script's table does not allow |
| `cargo fmt`, `cargo clippy`, `cargo test` | the code is not formatted, has a lint or an undocumented public item, or a test fails. Clippy and the tests run with and without the `vulcan/profile` feature |
| `pnpm docs:api:rust` | `cargo doc` gives a warning |
| `pnpm lint:binary-size`, `pnpm lint:profile-compiled-out` | the release program is too large, or holds a profiler name |

- Gates are retroactive: a violation already in the tree is a defect to fix, not a precedent.
- `pnpm gate:commit` does not run clippy, the tests or the documentation check. Before calling code done, run clippy as the gate does: `cargo clippy --all-targets -- -D warnings -D missing-docs`.
- Run cargo builds, tests and clippy as `node scripts/limited-cargo.mjs cargo <args>`. It leaves half of the machine free.
- On a crash, read the crash output yourself before reporting.

## Printing
- The owner has an Anycubic Photon P1 Max (resin, `.pp1m` files) and no filament printer.
- Do not ask for test prints before the last milestone. Until then, check resin output by comparing it with another slicer's file, pixel by pixel.
- Say plainly that FDM output is untested on a real printer.
- Keep real print files out of the repository. They live in `reference-samples/`, which git ignores.

## Cross-Platform
- Everything runs on Windows, macOS and Linux, and CI proves it on all three.
- No hardcoded path separators, drive letters or OS folders. Build paths with `std::path`.
- CI and build scripts do not depend on one OS's shell.
- **Good:** `dir.join("profiles.json")`
- **Bad:** `format!("{dir}\\profiles.json")`

## Collaboration

### Immutable History
- Never rewrite or drop commits: no `push --force`, no `reset --hard`, no history-dropping rebase. Use `revert` or a new commit.

### Architectural Consent
- Check non-trivial work against the design before starting.
- The session that runs a milestone may approve its design, its plan and new libraries for the owner (see Owner's Standing Instructions). Record each such approval, with its reason, in the plan. Any other agent asks that session first.
- Treat an empty result (blank view, empty layer) as a bug in the code until shown otherwise, not as a flaw in the design.

## Code Standards

### Steps and Results
- A step is a pure function: the same inputs and settings give the same result, on every machine and thread count. It never changes its input.
- Anything random takes a saved seed.
- A setting that lies on the surface (a support tip, a drain hole, a painted area) is stored as an anchor, never as a triangle number. An anchor that no longer fits is reported as lost, never dropped silently.
- **Good:** a skin step that stores its seed, so reopening the project gives the same texture.
- **Bad:** a support that remembers "triangle 5,120" and lands elsewhere after a repair step.

### Units
- State the unit of every physical value in its name or doc comment. Lengths are millimetres unless stated.

### Lint Suppression
- No agent silences a lint on its own authority. Fix the cause.
- Dead-code suppressions are never approvable. Delete the code, or scope it to the build that uses it.
- Any other suppression needs the owner's approval for that one place, recorded in `.claude/suppression-allowlist.toml` with the reason it cannot be fixed.
- Module-wide or crate-wide suppression, lowered lint levels, throwaway bindings and fake callers are the same thing by another route.

### Test Layout
- Rust test bodies live in sibling files: `#[cfg(test)] mod tests;` with the body in `<stem>/tests.rs`.
- A test helper never ships. A public item named like one sits behind `#[cfg(test)]`.

### Window Texts
- Names of buttons, settings, tabs and steps are brief: one to three words where possible.
- A longer description goes into the hover text, not beside the control. A line that always shows is one short sentence.
- Every text goes through the text table, so that a review can read them all in one place.
- **Good:** a setting "Support exposure" whose hover text says what it does and what happens when it is empty.
- **Bad:** a paragraph under a list that names every kind of file it can hold.

### Comments
- These add to the user-scope comment rules.
- Cite the source of every algorithm and say why it was chosen.
- Cite type and function names, never line numbers or source file names.
- The ban on work-item names, dates, project documents and history covers string literals, test names and file names too.
- No agent adds an entry to `.claude/comment-scan-allowlist.toml` or narrows a pattern to pass. Rewrite the text or ask.
- **Good:** `// Algorithm: stochastic hatch interlacing. Source: [Author et al. 2010]. Chosen because it hides layer seams.`
- **Bad:** `// M3: per the design doc, tips are 0.4 mm.`

### Documentation Truthfulness
- `.claude/doc-truthfulness-rules.md` governs what a doc comment or document may claim. Pass its path to every agent that writes or checks documentation.

## Licences and Copied Code
- Line 1 of every file we write is `// SPDX-License-Identifier: AGPL-3.0-only`.
- Copying is welcome from code under AGPL-3.0, GPL-3.0, or a permissive licence that allows it. Check the file's own licence first.
- A copied or translated file keeps its original copyright and licence lines and gets a row in `docs/PROVENANCE.md`, with the source commit, in the same commit.
- Blender (GPL-2.0-or-later) and mslicer are read for ideas only. Code with no licence, or a non-commercial one, is ideas only too.
- Never copy closed-source code, text, icons or layouts. Screenshots of other programs stay out of git.

## Repository Identity
- The repository is public. Nothing pushed may identify the owner's real name, email, machine or folders.
- Commit with the repo-local identity (`vulcan-dev` and a GitHub noreply address), never the global one.
- Commit messages and pull requests carry no chat session links. A `Co-Authored-By` line is fine.
- No absolute local paths in tracked files.
- Never edit `scripts/check-identity.mjs` to pass. Fix the content.

## Owner's Standing Instructions
- Go as far as possible without asking the owner. When a question below leaves doubt, consult an Opus or Fable agent. Pause for the owner only if the answer is still inconclusive.
- Before building a feature, ask:
  1. Did the owner ask for this, or do their words reasonably imply it? Use their words, not a reading of them. If not, what need does it fill, and why does that matter?
  2. Does it follow the principles of the app that the owner laid out and confirmed?
- When reviewing a design or plan, and again when reviewing a finished task, ask:
  1. Does it follow best practice for code quality, re-use and modularity?
  2. Does it follow best practice for UI, UX and usability?
  3. Is it the best long-term solution, disregarding churn?
- The owner cares about the end user's experience, not the particulars of the code. The code must be done well: no dead code, no bugs, nothing that fails to do its job.
- Work in phases. Design and plan the milestone. Do all its tasks with several agents at once on as few branches as possible, each running only the tests for its own part. When all tasks are done, review them together. When the reviews pass, run all tests and go on to the next milestone.
- Every 90 minutes of work, do a drift check: hold what is being done against the owner's own words, and stop what serves none of them.
- Other sessions share the computer (Shadowcat, Seamwright, Titan Game Engine). Agree with them on heavy use of the processor and the graphics card.
- Keep tests lean. Prove a thing once. Add another proof only for an edge case users are likely to meet.
- For a technical problem you do not know how to solve, such as graphics or physics simulation, check the matching skill, then research online, before devising a solution.
- At the end of every milestone, review the rules the session set for itself that the owner did not ask for. For each one, state:
  1. The rule.
  2. What prompted it, and what need it serves.
  3. The effect it has had, and everything it has stopped the session from doing for the owner.
  Keep it only if the need is real and the effects are neither harmful nor wasteful. Otherwise drop it at once, or revise it to fix the flaws. Put the review in the milestone report.

## Workflow

### Temporary Files
- Scratch work goes in `temp/`, debug output in `debug/dumps/`. Git ignores both. Empty them with `trash` when done.

### Timing
- Answer "how long does this take" with the profiler once it exists, not with a one-off timing loop.

### Commits and Pushes
- Commit each finished piece of work once the gates pass, without asking.
- Push when a milestone is complete, or when the owner says so. Then watch CI (`gh run watch`) and fix forward if it goes red.
- `pnpm install` sets up the git hooks. Never bypass them. An agent that cannot pass a gate stops and reports.

### Plans
- Each milestone gets a design, then its own task plan. Walk through them with the owner when they are present; otherwise the session approves them by the questions below.
- Once a plan is approved, work through it without asking to continue.
- The last step of a plan is updating `docs/PLAN.md`, `docs/TODO.md` and this file.

## Shared Resources
- One at a time: a timing or profiling run (free when no build is running), and the running Vulcan window that a test drives (free when no Vulcan process is running).
- Release both before asking the owner a question and waiting.

## Skills and Agents
- UI design: `desktop-ui:creative-editor-ux-design` (plates, supports, node graph, presets), `desktop-ui:desktop-ux-design` (3D view, panels, dialogs), `ui-core:ux-foundation` (principles).
- This code base: `vulcan-codebase-graph` (scene, steps, evaluation, files), `vulcan-codebase-cmd` (commands, jobs, MCP), `vulcan-codebase-view` (3D view, camera, picking, handles), `vulcan-codebase-window` (docking, panels, settings, texts).
- UI code: `desktop-ui:egui-rust`. 3D view rendering: `3d-engine-development:realtime-rendering-3d`.
- Load the matching skill before substantive work in its area. Subagents do not load skills on their own: name the skill in the brief.
- Implementation, review and research go to the global `sdd-*` agents.
