// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { spawnSync } from "node:child_process";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { scanModuleDocs, runGate, SELF_TEST_SPECIMENS, selfTestJudge, rulesetOf } from "./check-module-docs.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./check-module-docs.mjs", import.meta.url));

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

test("a documented file-backed mod is a violation", () => {
  expect(scanModuleDocs("/// Summary.\npub mod audio;\n")).toEqual([{ line: 2, module: "audio", inline: false }]);
});

test("a documented inline mod is a violation and is reported as inline", () => {
  expect(scanModuleDocs("/// Summary.\nmod cap {\n}\n")).toEqual([{ line: 2, module: "cap", inline: true }]);
});

test("an inner-only mod passes", () => {
  expect(scanModuleDocs("pub mod audio;\n")).toEqual([]);
  expect(scanModuleDocs("mod cap {\n    //! Summary.\n}\n")).toEqual([]);
});

test("attributes, blank lines and plain comments between the doc and the mod do not hide it", () => {
  expect(scanModuleDocs("/// Summary.\n#[cfg(test)]\n\n// note\npub(crate) mod t;\n")).toEqual([{ line: 5, module: "t", inline: false }]);
  expect(scanModuleDocs("/// Summary.\n#[cfg_attr(\n    test,\n    allow(x)\n)]\nmod t;\n")).toEqual([{ line: 6, module: "t", inline: false }]);
});

test("block and attribute doc forms are violations", () => {
  expect(scanModuleDocs("/** Summary. */\nmod a;\n")).toEqual([{ line: 2, module: "a", inline: false }]);
  expect(scanModuleDocs("/**\n * Summary.\n */\nmod a;\n")).toEqual([{ line: 4, module: "a", inline: false }]);
  expect(scanModuleDocs('#[doc = "Summary."]\nmod a;\n')).toEqual([{ line: 2, module: "a", inline: false }]);
});

test("a doc on a non-mod item does not carry over to a later mod", () => {
  expect(scanModuleDocs("/// A function.\nfn f() {}\nmod a;\n")).toEqual([]);
  expect(scanModuleDocs("/// A struct.\npub struct S;\n\nmod a;\n")).toEqual([]);
});

test("a four-slash line and a plain comment are not docs", () => {
  expect(scanModuleDocs("//// not a doc\nmod a;\n")).toEqual([]);
  expect(scanModuleDocs("// plain\nmod a;\n")).toEqual([]);
});

test("a mod keyword inside an identifier is not a mod item", () => {
  expect(scanModuleDocs("/// Doc.\nfn module() {}\n")).toEqual([]);
});

test("a doc followed by a one-line attribute-plus-mod is a violation and is consumed there", () => {
  expect(scanModuleDocs("/// Summary.\n#[cfg(test)] mod t;\n")).toEqual([{ line: 2, module: "t", inline: false }]);
  expect(scanModuleDocs("/// Summary.\n#[cfg(test)] mod t {\n}\n")).toEqual([{ line: 2, module: "t", inline: true }]);
});

test("a pending doc is not carried past a one-line attribute-plus-mod to a later undocumented mod", () => {
  expect(scanModuleDocs("/// Summary.\n#[cfg(test)] mod t;\nmod later;\n")).toEqual([{ line: 2, module: "t", inline: false }]);
  expect(scanModuleDocs("/// A struct.\n#[derive(Debug)] struct S;\nmod later;\n")).toEqual([]);
});

test("a one-line doc attribute on the mod line is a violation", () => {
  expect(scanModuleDocs('#[doc = "Summary."] mod a;\n')).toEqual([{ line: 1, module: "a", inline: false }]);
  expect(scanModuleDocs('#[doc = "has ] in it"]\nmod a;\n')).toEqual([{ line: 2, module: "a", inline: false }]);
  expect(scanModuleDocs("#[cfg(test)] mod a;\n")).toEqual([]);
});

test("a plain block comment between a doc and its mod does not clear the doc", () => {
  expect(scanModuleDocs("/// Summary.\n/* plain */\nmod a;\n")).toEqual([{ line: 3, module: "a", inline: false }]);
  expect(scanModuleDocs("/// Summary.\n/* plain\n   more */\nmod a;\n")).toEqual([{ line: 4, module: "a", inline: false }]);
});

test("a triple-slash line inside a plain block comment is not a doc", () => {
  expect(scanModuleDocs("/*\n/// not a doc\n*/\nmod a;\n")).toEqual([]);
  expect(scanModuleDocs("/* /// not a doc */\nmod a;\n")).toEqual([]);
});

test("a closed block-doc opener on a line inside a plain block comment is not a doc", () => {
  expect(scanModuleDocs("/*\n/** x */\nmod a;\n*/\n")).toEqual([]);
});

test("a closed block-doc opener inside a plain block comment does not doc the mod after the comment", () => {
  expect(scanModuleDocs("/*\n/** x */\n*/\nmod a;\n")).toEqual([]);
});

test("an unclosed block-doc opener inside a plain block comment does not doc the mod after the comment", () => {
  expect(scanModuleDocs("/*\n/** x\n*/\nmod a;\n")).toEqual([]);
});

test("an outer block doc followed by code on its closing line is a violation", () => {
  expect(scanModuleDocs("/** Summary. */ mod a;\n")).toEqual([{ line: 1, module: "a", inline: false }]);
  expect(scanModuleDocs("/**/\nmod a;\n")).toEqual([]);
});

test("a block comment that opens with more than two stars is not a doc", () => {
  expect(scanModuleDocs("/*** banner ***/\nmod a;\n")).toEqual([]);
  expect(scanModuleDocs("/***/\nmod a;\n")).toEqual([]);
  expect(scanModuleDocs("/****/\nmod a;\n")).toEqual([]);
});

test("stated bound: a triple-slash line inside a multi-line raw string is read as a doc", () => {
  expect(scanModuleDocs('let s = r#"\n/// text\nmod a;\n"#;\n')).toEqual([{ line: 3, module: "a", inline: false }]);
});

function gate(files, listOk = true) {
  const logs = [];
  const errors = [];
  const code = runGate({
    listFiles: () => (listOk ? { ok: true, stdout: Object.keys(files).join("\0") } : { ok: false, message: "boom" }),
    readFile: (p) => files[p],
    log: (m) => logs.push(m),
    error: (m) => errors.push(m),
  });
  return { code, logs, errors };
}

test("the gate fails a documented mod fixture, names the rule, and passes inner-only", () => {
  const bad = gate({ "src/a/lib.rs": "/// Summary.\npub mod x;\n" });
  expect(bad.code).toBe(1);
  expect(bad.errors[0]).toContain("src/a/lib.rs:2");
  expect(bad.errors[0]).toContain("parent's scope");
  const inline = gate({ "src/a/lib.rs": "/// Summary.\nmod x {\n}\n" });
  expect(inline.code).toBe(1);
  expect(inline.errors[0]).toContain("inside the braces");
  const good = gate({ "src/a/lib.rs": "pub mod x;\n", "src/a/x.rs": "//! Summary.\n" });
  expect(good.code).toBe(0);
  expect(good.logs.at(-1)).toMatch(/^lint:module-docs: ruleset [0-9a-f]{8}; 2 file\(s\) scanned; 0 error\(s\)$/);
});

test("a tree with no Rust source is a checker failure, not a clean run", () => {
  const r = gate({});
  expect(r.code).toBe(2);
  expect(r.errors[0]).toContain("scanned no files");
});

test("an unlistable tree fails the gate", () => {
  const r = gate({}, false);
  expect(r.code).toBe(1);
  expect(r.errors[0]).toContain("boom");
});
