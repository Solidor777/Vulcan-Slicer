// SPDX-License-Identifier: GPL-3.0-only
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test, expect } from "vitest";
import { addedText, hookOutput } from "../.claude/hooks/comment-meta-guard.mjs";
import { makeTempDir } from "./lib/temp-dir.mjs";

// Every added-text string below is a specimen whose exact wording is the thing under test. The
// repository scan reads this file like any other; the tracked exemption list covers it as a whole.

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const HOOK_PATH = join(ROOT, ".claude", "hooks", "comment-meta-guard.mjs");
const SETTINGS_PATH = join(ROOT, ".claude", "settings.json");

/** Runs the hook as the harness does: the payload on stdin, from the working directory `cwd`. */
const run = (payload, cwd) =>
  spawnSync(process.execPath, [HOOK_PATH], { cwd, input: JSON.stringify(payload), encoding: "utf8" });

const hit = { tool_name: "Edit", tool_input: { file_path: "src/server/src/lib.rs", new_string: "// Kept minimal for M8c-1.\n" } };

test("an Edit adding a work-item id to a Rust comment is denied with the offending line", () => {
  const r = run(hit, makeTempDir("guard-cwd"));
  expect(r.status).toBe(0);
  const out = JSON.parse(r.stdout);
  expect(out.hookSpecificOutput.hookEventName).toBe("PreToolUse");
  expect(out.hookSpecificOutput.permissionDecision).toBe("deny");
  expect(out.hookSpecificOutput.permissionDecisionReason).toContain("M8c-1");
});

test("the guard works when started from another working directory", () => {
  expect(run(hit, makeTempDir("guard-cwd")).stdout).not.toBe("");
});

test("a Write of clean comments prints nothing", () => {
  const p = { tool_name: "Write", tool_input: { file_path: "scripts/a.mjs", content: "// Uses a Set for O(1) lookups.\n" } };
  expect(run(p, makeTempDir("guard-cwd")).stdout).toBe("");
});

test("a ban inside a string literal is not denied at write time", () => {
  const p = { tool_name: "Edit", tool_input: { file_path: "scripts/a.mjs", new_string: 'const s = "previously";\n' } };
  expect(run(p, makeTempDir("guard-cwd")).stdout).toBe("");
});

test("a non-code file is not inspected", () => {
  const p = { tool_name: "Write", tool_input: { file_path: "docs/notes.md", content: "// Kept minimal for M8c-1.\n" } };
  expect(run(p, makeTempDir("guard-cwd")).stdout).toBe("");
});

test("a tool other than Edit and Write is ignored", () => {
  expect(addedText({ tool_name: "Read", tool_input: { file_path: "src/a.rs" } })).toBeNull();
});

test("addedText reads the new text of an Edit and the content of a Write", () => {
  expect(addedText(hit)).toEqual({ path: "src/server/src/lib.rs", text: "// Kept minimal for M8c-1.\n" });
  expect(addedText({ tool_name: "Write", tool_input: { file_path: "a.rs", content: "x" } })).toEqual({ path: "a.rs", text: "x" });
  expect(addedText({ tool_name: "Write", tool_input: { file_path: "a.rs" } })).toBeNull();
  expect(addedText(null)).toBeNull();
});

test("malformed input and a throwing scan fail open", async () => {
  expect(await hookOutput("not json")).toBe("");
  expect(await hookOutput(JSON.stringify(hit), () => { throw new Error("broken pattern file"); })).toBe("");
});

test("settings.json registers the guard for Edit and Write", () => {
  const s = JSON.parse(readFileSync(SETTINGS_PATH, "utf8"));
  const entry = s.hooks.PreToolUse.find((e) => e.hooks.some((h) => h.command.includes("comment-meta-guard.mjs")));
  expect(entry.matcher).toBe("Edit|Write");
});
