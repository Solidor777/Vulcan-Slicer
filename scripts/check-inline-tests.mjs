// SPDX-License-Identifier: GPL-3.0-only
// Fails when a Rust test module body is written inline in a production source file.
//
// A `#[cfg(test)] mod x { … }` body is the single largest contributor to oversize files in this
// crate, and it is the one part of a file that can move without changing what the file exports:
// `mod x;` with the body in a sibling file resolves `use super::*` to the same parent, so nothing
// widens and nothing is lost. The declaration form is therefore the only allowed one.
//
// `#[cfg(test)]` on a non-module item (a helper fn, a field, an impl block) is a test-only
// declaration that the extracted tests reach through `super::`; it stays in the production file
// and is not a violation.
//
// Telling code from comment is shared with the other gates through comment-span.mjs so an
// attribute quoted in a doc comment is prose, not a match.

import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";
import { runGit } from "./lib/run-git.mjs";
import { isRustSource, norm } from "./lib/gate-corpus.mjs";
import { splitLine } from "./lib/comment-span.mjs";
import { requireScanned, resultLine, rulesetId, runSelfTest } from "./lib/checker-harness.mjs";

const CHECKER = "lint:inline-tests";
const ATTR = /^\s*#\[cfg\(test\)\]\s*$/;
const ANY_ATTR = /^\s*#\[/;
const MOD_BODY = /^\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{/;

/** Every `#[cfg(test)]` attribute followed (past blanks, comments, other attributes) by a braced `mod`. */
export function scanInlineTests(text) {
  const lines = text.split("\n").map((l) => l.replace(/\r$/, ""));
  const code = [];
  let state = { inBlock: false, inHtml: false };
  for (const line of lines) {
    const r = splitLine(line, state);
    state = r.state;
    code.push(r.code);
  }
  const out = [];
  for (let i = 0; i < code.length; i++) {
    if (!ATTR.test(code[i])) continue;
    let j = i + 1;
    while (j < code.length && (code[j].trim() === "" || ANY_ATTR.test(code[j]))) j++;
    if (j >= code.length) continue;
    const m = code[j].match(MOD_BODY);
    if (m) out.push({ line: j + 1, module: m[1] });
  }
  return out;
}

/** @type {import("./lib/checker-harness.mjs").Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: "braced test module", input: "#[cfg(test)]\nmod t {\n}\n", finding: true },
  { label: "declared test module", input: "#[cfg(test)]\nmod t;\n", finding: false },
  { label: "test-only function", input: "#[cfg(test)]\nfn helper() {}\n", finding: false },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = (text) => scanInlineTests(text).length > 0;

/** Identity of the rules this checker applies. */
export function rulesetOf() {
  return rulesetId(scanInlineTests, ATTR, ANY_ATTR, MOD_BODY);
}

function main() {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  // maxBuffer raised for a repository-sized file list; runGit's default is 1 MiB.
  const execFile = (cmd, args, opts) => execFileSync(cmd, args, { ...opts, maxBuffer: 64 * 1024 * 1024 });
  const listed = runGit(["ls-files", "-z", "--", "src"], "the tracked file list", { execFile });
  if (!listed.ok) {
    console.error(listed.message);
    process.exit(2);
  }
  const files = listed.stdout.split("\0").filter(isRustSource);
  requireScanned(CHECKER, files.length);
  let errors = 0;
  for (const path of files) {
    for (const v of scanInlineTests(readFileSync(path, "utf8"))) {
      errors++;
      console.error(`INLINE TEST MODULE: ${norm(path)}:${v.line}: mod ${v.module} { … } — move the body to a sibling file and declare it as \`#[cfg(test)] mod ${v.module};\``);
    }
  }
  console.log(resultLine(CHECKER, { ruleset: rulesetOf(), scanned: files.length, detail: `${errors} error(s)` }));
  process.exit(errors === 0 ? 0 : 1);
}

if (isDirectEntry(import.meta.url)) main();
