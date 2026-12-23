// SPDX-License-Identifier: GPL-3.0-only
// The arithmetic of the profile page, with no drawing: which spans a window shows, which frame
// holds a time, the scope table of a frame or of the whole run, and the small helpers the drawing
// uses (axis ticks, time text, a colour for a name).
//
// A classic script with no import or export, so the page opens from disk: it adds its functions
// to the one global object `VulcanProfile`.

(function () {
  "use strict";

  const api = (globalThis.VulcanProfile = globalThis.VulcanProfile || {});

  /**
   * Splits the spans of one thread into one row for each depth.
   *
   * Scopes on one thread nest, so the spans of one depth do not overlap and stay sorted by start:
   * a row can be searched by bisection from both ends.
   * @param {{start: Float64Array, length: Float64Array, name: Int32Array, depth: Int32Array}} spans
   * @returns {Array<{start: Float64Array, length: Float64Array, name: Int32Array}>} the rows, by depth.
   */
  function rowsByDepth(spans) {
    const lists = [];
    for (let i = 0; i < spans.start.length; i++) {
      const depth = spans.depth[i];
      while (lists.length <= depth) lists.push({ start: [], length: [], name: [] });
      lists[depth].start.push(spans.start[i]);
      lists[depth].length.push(spans.length[i]);
      lists[depth].name.push(spans.name[i]);
    }
    return lists.map((row) => ({
      start: Float64Array.from(row.start),
      length: Float64Array.from(row.length),
      name: Int32Array.from(row.name),
    }));
  }

  /** The first index in `0..count` for which `before(index)` is false; `before` is true then false. */
  function bisect(count, before) {
    let lo = 0;
    let hi = count;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (before(mid)) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  /**
   * The spans of one row that overlap the window from `from` to `to`.
   * @param {ArrayLike<number>} starts - span starts, ascending; the spans do not overlap.
   * @param {ArrayLike<number>} lengths - span lengths, same unit.
   * @param {number} from - the window's start.
   * @param {number} to - the window's end.
   * @returns {[number, number]} the first index and one past the last; equal when none overlaps.
   */
  function visibleRange(starts, lengths, from, to) {
    const lo = bisect(starts.length, (i) => starts[i] + lengths[i] <= from);
    const hi = bisect(starts.length, (i) => starts[i] < to);
    return [lo, Math.max(lo, hi)];
  }

  /**
   * The frame that holds a time.
   * @param {{start: number[], work: number[], wait: number[]}} frames - milliseconds.
   * @param {number} timeMs - milliseconds from the run's start.
   * @returns {number} the frame's index, or -1 before the first frame and after the last one's wait.
   */
  function frameAt(frames, timeMs) {
    const index = bisect(frames.start.length, (i) => frames.start[i] <= timeMs) - 1;
    if (index < 0) return -1;
    const end = frames.start[index] + frames.work[index] + frames.wait[index];
    return index === frames.start.length - 1 && timeMs >= end ? -1 : index;
  }

  /** Nanoseconds in a millisecond: spans are in nanoseconds, the frames table in milliseconds. */
  const NS_PER_MS = 1e6;

  /** The depth of a column path below the frame: 1 for `interface`, 2 for `interface/draw`. */
  const depthOfPath = (path) => path.split("/").length;

  /**
   * The calls of each scope in one frame, counted from the frame's spans.
   *
   * A top-level span belongs to the frame it starts in, and the spans inside it go with it, as
   * the recorder counts them. A top-level span of a thread other than the one that marks frames
   * is also a call of that thread's own line. The file gives a frame's start to the nanosecond,
   * so the split matches the recorder's.
   * @param {object} profile - a parsed profile.
   * @param {Array<Array<{start: Float64Array, length: Float64Array, name: Int32Array}>>} rows - for
   * each thread, its rows from `rowsByDepth`.
   * @param {number} frameIndex - the frame.
   * @returns {Map<string, {calls: number, total: number, min: number, max: number}>} by scope
   * path, with the sum, the smallest and the largest call in milliseconds; empty when the frame's
   * spans were dropped.
   */
  function frameCalls(profile, rows, frameIndex) {
    const starts = profile.frames.start;
    // Rounded: a start read as milliseconds is a whole number of nanoseconds.
    const from = Math.round(starts[frameIndex] * NS_PER_MS);
    const to = frameIndex + 1 < starts.length ? Math.round(starts[frameIndex + 1] * NS_PER_MS) : Infinity;
    const found = new Map();
    const count = (path, lengthNs) => {
      const ms = lengthNs / NS_PER_MS;
      const entry = found.get(path);
      if (!entry) found.set(path, { calls: 1, total: ms, min: ms, max: ms });
      else {
        entry.calls += 1;
        entry.total += ms;
        entry.min = Math.min(entry.min, ms);
        entry.max = Math.max(entry.max, ms);
      }
    };
    rows.forEach((threadRows, thread) => {
      const top = threadRows[0];
      if (!top) return;
      const first = bisect(top.start.length, (i) => top.start[i] < from);
      const end = bisect(top.start.length, (i) => top.start[i] < to);
      for (let i = first; i < end; i++) {
        if (thread !== 0) count(`[${profile.threads[thread]}]`, top.length[i]);
        count(spanPath(profile, threadRows, thread, 0, i), top.length[i]);
        const rootEnd = top.start[i] + top.length[i];
        for (let depth = 1; depth < threadRows.length; depth++) {
          const row = threadRows[depth];
          const lo = bisect(row.start.length, (k) => row.start[k] < top.start[i]);
          const hi = bisect(row.start.length, (k) => row.start[k] < rootEnd);
          for (let k = lo; k < hi; k++) count(spanPath(profile, threadRows, thread, depth, k), row.length[k]);
        }
      }
    });
    return found;
  }

  /**
   * The scope table of one frame, or of the whole run.
   *
   * The whole run reads the summary. One frame reads its row of the frames table, which holds a
   * total for each scope: self time is the total less the totals of the scopes directly inside.
   * The call count and the smallest and largest call come from the frame's spans. A frame whose
   * spans were dropped has a call count only when the slowest-frames list holds it. The time no
   * scope covers is one value for a frame.
   * @param {object} profile - a parsed profile.
   * @param {number | null} frameIndex - a frame, or null for the whole run.
   * @param {Set<string>} hiddenGroups - groups whose scopes are left out.
   * @param {Array<Array<{start: Float64Array, length: Float64Array, name: Int32Array}>>} [rows] -
   * for each thread, its rows from `rowsByDepth`; made from the profile when left out.
   * @returns {Array<{path: string, name: string, group: string | null, depth: number, column: number, calls: number | null, total: number, self: number, mean: number | null, min: number | null, max: number | null}>}
   * `column` is the scope's column in the frames table, or -1 for a scope outside every frame.
   */
  function scopeTable(profile, frameIndex, hiddenGroups, rows) {
    const inFrame = profile.summary.filter((line) => line.root === "frame" && line.depth > 0);
    let table;
    if (frameIndex === null) {
      table = profile.summary
        .filter((line) => line.depth > 0)
        .map((line) => ({
          path: line.path,
          name: line.name,
          group: line.group,
          depth: line.depth,
          column: line.root === "frame" ? profile.columns.indexOf(line.path) : -1,
          calls: line.calls,
          total: line.total,
          self: line.self,
          mean: line.mean,
          min: line.min,
          max: line.max,
        }));
    } else {
      const values = profile.rows[frameIndex] || [];
      const slow = profile.slowest.find((entry) => entry.frame === frameIndex);
      const listed = new Map((slow ? slow.lines : []).map((line) => [line.path, line.calls]));
      const counted = frameCalls(profile, rows || profile.spans.map(rowsByDepth), frameIndex);
      table = profile.columns.map((path, column) => {
        const depth = depthOfPath(path);
        let inside = 0;
        profile.columns.forEach((other, i) => {
          if (other.startsWith(path + "/") && depthOfPath(other) === depth + 1) inside += values[i] || 0;
        });
        const total = values[column] || 0;
        const spans = counted.get(path);
        const uncovered = path === "[not-covered]";
        const count = spans ? spans.calls : uncovered ? 1 : listed.has(path) ? listed.get(path) : null;
        const line = inFrame.find((entry) => entry.path === path);
        return {
          path,
          name: path.slice(path.lastIndexOf("/") + 1),
          group: line ? line.group : null,
          depth,
          column,
          calls: count,
          total,
          self: Math.max(0, total - inside),
          mean: spans ? spans.total / spans.calls : count ? total / count : null,
          min: spans ? spans.min : uncovered ? total : null,
          max: spans ? spans.max : uncovered ? total : null,
        };
      });
    }
    return table.filter((row) => row.group === null || !hiddenGroups.has(row.group));
  }

  /**
   * The time of one scope in every frame.
   * @param {object} profile - a parsed profile.
   * @param {number} columnIndex - the scope's column in the frames table.
   * @returns {number[]} milliseconds, one value for each frame.
   */
  function scopeSeries(profile, columnIndex) {
    return profile.rows.map((row) => row[columnIndex] || 0);
  }

  /**
   * The path of one span as the frames table names it: the scopes around it, outermost first,
   * joined with `/`. A span of a thread other than the one that marks frames starts with the
   * thread's name in brackets.
   * @param {object} profile - a parsed profile.
   * @param {Array<{start: Float64Array, length: Float64Array, name: Int32Array}>} rows - the thread's rows, from `rowsByDepth`.
   * @param {number} thread - the thread's index.
   * @param {number} depth - the span's depth.
   * @param {number} index - the span's index in its row.
   * @returns {string} the path.
   */
  function spanPath(profile, rows, thread, depth, index) {
    const at = rows[depth].start[index];
    const parts = [profile.names[rows[depth].name[index]].name];
    for (let d = depth - 1; d >= 0; d--) {
      const row = rows[d];
      const holder = bisect(row.start.length, (i) => row.start[i] <= at) - 1;
      if (holder < 0) break;
      parts.unshift(profile.names[row.name[holder]].name);
    }
    const marksFrames = thread === 0 && profile.frames.start.length > 0;
    if (!marksFrames) parts.unshift(`[${profile.threads[thread]}]`);
    return parts.join("/");
  }

  /**
   * Round axis values inside a window: steps of 1, 2 or 5 times a power of ten.
   * @param {number} from - the window's start.
   * @param {number} to - the window's end.
   * @param {number} target - about how many values to return.
   * @returns {number[]} the values, ascending; empty for an empty window.
   */
  function ticks(from, to, target) {
    if (!(to > from)) return [];
    const rough = (to - from) / target;
    const power = 10 ** Math.floor(Math.log10(rough));
    const step = [1, 2, 5, 10].map((m) => m * power).find((s) => s >= rough);
    const places = Math.max(0, -Math.floor(Math.log10(step)));
    const values = [];
    for (let k = Math.ceil(from / step - 1e-9); k * step <= to + step * 1e-9; k++) {
      values.push(Number((k * step).toFixed(places)));
    }
    return values;
  }

  /**
   * A time as text with three figures, in milliseconds, microseconds or nanoseconds.
   * @param {number} ms - milliseconds.
   * @returns {string} the text, with its unit; `0` for zero.
   */
  function formatMs(ms) {
    if (ms === 0) return "0";
    const [value, unit] = ms >= 1 ? [ms, "ms"] : ms >= 0.001 ? [ms * 1e3, "µs"] : [ms * 1e6, "ns"];
    const places = value >= 100 ? 0 : value >= 10 ? 1 : 2;
    return `${value.toFixed(places)} ${unit}`;
  }

  /**
   * The palette slot of a scope name: the same slot every time the name is shown.
   * Hash: FNV-1a, 32 bits (Fowler, Noll and Vo).
   * @param {string} name - the scope's name.
   * @param {number} count - how many slots the palette has.
   * @returns {number} a slot from 0 to `count - 1`.
   */
  function colourIndex(name, count) {
    let hash = 0x811c9dc5;
    for (let i = 0; i < name.length; i++) {
      hash ^= name.charCodeAt(i);
      hash = Math.imul(hash, 0x01000193);
    }
    return (hash >>> 0) % count;
  }

  /**
   * The frame each column of the frame strip shows. With more frames than columns, a column
   * stands for a run of frames and shows the slowest of them, so a slow frame is never hidden.
   * @param {number[]} work - each frame's work time.
   * @param {number} width - the columns the strip has.
   * @returns {number[]} one frame index for each column in use.
   */
  function stripColumns(work, width) {
    const count = Math.min(work.length, Math.max(0, Math.floor(width)));
    const shown = [];
    for (let column = 0; column < count; column++) {
      const from = Math.floor((column * work.length) / count);
      const to = Math.floor(((column + 1) * work.length) / count);
      let slowest = from;
      for (let i = from + 1; i < to; i++) if (work[i] > work[slowest]) slowest = i;
      shown.push(slowest);
    }
    return shown;
  }

  /**
   * The column of the frame strip that stands for a frame, by the split `stripColumns` makes.
   * @param {number} frame - the frame's index.
   * @param {number} frames - how many frames there are.
   * @param {number} columns - how many columns the strip uses.
   * @returns {number} the column's index.
   */
  function columnOfFrame(frame, frames, columns) {
    let column = Math.floor((frame * columns) / frames);
    while (column + 1 < columns && Math.floor(((column + 1) * frames) / columns) <= frame) column++;
    return column;
  }

  Object.assign(api, {
    rowsByDepth,
    visibleRange,
    frameAt,
    scopeTable,
    scopeSeries,
    spanPath,
    ticks,
    formatMs,
    colourIndex,
    stripColumns,
    columnOfFrame,
  });
})();
