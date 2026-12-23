// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { spawnSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  scanText,
  scanPatch,
  scanCommitIdentity,
  SELF_TEST_SPECIMENS,
  selfTestJudge,
  rulesetOf,
} from "./check-identity.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";
import { makeTempDir } from "./lib/temp-dir.mjs";
import { scrubGitEnv } from "./lib/run-git.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./check-identity.mjs", import.meta.url));

// Built from parts: the identity checker flags these forms on any tracked line.
const WIN = (user) => ["C:", "\\Users\\", user].join("");
const WIN_FWD = (user) => ["C:/Users", "/", user, "/x"].join("");
const HOME = (user) => ["/ho", "me/", user].join("");
const MAIL = (user, domain) => [user, "@", domain].join("");
const TRAILER = ["Claude", "-Session: x"].join("");
const LINK = ["https://claude.ai/code/", "session_x"].join("");

const TEXT_SPECIMENS = [
  ["windows real user", `path ${WIN("realperson")} here`, ['local profile path "re***"']],
  ["windows placeholder user", WIN("winuser"), []],
  ["windows variable user", WIN("%USERNAME%"), []],
  ["windows short user", WIN("abc"), ['local profile path "***"']],
  ["forward-slash windows path", WIN_FWD("realperson"), ['local profile path "re***"', 'local profile path "re***"']],
  ["posix home real user", HOME("realperson"), ['local profile path "re***"']],
  ["posix home placeholder", HOME("runner"), []],
  ["address outside reserved domains", MAIL("dev", "corp-mail.com"), ['email address "de***@corp-mail.com"']],
  ["reserved test domain", MAIL("dev", "example.com"), []],
  ["noreply author", MAIL("123+login", "users.noreply.github.com"), []],
  ["vendor noreply", MAIL("noreply", "anthropic.com"), []],
  ["session trailer", TRAILER, ["account-linked session URL or trailer"]],
  ["session link", LINK, ["account-linked session URL or trailer"]],
  [
    "path and address together",
    `${WIN("realperson")} ${MAIL("dev", "corp-mail.com")}`,
    ['local profile path "re***"', 'email address "de***@corp-mail.com"'],
  ],
  ["plain text", "ordinary text", []],
];

test("self-test specimens are judged as labelled and cover both outcomes", () => {
  expect(selfTestFailures(SELF_TEST_SPECIMENS, selfTestJudge)).toEqual([]);
  expect(SELF_TEST_SPECIMENS.some((s) => s.finding)).toBe(true);
  expect(SELF_TEST_SPECIMENS.some((s) => !s.finding)).toBe(true);
});

test("rulesetOf is 8 hex characters", () => {
  expect(rulesetOf()).toMatch(/^[0-9a-f]{8}$/);
});

test.each(TEXT_SPECIMENS)("scanText verdict is unchanged: %s", (_label, text, expected) => {
  expect(scanText(text)).toEqual(expected);
});

test("a personal token passed in is flagged on a word boundary only", () => {
  const personal = [/(?<![A-Za-z0-9])zorbl(?![A-Za-z0-9])/i];
  expect(scanText("by Zorbl today", personal)).toHaveLength(1);
  expect(scanText("zorblx", personal)).toEqual([]);
});

test("scanCommitIdentity verdicts are unchanged", () => {
  const author = [];
  scanCommitIdentity(`Some Name <${MAIL("a", "corp-mail.com")}>`, "author", author);
  expect(author).toEqual(["author email is not a GitHub noreply address: a@***..."]);
  const committer = [];
  scanCommitIdentity(`Some Name <${MAIL("123+login", "users.noreply.github.com")}>`, "committer", committer);
  expect(committer).toEqual([]);
});

test("scanPatch attributes a hit to its commit, file and line", () => {
  const v = [];
  scanPatch(`@@COMMIT abcdef1234567\n+++ b/src/a.rs\n@@ -0,0 +4 @@\n+${WIN("realperson")}\n`, "range", v);
  expect(v).toEqual(['abcdef1 src/a.rs:4: local profile path "re***"']);
});

test("--message mode keeps its exit codes and output", () => {
  const dir = makeTempDir("identity-message");
  const run = (text) => {
    const file = join(dir, "msg.txt");
    writeFileSync(file, text);
    return spawnSync(process.execPath, [SCRIPT_PATH, "--message", file], {
      encoding: "utf8",
      env: { ...process.env, CI: "1" },
    });
  };
  const bad = run(`note ${WIN("realperson")}\n`);
  expect(bad.status).toBe(1);
  expect(bad.stderr).toContain('commit message contains local profile path "re***"');
  const good = run("ordinary subject\n");
  expect(good.status).toBe(0);
  expect(good.stdout).toMatch(/ruleset [0-9a-f]{8}/);
  expect(spawnSync(process.execPath, [SCRIPT_PATH], { encoding: "utf8" }).status).toBe(2);
});

test("--all mode passes in a repository with no commits", () => {
  const dir = makeTempDir("identity-unborn");
  expect(spawnSync("git", ["init", "-q"], { cwd: dir, encoding: "utf8", env: scrubGitEnv() }).status).toBe(0);
  const r = spawnSync(process.execPath, [SCRIPT_PATH, "--all"], {
    cwd: dir,
    encoding: "utf8",
    env: { ...process.env, CI: "1" },
  });
  expect(r.status).toBe(0);
  expect(r.stdout).toMatch(/0 violation/);
});
