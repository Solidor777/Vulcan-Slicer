// SPDX-License-Identifier: GPL-3.0-only
import { readFileSync } from "node:fs";
import { test, expect } from "vitest";
import {
  tagIsInUse,
  leaked,
  runGate,
  NAME_TAG,
  FILE_MARKER,
  TAG_SOURCE,
  SELF_TEST_SPECIMENS,
  selfTestJudge,
  rulesetOf,
} from "./check-profile-compiled-out.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

const bytes = (text) => Buffer.from(text, "utf8");

const TAGGING = `pub const NAME_TAG: &str = "${NAME_TAG}";\nconcat!("${NAME_TAG}", $name)\n`;

test("self-test specimens are judged as labelled and cover both outcomes", () => {
  expect(selfTestFailures(SELF_TEST_SPECIMENS, selfTestJudge)).toEqual([]);
  expect(SELF_TEST_SPECIMENS.some((s) => s.finding)).toBe(true);
  expect(SELF_TEST_SPECIMENS.some((s) => !s.finding)).toBe(true);
});

test("rulesetOf is 8 hex characters", () => {
  expect(rulesetOf()).toMatch(/^[0-9a-f]{8}$/);
});

test("the timer crate's source builds names with the tag this gate searches for", () => {
  expect(tagIsInUse(readFileSync(TAG_SOURCE, "utf8"))).toBe(true);
});

test("a source with another tag, or with the tag in only one of the two places, is not in use", () => {
  expect(tagIsInUse(TAGGING)).toBe(true);
  expect(tagIsInUse(TAGGING.replaceAll(NAME_TAG, "other:"))).toBe(false);
  expect(tagIsInUse(`pub const NAME_TAG: &str = "${NAME_TAG}";\nconcat!("other:", $name)\n`)).toBe(false);
  expect(tagIsInUse(`concat!("${NAME_TAG}", $name)\n`)).toBe(false);
});

test("a binary holding tagged names is a finding that lists each name once", () => {
  const binary = bytes(`\0${NAME_TAG}solver.step\0x${NAME_TAG}draw\0${NAME_TAG}draw\0`);
  expect(leaked(binary)).toEqual([`${NAME_TAG}solver.step`, `${NAME_TAG}draw`]);
});

test("a name without a dot is found by its tag", () => {
  expect(leaked(bytes(`the ${NAME_TAG}draw call`))).toEqual([`${NAME_TAG}draw`]);
});

test("a binary holding the names without the tag is clean", () => {
  expect(leaked(bytes("\0solver.step\0the draw call and the sim\0"))).toEqual([]);
});

test("the first line of a profile file in the binary is a finding", () => {
  expect(leaked(bytes(`xx${FILE_MARKER} 1\n`))).toEqual([FILE_MARKER]);
});

const io = (source, binary, sink = {}) => ({
  readSource: source,
  readBinary: binary,
  log: (m) => sink.logs?.push(m),
  error: (m) => sink.errors?.push(m),
});

test("runGate exits 0 for a clean binary and prints what it searched for", () => {
  const sink = { logs: [], errors: [] };
  expect(runGate(io(() => TAGGING, () => bytes("clean"), sink))).toBe(0);
  expect(sink.logs.at(-1)).toMatch(
    /^lint:profile-compiled-out: ruleset [0-9a-f]{8}; 1 file\(s\) scanned; the name tag and the profile file marker searched for; 0 found$/,
  );
});

test("runGate exits 1 and names each leaked name", () => {
  const sink = { logs: [], errors: [] };
  expect(runGate(io(() => TAGGING, () => bytes(`a ${NAME_TAG}solver.step b`), sink))).toBe(1);
  expect(sink.errors[0]).toContain(`${NAME_TAG}solver.step`);
});

test("runGate exits 2 when the source does not build names with the tag", () => {
  const sink = { logs: [], errors: [] };
  expect(runGate(io(() => "pub fn run() {}\n", () => bytes("clean"), sink))).toBe(2);
  expect(sink.errors.at(-1)).toContain("proves nothing");
});

test("runGate exits 2 when the source cannot be read", () => {
  const sink = { logs: [], errors: [] };
  const unreadable = () => { throw new Error("gone"); };
  expect(runGate(io(unreadable, () => bytes("clean"), sink))).toBe(2);
  expect(sink.errors.at(-1)).toContain(TAG_SOURCE);
});

test("a missing release binary fails with the path and the fix, not a stack trace", () => {
  const sink = { logs: [], errors: [] };
  const missing = () => { throw Object.assign(new Error("ENOENT: no such file"), { code: "ENOENT" }); };
  expect(runGate(io(() => TAGGING, missing, sink))).toBe(1);
  expect(sink.errors.at(-1)).toMatch(/target[/\\]release/);
  expect(sink.errors.at(-1)).toContain("cargo build --release");
  expect(sink.errors.at(-1)).not.toContain("ENOENT");
});
