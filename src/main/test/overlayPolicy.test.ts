import test from 'node:test';
import assert from 'node:assert/strict';
import {
  clipboardPollIntervalMs,
  clipboardHiddenToTray,
  instancePresent,
  trayDisabledShouldRevealMain,
  gameIsMyTurn,
  gameIsInProgress,
  gameHasResult,
  settingEnabled,
  fullscreenOverlayShouldShow,
  isDevToolsToggleKey,
  extraPanelSearch,
  extraPanelTitleKey,
  extraPanelTitleFallback,
  extraPanelBoundsSettingKey,
  mainWindowCloseShouldHide,
  overlayClickThroughIgnore,
  overlayIgnoringForceRefreshSeed,
  overlayShouldShow,
  overlayUnfocusedShouldHide,
  withCompanionForeground,
  rendererClipboardWriteAllowed,
  rendererWebPreferences,
  shouldFlashTurn,
  stateContentKey,
  overlayHotkeyAccel,
  hasActiveTimer,
  timerShouldUnref,
  processIsQuitting,
  whenEnabled,
  shouldStayAliveForTray,
  OVERLAY_ALWAYS_ON_TOP_LEVEL,
  overlayIgnoreMouseOpts,
  windowOpenHandlerDeny,
  serviceWorkStillWanted,
  updateCheckShouldSchedule,
  clipboardPollIntervalUnchanged,
  generationStillCurrent,
  windowIsOpen,
  nativeDialogParent,
  windowContentsSendable,
  windowVisibilityAction,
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

test('本应用在前台不算炉石失焦：悬浮层保持显示', () => {
  assert.equal(
    overlayUnfocusedShouldHide({
      hideWhenUnfocused: true,
      hsForeground: false,
      companionForeground: true,
    }),
    false,
  );
  assert.equal(
    overlayUnfocusedShouldHide({
      hideWhenUnfocused: true,
      hsForeground: false,
      companionForeground: false,
    }),
    true,
  );
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: false,
      hideWhenHsExited: false,
      inGame: true,
      sceneGameplay: true,
      hideWhenUnfocused: true,
      hsForeground: false,
      companionForeground: true,
    }),
    true,
    '点开状态页不得把对战面板藏掉',
  );
  const vm = {
    client: { x: 0, y: 0, width: 100, height: 100 },
    updatedAt: 1,
    foreground: false,
  };
  assert.equal(withCompanionForeground(vm, false), vm);
  assert.equal(withCompanionForeground(vm, true)?.companionForeground, true);
  assert.equal(withCompanionForeground(undefined, true), undefined);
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

test('fullscreenOverlayShouldShow：独立面板与全屏层可并存（不再互斥）', () => {
  // 开了独立面板也不再关掉全屏层——留牌舞台 / 竞技场评分舞台 / 主播遮罩只存在于全屏层，
  // 双屏用户要的只是把卡组面板挪到副屏，不是放弃游戏画面上的一切
  assert.equal(
    fullscreenOverlayShouldShow({
      extraWindows: true,
      streamerMode: false,
      overlayShouldShow: true,
    }),
    true,
  );
  assert.equal(
    fullscreenOverlayShouldShow({
      extraWindows: true,
      streamerMode: true,
      overlayShouldShow: true,
    }),
    true,
  );
  // 该不该显示仍然只由 overlayShouldShow 一处决定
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
});

test('overlayClickThroughIgnore / F12 / 托盘关窗', () => {
  assert.equal(overlayClickThroughIgnore(true, false), true);
  assert.equal(overlayClickThroughIgnore(true, true), true);
  assert.equal(overlayClickThroughIgnore(false, false), false);
  assert.equal(overlayClickThroughIgnore(false, true), true);
  assert.equal(overlayIgnoringForceRefreshSeed(true), false);
  assert.equal(overlayIgnoringForceRefreshSeed(false), true);
  assert.equal(isDevToolsToggleKey({ key: 'F12', type: 'keyDown' }), true);
  assert.equal(isDevToolsToggleKey({ key: 'F12', type: 'keyUp' }), false);
  assert.equal(isDevToolsToggleKey({ key: 'F11', type: 'keyDown' }), false);
  assert.equal(mainWindowCloseShouldHide(false, true, true), true);
  assert.equal(mainWindowCloseShouldHide(true, true, true), false);
  assert.equal(mainWindowCloseShouldHide(false, false, true), false);
  // 托盘没建起来就绝不隐藏：否则窗口没了、托盘也没有，进程再也叫不回来
  assert.equal(mainWindowCloseShouldHide(false, true, false), false);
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

test('stateContentKey：versioned 字段以版本号参与比对（脏标记），内容不再序列化', () => {
  const big = { seq: 1, lang: 'zh-CN', metaStats: { a: { wr: 50 } }, game: { turn: 1 } };
  const same = stateContentKey(big, { metaStats: 'r7' });
  // metaStats 内容变了但版本号没变：指纹相同（写入方负责抬版本号）
  const mutated = { ...big, metaStats: { a: { wr: 60 } } };
  assert.equal(stateContentKey(mutated, { metaStats: 'r7' }), same);
  // 版本号变了：指纹必变
  assert.notEqual(stateContentKey(big, { metaStats: 'r8' }), same);
  // 其它字段变化仍参与比对
  assert.notEqual(stateContentKey({ ...big, game: { turn: 2 } }, { metaStats: 'r7' }), same);
  // 指纹里不含 metaStats 内容本身
  assert.doesNotMatch(same, /"wr":50/);
  assert.match(same, /"metaStats":"#vr7"/);
  // 未登记的 versioned 字段名不会凭空加进指纹
  assert.equal(stateContentKey(big, { nope: 1 }), stateContentKey(big));
});

test('overlayHotkeyAccel / whenEnabled：空白热键忽略；关则不下发', () => {
  assert.equal(overlayHotkeyAccel(' Alt+H '), 'Alt+H');
  assert.equal(overlayHotkeyAccel('  '), '');
  assert.equal(overlayHotkeyAccel(undefined), '');
  assert.equal(hasActiveTimer(1), true);
  assert.equal(hasActiveTimer(null), false);
  const withUnref = { unref: () => {} };
  assert.equal(timerShouldUnref(withUnref), true);
  assert.equal(timerShouldUnref({}), false);
  assert.equal(timerShouldUnref(null), false);
  assert.equal(processIsQuitting(true), true);
  assert.equal(processIsQuitting(false), false);
  assert.equal(whenEnabled(true, false), false);
  assert.equal(whenEnabled(false, true), undefined);
  assert.deepEqual(whenEnabled(true, { attached: false }), { attached: false });
  assert.equal(whenEnabled(false, { attached: false }), undefined);
});

test('shouldStayAliveForTray / extraWindowReady', () => {
  assert.equal(shouldStayAliveForTray(true, false), true);
  assert.equal(shouldStayAliveForTray(true, true), false);
  assert.equal(shouldStayAliveForTray(false, false), false);
  assert.equal(OVERLAY_ALWAYS_ON_TOP_LEVEL, 'screen-saver');
  assert.deepEqual(overlayIgnoreMouseOpts(), { forward: true });
  assert.deepEqual(windowOpenHandlerDeny(), { action: 'deny' });
  const live = { isDestroyed: () => false };
  const dead = { isDestroyed: () => true };
  assert.equal(windowIsOpen(live), true);
  assert.equal(windowIsOpen(dead), false);
  assert.equal(windowIsOpen(null), false);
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
