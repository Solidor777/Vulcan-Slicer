// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import {
  scanPrivacy,
  trackedAgentFiles,
  EXCLUDED_FILES,
  SELF_TEST_SPECIMENS,
  selfTestJudge,
  rulesetOf,
} from "./check-tracked-settings-privacy.mjs";
import { spawnSync } from "node:child_process";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { selfTestFailures } from "./lib/checker-harness.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./check-tracked-settings-privacy.mjs", import.meta.url));

test("self-test specimens are judged as labelled and cover both outcomes", () => {
  expect(selfTestFailures(SELF_TEST_SPECIMENS, selfTestJudge)).toEqual([]);
  expect(SELF_TEST_SPECIMENS.some((s) => s.finding)).toBe(true);
  expect(SELF_TEST_SPECIMENS.some((s) => !s.finding)).toBe(true);
});

test("rulesetOf is 8 hex characters", () => {
  expect(rulesetOf()).toMatch(/^[0-9a-f]{8}$/);
});

test("running the checker prints its ruleset id beside the result", () => {
  const r = spawnSync(process.execPath, [SCRIPT_PATH], { encoding: "utf8" });
  expect(r.status).not.toBe(2);
  expect(`${r.stdout}${r.stderr}`).toMatch(/ruleset [0-9a-f]{8}/);
});

test("an absolute Windows user path is a violation", () => {
  const f = scanPrivacy('{"a":"C:\\\\Users\\\\user\\\\notes.txt"}');
  expect(f.map((x) => x.kind)).toEqual(["user path"]);
});

test("absolute unix home paths are violations", () => {
  expect(scanPrivacy('{"a":"/home/user/x"}')[0].kind).toBe("user path");
  expect(scanPrivacy('{"a":"/Users/user/x"}')[0].kind).toBe("user path");
});

test("an address is a violation", () => {
  expect(scanPrivacy('{"a":"someone@example.com"}')[0].kind).toBe("address");
});

test("a credential-shaped value is a violation, quoted key or bare", () => {
  expect(scanPrivacy('{"api_key":"abcdefgh12345678"}')[0].kind).toBe("credential");
  expect(scanPrivacy('{"token": "abcdefgh12345678"}')[0].kind).toBe("credential");
  expect(scanPrivacy('token = "abcdefgh12345678"')[0].kind).toBe("credential");
});

test("the portable forms the tracked files actually use are clean", () => {
  expect(scanPrivacy('{"command":"[ -f \\"$CLAUDE_PROJECT_DIR/graphify-out/graph.json\\" ]"}')).toEqual([]);
  expect(scanPrivacy('{"deny":["Bash(rm *)","PowerShell(Remove-Item *)"]}')).toEqual([]);
  expect(scanPrivacy('path = "src/server/src/data/sqlite.rs"')).toEqual([]);
  expect(scanPrivacy("example-plugin@skills-dir")).toEqual([]);
});

test("the line number of each finding is reported", () => {
  expect(scanPrivacy('{\n"a":1,\n"b":"/home/user/x"\n}')[0].line).toBe(3);
});

test("markdown fenced blocks are counter-example territory and are not scanned", () => {
  const md = 'Never do this:\n\n```javascript\nconst k = "sk-proj-9876543210abcdef";\n```\n';
  expect(scanPrivacy(md, { markdown: true })).toEqual([]);
});

test("markdown prose outside a fence is still scanned", () => {
  const md = "Contact someone@example.com about it.\n\n```\nfree text\n```\n";
  expect(scanPrivacy(md, { markdown: true }).map((f) => f.kind)).toEqual(["address"]);
});

test("the corpus is enumerated from git, not hardcoded", () => {
  const files = trackedAgentFiles();
  // Every tracked file under .claude/ is either scanned or excluded by name; none is invisible.
  expect(files).toContain(".claude/CLAUDE.md");
  expect(files.length).toBeGreaterThan(1);
  for (const f of files) expect(EXCLUDED_FILES.has(f)).toBe(false);
});
