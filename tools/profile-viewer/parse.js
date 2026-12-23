// SPDX-License-Identifier: GPL-3.0-only
// Reads the text of a profile file (format 1) into arrays the page draws from.
//
// A classic script with no import or export, so the page opens from disk: it adds `parse` to the
// one global object `VulcanProfile`. Times keep the file's units: the summary, the slowest
// frames and the frames table are milliseconds, spans are nanoseconds from the run's start.
//
// A file that is not a profile, or has another format number, is refused with a message. A file
// that is damaged further down is read as far as it goes: a line that cannot be read ends its
// section, and the profile carries a warning that names the line.

(function () {
  "use strict";

  const api = (globalThis.VulcanProfile = globalThis.VulcanProfile || {});

  /** The format number this page reads. */
  const FORMAT = 1;

  /** The deepest a span can be: the recorder keeps a span's depth in 16 bits. */
  const MAX_DEPTH = 65535;

  /** The sections after the header, by the start of their heading line, in file order. */
  const HEADINGS = [
    ["summary", "# summary"],
    ["slowest", "# slowest frames"],
    ["frames", "# frames (ms)"],
    ["names", "# names"],
    ["threads", "# threads"],
    ["spans", "# spans"],
  ];

  /** A field that must be a number, or NaN. An empty field is not a number. */
  const number = (field) => (field === undefined || field === "" ? NaN : Number(field));

  /** The fields of a line: text between runs of spaces. */
  const fields = (line) => line.trim().split(/ +/);

  /** A comma-separated list, where the word `none` or `all` stands for no list. */
  const list = (text) => (text === "none" || text === "all" ? [] : text.split(","));

  /** The indentation depth of a tree line: two spaces a level. */
  const depthOf = (line) => (line.length - line.trimStart().length) / 2;

  /**
   * The header of a profile from its first three lines, or an error message.
   * @param {string[]} lines - the lines of the file.
   * @returns {{header?: object, error?: string}}
   */
  function readHeader(lines) {
    const first = /^# vulcan profile (\d+)$/.exec(lines[0] || "");
    if (!first) {
      return { error: 'This is not a Vulcan Slicer profile: its first line is not "# vulcan profile" and a number.' };
    }
    const format = Number(first[1]);
    if (format !== FORMAT) {
      return { error: `This profile is format ${format}. This page reads format ${FORMAT}.` };
    }
    const build = /^# build (\S+); groups (\S+); scope cost (\d+) ns; gpu timing (\S+)$/.exec(lines[1] || "");
    const counts = /^# frames (\d+); frames without spans (\d+); groups not seen (\S+)$/.exec(lines[2] || "");
    if (!build || !counts) {
      return { error: "This is not a Vulcan Slicer profile: its second and third lines do not state the build and the frames." };
    }
    return {
      header: {
        format,
        build: build[1],
        groups: build[2] === "all" ? null : list(build[2]),
        scopeCostNs: Number(build[3]),
        gpuTiming: build[4],
        frames: Number(counts[1]),
        framesWithoutSpans: Number(counts[2]),
        groupsNotSeen: list(counts[3]),
      },
    };
  }

  /** The path of a tree line at `depth` named `name`, given the names of the lines above it. */
  function pathAt(stack, depth, name) {
    stack.length = depth;
    stack[depth] = name;
    return stack.slice(1).join("/");
  }

  /** Reads one summary line into `profile.summary`; false when the line cannot be read. */
  function readSummary(profile, line, state) {
    const f = fields(line);
    if (f.length !== 9) return false;
    const depth = depthOf(line);
    const values = f.slice(2, 8).map(number);
    const worst = f[8] === "-" ? null : number(f[8]);
    if (!Number.isInteger(depth) || values.some(Number.isNaN) || Number.isNaN(worst)) return false;
    if (depth === 0) state.root = f[0];
    profile.summary.push({
      name: f[0],
      group: f[1] === "-" ? null : f[1],
      depth,
      root: state.root,
      path: pathAt(state.stack, depth, f[0]),
      calls: values[0],
      total: values[1],
      self: values[2],
      mean: values[3],
      min: values[4],
      max: values[5],
      worstFrame: worst,
    });
    return true;
  }

  /** Reads one line of the slowest frames into `profile.slowest`; false when it cannot be read. */
  function readSlowest(profile, line, state) {
    const f = fields(line);
    const depth = depthOf(line);
    if (f.length !== 3 || !Number.isInteger(depth)) return false;
    const a = number(f[1]);
    const b = number(f[2]);
    if (Number.isNaN(a) || Number.isNaN(b)) return false;
    if (depth === 0) {
      if (f[0] !== "frame") return false;
      profile.slowest.push({ frame: a, work: b, lines: [] });
      return true;
    }
    const entry = profile.slowest.at(-1);
    if (!entry) return false;
    entry.lines.push({ depth, name: f[0], path: pathAt(state.stack, depth, f[0]), calls: a, ms: b });
    return true;
  }

  /** Reads one line of the frames table into `profile`; false when it cannot be read. */
  function readFrame(profile, line) {
    if (line.startsWith("# columns:")) {
      profile.columns = fields(line.slice("# columns:".length)).filter((path) => path !== "");
      return true;
    }
    const f = fields(line).map(number);
    if (f.length !== 4 + profile.columns.length || f.some(Number.isNaN)) return false;
    if (f[0] !== profile.frames.start.length) return false;
    profile.frames.start.push(f[1]);
    profile.frames.work.push(f[2]);
    profile.frames.wait.push(f[3]);
    profile.rows.push(f.slice(4));
    return true;
  }

  /** Reads one line of the names table into `profile.names`; false when it cannot be read. */
  function readName(profile, line) {
    const f = fields(line);
    if (f.length !== 3 || number(f[0]) !== profile.names.length) return false;
    profile.names.push({ group: f[1], name: f[2] });
    return true;
  }

  /** Reads one line of the threads table into `profile.threads`; false when it cannot be read. */
  function readThread(profile, line, state) {
    const f = fields(line);
    if (f.length !== 2 || number(f[0]) !== profile.threads.length) return false;
    profile.threads.push(f[1]);
    state.lists.push({ start: [], length: [], name: [], depth: [] });
    state.last.push(0);
    return true;
  }

  /** Reads one span line into the lists of its thread; false when it cannot be read. */
  function readSpan(profile, line, state) {
    const f = fields(line).map(number);
    if (f.length < 5 || f.length > 6 || f.some((value) => !Number.isInteger(value) || value < 0)) return false;
    const [thread, name, depth, delta, length] = f;
    const spans = state.lists[thread];
    if (!spans || name >= profile.names.length || depth > MAX_DEPTH) return false;
    state.last[thread] += delta;
    spans.start.push(state.last[thread]);
    spans.length.push(length);
    spans.name.push(name);
    spans.depth.push(depth);
    return true;
  }

  const READERS = {
    summary: readSummary,
    slowest: readSlowest,
    frames: readFrame,
    names: readName,
    threads: readThread,
    spans: readSpan,
  };

  /**
   * Reads the text of a profile file.
   * @param {string} text - the whole file; CRLF and LF line ends are both read.
   * @returns {{ok: true, profile: object} | {ok: false, error: string}} `profile` has `header`,
   * `summary` and `slowest` (tree lines with their paths), `frames` (`start`, `work`, `wait` in
   * milliseconds), `columns`, `rows` (the column values of each frame), `names`, `threads`,
   * `spans` (for each thread, `start` and `length` in nanoseconds, `name` ids and `depth`), and
   * `warnings`.
   */
  function parse(text) {
    const whole = String(text).replace(/\r\n/g, "\n");
    const lines = whole.split("\n");
    const head = readHeader(lines);
    if (head.error) return { ok: false, error: head.error };
    const profile = {
      header: head.header,
      summary: [],
      slowest: [],
      frames: { start: [], work: [], wait: [] },
      columns: [],
      rows: [],
      names: [],
      threads: [],
      spans: [],
      warnings: [],
    };
    // A complete file ends with a line end, so a last line without one is a line that was cut.
    const end = lines.length - 1;
    if (!whole.endsWith("\n")) {
      profile.warnings.push(`The file is cut off in the middle of line ${lines.length}; that line is left out.`);
    }
    const state = { root: "", stack: [], lists: [], last: [] };
    const seen = new Set();
    let section = null;
    let skipping = false;
    for (let i = 3; i < end; i++) {
      const line = lines[i];
      if (line === "") continue;
      const heading = HEADINGS.find(([, start]) => line.startsWith(start));
      if (heading) {
        section = heading[0];
        seen.add(section);
        skipping = false;
        state.stack = [];
        continue;
      }
      if (line.startsWith("# sections:") || section === null || skipping) continue;
      if (!READERS[section](profile, line, state)) {
        profile.warnings.push(`Line ${i + 1} cannot be read; the rest of the ${section} section is left out.`);
        skipping = true;
      }
    }
    const missing = HEADINGS.map(([name]) => name).filter((name) => !seen.has(name));
    if (missing.length > 0) {
      profile.warnings.push(`The file has no ${missing.join(", ")} section.`);
    }
    profile.spans = state.lists.map((spans) => ({
      start: Float64Array.from(spans.start),
      length: Float64Array.from(spans.length),
      name: Int32Array.from(spans.name),
      depth: Int32Array.from(spans.depth),
    }));
    return { ok: true, profile };
  }

  api.parse = parse;
})();
