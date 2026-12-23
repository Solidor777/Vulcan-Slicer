// SPDX-License-Identifier: GPL-3.0-only
// Finds calls in a script that delete files permanently.
//
// A file a script removes must be recoverable, so a script reaches removal through the recycle bin
// and never through a file-system delete or a shelled-out delete command. The search follows real
// import bindings through the parsed syntax tree: a call is reported only when its callee resolves
// to a delete function of the file-system modules, or to a process-spawning function whose command
// is a delete command. A local function that shares a name with one resolves to nothing.
//
// Bound: a binding is followed by name through the whole file with no scope analysis, so a local
// that shadows an imported name is read as the import. Bound: a spawned command is read only when
// it is a string literal; a command built at run time is not resolvable and is not reported.

import ts from "typescript";

const FS_MODULES = new Set(["fs", "node:fs"]);
const FS_PROMISE_MODULES = new Set(["fs/promises", "node:fs/promises"]);
const PROCESS_MODULES = new Set(["child_process", "node:child_process"]);
const DELETE_FUNCTIONS = new Set(["rm", "rmSync", "rmdir", "rmdirSync", "unlink", "unlinkSync"]);
const SPAWN_FUNCTIONS = new Set(["exec", "execSync", "execFile", "execFileSync", "spawn", "spawnSync"]);
const DELETE_COMMANDS = new Set(["rm", "rmdir", "del", "erase", "rd", "ri", "unlink", "shred", "remove-item"]);

/** The module family a specifier names: `"fs"`, `"fsPromises"`, `"process"`, or `null`. */
function familyOf(specifier) {
  if (FS_MODULES.has(specifier)) return "fs";
  if (FS_PROMISE_MODULES.has(specifier)) return "fsPromises";
  if (PROCESS_MODULES.has(specifier)) return "process";
  return null;
}

/** A member of a module namespace: the `promises` object of the file-system module is a namespace. */
function memberOf(family, name) {
  if (family === "fs" && name === "promises") return { namespace: "fsPromises" };
  if (name === "default") return { namespace: family };
  return { family, name };
}

/** The module a `require("x")` or `import("x")` call loads, as a family, or `null`. */
function loadedFamily(node) {
  if (!ts.isCallExpression(node) || node.arguments.length !== 1) return null;
  const loads =
    node.expression.kind === ts.SyntaxKind.ImportKeyword ||
    (ts.isIdentifier(node.expression) && node.expression.text === "require");
  const arg = node.arguments[0];
  return loads && ts.isStringLiteralLike(arg) ? familyOf(arg.text) : null;
}

/** Removes the wrappers that do not change what an expression refers to. */
function unwrap(node) {
  let inner = node;
  while (ts.isParenthesizedExpression(inner) || ts.isAwaitExpression(inner)) inner = inner.expression;
  return inner;
}

/** Whether a command line's first word names a delete command, by base name without `.exe`. */
function isDeleteCommand(commandLine) {
  const word = commandLine.trim().split(/\s+/)[0] ?? "";
  const base = word.split(/[\\/]/).pop().toLowerCase().replace(/\.exe$/, "");
  return DELETE_COMMANDS.has(base);
}

/**
 * Every permanent-delete call in one script.
 * @param {string} path - the script's path, used as the parsed file's name.
 * @param {string} text - the script's source text.
 * @returns {Array<{line: number, call: string}>} one record per call, `line` 1-based; `call` is the
 * name of the API reached, so an alias reports the original name and a shelled-out delete reports
 * the process function.
 *
 * @example findPermanentDeletes("x.mjs", 'import { rmSync } from "node:fs";\nrmSync("a");\n') // [{ line: 2, call: "rmSync" }]
 */
export function findPermanentDeletes(path, text) {
  const source = ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.JS);
  // Local name -> what it is bound to: a module namespace or one member of a module.
  const bindings = new Map();

  const collect = (node) => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteralLike(node.moduleSpecifier)) {
      const family = familyOf(node.moduleSpecifier.text);
      const clause = node.importClause;
      if (family !== null && clause) {
        if (clause.name) bindings.set(clause.name.text, { namespace: family });
        const named = clause.namedBindings;
        if (named && ts.isNamespaceImport(named)) bindings.set(named.name.text, { namespace: family });
        if (named && ts.isNamedImports(named))
          for (const el of named.elements) bindings.set(el.name.text, memberOf(family, (el.propertyName ?? el.name).text));
      }
    }
    if (ts.isVariableDeclaration(node) && node.initializer) {
      const family = loadedFamily(unwrap(node.initializer));
      if (family !== null) {
        if (ts.isIdentifier(node.name)) bindings.set(node.name.text, { namespace: family });
        if (ts.isObjectBindingPattern(node.name))
          for (const el of node.name.elements) {
            const imported = el.propertyName ?? el.name;
            if (ts.isIdentifier(el.name) && (ts.isIdentifier(imported) || ts.isStringLiteralLike(imported)))
              bindings.set(el.name.text, memberOf(family, imported.text));
          }
      }
    }
    ts.forEachChild(node, collect);
  };
  collect(source);

  /** What an expression refers to: a namespace, a module member, or `null`. */
  const resolve = (expr) => {
    const node = unwrap(expr);
    if (ts.isIdentifier(node)) return bindings.get(node.text) ?? null;
    const loaded = loadedFamily(node);
    if (loaded !== null) return { namespace: loaded };
    let name = null;
    if (ts.isPropertyAccessExpression(node)) name = node.name.text;
    else if (ts.isElementAccessExpression(node) && ts.isStringLiteralLike(node.argumentExpression))
      name = node.argumentExpression.text;
    if (name === null) return null;
    const owner = resolve(node.expression);
    return owner?.namespace ? memberOf(owner.namespace, name) : null;
  };

  const found = [];
  const visit = (node) => {
    if (ts.isCallExpression(node)) {
      const target = resolve(node.expression);
      if (target?.name) {
        const deletes = (target.family === "fs" || target.family === "fsPromises") && DELETE_FUNCTIONS.has(target.name);
        const command = node.arguments[0];
        const shellsOut =
          target.family === "process" &&
          SPAWN_FUNCTIONS.has(target.name) &&
          command !== undefined &&
          ts.isStringLiteralLike(command) &&
          isDeleteCommand(command.text);
        if (deletes || shellsOut)
          found.push({ line: source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1, call: target.name });
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}
