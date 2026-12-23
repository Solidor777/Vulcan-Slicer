// SPDX-License-Identifier: GPL-3.0-only
// Fails when a code comment references an ephemeral, process-assigned thing.
//
// A code comment is durable commentary about the code and only the code. Milestone ids, tracking
// document pointers, dated spec files, sweep names, ticket ids, review-thread narration and
// history narration all name something whose identity a process assigns; when it is renumbered,
// closed or superseded the comment points at nothing, and unlike a stale claim about code no
// reader and no tool can detect it. That undetectability is the whole defect, and this script is
// the missing detector.
//
// Hard gate: every occurrence fails, legacy included. A grandfathered site is indistinguishable
// from a new one to every future reader, so exempting a backlog preserves exactly the defect being
// removed.
//
// This checker is itself in scope (see `ROOTS`) and names no document, rule number or workspace,
// for the reason it enforces: a checker that cites the numbered rule it implements breaks silently
// when that rule is renumbered, while still reporting success. The property is the durable name.

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";
import { runGit } from "./lib/run-git.mjs";
import { splitLine } from "./lib/comment-span.mjs";
// Roots, extensions and the file selection come from the shared corpus module, so this gate and
// the file-size gate always cover the same source population.
import { COVERED_EXTS, GENERATED_ROOT, ROOTS, norm, selectFiles, under } from "./lib/gate-corpus.mjs";
import { DECLARATION_PATTERNS, declaredNames } from "./lib/declared-names.mjs";
import {
  SPECIMEN_REASON,
  evaluateScanAllowances,
  fixtureSpan,
  loadScanAllowlist,
  parseScanAllowlist,
} from "./lib/comment-scan-allowlist.mjs";
import { rulesetId, runSelfTest } from "./lib/checker-harness.mjs";
import {
  SEPARATOR_CHARS,
  SEPARATOR_CLASS,
  WHITESPACE_ESCAPES,
  assertNoGlobalPatterns,
  bannedMatchesIn,
  loadPatterns,
  separatorFlexible,
  separatorOnlyClass,
} from "./lib/comment-patterns.mjs";

/** True when `p` sits inside one of `scopes` (or `scopes` is empty, meaning "everything"). */
export const inScope = (scopes, p) => scopes.length === 0 || scopes.some((s) => under(p, s));

export { selectFiles };

/** Tracked paths from git; the index is the corpus, so untracked scratch and build output never count. */
function trackedPaths() {
  // maxBuffer raised for a repository-sized file list; runGit's default is 1 MiB.
  const execFile = (cmd, args, opts) =>
    execFileSync(cmd, args, { ...opts, maxBuffer: 64 * 1024 * 1024 });
  const r = runGit(["ls-files", "-z"], "the tracked file list", { execFile });
  if (!r.ok) {
    console.error(r.message);
    process.exit(2);
  }
  return r.stdout.split("\0").filter((p) => p.length > 0);
}

/** The gate's scope-filtered file set; the main scan and `--cover` both read this one function. */
export function gateFileSet(scopes = [], paths = trackedPaths()) {
  const { codeFiles, generatedFiles } = selectFiles(paths);
  return {
    scanned: codeFiles.filter((p) => inScope(scopes, p)),
    generatedExcluded: generatedFiles.filter((p) => inScope(scopes, p)).length,
  };
}

// The ban list and its matching rules are shared with the write-time guard through the pattern
// library. A pattern file that cannot be loaded is held as an error and raised by the first scan,
// so importing this module never throws.
let patternLoadError = null;
let loadedPatterns = [];
try {
  loadedPatterns = loadPatterns();
  assertNoGlobalPatterns({ file: loadedPatterns });
} catch (e) {
  patternLoadError = e;
}

/** The loaded entries applied to comment text and string literals. */
export const BANNED = loadedPatterns.filter((entry) => !entry.identifier);
/** The loaded entries applied to declared names and file names. */
export const IDENTIFIER_PATTERNS = loadedPatterns.filter((entry) => entry.identifier);

export { separatorFlexible, separatorOnlyClass, bannedMatchesIn, assertNoGlobalPatterns };

// Every string literal is in scope, whatever its shape: a developer reads an assertion message, a
// label or a key exactly as a comment, and each goes stale the same undetectable way.
const STRING_LITERAL = /"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`(?:[^`\\]|\\.)*`/g;

// The code directly in front of a literal that makes the literal a path the toolchain resolves: a
// module specifier or an include argument. Such a literal is functionally code, so it is not read.
const PATH_LITERAL_CONTEXT = /(?:\bfrom|\bimport|\bimport\(|\brequire\(|\binclude(?:_str|_bytes)?!\()\s*$/;

/**
 * Extracts the text one line contributes, as exactly what `scanContent` checks.
 *
 * `kind` says what the line contributed, which decides whether it may be JOINED to its
 * neighbours: `"comment"` for a line that is nothing but commentary, `"literal"` for a code line
 * whose only prose is a string the program carries, `"trailing"` for a code line carrying
 * commentary beside code. A trailing comment is written against the statement on its own line,
 * not as a continuation of the block above it, so joining the two would splice a block's last
 * word onto the trailing comment's first and manufacture a phrase nobody wrote.
 *
 * `bareCode` is the code span with every string literal emptied, for reading declared names
 * without reading a literal's text twice. With `commentsOnly` no literal joins the subject.
 */
function lineSubject(line, lexState, commentsOnly = false) {
  const split = splitLine(line, lexState);
  const literals = [];
  let bareCode = "";
  let cursor = 0;
  for (const m of split.code.matchAll(STRING_LITERAL)) {
    const before = split.code.slice(0, m.index);
    if (!PATH_LITERAL_CONTEXT.test(before)) literals.push(m[0]);
    bareCode += `${split.code.slice(cursor, m.index)}""`;
    cursor = m.index + m[0].length;
  }
  bareCode += split.code.slice(cursor);
  const subject = [split.comment, ...(commentsOnly ? [] : literals)].join(" ").trim();
  const standalone = split.comment.trim() === "" ? "literal" : "trailing";
  return {
    subject,
    bareCode,
    state: split.state,
    kind: split.code.trim() === "" ? "comment" : standalone,
  };
}

// A comment block is the unit a sentence is written in; a LINE is only where the text happened to
// wrap. A line-scoped subject reads every multi-word ban pattern as clean the moment ordinary
// wrapping puts a line break at one of its spaces, and the two halves are individually innocent.
//
// The GROUP BOUNDARY makes joining safe: a group ends at a blank line, at any line contributing no
// prose, and at any line that is not commentary, so a doc comment is never joined to the
// declaration beneath it. Joining across that boundary manufactures phrases out of a comment's
// last words and a signature's first.
/**
 * Groups a file's lines into the units a sentence is written in, joining each group's per-line
 * subjects with the single space a wrap replaced.
 *
 * Each group carries `lineAt`, mapping any offset in the joined text back to the source line that
 * contributed it, so a hit inside a wrapped phrase still names the line the phrase starts on.
 *
 * `codeLines` lists each line's code span with its string literals emptied, for the identifier
 * pass. With `commentsOnly` the groups hold comment text alone.
 *
 * @param {string} content - one file's raw contents.
 * @param {{commentsOnly?: boolean}} [options] - `commentsOnly` leaves string literals out.
 * @returns {{groups: {text: string, lineAt: (index: number) => {line: number, source: string}}[],
 *   codeLines: {line: number, code: string, source: string}[]}} the joined groups and code spans.
 */
export function subjectGroups(content, { commentsOnly = false } = {}) {
  const groups = [];
  const codeLines = [];
  let parts = [];
  const flush = () => {
    if (parts.length === 0) return;
    let text = "";
    const starts = [];
    for (const part of parts) {
      if (text !== "") text += " ";
      starts.push({ start: text.length, line: part.line, source: part.source });
      text += part.subject;
    }
    const lineAt = (index) => {
      let found = starts[0];
      for (const s of starts) if (s.start <= index) found = s;
      return found;
    };
    groups.push({ text, lineAt });
    parts = [];
  };
  let lexState = { inBlock: false, inHtml: false };
  content.split("\n").forEach((line, i) => {
    const { subject, bareCode, state, kind } = lineSubject(line, lexState, commentsOnly);
    lexState = state;
    if (bareCode.trim() !== "") codeLines.push({ line: i + 1, code: bareCode, source: line.trim() });
    if (subject === "") {
      flush();
      return;
    }
    const part = { line: i + 1, subject, source: line.trim() };
    // A code line's prose (a string literal the program carries, or a comment trailing the
    // statement) is written against that one line, so it stands as its own group.
    if (kind === "literal" || kind === "trailing") {
      flush();
      parts.push(part);
      flush();
      return;
    }
    parts.push(part);
  });
  flush();
  return { groups, codeLines };
}

/** Every identifier-pattern match in one name, as `{kind, match}`. */
function identifierHits(name) {
  const found = [];
  for (const b of IDENTIFIER_PATTERNS)
    for (const m of bannedMatchesIn(b.re, name)) found.push({ kind: b.name, match: m.text });
  return found;
}

/**
 * Checks a file's name against the identifier patterns.
 *
 * Only the base name without its last extension is read: a directory is checked where its own
 * files are listed, and an extension is a format, not a name someone chose.
 * @param {string} path - a repository-relative path, any separator.
 * @returns {Array<{kind: string, match: string}>} one record per match; empty for a clean name.
 */
export function scanFileName(path) {
  if (patternLoadError !== null) throw patternLoadError;
  const base = norm(path).split("/").pop();
  const dot = base.lastIndexOf(".");
  return identifierHits(dot > 0 ? base.slice(0, dot) : base);
}

/**
 * Scans one file's already-read text for banned references, returning its hits (line, kind, the
 * matched text and the trimmed source line). Every line is read; the only exemptions are the
 * entries of the tracked exemption list, applied to these hits by `evaluateScanAllowances`.
 * Pure function of its arguments, so a test exercises it on fabricated text without the filesystem.
 * @param {string} content - one file's raw contents.
 * @param {{commentsOnly?: boolean}} [options] - `commentsOnly` reads comment text alone, leaving
 *   out string literals and declared names.
 * @returns {{hits: Array<{line: number, kind: string, text: string, match: string}>}} the hits in
 *   line order.
 */
export function scanContent(content, { commentsOnly = false } = {}) {
  if (patternLoadError !== null) throw patternLoadError;
  const hits = [];
  // Comment text and string literals are checked against the prose patterns; the names a code
  // line declares are checked against the identifier patterns. A name merely used on a line is
  // not read: it is reported once, where it is declared.
  const { groups, codeLines } = subjectGroups(content, { commentsOnly });
  if (!commentsOnly)
    for (const { line, code, source } of codeLines)
      for (const name of declaredNames(code))
        for (const h of identifierHits(name)) hits.push({ line, kind: h.kind, text: source, match: h.match });
  for (const group of groups) {
    // EVERY violation a group carries is reported: every pattern that matches it and every place
    // each pattern matches. Reporting one leaves a block carrying two violations fixable only one
    // gate run at a time, and the run reporting the second looks like a regression introduced by
    // the fix for the first.
    for (const b of BANNED)
      for (const m of bannedMatchesIn(b.re, group.text)) {
        const at = group.lineAt(m.index);
        hits.push({ line: at.line, kind: b.name, text: at.source, match: m.text });
      }
  }
  hits.sort((a, b) => a.line - b.line);
  return { hits };
}

// A bare count carries no record of the instrument that produced it, so a widened pattern and a
// regressed codebase are the same number going up, and a broken scanner and a clean scope are the
// same zero. Every count this script prints is therefore stamped with a fingerprint of the rules
// that produced it, and a run whose fingerprint differs from the previous run for the same scope
// says so instead of inviting a comparison that is not valid.
//
// Hashed function sources are line-ending-normalized: `Function.prototype.toString` returns the
// literal source text, which differs between an LF checkout and a CRLF checkout of identical
// rules, and every comparison between a CI run and a local run would otherwise be refused.
const stableSource = (fn) => fn.toString().split("\r\n").join("\n");

// Every function whose SOURCE decides what gets counted: a function belongs here when changing it
// alone moves a total without touching any `re`. Held as function VALUES so each name is read off
// the function itself; a hand-written label drifts silently when the function is renamed.
const INSTRUMENT_FUNCTIONS = [
  splitLine,
  lineSubject,
  subjectGroups,
  scanContent,
  scanFileName,
  identifierHits,
  declaredNames,
  bannedMatchesIn,
  separatorFlexible,
  separatorOnlyClass,
  selectFiles,
  under,
];

// One record per hashed component: its group, its name, and how it enters the hash.
// `instrumentComponents` reads the NAMES off this list and `instrumentFingerprint` reads the
// hashed values off the SAME entries, so the reported list and the hash input cannot name
// different sets.
const banList = (name, list) => ({
  group: "patterns",
  name,
  hashed: () => list.map((b) => [b.name, b.re.source, b.re.flags, b.identifier, b.caseSensitive]),
});
const patternSource = (name, re) => ({ group: "patterns", name, hashed: () => re.source });
// A value enters the hash through a thunk because each carries its own normalization: a Set has no
// JSON order of its own, so it is sorted on the way in or the hash moves without the rules moving.
const valueOf = (name, hashed) => ({ group: "values", name, hashed });

const INSTRUMENT_COMPONENTS = [
  ...INSTRUMENT_FUNCTIONS.map((fn) => ({
    group: "functions",
    name: fn.name,
    hashed: () => stableSource(fn),
  })),
  banList("BANNED", BANNED),
  banList("IDENTIFIER_PATTERNS", IDENTIFIER_PATTERNS),
  patternSource("STRING_LITERAL", STRING_LITERAL),
  patternSource("PATH_LITERAL_CONTEXT", PATH_LITERAL_CONTEXT),
  // The declaration forms decide which names the identifier pass reads.
  valueOf("DECLARATION_PATTERNS", () => DECLARATION_PATTERNS.map((re) => re.source)),
  // The separator value sets sit beside the functions that read them: `separatorOnlyClass`'s
  // source is unchanged by adding a character to either set, while every count that turns on
  // which spellings a pattern reaches moves.
  valueOf("SEPARATOR_CLASS", () => SEPARATOR_CLASS),
  valueOf("SEPARATOR_CHARS", () => [...SEPARATOR_CHARS].sort()),
  valueOf("WHITESPACE_ESCAPES", () => [...WHITESPACE_ESCAPES].sort()),
  valueOf("ROOTS", () => ROOTS),
  valueOf("COVERED_EXTS", () => [...COVERED_EXTS].sort()),
  valueOf("GENERATED_ROOT", () => GENERATED_ROOT),
];

/**
 * The named parts of the ruler, exactly as `instrumentFingerprint` hashes them.
 *
 * Exported so a test can pin WHICH parts are hashed rather than only that the hash is stable: a
 * component left out produces a perfectly stable hash that fails to change when the rule it
 * governs does.
 *
 * @returns {{functions: string[], patterns: string[], values: string[]}} component names by group.
 */
export function instrumentComponents() {
  const named = (group) => INSTRUMENT_COMPONENTS.filter((c) => c.group === group).map((c) => c.name);
  return { functions: named("functions"), patterns: named("patterns"), values: named("values") };
}

/**
 * The exact array `instrumentFingerprint` hashes, each entry paired with its component name.
 * Exported so a test can assert the hash input and the reported component list enumerate the same
 * names in the same order.
 *
 * @returns {Array<[string, unknown]>} one `[name, hashed value]` pair per component.
 */
export function instrumentHashInput() {
  return INSTRUMENT_COMPONENTS.map((c) => [c.name, c.hashed()]);
}

/**
 * The short hash stamped beside every count this script prints.
 *
 * @returns {string} an 8-character fingerprint of the ban list, the subject rules and the scope
 *   rules currently in force.
 */
export function instrumentFingerprint() {
  return createHash("sha256").update(JSON.stringify(instrumentHashInput())).digest("hex").slice(0, 8);
}

const CHECKER = "lint:comments";
// The exemption list of the tree being scanned, relative to the working directory like the corpus
// itself, so a scan of another checkout never applies this checkout's exemptions.
const LIST_FILE = ".claude/comment-scan-allowlist.toml";

export const SELF_TEST_SPECIMENS = [
  { label: "work-item id in a comment", input: "// Kept minimal for M8c-1.\n", finding: true },
  { label: "history narration in a comment", input: "// Previously this returned a list.\n", finding: true },
  { label: "plain comment", input: "// Uses a Set for O(1) lookups.\n", finding: false },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = (text) => scanContent(text).hits.length > 0;

/**
 * Identity of the rules this checker applies, exemption list included: adding or removing an entry
 * changes the id.
 * @param {import("./lib/comment-scan-allowlist.mjs").ScanAllowEntry[]} [entries] - the list entries;
 * the repository's own list by default.
 * @returns {string} 8 lowercase hex characters.
 */
export function rulesetOf(entries = loadScanAllowlist().entries) {
  return rulesetId(
    instrumentFingerprint(),
    evaluateScanAllowances,
    parseScanAllowlist,
    fixtureSpan,
    SPECIMEN_REASON,
    entries.map((e) => [e.file, e.form, e.text ?? "", e.fixture ?? ""]),
  );
}

// Query interface, so no caller re-derives a subset by grepping this script's output: an ad-hoc
// pattern is a fresh, unvalidated instrument every time and cannot be compared against a number a
// different ad-hoc pattern produced.
//   --scope <prefix>   restrict to paths under a prefix (repeatable); forward slashes always
//   --by-area          per-directory table instead of the per-site list
//   --json             machine-readable {total, byKind, byArea, hits}
//   --cover <prefix>   verify prefixes partition the tree disjointly and exhaustively (repeatable)
function main() {
  if (patternLoadError !== null) {
    console.error(`${CHECKER}: the pattern file cannot be loaded: ${patternLoadError.message}`);
    process.exit(2);
  }
  let list;
  try {
    list = loadScanAllowlist(LIST_FILE);
  } catch (e) {
    console.error(`${CHECKER}: the exemption list cannot be read: ${e.message}`);
    process.exit(2);
  }
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);

  const argv = process.argv.slice(2);
  const valuesOf = (flag) =>
    argv.flatMap((a, i) => (a === flag ? [argv[i + 1]] : [])).filter(Boolean);
  const scopes = valuesOf("--scope");
  const covers = valuesOf("--cover");
  const wantArea = argv.includes("--by-area");
  const wantJson = argv.includes("--json");

  const tracked = trackedPaths().map(norm);
  const { scanned, generatedExcluded } = gateFileSet(scopes, tracked);
  const allHits = [];
  for (const path of scanned) {
    // A file-name hit has no source line; it is carried as line 0 so the exemption list can cover
    // it by matched text or by a whole-file entry like any other hit.
    for (const h of scanFileName(path)) allHits.push({ path, line: 0, text: "", ...h });
    for (const h of scanContent(readFileSync(path, "utf8")).hits) allHits.push({ path, ...h });
  }

  // A scope that matches no files and a scope that is genuinely clean both produce zero hits, and
  // a mistyped prefix reads as success. A scope matching no files is an error, never a pass.
  if (scopes.length > 0 && scanned.length === 0) {
    console.error(`--scope matched 0 files: ${scopes.join(", ")}`);
    console.error("Nothing was examined, so this is not a clean result. Check the prefix.");
    process.exit(2);
  }

  // Only the entries inside the scope are judged: an entry for a file outside it covers no hit of
  // this run and would otherwise read as stale.
  const entries = list.entries.filter((e) => inScope(scopes, e.file));
  const allowances = evaluateScanAllowances({
    hits: allHits,
    entries,
    readText: (path) => readFileSync(path, "utf8"),
    trackedPaths: new Set(tracked),
  });
  const hits = allowances.unlisted;
  const listProblems =
    list.problems.length + allowances.stale.length + allowances.badBlanket.length + allowances.unresolved.length;

  const INSTRUMENT = rulesetOf(list.entries);

  // A run memo, so the next run can tell a changed ruler from changed code. It lives in the
  // conventional JS tool cache, outside the tracked tree.
  const STATE_DIR = "node_modules/.cache/comment-refs";
  const STATE_PATH = `${STATE_DIR}/instrument.json`;
  const scopeKey = scopes.length > 0 ? scopes.map(norm).sort().join(",") : "<repo>";

  /** Prior run for this scope, or null. Absent/corrupt state is simply no prior run. */
  function priorRun() {
    try {
      return JSON.parse(readFileSync(STATE_PATH, "utf8"))[scopeKey] ?? null;
    } catch {
      return null;
    }
  }

  /** Records this run so the NEXT one can tell an instrument change from a code change. */
  function recordRun(total) {
    try {
      let all = {};
      try {
        all = JSON.parse(readFileSync(STATE_PATH, "utf8"));
      } catch {
        // First run, or unreadable state: start fresh.
      }
      all[scopeKey] = { instrument: INSTRUMENT, total, filesScanned: scanned.length };
      mkdirSync(STATE_DIR, { recursive: true });
      writeFileSync(STATE_PATH, JSON.stringify(all, null, 2));
    } catch {
      // The memo is an aid, never a gate: a read-only checkout must still be able to run this.
    }
  }

  /** The line that makes a count self-describing. Printed beside every total. */
  function provenance(total) {
    const prior = priorRun();
    const gen =
      generatedExcluded > 0
        ? `; ${generatedExcluded} generated file(s) excluded (${GENERATED_ROOT})`
        : "";
    const head = `ruleset ${INSTRUMENT}; ${scanned.length} file(s) scanned; ${allowances.covered} hit(s) covered by ${entries.length} allowlist entr(ies)${gen}`;
    if (!prior) return `${head}; no prior run recorded for this scope`;
    if (prior.instrument !== INSTRUMENT) {
      return (
        `${head}\nRULESET CHANGED since the last run for this scope ` +
        `(${prior.instrument} -> ${INSTRUMENT}). The previous total of ${prior.total} was measured ` +
        `by different rules and is NOT comparable to ${total}. Any movement here is the ruler, ` +
        `not necessarily the code.`
      );
    }
    const delta = total - prior.total;
    const dir = delta === 0 ? "unchanged" : delta > 0 ? `+${delta}` : `${delta}`;
    return `${head}; same ruleset as last run: ${prior.total} -> ${total} (${dir})`;
  }

  // --cover: do these prefixes partition the tree, disjointly and exhaustively?
  //
  // When a surface is divided for parallel work, the division is the least-reviewed artifact
  // involved. An overlap duplicates effort loudly enough to notice; a file no slice claims is
  // never examined, while every worker still reports a clean scope. Unmeasured coverage is
  // indistinguishable from complete coverage. This asks only about durable things: path prefixes
  // and the files actually tracked. Fails on a prefix matching no file (a typo reads as an empty
  // slice), a file claimed by two prefixes, and any scanned file no prefix claims.
  if (covers.length > 0) {
    if (scopes.length > 0) {
      console.error("--cover measures the whole tree; do not combine it with --scope.");
      process.exit(2);
    }
    const owner = new Map();
    const problems = [];
    for (const prefix of covers) {
      const matched = scanned.filter((p) => under(p, prefix));
      if (matched.length === 0)
        problems.push(`EMPTY    "${prefix}" matches no file. A typo reads as an empty slice.`);
      for (const p of matched) {
        if (owner.has(p))
          problems.push(`OVERLAP  ${p} claimed by "${owner.get(p)}" and "${prefix}".`);
        else owner.set(p, prefix);
      }
    }
    const unclaimed = scanned.filter((p) => !owner.has(p));
    if (unclaimed.length > 0) {
      const n = hits.filter((h) => !owner.has(h.path)).length;
      problems.push(`GAP      ${unclaimed.length} file(s) under no prefix, holding ${n} site(s):`);
      for (const p of unclaimed.slice(0, 20)) {
        const c = hits.filter((h) => h.path === p).length;
        problems.push(`           ${p}${c ? `  (${c} site(s))` : ""}`);
      }
      if (unclaimed.length > 20) problems.push(`           ... ${unclaimed.length - 20} more`);
    }
    console.log(provenance(hits.length));
    console.log("");
    for (const prefix of covers) {
      const n = hits.filter((h) => owner.get(h.path) === prefix).length;
      const f = scanned.filter((p) => owner.get(p) === prefix).length;
      console.log(`  ${String(n).padStart(4)} site(s)  ${String(f).padStart(4)} file(s)  ${prefix}`);
    }
    console.log("");
    if (problems.length === 0) {
      console.log(`OK: ${covers.length} prefix(es) cover all ${scanned.length} file(s) exactly once.`);
      console.log(`Sites accounted for: ${hits.length}.`);
      process.exit(0);
    }
    for (const p of problems) console.error(p);
    console.error(`\n${problems.length} structural problem(s). This split is not safe to dispatch.`);
    process.exit(2);
  }

  /** Counts hits grouped by `keyOf`, largest first. */
  const tally = (keyOf) => {
    const m = new Map();
    for (const h of hits) m.set(keyOf(h), (m.get(keyOf(h)) ?? 0) + 1);
    return [...m].sort((a, b) => b[1] - a[1]);
  };
  const byKind = tally((h) => h.kind);
  const byArea = tally((h) => h.path.split("/").slice(0, 2).join("/"));
  const files = new Set(hits.map((h) => h.path)).size;

  if (wantJson) {
    const prior = priorRun();
    console.log(
      JSON.stringify(
        {
          total: hits.length,
          ruleset: INSTRUMENT,
          comparableToPrior: prior ? prior.instrument === INSTRUMENT : null,
          prior,
          filesScanned: scanned.length,
          filesWithHits: files,
          allowlisted: allowances.covered,
          byKind,
          byArea,
          hits,
        },
        null,
        2,
      ),
    );
    recordRun(hits.length);
    process.exit(hits.length > 0 ? 1 : 0);
  }

  if (wantArea) {
    const scopeNote = scopes.length > 0 ? ` under ${scopes.join(", ")}` : "";
    console.log(`${hits.length} site(s) in ${files} file(s)${scopeNote}`);
    console.log(provenance(hits.length));
    for (const [area, n] of byArea) console.log(`${String(n).padStart(5)}  ${area}`);
    recordRun(hits.length);
    process.exit(hits.length > 0 ? 1 : 0);
  }

  if (hits.length > 0 || listProblems > 0) {
    console.error(`${hits.length} ephemeral reference(s), ${listProblems} exemption list problem(s).`);
    console.error("A code comment must be durable commentary and cite nothing ephemeral.");
    console.error(provenance(hits.length));
    console.error("Fix by stating the CONSTRAINT inline and dropping the POINTER.\n");
    if (hits.length > 0) {
      for (const [kind, n] of byKind) console.error(`  ${String(n).padStart(4)}  ${kind}`);
      console.error("");
      for (const [area, n] of byArea) console.error(`  ${String(n).padStart(4)}  ${area}`);
      console.error("");
      console.error(`NOT LISTED (${hits.length}): rewrite the site, or ask the owner for an entry in ${LIST_FILE}:`);
      // The matched text prints beside the source line because a subject is a GROUP: a wrapped
      // phrase is attributed to the line it starts on, and that line does not contain the phrase.
      for (const h of hits)
        console.error(
          h.line === 0
            ? `  ${h.path}  [${h.kind}]  matched "${h.match}" in the file name`
            : `  ${h.path}:${h.line}  [${h.kind}]  matched "${h.match}" in: ${h.text}`,
        );
      console.error("");
    }
    const section = (title, items, describe) => {
      if (items.length === 0) return;
      console.error(`${title} (${items.length}):`);
      for (const item of items) console.error(`  entry ${item.entry}  ${describe(item)}`);
      console.error("");
    };
    const fileOf = (entry) => list.entries.find((e) => e.entry === entry)?.file ?? "(no usable file)";
    section("STALE ENTRY", allowances.stale, (e) => `${e.file}  covers no hit; delete the entry`);
    section(
      "EMPTY REASON",
      list.problems.filter((p) => p.kind === "EMPTY REASON"),
      (p) => `${fileOf(p.entry)}  ${p.detail}`,
    );
    section(
      "INCOMPLETE ENTRY",
      list.problems.filter((p) => p.kind === "INCOMPLETE ENTRY"),
      (p) => `${fileOf(p.entry)}  ${p.detail}`,
    );
    section("INVALID BLANKET ENTRY", allowances.badBlanket, (b) => `${fileOf(b.entry)}  ${b.problem}`);
    section("UNRESOLVED FIXTURE", allowances.unresolved, (e) => `${e.file}  no top-level constant named ${e.fixture}`);
    recordRun(hits.length);
    process.exit(1);
  }

  console.log("No ephemeral references.");
  console.log(provenance(0));
  recordRun(0);
}

// The scan-and-report pipeline runs only under `isDirectEntry`, never on import: a test imports
// `scanContent` to exercise the ruleset against fabricated text, and running the whole repository
// scan (with its own `process.exit`) as a side effect of that import would make the function
// untestable in isolation.
if (isDirectEntry(import.meta.url)) main();
