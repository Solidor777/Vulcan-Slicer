// SPDX-License-Identifier: GPL-3.0-only
// The tracked exemption list of the comment scan: its reader and the rules that decide which hits
// an entry covers.
//
// An entry is keyed by file plus an exact matched text, a named constant, or a whole test file,
// never by line number: a positional key rots on the next edit and nothing fails when it does. An
// entry that covers no hit is stale and fails the scan, so permission cannot accumulate.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parseAllowlistToml } from "./allowlist-toml.mjs";

/** Absolute path of the exemption list, resolved from this module, never from the working directory. */
export const ALLOWLIST_PATH = fileURLToPath(new URL("../../.claude/comment-scan-allowlist.toml", import.meta.url));

/**
 * The reason a blanket entry must give: the checker whose specimens the covered strings are.
 * Capture group 1 is that checker's path, written without backticks.
 */
export const SPECIMEN_REASON = /\bspecimen set for ([A-Za-z0-9_./-]+\.mjs)/;

/** @typedef {{entry: number, file: string, form: "text"|"fixture"|"file", text?: string, fixture?: string, reason: string}} ScanAllowEntry */

const KNOWN_KEYS = new Set(["file", "text", "fixture", "scope", "reason"]);
const FORM_KEYS = ["text", "fixture", "scope"];
const blank = (value) => (value ?? "").trim() === "";

/**
 * Parses the exemption list.
 * @param {string} text - the file's text.
 * @param {string} sourceName - the file's name, prefixed to an error.
 * @returns {{entries: ScanAllowEntry[], problems: Array<{entry: number, kind: "INCOMPLETE ENTRY" | "EMPTY REASON", detail: string}>}}
 * the usable entries, numbered by the 1-based position of their table, and one problem per defect of
 * a table left out of `entries`.
 * @throws {Error} on a line the list format does not allow.
 */
export function parseScanAllowlist(text, sourceName) {
  const entries = [];
  const problems = [];
  parseAllowlistToml(text, sourceName).forEach((table, i) => {
    const entry = i + 1;
    const found = [];
    const unknown = Object.keys(table).filter((k) => !KNOWN_KEYS.has(k));
    if (unknown.length > 0) found.push({ entry, kind: "INCOMPLETE ENTRY", detail: `unknown key ${unknown.join(", ")}` });
    if (blank(table.file)) found.push({ entry, kind: "INCOMPLETE ENTRY", detail: "needs a file" });
    const forms = FORM_KEYS.filter((k) => k in table);
    let form = null;
    if (forms.length !== 1) {
      found.push({ entry, kind: "INCOMPLETE ENTRY", detail: "needs exactly one of text, fixture and scope" });
    } else if (forms[0] === "scope") {
      if (table.scope === "file") form = "file";
      else found.push({ entry, kind: "INCOMPLETE ENTRY", detail: 'scope must be "file"' });
    } else if (table[forms[0]] === "") {
      found.push({ entry, kind: "INCOMPLETE ENTRY", detail: `${forms[0]} is empty` });
    } else {
      form = forms[0];
    }
    if (blank(table.reason)) found.push({ entry, kind: "EMPTY REASON", detail: "the reason is the approval" });
    if (found.length > 0) {
      // One problem per table and kind keeps the report readable when a table has several defects.
      const kinds = new Set();
      for (const p of found) {
        if (kinds.has(p.kind)) continue;
        kinds.add(p.kind);
        problems.push(p);
      }
      return;
    }
    const usable = { entry, file: table.file, form, reason: table.reason };
    if (form === "text") usable.text = table.text;
    if (form === "fixture") usable.fixture = table.fixture;
    entries.push(usable);
  });
  return { entries, problems };
}

/**
 * Reads and parses the exemption list.
 * @param {string} [path] - the file to read; the repository's list by default.
 * @returns {ReturnType<typeof parseScanAllowlist>} the entries and the problems.
 * @throws {Error} when the file is missing, unreadable or malformed.
 */
export function loadScanAllowlist(path = ALLOWLIST_PATH) {
  return parseScanAllowlist(readFileSync(path, "utf8"), path);
}

const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * The lines a top-level constant occupies.
 *
 * The declaration is the first line that opens `const <name>` (optionally exported) at column 0.
 * When that line ends with `;` the constant is that line. Otherwise it ends at the first later line
 * that starts at column 0 with a closing bracket, brace, parenthesis or backtick and ends with `;`.
 * @param {string} text - the file's text; LF or CRLF.
 * @param {string} name - the constant's name.
 * @returns {{first: number, last: number} | null} 1-based inclusive line numbers, or `null` when
 * the declaration or its end is missing.
 */
export function fixtureSpan(text, name) {
  const lines = text.split("\n").map((l) => l.replace(/\r$/, ""));
  const opens = new RegExp(`^(?:export\\s+)?const\\s+${escapeRe(name)}\\b`);
  const first = lines.findIndex((l) => opens.test(l));
  if (first < 0) return null;
  if (lines[first].trimEnd().endsWith(";")) return { first: first + 1, last: first + 1 };
  for (let i = first + 1; i < lines.length; i += 1) {
    if (/^[\]})`]/.test(lines[i]) && lines[i].trimEnd().endsWith(";")) return { first: first + 1, last: i + 1 };
  }
  return null;
}

/**
 * Why a blanket entry (fixture or whole file) is not allowed, or `null` when it is.
 * @param {ScanAllowEntry} entry - a fixture or file entry.
 * @param {Set<string>} trackedPaths - the tracked files.
 * @returns {string | null} the problem.
 */
function blanketProblem(entry, trackedPaths) {
  const m = entry.reason.match(SPECIMEN_REASON);
  if (!m) return "the reason must say `specimen set for <checker path>`";
  const checker = m[1];
  if (!checker.startsWith("scripts/") && !checker.startsWith(".claude/hooks/")) {
    return `the reason names ${checker}, which is not a checker or a hook`;
  }
  if (!trackedPaths.has(checker)) return `the reason names ${checker}, which is not a tracked file`;
  if (entry.form === "file" && !entry.file.endsWith(".test.mjs")) return "a whole-file entry covers a test file only";
  if (entry.form === "fixture" && !entry.file.endsWith(".mjs")) return "a fixture entry covers a script constant only";
  return null;
}

/**
 * Decides which scan hits the exemption list covers and which entries are defective.
 * @param {{hits: Array<{path: string, line: number, kind: string, text: string, match: string}>, entries: ScanAllowEntry[], readText: (path: string) => string, trackedPaths: Set<string>}} input
 * the hits, the usable entries, a reader called only for a tracked fixture entry's file, and the
 * tracked files.
 * @returns {{unlisted: object[], covered: number, stale: ScanAllowEntry[], badBlanket: Array<{entry: number, problem: string}>, unresolved: ScanAllowEntry[]}}
 * hits no valid entry covers, how many hits are covered, entries that cover nothing or name an
 * untracked file, blanket entries that are not allowed, and fixture entries whose constant is
 * missing.
 */
export function evaluateScanAllowances({ hits, entries, readText, trackedPaths }) {
  const coveredHits = new Set();
  const stale = [];
  const badBlanket = [];
  const unresolved = [];
  for (const entry of entries) {
    if (!trackedPaths.has(entry.file)) {
      stale.push(entry);
      continue;
    }
    let covers;
    if (entry.form === "text") {
      covers = (h) => h.match === entry.text;
    } else {
      const problem = blanketProblem(entry, trackedPaths);
      if (problem !== null) {
        badBlanket.push({ entry: entry.entry, problem });
        continue;
      }
      if (entry.form === "file") {
        covers = () => true;
      } else {
        const span = fixtureSpan(readText(entry.file), entry.fixture);
        if (span === null) {
          unresolved.push(entry);
          continue;
        }
        covers = (h) => h.line >= span.first && h.line <= span.last;
      }
    }
    const mine = hits.filter((h) => h.path === entry.file && covers(h));
    if (mine.length === 0) stale.push(entry);
    for (const h of mine) coveredHits.add(h);
  }
  return {
    unlisted: hits.filter((h) => !coveredHits.has(h)),
    covered: coveredHits.size,
    stale,
    badBlanket,
    unresolved,
  };
}
