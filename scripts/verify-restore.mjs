/**
 * 校验战绩备份是否包含恢复所需的全套文件（N10）。
 *
 * 用法：
 *   npm run verify-restore -- "%APPDATA%\\hearthmate"
 *   npm run verify-restore -- path/to/backup-dir
 *
 * 检查活动快照、WAL、归档、pending 与清除日志；只报告，不改文件。
 *
 * 口径与应用本身一致（IR-C-10）：
 * - 活动快照 matches.json 只在压缩（100 次写操作）或清除时生成，新用户只有 WAL——
 *   快照与 WAL 至少其一即可；
 * - 归档 JSONL 按设计容忍崩溃留下的半行：坏行计为 skipped 并报数，不算失败；
 * - 目录里有 manifest.json（备份包）时逐文件核对 bytes / sha256。
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const arg = process.argv[2];
const fallback = process.env.APPDATA
  ? path.join(process.env.APPDATA, 'hearthmate')
  : path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dir = path.resolve(arg || fallback);

const EXPECTED = [
  { name: 'matches.json', kind: 'json-array', required: false },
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

/** JSONL：坏行（崩溃留下的半行）计为 skipped，与应用的读取口径一致 */
function checkJsonl(text) {
  let n = 0;
  let skipped = 0;
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    try {
      JSON.parse(line);
      n += 1;
    } catch {
      skipped += 1;
    }
  }
  return { n, skipped };
}

/** 备份包的 manifest：逐文件核对 bytes / sha256；返回问题条数 */
function checkManifest(root) {
  const file = path.join(root, 'manifest.json');
  if (!fs.existsSync(file)) return 0;
  let manifest;
  try {
    manifest = JSON.parse(read(file));
  } catch (err) {
    console.error(`INVALID manifest.json: ${err instanceof Error ? err.message : err}`);
    return 1;
  }
  const entries = Array.isArray(manifest?.entries) ? manifest.entries : [];
  let bad = 0;
  for (const entry of entries) {
    const target = path.join(root, String(entry?.name ?? ''));
    if (!fs.existsSync(target)) {
      console.error(`MANIFEST_MISSING ${entry?.name}`);
      bad += 1;
      continue;
    }
    const bytes = fs.readFileSync(target);
    const sha = createHash('sha256').update(bytes).digest('hex');
    if (bytes.length !== entry.bytes || sha !== entry.sha256) {
      console.error(`MANIFEST_MISMATCH ${entry.name} (bytes ${bytes.length}/${entry.bytes})`);
      bad += 1;
    }
  }
  console.log(`manifest: ${entries.length} entries checked`);
  return bad;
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
    else if (item.kind === 'jsonl') {
      const { n, skipped } = checkJsonl(text);
      extra = skipped ? ` records=${n} skipped=${skipped}` : ` records=${n}`;
    } else if (item.kind === 'json-object' || item.kind === 'journal') JSON.parse(text || '{}');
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

// 快照与 WAL 至少其一（写操作不足 100 次的新用户只有 WAL）
if (
  !fs.existsSync(path.join(dir, 'matches.json')) &&
  !fs.existsSync(path.join(dir, 'matches.json.wal'))
) {
  console.error('MISSING matches.json and matches.json.wal');
  failed += 1;
}
failed += checkManifest(dir);

const preClear = fs.readdirSync(dir).filter((name) => name.includes('.pre-clear-'));
if (preClear.length) {
  console.log(`pre-clear backups: ${preClear.join(', ')}`);
}

if (failed) {
  console.error(`VERIFY_FAIL ${failed}`);
  process.exit(1);
}
console.log('VERIFY_OK');
