// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { rulesetId, selfTestFailures, runSelfTest, requireScanned, resultLine } from "./checker-harness.mjs";

const specimens = [
  { label: "banned", input: 1, finding: true },
  { label: "clean", input: 2, finding: false },
];

test("rulesetId is 8 lowercase hex characters", () => {
  expect(rulesetId("a", /b/i, 3)).toMatch(/^[0-9a-f]{8}$/);
});
test("rulesetId ignores line-ending differences in a source string", () => {
  expect(rulesetId("a\nb")).toBe(rulesetId("a\r\nb"));
});
test("rulesetId hashes a function by its source", () => {
  expect(rulesetId(() => 1)).not.toBe(rulesetId(() => 2));
});
test("rulesetId changes with a pattern, a flag, an added part and a reordering", () => {
  expect(rulesetId(/a/)).not.toBe(rulesetId(/b/));
  expect(rulesetId(/a/)).not.toBe(rulesetId(/a/i));
  expect(rulesetId("x")).not.toBe(rulesetId("x", "y"));
  expect(rulesetId("x", "y")).not.toBe(rulesetId("y", "x"));
});
test("rulesetId hashes a Set independently of insertion order", () => {
  expect(rulesetId(new Set(["a", "b"]))).toBe(rulesetId(new Set(["b", "a"])));
});
test("selfTestFailures names each misjudged specimen", () => {
  expect(selfTestFailures(specimens, (n) => n === 1)).toEqual([]);
  expect(selfTestFailures(specimens, () => false)).toEqual(["banned: expected a finding, got none"]);
  expect(selfTestFailures(specimens, () => true)).toEqual(["clean: expected no finding, got one"]);
});
test("runSelfTest exits 2 and prints the failure when a specimen is misjudged", () => {
  const out = [];
  let code = null;
  runSelfTest("lint:x", specimens, () => false, { error: (m) => out.push(m), exit: (c) => { code = c; } });
  expect(code).toBe(2);
  expect(out.join("\n")).toContain("lint:x");
  expect(out.join("\n")).toContain("banned: expected a finding, got none");
});
test("runSelfTest stays silent when every specimen is judged as labelled", () => {
  let code = null;
  runSelfTest("lint:x", specimens, (n) => n === 1, { error: () => {}, exit: (c) => { code = c; } });
  expect(code).toBeNull();
});
test("requireScanned exits 2 for zero and not for a positive count", () => {
  let code = null;
  requireScanned("lint:x", 0, { error: () => {}, exit: (c) => { code = c; } });
  expect(code).toBe(2);
  code = null;
  requireScanned("lint:x", 3, { error: () => {}, exit: (c) => { code = c; } });
  expect(code).toBeNull();
});
test("resultLine puts the ruleset id and scanned count before the detail", () => {
  expect(resultLine("lint:x", { ruleset: "0123abcd", scanned: 7, detail: "0 error(s)" })).toBe(
    "lint:x: ruleset 0123abcd; 7 file(s) scanned; 0 error(s)",
  );
});
