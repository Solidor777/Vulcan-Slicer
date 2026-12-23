// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import "./parse.js";

const { parse } = globalThis.VulcanProfile;

// The sample is the file the recorder's writer test produces, so the page and the writer agree
// on one text.
const SAMPLE_PATH = resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../../src/vulcan-prof/src/on/write/sample-profile.txt",
);
const SAMPLE = readFileSync(SAMPLE_PATH, "utf8").replace(/\r\n/g, "\n");

test("the sample parses to its header", () => {
  const result = parse(SAMPLE);
  expect(result.ok).toBe(true);
  expect(result.profile.header).toEqual({
    format: 1,
    build: "release",
    groups: null,
    scopeCostNs: 31,
    gpuTiming: "yes",
    frames: 3,
    framesWithoutSpans: 0,
    groupsNotSeen: [],
  });
  expect(result.profile.warnings).toEqual([]);
});

test("the sample parses to its frames, columns and rows", () => {
  const { profile } = parse(SAMPLE);
  expect(profile.frames).toEqual({ start: [10, 30, 50], work: [6, 4, 1], wait: [14, 16, 19] });
  expect(profile.columns).toHaveLength(10);
  expect(profile.columns[1]).toBe("interface/draw");
  expect(profile.columns[9]).toBe("[not-covered]");
  expect(profile.rows).toHaveLength(3);
  expect(profile.rows[0]).toEqual([4.25, 2, 1, 0.8, 23, 23, 19, 2, 2, 0.75]);
  expect(profile.rows[2]).toEqual([1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
});

test("the sample parses to its names and threads", () => {
  const { profile } = parse(SAMPLE);
  expect(profile.names).toHaveLength(8);
  expect(profile.names[0]).toEqual({ group: "io", name: "io.load" });
  expect(profile.names[7]).toEqual({ group: "gpu", name: "view3d.paint" });
  expect(profile.threads).toEqual(["main", "vulcan-sim", "gpu"]);
});

test("span starts are the deltas summed per thread", () => {
  const { profile } = parse(SAMPLE);
  expect(profile.spans).toHaveLength(3);
  const main = profile.spans[0];
  expect(Array.from(main.start)).toEqual([
    2000000, 10000000, 11000000, 15000000, 15100000, 30000000, 30500000, 33500000, 33600000, 50000000,
  ]);
  expect(Array.from(main.length).slice(0, 3)).toEqual([6500000, 4250000, 2000000]);
  expect(Array.from(main.name).slice(0, 5)).toEqual([0, 1, 2, 3, 4]);
  expect(Array.from(main.depth).slice(0, 5)).toEqual([0, 0, 1, 0, 1]);
  expect(Array.from(profile.spans[1].start)).toEqual([12000000, 13000000, 25000000, 26000000]);
  expect(Array.from(profile.spans[2].start)).toEqual([16000000, 36000000]);
});

test("the summary keeps the tree, the group and the path of every line", () => {
  const { profile } = parse(SAMPLE);
  const frame = profile.summary[0];
  expect(frame).toMatchObject({ name: "frame", depth: 0, root: "frame", path: "", calls: 3, total: 11, self: 1.25, worstFrame: 0 });
  const draw = profile.summary[2];
  expect(draw).toMatchObject({ name: "draw", group: "ui", depth: 2, root: "frame", path: "interface/draw", calls: 2, total: 4, mean: 2, min: 2, max: 2 });
  const sim = profile.summary.find((line) => line.name === "[vulcan-sim]");
  expect(sim).toMatchObject({ group: null, path: "[vulcan-sim]" });
  const load = profile.summary.at(-1);
  expect(load).toMatchObject({ name: "io.load", root: "none", path: "[main]/io.load", worstFrame: null });
});

test("the slowest frames keep their trees", () => {
  const { profile } = parse(SAMPLE);
  expect(profile.slowest.map((entry) => entry.frame)).toEqual([0, 1, 2]);
  expect(profile.slowest[0].work).toBe(6);
  expect(profile.slowest[0].lines[1]).toEqual({ depth: 2, name: "draw", path: "interface/draw", calls: 1, ms: 2 });
});

test("another format number is refused with a message that names it", () => {
  const result = parse(SAMPLE.replace("# vulcan profile 1", "# vulcan profile 2"));
  expect(result.ok).toBe(false);
  expect(result.error).toContain("format 2");
  expect(result.error).toContain("format 1");
});

test("a text that is not a profile is refused", () => {
  for (const text of ["", "hello\nworld\n", "{\"frames\": 3}", "# summary (ms)\n"]) {
    const result = parse(text);
    expect(result.ok).toBe(false);
    expect(result.error).toContain("not a Vulcan Slicer profile");
  }
});

test("a file cut in the middle of the spans section gives the spans read so far and a warning", () => {
  const at = SAMPLE.indexOf("1 5 0 12000000 9000000");
  const cut = SAMPLE.slice(0, at + "1 5 0 1200".length);
  const result = parse(cut);
  expect(result.ok).toBe(true);
  expect(result.profile.spans[0].start).toHaveLength(10);
  expect(result.profile.spans[1].start).toHaveLength(0);
  expect(result.profile.warnings).toHaveLength(1);
  expect(result.profile.warnings[0]).toContain("cut off");
});

test("a file cut before the spans section says which sections are missing", () => {
  const cut = SAMPLE.slice(0, SAMPLE.indexOf("# names"));
  const result = parse(cut);
  expect(result.ok).toBe(true);
  expect(result.profile.frames.start).toHaveLength(3);
  expect(result.profile.spans).toEqual([]);
  expect(result.profile.warnings.join(" ")).toContain("spans");
});

test("a line that cannot be read ends its section with a warning that names the line", () => {
  const broken = SAMPLE.replace("0 3 0 4000000 1000000\n", "0 3 zero 4000000 1000000\n");
  const result = parse(broken);
  expect(result.ok).toBe(true);
  expect(result.profile.spans[0].start).toHaveLength(3);
  expect(result.profile.warnings[0]).toContain("Line 71 ");
});

test("a span deeper than the recorder can nest ends the spans section with a warning", () => {
  const broken = SAMPLE.replace("0 3 0 4000000 1000000\n", "0 3 65536 4000000 1000000\n");
  const result = parse(broken);
  expect(result.ok).toBe(true);
  expect(result.profile.spans[0].start).toHaveLength(3);
  expect(result.profile.warnings[0]).toContain("Line 71 ");
  const deepest = SAMPLE.replace("0 3 0 4000000 1000000\n", "0 3 65535 4000000 1000000\n");
  expect(parse(deepest).profile.warnings).toEqual([]);
});

test("CRLF line ends read the same as LF", () => {
  const result = parse(SAMPLE.replace(/\n/g, "\r\n"));
  expect(result.ok).toBe(true);
  expect(result.profile.warnings).toEqual([]);
  expect(result.profile.spans[0].start).toHaveLength(10);
});

test("a group list in the header is read as names", () => {
  const text = SAMPLE.replace("groups all;", "groups sim,gpu;").replace("groups not seen none", "groups not seen io,mesh");
  const { profile } = parse(text);
  expect(profile.header.groups).toEqual(["sim", "gpu"]);
  expect(profile.header.groupsNotSeen).toEqual(["io", "mesh"]);
});
