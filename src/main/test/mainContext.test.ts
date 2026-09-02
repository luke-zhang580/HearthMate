import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'path';
import { createAppContext } from '../mainContext';

const MAIN_SRC = path.resolve(__dirname, '../../../src/main/main.ts');

test('createAppContext：独立实例，flags 默认安全', () => {
  const a = createAppContext();
  const b = createAppContext();
  assert.notEqual(a, b);
  assert.notEqual(a.cloudArenaClassNormal, b.cloudArenaClassNormal);
  assert.notEqual(a.smokeReadyContents, b.smokeReadyContents);
  assert.equal(a.isQuitting, false);
  assert.equal(a.didShutdown, false);
  assert.equal(a.hsProcessRunning, false);
  assert.equal(a.cloudStats, null);
  assert.equal(a.watcher, null);
  assert.equal(a.smokeUserDataDir, '');
  a.isQuitting = true;
  a.cloudRefreshGeneration = 3;
  assert.equal(b.isQuitting, false);
  assert.equal(b.cloudRefreshGeneration, 0);
});

test('main.ts 运行时状态收在 AppContext（源码锁）', () => {
  const src = fs.readFileSync(MAIN_SRC, 'utf8');
  assert.match(src, /const appCtx = createAppContext\(\)/);
  assert.match(src, /from '\.\/mainContext'/);
  // 核心 store / 生命周期不得再以模块级 let 散落
  assert.doesNotMatch(src, /^let settings:/m);
  assert.doesNotMatch(src, /^let tracker:/m);
  assert.doesNotMatch(src, /^let i18n:/m);
  assert.doesNotMatch(src, /^let cardsDb:/m);
  assert.doesNotMatch(src, /^let cloudStats:/m);
  assert.doesNotMatch(src, /^let isQuitting =/m);
  assert.doesNotMatch(src, /^let didShutdown =/m);
  assert.doesNotMatch(src, /^let broadcastTimer:/m);
  assert.doesNotMatch(src, /^let watcher:/m);
});

test('main.ts buildState 缓存：appVersion / hsPath TTL / withDeckRecord memo', () => {
  const src = fs.readFileSync(MAIN_SRC, 'utf8');
  assert.match(src, /let cachedAppVersion/);
  assert.match(src, /if \(cachedAppVersion !== undefined\) return cachedAppVersion/);
  assert.match(src, /HS_DIR_CACHE_MS = 5000/);
  assert.match(src, /hsDirCache &&/);
  assert.match(src, /hsDirCache\.settingsPath === settingsPath/);
  assert.match(src, /deck\.code\}\\0\$\{appCtx\.matchesRevision\}/);
  assert.match(src, /deckRecordMemo\?\.key === key/);
  assert.match(src, /on\('session-detached'/);
  assert.match(src, /tracker\.detachSession\(\)/);
});
