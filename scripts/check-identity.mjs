// SPDX-License-Identifier: GPL-3.0-only
// Pre-submit identity gate: fails when content about to be committed or pushed identifies the
// author or their machine. Modes:
//   --staged            working-tree diff vs HEAD + the identity the next commit will carry (pre-commit hook)
//   --message <file>    commit message file (commit-msg hook)
//   --push <remote>     ref lines on stdin, as supplied to the pre-push hook
//   --all               every commit reachable from HEAD (`pnpm lint:identity`; CI-safe because it
//                       does not depend on remote-tracking refs, which a CI checkout already contains)
// Checks, applied to added diff lines, file paths, commit messages, and author/committer fields:
//   1. Personal tokens derived at run time from the global git identity, OS username, and hostname
//      (derived rather than listed so this file itself holds no identifying data).
//   2. Absolute local user-profile paths whose user segment is not a placeholder.
//   3. Email addresses outside the allowlist (GitHub noreply, vendor noreply, reserved test domains).
//   4. Account-linked session URLs and `Claude-Session:` trailers.
// Commit author/committer emails must be GitHub noreply addresses.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import os from 'node:os';
import { runGit } from './lib/run-git.mjs';
import { isDirectEntry } from './lib/is-main.mjs';
import { resultLine, rulesetId, runSelfTest } from './lib/checker-harness.mjs';

const CHECKER = 'lint:identity';

const MIN_TOKEN_LEN = 4;
const EMPTY_TREE = '4b825dc642cb6eb9a060e54bf8d69288fbee4904';
const PLACEHOLDER_USERS = new Set([
  'user', 'username', 'name', 'you', 'yourname', 'winuser', 'runner', 'runneradmin', 'public', 'default',
]);
const RESERVED_DOMAIN = /(^|\.)example(\.(com|org|net))?$|\.(invalid|test|localhost)$/i;
const NOREPLY_AUTHOR = /^(\d+\+)?[A-Za-z0-9-]+@users\.noreply\.github\.com$/i;
const NOREPLY_VENDOR = new Set(['noreply@github.com', 'noreply@anthropic.com']);

// maxBuffer raised for repository-sized patches; runGit's default is 1 MiB. A git failure aborts:
// an unreadable repository must never read as "no violations".
const execFile = (cmd, args, opts) => execFileSync(cmd, args, { ...opts, maxBuffer: 1 << 29 });
function git(args, what = 'repository state') {
  const r = runGit(args, what, { execFile });
  if (!r.ok) {
    console.error(`check-identity: ${r.message}`);
    process.exit(2);
  }
  return r.stdout;
}

const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// CI runners carry the runner's own user and host names, which are not the author's and collide
// with ordinary words ("runner"); on CI only the pattern checks apply.
const IN_CI = Boolean(process.env.CI || process.env.GITHUB_ACTIONS);

function personalTokens() {
  const raw = IN_CI ? [] : [os.userInfo().username, os.hostname()];
  for (const key of ['user.name', 'user.email']) {
    // A failure means the key is unset in the global config, so there is no token to derive.
    const r = runGit(['config', '--global', key], 'a global git setting', { execFile });
    if (r.ok) raw.push(r.stdout);
  }
  const tokens = new Set();
  for (const value of raw.filter(Boolean)) {
    tokens.add(value);
    const parts = value.includes('@') ? [value.split('@')[0]] : value.split(/[\\\s]+/);
    for (const part of parts) tokens.add(part);
  }
  return [...tokens].filter((t) => t.length >= MIN_TOKEN_LEN);
}

/** One word-bounded, case-insensitive pattern per personal token of this machine and its global git identity. */
export function personalTokenPatterns() {
  return personalTokens().map((t) => new RegExp(`(?<![A-Za-z0-9])${escapeRe(t)}(?![A-Za-z0-9])`, 'i'));
}
const WIN_PROFILE = /(?<![A-Za-z])[A-Za-z]:[\\/]+Users[\\/]+([^\\/\s"'`<>*]+)/gi;
const POSIX_PROFILE = /\/(?:home|Users)\/([^/\s"'`<>*]+)/g;
const EMAIL = /[A-Za-z0-9._%+-]+@([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})/g;
const SESSION_URL = /claude\.ai\/code\/session_|^Claude-Session:/im;

const redact = (s) => (s.length <= 3 ? '***' : `${s.slice(0, 2)}***`);
const isPlaceholderUser = (u) => PLACEHOLDER_USERS.has(u.toLowerCase()) || /^[$%{~]/.test(u);

/**
 * Every identifying form in `text`, values redacted.
 * @param {string} text - the text to scan.
 * @param {RegExp[]} [personal] - personal-token patterns; none by default.
 * @returns {string[]} one description per hit.
 */
export function scanText(text, personal = []) {
  const hits = [];
  for (const re of personal) {
    const m = re.exec(text);
    if (m) hits.push(`personal token "${redact(m[0])}"`);
  }
  for (const re of [WIN_PROFILE, POSIX_PROFILE]) {
    for (const m of text.matchAll(re)) {
      if (!isPlaceholderUser(m[1])) hits.push(`local profile path "${redact(m[1])}"`);
    }
  }
  for (const m of text.matchAll(EMAIL)) {
    const addr = m[0].toLowerCase();
    if (NOREPLY_AUTHOR.test(addr) || NOREPLY_VENDOR.has(addr) || RESERVED_DOMAIN.test(m[1])) continue;
    hits.push(`email address "${redact(m[0])}@${m[1]}"`);
  }
  if (SESSION_URL.test(text)) hits.push('account-linked session URL or trailer');
  return hits;
}

/**
 * Scans the added lines and file paths of a patch, appending one violation per hit.
 * @param {string} patch - `git log -p` or `git diff` output with zero context lines.
 * @param {string} label - names the source until a commit marker line is read.
 * @param {string[]} violations - receives the violations.
 * @param {RegExp[]} [personal] - personal-token patterns; none by default.
 * @returns {void}
 */
export function scanPatch(patch, label, violations, personal = []) {
  let file = '(unknown)';
  let lineNo = 0;
  let commit = label;
  for (const line of patch.split('\n')) {
    if (line.startsWith('@@COMMIT ')) {
      commit = line.slice(9, 16);
    } else if (line.startsWith('+++ ')) {
      file = line.slice(4).replace(/^b\//, '');
      for (const h of scanText(file, personal)) violations.push(`${commit} ${file}: path contains ${h}`);
    } else if (line.startsWith('@@ ')) {
      lineNo = Number(/\+(\d+)/.exec(line)[1]);
    } else if (line.startsWith('+')) {
      for (const h of scanText(line.slice(1), personal)) violations.push(`${commit} ${file}:${lineNo}: ${h}`);
      lineNo += 1;
    }
  }
}

/**
 * Checks one author or committer identity, appending one violation per problem.
 * @param {string} ident - `Name <address>`.
 * @param {string} role - `author` or `committer`, prefixed to each violation.
 * @param {string[]} violations - receives the violations.
 * @param {RegExp[]} [personal] - personal-token patterns; none by default.
 * @returns {void}
 */
export function scanCommitIdentity(ident, role, violations, personal = []) {
  const m = /^(.*) <([^>]*)>/.exec(ident.trim());
  const [name, email] = m ? [m[1], m[2]] : [ident, ''];
  if (!NOREPLY_AUTHOR.test(email) && !NOREPLY_VENDOR.has(email.toLowerCase())) {
    violations.push(`${role} email is not a GitHub noreply address: ${redact(email)}...`);
  }
  for (const h of scanText(name, personal)) violations.push(`${role} name contains ${h}`);
}

/** Scans every commit in a range (identities, message, patch) and returns how many commits it read. */
function scanRange(rangeArgs, violations, personal) {
  const meta = git(['log', '--format=%H%x1f%an%x1f%ae%x1f%cn%x1f%ce%x1f%B%x1e', ...rangeArgs]);
  const records = meta.split('\x1e').map((r) => r.trim()).filter(Boolean);
  for (const rec of records) {
    const [sha, an, ae, cn, ce, body] = rec.split('\x1f');
    const short = sha.slice(0, 7);
    const sink = [];
    scanCommitIdentity(`${an} <${ae}>`, 'author', sink, personal);
    scanCommitIdentity(`${cn} <${ce}>`, 'committer', sink, personal);
    for (const h of scanText(body, personal)) sink.push(`message contains ${h}`);
    for (const v of sink) violations.push(`${short} ${v}`);
  }
  scanPatch(git(['log', '--format=@@COMMIT %H', '-p', '-U0', '--no-color', '--no-ext-diff', ...rangeArgs]), 'range', violations, personal);
  return records.length;
}

// Built from parts: this checker flags each of these forms on any tracked line, its own included.
const SPECIMEN_MAIL = (user, domain) => [user, '@', domain].join('');
const SPECIMEN_WIN = (user) => ['C:', '\\Users\\', user].join('');

/** @type {import('./lib/checker-harness.mjs').Specimen[]} */
export const SELF_TEST_SPECIMENS = [
  { label: 'profile path of a real user', input: SPECIMEN_WIN('realperson'), finding: true },
  { label: 'address outside the reserved domains', input: SPECIMEN_MAIL('dev', 'corp-mail.com'), finding: true },
  { label: 'session trailer', input: ['Claude', '-Session: x'].join(''), finding: true },
  { label: 'profile path of a placeholder user', input: SPECIMEN_WIN('winuser'), finding: false },
  { label: 'address in a reserved test domain', input: SPECIMEN_MAIL('dev', 'example.com'), finding: false },
  { label: 'noreply author address', input: SPECIMEN_MAIL('123+login', 'users.noreply.github.com'), finding: false },
];

/** Whether one self-test input yields a finding. */
export const selfTestJudge = (text) => scanText(text).length > 0;

/** Identity of the rules this checker applies; personal tokens are excluded because they depend on the machine. */
export function rulesetOf() {
  return rulesetId(
    scanText,
    scanPatch,
    scanCommitIdentity,
    isPlaceholderUser,
    WIN_PROFILE,
    POSIX_PROFILE,
    EMAIL,
    SESSION_URL,
    RESERVED_DOMAIN,
    NOREPLY_AUTHOR,
    [...NOREPLY_VENDOR].sort(),
    [...PLACEHOLDER_USERS].sort(),
    MIN_TOKEN_LEN,
  );
}

/** Runs the mode named on the command line and exits 0 when clean, 1 on a violation, 2 on a usage or checker fault. */
function main() {
  runSelfTest(CHECKER, SELF_TEST_SPECIMENS, selfTestJudge);
  const [mode, arg] = process.argv.slice(2);
  const violations = [];
  const personal = personalTokenPatterns();
  let scanned = 0;

  if (mode === '--staged') {
    scanCommitIdentity(git(['var', 'GIT_AUTHOR_IDENT']), 'author', violations, personal);
    scanCommitIdentity(git(['var', 'GIT_COMMITTER_IDENT']), 'committer', violations, personal);
    // Working tree vs HEAD: runGit scrubs GIT_INDEX_FILE, so inside a hook the in-flight index of
    // `commit -a` / `commit <paths>` is not visible; the working tree is a superset of any commit
    // built from it, and the gate fails toward stricter. Empty tree stands in for HEAD before the first commit.
    const base = runGit(['rev-parse', '--verify', 'HEAD'], 'HEAD', { execFile });
    scanPatch(
      git(['diff', base.ok ? base.stdout : EMPTY_TREE, '-U0', '--no-color', '--no-ext-diff']),
      'staged',
      violations,
      personal,
    );
    scanned = 1;
  } else if (mode === '--message') {
    const msg = readFileSync(arg, 'utf8').split('\n').filter((l) => !l.startsWith('#')).join('\n');
    for (const h of scanText(msg, personal)) violations.push(`commit message contains ${h}`);
    scanned = 1;
  } else if (mode === '--push') {
    const stdin = readFileSync(0, 'utf8');
    for (const line of stdin.split('\n').filter(Boolean)) {
      const [, localSha, , remoteSha] = line.split(' ');
      if (/^0+$/.test(localSha)) continue;
      const range = /^0+$/.test(remoteSha)
        ? [localSha, '--not', `--remotes=${arg}`]
        : [`${remoteSha}..${localSha}`];
      scanned += scanRange(range, violations, personal);
    }
  } else if (mode === '--all') {
    // Before the first commit HEAD does not resolve and there is no history to read; the working
    // tree is covered by the --staged scan of the commit being made.
    const head = runGit(['rev-parse', '--verify', 'HEAD'], 'HEAD', { execFile });
    scanned = head.ok ? scanRange(['HEAD'], violations, personal) : 0;
  } else {
    console.error('usage: check-identity.mjs --staged | --message <file> | --push <remote> | --all');
    process.exit(2);
  }

  const unique = [...new Set(violations)];
  const result = resultLine(CHECKER, { ruleset: rulesetOf(), scanned, detail: `${unique.length} violation(s)` });
  if (violations.length > 0) {
    console.error('IDENTITY CHECK FAILED: identifying information found (values redacted):');
    for (const v of unique) console.error(`  - ${v}`);
    console.error('Fix with new commits (no history rewrite); see "No Identifying Information" in .claude/CLAUDE.md.');
    console.error(result);
    process.exit(1);
  }
  console.log(result);
}

if (isDirectEntry(import.meta.url)) main();
