// SPDX-License-Identifier: GPL-3.0-only
// Fails when temporary instrumentation or commented-out code is tracked under src/ or tools/.
//
// Debug code never reaches a release build: a raw print or an unconditional debugger statement
// ships to every user. Diagnostics that must persist go through a leveled facility (Rust
// `tracing`, `debug_assert!`, `#[cfg(debug_assertions)]`; client logging through the project
// logger), all of which this scan leaves alone.
//
// Scope is src/ and tools/, the code that runs in the program and in the pages that ship beside
// it: the scripts under scripts/ are command-line tools whose console output is their product.
// Test files may print, since test output is not shipped; `dbg!`, `console.log`
// and `debugger` are flagged everywhere in scope because they are never intentional output.
//
// Commented-out code is detected by shape (a plain `//` comment that parses as a statement or a
// call), using the same lexical comment definition as the other source gates. No line is exempt.
//
// LIMIT: shape matching cannot recognise every commented-out statement; a clean run is not proof
// that none remain.

import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";
import { runGit } from "./lib/run-git.mjs";
import { RUST_TEST_PATH, norm, under } from "./lib/gate-corpus.mjs";
import { splitLine } from "./lib/comment-span.mjs";
import { requireScanned, resultLine, rulesetId, runSelfTest } from "./lib/checker-harness.mjs";

const CHECKER = "lint:debug-code";
const SCRIPT_EXT = /\.(ts|js|mjs|svelte)$/;

/** The directories this scan covers. */
export const SCAN_ROOTS = ["src", "tools"];

/** Whether `path` is a file this scan reads: Rust or script source under a scan root. */
export function isScanned(path) {
  const p = norm(path);
  return SCAN_ROOTS.some((root) => under(p, root)) && (p.endsWith(".rs") || SCRIPT_EXT.test(p));
}
const CALL_SHAPE = /^[\w.:]+\(.*\);?$/;
const STATEMENT_SHAPE = /^(?:let|const|var|fn|pub|use|if|for|while|match|return|impl|struct|enum)\b.*[;{}]$/;

/** Instrumentation and commented-out-code findings for one file's text. */
export function scanDebugCode(path, text) {
  const findings = [];
  const isRust = path.endsWith(".rs");
  const isScript = SCRIPT_EXT.test(path);
  let state = { inBlock: false, inHtml: false };
  text
    .replace(/\r/g, "")
    .split("\n")
    .forEach((raw, i) => {
      const r = splitLine(raw, state);
      state = r.state;
      const add = (kind) => findings.push({ line: i + 1, kind });
      if (isRust) {
        if (/\bdbg!\s*[([{]/.test(r.code)) add("dbg! instrumentation");
        if (!RUST_TEST_PATH.test(path) && /\b(?:e?print(?:ln)?)!\s*[([{]/.test(r.code)) add("print macro outside tests");
      }
      if (isScript) {
        if (/\bconsole\.(?:log|debug|info|trace)\s*\(/.test(r.code)) add("console logging");
        if (/(^|[;{}\s])debugger\s*;?\s*$/.test(r.code)) add("debugger statement");
      }
      const lead = raw.trimStart();
      const plain = r.code.trim() === "" && lead.startsWith("//") && !/^\/\/[/!]/.test(lead);
      if (plain) {
        const body = r.comment.trim();
        if (STATEMENT_SHAPE.test(body) || CALL_SHAPE.test(body)) add("commented-out code");
      }
    });
  return { findings };
}

/** @type {import("./lib/checker-harness.mjs").Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: "dbg! in Rust", input: { path: "src/a.rs", text: "dbg!(x);" }, finding: true },
  { label: "console logging in a script", input: { path: "src/c.ts", text: "console.log(x);" }, finding: true },
  { label: "commented-out statement", input: { path: "src/a.rs", text: "// let x = compute();" }, finding: true },
  { label: "leveled diagnostic", input: { path: "src/a.rs", text: 'tracing::debug!(?x, "m");' }, finding: false },
  { label: "print macro in a test file", input: { path: "src/a/tests.rs", text: 'println!("a");' }, finding: false },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = ({ path, text }) => scanDebugCode(path, text).findings.length > 0;

/** Identity of the rules this checker applies. */
export function rulesetOf() {
  return rulesetId(scanDebugCode, isScanned, SCAN_ROOTS, RUST_TEST_PATH, SCRIPT_EXT, CALL_SHAPE, STATEMENT_SHAPE);
}

const execFile = (cmd, args, opts) => execFileSync(cmd, args, { ...opts, maxBuffer: 64 * 1024 * 1024 });

function main() {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  const listed = runGit(["ls-files", "-z", "--", ...SCAN_ROOTS], "the tracked source list", { execFile });
  if (!listed.ok) {
    console.error(listed.message);
    process.exit(2);
  }
  const files = listed.stdout
    .split("\0")
    .filter(Boolean)
    .filter(isScanned)
    .map(norm);
  requireScanned(CHECKER, files.length);
  let errors = 0;
  for (const file of files) {
    const r = scanDebugCode(file, readFileSync(file, "utf8"));
    for (const f of r.findings) {
      errors++;
      console.error(`${file}:${f.line}: ${f.kind}`);
    }
  }
  console.log(resultLine(CHECKER, { ruleset: rulesetOf(), scanned: files.length, detail: `${errors} error(s)` }));
  process.exit(errors === 0 ? 0 : 1);
}

if (isDirectEntry(import.meta.url)) main();
