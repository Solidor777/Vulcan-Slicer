// SPDX-License-Identifier: GPL-3.0-only
// Shared soundness harness for the checker scripts.
//
// A checker that silently stops matching reports a clean tree for ever. Three guards make that
// state loud: a self-test over labelled specimens run on every direct invocation, a ruleset ID
// printed beside each result so two runs can be told apart by the rules they applied, and a
// refusal to report success after scanning nothing. Each failure of the checker itself exits 2,
// distinct from exit 1 for findings in the tree.

import { createHash } from "node:crypto";
import process from "node:process";

/** @typedef {{label: string, input: unknown, finding: boolean}} Specimen */

/**
 * Canonical text of one ruleset part.
 * @param {unknown} part - a function, RegExp, Set or JSON-serialisable value.
 * @returns {string} text that changes exactly when the part's meaning changes.
 */
function partText(part) {
  if (typeof part === "function") return part.toString().replace(/\r\n/g, "\n");
  if (part instanceof RegExp) return `/${part.source}/${part.flags}`;
  if (part instanceof Set) return JSON.stringify([...part].sort());
  if (typeof part === "string") return part.replace(/\r\n/g, "\n");
  return JSON.stringify(part);
}

/**
 * Short identity of a checker's rules: the start of a SHA-256 over its parts, in order.
 * @param {...unknown} parts - the functions, patterns, sets and constants that decide a verdict.
 * @returns {string} 8 lowercase hex characters.
 */
export function rulesetId(...parts) {
  const hash = createHash("sha256");
  for (const part of parts) {
    const text = partText(part);
    hash.update(`${text.length}:${text}\n`);
  }
  return hash.digest("hex").slice(0, 8);
}

/**
 * Judges every specimen and reports the ones whose verdict differs from its label.
 * @param {Specimen[]} specimens - labelled inputs.
 * @param {(input: unknown) => boolean} judge - returns true when the input yields a finding.
 * @returns {string[]} one message per misjudged specimen; empty when the checker is sound.
 */
export function selfTestFailures(specimens, judge) {
  const failures = [];
  for (const s of specimens) {
    const found = Boolean(judge(s.input));
    if (s.finding && !found) failures.push(`${s.label}: expected a finding, got none`);
    if (!s.finding && found) failures.push(`${s.label}: expected no finding, got one`);
  }
  return failures;
}

/**
 * Runs the self-test and exits 2 when a specimen is misjudged.
 * @param {string} checker - the checker's name, prefixed to each message.
 * @param {Specimen[]} specimens - labelled inputs.
 * @param {(input: unknown) => boolean} judge - returns true when the input yields a finding.
 * @param {{error?: (message: string) => void, exit?: (code: number) => void}} [io] - injected effects.
 * @returns {void}
 */
export function runSelfTest(checker, specimens, judge, io = {}) {
  const { error = console.error, exit = process.exit } = io;
  const failures = selfTestFailures(specimens, judge);
  if (failures.length === 0) return;
  for (const failure of failures) error(`${checker}: self-test failed: ${failure}`);
  exit(2);
}

/**
 * Exits 2 when a run scanned nothing: an empty corpus cannot prove a clean tree.
 * @param {string} checker - the checker's name, prefixed to the message.
 * @param {number} scanned - how many files the run read.
 * @param {{error?: (message: string) => void, exit?: (code: number) => void}} [io] - injected effects.
 * @returns {void}
 */
export function requireScanned(checker, scanned, io = {}) {
  const { error = console.error, exit = process.exit } = io;
  if (scanned !== 0) return;
  error(`${checker}: scanned no files; a run that reads nothing proves nothing`);
  exit(2);
}

/**
 * The one result line every checker prints, for a clean and a failing run alike.
 * @param {string} checker - the checker's name.
 * @param {{ruleset: string, scanned: number, detail: string}} info - ruleset ID, file count and the checker's own summary.
 * @returns {string} the formatted line.
 */
export function resultLine(checker, { ruleset, scanned, detail }) {
  return `${checker}: ruleset ${ruleset}; ${scanned} file(s) scanned; ${detail}`;
}
