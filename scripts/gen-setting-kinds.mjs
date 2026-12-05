#!/usr/bin/env node
// Generate the table the API checks `app_settings` writes against.
//
//   node scripts/gen-setting-kinds.mjs           # write src-tauri/src/commands/setting_kinds.json
//   node scripts/gen-setting-kinds.mjs --check   # fail if the checked-in file is stale
//
// Each field gets its kind ("number", "boolean", …; from its type when its default is null), or,
// when its type in `AppSettings` is a union of string literals, the list of
// those strings: the API refuses anything else, and the window reads anything
// else as the default. Read from types.ts so a new setting or choice is covered
// in the commit that adds it (`scripts/setting-kinds.test.mjs` runs the check).

import ts from "typescript";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TYPES = path.join(ROOT, "src/lib/types.ts");
export const OUTPUT = path.join(ROOT, "src-tauri/src/commands/setting_kinds.json");

/** Each `AppSettings` field whose type is only string literals (and null), with them, or one plain kind. */
export function choicesFromTypes() {
  const sf = ts.createSourceFile(TYPES, readFileSync(TYPES, "utf8"), ts.ScriptTarget.Latest, true);
  const aliases = new Map();
  sf.forEachChild((n) => ts.isTypeAliasDeclaration(n) && aliases.set(n.name.text, n.type));
  const literals = (t) => {
    if (ts.isUnionTypeNode(t)) {
      const parts = t.types.map(literals);
      return parts.every(Boolean) ? parts.flat() : null;
    }
    if (ts.isLiteralTypeNode(t)) return ts.isStringLiteral(t.literal) ? [t.literal.text] : t.literal.kind === ts.SyntaxKind.NullKeyword ? [] : null;
    if (ts.isTypeReferenceNode(t) && aliases.has(t.typeName.getText())) return literals(aliases.get(t.typeName.getText()));
    return null;
  };
  // `number | null` and the like: the kind of a setting whose default is null.
  const KEYWORDS = { [ts.SyntaxKind.StringKeyword]: "string", [ts.SyntaxKind.NumberKeyword]: "number", [ts.SyntaxKind.BooleanKeyword]: "boolean" };
  const nullable = (t) => {
    const kinds = ts.isUnionTypeNode(t) ? t.types.filter((u) => !(ts.isLiteralTypeNode(u) && u.literal.kind === ts.SyntaxKind.NullKeyword)) : [t];
    return kinds.length === 1 ? KEYWORDS[kinds[0].kind] : undefined;
  };
  const out = {};
  sf.forEachChild((n) => {
    if (!ts.isInterfaceDeclaration(n) || n.name.text !== "AppSettings") return;
    for (const m of n.members) {
      const l = m.type && literals(m.type);
      const kind = m.type && nullable(m.type);
      if (l?.length) out[m.name.getText()] = l;
      else if (kind) out[m.name.getText()] = kind;
    }
  });
  return out;
}

export async function generate() {
  const { DEFAULT_APP_SETTINGS: d } = await import(TYPES);
  const { kindOf } = await import(path.join(ROOT, "src/lib/settingKinds.ts"));
  const choices = choicesFromTypes();
  const table = Object.fromEntries(
    Object.keys(d).sort().filter((k) => d[k] !== null || choices[k]).map((k) => [k, choices[k] ?? kindOf(d[k])]),
  );
  return JSON.stringify(table, null, 1) + "\n";
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const next = await generate();
  if (process.argv.includes("--check")) {
    if ((existsSync(OUTPUT) ? readFileSync(OUTPUT, "utf8") : "") !== next) {
      console.error(`${OUTPUT} is stale — run: node scripts/gen-setting-kinds.mjs`);
      process.exit(1);
    }
  } else {
    writeFileSync(OUTPUT, next);
    console.log(`wrote ${OUTPUT}`);
  }
}
