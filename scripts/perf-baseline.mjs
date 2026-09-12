/**
 * 可重复的本地性能基线（N13）。先记录机器与分布，不在本脚本里约定退化阈值。
 *
 * 用法：
 *   npm run build:test
 *   node scripts/perf-baseline.mjs
 *   node scripts/perf-baseline.mjs --out docs/perf-baseline.json
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);
const statsPath = path.join(root, '.test-dist', 'main', 'stats.js');
if (!fs.existsSync(statsPath)) {
  console.error('perf-baseline: missing .test-dist; run npm run build:test first');
  process.exit(1);
}
const { MatchStore } = require(statsPath);

function ms(fn) {
  const t0 = process.hrtime.bigint();
  fn();
  return Number(process.hrtime.bigint() - t0) / 1e6;
}

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-perf-'));
const file = path.join(dir, 'matches.json');
const store = new MatchStore(file);
const n = 2000;
const appendMs = ms(() => {
  for (let i = 1; i <= n; i++) {
    store.append({
      ts: i,
      result: i % 2 ? 'WON' : 'LOST',
      turns: 8,
      durationSec: 400,
      myClass: i % 2 ? 'MAGE' : 'WARRIOR',
      oppClass: i % 3 ? 'PRIEST' : 'ROGUE',
      deckCode: i % 2 ? 'AAEB-A' : 'AAEB-B',
    });
  }
});
const summaryMs = ms(() => store.summary());
const filteredMs = ms(() => store.summary({ result: 'WON' }));
const deckMs = ms(() => store.deckStats('AAEB-A'));
store.dispose?.();
fs.rmSync(dir, { recursive: true, force: true });

const report = {
  generatedAt: new Date().toISOString(),
  machine: {
    platform: process.platform,
    arch: process.arch,
    node: process.version,
    cpus: os.cpus()[0]?.model,
    cpuCount: os.cpus().length,
    totalMemMB: Math.round(os.totalmem() / 1024 / 1024),
  },
  samples: {
    matchAppend2000Ms: Number(appendMs.toFixed(2)),
    matchSummaryMs: Number(summaryMs.toFixed(2)),
    matchSummaryFilteredMs: Number(filteredMs.toFixed(2)),
    deckStatsMs: Number(deckMs.toFixed(2)),
  },
  notes: [
    'This is a starting distribution, not a pass/fail budget.',
    'Log catch-up, event-loop delay, IPC bytes, renderer time, sidecar frame cost need a running app.',
  ],
};

const outIdx = process.argv.indexOf('--out');
if (outIdx >= 0 && process.argv[outIdx + 1]) {
  const out = path.resolve(process.argv[outIdx + 1]);
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, `${JSON.stringify(report, null, 2)}\n`);
  console.log(`wrote ${out}`);
}
console.log(JSON.stringify(report, null, 2));
