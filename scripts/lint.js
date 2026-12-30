/**
 * Lightweight static linter for Ripple pure Node.js ESM codebase:
 * - Verifies syntax via `node --check` on every `.js` file in src/, scripts/, tests/
 * - Flags unsafe patterns (`eval(`, `new Function(`, `child_process` inside src/)
 * - Flags unfinished `TODO:` / `FIXME:` stubs inside src/
 */

import fs from 'node:fs/promises';
import path from 'node:path';
import { execFileSync } from 'node:child_process';

const ROOT = process.cwd();
const TARGET_DIRS = ['src', 'scripts', 'tests'];

async function walkJs(dir) {
  const out = [];
  let entries;
  try {
    entries = await fs.readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const e of entries) {
    const full = path.join(dir, e.name);
    if (e.isDirectory()) out.push(...(await walkJs(full)));
    else if (e.isFile() && e.name.endsWith('.js')) out.push(full);
  }
  return out;
}

const files = [];
for (const d of TARGET_DIRS) {
  files.push(...(await walkJs(path.join(ROOT, d))));
}

const errors = [];
for (const file of files) {
  const rel = path.relative(ROOT, file);
  try {
    execFileSync(process.execPath, ['--check', file], { stdio: 'pipe' });
  } catch (err) {
    errors.push(`Syntax error in ${rel}: ${err.stderr?.toString() || err.message}`);
    continue;
  }
  if (rel.startsWith(`src${path.sep}`)) {
    const content = await fs.readFile(file, 'utf8');
    if (/(?<![.\w])eval\s*\(/.test(content)) errors.push(`Forbidden eval() in ${rel}`);
    if (/\bnew\s+Function\s*\(/.test(content)) errors.push(`Forbidden new Function() in ${rel}`);
    if (/from\s+['"]node:child_process['"]/.test(content)) {
      errors.push(`Forbidden child_process import in runtime ${rel}`);
    }
    if (/\b(TODO|FIXME)\s*:/.test(content)) errors.push(`Unfinished TODO/FIXME in ${rel}`);
  }
}

if (errors.length > 0) {
  console.error(`Lint failed (${errors.length} issue(s)):`);
  for (const e of errors) console.error(`  - ${e}`);
  process.exit(1);
}
console.log(`Lint passed: ${files.length} JS files verified cleanly.`);
