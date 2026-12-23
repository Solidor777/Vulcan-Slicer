// SPDX-License-Identifier: GPL-3.0-only
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test, expect } from "vitest";
import { PROVENANCE_FILE } from "./check-license-headers.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

test("LICENSE is the GNU Affero General Public License version 3", () => {
  const t = readFileSync(join(root, "LICENSE"), "utf8");
  expect(t.trimStart().startsWith("GNU AFFERO GENERAL PUBLIC LICENSE")).toBe(true);
  expect(t).toContain("Version 3, 19 November 2007");
  expect(t.trimEnd().endsWith("<https://www.gnu.org/licenses/>.")).toBe(true);
});

test("README states the licence and has an attribution section that links the provenance list", () => {
  const t = readFileSync(join(root, "README.md"), "utf8");
  expect(t).toContain("AGPL-3.0-only");
  expect(t).toMatch(/^## Licence\r?$/m);
  expect(t).toMatch(/^## Attribution\r?$/m);
  expect(t).toContain(PROVENANCE_FILE);
});

test("package.json declares the licence", () => {
  expect(JSON.parse(readFileSync(join(root, "package.json"), "utf8")).license).toBe("AGPL-3.0-only");
});
