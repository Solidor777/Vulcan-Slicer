// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { spawnSync } from "node:child_process";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { isScanned, scanDebugCode, SELF_TEST_SPECIMENS, selfTestJudge, rulesetOf } from "./check-debug-code.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./check-debug-code.mjs", import.meta.url));

const kinds = (path, text) => scanDebugCode(path, text).findings.map((f) => f.kind);

test("dbg! is flagged in Rust, including inside test files", () => {
  expect(kinds("src/a.rs", "fn f() { dbg!(x); }")).toEqual(["dbg! instrumentation"]);
  expect(kinds("src/server/src/tests.rs", "dbg!(x);")).toEqual(["dbg! instrumentation"]);
});

test("print macros are flagged outside test files and allowed inside them", () => {
  expect(kinds("src/a.rs", 'println!("x");')).toEqual(["print macro outside tests"]);
  expect(kinds("src/a.rs", 'eprintln!("x");')).toEqual(["print macro outside tests"]);
  expect(kinds("src/a/tests.rs", 'println!("x");')).toEqual([]);
  expect(kinds("src/a/tests/case.rs", 'println!("x");')).toEqual([]);
});

test("leveled and compiled-out diagnostics are left alone", () => {
  expect(kinds("src/a.rs", 'tracing::debug!(?user, "resolving");')).toEqual([]);
  expect(kinds("src/a.rs", 'debug_assert!(ok, "invariant");')).toEqual([]);
  expect(kinds("src/a.rs", "#[cfg(debug_assertions)]\nfn probe() {}")).toEqual([]);
});

test("console logging and debugger are flagged in client sources", () => {
  expect(kinds("src/c.ts", 'console.log("op", op);')).toEqual(["console logging"]);
  expect(kinds("src/c.ts", "function f() {\n  debugger;\n}")).toEqual(["debugger statement"]);
  expect(kinds("src/c.ts", 'logger.debug("op", op);')).toEqual([]);
});

test("a print or console call inside a comment is not instrumentation", () => {
  expect(kinds("src/a.rs", '// println!("x") shows the format')).toEqual([]);
  expect(kinds("src/c.ts", "// console.log is banned here")).toEqual([]);
});

test("commented-out statements and calls are flagged; prose and doc comments are not", () => {
  expect(kinds("src/a.rs", "// let x = compute();")).toEqual(["commented-out code"]);
  expect(kinds("src/a.rs", "// render(frame);")).toEqual(["commented-out code"]);
  expect(kinds("src/a.rs", "// if ready {")).toEqual(["commented-out code"]);
  expect(kinds("src/a.rs", "// Sorts passes by material to minimise state changes.")).toEqual([]);
  expect(kinds("src/a.rs", "/// let x = compute();")).toEqual([]);
  expect(kinds("src/a.rs", "//! use crate::x;")).toEqual([]);
});

test("a print macro outside tests is reported on every line that holds one", () => {
  const r = scanDebugCode("src/a.rs", 'println!("a");\nprintln!("b");');
  expect(r.findings.map((f) => f.line)).toEqual([1, 2]);
});

test("the scan reads Rust and script files under src and tools, and nothing else", () => {
  expect(isScanned("src/a.rs")).toBe(true);
  expect(isScanned("src\\ui\\c.ts")).toBe(true);
  expect(isScanned("tools/viewer/view.js")).toBe(true);
  expect(isScanned("tools/viewer/index.html")).toBe(false);
  expect(isScanned("scripts/check-debug-code.mjs")).toBe(false);
  expect(isScanned("tools-extra/a.js")).toBe(false);
});

test("console logging is flagged in a page script under tools", () => {
  expect(kinds("tools/viewer/view.js", "console.log(profile);")).toEqual(["console logging"]);
});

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

test("findings carry 1-based line numbers", () => {
  expect(scanDebugCode("src/a.rs", "fn f() {}\n\ndbg!(x);").findings[0].line).toBe(3);
});
