import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'path';

const root = path.resolve(__dirname, '../../../src');

test('主窗 tab 拆分源码锁：arena / decklib / builder / matches / deck / settings', () => {
  const app = fs.readFileSync(path.join(root, 'renderer/src/app.ts'), 'utf8');
  assert.match(app, /from '\.\/appArena\.js'/);
  assert.match(app, /from '\.\/appDeckLib\.js'/);
  assert.match(app, /from '\.\/appBuilder\.js'/);
  assert.match(app, /from '\.\/appMatches\.js'/);
  assert.match(app, /from '\.\/appDeck\.js'/);
  assert.match(app, /from '\.\/appSettings\.js'/);
  assert.doesNotMatch(app, /function renderArena/);
  assert.doesNotMatch(app, /function renderDeckLib/);
  assert.doesNotMatch(app, /function renderCollection/);
  assert.doesNotMatch(app, /function renderMatches/);
  assert.doesNotMatch(app, /function renderDeck\b/);
  assert.doesNotMatch(app, /function renderSettings/);
});

test('悬浮层拆分源码锁：overlayBg / overlayMath / overlayConstructed / overlayHud / overlayFrame', () => {
  const overlay = fs.readFileSync(path.join(root, 'renderer/src/overlay.ts'), 'utf8');
  assert.match(overlay, /from '\.\/overlayBg\.js'/);
  assert.match(overlay, /from '\.\/overlayMath\.js'/);
  assert.match(overlay, /from '\.\/overlayConstructed\.js'/);
  assert.match(overlay, /from '\.\/overlayHud\.js'/);
  assert.match(overlay, /from '\.\/overlayFrame\.js'/);
  assert.doesNotMatch(overlay, /function renderBgPanel/);
  assert.doesNotMatch(overlay, /function renderDeckPanel/);
  assert.doesNotMatch(overlay, /function renderOppPanel/);
  assert.doesNotMatch(overlay, /function drawAtLeastOneProb/);
  assert.doesNotMatch(overlay, /function renderCounters/);
  assert.doesNotMatch(overlay, /function bindDrag/);
});

test('Tracker 构筑事件分派拆到 trackerCs（源码锁）', () => {
  const tracker = fs.readFileSync(path.join(root, 'main/tracker.ts'), 'utf8');
  const cs = fs.readFileSync(path.join(root, 'main/trackerCs.ts'), 'utf8');
  assert.match(tracker, /from '\.\/trackerCs'/);
  assert.match(tracker, /new CsOps\(this\)/);
  assert.match(cs, /export class CsOps/);
  assert.match(cs, /handleGameEvent\(/);
  assert.match(cs, /applyDeckZone\(/);
  assert.doesNotMatch(tracker, /private applyDeckZone\(/);
});

test('main.ts IPC 通道登记拆到 mainIpcHandlers（源码锁）', () => {
  const main = fs.readFileSync(path.join(root, 'main/main.ts'), 'utf8');
  const handlers = fs.readFileSync(path.join(root, 'main/mainIpcHandlers.ts'), 'utf8');
  assert.match(main, /from '\.\/mainIpcHandlers'/);
  assert.match(main, /registerAppIpc\(/);
  assert.match(handlers, /export function registerAppIpc/);
  assert.match(handlers, /handleIpc\('get-state'/);
  assert.doesNotMatch(main, /handleIpc\('get-state'/);
});

test('cloudStats 解析层拆到 cloudParse（源码锁）', () => {
  const stats = fs.readFileSync(path.join(root, 'main/cloudStats.ts'), 'utf8');
  const parse = fs.readFileSync(path.join(root, 'main/cloudParse.ts'), 'utf8');
  assert.match(stats, /from '\.\/cloudParse'/);
  assert.match(stats, /export class CloudStatsService/);
  assert.match(parse, /export function parseBgHeroStats/);
  assert.match(parse, /export function parseArenaCardStats/);
  assert.match(parse, /export function wilsonLowerBound/);
  assert.doesNotMatch(stats, /export function parseBgHeroStats/);
});
