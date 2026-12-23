// SPDX-License-Identifier: GPL-3.0-only
// Fails when a public Rust item is named like a test helper outside a test-only build.
//
// A test seam that ships is public surface nobody designed: callers outside the tests can reach it,
// and it has to be kept working. An item that exists for tests is compiled only for tests, so a
// public item whose name says it is a test helper is either misnamed or missing its `#[cfg(test)]`.
//
// Only code spans are read; comments come off through comment-span.mjs and string and character
// literals are emptied before matching. An item is test-only when `#[cfg(test)]` covers it: the
// attribute applies to the next item, and when that item opens a brace block the whole block is
// test-only. Any other `cfg` condition can hold in a shipping build and is not test-only.
//
// Bound: no string state crosses a line, so a brace inside a multi-line or raw string literal is
// counted. Bound: an attribute is read on one line; a `cfg(test)` attribute split across lines is
// not recognised, and its item is reported. Bound: an inner `#![cfg(test)]` is not read, so a file
// it covers is reported unless its path is a test path. Each bound errs toward a finding.

import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";
import { RUST_TEST_PATH, isRustSource, isRustTestPath, norm } from "./lib/gate-corpus.mjs";
import { splitLine } from "./lib/comment-span.mjs";
import { runGit } from "./lib/run-git.mjs";
import { resultLine, rulesetId, runSelfTest } from "./lib/checker-harness.mjs";

const CHECKER = "lint:test-seams";

/** A name that says the item exists for tests. */
export const TEST_SEAM_NAME = /^test_|_for_tests?$|_for_testing$/;

// A `pub` item of any visibility form and its name: an item keyword after optional modifiers, or a
// struct field (`pub name:`, never a path's `::`).
const PUBLIC_ITEM =
  /\bpub(?:\s*\([^)]*\))?\s+(?:(?:(?:default|async|const|unsafe|extern(?:\s*"")?)\s+)*(?:fn|const|static|struct|enum|trait|type|mod|union)\s+(?:mut\s+)?([A-Za-z_]\w*)|([A-Za-z_]\w*)\s*:(?!:))/g;
const LITERAL = /"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)'/g;
const CFG_TEST = /#\[\s*cfg\s*\(\s*test\s*\)\s*\]/;
const ATTRIBUTE = /#!?\[[^\]]*\]/g;

/**
 * Reads the part of a `#[cfg(test)]` item on one line.
 * @param {string} code - one line's code with attributes and literals removed.
 * @param {number} nesting - round and square brackets still open from the item's earlier lines.
 * @returns {{done: boolean, nesting: number, blockDepth: number}} `done` when the item ends on this
 * line; `blockDepth` is the number of brace blocks the item leaves open at the line's end.
 */
function readCoveredItem(code, nesting) {
  for (let i = 0; i < code.length; i++) {
    const ch = code[i];
    if (ch === "(" || ch === "[") nesting++;
    else if (ch === ")" || ch === "]") nesting--;
    else if (ch === ";" && nesting === 0) return { done: true, nesting: 0, blockDepth: 0 };
    else if (ch === "{") {
      let depth = 0;
      for (const c of code.slice(i)) depth += c === "{" ? 1 : c === "}" ? -1 : 0;
      return { done: depth <= 0, nesting: 0, blockDepth: Math.max(depth, 0) };
    }
  }
  const endsField = nesting === 0 && code.trimEnd().endsWith(",");
  return { done: endsField, nesting, blockDepth: 0 };
}

/**
 * Every public item named like a test helper that a shipping build compiles.
 * @param {string} path - the file's repository-relative path, any separator.
 * @param {string} text - the Rust source text; CRLF is accepted.
 * @returns {Array<{line: number, name: string}>} one record per item, `line` 1-based; empty for a
 * file on a test path.
 *
 * @example scanTestSeams("src/a/lib.rs", "pub fn test_x() {}\n") // [{ line: 1, name: "test_x" }]
 */
export function scanTestSeams(path, text) {
  if (isRustTestPath(path)) return [];
  const found = [];
  let state = { inBlock: false, inHtml: false };
  // `covered` is set from a `#[cfg(test)]` attribute until its item ends; `blockDepth` counts the
  // brace blocks of a covered item that are still open.
  let covered = false;
  let nesting = 0;
  let blockDepth = 0;
  text.split("\n").forEach((raw, i) => {
    const split = splitLine(raw.replace(/\r$/, ""), state);
    state = split.state;
    const bare = split.code.replace(LITERAL, '""');
    if (blockDepth > 0) {
      for (const c of bare) blockDepth += c === "{" ? 1 : c === "}" ? -1 : 0;
      if (blockDepth <= 0) {
        blockDepth = 0;
        covered = false;
      }
      return;
    }
    if (CFG_TEST.test(bare)) covered = true;
    const code = bare.replace(ATTRIBUTE, "");
    if (code.trim() === "") return;
    if (covered) {
      const item = readCoveredItem(code, nesting);
      nesting = item.nesting;
      blockDepth = item.blockDepth;
      if (item.done) covered = false;
      return;
    }
    for (const m of code.matchAll(PUBLIC_ITEM)) {
      const name = m[1] ?? m[2];
      if (TEST_SEAM_NAME.test(name)) found.push({ line: i + 1, name });
    }
  });
  return found;
}

/** @type {import("./lib/checker-harness.mjs").Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: "public function with a test prefix", input: "pub fn test_x() {}", finding: true },
  { label: "public function with a for_test suffix", input: "pub fn x_for_test() {}", finding: true },
  { label: "public function under cfg(test)", input: "#[cfg(test)]\npub fn test_x() {}", finding: false },
  { label: "private function with a test prefix", input: "fn test_x() {}", finding: false },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = (text) => scanTestSeams("src/specimen/lib.rs", text).length > 0;

/** Identity of the rules this checker applies. */
export function rulesetOf() {
  return rulesetId(scanTestSeams, readCoveredItem, TEST_SEAM_NAME, RUST_TEST_PATH, PUBLIC_ITEM, LITERAL, CFG_TEST, ATTRIBUTE, splitLine);
}

/** Lists the tracked Rust sources through `runGit`, with a buffer sized for a repo-wide list. */
function listTrackedFiles() {
  const execFile = (cmd, args, opts) => execFileSync(cmd, args, { ...opts, maxBuffer: 64 * 1024 * 1024 });
  return runGit(["ls-files", "-z", "--", "src"], "the tracked source file list", { execFile });
}

/**
 * Runs the gate over the files `listFiles` reports and returns the process exit code.
 * @param {{listFiles: () => {ok: boolean, stdout?: string, message?: string}, readFile: (path: string) => string, log: (m: string) => void, error: (m: string) => void}} io -
 * injected effects: `listFiles` returns a `runGit`-shaped result, `readFile` reads a path,
 * `log`/`error` receive output lines.
 * @returns {number} 0 when clean, 1 on a finding, 2 when the run proves nothing: the file list
 * cannot be read, no Rust file is listed, or a listed file cannot be read.
 */
export function runGate({ listFiles, readFile, log, error }) {
  const listed = listFiles();
  if (!listed.ok) {
    error(`${CHECKER}: ${listed.message}`);
    return 2;
  }
  const files = listed.stdout.split("\0").filter((f) => f && isRustSource(f));
  if (files.length === 0) {
    error(`${CHECKER}: scanned no files; a run that reads nothing proves nothing`);
    return 2;
  }
  let errors = 0;
  for (const path of files) {
    let text;
    try {
      text = readFile(path);
    } catch (e) {
      error(`${CHECKER}: cannot read tracked file ${norm(path)}: ${e.message}`);
      return 2;
    }
    for (const f of scanTestSeams(path, text)) {
      errors++;
      error(
        `TEST SEAM IN A SHIPPING BUILD: ${norm(path)}:${f.line}: public item \`${f.name}\` is named like a test helper. Put it behind \`#[cfg(test)]\`, or rename it if shipping code calls it.`,
      );
    }
  }
  log(resultLine(CHECKER, { ruleset: rulesetOf(), scanned: files.length, detail: `${errors} error(s)` }));
  return errors === 0 ? 0 : 1;
}

if (isDirectEntry(import.meta.url)) {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  process.exit(runGate({ listFiles: listTrackedFiles, readFile: (p) => readFileSync(p, "utf8"), log: console.log, error: console.error }));
}
