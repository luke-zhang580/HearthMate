/**
 * 校验战绩备份是否包含恢复所需的全套文件（N10）。
 *
 * 用法：
 *   npm run verify-restore -- "%APPDATA%\\hearthmate"
 *   npm run verify-restore -- path/to/backup-dir
 *
 * 检查活动快照、WAL、归档、pending 与清除日志；只报告，不改文件。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const arg = process.argv[2];
const fallback = process.env.APPDATA
  ? path.join(process.env.APPDATA, 'hearthmate')
  : path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dir = path.resolve(arg || fallback);

const EXPECTED = [
  { name: 'matches.json', kind: 'json-array', required: true },
  { name: 'matches.json.wal', kind: 'optional-text', required: false },
  { name: 'matches.archive.jsonl', kind: 'jsonl', required: false },
  { name: 'pending-matches.json', kind: 'json-object', required: false },
  { name: 'matches.clear-journal.json', kind: 'journal', required: false },
];

function read(file) {
  return fs.readFileSync(file, 'utf8');
}

function checkJsonArray(text) {
  const v = JSON.parse(text);
  if (!Array.isArray(v)) throw new Error('root is not an array');
  return v.length;
}

function checkJsonl(text) {
  let n = 0;
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    JSON.parse(line);
    n += 1;
  }
  return n;
}

console.log(`verify-restore: ${dir}`);
if (!fs.existsSync(dir) || !fs.statSync(dir).isDirectory()) {
  console.error('VERIFY_FAIL directory missing');
  process.exit(1);
}

let failed = 0;
for (const item of EXPECTED) {
  const file = path.join(dir, item.name);
  const backups = fs
    .readdirSync(dir)
    .filter(
      (name) =>
        name.startsWith(item.name.replace(/\.jsonl?$/, '')) &&
        (name.includes('.pre-clear-') || name.includes('.clear-restore-')),
    )
    .sort();
  if (!fs.existsSync(file)) {
    if (item.required) {
      console.error(`MISSING ${item.name}`);
      failed += 1;
    } else {
      console.log(`ABSENT  ${item.name} (ok if never created)`);
    }
    if (backups.length) console.log(`  backups: ${backups.join(', ')}`);
    continue;
  }
  try {
    const text = read(file);
    let extra = '';
    if (item.kind === 'json-array') extra = ` records=${checkJsonArray(text)}`;
    else if (item.kind === 'jsonl') extra = ` records=${checkJsonl(text)}`;
    else if (item.kind === 'json-object' || item.kind === 'journal') JSON.parse(text || '{}');
    console.log(`OK      ${item.name}${extra}`);
    if (item.kind === 'journal') {
      const j = JSON.parse(text || '{}');
      if (j.phase === 'mutating') {
        console.error(
          '  journal still mutating — reopen the app to roll back, or copy *-clear-restore-* files back',
        );
        failed += 1;
      }
    }
  } catch (err) {
    console.error(`INVALID ${item.name}: ${err instanceof Error ? err.message : err}`);
    failed += 1;
  }
  if (backups.length) console.log(`  backups: ${backups.join(', ')}`);
}

const preClear = fs.readdirSync(dir).filter((name) => name.includes('.pre-clear-'));
if (preClear.length) {
  console.log(`pre-clear backups: ${preClear.join(', ')}`);
}

if (failed) {
  console.error(`VERIFY_FAIL ${failed}`);
  process.exit(1);
}
console.log('VERIFY_OK');
