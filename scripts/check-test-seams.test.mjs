// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { spawnSync } from "node:child_process";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { TEST_SEAM_NAME, scanTestSeams, runGate, SELF_TEST_SPECIMENS, selfTestJudge, rulesetOf } from "./check-test-seams.mjs";
import { RUST_TEST_PATH, isRustTestPath } from "./lib/gate-corpus.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./check-test-seams.mjs", import.meta.url));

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

const names = (path, text) => scanTestSeams(path, text).map((f) => f.name);

test("a public function named like a test helper is reported with its line", () => {
  expect(scanTestSeams("src/a/lib.rs", "\npub fn test_roundtrip() {}\n")).toEqual([{ line: 2, name: "test_roundtrip" }]);
});

test("the for_test, for_tests and for_testing suffixes are reported", () => {
  expect(names("src/a/lib.rs", "pub fn load_for_test() {}\npub fn build_for_tests() {}\npub fn x_for_testing() {}\n")).toEqual(["load_for_test", "build_for_tests", "x_for_testing"]);
});

test("restricted visibility and fields are public items too", () => {
  expect(names("src/a/lib.rs", "pub(crate) fn make_for_test() {}\npub struct S { pub test_mode: bool }\n")).toEqual(["make_for_test", "test_mode"]);
});

test("every public item kind is read, with its modifiers", () => {
  const text = "pub const fn test_a() {}\npub async unsafe fn test_b() {}\npub static mut test_c: u8 = 0;\npub mod test_d {}\npub type test_e = u8;\n";
  expect(names("src/a/lib.rs", text)).toEqual(["test_a", "test_b", "test_c", "test_d", "test_e"]);
});

test("a private item and a name that merely contains test are not reported", () => {
  expect(names("src/a/lib.rs", "fn test_roundtrip() {}\npub fn attest_signature() {}\npub fn contest() {}\n")).toEqual([]);
});

test("an item under cfg(test) is not reported, nor is the body of a cfg(test) module", () => {
  const text = "#[cfg(test)]\npub fn test_a() {}\n#[cfg(test)]\nmod m {\n    pub fn helper_for_test() {\n        let s = \"}\";\n    }\n}\npub fn after_for_test() {}\n";
  expect(scanTestSeams("src/a/lib.rs", text)).toEqual([{ line: 9, name: "after_for_test" }]);
});

test("cfg(test) covers an item on its own line, a multi-line signature and a field", () => {
  expect(names("src/a/lib.rs", "#[cfg(test)] pub fn test_a() {}\npub fn test_b() {}\n")).toEqual(["test_b"]);
  expect(names("src/a/lib.rs", "#[cfg(test)]\npub fn test_a(\n    x: u8,\n) {\n}\npub fn test_b() {}\n")).toEqual(["test_b"]);
  expect(names("src/a/lib.rs", "pub struct S {\n    #[cfg(test)]\n    pub test_mode: bool,\n    pub test_flag: bool,\n}\n")).toEqual(["test_flag"]);
  expect(names("src/a/lib.rs", "#[cfg(test)]\n#[derive(Debug)]\npub struct x_for_test;\npub fn test_b() {}\n")).toEqual(["test_b"]);
});

test("a cfg that includes a shipping configuration is not test-only", () => {
  expect(names("src/a/lib.rs", '#[cfg(any(test, feature = "x"))]\npub fn test_a() {}\n')).toEqual(["test_a"]);
});

test("comments and string literals never match", () => {
  expect(names("src/a/lib.rs", '// pub fn test_x() {}\nlet s = "pub fn test_y()";\n')).toEqual([]);
});

test("a file on a test path is skipped", () => {
  expect(names("src/server/src/tests.rs", "pub fn test_x() {}\n")).toEqual([]);
  expect(names("src/a/tests/case.rs", "pub fn test_x() {}\n")).toEqual([]);
});

test("isRustTestPath reads either separator", () => {
  expect(isRustTestPath("src\\a\\tests\\case.rs")).toBe(true);
  expect(isRustTestPath("src/a/lib.rs")).toBe(false);
  expect(RUST_TEST_PATH.test("src/a/curve_tests.rs")).toBe(true);
});

test("CRLF text gives the same result", () => {
  expect(names("src/a/lib.rs", "pub fn test_roundtrip() {}\r\n")).toEqual(["test_roundtrip"]);
});

test("the seam name pattern is exported", () => {
  expect(TEST_SEAM_NAME.test("test_x")).toBe(true);
  expect(TEST_SEAM_NAME.test("latest_value")).toBe(false);
});

test("runGate exits 2 for zero files and for an unreadable tracked file, and 1 for a finding", () => {
  const io = (files, read) => ({ listFiles: () => ({ ok: true, stdout: files.join("\0") }), readFile: read, log: () => {}, error: () => {} });
  expect(runGate(io([], () => ""))).toBe(2);
  expect(runGate(io(["src/a.rs"], () => { throw Object.assign(new Error("gone"), { code: "ENOENT" }); }))).toBe(2);
  expect(runGate(io(["src/a.rs"], () => "pub fn test_x() {}\n"))).toBe(1);
  expect(runGate(io(["src/a.rs"], () => "pub fn run() {}\n"))).toBe(0);
});

test("runGate exits 2 for a git failure and names an unreadable path", () => {
  const errors = [];
  const base = { log: () => {}, error: (m) => errors.push(m) };
  expect(runGate({ ...base, listFiles: () => ({ ok: false, message: "boom" }), readFile: () => "" })).toBe(2);
  expect(errors.at(-1)).toContain("boom");
  const unreadable = { ...base, listFiles: () => ({ ok: true, stdout: "src/a.rs" }), readFile: () => { throw new Error("gone"); } };
  expect(runGate(unreadable)).toBe(2);
  expect(errors.at(-1)).toContain("src/a.rs");
});

test("runGate prints a result line with the ruleset and names each finding", () => {
  const logs = [];
  const errors = [];
  const code = runGate({
    listFiles: () => ({ ok: true, stdout: "src/a.rs\0src/b.rs" }),
    readFile: (p) => (p === "src/a.rs" ? "pub fn test_x() {}\n" : "pub fn run() {}\n"),
    log: (m) => logs.push(m),
    error: (m) => errors.push(m),
  });
  expect(code).toBe(1);
  expect(errors[0]).toContain("src/a.rs:1");
  expect(errors[0]).toContain("test_x");
  expect(logs.at(-1)).toMatch(/^lint:test-seams: ruleset [0-9a-f]{8}; 2 file\(s\) scanned; 1 error\(s\)$/);
});
