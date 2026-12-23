// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { isAbsolute, join } from "node:path";
import {
  ALLOWLIST_PATH,
  parseScanAllowlist,
  loadScanAllowlist,
  fixtureSpan,
  evaluateScanAllowances,
} from "./comment-scan-allowlist.mjs";
import { makeTempDir } from "./temp-dir.mjs";

const REASON = "specimen set for scripts/check-comment-refs.mjs: every string here is input text for that checker's tests and holds a banned form on purpose";
const FIXTURE_FILE = ["const OTHER = 1;", "export const SPECIMENS = [", '  "alpha",', "];", "const AFTER = 2;"].join("\n");
const TRACKED = new Set(["scripts/check-comment-refs.mjs", "scripts/a.test.mjs", "scripts/b.mjs", "src/a.rs"]);
const hit = (path, match, line = 1) => ({ path, line, kind: "k", text: "t", match });
const run = (hits, entries, extra = {}) =>
  evaluateScanAllowances({ hits, entries, readText: () => FIXTURE_FILE, trackedPaths: TRACKED, ...extra });
const textEntry = { entry: 1, file: "scripts/b.mjs", form: "text", text: "alpha", reason: "r" };
const fixtureEntry = { entry: 1, file: "scripts/check-comment-refs.mjs", form: "fixture", fixture: "SPECIMENS", reason: REASON };
const fileEntry = { entry: 1, file: "scripts/a.test.mjs", form: "file", reason: REASON };

const LIST = [
  "# header", "",
  "[[allow]]", 'file = "scripts/b.mjs"', 'text = "alpha"', 'reason = "r1"', "",
  "[[allow]]", 'file = "scripts/a.test.mjs"', 'scope = "file"', `reason = "${REASON}"`, "",
  "[[allow]]", 'file = "scripts/check-comment-refs.mjs"', 'fixture = "SPECIMENS"', `reason = "${REASON}"`, "",
].join("\n");

test("parseScanAllowlist reads the three forms in file order with 1-based entry numbers", () => {
  const { entries, problems } = parseScanAllowlist(LIST, "l.toml");
  expect(problems).toEqual([]);
  expect(entries.map((e) => [e.entry, e.form, e.file])).toEqual([
    [1, "text", "scripts/b.mjs"], [2, "file", "scripts/a.test.mjs"], [3, "fixture", "scripts/check-comment-refs.mjs"],
  ]);
  expect(entries[0].text).toBe("alpha");
  expect(entries[2].fixture).toBe("SPECIMENS");
});

test("parseScanAllowlist throws on an unparseable line with its line number", () => {
  expect(() => parseScanAllowlist("garbage\n", "l.toml")).toThrow(/^l\.toml:1: cannot parse/);
});

test("incomplete and unreasoned tables are reported by entry number and excluded", () => {
  const t = [
    "[[allow]]", 'file = "a.mjs"', 'reason = "r"',
    "[[allow]]", 'file = "a.mjs"', 'text = "x"', 'scope = "file"', 'reason = "r"',
    "[[allow]]", 'file = "a.mjs"', 'scope = "dir"', 'reason = "r"',
    "[[allow]]", 'text = "x"', 'reason = "r"',
    "[[allow]]", 'file = "a.mjs"', 'text = "x"', 'line = "3"', 'reason = "r"',
    "[[allow]]", 'file = "a.mjs"', 'text = "x"', 'reason = "  "',
    "[[allow]]", 'file = "a.mjs"', 'text = ""', 'reason = "r"',
  ].join("\n");
  const { entries, problems } = parseScanAllowlist(t, "l.toml");
  expect(problems.map((p) => [p.entry, p.kind])).toEqual([
    [1, "INCOMPLETE ENTRY"], [2, "INCOMPLETE ENTRY"], [3, "INCOMPLETE ENTRY"], [4, "INCOMPLETE ENTRY"],
    [5, "INCOMPLETE ENTRY"], [6, "EMPTY REASON"], [7, "INCOMPLETE ENTRY"],
  ]);
  expect(entries).toEqual([]);
});

test("the real list file parses with no problems", () => {
  expect(isAbsolute(ALLOWLIST_PATH)).toBe(true);
  expect(loadScanAllowlist().problems).toEqual([]);
});

test("loadScanAllowlist throws for a missing file", () => {
  expect(() => loadScanAllowlist(join(makeTempDir("scan-allowlist"), "absent.toml"))).toThrow();
});

test("fixtureSpan spans a multi-line constant from its declaration to the closing line at column 0", () => {
  expect(fixtureSpan(FIXTURE_FILE, "SPECIMENS")).toEqual({ first: 2, last: 4 });
});

test("fixtureSpan spans a one-line constant and accepts CRLF", () => {
  expect(fixtureSpan("const A = 1;\nconst B = 2;\n", "B")).toEqual({ first: 2, last: 2 });
  expect(fixtureSpan("const S = [\r\n  1,\r\n];\r\n", "S")).toEqual({ first: 1, last: 3 });
});

test("fixtureSpan matches the whole name, at column 0 only", () => {
  expect(fixtureSpan("const SPEC_MORE = [\n];\n", "SPEC")).toBeNull();
  expect(fixtureSpan("  const SPEC = [\n];\n", "SPEC")).toBeNull();
});

test("fixtureSpan ignores indented and unterminated inner closers and returns null when the end is missing", () => {
  expect(fixtureSpan('const S = [\n  ["a"],\n  { b: 1 },\n  x();\n];\nconst T = 1;\n', "S")).toEqual({ first: 1, last: 5 });
  expect(fixtureSpan("const S = [\n  1,\n", "S")).toBeNull();
});

test("a text entry covers hits with that exact text in that file and nothing else", () => {
  const r = run([hit("scripts/b.mjs", "alpha"), hit("scripts/b.mjs", "beta"), hit("src/a.rs", "alpha")], [textEntry]);
  expect(r.covered).toBe(1);
  expect(r.unlisted.map((h) => [h.path, h.match])).toEqual([["scripts/b.mjs", "beta"], ["src/a.rs", "alpha"]]);
  expect(r.stale).toEqual([]);
});

test("a text entry is case-sensitive", () => {
  expect(run([hit("scripts/b.mjs", "Alpha")], [textEntry]).unlisted).toHaveLength(1);
});

test("an entry that covers no hit is stale, whatever its form", () => {
  expect(run([], [textEntry]).stale).toHaveLength(1);
  expect(run([hit("scripts/check-comment-refs.mjs", "alpha", 9)], [fixtureEntry]).stale).toHaveLength(1);
  expect(run([], [fileEntry]).stale).toHaveLength(1);
});

test("an entry for an untracked file is stale and its file is never read", () => {
  const entry = { ...fixtureEntry, file: "scripts/gone.mjs" };
  const r = run([], [entry], { readText: () => { throw new Error("must not read"); } });
  expect(r.stale).toEqual([entry]);
});

test("a fixture entry covers only hits whose line is inside the constant", () => {
  const r = run([hit("scripts/check-comment-refs.mjs", "alpha", 3), hit("scripts/check-comment-refs.mjs", "alpha", 5)], [fixtureEntry]);
  expect(r.covered).toBe(1);
  expect(r.unlisted.map((h) => h.line)).toEqual([5]);
});

test("a file entry covers every hit in the test file, a file-name hit included", () => {
  const r = run([hit("scripts/a.test.mjs", "alpha", 7), hit("scripts/a.test.mjs", "beta", 0), hit("scripts/b.mjs", "alpha")], [fileEntry]);
  expect(r.covered).toBe(2);
  expect(r.unlisted).toHaveLength(1);
});

test("a blanket entry whose reason does not name a specimen set for a tracked checker or hook covers nothing", () => {
  for (const reason of ["fixtures", "specimen set for scripts/missing.mjs: x", "specimen set for docs/x.mjs: x"]) {
    const r = run([hit("scripts/a.test.mjs", "alpha")], [{ ...fileEntry, reason }]);
    expect(r.badBlanket).toHaveLength(1);
    expect(r.covered).toBe(0);
    expect(r.unlisted).toHaveLength(1);
  }
});

test("a file entry on a file that is not a test file is invalid, and a fixture entry on a non-mjs file is invalid", () => {
  expect(run([hit("scripts/b.mjs", "alpha")], [{ ...fileEntry, file: "scripts/b.mjs" }]).badBlanket).toHaveLength(1);
  expect(run([hit("src/a.rs", "alpha", 3)], [{ ...fixtureEntry, file: "src/a.rs" }]).badBlanket).toHaveLength(1);
});

test("a fixture whose constant is missing is reported as unresolved and covers nothing", () => {
  const r = run([hit("scripts/check-comment-refs.mjs", "alpha", 3)], [{ ...fixtureEntry, fixture: "MISSING" }]);
  expect(r.unresolved).toHaveLength(1);
  expect(r.covered).toBe(0);
});
