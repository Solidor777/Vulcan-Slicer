// SPDX-License-Identifier: GPL-3.0-only
// Vitest global setup: moves the script tests' scratch folders to the recycle bin once the run ends.
//
// `makeTempDir` puts every scratch folder under `SCRATCH_ROOT`, so one recycle of that folder
// clears them all. The `trash` package performs the move on Windows, macOS and Linux, so the
// scripts never call a permanent-delete API.

import { existsSync } from "node:fs";
import trash from "trash";
import { SCRATCH_ROOT } from "./temp-dir.mjs";

/** Recycles `SCRATCH_ROOT` after every test file has finished. A failed move is reported and does not fail the run. */
export async function teardown() {
  if (!existsSync(SCRATCH_ROOT)) return;
  try {
    await trash(SCRATCH_ROOT);
  } catch (error) {
    console.warn(`recycle-scratch: could not recycle ${SCRATCH_ROOT}: ${error.message}`);
  }
}
