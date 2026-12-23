// SPDX-License-Identifier: GPL-3.0-only
import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test, expect } from "vitest";
import {
  scanContent,
  scanFileName,
  selectFiles,
  gateFileSet,
  instrumentComponents,
  instrumentFingerprint,
  instrumentHashInput,
  SELF_TEST_SPECIMENS,
  selfTestJudge,
  rulesetOf,
} from "./check-comment-refs.mjs";
import { GENERATED_ROOT } from "./lib/gate-corpus.mjs";
import { scrubGitEnv } from "./lib/run-git.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

// Every fixture string below is a SPECIMEN whose exact wording is the thing under test: an id, a
// date, a filename these fixtures must reproduce verbatim to prove the pattern matches it. The
// scan reads this file like any other; the tracked exemption list covers it as a whole.

const kinds = (fixture) => scanContent(fixture).hits.map((h) => h.kind);

test("self-test specimens are judged as labelled and cover both outcomes", () => {
  expect(selfTestFailures(SELF_TEST_SPECIMENS, selfTestJudge)).toEqual([]);
  expect(SELF_TEST_SPECIMENS.some((s) => s.finding)).toBe(true);
  expect(SELF_TEST_SPECIMENS.some((s) => !s.finding)).toBe(true);
});

test("rulesetOf is 8 hex characters", () => {
  expect(rulesetOf()).toMatch(/^[0-9a-f]{8}$/);
});

test("running the checker prints its ruleset id beside the result", () => {
  const r = runGate(process.cwd());
  expect(r.status).not.toBe(2);
  expect(`${r.stdout}${r.stderr}`).toMatch(/ruleset [0-9a-f]{8}/);
});

test("rulesetOf changes when the exemption list changes", () => {
  const entry = { entry: 1, file: "scripts/b.mjs", form: "text", text: "alpha", reason: "r" };
  expect(rulesetOf([entry])).not.toBe(rulesetOf([]));
  expect(rulesetOf([entry])).toBe(rulesetOf([{ ...entry }]));
});

test("a milestone id in a line comment is flagged", () => {
  expect(kinds("// Kept minimal for M8c-1.\n")).toEqual(["milestone/task id"]);
});

test("ordinary commentary is not flagged", () => {
  expect(scanContent("// Uses a Set for O(1) lookups.\n").hits).toEqual([]);
});

test("a phase or workstream id is flagged", () => {
  expect(kinds("// Fixed in D9 alongside the traversal pass.\n")).toEqual([
    "phase / workstream / invariant id",
  ]);
});

// The separated writers name the same artifact as the unspaced one. Revert direction: drop either
// alternative from the entry and its row here turns red.
test("a phase id written with a hyphen or an underscore is flagged", () => {
  for (const fixture of ["// Fixed in D-9 today.\n", "// Landed under W_2.\n"]) {
    expect(kinds(fixture)).toEqual(["phase / workstream / invariant id"]);
  }
});

// A one-member class would be widened to the SPACE writer, where a single capital plus a space
// plus a quantity is ordinary English rather than an id.
test("a capital, a space and a quantity are not read as a phase id", () => {
  expect(scanContent("// Each T 4 cells wide, and I 2 rows deep.\n").hits).toEqual([]);
});

test("a sweep marker is flagged", () => {
  expect(kinds("// Cleaned up in sweep 12.\n")).toEqual(["sweep / round / review marker"]);
});

test("a plural and a hyphenated sweep marker are flagged", () => {
  expect(kinds("// Burned down across sweeps 2a+2b.\n")).toEqual(["sweep / round / review marker"]);
  expect(kinds("// Caught by review (Sweep-1 lesson).\n")).toEqual(["sweep / round / review marker"]);
});

// Two rules govern this one span, and both are reported.
test("a dated plan filename is reported under every rule it breaks", () => {
  const fixture = "// Plan: `docs/superpowers/plans/2026-07-15-m13a-formula-library.md`.\n";
  expect(kinds(fixture)).toEqual(expect.arrayContaining(["dated plan/spec file", "repo document pointer"]));
});

// A subject is a GROUP, so a wrapped phrase is attributed to the line it STARTS on, a line whose
// text does not contain the whole phrase. The matched words travel with the finding for that
// reason.
test("a hit carries the matched text alongside the source line", () => {
  const fixture = "// the comparator is evaluated once, unlike before the\n// fix it replaces\n";
  const [hit] = scanContent(fixture).hits;
  expect(hit.kind).toBe("history narration");
  expect(hit.text).not.toContain(hit.match);
  expect(hit.match).toContain("before the");
  expect(hit.match).toContain("fix");
});

test("every named tracking document is a repo document pointer", () => {
  for (const file of [
    "TODO.md",
    "PLAN.md",
    "HISTORY.md",
    "OPEN_BUGS.md",
    "CLOSED_BUGS.md",
    "POST_WORK_FINDINGS.md",
    "ARCHITECTURE.md",
    "ENGINE_PRINCIPLES.md",
  ]) {
    expect(kinds(`// See \`docs/${file}\` for the backlog.\n`), file).toContain("repo document pointer");
    expect(kinds(`// Tracked in ${file}.\n`), file).toContain("repo document pointer");
  }
});

test("a design-document citation is a pointer in code", () => {
  const fixture = "// Rationale: `docs/design/ARCHITECTURE.md` section on layering.\n";
  expect(kinds(fixture)).toContain("repo document pointer");
});

// The tracker entry requires a pointer CONSTRUCTION: the names occur as ordinary prose, and the
// `TODO:` marker itself is a code marker, not a deferral to a document.
test("a tracker named without its extension is still a pointer", () => {
  for (const written of ["see TODO", "logged in TODO", "in the OPEN_BUGS", "per PLAN"]) {
    expect(kinds(`// Remaining cases: ${written} for details.\n`), written).toContain(
      "extensionless tracker pointer",
    );
  }
});

test("a plain deferral marker is allowed and a tracker name used as prose is not a pointer", () => {
  expect(scanContent("// TODO: Extract token parsing into a stateless utility.\n").hits).toEqual([]);
  expect(scanContent("// A PLAN value is rejected when its steps disagree with the tree.\n").hits).toEqual([]);
});

test("a deferral marker without the colon prefix is malformed", () => {
  expect(kinds("// TODO extract token parsing into a utility.\n")).toContain("malformed deferral marker");
  expect(kinds("// TODO(dave): extract token parsing.\n")).toContain("malformed deferral marker");
});

test("a deferral marker carrying an assignee, a date or an id is flagged", () => {
  for (const fixture of [
    "// TODO: @dave extract token parsing.\n",
    "// TODO: extract token parsing by 2026-10-01.\n",
    "// TODO: extract token parsing (see #412).\n",
  ]) {
    expect(kinds(fixture), fixture).toContain("deferral marker carrying assignee, date or id");
  }
});

test("a well-formed deferral marker describing technical work is not flagged", () => {
  expect(scanContent("// TODO: Implement exponential backoff for network timeout retries.\n").hits).toEqual([]);
  expect(scanContent("// TODO: Extract token parsing into a distinct, stateless utility class.\n").hits).toEqual([]);
});

test("a deferral written as prose instead of a marker is flagged", () => {
  for (const fixture of [
    "// deferred to later: handle network timeouts\n",
    "// Fix this memory leak later.\n",
    "// We should handle the overflow case later.\n",
  ]) {
    expect(kinds(fixture), fixture).toContain("untracked deferral");
  }
});

test("the word later describing code structure is not a deferral", () => {
  expect(scanContent("// Handle the clamp first; a later pass resolves overlaps.\n").hits).toEqual([]);
  expect(scanContent("// Implement the smoothing stage later in the pipeline order.\n").hits).toEqual([]);
});

test("tracker and review identifiers are flagged", () => {
  for (const fixture of [
    "// Per TICKET-842: add padding to the struct.\n",
    "// Part of Epic 5.\n",
    "// Raised in sprint 14.\n",
    "// Reverts the change from PR #31.\n",
    "// Tracked as issue #208.\n",
    "// Workaround for GH-77.\n",
  ]) {
    expect(kinds(fixture), fixture).toContain("tracker or review id");
  }
});

test("a standard or encoding name with a hyphen and digits is not a tracker id", () => {
  expect(scanContent("// Reads UTF-8 and writes SHA-256 digests per ISO-8601.\n").hits).toEqual([]);
});

test("narration addressed to a reviewer or a thread is flagged", () => {
  for (const fixture of [
    "// As discussed in the PR, the cache is bypassed here.\n",
    "// Requested by the reviewer: keep this branch.\n",
    "// Addresses reviewer feedback on the loop bound.\n",
    "// This pull request widens the buffer.\n",
    "// As agreed, the order is fixed.\n",
  ]) {
    expect(kinds(fixture), fixture).toContain("review-thread narration");
  }
});

test("narration of an edit instead of the current behaviour is flagged", () => {
  for (const fixture of [
    "// Fixed a bug where the shadows flickered when the camera moved.\n",
    "// I bypassed the cache because the stream is real time.\n",
    "// We replaced the array with a set.\n",
  ]) {
    expect(kinds(fixture), fixture).toContain("change narration");
  }
});

test("a present-tense constraint is not change narration", () => {
  expect(scanContent("// Uses a Set to enforce O(1) lookups; duplicates degrade rendering.\n").hits).toEqual([]);
  expect(scanContent("// A fix-point iteration terminates when the delta is zero.\n").hits).toEqual([]);
});

test("history narration is flagged and `no longer` is not", () => {
  expect(kinds("// Previously this returned a bare list.\n")).toEqual(["history narration"]);
  expect(scanContent("// A revoked token is no longer present in the recipient mask.\n").hits).toEqual([]);
});

// The allusion construction, in a plain comment. Carries no word the history entry anchors on, so
// it fails ONLY under the allusion entry.
test("a definite reference to an incident by allusion is flagged in a comment", () => {
  expect(kinds("// Regression test for the reported panic in the move handler.\n")).toEqual([
    "history narration by allusion",
  ]);
});

test("the allusion construction is flagged with a plural incident noun", () => {
  expect(kinds("// A regression suite for the documented bugs in the retry path.\n")).toEqual([
    "history narration by allusion",
  ]);
});

// Code-facing strings are in scope, not just comments: the logged instance was a test name.
test("the allusion construction is flagged inside a test name", () => {
  const fixture = 'it("does not repeat the observed crash when the queue drains twice", () => {});\n';
  expect(kinds(fixture)).toEqual(["history narration by allusion"]);
});

// The same nouns name a CODE CONSTRUCT rather than an event; none carries a reporting participle
// between the determiner and the noun.
test("a code-construct name sharing the incident-noun vocabulary is not flagged", () => {
  for (const fixture of [
    "// Walks the panic path before returning the fallback value.\n",
    "// The crash handler restores the last committed frame.\n",
    "// This failure mode is covered by the retry loop above.\n",
    "// An error type distinguishes a parse failure from a resource cap.\n",
  ]) {
    expect(kinds(fixture)).not.toContain("history narration by allusion");
  }
});

test("a reporting participle in front of a construct-noun compound is not flagged", () => {
  expect(kinds("// The observed failure mode matches the one predicted by the model.\n")).not.toContain(
    "history narration by allusion",
  );
});

test("an unnamed spec reference is flagged", () => {
  expect(kinds("// Field ordering follows the spec'd default.\n")).toEqual(["unnamed spec reference"]);
});

test("a spelled-out task id is flagged", () => {
  expect(kinds("// The extra pass came in with Task 14j.\n")).toEqual(["milestone/task id"]);
});

// A local marker is an initial plus a number: a review finding, a numbered fix pass, a version
// label. The hyphenated writer is the same id as the bare one.
test("a local letter+digit marker is flagged in both writers", () => {
  expect(kinds("// The C1 no-pool-query property.\n")).toEqual(["local letter+digit marker"]);
  expect(kinds("// Reachable via the C-2 frame's audience field.\n")).toEqual(["local letter+digit marker"]);
  expect(kinds("// V1 approximation of the wash.\n")).toEqual(["local letter+digit marker"]);
});

test("a versioned symbol name is not a version-label marker", () => {
  expect(scanContent("// `PanelLayoutV1` is the persisted shape; `Vec2` is its unit.\n").hits).toEqual([]);
});

test("a whitespace-free string literal is read like prose", () => {
  expect(kinds('const note = "previously";\n')).toEqual(["history narration"]);
});

test("a token-shaped literal that matches a ban is flagged", () => {
  expect(kinds('const label = "C1";\n')).toEqual(["local letter+digit marker"]);
});

test("a literal that is an import specifier or include argument is not scanned", () => {
  expect(scanContent('import x from "./docs/PLAN.md";\n').hits).toEqual([]);
  expect(scanContent('const m = await import("./docs/PLAN.md");\n').hits).toEqual([]);
  expect(scanContent('const s = include_str!("../docs/PLAN.md");\n').hits).toEqual([]);
});

test("commentsOnly skips literals and identifiers but still reads comments", () => {
  const code = 'const fixedInM8c = "previously";\n';
  expect(scanContent(code, { commentsOnly: true }).hits).toEqual([]);
  expect(scanContent("// Previously x.\n", { commentsOnly: true }).hits).toHaveLength(1);
});

test("declared identifiers matching a ban are flagged in Rust and JavaScript", () => {
  expect(kinds("fn m8c_fix() {}\n")).toEqual(["milestone or task id"]);
  expect(kinds("const fixedInM8c = 1;\n")).toEqual(["milestone or task id"]);
  expect(kinds("let previously_cached = 1;\n")).toEqual(["history narration"]);
  expect(kinds("pub struct ContactPhase2 {}\n")).toEqual(["milestone or task id"]);
  expect(kinds("const notes_20261112 = 1;\n")).toEqual(["date"]);
});

test("ordinary domain identifiers are not flagged", () => {
  for (const name of ["prefix_sum", "postfix", "step_two", "phase", "Taskbar", "mat4", "Vec2", "sha256", "m00", "m11", "round_trip", "findings"]) {
    expect(scanContent(`let ${name} = 1;\n`).hits, name).toEqual([]);
  }
});

test("scanFileName reads the base name only", () => {
  expect(scanFileName("scripts/m8c-notes.mjs").map((h) => h.kind)).toEqual(["milestone or task id"]);
  expect(scanFileName("scripts/notes-20261112.mjs").map((h) => h.kind)).toEqual(["date"]);
  expect(scanFileName("src/server/src/lib.rs")).toEqual([]);
  expect(scanFileName("m8c/clean.rs")).toEqual([]);
});

test("a numbered severity word and a numbered remedy are markers", () => {
  expect(kinds("// Critical 2 regression: the guard must stay.\n")).toEqual(["sweep / round / review marker"]);
  expect(kinds("// FIX 2: an inline roll still stores the default.\n")).toEqual(["sweep / round / review marker"]);
});

// It is the NUMBER that makes the phrase name a finding somebody filed.
test("an unnumbered severity word is not a marker", () => {
  expect(scanContent("// A critical failure here fails closed.\n").hits).toEqual([]);
});

test("a numbered constraint is flagged in a comment and in an explanatory string", () => {
  expect(kinds("// Global Constraint 1: one runtime instance.\n")).toEqual(["numbered constraint"]);
  expect(kinds('it("Constraint 1: single runtime instance", () => {});\n')).toEqual(["numbered constraint"]);
});

test("a parenthesised ISO date is a stamp and a bare ISO date literal is program data", () => {
  expect(kinds("// Counted for the release (2026-07-30).\n")).toEqual(["date stamp"]);
  expect(scanContent('const cutoff = "2026-07-30"; // the retention boundary\n').hits).toEqual([]);
});

test("a pathless design-document reference is flagged", () => {
  const fixture = "// Hidden fields are stripped (ARCHITECTURE section 2 invariant 4).\n";
  expect(kinds(fixture)).toContain("pathless durable document reference");
});

test("a section pointer naming no document is flagged and one naming a standard is not", () => {
  expect(kinds("// Described in Section 3 of the reference.\n")).toContain("unnamed section pointer");
  expect(scanContent("// Address layout per RFC 4291 §2.5.5.2.\n").hits).toEqual([]);
});

// Stylesheet comment syntax, both forms. The block form carries its state across lines, so the id
// sits on the continuation line rather than the opener.
test("a stylesheet line comment and block comment are lexed as comment text", () => {
  expect(kinds("--slate-950: #16161f; // re-audited at M8\n")).toEqual(["milestone/task id"]);
  const { hits } = scanContent("/* Tier 1 raw primitives.\n   Re-audited at M12. */\n");
  expect(hits.map((h) => h.line)).toEqual([2]);
  expect(hits.map((h) => h.kind)).toEqual(["milestone/task id"]);
});

test("a markup comment is lexed as comment text", () => {
  expect(kinds("<div></div> <!-- reworked in sweep 4 -->\n")).toEqual(["sweep / round / review marker"]);
});

// The grouped subject. A multi-word ban pattern is defeated by an ordinary line wrap at one of its
// spaces, and the halves are individually innocent, so these cases pin the unit of the scan.
test("a task id split across a line wrap is one subject, attributed to its first line", () => {
  const fixture = "// silently truncate the chain. Fixed during Task\n// 6 as a real bug; the distinction is a no-op.\n";
  const { hits } = scanContent(fixture);
  expect(hits.map((h) => h.kind)).toEqual(["milestone/task id"]);
  expect(hits.map((h) => h.line)).toEqual([1]);
});

test("a history phrase split across a line wrap is one subject", () => {
  expect(kinds("// the comparator is evaluated once, unlike before the\n// fix it replaces\n")).toEqual([
    "history narration",
  ]);
});

// A blank line ends a comment block, so two innocent halves in DIFFERENT blocks stay innocent.
test("a block break stops the join", () => {
  expect(scanContent("// a sentence ending in Task\n\n// 6 opens the next block.\n").hits).toEqual([]);
});

// A doc comment's last words joined to the declaration beneath it would manufacture a phrase
// nobody wrote, converting a false negative into a false positive.
test("a comment block is never joined to the code line beneath it", () => {
  expect(scanContent("/// Rolls each group deterministically.\npub spec: RollSpec,\n").hits).toEqual([]);
});

// A comment TRAILING a statement is written against that statement, not as a continuation of the
// block above it.
test("a trailing comment neither extends a comment block nor is extended by one", () => {
  const fixture = "// a trailing clause about Task\nlet n = count(); // 6 of them arrive\n";
  expect(scanContent(fixture).hits).toEqual([]);
});

test("a prose string literal neither extends a comment block nor is extended by one", () => {
  const fixture = '// a trailing clause about Task\nassert!(ok, "a message that mentions 6 of them");\n';
  expect(scanContent(fixture).hits).toEqual([]);
});

// Separator spelling: a marker's words may be joined by a hyphen, an underscore or a space, and
// the widening is derived from the pattern's own source rather than enumerated.
test("a hyphen-only marker pattern matches its spaced and underscored spellings", () => {
  for (const written of ["buddy-check", "buddy check", "buddy_check"]) {
    expect(kinds(`// Found during a multi-round ${written} of the branch.\n`), written).toEqual([
      "sweep / round / review marker",
    ]);
  }
});

// The widening rewrites the PATTERN, never the subject: a subject-side rewrite retokenizes the
// text and exposes boundaries the patterns rely on.
test("a versioned constant is not retokenized into a local marker", () => {
  expect(scanContent("/// Engine-owned schema-vocabulary version (`SCHEMA_FORMAT_V1`).\n").hits).toEqual([]);
});

test("a spaced quantity is not fused into a local marker", () => {
  expect(scanContent("// A 1-hex token spans the hex it sits in.\n").hits).toEqual([]);
});

test("a class-spelled marker pattern matches all three of its separator spellings", () => {
  for (const written of ["fix-round", "fix round", "fix_round"]) {
    expect(kinds(`// Converted during the ${written} that follows.\n`), written).toEqual([
      "sweep / round / review marker",
    ]);
  }
});

// One row per respelled separator, naming the neighbour that defeated the bare widening. A row's
// three writers must all reach the same entry; a row failing on one writer is an entry reachable
// under two spellings out of three.
const RESPELLED_SEPARATORS = [
  ["history phrase, group boundary", "history narration",
    ["before the fix", "before-the-fix", "before_the_fix"]],
  ["history phrase, past tense writer", "history narration",
    ["after the rewrite", "after-the-rewrite", "after_the_rewrite"]],
  ["history compound, group boundary", "history narration",
    ["pre-refactor", "pre refactor", "pre_refactor"]],
  ["process marker, group boundary", "process marker",
    ["dispatch brief", "dispatch-brief", "dispatch_brief"]],
  ["process marker, second qualifier", "process marker",
    ["task brief", "task-brief", "task_brief"]],
  ["sweep marker finding form, escape neighbour", "sweep / round / review marker",
    ["finding 3", "finding-3", "finding_3"]],
  ["sweep marker severity form, escape neighbour", "sweep / round / review marker",
    ["critical 2", "critical-2", "critical_2"]],
  ["spelled-out task form, escape neighbour", "milestone/task id",
    ["Task 4", "Task-4", "Task_4"]],
  ["numbered constraint, escape neighbour", "numbered constraint",
    ["Constraint 5", "Constraint-5", "Constraint_5"]],
  ["unnamed brief pointer, escape neighbour", "unnamed brief pointer",
    ["the brief requires", "the brief-requires", "the-brief_requires"]],
  ["tracker id, ticket form", "tracker or review id",
    ["ticket 42", "ticket-42", "ticket_42"]],
  ["tracker id, pull request form", "tracker or review id",
    ["pull request #9", "pull-request #9", "pull_request #9"]],
  ["review narration, group boundary", "review-thread narration",
    ["as discussed", "as-discussed", "as_discussed"]],
  ["change narration, repair form", "change narration",
    ["fixed a bug", "fixed-a-bug", "fixed_a_bug"]],
  ["untracked deferral, deferred form", "untracked deferral",
    ["deferred to later", "deferred-to-later", "deferred_to_later"]],
];

test("every respelled separator reaches all three of its writers", () => {
  for (const [label, kind, writers] of RESPELLED_SEPARATORS)
    for (const written of writers) {
      expect(kinds(`// A comment mentioning ${written} in passing.\n`), `${label}: ${written}`).toContain(kind);
    }
});

// The qualifier takes a following NUMBER rather than a following word, and only the separator
// inside the phrase passed the neighbour test.
test("the date-stamp qualifier reaches its fully separated writers", () => {
  for (const written of ["as of 2026", "as-of-2026", "as_of_2026"]) {
    expect(kinds(`// Counted ${written} for the release window.\n`), written).toContain("date stamp");
  }
});

test("the section-pointer separator reaches all three of its writers", () => {
  for (const written of ["Section 3", "Section-3", "Section_3"]) {
    expect(kinds(`// Described in ${written} of the reference.\n`), written).toContain("unnamed section pointer");
  }
});

// The measured counter-case, and the reason the neighbour test is not simply loosened: respelling
// the local marker's optional hyphen would admit the SPACE writer, an initial followed by a space
// and a digit being ordinary English.
test("the local letter+digit separator is deliberately not widened to a space", () => {
  for (const written of ["C-2", "C2"]) {
    expect(kinds(`// Raised as ${written} during the pass.\n`), written).toContain("local letter+digit marker");
  }
  expect(kinds("// A 1-hex token spans the hex it sits in.\n")).not.toContain("local letter+digit marker");
});

// Hyphenating turns a noun into an adjectival compound naming a code symbol's scope, which is not
// a document pointer.
test("a hyphenated spec compound is not an unnamed spec reference", () => {
  expect(kinds("// Resolved per spec for this field.\n")).toContain("unnamed spec reference");
  expect(kinds("// A per-spec field, not a per-group one.\n")).not.toContain("unnamed spec reference");
});

test("a determiner-plus-brief phrase deferring to it is an unnamed brief pointer", () => {
  expect(kinds("// Not exactly the fixture the brief calls for.\n")).toContain("unnamed brief pointer");
  expect(kinds("// This brief specifies the fixture shape.\n")).toContain("unnamed brief pointer");
});

test("brief as an ordinary adjective, or as a verb's object, is not an unnamed brief pointer", () => {
  expect(kinds("// Logs a brief pause before the retry.\n")).not.toContain("unnamed brief pointer");
  expect(kinds("// Keep the summary short; keep it brief.\n")).not.toContain("unnamed brief pointer");
  expect(kinds("// An implementer obeys the brief, not the guidance.\n")).not.toContain("unnamed brief pointer");
});

// A date's hyphens are its FORMAT, not a word separator: widening them would read a
// space-separated triple of numbers as a date.
test("a date's own hyphens are not widened into other separators", () => {
  expect(kinds("// Superseded by 2026-08-17-plan.md in the archive.\n")).toContain("dated plan/spec file");
  expect(kinds("// Sized 2026 08 17.md across the three columns.\n")).not.toContain("dated plan/spec file");
});

// ---------------------------------------------------------------------------
// The instrument fingerprint.
// ---------------------------------------------------------------------------

// What the fingerprint HASHES is what makes a printed count comparable to an earlier one. A
// component left out produces a stable hash that fails to move when the rule it governs does.
test("the instrument fingerprint hashes exactly the components that decide a count", () => {
  expect(instrumentComponents().functions).toEqual([
    "splitLine",
    "lineSubject",
    "subjectGroups",
    "scanContent",
    "scanFileName",
    "identifierHits",
    "declaredNames",
    "bannedMatchesIn",
    "separatorFlexible",
    "separatorOnlyClass",
    "selectFiles",
    "under",
  ]);
  expect(instrumentComponents().patterns).toEqual([
    "BANNED",
    "IDENTIFIER_PATTERNS",
    "STRING_LITERAL",
    "PATH_LITERAL_CONTEXT",
  ]);
  expect(instrumentComponents().values).toEqual([
    "DECLARATION_PATTERNS",
    "SEPARATOR_CLASS",
    "SEPARATOR_CHARS",
    "WHITESPACE_ESCAPES",
    "ROOTS",
    "COVERED_EXTS",
    "GENERATED_ROOT",
  ]);
});

test("the instrument fingerprint is stable across calls", () => {
  expect(instrumentFingerprint()).toBe(instrumentFingerprint());
  expect(instrumentFingerprint()).toMatch(/^[0-9a-f]{8}$/);
});

// The report and the hash enumerate the SAME components in the same order. They derive from one
// record, so this holds by construction; the test fails if a second hand-written enumeration is
// reintroduced into either.
test("the hash input and the reported component list are the same enumeration", () => {
  const parts = instrumentComponents();
  const reported = [...parts.functions, ...parts.patterns, ...parts.values];
  expect(instrumentHashInput().map(([name]) => name)).toEqual(reported);
});

// A component whose hashed value is undefined serializes to null, so its changes stop moving the
// fingerprint while its name still appears in the report.
test("every hashed component contributes a defined value", () => {
  for (const [name, hashed] of instrumentHashInput()) {
    expect(hashed, `${name} hashed to undefined`).toBeDefined();
  }
});

// ---------------------------------------------------------------------------
// Match iteration.
// ---------------------------------------------------------------------------

// Two instances of the SAME pattern in one subject are two violations.
test("a group carrying two instances of one pattern reports both", () => {
  const fixture = "// Raised in sweep 2 and again in sweep 5 of the same branch.\n";
  const sweeps = scanContent(fixture).hits.filter((h) => h.kind === "sweep / round / review marker");
  expect(sweeps.map((h) => h.match)).toEqual(["sweep 2", "sweep 5"]);
});

// ---------------------------------------------------------------------------
// Corpus scoping.
// ---------------------------------------------------------------------------

test("selectFiles keeps covered extensions under the roots and repository-root config files", () => {
  const { codeFiles } = selectFiles([
    "src/server/src/lib.rs",
    "src/client/App.svelte",
    "src/client/theme.scss",
    "src/client/theme.css",
    "scripts/check-comment-refs.mjs",
    "examples/minimal/index.ts",
    "tools/viewer/index.html",
    "tools/viewer/view.js",
    "vitest.config.mjs",
    "docs/PLAN.md",
    "README.md",
    "pnpm-lock.yaml",
    "other/dir/stray.rs",
    "src\\server\\src\\win.rs",
  ]);
  expect(codeFiles).toEqual([
    "src/server/src/lib.rs",
    "src/client/App.svelte",
    "src/client/theme.scss",
    "src/client/theme.css",
    "scripts/check-comment-refs.mjs",
    "examples/minimal/index.ts",
    "tools/viewer/index.html",
    "tools/viewer/view.js",
    "vitest.config.mjs",
    "src/server/src/win.rs",
  ]);
});

// Generated output is out of scope by path prefix. The exclusion must remove exactly
// `GENERATED_ROOT`: a hand-written sibling one level up shares the `src/types/` prefix and stays.
test("selectFiles excludes generated output by path prefix and nothing broader", () => {
  const { codeFiles, generatedFiles } = selectFiles([
    `${GENERATED_ROOT}/ServerMsg.ts`,
    `${GENERATED_ROOT}-extra/Hand.ts`,
    "src/types/index.ts",
  ]);
  expect(generatedFiles).toEqual([`${GENERATED_ROOT}/ServerMsg.ts`]);
  expect(codeFiles).toEqual([`${GENERATED_ROOT}-extra/Hand.ts`, "src/types/index.ts"]);
});

// A scope reaches only the files under its prefix, on a path boundary.
test("gateFileSet applies a scope on a path boundary", () => {
  const paths = ["scripts/a.mjs", "scripts-extra/b.mjs", "src/c.rs", `${GENERATED_ROOT}/d.ts`];
  const { scanned, generatedExcluded } = gateFileSet(["scripts"], paths);
  expect(scanned).toEqual(["scripts/a.mjs"]);
  expect(generatedExcluded).toBe(0);
  expect(gateFileSet([], paths).generatedExcluded).toBe(1);
});

// The real tracked tree: the corpus must reach this repository's own gate scripts, or a clean
// result would be a corpus that never found the code.
test("the tracked tree's corpus reaches the gate scripts and no generated output", () => {
  const { scanned } = gateFileSet([]);
  expect(scanned).toContain("scripts/check-file-lines.mjs");
  expect(scanned.length).toBeGreaterThan(10);
  for (const p of scanned) expect(p.startsWith(`${GENERATED_ROOT}/`)).toBe(false);
});

// ---------------------------------------------------------------------------
// End to end: the command against a scratch repository.
// ---------------------------------------------------------------------------

const SCRIPT = join(dirname(fileURLToPath(import.meta.url)), "check-comment-refs.mjs");

/** Builds a scratch repository holding `files` (path to content), all tracked. */
function scratchRepo(files) {
  const repo = mkdtempSync(join(tmpdir(), "comment-refs-"));
  const git = (...args) => execFileSync("git", args, { cwd: repo, env: scrubGitEnv() });
  git("init", "-q");
  // The scan refuses to run without the scanned tree's exemption list; an empty one exempts nothing.
  const withList = { ".claude/comment-scan-allowlist.toml": "# no entries\n", ...files };
  for (const [path, content] of Object.entries(withList)) {
    mkdirSync(dirname(join(repo, path)), { recursive: true });
    writeFileSync(join(repo, path), content);
  }
  git("add", "-A");
  return repo;
}

/** Runs the gate in `cwd`, returning exit status and both streams. */
function runGate(cwd, ...args) {
  try {
    const stdout = execFileSync("node", [SCRIPT, ...args], {
      cwd,
      env: scrubGitEnv(),
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
    return { status: 0, stdout, stderr: "" };
  } catch (err) {
    return { status: err.status, stdout: String(err.stdout ?? ""), stderr: String(err.stderr ?? "") };
  }
}

test("the command exits 0 on a clean tree and prints the scanned and covered counts", () => {
  const repo = scratchRepo({ "src/lib.rs": "// Uses a Set for O(1) lookups.\nfn a() {}\n" });
  const r = runGate(repo);
  expect(r.status).toBe(0);
  expect(r.stdout).toContain("No ephemeral references.");
  expect(r.stdout).toContain("1 file(s) scanned");
  expect(r.stdout).toContain("0 hit(s) covered by 0 allowlist entr(ies)");
  expect(r.stdout).toMatch(/ruleset [0-9a-f]{8}/);
});

test("the command exits non-zero on a violation, naming file, line and kind", () => {
  const repo = scratchRepo({
    "src/lib.rs": "fn a() {}\n// Kept minimal for M8c-1; see docs/PLAN.md.\n",
  });
  const r = runGate(repo);
  expect(r.status).toBe(1);
  expect(r.stderr).toContain("src/lib.rs:2");
  expect(r.stderr).toContain("[milestone/task id]");
  expect(r.stderr).toContain("[repo document pointer]");
});

test("the command reports a banned file name without a line number", () => {
  const repo = scratchRepo({ "src/m8c_notes.rs": "fn a() {}\n" });
  const r = runGate(repo);
  expect(r.status).toBe(1);
  expect(r.stderr).toContain('src/m8c_notes.rs  [milestone or task id]  matched "m8c" in the file name');
});

test("the command does not scan untracked files or generated output", () => {
  const repo = scratchRepo({
    [`${GENERATED_ROOT}/Msg.ts`]: "// Kept minimal for M8c-1.\n",
    "src/lib.rs": "fn a() {}\n",
  });
  writeFileSync(join(repo, "src", "untracked.rs"), "// Kept minimal for M8c-1.\n");
  const r = runGate(repo);
  expect(r.status).toBe(0);
  expect(r.stdout).toContain("1 file(s) scanned");
  expect(r.stdout).toContain("1 generated file(s) excluded");
});

test("a scope matching no files is an error, never a pass", () => {
  const repo = scratchRepo({ "src/lib.rs": "fn a() {}\n" });
  const r = runGate(repo, "--scope", "nonexistent");
  expect(r.status).toBe(2);
  expect(r.stderr).toContain("--scope matched 0 files");
});

test("--cover fails on a prefix that matches nothing and on an unclaimed file", () => {
  const repo = scratchRepo({ "src/lib.rs": "fn a() {}\n", "scripts/x.mjs": "export {};\n" });
  const gap = runGate(repo, "--cover", "src");
  expect(gap.status).toBe(2);
  expect(gap.stderr).toContain("GAP");
  const typo = runGate(repo, "--cover", "src", "--cover", "scripts", "--cover", "exmples");
  expect(typo.status).toBe(2);
  expect(typo.stderr).toContain("EMPTY");
  const ok = runGate(repo, "--cover", "src", "--cover", "scripts");
  expect(ok.status).toBe(0);
});
