// SPDX-License-Identifier: GPL-3.0-only
// Denies an edit that adds a banned reference to a code comment, at the moment it is written.
//
// Runs before an Edit or Write tool call. It inspects only the added text, only when the target is
// a code file, and only the comment text inside it: string literals and names are left to the
// repository scan, which reads whole files. A deny is recoverable: the writer rewrites the comment
// and repeats the edit.
//
// The banned forms come from the same pattern file the repository scan reads, so the two cannot
// disagree on what a comment may say. The exemption list is not read: a banned comment is denied
// in every code file.
//
// Every failure prints nothing and exits with status 0, so a broken pattern file or malformed
// input never blocks an edit.

import { readFileSync } from "node:fs";
import { extname } from "node:path";
import process from "node:process";
import { isDirectEntry } from "../../scripts/lib/is-main.mjs";

/**
 * The text a tool call adds to a file, with the file's path.
 * @param {unknown} payload - the hook input.
 * @returns {{path: string, text: string} | null} `new_string` of an Edit or `content` of a Write;
 * `null` for any other tool or a missing field.
 *
 * @example addedText({ tool_name: "Write", tool_input: { file_path: "a.rs", content: "x" } }) // { path: "a.rs", text: "x" }
 */
export function addedText(payload) {
  const input = payload?.tool_input;
  const path = input?.file_path;
  const text = payload?.tool_name === "Edit" ? input?.new_string : payload?.tool_name === "Write" ? input?.content : null;
  if (typeof path !== "string" || path === "" || typeof text !== "string") return null;
  return { path, text };
}

/**
 * The hook's standard output for one tool call.
 * @param {string} stdinText - the hook input as JSON text.
 * @param {(text: string, options: {commentsOnly: boolean}) => {hits: Array<{kind: string, text: string, line: number, match: string}>}} [scan] -
 * the comment scan; the repository scan's `scanContent` by default.
 * @returns {Promise<string>} a deny decision as JSON text when the added text of a code file has a
 * comment hit; the empty string otherwise and on every error.
 */
export async function hookOutput(stdinText, scan) {
  try {
    const added = addedText(JSON.parse(stdinText));
    if (added === null) return "";
    const { COVERED_EXTS } = await import("../../scripts/check-file-lines.mjs");
    if (!COVERED_EXTS.has(extname(added.path))) return "";
    const scanText = scan ?? (await import("../../scripts/check-comment-refs.mjs")).scanContent;
    const { hits } = scanText(added.text, { commentsOnly: true });
    if (hits.length === 0) return "";
    const lines = hits.map((h) => `  [${h.kind}] matched "${h.match}" in: ${h.text}`);
    const permissionDecisionReason =
      `This edit adds ${hits.length} comment reference(s) to something a process assigns ` +
      `(a work-item id, a tracking document, a date, history narration):\n${lines.join("\n")}\n` +
      "Rewrite the comment to state the constraint as a present-tense fact about the code, then repeat the edit.";
    return JSON.stringify({
      hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason },
    });
  } catch {
    return "";
  }
}

if (isDirectEntry(import.meta.url)) {
  let stdinText = "";
  try {
    stdinText = readFileSync(0, "utf8");
  } catch {
    stdinText = "";
  }
  process.stdout.write(await hookOutput(stdinText));
  process.exitCode = 0;
}
