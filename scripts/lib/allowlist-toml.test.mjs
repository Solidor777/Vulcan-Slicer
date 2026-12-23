// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { parseAllowlistToml } from "./allowlist-toml.mjs";

test("reads [[allow]] tables of quoted values, skipping blank and comment lines", () => {
  const text = '# c\n\n[[allow]]\nfile = "a"\nitem = "b"\n[[allow]]\nfile = "c"\n';
  expect(parseAllowlistToml(text, "x.toml")).toEqual([{ file: "a", item: "b" }, { file: "c" }]);
});

test("a CRLF file parses like an LF file", () => {
  expect(parseAllowlistToml('[[allow]]\r\nfile = "a"\r\n', "x.toml")).toEqual([{ file: "a" }]);
});

test("an escaped quote and an escaped backslash are unescaped", () => {
  const text = '[[allow]]\nfile = "a"\ntext = "say \\"hi\\" and C:\\\\x"\n';
  expect(parseAllowlistToml(text, "x.toml")[0].text).toBe('say "hi" and C:\\x');
});

test("an unparseable line and a key before the first table throw with the line number", () => {
  expect(() => parseAllowlistToml("garbage\n", "x.toml")).toThrow(/^x\.toml:1: cannot parse/);
  expect(() => parseAllowlistToml('file = "a"\n', "x.toml")).toThrow(/^x\.toml:1: cannot parse/);
  expect(() => parseAllowlistToml("[[allow]]\nfile = a\n", "x.toml")).toThrow(/^x\.toml:2: cannot parse/);
});
