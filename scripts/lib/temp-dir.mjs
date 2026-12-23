// SPDX-License-Identifier: GPL-3.0-only
// Scratch folders for tests and one-off scripts.
//
// Every temporary file lives under `temp/` at the repository root, which git ignores, so scratch
// output stays inside the project and is recycled in one move. The root is resolved from this
// module's own location, never from the working directory, so a test run from any folder writes
// to the same place. Nothing here deletes: removal is a recycle-bin move made by whoever ran the
// work. The script tests' folders share one parent, `SCRATCH_ROOT`, which the test run's global
// setup (`recycle-scratch.mjs`) moves to the recycle bin when the run ends.

import { mkdirSync, mkdtempSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

/** Absolute path of the `temp` folder at the repository root. */
export const TEMP_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..", "temp");

/** Absolute path of the folder that holds every scratch folder `makeTempDir` creates. */
export const SCRATCH_ROOT = join(TEMP_ROOT, "script-tests");

/**
 * Creates a unique scratch folder under `SCRATCH_ROOT`.
 * @param {string} label - folder name prefix; non-empty, with no path separator.
 * @returns {string} absolute path of the new folder, named `<label>-<random suffix>`.
 * @throws {Error} when `label` is empty or holds `/` or `\`.
 */
export function makeTempDir(label) {
  if (typeof label !== "string" || label === "" || /[\\/]/.test(label)) {
    throw new Error(`makeTempDir: label must be a non-empty name with no path separator, got ${JSON.stringify(label)}`);
  }
  mkdirSync(SCRATCH_ROOT, { recursive: true });
  return mkdtempSync(join(SCRATCH_ROOT, `${label}-`));
}
