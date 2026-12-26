// SPDX-License-Identifier: GPL-3.0-only
// Fails when the resolved crate graph breaks one of the two dependency rules of the workspace.
//
// Toolkit rule: only the interface crates reach egui, eframe or a windowing crate. The engine runs
// headless (tests, batch runs and a server build have no window), so an engine crate that pulls in
// the toolkit cannot be built or run without one. Transitive edges count: a toolkit crate that
// arrives through a third-party crate links into the engine just the same.
//
// Direction rule: a workspace crate depends directly only on the workspace crates its row of
// ALLOWED_WORKSPACE_DEPS lists. Workspace edges point one way, so a lower crate never needs a
// higher one to build. The table governs direct edges; reaching a crate through an allowed crate
// is expected. A workspace member with no row fails, so a new crate cannot skip the rule.
//
// Both rules read `cargo metadata`'s resolved graph, and both count every dependency kind (normal,
// build and dev): a dev-dependency still compiles into the crate's test build.

import { spawnSync } from "node:child_process";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";
import { resultLine, rulesetId, runSelfTest } from "./lib/checker-harness.mjs";

const CHECKER = "lint:crate-deps";

/** The workspace crates allowed to depend on the interface toolkit. */
export const INTERFACE_CRATES = ["vulcan-ui", "vulcan"];

/** Windowing and application-shell crates, beside egui and every crate named `egui_*` or `egui-*`. */
export const TOOLKIT_CRATES = ["eframe", "winit", "glutin", "glutin-winit", "glfw", "sdl2", "sdl3", "tao", "baseview"];

/** For each workspace crate, the workspace crates it may depend on directly. */
export const ALLOWED_WORKSPACE_DEPS = Object.freeze({
  "vulcan-prof": [],
  "vulcan-task": ["vulcan-prof"],
  "vulcan-geom": ["vulcan-prof", "vulcan-task"],
  "vulcan-support": ["vulcan-prof", "vulcan-task", "vulcan-geom"],
  "vulcan-shape": ["vulcan-prof", "vulcan-task", "vulcan-geom"],
  "vulcan-io": ["vulcan-prof", "vulcan-geom", "vulcan-task"],
  "vulcan-graph": ["vulcan-prof", "vulcan-io", "vulcan-geom", "vulcan-task", "vulcan-support"],
  "vulcan-ops": ["vulcan-prof", "vulcan-graph", "vulcan-io", "vulcan-geom", "vulcan-profile", "vulcan-support", "vulcan-shape", "vulcan-task"],
  "vulcan-resin": ["vulcan-prof", "vulcan-task", "vulcan-geom", "vulcan-io"],
  "vulcan-profile": ["vulcan-prof", "vulcan-graph", "vulcan-io"],
  "vulcan-cmd": ["vulcan-prof", "vulcan-ops", "vulcan-resin", "vulcan-profile", "vulcan-graph", "vulcan-io", "vulcan-geom", "vulcan-task", "vulcan-support", "vulcan-shape"],
  "vulcan-mcp": ["vulcan-prof", "vulcan-cmd"],
  "vulcan-render": ["vulcan-prof", "vulcan-geom", "vulcan-task"],
  "vulcan-ui": ["vulcan-prof", "vulcan-cmd", "vulcan-profile", "vulcan-render", "vulcan-graph", "vulcan-geom", "vulcan-task", "vulcan-support"],
  vulcan: ["vulcan-prof", "vulcan-ui", "vulcan-mcp", "vulcan-cmd"],
});

/**
 * Whether a crate name belongs to the interface toolkit.
 * @param {string} name - a package name.
 * @returns {boolean} true for a name in `TOOLKIT_CRATES`, for `egui`, and for `egui_*` or `egui-*`.
 *
 * @example isInterfaceToolkit("egui_tiles") // true
 */
export function isInterfaceToolkit(name) {
  return TOOLKIT_CRATES.includes(name) || name === "egui" || name.startsWith("egui_") || name.startsWith("egui-");
}

/**
 * Indexes the parts of `cargo metadata` output the finders read.
 * @param {object} metadata - parsed `cargo metadata --format-version 1` output.
 * @returns {{nameOf: Map<string, string>, depsOf: Map<string, string[]>, memberIds: string[]}} package
 * name by id, direct dependency ids by id (every dependency kind), and the workspace member ids.
 */
function indexGraph(metadata) {
  const nameOf = new Map((metadata.packages ?? []).map((p) => [p.id, p.name]));
  const depsOf = new Map((metadata.resolve?.nodes ?? []).map((n) => [n.id, (n.deps ?? []).map((d) => d.pkg)]));
  return { nameOf, depsOf, memberIds: metadata.workspace_members ?? [] };
}

/** Orders two strings by code unit, so output does not depend on the locale. */
const byText = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

/**
 * Every toolkit crate an engine crate reaches, with a shortest path to it.
 * @param {object} metadata - parsed `cargo metadata` output.
 * @returns {Array<{member: string, chain: string[]}>} one entry per pair of engine member and
 * toolkit crate; `chain` holds package names from the member to the toolkit crate. The walk does
 * not continue past a toolkit crate: what lies behind it is reached only because of it. Sorted by
 * member, then by the toolkit crate.
 *
 * @example findToolkitViolations(metadata) // [{ member: "vulcan-graph", chain: ["vulcan-graph", "egui"] }]
 */
export function findToolkitViolations(metadata) {
  const { nameOf, depsOf, memberIds } = indexGraph(metadata);
  const found = [];
  for (const start of memberIds) {
    const member = nameOf.get(start) ?? start;
    if (INTERFACE_CRATES.includes(member)) continue;
    // Breadth-first, so the first path that reaches a crate is a shortest one.
    const cameFrom = new Map([[start, null]]);
    const queue = [start];
    for (let head = 0; head < queue.length; head++) {
      const id = queue[head];
      for (const dep of depsOf.get(id) ?? []) {
        if (cameFrom.has(dep)) continue;
        cameFrom.set(dep, id);
        if (!isInterfaceToolkit(nameOf.get(dep) ?? "")) {
          queue.push(dep);
          continue;
        }
        const chain = [];
        for (let at = dep; at !== null; at = cameFrom.get(at)) chain.unshift(nameOf.get(at) ?? at);
        found.push({ member, chain });
      }
    }
  }
  return found.sort((a, b) => byText(a.member, b.member) || byText(a.chain.at(-1), b.chain.at(-1)));
}

/**
 * Every direct workspace edge the direction table does not allow.
 * @param {object} metadata - parsed `cargo metadata` output.
 * @returns {Array<{from: string, to: string}>} one entry per edge from a listed workspace member to
 * a workspace member outside its row; edges to third-party packages are ignored. Sorted by `from`,
 * then `to`.
 *
 * @example findDirectionViolations(metadata) // [{ from: "vulcan-graph", to: "vulcan-cmd" }]
 */
export function findDirectionViolations(metadata) {
  const { nameOf, depsOf, memberIds } = indexGraph(metadata);
  const members = new Set(memberIds);
  const found = [];
  for (const id of memberIds) {
    const from = nameOf.get(id) ?? id;
    const allowed = ALLOWED_WORKSPACE_DEPS[from];
    if (!Object.hasOwn(ALLOWED_WORKSPACE_DEPS, from)) continue;
    const seen = new Set();
    for (const dep of depsOf.get(id) ?? []) {
      if (!members.has(dep) || seen.has(dep)) continue;
      seen.add(dep);
      const to = nameOf.get(dep) ?? dep;
      if (!allowed.includes(to)) found.push({ from, to });
    }
  }
  return found.sort((a, b) => byText(a.from, b.from) || byText(a.to, b.to));
}

/**
 * The workspace members the direction table has no row for.
 * @param {object} metadata - parsed `cargo metadata` output.
 * @returns {string[]} their names, sorted.
 *
 * @example findUnlistedMembers(metadata) // ["vulcan-extra"]
 */
export function findUnlistedMembers(metadata) {
  const { nameOf, memberIds } = indexGraph(metadata);
  return memberIds
    .map((id) => nameOf.get(id) ?? id)
    .filter((name) => !Object.hasOwn(ALLOWED_WORKSPACE_DEPS, name))
    .sort(byText);
}

/** Builds metadata in the shape `cargo metadata` prints: package names, members, and edges by name. */
function specimen(names, members, edges) {
  const id = (n) => `${n} 0.0.0`;
  return {
    packages: names.map((n) => ({ id: id(n), name: n })),
    workspace_members: members.map(id),
    resolve: { nodes: names.map((n) => ({ id: id(n), deps: (edges[n] ?? []).map((d) => ({ pkg: id(d) })) })) },
  };
}

const WORKSPACE = Object.keys(ALLOWED_WORKSPACE_DEPS);

/** @type {import("./lib/checker-harness.mjs").Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: "engine crate with a direct egui edge", input: specimen(["vulcan-graph", "egui"], ["vulcan-graph"], { "vulcan-graph": ["egui"] }), finding: true },
  {
    label: "engine crate that reaches winit through another crate",
    input: specimen(["vulcan-render", "helper", "winit"], ["vulcan-render"], { "vulcan-render": ["helper"], helper: ["winit"] }),
    finding: true,
  },
  { label: "workspace edge against the direction", input: specimen(WORKSPACE, WORKSPACE, { "vulcan-graph": ["vulcan-cmd"] }), finding: true },
  { label: "workspace member with no row in the table", input: specimen(["vulcan-extra"], ["vulcan-extra"], {}), finding: true },
  {
    label: "every workspace member with allowed edges and eframe under the interface crate only",
    input: specimen([...WORKSPACE, "eframe"], WORKSPACE, { ...ALLOWED_WORKSPACE_DEPS, "vulcan-ui": [...ALLOWED_WORKSPACE_DEPS["vulcan-ui"], "eframe"] }),
    finding: false,
  },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = (metadata) =>
  findToolkitViolations(metadata).length + findDirectionViolations(metadata).length + findUnlistedMembers(metadata).length > 0;

/** Identity of the rules this checker applies. */
export function rulesetOf() {
  return rulesetId(findToolkitViolations, findDirectionViolations, findUnlistedMembers, isInterfaceToolkit, indexGraph, INTERFACE_CRATES, TOOLKIT_CRATES, ALLOWED_WORKSPACE_DEPS);
}

/**
 * Reads the resolved graph from `cargo metadata`. `--locked` makes a stale lock file a failure
 * rather than something this gate rewrites.
 * @returns {{ok: true, metadata: object} | {ok: false, message: string}} the parsed graph, or why it could not be read.
 */
function loadCargoMetadata() {
  const result = spawnSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
    // Windows resolves `cargo` (no suffix given) only through a shell lookup of PATHEXT.
    shell: process.platform === "win32",
  });
  if (result.error) return { ok: false, message: result.error.message };
  if (result.status !== 0) return { ok: false, message: `exit ${result.status}: ${(result.stderr ?? "").trim()}` };
  try {
    return { ok: true, metadata: JSON.parse(result.stdout) };
  } catch (e) {
    return { ok: false, message: `output is not JSON: ${e.message}` };
  }
}

/**
 * Runs the gate over the graph `loadMetadata` returns and returns the process exit code.
 * @param {{loadMetadata: () => {ok: true, metadata: object} | {ok: false, message: string}, log: (m: string) => void, error: (m: string) => void}} io -
 * injected effects: `loadMetadata` returns the parsed graph or a failure, `log`/`error` receive output lines.
 * @returns {number} 0 when the graph is clean, 1 on a violation, 2 when the run proves nothing:
 * `cargo metadata` fails or lists no workspace member.
 */
export function runGate({ loadMetadata, log, error }) {
  const loaded = loadMetadata();
  if (!loaded.ok) {
    error(`${CHECKER}: cargo metadata failed: ${loaded.message}`);
    return 2;
  }
  const { metadata } = loaded;
  const scanned = (metadata.workspace_members ?? []).length;
  if (scanned === 0) {
    error(`${CHECKER}: cargo metadata lists no workspace member; a run that reads nothing proves nothing`);
    return 2;
  }
  const toolkit = findToolkitViolations(metadata);
  const direction = findDirectionViolations(metadata);
  const unlisted = findUnlistedMembers(metadata);
  for (const v of toolkit) error(`INTERFACE TOOLKIT IN ENGINE CRATE: ${v.chain.join(" -> ")}`);
  if (toolkit.length > 0) {
    error(`Only ${INTERFACE_CRATES.join(" and ")} may depend on egui, eframe or a windowing crate, because the engine runs headless.`);
  }
  for (const v of direction) error(`WORKSPACE DEPENDENCY AGAINST DIRECTION: ${v.from} -> ${v.to}`);
  if (direction.length > 0) error("Workspace dependencies point one way, as the direction table in this gate allows.");
  for (const name of unlisted) error(`UNLISTED WORKSPACE CRATE: ${name}`);
  if (unlisted.length > 0) error("A new workspace crate needs its approved row in ALLOWED_WORKSPACE_DEPS.");
  const violations = toolkit.length + direction.length + unlisted.length;
  log(resultLine(CHECKER, { ruleset: rulesetOf(), scanned, detail: `${violations} violation(s)` }));
  return violations === 0 ? 0 : 1;
}

if (isDirectEntry(import.meta.url)) {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  process.exit(runGate({ loadMetadata: loadCargoMetadata, log: console.log, error: console.error }));
}
