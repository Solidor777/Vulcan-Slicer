// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { computeLimit, idleProcessors, limitEnv, localCommand, runsTimedTests, waitForQuiet } from "./limited-cargo.mjs";

const SCRIPT = resolve(fileURLToPath(import.meta.url), "..", "limited-cargo.mjs");

test("a busy machine gets the idle count, below half", () => {
  expect(computeLimit(24, 3)).toBe(3);
});

test("an idle machine gets half of its processors", () => {
  expect(computeLimit(24, 24)).toBe(12);
});

test("a machine of 2 gets 1, idle or not", () => {
  expect(computeLimit(2, 2)).toBe(1);
  expect(computeLimit(2, 0)).toBe(1);
});

test("a fully busy machine still gets 1", () => {
  expect(computeLimit(24, 0.4)).toBe(1);
});

const sample = (idle, busy) => [{ times: { user: busy, sys: 0, nice: 0, idle, irq: 0 } }];

test("idle processors are the idle share of the elapsed cpu time", () => {
  const before = [...sample(0, 0), ...sample(0, 0), ...sample(0, 0), ...sample(0, 0)];
  const after = [...sample(100, 0), ...sample(100, 0), ...sample(0, 100), ...sample(0, 100)];
  expect(idleProcessors(before, after)).toBe(2);
});

test("both limits are set when the caller gave none", () => {
  expect(limitEnv(["cargo", "test", "-p", "vulcan-doc"], 6)).toEqual({
    CARGO_BUILD_JOBS: "6",
    RUST_TEST_THREADS: "6",
  });
});

test("a caller's -j, -jN and --jobs win over the script's jobs limit", () => {
  for (const args of [["cargo", "test", "-j", "2"], ["cargo", "test", "-j2"], ["cargo", "test", "--jobs=2"], ["cargo", "test", "--jobs", "2"]]) {
    expect(limitEnv(args, 6)).toEqual({ RUST_TEST_THREADS: "6" });
  }
});

test("a caller's --test-threads wins over the script's thread limit", () => {
  expect(limitEnv(["cargo", "test", "--", "--test-threads=2"], 6)).toEqual({ CARGO_BUILD_JOBS: "6" });
  expect(limitEnv(["cargo", "test", "--", "--test-threads", "2"], 6)).toEqual({ CARGO_BUILD_JOBS: "6" });
});

test("a -j after the separator belongs to the test binary, not to cargo", () => {
  expect(limitEnv(["cargo", "test", "--", "-j", "2"], 6).CARGO_BUILD_JOBS).toBe("6");
});

test("a cargo gate command goes through the script on a developer machine and runs as written on CI", () => {
  expect(localCommand("cargo test --all", {})).toBe("node scripts/limited-cargo.mjs cargo test --all");
  expect(localCommand("cargo test --all", { CI: "true" })).toBe("cargo test --all");
  expect(localCommand("pnpm lint:comments", {})).toBe("pnpm lint:comments");
});

test("only a cargo test command with the timed_ filter waits for a quiet machine", () => {
  expect(runsTimedTests(["test", "--all", "--tests", "timed_", "--", "--test-threads=1"])).toBe(true);
  expect(runsTimedTests(["test", "--all", "--", "--skip", "timed_"])).toBe(false);
  expect(runsTimedTests(["test", "--all"])).toBe(false);
  expect(runsTimedTests(["build", "timed_"])).toBe(false);
});

/** A reader of the idle share that gives `shares` in order, then its last one for ever, and counts its reads. */
const reader = (...shares) => {
  const read = async () => shares[Math.min(read.count++, shares.length - 1)];
  read.count = 0;
  return read;
};

test("a machine at 80 percent idle is quiet after ten one-second readings", async () => {
  const read = reader(0.8);
  expect((await waitForQuiet(read)).quiet).toBe(true);
  expect(read.count).toBe(10);
});

test("one busy second starts the ten seconds again", async () => {
  const read = reader(...Array(9).fill(0.95), 0.79, 0.95);
  expect((await waitForQuiet(read)).quiet).toBe(true);
  expect(read.count).toBe(20);
});

test("a machine that stays busy is given up on after ten minutes, with its last reading", async () => {
  const read = reader(0.5);
  expect(await waitForQuiet(read)).toEqual({ quiet: false, share: 0.5 });
  expect(read.count).toBe(600);
});

test("the command's exit code and the chosen limit reach the caller", () => {
  const run = (code) =>
    spawnSync(process.execPath, [SCRIPT, process.execPath, "-e", `process.exit(Number(process.env.CARGO_BUILD_JOBS) >= 1 ? ${code} : 99)`], { encoding: "utf8" });
  const ok = run(0);
  expect(ok.status).toBe(0);
  expect(ok.stdout).toMatch(/^limited-cargo: \d+ processors, [\d.]+ idle, limit \d+/);
  expect(run(3).status).toBe(3);
});
