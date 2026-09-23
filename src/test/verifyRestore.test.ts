import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

const REPO_ROOT = path.join(__dirname, '..', '..');
const SCRIPT = path.join(REPO_ROOT, 'scripts', 'verify-restore.mjs');

function run(dir: string): { status: number | null; out: string } {
  const r = spawnSync(process.execPath, [SCRIPT, dir], { encoding: 'utf8' });
  return { status: r.status, out: `${r.stdout}${r.stderr}` };
}

function tmp(files: Record<string, string>): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-verify-restore-'));
  for (const [name, body] of Object.entries(files)) fs.writeFileSync(path.join(dir, name), body);
  return dir;
}

test('IR-C-10：只有 WAL（写操作不足 100 次的新用户）也算完整', () => {
  const wal =
    '\n{"op":"append","rec":{"ts":1,"result":"WON"}}\n\n{"op":"append","rec":{"ts":2,"result":"LOST"}}\n';
  const r = run(tmp({ 'matches.json.wal': wal }));
  assert.equal(r.status, 0, r.out);
  assert.match(r.out, /VERIFY_OK/);
});

test('IR-C-10：归档里的崩溃半行计为 skipped，不算失败（应用按设计容忍它）', () => {
  const r = run(
    tmp({
      'matches.json': '[]',
      'matches.archive.jsonl': '{"ts":1,"result":"WON"}\n{"ts":2,"res',
    }),
  );
  assert.equal(r.status, 0, r.out);
  assert.match(r.out, /records=1 skipped=1/);
});

test('IR-C-10：快照与 WAL 都没有仍失败；manifest 的 bytes / sha256 对不上也失败', () => {
  assert.equal(run(tmp({ 'settings.json': '{}' })).status, 1);
  const body = '[]';
  const sha = createHash('sha256').update(body).digest('hex');
  const good = tmp({
    'matches.json': body,
    'manifest.json': JSON.stringify({
      entries: [{ name: 'matches.json', bytes: body.length, sha256: sha }],
    }),
  });
  assert.equal(run(good).status, 0, run(good).out);
  const bad = tmp({
    'matches.json': body,
    'manifest.json': JSON.stringify({
      entries: [{ name: 'matches.json', bytes: body.length, sha256: '0'.repeat(64) }],
    }),
  });
  const r = run(bad);
  assert.equal(r.status, 1, r.out);
  assert.match(r.out, /MANIFEST_MISMATCH matches\.json/);
});
