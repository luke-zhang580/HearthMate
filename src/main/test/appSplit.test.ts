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
  assert.doesNotMatch(app, /function renderMatches/);
  assert.doesNotMatch(app, /renderCollection/);
  assert.doesNotMatch(app, /getCollection/);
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

test('main.ts 服务编排拆到 mainCloud / mainIntegrations / mainShell（源码锁）', () => {
  const main = fs.readFileSync(path.join(root, 'main/main.ts'), 'utf8');
  const cloud = fs.readFileSync(path.join(root, 'main/mainCloud.ts'), 'utf8');
  const integ = fs.readFileSync(path.join(root, 'main/mainIntegrations.ts'), 'utf8');
  const shell = fs.readFileSync(path.join(root, 'main/mainShell.ts'), 'utf8');
  assert.match(main, /from '\.\/mainCloud'/);
  assert.match(main, /from '\.\/mainIntegrations'/);
  assert.match(main, /from '\.\/mainShell'/);
  assert.match(main, /initMainCloud\(/);
  assert.match(main, /initMainIntegrations\(/);
  assert.match(main, /initMainShell\(/);
  assert.match(cloud, /export function syncCloudStats/);
  assert.match(cloud, /export function buildArenaOffer/);
  assert.match(integ, /export function syncObsClient/);
  assert.match(integ, /export function syncHttpOverlay/);
  assert.match(integ, /export function encryptSecretForDisk/);
  assert.match(shell, /export function createTray/);
  assert.match(shell, /export function registerOverlayHotkey/);
  assert.match(shell, /export function syncClipboardWatch/);
  assert.doesNotMatch(main, /function syncCloudStats/);
  assert.doesNotMatch(main, /function createTray/);
  assert.doesNotMatch(main, /function syncObsClient/);
  assert.doesNotMatch(main, /function encryptSecretForDisk/);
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

test('云统计状态页：抓取成功后不得因缺少源自报时间而停在拉取中', () => {
  const main = fs.readFileSync(path.join(root, 'main/main.ts'), 'utf8');
  const cloud = fs.readFileSync(path.join(root, 'main/mainCloud.ts'), 'utf8');
  const app = fs.readFileSync(path.join(root, 'renderer/src/app.ts'), 'utf8');
  assert.match(main, /cloudStatsFetchedAt:\s*appCtx\.cloudStatsFetchedAt/);
  assert.match(cloud, /cloudStatsFetchedAt = constructedFetchedAt \?\? svc\.updatedAt/);
  assert.match(app, /cloudStatsUpdatedAt \?\? hs\.cloudStatsFetchedAt/);
});

test('main.ts 进程级兜底：unhandledRejection / uncaughtException 必须挂钩（源码锁）', () => {
  const main = fs.readFileSync(path.join(root, 'main/main.ts'), 'utf8');
  assert.match(main, /process\.on\('unhandledRejection'/);
  assert.match(main, /process\.on\('uncaughtException'/);
});

test('超几何双实现防漂移锁：main holdChance ↔ renderer overlayMath 数值平价', () => {
  // renderer 不能 import main（见 overlayMath stripCoreVanPrefix 注释），两份实现
  // 只能靠此锁保持同口径：从两侧源码提取纯函数，网格比对输出，改一边不同步即红。
  // 注意：提取后仅剥 `: number` 标注再求值——若两函数将来引入其它 TS 语法
  // （泛型/断言/接口参数），先红的会是这里的提取器而非平价本身。
  const pick = (src: string, name: string): ((...a: number[]) => number) => {
    const m = src.match(new RegExp(`export function ${name}[\\s\\S]*?\\n}`));
    assert.ok(m, `${name} 未找到`);
    const js = m[0].replace('export ', '').replace(/: number/g, '');
    return new Function(`${js}\nreturn ${name};`)() as (...a: number[]) => number;
  };
  const mainFn = pick(
    fs.readFileSync(path.join(root, 'main/hs/holdChance.ts'), 'utf8'),
    'atLeastOneDrawProb',
  );
  const rendFn = pick(
    fs.readFileSync(path.join(root, 'renderer/src/overlayMath.ts'), 'utf8'),
    'drawAtLeastOneProb',
  );
  for (let pool = 0; pool <= 12; pool++) {
    for (let copies = 0; copies <= 4; copies++) {
      for (let draws = 0; draws <= 12; draws++) {
        // main(copies, pool, draws) ↔ renderer(N=pool, r=copies, k=draws)
        assert.equal(
          mainFn(copies, pool, draws),
          rendFn(pool, copies, draws),
          `pool=${pool} copies=${copies} draws=${draws}`,
        );
      }
    }
  }
});

const APP = path.resolve(__dirname, '../../../src/renderer/src/app.ts');
const MATCHES = path.resolve(__dirname, '../../../src/renderer/src/appMatches.ts');

test('主窗战绩页走 appMatches（源码锁）', () => {
  const app = fs.readFileSync(APP, 'utf8');
  const matches = fs.readFileSync(MATCHES, 'utf8');
  assert.match(app, /from '\.\/appMatches\.js'/);
  assert.match(app, /initAppMatches\(/);
  assert.match(app, /renderMatches\(\)/);
  assert.match(app, /bindMatchesEvents\(\)/);
  assert.doesNotMatch(app, /function renderMatches/);
  assert.doesNotMatch(app, /function bindMatchesEvents/);
  assert.doesNotMatch(app, /function maybeRefetchMatches/);
  assert.match(matches, /export function initAppMatches/);
  assert.match(matches, /export function renderMatches/);
  assert.match(matches, /export async function maybeRefetchMatches/);
  assert.match(matches, /export function bindMatchesEvents/);
});

const OVERLAY = path.resolve(__dirname, '../../../src/renderer/src/overlay.ts');
const OVERLAY_BG = path.resolve(__dirname, '../../../src/renderer/src/overlayBg.ts');

test('overlay 战棋面板走 overlayBg（源码锁）', () => {
  const overlay = fs.readFileSync(OVERLAY, 'utf8');
  const bg = fs.readFileSync(OVERLAY_BG, 'utf8');
  assert.match(overlay, /from '\.\/overlayBg\.js'/);
  assert.match(overlay, /initOverlayBg\(/);
  assert.match(overlay, /renderBgPanel\(\)/);
  assert.doesNotMatch(overlay, /function renderBgPanel/);
  assert.doesNotMatch(overlay, /function renderBgMain/);
  assert.doesNotMatch(overlay, /function renderBgPoolSection/);
  assert.match(bg, /export function initOverlayBg/);
  assert.match(bg, /export function renderBgPanel/);
});
