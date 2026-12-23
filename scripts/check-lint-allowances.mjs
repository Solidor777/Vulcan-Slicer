// SPDX-License-Identifier: GPL-3.0-only
// Fails when code suppresses a lint diagnostic without a recorded, per-instance approval.
//
// A suppression silences a diagnostic without changing what the diagnostic describes. The item is
// still unreached, the signature still takes too many arguments, the value is still `any` — the
// compiler simply stops saying so, and the annotation then reads as a considered design decision
// to every later reader, which is precisely what it is not unless someone decided it.
//
// A module-scoped suppression is strictly worse than an item-scoped one: it silences every FUTURE
// occurrence in that file too, so real violations accumulate where no build will ever report them.
//
// A suppression also cannot tell you it has expired: the item can acquire real callers while the
// annotation stays behind claiming otherwise.
//
// `#[expect(...)]` is NOT an accepted alternative and is matched here alongside `#[allow(...)]`.
// It self-invalidates when the lint stops firing, which makes it the better ANNOTATION and is
// exactly why it is tempting — but the rule's intent is that the suppressed condition not exist,
// not that suppressions be kept fresh. Fix the code: make the item reachable, delete it, scope it
// to the build that uses it, or refactor the signature.
//
// Approval is per instance and belongs to the repository owner, never to the author of the code
// being suppressed. Approved instances live in the allowlist named below.

import { readFileSync, readdirSync, statSync, existsSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";
// An attribute quoted inside a doc comment is prose, not a suppression. Telling code from comment
// is shared with the other gates through splitLine: two scanners with their own idea of what a
// comment is disagree about the same file, and neither can say which is right.
import { splitLine } from "./lib/comment-span.mjs";
import { isDirectEntry } from "./lib/is-main.mjs";
import { parseAllowlistToml } from "./lib/allowlist-toml.mjs";
import { DECLARATION_PATTERNS, declName } from "./lib/declared-names.mjs";
import { resultLine, rulesetId, runSelfTest } from "./lib/checker-harness.mjs";
import { ROOTS } from "./check-file-lines.mjs";

const CHECKER = "lint:allowances";
const SKIP_DIRS = new Set(["node_modules", "dist", "target", ".git", "dist-docs"]);
const ALLOWLIST = ".claude/suppression-allowlist.toml";

// Repo-root config files that can lower a lint from a distance. Listed because they are a fixed,
// small set at a fixed location; a lowering here suppresses the same diagnostic as an inline
// annotation while leaving no annotation for the source scan to find.
export const MANIFESTS = ["Cargo.toml", "clippy.toml", "eslint.config.js"];

/**
 * Each entry names one way to silence a diagnostic in this repo's languages, and extracts the
 * SPECIFIC lint names on a line — the allowlist keys on the individual lint, not the family, so
 * approving one lint on an item never silently approves another added beside it later.
 */
export const SUPPRESSIONS = [
  {
    name: "rust",
    exts: [".rs"],
    // Item (`#[...]`) and module (`#![...]`) scope, `allow` and `expect`, and every lint inside a
    // grouped attribute such as `#[allow(clippy::x, dead_code)]`.
    re: /#!?\[\s*(?:allow|expect)\s*\(([^)]*)\)/,
    extract: (m) =>
      m[1]
        .split(",")
        .map((s) => s.trim().replace(/\s*=.*$/, ""))
        .filter((s) => /^[a-z][a-z0-9_]*(::[a-z][a-z0-9_]*)*$/.test(s)),
  },
  {
    name: "eslint",
    exts: [".ts", ".svelte", ".js", ".mjs"],
    re: /eslint-disable(?:-next-line|-line)?\s+([^\n*]+)/,
    extract: (m) =>
      m[1]
        .split(",")
        .map((s) => s.trim().replace(/\s*--.*$/, ""))
        .filter((s) => /^[@a-z][\w@/-]*$/i.test(s)),
  },
  {
    name: "typescript",
    exts: [".ts", ".svelte"],
    // These silence every diagnostic on the following line or in the whole file, which is a wider
    // blast radius than the annotation admits.
    re: /(@ts-ignore|@ts-nocheck)/,
    extract: (m) => [m[1]],
  },
];

/**
 * The symbol a suppression governs, used as its allowlist key instead of a line number: a
 * positional key rots on the next edit and nothing fails when it does, whereas moving an item
 * within a file keeps its entry and renaming or deleting it correctly invalidates one.
 *
 * A module-scoped `#![...]` governs the file itself. Otherwise the item is the next declaration
 * below (the Rust attribute and the next-line ESLint directive both attach downward); when the
 * suppressed line is not itself a declaration, the nearest enclosing one above is used.
 * @param {string[]} lines - the file's lines.
 * @param {number} i - index of the line carrying the suppression.
 * @returns {string} the item name, `<module>` or `<file>`.
 */
export function itemOf(lines, i) {
  if (/#!\s*\[/.test(lines[i])) return "<module>";
  for (let j = i + 1; j < Math.min(lines.length, i + 12); j += 1) {
    const n = declName(lines[j]);
    if (n) return n;
    if (lines[j].trim() && !/^\s*(?:#\[|\/\/|\/\*|\*)/.test(lines[j])) break;
  }
  for (let j = i - 1; j >= 0; j -= 1) {
    const n = declName(lines[j]);
    if (n) return n;
  }
  return "<file>";
}

/**
 * Every suppression in one file's text.
 * @param {string} path - the file's path; its extension selects the suppression forms that apply.
 * @param {string} text - the file's text.
 * @returns {{hits: Array<{file: string, item: string, lint: string, line: number, text: string}>}}
 * one hit per suppressed lint.
 */
export function scanSuppressions(path, text) {
  const hits = [];
  const applicable = SUPPRESSIONS.filter((s) => s.exts.some((e) => path.endsWith(e)));
  if (applicable.length === 0) return { hits };
  const lines = text.split("\n");
  let lexState = { inBlock: false, inHtml: false };
  lines.forEach((line, i) => {
    const split = splitLine(line, lexState);
    lexState = split.state;
    for (const s of applicable) {
      // Rust attributes are code, so only the code span can carry one. The comment directives are
      // the opposite — they live in comment text by construction — so they are matched on the
      // whole line.
      const subject = s.name === "rust" ? split.code : line;
      const m = subject.match(s.re);
      if (!m) continue;
      for (const lint of s.extract(m)) {
        hits.push({ file: path, item: itemOf(lines, i), lint, line: i + 1, text: line.trim() });
      }
    }
  });
  return { hits };
}

/**
 * Lint lowerings in one manifest. A lint lowered in a manifest suppresses the same diagnostic from
 * further away, leaving no annotation for the source scan to find.
 * @param {string} file - the manifest's name. The presence of `clippy.toml` is itself a finding,
 * whatever its text; the caller decides whether the file exists.
 * @param {string} text - the manifest's text.
 * @returns {Array<{file: string, line?: number, why: string}>} one record per lowering.
 */
export function scanManifest(file, text) {
  if (file === "clippy.toml") return [{ file, why: "a clippy.toml configures lint thresholds repo-wide" }];
  const lowered = [];
  text.split("\n").forEach((raw, i) => {
    const line = raw.trim();
    if (/^\[lints(\.\w+)?\]/.test(line)) lowered.push({ file, line: i + 1, why: `manifest lint table: ${line}` });
    if (/^"?[@\w/-]+"?\s*:\s*(?:"off"|0)\s*,?$/.test(line)) lowered.push({ file, line: i + 1, why: `rule disabled: ${line}` });
  });
  return lowered;
}

const key = (o) => `${o.file}|${o.item}|${o.lint}`;

/**
 * Compares the live suppressions with the approved ones.
 * @param {{hits: Array<{file: string, item: string, lint: string}>, allow: Array<Record<string, string>>, lowered: Array<object>}} input
 * live hits, allowlist entries and manifest lowerings.
 * @returns {{unlisted: object[], stale: object[], unreasoned: object[], malformed: object[], lowered: object[]}}
 * hits with no entry, entries with no hit, entries with an empty reason, entries missing a key
 * field, and the lowerings unchanged.
 */
export function evaluateAllowances({ hits, allow, lowered }) {
  const listed = new Map(allow.map((a) => [key(a), a]));
  const live = new Set(hits.map(key));
  return {
    unlisted: hits.filter((h) => !listed.has(key(h))),
    stale: allow.filter((a) => !live.has(key(a))),
    unreasoned: allow.filter((a) => !(a.reason ?? "").trim()),
    malformed: allow.filter((a) => !a.file || !a.item || !a.lint),
    lowered,
  };
}

/** @type {import("./lib/checker-harness.mjs").Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: "allow attribute on an item", input: { path: "src/a.rs", text: "#[allow(dead_code)]\nfn f() {}\n" }, finding: true },
  { label: "item with no attribute", input: { path: "src/a.rs", text: "fn f() {}\n" }, finding: false },
  {
    label: "attribute quoted in a doc comment",
    input: { path: "src/a.rs", text: "/// #[allow(dead_code)]\nfn f() {}\n" },
    finding: false,
  },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = ({ path, text }) => scanSuppressions(path, text).hits.length > 0;

/** Identity of the rules this checker applies. */
export function rulesetOf() {
  return rulesetId(
    scanSuppressions,
    scanManifest,
    evaluateAllowances,
    itemOf,
    declName,
    parseAllowlistToml,
    ...SUPPRESSIONS.flatMap((s) => [s.name, s.exts, s.re.source, s.extract]),
    ...DECLARATION_PATTERNS,
    MANIFESTS,
    SKIP_DIRS,
    ROOTS,
  );
}

/** Recursively collects source paths under `dir`; an absent root yields none. */
function sources(dir) {
  const out = [];
  let entries;
  try {
    entries = readdirSync(dir);
  } catch {
    return out;
  }
  for (const name of entries) {
    if (SKIP_DIRS.has(name)) continue;
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...sources(p));
    else out.push(p);
  }
  return out;
}

/** Reads the allowlist; an absent file approves nothing, an unparseable one exits 2. */
function loadAllowlist() {
  if (!existsSync(ALLOWLIST)) return [];
  try {
    return parseAllowlistToml(readFileSync(ALLOWLIST, "utf8"), ALLOWLIST);
  } catch (e) {
    console.error(e.message);
    process.exit(2);
  }
}

/** Scans the source roots and manifests and exits 0 when clean, 1 on a problem, 2 when the checker itself is unsound. */
function main() {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  const scanned = ROOTS.flatMap(sources).map((p) => p.split("\\").join("/"));
  const hits = scanned.flatMap((path) => scanSuppressions(path, readFileSync(path, "utf8")).hits);
  const lowered = MANIFESTS.filter((f) => existsSync(f)).flatMap((f) => scanManifest(f, readFileSync(f, "utf8")));
  const allow = loadAllowlist();
  const result = evaluateAllowances({ hits, allow, lowered });
  const { unlisted, stale, unreasoned, malformed } = result;

  // Scanning nothing and finding nothing produce the same zero, and a broken root reads as a pass.
  // Refuse the ambiguous result: an empty scan is an error, never a clean bill of health.
  if (scanned.length === 0) {
    console.error(`no files found under ${ROOTS.join(", ")}. Nothing was examined.`);
    process.exit(2);
  }

  // Emits the live sites as allowlist entries, reason left blank on purpose: the reason is the
  // whole mechanism, and a generated one would be boilerplate that reports green forever.
  if (process.argv.includes("--report")) {
    for (const h of [...hits].sort((a, b) => key(a).localeCompare(key(b)))) {
      console.log(`[[allow]]\nfile = "${h.file}"\nitem = "${h.item}"\nlint = "${h.lint}"\nreason = ""\n`);
    }
    process.exit(0);
  }

  const provenance = `${scanned.length} file(s) scanned, ${allow.length} allowlisted`;
  const problems = unlisted.length + stale.length + unreasoned.length + malformed.length + lowered.length;
  const summary = resultLine(CHECKER, { ruleset: rulesetOf(), scanned: scanned.length, detail: `${problems} problem(s)` });
  if (problems === 0) {
    console.log(`No unapproved lint suppressions. ${provenance}.`);
    console.log(summary);
    process.exit(0);
  }

  console.error(`${problems} suppression problem(s). ${provenance}.\n`);
  if (unlisted.length) {
    console.error(`NOT APPROVED (${unlisted.length}) — every suppression needs a per-instance entry:`);
    for (const h of unlisted) console.error(`  ${h.file}:${h.line}  ${h.item}  [${h.lint}]  ${h.text}`);
    console.error("");
  }
  if (stale.length) {
    console.error(`STALE ENTRY (${stale.length}) — approved site no longer exists; delete the entry:`);
    for (const a of stale) console.error(`  ${a.file}  ${a.item}  [${a.lint}]`);
    console.error("");
  }
  if (unreasoned.length) {
    console.error(`EMPTY REASON (${unreasoned.length}) — the reason IS the approval:`);
    for (const a of unreasoned) console.error(`  ${a.file}  ${a.item}  [${a.lint}]`);
    console.error("");
  }
  if (malformed.length) {
    console.error(`INCOMPLETE ENTRY (${malformed.length}) — needs file, item and lint:`);
    for (const a of malformed) console.error(`  ${JSON.stringify(a)}`);
    console.error("");
  }
  if (lowered.length) {
    console.error(`MANIFEST LOWERING (${lowered.length}) — suppresses the same diagnostic from further away:`);
    for (const l of lowered) console.error(`  ${l.file}${l.line ? `:${l.line}` : ""}  ${l.why}`);
    console.error("");
  }
  console.error("Fix the code — make it reachable, delete it, scope it to the build that uses it, or");
  console.error("refactor the signature. `#[expect]` is not an alternative form. If a suppression is");
  console.error(`genuinely warranted, it needs the repository owner's approval in ${ALLOWLIST}.`);
  console.error(summary);
  process.exit(1);
}

if (isDirectEntry(import.meta.url)) main();
