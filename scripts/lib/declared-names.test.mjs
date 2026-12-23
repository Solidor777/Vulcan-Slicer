// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { DECLARATION_PATTERNS, declName, declaredNames } from "./declared-names.mjs";

test("every name declared on a code line is listed in order", () => {
  expect(declaredNames("pub fn a(b: u32) -> u32 { let mut c = 1; c }")).toEqual(["a", "c"]);
  expect(declaredNames("pub struct S { pub width_mm: f64 }")).toEqual(["S", "width_mm"]);
});

test("a line that declares nothing lists no name", () => {
  expect(declaredNames("render(frame);")).toEqual([]);
});

test("a Rust function declaration is named", () => {
  expect(declName("pub fn load_file(path: &str) {")).toBe("load_file");
});

test("a JavaScript constant declaration is named", () => {
  expect(declName("export const parse = () => {")).toBe("parse");
});

test("a comment, an attribute and a blank line name nothing", () => {
  expect(declName("// fn commented()")).toBeNull();
  expect(declName("#[derive(Debug)]")).toBeNull();
  expect(declName("")).toBeNull();
});

test("a class member is named by the loose member form", () => {
  expect(declName("  render(ctx) {")).toBe("render");
});

test("four declaration forms are exported", () => {
  expect(DECLARATION_PATTERNS).toHaveLength(4);
});
