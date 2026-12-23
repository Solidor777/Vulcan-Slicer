// SPDX-License-Identifier: GPL-3.0-only
import { test, expect } from "vitest";
import { spawnSync } from "node:child_process";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  SPDX_LINE,
  HEADER_FORMS,
  PROVENANCE_FILE,
  expectedHeader,
  hasLicenseHeader,
  parseProvenance,
  evaluateHeaders,
  runGate,
  SELF_TEST_SPECIMENS,
  selfTestJudge,
  rulesetOf,
} from "./check-license-headers.mjs";
import { selectFiles } from "./lib/gate-corpus.mjs";
import { selfTestFailures } from "./lib/checker-harness.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./check-license-headers.mjs", import.meta.url));

test("self-test specimens are judged as labelled and cover both outcomes", () => {
  expect(selfTestFailures(SELF_TEST_SPECIMENS, selfTestJudge)).toEqual([]);
  expect(SELF_TEST_SPECIMENS.some((s) => s.finding)).toBe(true);
  expect(SELF_TEST_SPECIMENS.some((s) => !s.finding)).toBe(true);
});

test("rulesetOf is 8 hex characters", () => {
  expect(rulesetOf()).toMatch(/^[0-9a-f]{8}$/);
});

test("running the checker prints its ruleset id beside the result", () => {
  const r = spawnSync(process.execPath, [SCRIPT_PATH], { encoding: "utf8" });
  expect(r.status).not.toBe(2);
  expect(`${r.stdout}${r.stderr}`).toMatch(/ruleset [0-9a-f]{8}/);
});

const CSS_LINE = "/* SPDX-License-Identifier: AGPL-3.0-only */";
const SVELTE_LINE = "<!-- SPDX-License-Identifier: AGPL-3.0-only -->";
const provenanceWith = (path) =>
  `# Provenance\n\n> Third-party code and bundled assets.\n\n| File | Origin | Licence |\n|---|---|---|\n| \`${path}\` | Icon set project | OFL-1.1 |\n`;

test("the header forms are exported for the two comment syntaxes that differ", () => {
  expect(HEADER_FORMS).toEqual({ ".css": CSS_LINE, ".svelte": SVELTE_LINE, ".html": SVELTE_LINE });
});

test("a file whose first line is the SPDX line passes, with LF, CRLF or a byte order mark", () => {
  expect(hasLicenseHeader("src/a.rs", SPDX_LINE + "\nconst a = 1;\n")).toBe(true);
  expect(hasLicenseHeader("src/a.rs", SPDX_LINE + "\r\nconst a = 1;\r\n")).toBe(true);
  expect(hasLicenseHeader("src/a.rs", "﻿" + SPDX_LINE + "\n")).toBe(true);
});

test("a missing, late, misspelled or differently licensed header fails", () => {
  expect(hasLicenseHeader("src/a.rs", "const a = 1;\n")).toBe(false);
  expect(hasLicenseHeader("src/a.rs", "#!/usr/bin/env node\n" + SPDX_LINE + "\n")).toBe(false);
  expect(hasLicenseHeader("src/a.rs", "// SPDX-License-Identifier: GPL-3.0-or-later\n")).toBe(false);
  expect(hasLicenseHeader("src/a.rs", "")).toBe(false);
});

test("a css file takes the block-comment header, with LF, CRLF or a byte order mark", () => {
  expect(expectedHeader("src/ui/a.css")).toBe(CSS_LINE);
  expect(hasLicenseHeader("src/ui/a.css", CSS_LINE + "\n.a { color: red; }\n")).toBe(true);
  expect(hasLicenseHeader("src/ui/a.css", CSS_LINE + "\r\n.a {}\r\n")).toBe(true);
  expect(hasLicenseHeader("src/ui/a.css", "﻿" + CSS_LINE + "\n")).toBe(true);
});

test("a css file rejects the line-comment form, a wrong licence, and a late block comment", () => {
  expect(hasLicenseHeader("src/ui/a.css", SPDX_LINE + "\n.a {}\n")).toBe(false);
  expect(hasLicenseHeader("src/ui/a.css", "/* SPDX-License-Identifier: GPL-3.0-or-later */\n")).toBe(false);
  expect(hasLicenseHeader("src/ui/a.css", ".a {}\n" + CSS_LINE + "\n")).toBe(false);
});

test("a svelte file takes the HTML-comment header and the line-comment form is rejected there and for rust", () => {
  expect(expectedHeader("src/ui/a.svelte")).toBe(SVELTE_LINE);
  expect(hasLicenseHeader("src/ui/a.svelte", SVELTE_LINE + "\n<p>x</p>\n")).toBe(true);
  expect(hasLicenseHeader("src/ui/a.svelte", SPDX_LINE + "\n")).toBe(false);
  expect(hasLicenseHeader("src/a.rs", CSS_LINE + "\n")).toBe(false);
});

test("an html page takes the HTML-comment header above its doctype and the line-comment form is rejected", () => {
  expect(expectedHeader("tools/a/index.html")).toBe(SVELTE_LINE);
  expect(hasLicenseHeader("tools/a/index.html", SVELTE_LINE + "\n<!doctype html>\n")).toBe(true);
  expect(hasLicenseHeader("tools/a/index.html", "<!doctype html>\n" + SVELTE_LINE + "\n")).toBe(false);
  expect(hasLicenseHeader("tools/a/index.html", SPDX_LINE + "\n")).toBe(false);
});

test("a scss file takes the line-comment header", () => {
  expect(expectedHeader("src/ui/a.scss")).toBe(SPDX_LINE);
});

test("parseProvenance reads backticked paths from table rows only", () => {
  const t = "# Provenance\n\n> x\n\n| File | Origin | Licence |\n|---|---|---|\n| `src/a/b.rs` | Project X | MIT |\n| not a path | y | z |\n";
  expect(parseProvenance(t)).toEqual(["src/a/b.rs"]);
});

test("parseProvenance reads CRLF text and ignores a backticked path outside the table", () => {
  const t = "# Provenance\r\n\r\nSee `src/not/a/row.rs`.\r\n\r\n| File | Origin | Licence |\r\n|---|---|---|\r\n| `src/a/b.rs` | Project X | MIT |\r\n";
  expect(parseProvenance(t)).toEqual(["src/a/b.rs"]);
});

test("a listed file with an original header is exempt, one without is reported", () => {
  const ok = { path: "src/p.rs", text: "// Copyright the Project X authors\nfn f() {}\n" };
  const bad = { path: "src/q.rs", text: "fn f() {}\n" };
  expect(evaluateHeaders({ files: [ok], ported: ["src/p.rs"], tracked: ["src/p.rs"] })).toEqual([]);
  expect(evaluateHeaders({ files: [bad], ported: ["src/q.rs"], tracked: ["src/q.rs"] })).toEqual([{ kind: "PORTED FILE HAS NO ORIGINAL HEADER", path: "src/q.rs" }]);
});

test("a vendored css file listed in the provenance list passes with its own header and fails without it", () => {
  const path = "src/ui/vendor/icons.css";
  const withHeader = { path, text: "/*! Icon Set Free\n * Copyright the Icon Set authors\n */\n.a {}\n" };
  expect(evaluateHeaders({ files: [withHeader], ported: [path], tracked: [path] })).toEqual([]);
  expect(evaluateHeaders({ files: [{ path, text: ".a {}\n" }], ported: [path], tracked: [path] })).toEqual([{ kind: "PORTED FILE HAS NO ORIGINAL HEADER", path }]);
});

test("a provenance-listed binary asset outside the corpus is neither stale nor checked", () => {
  const font = "assets/fonts/icons-solid.woff2";
  expect(evaluateHeaders({ files: [], ported: [font], tracked: [font] })).toEqual([]);
});

test("a provenance entry naming no tracked file is stale, asset or source", () => {
  expect(evaluateHeaders({ files: [], ported: ["src/gone.rs"], tracked: [] })).toEqual([{ kind: "STALE PROVENANCE ENTRY", path: "src/gone.rs" }]);
  expect(evaluateHeaders({ files: [], ported: ["assets/gone.woff2"], tracked: ["src/a.rs"] })).toEqual([{ kind: "STALE PROVENANCE ENTRY", path: "assets/gone.woff2" }]);
});

test("an unlisted file without the header is reported as missing", () => {
  expect(evaluateHeaders({ files: [{ path: "src/a.rs", text: "fn f() {}\n" }], ported: [], tracked: ["src/a.rs"] })).toEqual([{ kind: "MISSING HEADER", path: "src/a.rs" }]);
});

test("runGate exits 2 for zero files and for an unreadable tracked file, 1 for a missing header, 0 for a clean tree", () => {
  const io = (files, read, provenance = "# Provenance\n") => ({
    listFiles: () => ({ ok: true, stdout: files.join("\0") }),
    readFile: (p) => (p === PROVENANCE_FILE ? provenance : read(p)),
    log: () => {},
    error: () => {},
  });
  expect(runGate(io([], () => ""))).toBe(2);
  expect(runGate(io(["src/a.rs"], () => { throw Object.assign(new Error("gone"), { code: "ENOENT" }); }))).toBe(2);
  expect(runGate(io(["src/a.rs"], () => "fn f() {}\n"))).toBe(1);
  expect(runGate(io(["src/a.rs"], () => SPDX_LINE + "\nfn f() {}\n"))).toBe(0);
  expect(runGate(io(["src/ui/a.css"], () => CSS_LINE + "\n.a {}\n"))).toBe(0);
});

test("runGate exits 2 for a git failure and for a missing provenance file", () => {
  const errors = [];
  const base = { log: () => {}, error: (m) => errors.push(m) };
  expect(runGate({ ...base, listFiles: () => ({ ok: false, message: "boom" }), readFile: () => "" })).toBe(2);
  expect(errors.at(-1)).toContain("boom");
  const noList = { ...base, listFiles: () => ({ ok: true, stdout: "src/a.rs" }), readFile: () => { throw new Error("gone"); } };
  expect(runGate(noList)).toBe(2);
  expect(errors.at(-1)).toContain(PROVENANCE_FILE);
});

test("runGate prints each finding as path and kind, then a result line", () => {
  const logs = [];
  const errors = [];
  const code = runGate({
    listFiles: () => ({ ok: true, stdout: "src/a.rs" }),
    readFile: (p) => (p === PROVENANCE_FILE ? "# Provenance\n" : "fn f() {}\n"),
    log: (m) => logs.push(m),
    error: (m) => errors.push(m),
  });
  expect(code).toBe(1);
  expect(errors[0]).toContain("src/a.rs: MISSING HEADER");
  expect(logs.at(-1)).toMatch(/^lint:license-headers: ruleset [0-9a-f]{8}; 1 file\(s\) scanned; 1 error\(s\)$/);
});

test("runGate passes a provenance-listed font and never reads it", () => {
  const font = "assets/fonts/icons-solid.woff2";
  const reads = [];
  const io = {
    listFiles: () => ({ ok: true, stdout: ["src/a.rs", font].join("\0") }),
    readFile: (p) => {
      reads.push(p);
      return p === PROVENANCE_FILE ? provenanceWith(font) : SPDX_LINE + "\nfn f() {}\n";
    },
    log: () => {},
    error: () => {},
  };
  expect(runGate(io)).toBe(0);
  expect(reads).not.toContain(font);
});

test("runGate fails when a provenance row names a file git does not track", () => {
  const io = {
    listFiles: () => ({ ok: true, stdout: "src/a.rs" }),
    readFile: (p) => (p === PROVENANCE_FILE ? provenanceWith("assets/fonts/gone.woff2") : SPDX_LINE + "\nfn f() {}\n"),
    log: () => {},
    error: () => {},
  };
  expect(runGate(io)).toBe(1);
});

test("selectFiles excludes the generated root and non-covered assets and admits root-level, hook and stylesheet files", () => {
  expect(selectFiles(["vitest.config.mjs", ".claude/hooks/a.mjs", "assets/guide.md", "assets/fonts/a.woff2"]).codeFiles).toEqual(["vitest.config.mjs", ".claude/hooks/a.mjs"]);
  expect(selectFiles(["src/ui/a.css"]).codeFiles).toEqual(["src/ui/a.css"]);
  expect(selectFiles(["tools/a/index.html", "tools/a/view.js", "docs/a/index.html"]).codeFiles).toEqual(["tools/a/index.html", "tools/a/view.js"]);
});
