# Milestone 0: results

Written 2026-12-23. Five trials ran before any product code. **Trials 1, 3 and 5 FAILED their pass lines as written. Trial 2 passed. Trial 4 sets a target.** The session decided how to go on, under the authority the owner gave on 2026-12-23. A review of the trials is included below.

Numbers are **measured** unless marked **read** or **inferred**. "The large job" is 11.7 million triangles and 2,829 layers, with a Chitubox file of the same model.

## 1. Output: is Encrust's output right for the Photon P1 Max?

**Answer: no, FAIL.** As published it leaves solid material out where parts overlap, and settings differ.

**Method.** Encrust sliced the large job. Every settings field was compared with Chitubox's file, and 200 evenly spread layers were compared against it and the STL. UVtools opened the output.

| Pass line | Result, as published | Verdict |
|---|---|---|
| Every settings difference has an accepted reason | 11 rows have none | fail |
| Size within 0.01% of the STL, corrected profile | X +0.0007%, Y +0.0004% | pass |
| 99.9% of edges within 1 px of Chitubox, none over 2 | p99.9 5.43 px; 41.6% of straight points over 2 px | fail |
| UVtools opens it, same layers | opens, 2830 layers (one empty extra); 3 layers checked | pass |
| Mirroring and turn the same | same | pass |

**Cause of the missing material.** Encrust's import summed each shell's volume in 32-bit numbers about the world origin, so small sound shells were turned inside out. With a 64-bit sum about a corner of the shell, at Chitubox's pixel pitch:

| Same 200 layers | Before | After |
|---|---|---|
| Regions over 100 px lit only by Chitubox | 195 | 1 (487 px) |
| Straight edges p99.9 / max, px | 0.64 / over 50 | 0.59 / 29.26 |
| Straight points over 2 px | 20,113 | 29 |
| Thin and corner points p99.9 / max, px | 9.31 / over 50 | 6.86 / over 50 |

**After the fix it still does not meet the pass line.**

- The 487 px region's cause is unknown. It is probably not the import step, so it may be in the code to be copied (inferred).
- 84,174 thin and corner points are over 2 px. Nobody has looked at what they are.
- The review found no lit region of 10 px or more wholly missing on 40 of the layers, but eight patches of up to 22 px that only Chitubox lights.

**Screen size.** Edges against the corrected profile also fail for a second reason: Chitubox draws at 285.5 x 214 mm, which is +0.069% in X and +0.127% in Y against 24.8 micron pixels. Anycubic states both (read). Only a measured print can tell which is physical. The size pass shows that Encrust draws at its profile's pitch, not that parts come out the right size.

**Limits.** 200 of 2,829 layers. The fixed build was run only at Chitubox's pitch, and UVtools did not check its output. Nothing here shows that a file prints well.

**Changes.** Encrust's slicing is still copied, with the import step corrected. Milestone 2 compares every layer, explains the remaining region and the thin and corner errors, and settles the 11 settings differences.

## 2. Anchors: do support tips survive changes to earlier steps?

**Answer: yes, PASS** on an easy test.

**Pass line:** every loss reported, at least 95% survive where the surface did not change (each model alone), no tip jumps elsewhere.

**Method.** 300 automatic tips on each of models A, B and C went through eleven edits. The truth came from the edit numbers, not from the anchor code. Two rules were tried: position and direction (A), and the same with surface labels (B).

| Model | Unchanged tips that survived | Changed or removed tips reported | Jumps, silent losses |
|---|---|---|---|
| A | 2895 of 2895 | 405 of 405 | 0 |
| B | 2499 of 2499 | 801 of 801 | 0 |
| C | 2556 of 2556 | 744 of 744 | 0 |

Both rules gave these totals. Rule A moved 204 removed tips onto new surface; rule B moved none there.

**Limits.** No edit remeshes, smooths or simplifies, so the distances 0.05 mm, 0.5 mm and 30 degrees are barely tested. The labels came from another boolean library; Manifold's labels are untested.

**Changes.** Design section 4.6 takes the rule, with labels. "Moved" tips are shown to the user.

## 3. Queues: does the screen stay smooth while slicing?

**Answer: no, FAIL.** No variant met the pass line in all three runs.

**Pass line:** 99% of frames within 16.7 ms and none over 33 ms; 99% of render tasks start within 2 ms, none later than 8 ms.

**Method.** The large job was sliced on 23 workers while a 60 Hz window drew the model, three runs of 60 s per variant. Ordered queues were compared with a single queue and with fallbacks.

| Variant, ms | Frame p99 / max | Render start p99 / max | Missed refreshes per run |
|---|---|---|---|
| Idle | 16.9-17.0 / 23.3 | 0.07 / 0.47 | 0 |
| Ordered queues | 65-82 / 272 | 56-69 / 262 | 380-391 of 3100 |
| 2 workers kept, slicing at low priority | 18.2-18.9 / 53 | 0.85-0.87 / 20.4 | 15-22 of 3600 |

- A running piece cannot be interrupted, and pieces last up to seconds; this is why order alone fails (inferred).
- Keeping workers back costs about 9% of layers per second.
- Against one kept worker, two improve render start only (p99 0.86 against 2.05 ms), not missed frames.
- Why some frames are still missed is not known.
- 21 to 30% of idle frames are over 16.7 ms, so that limit mostly measures timer jitter.

**Limits.** One fast 24-thread computer, one screen, one job, no interface drawing, Windows only.

**Changes.** Two workers are kept for the render and interface queues (one on small processors, not tried), and the rest run at lower priority. This reduces the problem; it does not meet the pass line.

## 4. Speed: how fast is fast enough?

**Answer: 82 s or less** for the large job, STL to saved file, on the owner's computer.

**Method.** The Encrust build with the import fix sliced the large job, anti-aliasing on, three counted runs after a warm-up.

The median was 81.7 s (published build: 81.4 s). Reading the file alone took about 8.3 s.

**Limits.** Chitubox was not timed; if it is faster, its time becomes the target.

## 5. Booleans: are the copied booleans strong enough?

**Answer: no, FAIL.**

**Pass line:** all clean cases right; at least 90% of broken cases right, the rest refused with an error, none silently wrong.

**Method.** 39 clean and 48 broken cases were judged at sample points. Broken cases were eight kinds of damage on three shapes.

| Candidate | Clean right | Broken right / refused / silently wrong |
|---|---|---|
| Encrust's booleans | 39 of 39 | 38 / 0 / 10 |
| Manifold alone | 39 of 39 | 6 / 42 / 0 |
| Encrust's repair, then Manifold | 39 of 39 | 36 / 12 / 0 |
| Manifold; a trial repair only if refused | 39 of 39 | 48 / 0 / 0 |

Encrust's loss comes from its own mending step inside the boolean. On model C (2.25 million triangles) Manifold took 0.65 to 1.23 s per operation and Encrust 6.4 to 7.5 s.

**Limits.** The passing repair is a Python prototype, chosen after seeing the results, and it **fills hollow interiors with no error** (a 7,000 mm3 hollow box came out as 8,000 mm3). No trial case had a cavity, no dense mesh was damaged, and boolean tolerance was not tested.

**Changes.** Booleans use Manifold. A mesh goes in as it is; repair runs only when Manifold refuses it. The product needs its own repair that keeps hollow interiors, tested with a hollow box. A mesh it cannot repair is refused with an error, never silently changed. Building then needs CMake and a C++ compiler.
