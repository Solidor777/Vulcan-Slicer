// SPDX-License-Identifier: GPL-3.0-only
// Path primitives and corpus definitions shared by the source-tree gates (file size, inline
// tests, comment references). One definition so the gates cannot disagree on what a scope prefix
// or the generated root means. No gate reads an in-source exemption marker: the comment scan's
// exemptions come from its tracked list.

import { extname } from "node:path";

/** Repo-relative path with forward slashes, so a scope reads the same on every platform. */
export const norm = (p) => p.split("\\").join("/");

// Machine-generated type output, never hand-written; its size is not author-controlled. Excluded
// by path prefix, never by content heuristic: a hand-written file could carry a banner comment too.
export const GENERATED_ROOT = "src/types/generated";

// Prefix matching is path-boundary-aware: a raw `startsWith` makes "src/modules/chat" also claim
// "src/modules/chat-card", silently pulling a sibling directory into a scope that never named it.
export const under = (p, prefix) => p === norm(prefix) || p.startsWith(norm(prefix) + "/");

// The directories that hold authored source, and the extensions that count as source. One
// definition, so every gate covers the same population; a second copy would be a second decision
// about what the repository is.
export const ROOTS = ["src", "scripts", "examples", "tools", ".claude/hooks"];
export const COVERED_EXTS = new Set([".rs", ".ts", ".js", ".mjs", ".svelte", ".html", ".scss", ".css"]);

/**
 * Splits a list of tracked paths into the authored-source corpus and the generated output it
 * excludes.
 *
 * Covered files are the `COVERED_EXTS` files under `ROOTS` plus repository-root files of those
 * extensions: a root config file decides what ships exactly as a module does, and walking the root
 * by extension puts a new config in scope the day it is added. Generated output is excluded by
 * path prefix (`GENERATED_ROOT`), never by content heuristic, because a hand-written file could
 * carry a generated-file banner too. Pure function of its argument so a test drives it with a
 * fabricated list.
 *
 * @param {string[]} paths - repository-relative tracked paths, any separator.
 * @returns {{codeFiles: string[], generatedFiles: string[]}} normalized paths.
 */
export function selectFiles(paths) {
  const covered = paths
    .map(norm)
    .filter(
      (p) => COVERED_EXTS.has(extname(p)) && (ROOTS.some((r) => under(p, r)) || !p.includes("/")),
    );
  return {
    codeFiles: covered.filter((p) => !under(p, GENERATED_ROOT)),
    generatedFiles: covered.filter((p) => under(p, GENERATED_ROOT)),
  };
}

// A Rust path that holds test code: a `test` or `tests` directory or file, or a file or directory
// whose name ends in `_test` or `_tests`.
export const RUST_TEST_PATH = /(^|\/)(tests?|[^/]*_tests?)(\/|\.rs$)/;

/** Whether `path` (either separator) is a Rust test path. */
export const isRustTestPath = (path) => RUST_TEST_PATH.test(norm(path));

/** Whether `path` is a Rust source file under `src` — the corpus the Rust source gates cover. */
export function isRustSource(path) {
  const p = norm(path);
  return under(p, "src") && p.endsWith(".rs");
}
