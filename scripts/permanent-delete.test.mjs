// SPDX-License-Identifier: GPL-3.0-only
import { readFileSync } from "node:fs";
import { test, expect } from "vitest";
import { findPermanentDeletes } from "./lib/permanent-delete.mjs";
import { runGit } from "./lib/run-git.mjs";

const calls = (src) => findPermanentDeletes("x.mjs", src).map((f) => f.call);

test("named, aliased, default and namespace imports of fs are resolved", () => {
  expect(calls('import { rmSync } from "node:fs";\nrmSync("a");\n')).toEqual(["rmSync"]);
  expect(calls('import { rmSync as gone } from "fs";\ngone("a");\n')).toEqual(["rmSync"]);
  expect(calls('import fs from "node:fs";\nfs.unlinkSync("a");\n')).toEqual(["unlinkSync"]);
  expect(calls('import * as fs from "node:fs";\nfs.rmdirSync("a");\n')).toEqual(["rmdirSync"]);
});

test("promise forms are resolved", () => {
  expect(calls('import { rm } from "node:fs/promises";\nawait rm("a");\n')).toEqual(["rm"]);
  expect(calls('import fs from "node:fs";\nawait fs.promises.rm("a");\n')).toEqual(["rm"]);
  expect(calls('const { unlink } = await import("node:fs/promises");\nawait unlink("a");\n')).toEqual(["unlink"]);
  expect(calls('const { rmSync } = require("node:fs");\nrmSync("a");\n')).toEqual(["rmSync"]);
  expect(calls('import fs from "node:fs";\nfs["rmSync"]("a");\n')).toEqual(["rmSync"]);
});

test("a renamed destructuring and a promises binding are resolved", () => {
  expect(calls('const { rmSync: gone } = require("fs");\ngone("a");\n')).toEqual(["rmSync"]);
  expect(calls('import { promises } from "node:fs";\nawait promises.unlink("a");\n')).toEqual(["unlink"]);
  expect(calls('const fs = require("node:fs");\nfs.rmSync("a");\n')).toEqual(["rmSync"]);
});

test("a shell-out to a delete command is reported", () => {
  expect(calls('import { execSync } from "node:child_process";\nexecSync("rm -rf build");\n')).toEqual(["execSync"]);
  expect(calls('import { spawnSync } from "child_process";\nspawnSync("Remove-Item", ["x"]);\n')).toEqual(["spawnSync"]);
  expect(calls('import { execFileSync } from "node:child_process";\nexecFileSync("git", ["status"]);\n')).toEqual([]);
});

test("a delete command is recognised by its base name, without its extension", () => {
  expect(calls('import cp from "node:child_process";\ncp.spawnSync("/usr/bin/rm", ["x"]);\n')).toEqual(["spawnSync"]);
  expect(calls('import cp from "node:child_process";\ncp.execFileSync("DEL.EXE", ["x"]);\n')).toEqual(["execFileSync"]);
});

test("a first argument that is not a string literal is not reported", () => {
  expect(calls('import { execSync } from "node:child_process";\nconst c = "rm x";\nexecSync(c);\n')).toEqual([]);
});

test("an unrelated function that shares a name is not reported", () => {
  expect(calls("function rm(x) { return x; }\nrm(1);\n")).toEqual([]);
  expect(calls('import { readFileSync } from "node:fs";\nreadFileSync("a");\n')).toEqual([]);
  expect(calls("const list = []; list.rm();\n")).toEqual([]);
});

test("a name inside a comment or a string is not a call", () => {
  expect(calls('// rmSync("a")\nconst s = "unlinkSync(x)";\n')).toEqual([]);
});

test("a finding carries its 1-based line", () => {
  expect(findPermanentDeletes("x.mjs", 'import { rmSync } from "node:fs";\n\nrmSync("a");\n')[0].line).toBe(3);
});

test("no tracked script calls a permanent-delete API", () => {
  const listed = runGit(["ls-files", "-z"], "the tracked file list");
  expect(listed.ok).toBe(true);
  const scripts = listed.stdout.split("\0").filter((p) => /\.(mjs|cjs|js)$/.test(p));
  expect(scripts.length).toBeGreaterThan(0);
  const found = scripts.flatMap((p) => findPermanentDeletes(p, readFileSync(p, "utf8")).map((f) => `${p}:${f.line} ${f.call}`));
  expect(found, "Remove files through a recoverable-delete helper (the recycle bin), never a permanent delete. Add one helper under scripts/lib when a script first needs removal.").toEqual([]);
});
