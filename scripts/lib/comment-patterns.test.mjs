// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { existsSync } from "node:fs";
import { dirname, isAbsolute, join } from "node:path";
import {
  PATTERN_PATH,
  parsePatternFile,
  loadPatterns,
  separatorFlexible,
  separatorOnlyClass,
  bannedMatchesIn,
  assertNoGlobalPatterns,
} from "./comment-patterns.mjs";
import { makeTempDir } from "./temp-dir.mjs";

test("parsePatternFile skips blank and comment lines and reads LABEL => REGEX", () => {
  const e = parsePatternFile("# note\n\nmarker word => \\bfoo\\b\n", "p.txt");
  expect(e).toHaveLength(1);
  expect(e[0]).toMatchObject({ name: "marker word", identifier: false, caseSensitive: false, line: 3 });
  expect(e[0].re.flags).toBe("i");
});

test("label suffixes set the identifier and case-sensitive flags in either order", () => {
  const e = parsePatternFile("a (identifier) (case-sensitive) => x\nb (case-sensitive) (identifier) => y\n", "p.txt");
  expect(e.map((x) => [x.name, x.identifier, x.caseSensitive, x.re.flags])).toEqual([
    ["a", true, true, ""],
    ["b", true, true, ""],
  ]);
});

test("a CRLF file parses like an LF file", () => {
  expect(parsePatternFile("a => x\r\nb => y\r\n", "p.txt").map((x) => x.name)).toEqual(["a", "b"]);
});

test("a line without a separator, with an empty expression or with an invalid expression throws with its line", () => {
  expect(() => parsePatternFile("ok => x\nno separator here\n", "p.txt")).toThrow(/^p\.txt:2:/);
  expect(() => parsePatternFile("a =>   \n", "p.txt")).toThrow(/^p\.txt:1:/);
  expect(() => parsePatternFile("a => (unclosed\n", "p.txt")).toThrow(/^p\.txt:1:/);
});

test("PATTERN_PATH is absolute, independent of the working directory, and named for the repository scan", () => {
  expect(isAbsolute(PATTERN_PATH)).toBe(true);
  expect(PATTERN_PATH.endsWith(join(".claude", "comment-scan-patterns.txt"))).toBe(true);
});

test("no pattern file under the user-level guard's name exists in the project", () => {
  expect(existsSync(join(dirname(PATTERN_PATH), "comment-meta-patterns.txt"))).toBe(false);
});

test("loadPatterns throws for a missing file", () => {
  expect(() => loadPatterns(join(makeTempDir("patterns"), "absent.txt"))).toThrow();
});

test("the real pattern file loads, holds no global-flag entry and has distinct labels", () => {
  const e = loadPatterns();
  expect(e.length).toBeGreaterThanOrEqual(22);
  expect(() => assertNoGlobalPatterns({ file: e })).not.toThrow();
  expect(new Set(e.map((x) => `${x.name}|${x.identifier}`)).size).toBe(e.length);
});

// A `-` inside a character class is a RANGE, and widening it corrupts the pattern outright.
test("separatorFlexible widens a word separator and leaves a character-class range alone", () => {
  expect(separatorFlexible(/\bmarker-word[a-z]-x/).source).toBe("\\bmarker[-_\\s]word[a-z]-x");
});

test("separatorFlexible returns null for a pattern with no widenable separator", () => {
  expect(separatorFlexible(/\b[DITW]\d+\b/)).toBe(null);
});

test("separatorFlexible widens a separator-only class and leaves every other class alone", () => {
  expect(String(separatorFlexible(/\bfix[- ]round/))).toBe(String(/\bfix[-_\s]round/));
  expect(String(separatorFlexible(/\b[Ss]weeps?[ -]\d+/))).toBe(String(/\b[Ss]weeps?[-_\s]\d+/));
  expect(separatorFlexible(/\bB[0-3]\b/)).toBeNull();
  expect(separatorFlexible(/docs\/[\w./-]+\.md/)).toBeNull();
});

// `[ -_]` is a RANGE spanning every character from space to underscore, not two separators.
test("separatorOnlyClass accepts only members that are separators, and never a range", () => {
  expect(separatorOnlyClass(" -")).toBe(true);
  expect(separatorOnlyClass("- ")).toBe(true);
  expect(separatorOnlyClass("\\s-")).toBe(true);
  expect(separatorOnlyClass("_")).toBe(true);
  expect(separatorOnlyClass(" -_")).toBe(false);
  expect(separatorOnlyClass("a-z")).toBe(false);
  expect(separatorOnlyClass("^ -")).toBe(false);
  expect(separatorOnlyClass("")).toBe(false);
});

test("separatorOnlyClass accepts a separator written as an escape", () => {
  expect(separatorOnlyClass("\\-")).toBe(true);
  expect(separatorOnlyClass("\\_")).toBe(true);
  expect(separatorOnlyClass("\\ ")).toBe(true);
  expect(separatorOnlyClass("\\t")).toBe(true);
  expect(separatorOnlyClass("\\-\\_\\t")).toBe(true);
  expect(separatorOnlyClass("\\-_")).toBe(true);
  expect(separatorOnlyClass("\\w")).toBe(false);
  expect(separatorOnlyClass("\\d")).toBe(false);
  expect(separatorOnlyClass("\\")).toBe(false);
});

test("separatorOnlyClass rejects a numeric-escape separator and accepts a literal one", () => {
  expect(separatorOnlyClass("\\x20")).toBe(false);
  expect(separatorOnlyClass("\\u0020")).toBe(false);
  expect(separatorOnlyClass(" ")).toBe(true);
});

// Widening inside a NEGATIVE lookaround widens an EXCLUSION: the pattern then matches strictly
// less and the gate reports strictly cleaner, the direction nothing in the output distinguishes
// from a clean corpus.
test("separatorFlexible widens nothing inside a negative lookaround, at any depth", () => {
  expect(separatorFlexible(/(?<!\bRFC[\s-]?\d{1,5})§\s*\d/)).toBeNull();
  expect(separatorFlexible(/(?!fix[- ]round)/)).toBeNull();
  expect(separatorFlexible(/(?!a(?:fix[- ]round))/)).toBeNull();
  expect(String(separatorFlexible(/(?=fix[- ]round)/))).toBe(String(/(?=fix[-_\s]round)/));
  expect(String(separatorFlexible(/(?<n>fix[- ]round)/))).toBe(String(/(?<n>fix[-_\s]round)/));
  expect(String(separatorFlexible(/(?!x[- ]y)fix[- ]round/))).toBe(String(/(?!x[- ]y)fix[-_\s]round/));
});

test("a one-member separator class widens to the full separator class", () => {
  expect(String(separatorFlexible(/\bfinding[ ]\d+/))).toBe(String(/\bfinding[-_\s]\d+/));
  expect(String(separatorFlexible(/\bpre[-]fix\b/))).toBe(String(/\bpre[-_\s]fix\b/));
  expect(String(separatorFlexible(/\bTask[\s]+\d/))).toBe(String(/\bTask[-_\s]+\d/));
});

// One marker matched by both the direct and the widened spelling at one offset is ONE violation.
test("both spellings matching at one offset report a single violation", () => {
  const matches = bannedMatchesIn(/\bwidget[ ]part/i, "a widget part here");
  expect(matches).toEqual([{ index: 2, text: "widget part" }]);
});

// A global ban pattern carries `lastIndex` state between subjects, so it would silently skip real
// hits. The refusal happens at construction, where it names the entry.
test("a ban entry carrying the global flag is refused at construction", () => {
  expect(() => assertNoGlobalPatterns({ code: [{ name: "fabricated", re: /x/g }] })).toThrow(
    /fabricated.*global flag/s,
  );
});
