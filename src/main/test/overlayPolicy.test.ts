import test from 'node:test';
import assert from 'node:assert/strict';
import {
  clipboardPollIntervalMs,
  clipboardHiddenToTray,
  clipboardWatchEnabled,
  instancePresent,
  trayShouldCreate,
  trayIconNeedsEmptyFallback,
  trayDisabledShouldRevealMain,
  gameIsMyTurn,
  gameIsInProgress,
  gameHasResult,
  settingEnabled,
  fullscreenOverlayShouldShow,
  isDevToolsToggleKey,
  extraPanelSearch,
  extraPanelIsDeck,
  extraPanelTitleKey,
  extraPanelTitleFallback,
  extraPanelBoundsSettingKey,
  extraPanelNeedsCreate,
  extraWindowsShouldOpen,
  extraWindowsShouldClose,
  devToolsToggleShouldBind,
  mainWindowCloseShouldHide,
  oppDeckRowPctKind,
  overlayClickThroughIgnore,
  overlayIgnoreUnchanged,
  overlayIgnoringForceRefreshSeed,
  overlayShouldShow,
  rendererClipboardWriteAllowed,
  webContentsUrlOrEmpty,
  rendererWebPreferences,
  shouldFlashTurn,
  stateContentKey,
  overlayHotkeyAccel,
  overlayHotkeyShouldRegister,
  overlayHotkeyRegisterFailed,
  lastSentStateMissing,
  runningPackagedBuild,
  hasActiveTimer,
  timerShouldUnref,
  broadcastAlreadyScheduled,
  shutdownAlreadyDone,
  processIsQuitting,
  overlayBoundsNeedFit,
  mainWindowNeedsRestore,
  stateContentKeyReady,
  whenEnabled,
  shouldStayAliveForTray,
  extraWindowReady,
  OVERLAY_ALWAYS_ON_TOP_LEVEL,
  overlayIgnoreMouseOpts,
  windowOpenHandlerDeny,
  mainWindowReadyShouldShow,
  serviceWorkStillWanted,
  stateContentUnchanged,
  skipUnchangedStatePush,
  updateCheckShouldSchedule,
  clipboardPollIntervalUnchanged,
  generationStillCurrent,
  windowIsOpen,
  windowIsVisible,
  nativeDialogParent,
  windowContentsSendable,
  windowVisibilityAction,
  windowVisibilityShouldShow,
  windowVisibilityShouldHide,
  BROADCAST_DEBOUNCE_MS,
  hideOverlayWhenHsExited,
  overlaySceneFlags,
  lostWindowRebuildAllowed,
  lostWindowRebuildBudgetOk,
  attachLostWindowWatchers,
  LostWindowRebuildGate,
  LOST_WINDOW_REBUILD_DEBOUNCE_MS,
  LOST_WINDOW_REBUILD_MAX,
  LOST_WINDOW_REBUILD_WINDOW_MS,
} from '../overlayPolicy';

test('clipboardPollIntervalMs：托盘隐藏且炉石未运行才降频', () => {
  assert.equal(clipboardPollIntervalMs(true, false), 8000);
  assert.equal(clipboardPollIntervalMs(true, true), 2000);
  assert.equal(clipboardPollIntervalMs(false, false), 2000);
  assert.equal(clipboardWatchEnabled(true), true);
  assert.equal(clipboardWatchEnabled(false), false);
  assert.equal(clipboardWatchEnabled(undefined), false);
  assert.equal(instancePresent({}), true);
  assert.equal(instancePresent(null), false);
});

test('clipboardHiddenToTray / trayDisabledShouldRevealMain / gameIsMyTurn', () => {
  assert.equal(clipboardHiddenToTray(true, true, false), true);
  assert.equal(clipboardHiddenToTray(true, true, true), false);
  assert.equal(clipboardHiddenToTray(false, true, false), false);
  assert.equal(clipboardHiddenToTray(true, false, false), false);
  assert.equal(trayDisabledShouldRevealMain(true, false, false), true);
  assert.equal(trayDisabledShouldRevealMain(true, false, true), false);
  assert.equal(trayDisabledShouldRevealMain(true, true, false), false);
  assert.equal(trayDisabledShouldRevealMain(false, false, false), false);
  assert.equal(trayShouldCreate(true), true);
  assert.equal(trayShouldCreate(false), false);
  assert.equal(trayIconNeedsEmptyFallback(true), true);
  assert.equal(trayIconNeedsEmptyFallback(false), false);
  assert.equal(gameIsMyTurn({ inGame: true, myTurn: true }), true);
  assert.equal(gameIsMyTurn({ inGame: true, myTurn: false }), false);
  assert.equal(gameIsMyTurn({ inGame: false, myTurn: true }), false);
  assert.equal(gameIsMyTurn(undefined), false);
  assert.equal(gameIsInProgress({ inGame: true }), true);
  assert.equal(gameIsInProgress({ inGame: false }), false);
  assert.equal(gameIsInProgress(undefined), false);
  assert.equal(gameHasResult({ result: 'WON' }), true);
  assert.equal(gameHasResult({}), false);
  assert.equal(gameHasResult(undefined), false);
  assert.equal(settingEnabled(true), true);
  assert.equal(settingEnabled(false), false);
  assert.equal(settingEnabled(undefined), false);
});

test('overlayShouldShow：预览优先；Windows 炉石已退必须藏', () => {
  assert.equal(
    overlayShouldShow({
      overlayEnabled: false,
      overlayPreview: true,
      hideWhenHsExited: false,
      inGame: true,
      sceneGameplay: true,
    }),
    false,
  );
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: true,
      hideWhenHsExited: true,
      inGame: false,
      sceneGameplay: false,
    }),
    true,
  );
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: false,
      hideWhenHsExited: true,
      inGame: true,
      sceneGameplay: true,
    }),
    false,
  );
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: false,
      hideWhenHsExited: false,
      inGame: false,
      sceneGameplay: true,
    }),
    true,
  );
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: false,
      hideWhenHsExited: false,
      inGame: false,
      sceneGameplay: false,
      arenaDrafting: true,
    }),
    true,
  );
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: false,
      hideWhenHsExited: false,
      inGame: false,
      sceneGameplay: false,
    }),
    false,
  );
});

test('oppDeckRowPctKind：格子不并列抽牌%与持有%', () => {
  assert.equal(
    oppDeckRowPctKind({ remaining: 2, deckModelReliable: true, holdChance: 33 }),
    'draw',
  );
  assert.equal(
    oppDeckRowPctKind({ remaining: 2, deckModelReliable: false, holdChance: 33 }),
    'none',
  );
  assert.equal(
    oppDeckRowPctKind({ remaining: 0, deckModelReliable: true, holdChance: 100 }),
    'holdKnown',
  );
  assert.equal(
    oppDeckRowPctKind({ remaining: 0, deckModelReliable: true, holdChance: 40 }),
    'none',
  );
});

test('rendererClipboardWriteAllowed：仅 file:// 的净化剪贴板写入', () => {
  assert.equal(
    rendererClipboardWriteAllowed('file:///D:/app/index.html', 'clipboard-sanitized-write'),
    true,
  );
  assert.equal(rendererClipboardWriteAllowed('file:///D:/app/index.html', 'clipboard-read'), false);
  assert.equal(
    rendererClipboardWriteAllowed('https://evil.example', 'clipboard-sanitized-write'),
    false,
  );
  assert.equal(rendererClipboardWriteAllowed('', 'clipboard-sanitized-write'), false);
  assert.equal(webContentsUrlOrEmpty('file:///x'), 'file:///x');
  assert.equal(webContentsUrlOrEmpty(undefined), '');
  assert.equal(webContentsUrlOrEmpty(null), '');
});

test('rendererWebPreferences：沙箱隔离且打包后关 DevTools', () => {
  const dev = rendererWebPreferences('/app/preload.js', false);
  assert.equal(dev.contextIsolation, true);
  assert.equal(dev.nodeIntegration, false);
  assert.equal(dev.sandbox, true);
  assert.equal(dev.devTools, true);
  assert.equal(dev.preload, '/app/preload.js');
  assert.equal(rendererWebPreferences('/p.js', true).devTools, false);
});

test('fullscreenOverlayShouldShow：独立面板藏全屏；主播模式例外', () => {
  assert.equal(
    fullscreenOverlayShouldShow({
      extraWindows: true,
      streamerMode: false,
      overlayShouldShow: true,
    }),
    false,
  );
  assert.equal(
    fullscreenOverlayShouldShow({
      extraWindows: true,
      streamerMode: true,
      overlayShouldShow: true,
    }),
    true,
  );
  assert.equal(
    fullscreenOverlayShouldShow({
      extraWindows: true,
      streamerMode: true,
      overlayShouldShow: false,
    }),
    false,
  );
  assert.equal(
    fullscreenOverlayShouldShow({
      extraWindows: false,
      streamerMode: false,
      overlayShouldShow: true,
    }),
    true,
  );
  assert.equal(extraWindowsShouldOpen(true), true);
  assert.equal(extraWindowsShouldOpen(false), false);
  assert.equal(extraWindowsShouldClose(true), false);
  assert.equal(extraWindowsShouldClose(false), true);
});

test('overlayClickThroughIgnore / F12 / 托盘关窗', () => {
  assert.equal(overlayClickThroughIgnore(true, false), true);
  assert.equal(overlayClickThroughIgnore(true, true), true);
  assert.equal(overlayClickThroughIgnore(false, false), false);
  assert.equal(overlayClickThroughIgnore(false, true), true);
  assert.equal(overlayIgnoreUnchanged(true, true), true);
  assert.equal(overlayIgnoreUnchanged(true, false), false);
  assert.equal(overlayIgnoringForceRefreshSeed(true), false);
  assert.equal(overlayIgnoringForceRefreshSeed(false), true);
  assert.equal(isDevToolsToggleKey({ key: 'F12', type: 'keyDown' }), true);
  assert.equal(isDevToolsToggleKey({ key: 'F12', type: 'keyUp' }), false);
  assert.equal(isDevToolsToggleKey({ key: 'F11', type: 'keyDown' }), false);
  assert.equal(devToolsToggleShouldBind(false), true);
  assert.equal(devToolsToggleShouldBind(true), false);
  assert.equal(mainWindowCloseShouldHide(false, true), true);
  assert.equal(mainWindowCloseShouldHide(true, true), false);
  assert.equal(mainWindowCloseShouldHide(false, false), false);
});

test('shouldFlashTurn：仅在回合从对手切到我方时闪', () => {
  assert.equal(shouldFlashTurn(true, true, false), true);
  assert.equal(shouldFlashTurn(true, true, true), false);
  assert.equal(shouldFlashTurn(true, false, false), false);
  assert.equal(shouldFlashTurn(false, true, false), false);
});

test('extraPanelSearch：只产出登记面板', () => {
  assert.equal(extraPanelSearch('deck'), 'panel=deck');
  assert.equal(extraPanelSearch('opp'), 'panel=opp');
  assert.equal(extraPanelSearch('bg'), 'panel=bg');
  assert.equal(extraPanelSearch('arena'), 'panel=arena');
  assert.equal(extraPanelIsDeck('deck'), true);
  assert.equal(extraPanelIsDeck('opp'), false);
  assert.equal(extraPanelTitleKey('deck'), 'win.extraDeckTitle');
  assert.equal(extraPanelTitleKey('opp'), 'win.extraOppTitle');
  assert.equal(extraPanelTitleKey('bg'), 'win.extraBgTitle');
  assert.equal(extraPanelTitleKey('arena'), 'win.extraArenaTitle');
  assert.equal(extraPanelTitleFallback('deck'), 'HearthMate — Deck');
  assert.equal(extraPanelTitleFallback('opp'), 'HearthMate — Opponent');
  assert.equal(extraPanelTitleFallback('bg'), 'HearthMate — Battlegrounds');
  assert.equal(extraPanelTitleFallback('arena'), 'HearthMate — Arena');
  assert.equal(extraPanelBoundsSettingKey('deck'), 'extraWinDeckBounds');
  assert.equal(extraPanelBoundsSettingKey('opp'), 'extraWinOppBounds');
  assert.equal(extraPanelBoundsSettingKey('bg'), 'extraWinBgBounds');
  assert.equal(extraPanelBoundsSettingKey('arena'), 'extraWinArenaBounds');
  assert.equal(extraPanelNeedsCreate(false), true);
  assert.equal(extraPanelNeedsCreate(true), false);
});

test('stateContentKey：seq 不参与内容去重', () => {
  assert.equal(
    stateContentKey({ seq: 1, lang: 'zh-CN' }),
    stateContentKey({ seq: 99, lang: 'zh-CN' }),
  );
  assert.notEqual(
    stateContentKey({ seq: 1, lang: 'zh-CN' }),
    stateContentKey({ seq: 1, lang: 'en-US' }),
  );
});

test('stateContentKey：i18n 全字典不参与去重，lang 仍区分', () => {
  assert.equal(
    stateContentKey({ seq: 1, lang: 'zh-CN', i18n: { a: '1' } }),
    stateContentKey({ seq: 2, lang: 'zh-CN', i18n: { a: '2', b: '3' } }),
  );
  assert.notEqual(
    stateContentKey({ seq: 1, lang: 'zh-CN', i18n: { a: '1' } }),
    stateContentKey({ seq: 1, lang: 'en-US', i18n: { a: '1' } }),
  );
  assert.ok(!stateContentKey({ seq: 1, i18n: { hello: '你好' } }).includes('hello'));
});

test('overlayHotkeyAccel / whenEnabled：空白热键忽略；关则不下发', () => {
  assert.equal(overlayHotkeyAccel(' Alt+H '), 'Alt+H');
  assert.equal(overlayHotkeyAccel('  '), '');
  assert.equal(overlayHotkeyAccel(undefined), '');
  assert.equal(overlayHotkeyShouldRegister('Alt+H'), true);
  assert.equal(overlayHotkeyShouldRegister(''), false);
  assert.equal(lastSentStateMissing(null), true);
  assert.equal(lastSentStateMissing({ seq: 1 }), false);
  assert.equal(overlayHotkeyRegisterFailed(false), true);
  assert.equal(overlayHotkeyRegisterFailed(true), false);
  assert.equal(runningPackagedBuild(true), true);
  assert.equal(runningPackagedBuild(false), false);
  assert.equal(broadcastAlreadyScheduled(1), true);
  assert.equal(broadcastAlreadyScheduled(null), false);
  assert.equal(hasActiveTimer(1), true);
  assert.equal(hasActiveTimer(null), false);
  const withUnref = { unref: () => {} };
  assert.equal(timerShouldUnref(withUnref), true);
  assert.equal(timerShouldUnref({}), false);
  assert.equal(timerShouldUnref(null), false);
  assert.equal(shutdownAlreadyDone(true), true);
  assert.equal(shutdownAlreadyDone(false), false);
  assert.equal(processIsQuitting(true), true);
  assert.equal(processIsQuitting(false), false);
  assert.equal(overlayBoundsNeedFit(false), true);
  assert.equal(overlayBoundsNeedFit(true), false);
  assert.equal(mainWindowNeedsRestore(true), true);
  assert.equal(mainWindowNeedsRestore(false), false);
  assert.equal(stateContentKeyReady('{}'), true);
  assert.equal(stateContentKeyReady(undefined), false);
  assert.equal(whenEnabled(true, false), false);
  assert.equal(whenEnabled(false, true), undefined);
  assert.deepEqual(whenEnabled(true, { attached: false }), { attached: false });
  assert.equal(whenEnabled(false, { attached: false }), undefined);
});

test('shouldStayAliveForTray / extraWindowReady', () => {
  assert.equal(shouldStayAliveForTray(true, false), true);
  assert.equal(shouldStayAliveForTray(true, true), false);
  assert.equal(shouldStayAliveForTray(false, false), false);
  assert.equal(extraWindowReady(true, false), true);
  assert.equal(extraWindowReady(true, true), false);
  assert.equal(extraWindowReady(false, false), false);
  assert.equal(OVERLAY_ALWAYS_ON_TOP_LEVEL, 'screen-saver');
  assert.deepEqual(overlayIgnoreMouseOpts(), { forward: true });
  assert.deepEqual(windowOpenHandlerDeny(), { action: 'deny' });
  assert.equal(mainWindowReadyShouldShow(false), true);
  assert.equal(mainWindowReadyShouldShow(true), false);
  const live = { isDestroyed: () => false };
  const dead = { isDestroyed: () => true };
  assert.equal(windowIsOpen(live), true);
  assert.equal(windowIsOpen(dead), false);
  assert.equal(windowIsOpen(null), false);
  assert.equal(windowIsVisible(true), true);
  assert.equal(windowIsVisible(false), false);
  assert.equal(windowIsVisible(undefined), false);
  assert.equal(nativeDialogParent(live), live);
  assert.equal(nativeDialogParent(dead), undefined);
  assert.equal(nativeDialogParent(null), undefined);
});

test('windowContentsSendable / windowVisibilityAction / BROADCAST_DEBOUNCE_MS', () => {
  const live = { isDestroyed: () => false, webContents: { isDestroyed: () => false } };
  const deadWin = { isDestroyed: () => true, webContents: { isDestroyed: () => false } };
  const deadWc = { isDestroyed: () => false, webContents: { isDestroyed: () => true } };
  assert.equal(windowContentsSendable(live), true);
  assert.equal(windowContentsSendable(deadWin), false);
  assert.equal(windowContentsSendable(deadWc), false);
  assert.equal(windowContentsSendable(null), false);
  assert.equal(windowVisibilityAction(true, false), 'show');
  assert.equal(windowVisibilityAction(false, true), 'hide');
  assert.equal(windowVisibilityAction(true, true), 'none');
  assert.equal(windowVisibilityAction(false, false), 'none');
  assert.equal(windowVisibilityShouldShow('show'), true);
  assert.equal(windowVisibilityShouldShow('hide'), false);
  assert.equal(windowVisibilityShouldShow('none'), false);
  assert.equal(windowVisibilityShouldHide('hide'), true);
  assert.equal(windowVisibilityShouldHide('show'), false);
  assert.equal(windowVisibilityShouldHide('none'), false);
  assert.equal(BROADCAST_DEBOUNCE_MS, 80);
});

test('hideOverlayWhenHsExited / overlaySceneFlags', () => {
  assert.equal(hideOverlayWhenHsExited('win32', false), true);
  assert.equal(hideOverlayWhenHsExited('win32', true), false);
  assert.equal(hideOverlayWhenHsExited('linux', false), false);
  assert.deepEqual(overlaySceneFlags('GAMEPLAY', false), {
    sceneGameplay: true,
    arenaDrafting: false,
  });
  assert.deepEqual(overlaySceneFlags('DRAFT', false), {
    sceneGameplay: false,
    arenaDrafting: true,
  });
  assert.deepEqual(overlaySceneFlags('HUB', true), { sceneGameplay: false, arenaDrafting: true });
  assert.deepEqual(overlaySceneFlags('HUB', false), { sceneGameplay: false, arenaDrafting: false });
  assert.deepEqual(
    overlaySceneFlags('DRAFT', true, 'ACTIVE_DRAFT_DECK'),
    { sceneGameplay: false, arenaDrafting: false },
    '做好准备：不因残留候选保持选秀态',
  );
  assert.deepEqual(overlaySceneFlags('DRAFT', true, 'DRAFTING'), {
    sceneGameplay: false,
    arenaDrafting: true,
  });
});

test('广播去重与后台任务闸门', () => {
  assert.equal(serviceWorkStillWanted(false, true), true);
  assert.equal(serviceWorkStillWanted(true, true), false);
  assert.equal(serviceWorkStillWanted(false, false), false);
  assert.equal(stateContentUnchanged('{"a":1}', '{"a":1}'), true);
  assert.equal(stateContentUnchanged(undefined, '{"a":1}'), false);
  assert.equal(stateContentUnchanged('{"a":2}', '{"a":1}'), false);
  assert.equal(skipUnchangedStatePush(true, true), true);
  assert.equal(skipUnchangedStatePush(true, false), false);
  assert.equal(skipUnchangedStatePush(false, true), false);
  assert.equal(updateCheckShouldSchedule(true, false), true);
  assert.equal(updateCheckShouldSchedule(true, true), false);
  assert.equal(updateCheckShouldSchedule(false, false), false);
  assert.equal(clipboardPollIntervalUnchanged(true, 2000, 2000), true);
  assert.equal(clipboardPollIntervalUnchanged(true, 2000, 8000), false);
  assert.equal(clipboardPollIntervalUnchanged(false, 2000, 2000), false);
  assert.equal(generationStillCurrent(3, 3), true);
  assert.equal(generationStillCurrent(3, 4), false);
});

test('lostWindowRebuildAllowed：退出/主动关闭/用户关闭不再建，仅异常丢失且应当可见才再建', () => {
  assert.equal(
    lostWindowRebuildAllowed({
      isQuitting: true,
      ownedClose: false,
      userClosed: false,
      shouldBeVisible: true,
    }),
    false,
  );
  assert.equal(
    lostWindowRebuildAllowed({
      isQuitting: false,
      ownedClose: true,
      userClosed: false,
      shouldBeVisible: true,
    }),
    false,
  );
  assert.equal(
    lostWindowRebuildAllowed({
      isQuitting: false,
      ownedClose: false,
      userClosed: true,
      shouldBeVisible: true,
    }),
    false,
  );
  assert.equal(
    lostWindowRebuildAllowed({
      isQuitting: false,
      ownedClose: false,
      userClosed: false,
      shouldBeVisible: false,
    }),
    false,
  );
  assert.equal(
    lostWindowRebuildAllowed({
      isQuitting: false,
      ownedClose: false,
      userClosed: false,
      shouldBeVisible: true,
    }),
    true,
  );
});

test('lostWindowRebuildBudgetOk：时间窗重置；窗内超过上限拒绝', () => {
  assert.deepEqual(lostWindowRebuildBudgetOk(0, 0, 1000), { ok: true, resetWindow: true });
  assert.deepEqual(lostWindowRebuildBudgetOk(2, 1000, 1000 + LOST_WINDOW_REBUILD_WINDOW_MS), {
    ok: true,
    resetWindow: true,
  });
  assert.deepEqual(lostWindowRebuildBudgetOk(LOST_WINDOW_REBUILD_MAX - 1, 1000, 1500), {
    ok: true,
    resetWindow: false,
  });
  assert.deepEqual(lostWindowRebuildBudgetOk(LOST_WINDOW_REBUILD_MAX, 1000, 1500), {
    ok: false,
    resetWindow: false,
  });
});

test('attachLostWindowWatchers：fake 窗口 closed / render-process-gone 都会回调', () => {
  const winListeners = new Map<string, Array<(...args: unknown[]) => void>>();
  const wcListeners = new Map<string, Array<(...args: unknown[]) => void>>();
  const win = {
    on(event: string, listener: (...args: unknown[]) => void) {
      const arr = winListeners.get(event) ?? [];
      arr.push(listener);
      winListeners.set(event, arr);
    },
    webContents: {
      on(event: string, listener: (...args: unknown[]) => void) {
        const arr = wcListeners.get(event) ?? [];
        arr.push(listener);
        wcListeners.set(event, arr);
      },
    },
  };
  let closed = 0;
  let gone = 0;
  attachLostWindowWatchers(win, { onClosed: () => closed++, onRenderGone: () => gone++ });
  for (const fn of winListeners.get('closed') ?? []) fn();
  for (const fn of wcListeners.get('render-process-gone') ?? []) fn();
  assert.equal(closed, 1);
  assert.equal(gone, 1);
});

test('LostWindowRebuildGate：防抖合并、次数上限、取消待建', () => {
  let now = 1_000;
  const queued: Array<() => void> = [];
  const gate = new LostWindowRebuildGate(
    {
      now: () => now,
      schedule: (fn) => {
        queued.push(fn);
        return queued.length;
      },
      cancel: () => {
        queued.length = 0;
      },
    },
    LOST_WINDOW_REBUILD_DEBOUNCE_MS,
  );
  let rebuilt = 0;
  assert.equal(
    gate.request(() => rebuilt++),
    true,
  );
  assert.equal(
    gate.request(() => rebuilt++),
    true,
    '已挂起时再次 request 只合并',
  );
  assert.equal(queued.length, 1);
  queued.pop()?.();
  assert.equal(rebuilt, 1);

  for (let i = 0; i < LOST_WINDOW_REBUILD_MAX + 2; i++) {
    gate.request(() => rebuilt++);
    queued.pop()?.();
  }
  assert.equal(rebuilt, LOST_WINDOW_REBUILD_MAX, '同一时间窗内不得超过上限');

  now += LOST_WINDOW_REBUILD_WINDOW_MS;
  assert.equal(
    gate.request(() => rebuilt++),
    true,
    '时间窗过期后重新放行',
  );
  queued.pop()?.();
  assert.equal(rebuilt, LOST_WINDOW_REBUILD_MAX + 1);

  assert.equal(
    gate.request(() => rebuilt++),
    true,
  );
  assert.equal(gate.pending, true);
  gate.cancelPending();
  assert.equal(gate.pending, false);
  assert.equal(rebuilt, LOST_WINDOW_REBUILD_MAX + 1, '取消后回调不得执行');
});
