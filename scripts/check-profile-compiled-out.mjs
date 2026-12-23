// SPDX-License-Identifier: GPL-3.0-only
// Fails when the release binary holds a scope timer's name or the first line of a profile file.
//
// Scope timers are compiled out of every build without the `profile` Cargo feature: the timer
// types have no size and the functions are empty, so a scope's name is an unused string the
// compiler drops. This gate checks that outcome in the shipped artifact instead of trusting it.
// The timer macros put one fixed tag in front of every group and scope name, and a static built
// from a name without the tag does not compile, so a binary that holds any timer name holds the
// tag. The gate searches the release binary's bytes for the tag.
//
// Bound: the gate reads the tag from the timer crate's source and stops with exit 2 when the
// macros there do not build names with it, so the search cannot pass by looking for a tag no name
// carries. Bound: a name is kept only as the text after the tag, so a build that held a name's
// characters apart from the tag would pass; the macros build tag and name as one literal.

import { readFileSync } from "node:fs";
import process from "node:process";
import { isDirectEntry } from "./lib/is-main.mjs";
import { resultLine, rulesetId, runSelfTest } from "./lib/checker-harness.mjs";
import { BINARY_PATH } from "./check-binary-size.mjs";

const CHECKER = "lint:profile-compiled-out";

/** The text the timer macros put in front of every group and scope name. */
export const NAME_TAG = "vulcan-timer:";

/** The start of the first line of every profile file. */
export const FILE_MARKER = "# vulcan profile";

/** The file that declares the tag and the macros that add it. */
export const TAG_SOURCE = "src/vulcan-prof/src/lib.rs";

// The characters of a name after the tag: the macros take lower-case names with no white space.
const NAME_AFTER_TAG = /^[a-z0-9_.]*/;

/**
 * Whether the timer crate declares `NAME_TAG` and its macros build every name with it.
 * @param {string} source - the text of `TAG_SOURCE`.
 * @returns {boolean} true when the constant and the literal inside the name macro both hold the tag.
 *
 * @example tagIsInUse('pub const NAME_TAG: &str = "other:";') // false
 */
export function tagIsInUse(source) {
  return source.includes(`pub const NAME_TAG: &str = "${NAME_TAG}";`) && source.includes(`concat!("${NAME_TAG}", $name)`);
}

/**
 * What a binary holds that a build without timers must not.
 * @param {Uint8Array} binaryBytes - the release binary.
 * @returns {string[]} each distinct tag in the bytes with the name characters that follow it, then
 * `FILE_MARKER` when it occurs. A binary packs its strings, so the characters after a name can be
 * the start of the next string.
 *
 * @example leaked(Buffer.from("a vulcan-timer:solver.step b")) // ["vulcan-timer:solver.step"]
 */
export function leaked(binaryBytes) {
  const bytes = Buffer.from(binaryBytes.buffer, binaryBytes.byteOffset, binaryBytes.byteLength);
  const found = new Set();
  for (let at = bytes.indexOf(NAME_TAG, 0, "utf8"); at !== -1; at = bytes.indexOf(NAME_TAG, at + 1, "utf8")) {
    const after = bytes.subarray(at + NAME_TAG.length, at + NAME_TAG.length + 80).toString("latin1");
    found.add(NAME_TAG + NAME_AFTER_TAG.exec(after)[0]);
  }
  if (bytes.includes(FILE_MARKER, 0, "utf8")) found.add(FILE_MARKER);
  return [...found];
}

/** @type {import("./lib/checker-harness.mjs").Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: "binary holding a tagged scope name", input: `\0${NAME_TAG}draw\0`, finding: true },
  { label: "binary holding the first line of a profile file", input: `${FILE_MARKER} 1\n`, finding: true },
  { label: "binary holding a name without the tag", input: "\0solver.step\0draw\0", finding: false },
];

/** Whether one self-test input, the text of a fabricated binary, yields a finding. */
export const selfTestJudge = (text) => leaked(Buffer.from(text, "utf8")).length > 0;

/** Identity of the rules this checker applies. */
export function rulesetOf() {
  return rulesetId(tagIsInUse, leaked, NAME_TAG, FILE_MARKER, TAG_SOURCE, NAME_AFTER_TAG);
}

/**
 * Runs the gate and returns the process exit code.
 * @param {{readSource: () => string, readBinary: () => Uint8Array, log: (m: string) => void, error: (m: string) => void}} io -
 * injected effects: `readSource` reads `TAG_SOURCE`, `readBinary` reads the release binary,
 * `log`/`error` receive output lines.
 * @returns {number} 0 when the binary holds no timer name, 1 when it holds one or is missing, 2
 * when the run proves nothing: `TAG_SOURCE` cannot be read, or its macros do not build names with
 * the tag.
 */
export function runGate({ readSource, readBinary, log, error }) {
  let source;
  try {
    source = readSource();
  } catch (e) {
    error(`${CHECKER}: cannot read ${TAG_SOURCE}: ${e.message}`);
    return 2;
  }
  if (!tagIsInUse(source)) {
    error(
      `${CHECKER}: ${TAG_SOURCE} does not build timer names with "${NAME_TAG}"; a search for a tag no name carries proves nothing`,
    );
    return 2;
  }
  let bytes;
  try {
    bytes = readBinary();
  } catch (err) {
    if (err.code === "ENOENT") {
      error(`${CHECKER}: no release binary at ${BINARY_PATH}. Run \`cargo build --release\` first.`);
      return 1;
    }
    throw err;
  }
  const found = leaked(bytes);
  for (const name of found) {
    error(
      `TIMER IN A SHIPPING BUILD: the release binary holds "${name}" (after the tag, a name and then whatever text the binary stores next). A build without the \`profile\` feature must hold no scope timer; find what keeps the name alive.`,
    );
  }
  log(
    resultLine(CHECKER, {
      ruleset: rulesetOf(),
      scanned: 1,
      detail: `the name tag and the profile file marker searched for; ${found.length} found`,
    }),
  );
  return found.length === 0 ? 0 : 1;
}

if (isDirectEntry(import.meta.url)) {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  process.exit(
    runGate({
      readSource: () => readFileSync(TAG_SOURCE, "utf8"),
      readBinary: () => readFileSync(BINARY_PATH),
      log: console.log,
      error: console.error,
    }),
  );
}
