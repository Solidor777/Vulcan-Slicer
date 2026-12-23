// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { resolve } from "node:path";
import { cargoDocInvocation } from "./cargo-doc-strict.mjs";

const REPO = resolve("/", "repo");
const MANIFEST = resolve(REPO, "Cargo.toml");

// An invocation without the environment is a bare `cargo doc`, which passes on the warnings this run exists to catch.
test("documents the workspace with warnings denied", () => {
  const { args, env } = cargoDocInvocation(REPO);
  expect(args).toEqual(["doc", "--manifest-path", MANIFEST, "--workspace", "--document-private-items", "--no-deps"]);
  expect(env).toEqual({ RUSTDOCFLAGS: "-D warnings" });
});
