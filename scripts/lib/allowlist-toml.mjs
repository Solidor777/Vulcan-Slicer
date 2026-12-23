// SPDX-License-Identifier: GPL-3.0-only
// Reads an approval list: `[[allow]]` tables of double-quoted string values.
//
// The reader throws on any line it does not understand. A line silently skipped would be an
// approval nobody granted or a stale entry nobody caught.

/**
 * Parses an approval list.
 * @param {string} text - the file's text; LF or CRLF.
 * @param {string} sourceName - the file's name, prefixed to an error.
 * @returns {Array<Record<string, string>>} one record per `[[allow]]` table, in file order.
 * @throws {Error} `<sourceName>:<line>: cannot parse. Expected [[allow]] or key = "value".` on any
 * other line, or on a key before the first table.
 */
export function parseAllowlistToml(text, sourceName) {
  const out = [];
  let cur = null;
  text.split("\n").forEach((raw, i) => {
    const line = raw.replace(/\r$/, "").trim();
    if (line === "" || line.startsWith("#")) return;
    if (line === "[[allow]]") {
      cur = {};
      out.push(cur);
      return;
    }
    const m = line.match(/^([a-z_]+)\s*=\s*"((?:[^"\\]|\\.)*)"$/);
    if (!m || cur === null) {
      throw new Error(`${sourceName}:${i + 1}: cannot parse. Expected [[allow]] or key = "value".`);
    }
    cur[m[1]] = m[2].replace(/\\(["\\])/g, "$1");
  });
  return out;
}
