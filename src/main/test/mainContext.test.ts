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

test('main.ts：启动兜底 / 跟屏节流 / 每帧只取一次 gameVM / 字典不随帧广播（源码锁）', () => {
  const src = fs.readFileSync(MAIN_SRC, 'utf8');
  // M-02：whenReady 链必须有 catch，且退出而非续命
  assert.match(src, /app\s*\.whenReady\(\)\s*\.then\(onAppReady\)\s*\.catch\(/);
  assert.match(src, /showErrorBox\([\s\S]*?app\.exit\(1\)/);
  assert.doesNotMatch(src, /void app\.whenReady\(\)\.then\(onAppReady\)/);
  // M-03：checkHsProcess 不再无条件跟屏；只在进程刚起时 force
  assert.match(src, /syncOverlayToHearthstoneDisplay\(\{ force: running && !wasRunning \}\)/);
  assert.match(src, /syncOverlayToHearthstoneDisplay\(\{ force: true \}\)/);
  // M-05：display 事件重排独立面板
  assert.match(src, /refitExtraWindowsToDisplays\(\)/);
  // M-11：buildState 内只取一次 gameVM（其余用局部 game）
  const build = src.slice(
    src.indexOf('function buildState('),
    src.indexOf('function liveWindows('),
  );
  assert.equal((build.match(/tracker\.gameVM\(\)/g) ?? []).length, 1);
  assert.match(src, /function maybeFlashTurn\(game: GameVM\)/);
  // M-04：state 不带 i18n；字典按窗口语言补发；重字段按版本号记忆化
  assert.doesNotMatch(build, /i18n: appCtx\.i18n\.all/);
  assert.match(src, /function ensureI18nPushed\(/);
  assert.match(src, /contents\.send\('i18n', appCtx\.i18n\.all\)/);
  assert.match(src, /metaStatsMemo\.get\(/);
  assert.match(src, /sessionMemo\.get\(memoKey\(appCtx\.matchesRevision, dayKeyOf\(now\)\)/);
  // hs.arenaSeason / hs.arenaRunsTotal 由 arenaRuns.arenaRunsView 按修订键记忆化
  //（A-30 / M-08 合并后单源），且与 gameVM 同规矩：每帧只取一次，两个字段共用那一份
  assert.match(
    build,
    /const arenaRuns = appCtx\.arenaStore \? arenaRunsView\(appCtx\) : undefined;/,
  );
  assert.match(build, /arenaSeason: arenaRuns\?\.season/);
  assert.match(build, /arenaRunsTotal: arenaRuns\?\.rows\.length/);
  assert.equal(
    (build.match(/arenaRunsView\(/g) ?? []).length,
    1,
    'buildState 里 arenaRunsView 只该调一次（记忆化键每次都要重算一遍字符串）',
  );
  // M-12：云请求在 flushState，而 buildArenaOffer 不再发
  const flush = src.slice(src.indexOf('function flushState('), src.indexOf('function broadcast('));
  assert.match(flush, /ensureArenaClassStats\(currentArenaHeroClass\(\)\)/);
  const cloud = fs.readFileSync(path.resolve(__dirname, '../../../src/main/mainCloud.ts'), 'utf8');
  const deckRefresh = cloud.slice(
    cloud.indexOf('export function scheduleConstructedDeckRefresh('),
    cloud.indexOf('export async function refreshCloudStats('),
  );
  assert.match(
    deckRefresh,
    /constructedRefreshIdentityKey/,
    '换牌切片变化只比牌表段，不得整键作废旧云数据',
  );
  assert.match(deckRefresh, /reloadLocalMetaStats\(/, '牌表 / 格式 / 职业变了才作废旧云数据');
  const offer = cloud.slice(cloud.indexOf('export function buildArenaOffer('));
  assert.doesNotMatch(
    offer.slice(0, offer.indexOf('resolveArenaLiveOffer')),
    /ensureArenaClassStats/,
  );
  // M-10：读不到版本也缓存
  assert.match(src, /cachedAppVersion = '0\.0\.0'/);
  // M-09 / D-06 / A-14：先开窗再跑重 I/O
  assert.ok(
    src.indexOf('createMainWindow();') <
      src.indexOf('runDeferredStoreBoot(appCtx, storeDeps, broadcast)'),
  );
  // M-13：smoke 也启动 watcher / 托盘 / 热键并打印覆盖面
  assert.match(
    src,
    /function startSmokeCoverage\(\)[\s\S]*?watcher[\s\S]*?createTray\(\)[\s\S]*?registerOverlayHotkey\(\)[\s\S]*?smokeCoverageLine/,
  );
  // M-28：token 重生成提示透出
  assert.match(src, /httpOverlayTokenReset: whenEnabled\(/);
});

test('mainWindows.ts：display 事件重排面板、bounds 批量落盘、纵深导航拦截（源码锁）', () => {
  const src = fs.readFileSync(path.resolve(__dirname, '../../../src/main/mainWindows.ts'), 'utf8');
  assert.match(src, /export function refitExtraWindowsToDisplays\(\)/);
  // M-16：destroyExtraWindows 只调一次 setSettings
  const destroy = src.slice(
    src.indexOf('export function destroyExtraWindows('),
    src.indexOf('export function syncExtraWindows('),
  );
  assert.equal((destroy.match(/setSettings\(/g) ?? []).length, 1);
  // M-23
  assert.match(src, /on\('will-frame-navigate'/);
  assert.match(src, /on\('will-attach-webview'/);
  // M-24：owned close 按窗口实例查表，不依赖 destroy 同步派发 closed
  assert.match(src, /const ownedClosing = new WeakSet<BrowserWindow>\(\)/);
  assert.doesNotMatch(src, /overlayOwnedClose|extraOwnedClosing/);
  // M-03：跟屏受 TTL / 悬浮层是否需要 gating
  assert.match(src, /overlayDisplaySyncDue\(\{/);
  assert.match(src, /hsDisplaySyncedAt = Date\.now\(\)/);
});

test("preload：i18n 字典经 'i18n' 通道缓存并合回每个交付的 state（渲染层契约不变）", () => {
  for (const name of ['preload.ts', 'preload-overlay.ts']) {
    const src = fs.readFileSync(path.resolve(__dirname, `../../../src/main/${name}`), 'utf8');
    assert.match(src, /ipcRenderer\.on\('i18n'/, name);
    assert.match(src, /cb\(withI18n\(s\)\)/, name);
    assert.match(src, /return withI18n\(lastPushed\)/, name);
  }
});
