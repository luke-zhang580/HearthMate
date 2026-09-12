/**
 * 最小 Electron / IPC 行为入口（N12）。
 * 常规 `npm test` 不跑本脚本：Ubuntu CI 是 `npm ci --ignore-scripts`，没有 electron 二进制。
 *
 * 1. 用已编译的 .test-dist 复现 N01 / N02 / N05 的主进程逻辑（不启动窗口）。
 * 2. 若本机有 electron 且已 `npm run build`，再跑一次 `--smoke` 覆盖真实 preload 加载。
 *
 * 用法：npm run test:e2e
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);

function loadMain(rel) {
  const file = path.join(root, '.test-dist', 'main', rel);
  if (!fs.existsSync(file)) {
    console.error('E2E_FAIL missing .test-dist; run npm run build:test first');
    process.exit(1);
  }
  return require(file);
}

function loadShared(rel) {
  const file = path.join(root, '.test-dist', 'shared', rel);
  if (!fs.existsSync(file)) {
    console.error('E2E_FAIL missing .test-dist/shared; run npm run build:test first');
    process.exit(1);
  }
  return require(file);
}

function runLogicChecks() {
  const fails = [];
  const { parseHeroClass } = loadMain('ipcSchema.js');
  const { heroDbfForClass } = loadMain('deckstring.js');
  const { MatchStore } = loadMain('stats.js');
  const { beginSettingWrite, createSettingWriteBook, finishSettingWrite } =
    loadShared('settingWrite.js');

  if (parseHeroClass('NEUTRAL') !== '') fails.push('N01: NEUTRAL must be rejected');
  if (parseHeroClass('mage') !== 'MAGE') fails.push('N01: class parse');
  const mage = heroDbfForClass('MAGE', (id) => (id === 'HERO_08' ? { dbfId: 637 } : undefined));
  if (mage !== 637) fails.push('N01: hero dbf via class lookup');
  if (heroDbfForClass('MAGE', () => undefined) != null)
    fails.push('N01: missing hero must be empty');

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-e2e-'));
  try {
    const store = new MatchStore(path.join(dir, 'matches.json'));
    const code = 'AAEBAZICApcD7AIOHLACkAOkA+0E7QXtBYgH2QqWqgKDrwKRsAL2vwKQ0QLY0QIA';
    store.append({ ts: 1, result: 'WON', turns: 1, durationSec: 1, deckCode: code });
    store.append({ ts: 2, result: 'LOST', turns: 1, durationSec: 1, deckCode: code });
    store.summary({ result: 'WON' });
    const stats = store.deckStats(code);
    if (stats.w !== 1 || stats.l !== 1 || stats.rate !== 50) {
      fails.push(`N02: deckStats polluted or wrong (${stats.w}-${stats.l} ${stats.rate}%)`);
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  const book = createSettingWriteBook();
  const a = beginSettingWrite(book, 'autoDetect', false);
  const b = beginSettingWrite(book, 'autoDetect', true);
  if (finishSettingWrite(book, 'autoDetect', a, false, 'disk') !== 'stale') {
    fails.push('N05: stale failure must be ignored');
  }
  if (finishSettingWrite(book, 'autoDetect', b, false, 'disk') !== 'fail') {
    fails.push('N05: latest failure must roll back');
  }

  if (fails.length) {
    console.error(`E2E_FAIL logic\n${fails.join('\n')}`);
    process.exit(1);
  }
  console.log('E2E_OK logic N01 N02 N05');
}

function runElectronSmoke() {
  let electron;
  try {
    electron = require('electron');
  } catch {
    console.log('E2E_SKIP electron module missing (CI uses npm ci --ignore-scripts)');
    return;
  }
  if (typeof electron !== 'string' || !fs.existsSync(electron)) {
    console.log('E2E_SKIP electron binary not on disk');
    return;
  }
  const mainJs = path.join(root, 'dist', 'main', 'main.js');
  if (!fs.existsSync(mainJs)) {
    console.log('E2E_SKIP dist/ missing; run npm run build to exercise Electron smoke');
    return;
  }
  // X-05：VS Code / Cursor 等终端会向子进程注入 ELECTRON_RUN_AS_NODE=1，Electron 会因此以纯 Node
  // 方式启动——require('electron') 变成路径字符串，dist/main/main.js 在 app.setPath 处崩掉，smoke 必失败。
  // 用显式 delete 而不是 `ELECTRON_RUN_AS_NODE: undefined`：意图一眼可见，也不依赖 spawn 对 undefined 的处理。
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  const result = spawnSync(electron, [root, '--smoke'], {
    cwd: root,
    encoding: 'utf8',
    timeout: 60_000,
    env,
  });
  const out = `${result.stdout ?? ''}\n${result.stderr ?? ''}`;
  if (result.status !== 0 || !out.includes('SMOKE_OK')) {
    console.error('E2E_FAIL electron smoke');
    console.error(out.slice(-4000));
    process.exit(result.status || 1);
  }
  console.log('E2E_OK electron --smoke');
}

runLogicChecks();
runElectronSmoke();
