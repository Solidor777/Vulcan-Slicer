// SPDX-License-Identifier: GPL-3.0-only
// Names the declaration a source line opens, for gates that key an approval on an item symbol.
//
// A symbol key survives the item moving within its file and is invalidated when the item is renamed
// or deleted; a line-number key does neither.

/** Declaration forms that name an item: item keywords, const and static, impl, JavaScript declarations. */
export const DECLARATION_PATTERNS = [
  /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+"[^"]*"\s+)?(?:fn|struct|enum|trait|mod|type|union)\s+([A-Za-z_][\w]*)/,
  /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+(?:mut\s+)?([A-Za-z_][\w]*)/,
  /^\s*impl(?:\s*<[^>]*>)?\s+(?:[\w:]+\s+for\s+)?([A-Za-z_][\w]*)/,
  /^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?(?:function|class|interface|type|const|let|var)\s+([A-Za-z_$][\w$]*)/,
];

// A class member or object property: a name followed by a call, a type or an assignment. Tried last
// because it also matches lines the keyword forms name more precisely.
const MEMBER_PATTERN = /^\s*(?:public|private|protected|readonly|static|get|set|#)*\s*([A-Za-z_$#][\w$]*)\s*[(:=]/;

// The keyword forms without their start-of-line anchor, so a declaration that follows other code on
// its line is found too. The lookbehind keeps a keyword from matching inside a longer name or as a
// property (`value.type`).
const ANYWHERE_PATTERNS = DECLARATION_PATTERNS.map(
  (re) => new RegExp(re.source.replace(/^\^\\s\*/, "(?<![\\w$.])"), "g"),
);
// Rust forms the keyword patterns do not name: a `let` binding, with or without `mut`, and a
// visible struct field.
const RUST_LET = /(?<![\w$.])let\s+(?:mut\s+)?([A-Za-z_]\w*)/g;
const RUST_PUB_FIELD = /(?<![\w$.])pub(?:\([^)]*\))?\s+([A-Za-z_]\w*)\s*:(?!:)/g;
// `mut` read as a name is the Rust binding keyword whenever another name follows it.
const MUT_KEYWORD_THEN_NAME = /^\s+[A-Za-z_]/;

/**
 * Every name declared on one code line, in the order they appear.
 *
 * Reads the four `DECLARATION_PATTERNS` anywhere on the line, Rust `let` bindings and Rust `pub`
 * fields. Function parameters and uses of a name are not declarations and are not listed.
 * @param {string} code - the code span of one source line, comments removed.
 * @returns {string[]} the declared names; empty when the line declares nothing.
 */
export function declaredNames(code) {
  const byOffset = new Map();
  for (const re of [...ANYWHERE_PATTERNS, RUST_LET, RUST_PUB_FIELD])
    for (const m of code.matchAll(re)) {
      const name = m[1];
      const nameAt = m.index + m[0].lastIndexOf(name);
      const rest = code.slice(nameAt + name.length);
      if (name === "mut" && MUT_KEYWORD_THEN_NAME.test(rest)) continue;
      byOffset.set(nameAt, name);
    }
  return [...byOffset].sort((a, b) => a[0] - b[0]).map(([, name]) => name);
}

/**
 * First declaration name on a line.
 * @param {string} line - one source line.
 * @returns {string | null} the name; `null` for comments, attributes and blank lines.
 */
export function declName(line) {
  if (/^\s*(?:\/\/|\/\*|\*|#!?\[|$)/.test(line)) return null;
  for (const re of [...DECLARATION_PATTERNS, MEMBER_PATTERN]) {
    const m = line.match(re);
    if (m) return m[1];
  }
  return null;
}
