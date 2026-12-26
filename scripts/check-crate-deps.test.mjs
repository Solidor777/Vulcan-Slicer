// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { isInterfaceToolkit, findToolkitViolations, findDirectionViolations, findUnlistedMembers, runGate, SELF_TEST_SPECIMENS, selfTestJudge, rulesetOf } from "./check-crate-deps.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

// Builds cargo-metadata-shaped JSON: package names, which of them are members, and edges by name.
const meta = (names, members, edges, kind = null) => ({
  packages: names.map((n) => ({ id: `${n} 0.1.0`, name: n })),
  workspace_members: members.map((n) => `${n} 0.1.0`),
  resolve: { nodes: names.map((n) => ({ id: `${n} 0.1.0`, deps: (edges[n] ?? []).map((d) => ({ pkg: `${d} 0.1.0`, dep_kinds: [{ kind }] })) })) },
});
const MEMBERS = ["vulcan-graph", "vulcan-render", "vulcan-ui", "vulcan"];
const ALL = ["vulcan-prof", "vulcan-task", "vulcan-geom", "vulcan-support", "vulcan-shape", "vulcan-io", "vulcan-graph", "vulcan-ops", "vulcan-resin", "vulcan-profile", "vulcan-cmd", "vulcan-mcp", "vulcan-render", "vulcan-ui", "vulcan"];

test("toolkit names are recognised and the GPU crates are not", () => {
  for (const n of ["egui", "egui_tiles", "egui-winit", "eframe", "winit", "sdl2"]) expect(isInterfaceToolkit(n)).toBe(true);
  for (const n of ["wgpu", "raw-window-handle", "eguiish", "glam"]) expect(isInterfaceToolkit(n)).toBe(false);
});

test("a clean graph has no toolkit violations", () => {
  const m = meta([...MEMBERS, "eframe", "wgpu"], MEMBERS, { "vulcan-ui": ["eframe", "vulcan-graph"], vulcan: ["vulcan-ui"], "vulcan-render": ["wgpu"] });
  expect(findToolkitViolations(m)).toEqual([]);
});

test("a direct toolkit dependency of an engine crate is reported", () => {
  const m = meta([...MEMBERS, "egui"], MEMBERS, { "vulcan-graph": ["egui"] });
  expect(findToolkitViolations(m)).toEqual([{ member: "vulcan-graph", chain: ["vulcan-graph", "egui"] }]);
});

test("a transitive toolkit dependency is reported with its shortest chain", () => {
  const m = meta([...MEMBERS, "helper", "deep", "winit"], MEMBERS, { "vulcan-render": ["helper", "deep"], helper: ["deep"], deep: ["winit"] });
  expect(findToolkitViolations(m)).toEqual([{ member: "vulcan-render", chain: ["vulcan-render", "deep", "winit"] }]);
});

test("an engine crate that depends on the interface crate is reported through it", () => {
  const m = meta([...MEMBERS, "eframe"], MEMBERS, { "vulcan-graph": ["vulcan-ui"], "vulcan-ui": ["eframe"] });
  expect(findToolkitViolations(m)).toEqual([{ member: "vulcan-graph", chain: ["vulcan-graph", "vulcan-ui", "eframe"] }]);
});

test("a dev-dependency edge counts for the toolkit rule", () => {
  const m = meta([...MEMBERS, "egui_kittest"], MEMBERS, { "vulcan-render": ["egui_kittest"] }, "dev");
  expect(findToolkitViolations(m)).toHaveLength(1);
});

test("edges the direction table allows pass", () => {
  const m = meta(ALL, ALL, { "vulcan-graph": ["vulcan-geom"], "vulcan-cmd": ["vulcan-geom", "vulcan-graph"], "vulcan-io": ["vulcan-geom"], "vulcan-ui": ["vulcan-cmd", "vulcan-render", "vulcan-graph"], vulcan: ["vulcan-ui"] });
  expect(findDirectionViolations(m)).toEqual([]);
  expect(findUnlistedMembers(m)).toEqual([]);
});

test("an edge against the direction is reported for any dependency kind", () => {
  const m = meta(ALL, ALL, { "vulcan-render": ["vulcan-cmd"], "vulcan-graph": ["vulcan-cmd"] }, "dev");
  expect(findDirectionViolations(m)).toEqual([{ from: "vulcan-graph", to: "vulcan-cmd" }, { from: "vulcan-render", to: "vulcan-cmd" }]);
});

test("the executable reaches the engine only through the interface crate", () => {
  const m = meta(ALL, ALL, { vulcan: ["vulcan-ui", "vulcan-graph"], "vulcan-ui": ["vulcan-graph"] });
  expect(findDirectionViolations(m)).toEqual([{ from: "vulcan", to: "vulcan-graph" }]);
});

test("every crate may use the recorder crate, and the recorder crate uses none of them", () => {
  const users = Object.fromEntries(ALL.filter((name) => name !== "vulcan-prof").map((name) => [name, ["vulcan-prof"]]));
  expect(findDirectionViolations(meta(ALL, ALL, users))).toEqual([]);
  const against = meta(ALL, ALL, { "vulcan-prof": ["vulcan-geom"] });
  expect(findDirectionViolations(against)).toEqual([{ from: "vulcan-prof", to: "vulcan-geom" }]);
});

test("the MCP crate reaches only the command crate, and the executable may use it", () => {
  const allowed = meta(ALL, ALL, { "vulcan-mcp": ["vulcan-cmd"], vulcan: ["vulcan-ui", "vulcan-mcp"] });
  expect(findDirectionViolations(allowed)).toEqual([]);
  const against = meta(ALL, ALL, { "vulcan-mcp": ["vulcan-graph"], "vulcan-ui": ["vulcan-mcp"] });
  expect(findDirectionViolations(against)).toEqual([{ from: "vulcan-mcp", to: "vulcan-graph" }, { from: "vulcan-ui", to: "vulcan-mcp" }]);
});

test("an edge to a third-party crate is not a workspace edge", () => {
  const m = meta([...ALL, "glam"], ALL, { "vulcan-geom": ["glam"] });
  expect(findDirectionViolations(m)).toEqual([]);
});

test("a workspace crate missing from the direction table is reported", () => {
  const m = meta([...ALL, "vulcan-extra"], [...ALL, "vulcan-extra"], { "vulcan-extra": ["vulcan-geom"] });
  expect(findUnlistedMembers(m)).toEqual(["vulcan-extra"]);
  expect(findDirectionViolations(m)).toEqual([]);
});

test("runGate returns 0 clean, 1 on any violation and 2 when cargo metadata fails or lists no members", () => {
  const io = (load, errors = []) => ({ loadMetadata: load, log: () => {}, error: (m) => errors.push(m) });
  expect(runGate(io(() => ({ ok: true, metadata: meta(MEMBERS, MEMBERS, {}) })))).toBe(0);
  expect(runGate(io(() => ({ ok: true, metadata: meta([...MEMBERS, "egui"], MEMBERS, { "vulcan-graph": ["egui"] }) })))).toBe(1);
  const direction = [];
  expect(runGate(io(() => ({ ok: true, metadata: meta(ALL, ALL, { "vulcan-graph": ["vulcan-cmd"] }) }), direction))).toBe(1);
  expect(direction.join("\n")).toContain("WORKSPACE DEPENDENCY AGAINST DIRECTION: vulcan-graph -> vulcan-cmd");
  const unlisted = [];
  expect(runGate(io(() => ({ ok: true, metadata: meta(["vulcan-extra"], ["vulcan-extra"], {}) }), unlisted))).toBe(1);
  expect(unlisted.join("\n")).toContain("UNLISTED WORKSPACE CRATE: vulcan-extra");
  const errors = [];
  expect(runGate(io(() => ({ ok: false, message: "no cargo" }), errors))).toBe(2);
  expect(errors.join("\n")).toMatch(/cargo metadata/);
  expect(runGate(io(() => ({ ok: true, metadata: meta([], [], {}) })))).toBe(2);
});

test("runGate prints a result line that counts the workspace members", () => {
  const logs = [];
  const code = runGate({ loadMetadata: () => ({ ok: true, metadata: meta(ALL, ALL, {}) }), log: (m) => logs.push(m), error: () => {} });
  expect(code).toBe(0);
  expect(logs.at(-1)).toMatch(/^lint:crate-deps: ruleset [0-9a-f]{8}; 15 file\(s\) scanned; 0 violation\(s\)$/);
});

test("self-test specimens are judged as labelled and cover both outcomes", () => {
  expect(selfTestFailures(SELF_TEST_SPECIMENS, selfTestJudge)).toEqual([]);
  expect(SELF_TEST_SPECIMENS.some((s) => s.finding)).toBe(true);
  expect(SELF_TEST_SPECIMENS.some((s) => !s.finding)).toBe(true);
});

test("rulesetOf is 8 hex characters", () => {
  expect(rulesetOf()).toMatch(/^[0-9a-f]{8}$/);
});
