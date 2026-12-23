// SPDX-License-Identifier: GPL-3.0-only
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test, expect } from "vitest";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const rules = readFileSync(join(root, ".claude", "doc-truthfulness-rules.md"), "utf8");
const instructions = readFileSync(join(root, ".claude", "CLAUDE.md"), "utf8");

test("the project instruction file names the truthfulness rules file by path", () => {
  expect(instructions).toContain(".claude/doc-truthfulness-rules.md");
});

test("the rules file states the five rules as numbered headings", () => {
  const headings = rules.split("\n").filter((l) => /^## \d\./.test(l)).map((l) => l.replace(/\r$/, "").slice(3));
  expect(headings).toEqual([
    "1. A citation supports the claim as worded",
    "2. Verify non-obvious claims against the enforcing code",
    "3. Enumerate an absolute before writing it",
    "4. Re-check existing prose with the same skepticism as new text",
    "5. A passing presence gate is not evidence the documentation is correct",
  ]);
});

test("the rules file says agents receive it by path", () => {
  expect(rules).toMatch(/pass this file's path/i);
});
