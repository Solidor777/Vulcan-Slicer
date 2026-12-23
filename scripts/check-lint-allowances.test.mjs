// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { spawnSync } from "node:child_process";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  scanSuppressions,
  scanManifest,
  evaluateAllowances,
  itemOf,
  SUPPRESSIONS,
  MANIFESTS,
  SELF_TEST_SPECIMENS,
  selfTestJudge,
  rulesetOf,
} from "./check-lint-allowances.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./check-lint-allowances.mjs", import.meta.url));

const ALLOW = "#[allow(";
// Built from parts: the suppression scan matches an ESLint directive on any line of a script.
const ESLINT = ["eslint", "-disable-next-line"].join("");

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

test("a Rust allow attribute is reported with its item and lint", () => {
  const { hits } = scanSuppressions("src/a.rs", `${ALLOW}dead_code)]\nfn unused() {}\n`);
  expect(hits.map((h) => [h.item, h.lint])).toEqual([["unused", "dead_code"]]);
});

test("a grouped attribute yields one hit per lint", () => {
  const { hits } = scanSuppressions("src/a.rs", `${ALLOW}clippy::too_many_arguments, dead_code)]\nfn f() {}\n`);
  expect(hits.map((h) => h.lint)).toEqual(["clippy::too_many_arguments", "dead_code"]);
});

test("an expect attribute is a suppression too", () => {
  expect(scanSuppressions("src/a.rs", "#[expect(dead_code)]\nfn f() {}\n").hits).toHaveLength(1);
});

test("a module-level attribute names the module as its item", () => {
  expect(scanSuppressions("src/a.rs", "#![allow(unused)]\n").hits[0].item).toBe("<module>");
});

test("an attribute quoted in a doc comment is not a suppression", () => {
  expect(scanSuppressions("src/a.rs", `/// ${ALLOW}dead_code)]\nfn f() {}\n`).hits).toEqual([]);
});

test("an eslint directive and a ts-ignore are reported by their specific rule", () => {
  expect(scanSuppressions("scripts/a.mjs", `// ${ESLINT} no-console\nconsole.log(1);\n`).hits[0].lint).toBe("no-console");
  expect(scanSuppressions("src/a.ts", "// @ts-ignore\nconst x = 1;\n").hits[0].lint).toBe("@ts-ignore");
});

test("a file extension with no suppression form is not scanned", () => {
  expect(scanSuppressions("README.md", `${ALLOW}dead_code)]`).hits).toEqual([]);
});

test("a suppression with no declaration near it is keyed on the file", () => {
  expect(itemOf(["// @ts-ignore", "1 + 1;"], 0)).toBe("<file>");
});

test("the suppression forms and the manifest list are exported", () => {
  expect(SUPPRESSIONS.map((s) => s.name)).toEqual(["rust", "eslint", "typescript"]);
  expect(MANIFESTS).toContain("Cargo.toml");
});

test("evaluateAllowances flags unlisted, stale, unreasoned and incomplete entries", () => {
  const hit = { file: "src/a.rs", item: "f", lint: "dead_code", line: 1, text: "" };
  expect(evaluateAllowances({ hits: [hit], allow: [], lowered: [] }).unlisted).toHaveLength(1);
  const entry = { file: "src/a.rs", item: "f", lint: "dead_code", reason: "r" };
  expect(evaluateAllowances({ hits: [hit], allow: [entry], lowered: [] }).unlisted).toHaveLength(0);
  expect(evaluateAllowances({ hits: [], allow: [entry], lowered: [] }).stale).toHaveLength(1);
  expect(evaluateAllowances({ hits: [hit], allow: [{ ...entry, reason: " " }], lowered: [] }).unreasoned).toHaveLength(1);
  expect(evaluateAllowances({ hits: [], allow: [{ file: "x" }], lowered: [] }).malformed).toHaveLength(1);
});

test("scanManifest flags a lint table and a disabled rule", () => {
  expect(scanManifest("Cargo.toml", '[lints.rust]\nunused = "allow"\n')).toHaveLength(1);
  expect(scanManifest("eslint.config.js", '  "no-console": "off",\n')).toHaveLength(1);
  expect(scanManifest("Cargo.toml", "[workspace]\n")).toEqual([]);
  expect(scanManifest("clippy.toml", "")).toHaveLength(1);
});
