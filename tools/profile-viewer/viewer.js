// SPDX-License-Identifier: GPL-3.0-only
// The profile page: opens a profile file and draws the frame strip, the tracks of spans, the
// scope table and the graph of one scope's time in every frame.
//
// A classic script, loaded after the parser and the layout script, whose functions it reads from
// the global object `VulcanProfile`. It adds `open(text, fileName)` to that object, so a
// script can show a profile without the file button. Nothing is fetched: the page reads only the
// file the user gives it.
//
// Units: the view and the frames are milliseconds from the run's start; spans are nanoseconds.

(function () {
  "use strict";

  const api = globalThis.VulcanProfile;

  /** The series colours: the dark-surface steps of the categorical palette, in its fixed order. */
  const PALETTE = ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263"];

  /** Nanoseconds in a millisecond. */
  const NS = 1e6;
  /** The width of the column of thread names beside the tracks, pixels. */
  const GUTTER = 132;
  /** The height of one row of spans, pixels. */
  const ROW = 18;
  /** The height of the time axis above the tracks, pixels. */
  const AXIS = 22;
  /** The space between two tracks, pixels. */
  const TRACK_GAP = 10;
  /** The narrowest span drawn as its own bar, pixels. Narrower spans share one mark a pixel. */
  const MIN_BAR = 1.5;
  /** The shortest time the tracks can be zoomed to, milliseconds. */
  const MIN_VIEW = 0.0005;
  /** The pointer travel that turns a press into a drag, pixels. */
  const DRAG_START = 4;

  const el = (id) => document.getElementById(id);
  const dom = {
    open: el("open"),
    file: el("file"),
    fileName: el("file-name"),
    facts: el("facts"),
    wholeRun: el("whole-run"),
    banner: el("banner"),
    page: el("page"),
    strip: el("strip"),
    timeline: el("timeline"),
    graph: el("graph"),
    groups: el("groups"),
    search: el("search"),
    tableTitle: el("table-title"),
    table: el("table"),
    tip: el("tip"),
  };

  const state = {
    /** The open profile, or null. */
    profile: null,
    /** For each thread, its spans in one row a depth. */
    rows: [],
    /** The end of the run, milliseconds. */
    end: 1,
    /** The time the tracks show, milliseconds. */
    view: { from: 0, to: 1 },
    /** The selected frame, or null for the whole run. */
    frame: null,
    /** The selected scope: its path and its column in the frames table (-1 when it has none). */
    scope: null,
    /** The groups that are hidden. */
    hidden: new Set(),
    /** The table's order: a column key and 1 or -1, or null for the order of the file. */
    sort: null,
    /** The text the table is searched for, lower case. */
    search: "",
    /** The span under the pointer: thread, depth and index in its row; or null. */
    hover: null,
    /** What the strip and the graph last drew, for finding the frame under the pointer. */
    stripDrawn: null,
    graphDrawn: null,
  };

  /** The value of a colour variable of the page. */
  const colour = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

  /** The colour of a scope name. */
  const colourOf = (name) => PALETTE[api.colourIndex(name, PALETTE.length)];

  /** A number of milliseconds with three decimals, as the file writes it. */
  const ms3 = (value) => (value === null ? "–" : value === 0 ? "0" : value.toFixed(3));

  /**
   * Sizes a canvas to its box at the screen's pixel density and returns its drawing context and
   * its size in CSS pixels.
   */
  function fit(canvas) {
    const ratio = window.devicePixelRatio || 1;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    canvas.width = Math.max(1, Math.round(width * ratio));
    canvas.height = Math.max(1, Math.round(height * ratio));
    const ctx = canvas.getContext("2d");
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.font = '11px system-ui, "Segoe UI", Roboto, sans-serif';
    ctx.textBaseline = "middle";
    return { ctx, width, height };
  }

  /** The first index from `lo` to `hi` whose value in `values` is at least `wanted`. */
  function lowerBound(values, wanted, lo, hi) {
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (values[mid] < wanted) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  /** The largest value of `values` at the indices `picked`. */
  function largest(values, picked) {
    let max = 0;
    for (const index of picked) if (values[index] > max) max = values[index];
    return max;
  }

  // ---- messages -------------------------------------------------------------------------------

  /** Shows `lines` in the banner, as an error or as a warning; no lines hides it. */
  function showBanner(lines, isError) {
    dom.banner.hidden = lines.length === 0;
    dom.banner.classList.toggle("error", isError);
    dom.banner.replaceChildren(
      ...lines.map((line) => {
        const p = document.createElement("p");
        p.textContent = (isError ? "Cannot open the file. " : "Warning: ") + line;
        return p;
      }),
    );
  }

  // ---- opening a file -------------------------------------------------------------------------

  /**
   * Shows the profile in `text`. A text that cannot be read shows its reason in the banner and
   * leaves the profile already on the page.
   * @param {string} text - the text of a profile file.
   * @param {string} fileName - the name shown beside the file button.
   * @returns {boolean} whether the profile was shown.
   */
  function open(text, fileName) {
    const result = api.parse(text);
    if (!result.ok) {
      showBanner([`${fileName}: ${result.error}`], true);
      return false;
    }
    const profile = result.profile;
    state.profile = profile;
    state.rows = profile.spans.map(api.rowsByDepth);
    let end = 0;
    const frames = profile.frames;
    const last = frames.start.length - 1;
    if (last >= 0) end = frames.start[last] + frames.work[last] + frames.wait[last];
    for (const spans of profile.spans) {
      for (let i = 0; i < spans.start.length; i++) {
        const stop = (spans.start[i] + spans.length[i]) / NS;
        if (stop > end) end = stop;
      }
    }
    state.end = end > 0 ? end : 1;
    state.view = { from: 0, to: state.end };
    state.frame = null;
    state.scope = null;
    state.hidden = new Set();
    state.sort = null;
    state.hover = null;
    dom.page.classList.remove("empty");
    dom.fileName.textContent = fileName;
    const header = profile.header;
    dom.facts.textContent = [
      `${header.build} build`,
      `${header.frames} frames`,
      `groups: ${header.groups ? header.groups.join(", ") : "all"}`,
      `one scope costs ${header.scopeCostNs} ns`,
      `GPU timing: ${header.gpuTiming}`,
      header.framesWithoutSpans > 0 ? `${header.framesWithoutSpans} frames have no spans` : "",
      header.groupsNotSeen.length > 0 ? `groups not seen: ${header.groupsNotSeen.join(", ")}` : "",
    ]
      .filter((fact) => fact !== "")
      .join(" · ");
    showBanner(profile.warnings, false);
    buildGroups();
    drawAll();
    return true;
  }

  /** Reads `file` and shows it. */
  function openFile(file) {
    file.text().then(
      (text) => open(text, file.name),
      () => showBanner([`${file.name}: the file cannot be read.`], true),
    );
  }

  // ---- groups ---------------------------------------------------------------------------------

  /** Fills the group boxes from the groups of the open profile. */
  function buildGroups() {
    const names = [...new Set(state.profile.names.map((entry) => entry.group))].sort();
    const legend = dom.groups.querySelector("legend");
    dom.groups.replaceChildren(
      legend,
      ...names.map((group) => {
        const label = document.createElement("label");
        const box = document.createElement("input");
        box.type = "checkbox";
        box.checked = true;
        box.addEventListener("change", () => {
          if (box.checked) state.hidden.delete(group);
          else state.hidden.add(group);
          drawTimeline();
          drawTable();
        });
        label.append(box, group);
        return label;
      }),
    );
  }

  // ---- selection ------------------------------------------------------------------------------

  /** Selects `frame` and moves the tracks to it; null selects the whole run. */
  function selectFrame(frame) {
    state.frame = frame;
    const frames = state.profile.frames;
    if (frame === null) {
      state.view = { from: 0, to: state.end };
    } else {
      const length = frames.work[frame] + frames.wait[frame];
      const pad = Math.max(length * 0.04, MIN_VIEW);
      state.view = { from: frames.start[frame] - pad, to: frames.start[frame] + length + pad };
    }
    drawAll();
  }

  /** Selects the scope at `path`; selecting the selected scope clears the selection. */
  function selectScope(path) {
    const same = state.scope && state.scope.path === path;
    state.scope = same ? null : { path, column: state.profile.columns.indexOf(path) };
    drawTable();
    drawGraph();
  }

  // ---- the frame strip and the graph ------------------------------------------------------------

  /**
   * Draws one bar a frame from `values` into `canvas`, with `title` above them, and returns what
   * is needed to find the frame under a pointer. With more frames than pixels a bar stands for a
   * run of frames and shows the largest value among them.
   */
  function drawBars(canvas, values, title) {
    const { ctx, width, height } = fit(canvas);
    const left = 8;
    const top = 20;
    const bottom = 5;
    const plotWidth = Math.max(1, width - left * 2);
    const plotHeight = Math.max(1, height - top - bottom);
    ctx.fillStyle = colour("--surface-1");
    ctx.fillRect(0, 0, width, height);
    const per = values.length > 0 ? Math.min(14, Math.max(1, Math.floor(plotWidth / values.length))) : 1;
    const columns = api.stripColumns(values, Math.floor(plotWidth / per));
    const gap = per >= 8 ? 2 : per >= 3 ? 1 : 0;
    const max = largest(values, columns);
    const chosen = state.frame === null ? -1 : api.columnOfFrame(state.frame, values.length, columns.length);
    const accent = colour("--accent");
    const ink = colour("--text-primary");
    columns.forEach((frame, column) => {
      const value = values[frame];
      const bar = max > 0 && value > 0 ? Math.max(1, Math.round((value / max) * plotHeight)) : 0;
      ctx.fillStyle = column === chosen ? ink : accent;
      ctx.fillRect(left + column * per, top + plotHeight - bar, per - gap, bar);
      if (column === chosen && bar === 0) ctx.fillRect(left + column * per, top + plotHeight - 1, per - gap, 1);
    });
    ctx.fillStyle = colour("--border");
    ctx.fillRect(left, top + plotHeight, plotWidth, 1);
    ctx.fillStyle = colour("--text-secondary");
    ctx.textAlign = "left";
    ctx.fillText(title, left, 10);
    ctx.textAlign = "right";
    ctx.fillText(values.length > 0 ? `tallest bar ${api.formatMs(max)}` : "", width - left, 10);
    return { columns, per, left, values };
  }

  /** The frame a pointer at `x` is over in a drawing of `drawBars`, or -1. */
  function frameUnder(drawn, x) {
    if (!drawn) return -1;
    const column = Math.floor((x - drawn.left) / drawn.per);
    return column >= 0 && column < drawn.columns.length ? drawn.columns[column] : -1;
  }

  /** Draws the frame strip: the work time of every frame. */
  function drawStrip() {
    const frames = state.profile.frames;
    const title =
      state.frame === null
        ? `Work time of each frame · ${frames.start.length} frames`
        : `Work time of each frame · frame ${state.frame} selected: ${api.formatMs(frames.work[state.frame])}`;
    state.stripDrawn = drawBars(dom.strip, frames.work, title);
  }

  /** Draws the graph: the selected scope's time in every frame. */
  function drawGraph() {
    const scope = state.scope;
    if (!scope || scope.column < 0) {
      const { ctx, width, height } = fit(dom.graph);
      ctx.fillStyle = colour("--surface-1");
      ctx.fillRect(0, 0, width, height);
      ctx.fillStyle = colour("--text-secondary");
      ctx.textAlign = "center";
      const text = scope
        ? `${scope.path} ran outside every frame, so it has no time for each frame.`
        : "Select a scope in the table or on a track to see its time in every frame.";
      ctx.fillText(text, width / 2, height / 2);
      state.graphDrawn = null;
      return;
    }
    const series = api.scopeSeries(state.profile, scope.column);
    state.graphDrawn = drawBars(dom.graph, series, `${scope.path} · time in each frame`);
  }

  // ---- the tracks -----------------------------------------------------------------------------

  /** Where each thread's track sits: its top, its rows, and the height of them all. */
  function trackLayout() {
    let y = AXIS + 4;
    const tracks = state.rows.map((rows, thread) => {
      const track = { thread, y, depths: Math.max(1, rows.length) };
      y += track.depths * ROW + TRACK_GAP;
      return track;
    });
    return { tracks, height: y };
  }

  /** `text` shortened with an ellipsis to fit `room` pixels; empty when nothing fits. */
  function clipped(ctx, text, room) {
    if (ctx.measureText(text).width <= room) return text;
    let keep = text.length - 1;
    while (keep > 2 && ctx.measureText(text.slice(0, keep) + "…").width > room) keep--;
    return keep > 2 ? text.slice(0, keep) + "…" : "";
  }

  /** Draws the time axis, the frame lines, and every track's spans for the time in view. */
  function drawTimeline() {
    const profile = state.profile;
    const { tracks, height: tall } = trackLayout();
    dom.timeline.style.height = `${tall}px`;
    const { ctx, width, height } = fit(dom.timeline);
    const { from, to } = state.view;
    const plotWidth = Math.max(1, width - GUTTER);
    const scale = plotWidth / (to - from);
    const x = (timeMs) => GUTTER + (timeMs - from) * scale;
    const secondary = colour("--text-secondary");
    const primary = colour("--text-primary");
    const onSeries = colour("--on-series");
    const merged = colour("--merged");
    ctx.fillStyle = colour("--surface-1");
    ctx.fillRect(0, 0, width, height);

    ctx.save();
    ctx.beginPath();
    ctx.rect(GUTTER, 0, plotWidth, height);
    ctx.clip();

    // The selected frame: its work, then its wait, lighter.
    const frames = profile.frames;
    if (state.frame !== null) {
      const start = frames.start[state.frame];
      const work = frames.work[state.frame];
      ctx.fillStyle = colour("--band");
      ctx.fillRect(x(start), AXIS, work * scale, height - AXIS);
      ctx.fillRect(x(start), AXIS, (work + frames.wait[state.frame]) * scale, height - AXIS);
    }

    // Axis values, and a line where each frame starts when the frames are wide enough to tell
    // apart.
    ctx.fillStyle = colour("--grid");
    const firstFrame = Math.max(0, lowerBound(frames.start, from, 0, frames.start.length) - 1);
    const lastFrame = lowerBound(frames.start, to, 0, frames.start.length);
    if (lastFrame - firstFrame < plotWidth / 4) {
      for (let i = firstFrame; i < lastFrame; i++) ctx.fillRect(Math.round(x(frames.start[i])), AXIS, 1, height - AXIS);
    }
    ctx.fillStyle = secondary;
    ctx.textAlign = "left";
    // A view of ten seconds or more is labelled in seconds.
    const inSeconds = to - from >= 10000;
    for (const tick of api.ticks(from, to, Math.max(2, Math.floor(plotWidth / 120)))) {
      ctx.fillRect(Math.round(x(tick)), AXIS - 5, 1, 5);
      ctx.fillText(inSeconds ? `${tick / 1000} s` : `${tick} ms`, x(tick) + 4, AXIS / 2);
    }

    for (const track of tracks) {
      const rows = state.rows[track.thread];
      rows.forEach((row, depth) => {
        const y = track.y + depth * ROW;
        const [lo, hi] = api.visibleRange(row.start, row.length, from * NS, to * NS);
        let i = lo;
        while (i < hi) {
          const entry = profile.names[row.name[i]];
          const shown = !state.hidden.has(entry.group);
          const left = x(row.start[i] / NS);
          const wide = (row.length[i] / NS) * scale;
          if (wide < MIN_BAR) {
            // Spans narrower than a pixel share one mark for their pixel; the next span looked
            // at is the first that starts in a later pixel.
            const pixel = Math.floor(left);
            if (shown) {
              ctx.fillStyle = merged;
              ctx.fillRect(pixel, y + 1, 1, ROW - 2);
            }
            const next = (from + (pixel + 1 - GUTTER) / scale) * NS;
            i = Math.max(i + 1, lowerBound(row.start, next, i + 1, hi));
            continue;
          }
          if (shown) {
            const hovered =
              state.hover && state.hover.thread === track.thread && state.hover.depth === depth && state.hover.index === i;
            ctx.fillStyle = colourOf(entry.name);
            ctx.fillRect(left, y + 1, Math.max(1, wide - 1), ROW - 2);
            if (hovered) {
              ctx.strokeStyle = primary;
              ctx.lineWidth = 2;
              ctx.strokeRect(left + 1, y + 2, Math.max(1, wide - 3), ROW - 4);
            }
            // A bar that starts left of the view keeps its label in view.
            const textLeft = Math.max(left, GUTTER) + 4;
            const room = left + wide - textLeft - 5;
            if (room > 24) {
              const time = api.formatMs(row.length[i] / NS);
              const label = clipped(ctx, `${entry.name}  ${time}`, room) || clipped(ctx, entry.name, room);
              ctx.fillStyle = onSeries;
              ctx.fillText(label, textLeft, y + ROW / 2 + 0.5);
            }
          }
          i++;
        }
      });
    }
    ctx.restore();

    // Thread names, in the column left of the tracks.
    ctx.fillStyle = colour("--surface-1");
    ctx.fillRect(0, 0, GUTTER, height);
    ctx.fillStyle = colour("--border");
    ctx.fillRect(GUTTER - 1, 0, 1, height);
    ctx.textAlign = "left";
    for (const track of tracks) {
      ctx.fillStyle = primary;
      ctx.fillText(clipped(ctx, profile.threads[track.thread], GUTTER - 16), 8, track.y + ROW / 2);
      ctx.fillStyle = colour("--grid");
      ctx.fillRect(0, track.y + track.depths * ROW + TRACK_GAP / 2, width, 1);
    }
    ctx.fillStyle = secondary;
    ctx.fillText("time from the start", 8, AXIS / 2);
  }

  /** The span under a pointer at `px`, `py` on the tracks, or null. */
  function spanUnder(px, py) {
    if (px < GUTTER) return null;
    const { tracks } = trackLayout();
    const track = tracks.find((t) => py >= t.y && py < t.y + t.depths * ROW);
    if (!track) return null;
    const depth = Math.floor((py - track.y) / ROW);
    const row = state.rows[track.thread][depth];
    if (!row) return null;
    const plotWidth = Math.max(1, dom.timeline.clientWidth - GUTTER);
    const perPixel = ((state.view.to - state.view.from) / plotWidth) * NS;
    const at = (state.view.from + (px - GUTTER) * (perPixel / NS)) * NS;
    const index = lowerBound(row.start, at + 1e-9, 0, row.start.length) - 1;
    if (index < 0) return null;
    // A span narrower than a pixel is still found anywhere on its pixel.
    if (at >= row.start[index] + Math.max(row.length[index], perPixel)) return null;
    if (state.hidden.has(state.profile.names[row.name[index]].group)) return null;
    return { thread: track.thread, depth, index };
  }

  // ---- the table ------------------------------------------------------------------------------

  /** Draws the scope table of the selected frame, or of the whole run. */
  function drawTable() {
    const profile = state.profile;
    const frames = profile.frames;
    dom.tableTitle.textContent =
      state.frame === null
        ? `Scopes of the whole run · ${frames.start.length} frames`
        : `Scopes of frame ${state.frame} · ${api.formatMs(frames.work[state.frame])} work, ${api.formatMs(frames.wait[state.frame])} wait`;
    let rows = api.scopeTable(profile, state.frame, state.hidden, state.rows);
    if (state.frame !== null) rows = rows.filter((row) => row.total > 0);
    if (state.search !== "") rows = rows.filter((row) => row.path.toLowerCase().includes(state.search));
    const sort = state.sort;
    if (sort) {
      const text = sort.key === "path" || sort.key === "group";
      rows = [...rows].sort((a, b) => {
        const left = a[sort.key];
        const right = b[sort.key];
        if (left === right) return 0;
        if (left === null) return 1;
        if (right === null) return -1;
        return (text ? String(left).localeCompare(String(right)) : left - right) * sort.direction;
      });
    }
    for (const th of dom.table.querySelectorAll("th")) {
      if (sort && th.dataset.key === sort.key) th.setAttribute("aria-sort", sort.direction > 0 ? "ascending" : "descending");
      else th.removeAttribute("aria-sort");
    }
    const body = dom.table.tBodies[0];
    body.replaceChildren(
      ...rows.map((row) => {
        const tr = document.createElement("tr");
        const cell = (text, className) => {
          const td = document.createElement("td");
          td.textContent = text;
          if (className) td.className = className;
          tr.append(td);
          return td;
        };
        // In the order of the file the name is indented as the tree is; sorted, the whole path
        // is shown, since the lines above no longer say where a scope sits.
        const scope = cell(sort ? row.path : row.name, "text scope");
        scope.title = row.path;
        if (!sort) scope.style.paddingLeft = `${8 + (row.depth - 1) * 14}px`;
        if (row.group !== null) {
          const swatch = document.createElement("span");
          swatch.className = "swatch";
          swatch.style.background = colourOf(row.name);
          scope.prepend(swatch);
        }
        cell(row.group === null ? "–" : row.group, "text group");
        cell(row.calls === null ? "–" : String(row.calls), row.calls === null ? "none" : "");
        for (const key of ["total", "self", "mean", "min", "max"]) cell(ms3(row[key]), row[key] === null ? "none" : "");
        if (state.scope && state.scope.path === row.path) tr.classList.add("selected");
        tr.addEventListener("click", () => selectScope(row.path));
        return tr;
      }),
    );
  }

  // ---- everything -----------------------------------------------------------------------------

  /** Draws every part of the page from the state. */
  function drawAll() {
    if (!state.profile) return;
    dom.wholeRun.disabled = state.frame === null && state.view.from === 0 && state.view.to === state.end;
    drawStrip();
    drawTimeline();
    drawGraph();
    drawTable();
  }

  // ---- the tip --------------------------------------------------------------------------------

  /** Shows the tip with a heading and lines beside the pointer of `event`. */
  function showTip(event, heading, lines) {
    const strong = document.createElement("strong");
    strong.textContent = heading;
    dom.tip.replaceChildren(
      strong,
      ...lines.map((line) => {
        const span = document.createElement("span");
        span.textContent = line;
        return span;
      }),
    );
    dom.tip.hidden = false;
    const box = dom.tip.getBoundingClientRect();
    const x = Math.min(event.clientX + 14, window.innerWidth - box.width - 8);
    const y = event.clientY + 16 + box.height > window.innerHeight ? event.clientY - box.height - 10 : event.clientY + 16;
    dom.tip.style.left = `${Math.max(8, x)}px`;
    dom.tip.style.top = `${Math.max(8, y)}px`;
  }

  /** Hides the tip. */
  function hideTip() {
    dom.tip.hidden = true;
  }

  /** The position of a pointer event inside `canvas`, CSS pixels. */
  function inside(canvas, event) {
    const box = canvas.getBoundingClientRect();
    return { x: event.clientX - box.left, y: event.clientY - box.top };
  }

  // ---- events ---------------------------------------------------------------------------------

  dom.open.addEventListener("click", () => dom.file.click());
  dom.file.addEventListener("change", () => {
    if (dom.file.files.length > 0) openFile(dom.file.files[0]);
    dom.file.value = "";
  });
  window.addEventListener("dragover", (event) => {
    event.preventDefault();
    dom.page.classList.add("dropping");
  });
  window.addEventListener("dragleave", () => dom.page.classList.remove("dropping"));
  window.addEventListener("drop", (event) => {
    event.preventDefault();
    dom.page.classList.remove("dropping");
    if (event.dataTransfer.files.length > 0) openFile(event.dataTransfer.files[0]);
  });
  dom.wholeRun.addEventListener("click", () => selectFrame(null));
  dom.search.addEventListener("input", () => {
    state.search = dom.search.value.trim().toLowerCase();
    if (state.profile) drawTable();
  });
  for (const th of dom.table.querySelectorAll("th")) {
    th.querySelector("button").addEventListener("click", () => {
      const key = th.dataset.key;
      const text = key === "path" || key === "group";
      // First press: largest first for a number, A to Z for text. Second: the other way. Third:
      // back to the order of the file.
      const first = text ? 1 : -1;
      if (!state.sort || state.sort.key !== key) state.sort = { key, direction: first };
      else if (state.sort.direction === first) state.sort = { key, direction: -first };
      else state.sort = null;
      if (state.profile) drawTable();
    });
  }

  for (const [canvas, drawnKey, what] of [
    [dom.strip, "stripDrawn", "work"],
    [dom.graph, "graphDrawn", "time"],
  ]) {
    canvas.addEventListener("pointermove", (event) => {
      const drawn = state[drawnKey];
      const frame = frameUnder(drawn, inside(canvas, event).x);
      if (frame < 0) return hideTip();
      const frames = state.profile.frames;
      const lines = [`${what} ${api.formatMs(drawn.values[frame])}`];
      if (what === "time") lines.push(`frame work ${api.formatMs(frames.work[frame])}`);
      else lines.push(`wait ${api.formatMs(frames.wait[frame])}`);
      lines.push(`starts at ${ms3(frames.start[frame])} ms`);
      return showTip(event, `frame ${frame}`, lines);
    });
    canvas.addEventListener("pointerleave", hideTip);
    canvas.addEventListener("click", (event) => {
      const frame = frameUnder(state[drawnKey], inside(canvas, event).x);
      if (frame >= 0) selectFrame(frame === state.frame ? null : frame);
    });
  }

  /** A press on the tracks that may become a drag: where it began and the view then. */
  let press = null;

  dom.timeline.addEventListener("pointerdown", (event) => {
    if (!state.profile) return;
    press = { x: event.clientX, view: { ...state.view }, dragged: false };
    dom.timeline.setPointerCapture(event.pointerId);
  });
  dom.timeline.addEventListener("pointermove", (event) => {
    if (!state.profile) return;
    if (press) {
      const moved = event.clientX - press.x;
      if (!press.dragged && Math.abs(moved) < DRAG_START) return;
      press.dragged = true;
      dom.timeline.classList.add("dragging");
      hideTip();
      const plotWidth = Math.max(1, dom.timeline.clientWidth - GUTTER);
      const shift = (moved / plotWidth) * (press.view.to - press.view.from);
      state.view = { from: press.view.from - shift, to: press.view.to - shift };
      dom.wholeRun.disabled = false;
      drawTimeline();
      return;
    }
    const at = inside(dom.timeline, event);
    const found = spanUnder(at.x, at.y);
    const changed = JSON.stringify(found) !== JSON.stringify(state.hover);
    state.hover = found;
    if (changed) drawTimeline();
    if (!found) return hideTip();
    const profile = state.profile;
    const row = state.rows[found.thread][found.depth];
    const entry = profile.names[row.name[found.index]];
    const start = row.start[found.index] / NS;
    const frame = api.frameAt(profile.frames, start);
    showTip(event, entry.name, [
      `group ${entry.group} · thread ${profile.threads[found.thread]}`,
      `length ${api.formatMs(row.length[found.index] / NS)}`,
      `starts at ${ms3(start)} ms`,
      frame < 0 ? "outside every frame" : `in frame ${frame}`,
    ]);
  });
  dom.timeline.addEventListener("pointerup", (event) => {
    const was = press;
    press = null;
    dom.timeline.classList.remove("dragging");
    if (!was || was.dragged || !state.profile) return;
    const at = inside(dom.timeline, event);
    const found = spanUnder(at.x, at.y);
    if (found) selectScope(api.spanPath(state.profile, state.rows[found.thread], found.thread, found.depth, found.index));
  });
  dom.timeline.addEventListener("pointercancel", () => {
    press = null;
    dom.timeline.classList.remove("dragging");
  });
  dom.timeline.addEventListener("pointerleave", () => {
    hideTip();
    if (state.hover) {
      state.hover = null;
      drawTimeline();
    }
  });
  dom.timeline.addEventListener(
    "wheel",
    (event) => {
      if (!state.profile) return;
      event.preventDefault();
      const plotWidth = Math.max(1, dom.timeline.clientWidth - GUTTER);
      const { from, to } = state.view;
      const length = to - from;
      if (event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
        const shift = ((event.deltaX || event.deltaY) / plotWidth) * length;
        state.view = { from: from + shift, to: to + shift };
      } else {
        // Zoom about the time under the pointer.
        const share = Math.min(1, Math.max(0, (inside(dom.timeline, event).x - GUTTER) / plotWidth));
        const anchor = from + share * length;
        const next = Math.min(state.end * 1.5, Math.max(MIN_VIEW, length * 1.0015 ** event.deltaY));
        state.view = { from: anchor - share * next, to: anchor + (1 - share) * next };
      }
      dom.wholeRun.disabled = false;
      hideTip();
      drawTimeline();
    },
    { passive: false },
  );

  new ResizeObserver(() => drawAll()).observe(dom.page);

  api.open = open;
})();
