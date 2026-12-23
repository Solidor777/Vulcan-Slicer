// SPDX-License-Identifier: GPL-3.0-only
// The banned-comment patterns and the matching rules applied to them, shared by the repository
// comment scan and the write-time guard.
//
// The patterns live in a text file so both consumers read one list; a second copy would be a
// second decision about what a comment may say. The matching rules live here so the guard loads
// them without importing a gate script.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

/**
 * @typedef {{name: string, re: RegExp, identifier: boolean, caseSensitive: boolean, line: number}} PatternEntry
 */

/** Absolute path of the pattern file, resolved from this module, never from the working directory. */
export const PATTERN_PATH = fileURLToPath(new URL("../../.claude/comment-scan-patterns.txt", import.meta.url));

const LABEL_SUFFIX = /\s*\((identifier|case-sensitive)\)$/;

/**
 * Parses a pattern file: one `LABEL => REGEX` per line.
 *
 * Blank lines and lines starting with `#` are ignored and CRLF is accepted. A label may end in the
 * suffixes `(identifier)` and `(case-sensitive)` in either order; they are stripped from the name
 * and set the two flags. An entry compiles case-insensitively unless it is case-sensitive.
 * @param {string} text - the file's text.
 * @param {string} sourceName - the file's name, prefixed to an error.
 * @returns {PatternEntry[]} the entries in file order.
 * @throws {Error} starting `<sourceName>:<line>:` for a line with no separator, an empty
 * expression, or an expression that does not compile.
 */
export function parsePatternFile(text, sourceName) {
  const entries = [];
  text.split("\n").forEach((raw, i) => {
    const line = raw.replace(/\r$/, "");
    if (line.trim() === "" || line.trimStart().startsWith("#")) return;
    const at = line.indexOf(" => ");
    if (at < 0) throw new Error(`${sourceName}:${i + 1}: expected LABEL => REGEX`);
    let name = line.slice(0, at).trim();
    const source = line.slice(at + 4).trim();
    if (source === "") throw new Error(`${sourceName}:${i + 1}: the expression is empty`);
    let identifier = false;
    let caseSensitive = false;
    for (let m = name.match(LABEL_SUFFIX); m; m = name.match(LABEL_SUFFIX)) {
      if (m[1] === "identifier") identifier = true;
      else caseSensitive = true;
      name = name.slice(0, m.index);
    }
    let re;
    try {
      re = new RegExp(source, caseSensitive ? "" : "i");
    } catch (e) {
      throw new Error(`${sourceName}:${i + 1}: the expression does not compile: ${e.message}`);
    }
    entries.push({ name, re, identifier, caseSensitive, line: i + 1 });
  });
  return entries;
}

/**
 * Reads and parses a pattern file.
 * @param {string} [path] - the file to read; the repository's pattern file by default.
 * @returns {PatternEntry[]} the entries in file order.
 * @throws {Error} when the file is missing, unreadable or malformed.
 */
export function loadPatterns(path = PATTERN_PATH) {
  return parsePatternFile(readFileSync(path, "utf8"), path);
}

/**
 * Refuses a ban pattern carrying the global flag, at CONSTRUCTION rather than at report time.
 *
 * A global pattern carries mutable `lastIndex` state, so the same pattern applied to successive
 * subjects starts wherever the previous subject left off and skips real hits; `separatorFlexible`
 * preserves flags, so a derived form inherits the defect. Failing here names the offending entry,
 * while failing at report time looks exactly like a clean corpus.
 *
 * @param {Record<string, {name: string, re: RegExp}[]>} lists - ban lists by label.
 * @throws {Error} naming the first entry that carries the flag.
 */
export function assertNoGlobalPatterns(lists) {
  for (const [label, list] of Object.entries(lists))
    for (const entry of list)
      if (entry.re.global)
        throw new Error(
          `${label} ban entry "${entry.name}" carries the global flag. ` +
            "Ban patterns are applied to many subjects and must hold no match state.",
        );
}

// The separator joining two WORDS of a marker phrase is a spelling, never part of the marker's
// identity: a hyphen, an underscore and a space all name the same process artifact, so a pattern
// carrying one spelling reads the other two as clean.
//
// The widening is derived from each pattern's own source rather than written into patterns one
// spelling at a time: an enumerated list carries only the spellings someone remembered, while
// deriving covers every entry, including entries not yet written.
//
// It rewrites the PATTERN and never the subject. `_` is a word character while `-` and a space
// are not, so a subject-side substitution retokenizes the text and exposes token boundaries the
// patterns rely on: a constant such as a version-suffixed name splits into words whose suffix
// reads as a local marker, and a quantity fuses into one token that reads the same way.
//
// Two spellings of a separator are widened:
//   - a BARE separator character, only between two LITERAL ALPHABETIC characters; the pattern
//     source offers nothing else to tell a word separator from regex punctuation.
//   - a CHARACTER CLASS whose every member is a separator (`[ -]`), with no neighbour
//     requirement: such a class cannot be anything but a separator. A class carrying any
//     non-separator member is emitted untouched, because a `-` inside `[a-z]` is a RANGE.
//
// RESIDUAL: a bare separator keeps its single spelling whenever either neighbour is not a literal
// alphabetic character (a group boundary, an escape, a class, a quantifier, punctuation). The fix
// at such a site is to respell the separator as a ONE-MEMBER CLASS (`[ ]`, `[-]`, `[\s]`), which
// routes it through the class path. Loosening the neighbour test is the wrong repair: it is
// correct for every entry whose separator is not a word separator, and relaxing it is how a
// matcher acquires silent over-widening. A separator is respelled only where its ADDED writers are
// not ordinary prose: adding a hyphen or underscore between two words is safe, adding a SPACE
// between a letter and a digit is not (see `local letter+digit marker`).
//
// Nothing inside a NEGATIVE lookaround is widened, at any depth: widening an exclusion makes the
// pattern match strictly less and the gate report strictly cleaner, the silent direction.
export const SEPARATOR_CLASS = "[-_\\s]";
export const SEPARATOR_CHARS = new Set(["-", "_", " "]);
// A negative lookaround opener, matched against the pattern source from its `(`. A named group
// and a positive lookaround are ordinary: widening inside them adds matches, which is this
// gate's deliberate failure direction.
const NEGATIVE_LOOKAROUND = /^\(\?(?:!|<!)/;
// Single-character escapes denoting whitespace, so a class member written as one is recognised as
// the separator it is.
export const WHITESPACE_ESCAPES = new Set(["s", "t", "n", "r", "f", "v"]);

/**
 * Whether a character-class body denotes separators and nothing else, so the whole class can be
 * replaced by `SEPARATOR_CLASS`.
 *
 * A member counts when it is a separator character written as a LITERAL or as a SINGLE-CHARACTER
 * ESCAPE: `[ -]`, `[\s]`, `[\-_]`, `[\t]` and a one-member `[ ]` qualify. A numeric escape
 * (`[\x20]`, `[ ]`) is rejected, which leaves the class unwidened: the visible failure
 * direction. A `-` counts only at the body's first or last position; elsewhere it is a RANGE
 * operator and the class is rejected outright (`[ -_]` spans every character from space to
 * underscore). An escaped `-` is never a range operator and carries no position requirement.
 *
 * @param {string} body - the class source between `[` and `]`.
 * @returns {boolean} whether every member of the class is a separator.
 */
export function separatorOnlyClass(body) {
  if (body === "" || body.startsWith("^")) return false;
  for (let i = 0; i < body.length; i += 1) {
    const c = body[i];
    if (c === "\\") {
      const escaped = body[i + 1];
      if (escaped === undefined) return false;
      if (!WHITESPACE_ESCAPES.has(escaped) && !SEPARATOR_CHARS.has(escaped)) return false;
      i += 1;
      continue;
    }
    if (c === "-") {
      if (i !== 0 && i !== body.length - 1) return false;
      continue;
    }
    if (!SEPARATOR_CHARS.has(c)) return false;
  }
  return true;
}

/**
 * The separator-flexible form of one ban pattern, or null when it carries no widenable separator.
 * @param {RegExp} re - one ban pattern.
 * @returns {RegExp|null} the widened pattern, or null when the source is unchanged.
 */
export function separatorFlexible(re) {
  const src = re.source;
  const isAlpha = (c) => c !== undefined && /[A-Za-z]/.test(c);
  let out = "";
  // One entry per open group, each carrying whether it sits inside a negative lookaround; a nested
  // group inherits its parent's answer, so the top of the stack is the whole test.
  const groups = [];
  const excluded = () => groups.length > 0 && groups[groups.length - 1];
  // The last character emitted as a plain literal; reset by anything that is not one, so an escape
  // sequence's trailing letter (`\s`, `\w`) is never read as the word a separator follows.
  let prevLiteral = "";
  for (let i = 0; i < src.length; i += 1) {
    const c = src[i];
    if (c === "\\") {
      out += src.slice(i, i + 2);
      i += 1;
      prevLiteral = "";
      continue;
    }
    if (c === "(") {
      groups.push(excluded() || NEGATIVE_LOOKAROUND.test(src.slice(i)));
      out += c;
      prevLiteral = "";
      continue;
    }
    if (c === ")") {
      groups.pop();
      out += c;
      prevLiteral = "";
      continue;
    }
    if (c === "[") {
      let end = i + 1;
      while (end < src.length && src[end] !== "]") end += src[end] === "\\" ? 2 : 1;
      const body = src.slice(i + 1, end);
      out += !excluded() && separatorOnlyClass(body) ? SEPARATOR_CLASS : src.slice(i, end + 1);
      i = end;
      prevLiteral = "";
      continue;
    }
    if (!excluded() && SEPARATOR_CHARS.has(c) && isAlpha(prevLiteral) && isAlpha(src[i + 1])) {
      out += SEPARATOR_CLASS;
      prevLiteral = "";
      continue;
    }
    out += c;
    prevLiteral = c;
  }
  return out === src ? null : new RegExp(out, re.flags);
}

// Derived once per pattern object, not per call: the derivation would otherwise rebuild the same
// regex for every line of every file.
const flexibleCache = new Map();
const flexibleFor = (re) => {
  if (!flexibleCache.has(re)) flexibleCache.set(re, separatorFlexible(re));
  return flexibleCache.get(re);
};

// A global clone of a ban pattern, for iterating every match in one subject. Cloned rather than
// mutated, so the shared entry holds no match state for the rest of the scan.
const globalCache = new Map();
const globalFor = (re) => {
  if (!globalCache.has(re)) globalCache.set(re, new RegExp(re.source, `${re.flags}g`));
  return globalCache.get(re);
};

/**
 * EVERY place `re` matches `subject`, under its own spelling and under its separator-flexible
 * form, ordered by offset and carrying WHAT each match consumed.
 *
 * Every match is returned, not just the first: a subject carrying two instances of one pattern
 * would otherwise be fixable only one gate run at a time. The two spellings are merged and
 * de-duplicated by offset rather than short-circuiting on the direct form, since a subject can
 * carry one writer of a marker at one offset and another writer at the next. The matched text
 * travels with each offset because a subject is a group and a phrase may wrap: the line an offset
 * lands on is the line the phrase STARTS on, whose text does not contain the whole phrase.
 *
 * @param {RegExp} re - one ban pattern.
 * @param {string} subject - a grouped comment block.
 * @returns {{index: number, text: string}[]} every offset into `subject` and the text it matched.
 */
export function bannedMatchesIn(re, subject) {
  const byIndex = new Map();
  const flexible = flexibleFor(re);
  for (const spelling of flexible === null ? [re] : [re, flexible])
    for (const m of subject.matchAll(globalFor(spelling))) {
      // A wider spelling of the same marker at the same offset is one violation, not two; the
      // longer text is the more informative report of it.
      const prior = byIndex.get(m.index);
      if (prior === undefined || m[0].length > prior.length) byIndex.set(m.index, m[0]);
    }
  return [...byIndex].sort((a, b) => a[0] - b[0]).map(([index, text]) => ({ index, text }));
}

