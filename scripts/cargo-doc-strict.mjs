// SPDX-License-Identifier: GPL-3.0-only
// Runs `cargo doc` with `RUSTDOCFLAGS="-D warnings"` (`pnpm docs:api:rust`), so CI and a developer
// machine execute the same invocation with the same environment.
//
// The flag lives in this script's own spawned child environment rather than in a workflow `env:`
// block or a `VAR=val cmd` prefix: the gate manifest stores a step's command string alone and the
// local tier runner applies no per-step environment, so any environment carried outside the
// command is environment the local gate silently drops — a lint denied only in CI passes locally
// and fails in CI. `VAR=val cmd` is also not portable to a Windows shell.
// Cross-platform: node:path/node:child_process only; inherits the parent's PATH/env plus the
// added flag, so `cargo` resolves exactly as it would from an unmodified shell invocation.
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";

/** The exact `cargo` argv and the environment additions the run uses. */
export function cargoDocInvocation(repo) {
  const manifestPath = resolve(repo, "Cargo.toml");
  const args = ["doc", "--manifest-path", manifestPath, "--workspace", "--document-private-items", "--no-deps"];
  return { args, env: { RUSTDOCFLAGS: "-D warnings" } };
}

if (isDirectEntry(import.meta.url)) {
  const repo = resolve(fileURLToPath(import.meta.url), "..", "..");
  const invocation = cargoDocInvocation(repo);
  const limited = !process.env.CI;
  const launcher = resolve(fileURLToPath(import.meta.url), "..", "limited-cargo.mjs");
  const result = spawnSync(limited ? process.execPath : "cargo", limited ? [launcher, "cargo", ...invocation.args] : invocation.args, {
    stdio: "inherit",
    env: { ...process.env, ...invocation.env },
    // Windows finds `cargo` (no `.exe` given) only through a shell lookup of PATHEXT. The launcher
    // is started by Node's own full path, which needs no shell.
    shell: !limited && process.platform === "win32",
  });
  process.exit(result.status ?? 1);
}
