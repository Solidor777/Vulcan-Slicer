// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { statSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { SCRATCH_ROOT, TEMP_ROOT, makeTempDir } from "./temp-dir.mjs";
import { scrubGitEnv } from "./run-git.mjs";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");

test("TEMP_ROOT is the temp folder at the repository root", () => {
  expect(TEMP_ROOT).toBe(join(REPO_ROOT, "temp"));
});
test("makeTempDir returns distinct absolute folders under SCRATCH_ROOT named after the label", () => {
  const a = makeTempDir("probe");
  const b = makeTempDir("probe");
  expect(a).not.toBe(b);
  expect(isAbsolute(a)).toBe(true);
  expect(SCRATCH_ROOT).toBe(join(TEMP_ROOT, "script-tests"));
  expect(relative(SCRATCH_ROOT, a).startsWith("probe-")).toBe(true);
  expect(statSync(a).isDirectory()).toBe(true);
});
test("makeTempDir refuses an empty label and a label holding a path separator", () => {
  expect(() => makeTempDir("")).toThrow(/label/);
  expect(() => makeTempDir("a/b")).toThrow(/label/);
  expect(() => makeTempDir("a\\b")).toThrow(/label/);
});
test("git ignores the temp folder", () => {
  const probe = spawnSync("git", ["check-ignore", "-q", "temp/probe"], { cwd: REPO_ROOT, env: scrubGitEnv() });
  expect(probe.status).toBe(0);
});
