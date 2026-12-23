// SPDX-License-Identifier: GPL-3.0-only
// Fails when an authored source file does not start with the project's licence identifier line.
//
// The first line of a file is where a reader, and a licence scanner, looks for its terms. A file
// without the line carries no statement of its licence once it is copied out of the repository.
//
// The corpus is the authored source: tracked files with a covered extension under the source roots
// or at the repository root, minus generated output. A file with another extension (a font, an
// image, a document) is outside the corpus and is never read. A third-party file inside the corpus
// is exempt only through a row of the provenance list, and must then carry its own original
// header: the exemption is for someone else's terms, not for a missing statement.

import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { extname } from "node:path";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";
import { COVERED_EXTS, GENERATED_ROOT, ROOTS, norm, selectFiles } from "./lib/gate-corpus.mjs";
import { runGit } from "./lib/run-git.mjs";
import { resultLine, rulesetId, runSelfTest } from "./lib/checker-harness.mjs";

const CHECKER = "lint:license-headers";

/** The first line of an authored source file whose language has line comments. */
export const SPDX_LINE = "// SPDX-License-Identifier: AGPL-3.0-only";

/** The first line for a language without line comments, by file extension. */
export const HEADER_FORMS = {
  ".css": "/* SPDX-License-Identifier: AGPL-3.0-only */",
  ".svelte": "<!-- SPDX-License-Identifier: AGPL-3.0-only -->",
  ".html": "<!-- SPDX-License-Identifier: AGPL-3.0-only -->",
};

/** The list of third-party code and bundled assets. */
export const PROVENANCE_FILE = "docs/PROVENANCE.md";

// How far into a third-party file its own copyright or licence statement may start.
const ORIGINAL_HEADER_LINES = 30;
const ORIGINAL_HEADER = /Copyright|SPDX-License-Identifier/;

/**
 * The licence line a file must start with.
 * @param {string} path - the file's path.
 * @returns {string} the form for the file's extension; the line-comment form by default.
 *
 * @example expectedHeader("src/ui/a.css") // "/* SPDX-License-Identifier: AGPL-3.0-only *\/"
 */
export function expectedHeader(path) {
  return HEADER_FORMS[extname(path)] ?? SPDX_LINE;
}

/**
 * Whether a file's first line is exactly its licence line.
 * @param {string} path - the file's path, which decides the expected form.
 * @param {string} text - the file's text; a leading byte order mark and either line ending are
 * accepted.
 * @returns {boolean} whether the first line matches.
 */
export function hasLicenseHeader(path, text) {
  const body = text.startsWith("﻿") ? text.slice(1) : text;
  const firstLine = body.split("\n", 1)[0].replace(/\r$/, "");
  return firstLine === expectedHeader(path);
}

/**
 * The file paths a provenance list names.
 * @param {string} text - the provenance document.
 * @returns {string[]} the backticked path in the first cell of every table row below the header row.
 */
export function parseProvenance(text) {
  const paths = [];
  let inRows = false;
  for (const raw of text.split("\n")) {
    const line = raw.replace(/\r$/, "").trim();
    if (!line.startsWith("|")) {
      inRows = false;
      continue;
    }
    if (/^\|\s*:?-+/.test(line)) {
      inRows = true;
      continue;
    }
    const m = inRows ? line.match(/^\|\s*`([^`]+)`\s*\|/) : null;
    if (m) paths.push(norm(m[1]));
  }
  return paths;
}

/**
 * Applies the header rules to the corpus.
 * @param {{files: Array<{path: string, text: string}>, ported: string[], tracked: string[]}} input -
 * `files` is the corpus with text, `ported` the provenance paths, `tracked` every tracked path.
 * @returns {Array<{kind: "MISSING HEADER" | "PORTED FILE HAS NO ORIGINAL HEADER" | "STALE PROVENANCE ENTRY", path: string}>}
 * one record per problem; a listed file outside the corpus is never checked.
 */
export function evaluateHeaders({ files, ported, tracked }) {
  const problems = [];
  const trackedSet = new Set(tracked.map(norm));
  const corpus = new Map(files.map((f) => [norm(f.path), f.text]));
  const listed = new Set(ported.map(norm));
  for (const path of listed) {
    if (!trackedSet.has(path)) {
      problems.push({ kind: "STALE PROVENANCE ENTRY", path });
      continue;
    }
    const text = corpus.get(path);
    if (text === undefined) continue;
    const head = text.split("\n").slice(0, ORIGINAL_HEADER_LINES).join("\n");
    if (!ORIGINAL_HEADER.test(head)) problems.push({ kind: "PORTED FILE HAS NO ORIGINAL HEADER", path });
  }
  for (const [path, text] of corpus) {
    if (!listed.has(path) && !hasLicenseHeader(path, text)) problems.push({ kind: "MISSING HEADER", path });
  }
  return problems;
}

const ADVICE = {
  "MISSING HEADER": "make the licence line the file's first line",
  "PORTED FILE HAS NO ORIGINAL HEADER": "restore the original copyright or licence header within the first lines of the file",
  "STALE PROVENANCE ENTRY": "the file is not tracked; delete the row or correct its path",
};

/** @type {import("./lib/checker-harness.mjs").Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: "no header", input: { path: "src/a.rs", text: "const a = 1;\n" }, finding: true },
  { label: "header on the second line", input: { path: "src/a.rs", text: "const a = 1;\n// SPDX-License-Identifier: AGPL-3.0-only\n" }, finding: true },
  { label: "a different licence", input: { path: "src/a.rs", text: "// SPDX-License-Identifier: GPL-3.0-or-later\n" }, finding: true },
  { label: "line-comment form in a stylesheet", input: { path: "src/ui/a.css", text: "// SPDX-License-Identifier: AGPL-3.0-only\n" }, finding: true },
  { label: "line-comment form in a page", input: { path: "tools/a/index.html", text: "// SPDX-License-Identifier: AGPL-3.0-only\n" }, finding: true },
  { label: "exact line", input: { path: "src/a.rs", text: "// SPDX-License-Identifier: AGPL-3.0-only\nconst a = 1;\n" }, finding: false },
  { label: "exact line with CRLF", input: { path: "src/a.rs", text: "// SPDX-License-Identifier: AGPL-3.0-only\r\nconst a = 1;\r\n" }, finding: false },
  { label: "block-comment form in a stylesheet", input: { path: "src/ui/a.css", text: "/* SPDX-License-Identifier: AGPL-3.0-only */\n" }, finding: false },
  { label: "HTML-comment form in a page", input: { path: "tools/a/index.html", text: "<!-- SPDX-License-Identifier: AGPL-3.0-only -->\n<!doctype html>\n" }, finding: false },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = ({ path, text }) => !hasLicenseHeader(path, text);

/** Identity of the rules this checker applies. */
export function rulesetOf() {
  return rulesetId(
    hasLicenseHeader,
    expectedHeader,
    parseProvenance,
    evaluateHeaders,
    SPDX_LINE,
    HEADER_FORMS,
    PROVENANCE_FILE,
    ORIGINAL_HEADER,
    ORIGINAL_HEADER_LINES,
    ROOTS,
    [...COVERED_EXTS].sort(),
    GENERATED_ROOT,
  );
}

/** Lists every tracked path through `runGit`, with a buffer sized for a repo-wide list. */
function listTrackedFiles() {
  const execFile = (cmd, args, opts) => execFileSync(cmd, args, { ...opts, maxBuffer: 64 * 1024 * 1024 });
  return runGit(["ls-files", "-z"], "the tracked file list", { execFile });
}

/**
 * Runs the gate over the files `listFiles` reports and returns the process exit code.
 * @param {{listFiles: () => {ok: boolean, stdout?: string, message?: string}, readFile: (path: string) => string, log: (m: string) => void, error: (m: string) => void}} io -
 * injected effects: `listFiles` returns a `runGit`-shaped result, `readFile` reads a path,
 * `log`/`error` receive output lines. Only corpus files and the provenance list are read.
 * @returns {number} 0 when clean, 1 on a finding, 2 when the run proves nothing: the file list or
 * the provenance list cannot be read, no corpus file is listed, or a corpus file cannot be read.
 */
export function runGate({ listFiles, readFile, log, error }) {
  const listed = listFiles();
  if (!listed.ok) {
    error(`${CHECKER}: ${listed.message}`);
    return 2;
  }
  const tracked = listed.stdout.split("\0").filter((p) => p.length > 0).map(norm);
  const { codeFiles } = selectFiles(tracked);
  if (codeFiles.length === 0) {
    error(`${CHECKER}: scanned no files; a run that reads nothing proves nothing`);
    return 2;
  }
  let ported;
  try {
    ported = parseProvenance(readFile(PROVENANCE_FILE));
  } catch (e) {
    error(`${CHECKER}: cannot read the provenance list ${PROVENANCE_FILE}: ${e.message}`);
    return 2;
  }
  const files = [];
  for (const path of codeFiles) {
    try {
      files.push({ path, text: readFile(path) });
    } catch (e) {
      error(`${CHECKER}: cannot read tracked file ${path}: ${e.message}`);
      return 2;
    }
  }
  const problems = evaluateHeaders({ files, ported, tracked });
  for (const p of problems) error(`${p.path}: ${p.kind} (${ADVICE[p.kind]})`);
  log(resultLine(CHECKER, { ruleset: rulesetOf(), scanned: files.length, detail: `${problems.length} error(s)` }));
  return problems.length === 0 ? 0 : 1;
}

if (isDirectEntry(import.meta.url)) {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  process.exit(runGate({ listFiles: listTrackedFiles, readFile: (p) => readFileSync(p, "utf8"), log: console.log, error: console.error }));
}
