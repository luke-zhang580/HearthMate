/**
 * mainWindows.ts 跟窗决策的行为测试（M2 / O1 / O2）。
 *
 * 做法同 mainIpcRegistry.test / preloadBridge.test：往 require.cache 塞一个最小 electron
 * 假模块（本文件只用到 screen 与 BrowserWindow 的极小面），再直接调 mainWindows 的导出函数。
 * 此前这一层只有 mainContext.test 的源码正则锁——把 setBounds 的目标写回 workArea、
 * 或把 overlayShouldShow 的前台判定接反，正则锁照样全绿。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import type { SidecarHsWindow } from '../memoryReader';
import type { AppSettings, DipRect } from '../types';

interface FakeOverlayWindow {
  bounds: DipRect;
  visible: boolean;
  setBoundsCalls: DipRect[];
}

const req = createRequire(__filename);
const ELECTRON_ENTRY = req.resolve('electron');

const primaryWorkArea: DipRect = { x: 0, y: 0, width: 1920, height: 1040 };
let screenToDipCalls = 0;

req.cache[ELECTRON_ENTRY] = {
  id: ELECTRON_ENTRY,
  filename: ELECTRON_ENTRY,
  path: path.dirname(ELECTRON_ENTRY),
  loaded: true,
  children: [],
  paths: [],
  exports: {
    BrowserWindow: class {},
    dialog: { showErrorBox: () => undefined },
    screen: {
      getPrimaryDisplay: () => ({ workArea: { ...primaryWorkArea } }),
      getDisplayNearestPoint: () => ({ workArea: { ...primaryWorkArea } }),
      getDisplayMatching: () => ({ workArea: { ...primaryWorkArea } }),
      // 本机 platform !== 'win32'，mainWindows 会走恒等分支；计数用来证明没有误调
      screenToDipRect: (_w: null, r: DipRect) => {
        screenToDipCalls += 1;
        return r;
      },
    },
  },
} as unknown as NodeModule;

const mainWindows = req('../mainWindows') as typeof import('../mainWindows');

const SETTINGS: AppSettings = {
  overlayEnabled: true,
  overlayPreview: false,
  overlayHideWhenUnfocused: true,
  streamerMode: false,
  extraWindows: false,
  clickThroughLocked: false,
} as unknown as AppSettings;

let settings: AppSettings = { ...SETTINGS };
let hsWindowRaw: SidecarHsWindow | undefined;
let inGame = true;
let companionForeground = false;

function rawWindow(patch: Partial<SidecarHsWindow> = {}): SidecarHsWindow {
  return {
    present: true,
    client: { x: 100, y: 50, w: 1600, h: 900 },
    monitor: { x: 0, y: 0, w: 1920, h: 1080, workX: 0, workY: 0, workW: 1920, workH: 1040 },
    dpi: 96,
    foreground: true,
    minimized: false,
    mode: 'windowed',
    ...patch,
  };
}

mainWindows.initMainWindows({
  mainDir: '/tmp/hm-fake',
  packaged: false,
  smoke: true,
  settings: () => settings,
  setSettings: () => undefined,
  t: (_k, fallback) => fallback,
  trackerScene: () => 'GAMEPLAY',
  gameInGame: () => inGame,
  memoryChoices: () => undefined,
  arenaDraftMode: () => undefined,
  hsProcessRunning: () => true,
  hsWindow: () => hsWindowRaw,
  companionForeground: () => companionForeground,
  startHidden: () => false,
  trayPresent: () => false,
  isQuitting: () => false,
  registerIpcSenderRole: () => undefined,
  attachRendererSync: () => undefined,
  pollClipboard: () => undefined,
  syncClipboardWatch: () => undefined,
  broadcast: () => undefined,
});

/** 塞一个假的全屏悬浮层窗口实例，观察 setBounds 目标 */
function installFakeOverlay(): FakeOverlayWindow {
  const fake: FakeOverlayWindow = {
    bounds: { ...primaryWorkArea },
    visible: true,
    setBoundsCalls: [],
  };
  const win = {
    isDestroyed: () => false,
    webContents: { isDestroyed: () => false },
    getBounds: () => fake.bounds,
    setBounds: (b: DipRect) => {
      fake.bounds = b;
      fake.setBoundsCalls.push(b);
    },
    isVisible: () => fake.visible,
    showInactive: () => {
      fake.visible = true;
    },
    hide: () => {
      fake.visible = false;
    },
  };
  (mainWindows as unknown as { overlayWin: unknown }).overlayWin = win;
  return fake;
}

test.beforeEach(() => {
  settings = { ...SETTINGS };
  hsWindowRaw = rawWindow();
  inGame = true;
  companionForeground = false;
});

test('M2：hsWindowVM 按内容指纹缓存，ts 抖动不产生新的 updatedAt', () => {
  hsWindowRaw = rawWindow();
  const first = mainWindows.hsWindowVM();
  assert.ok(first);
  assert.deepEqual(first.client, { x: 100, y: 50, width: 1600, height: 900 });
  // 新对象、同内容（含变化的 ts）→ 必须命中缓存，否则 state 指纹每帧都变
  hsWindowRaw = rawWindow({ ts: 999 });
  assert.equal(mainWindows.hsWindowVM(), first, '同内容应复用同一 VM 引用');
  hsWindowRaw = rawWindow({ foreground: false });
  const second = mainWindows.hsWindowVM();
  assert.notEqual(second, first);
  assert.equal(second?.foreground, false);
});

test('M7：非 Windows 上不调 screenToDipRect（DIP 折算只在 Windows 有意义）', () => {
  const before = screenToDipCalls;
  hsWindowRaw = rawWindow({ dpi: 144 });
  mainWindows.hsWindowVM();
  assert.equal(screenToDipCalls, before, '本机 platform 非 win32，必须走恒等分支');
});

test('O2：悬浮层 setBounds 到炉石客户区，而不是显示器工作区', () => {
  const fake = installFakeOverlay();
  hsWindowRaw = rawWindow();
  mainWindows.applyOverlayGeometry();
  assert.deepEqual(fake.setBoundsCalls.at(-1), { x: 100, y: 50, width: 1600, height: 900 });
  // 幂等：几何未变不重复 setBounds（否则每帧广播都会抖窗口）
  const calls = fake.setBoundsCalls.length;
  mainWindows.applyOverlayGeometry();
  assert.equal(fake.setBoundsCalls.length, calls);
});

test('O2 回落：侧车读不到窗口时贴主显示器工作区', () => {
  const fake = installFakeOverlay();
  fake.bounds = { x: 100, y: 50, width: 1600, height: 900 };
  hsWindowRaw = { present: false };
  mainWindows.applyOverlayGeometry();
  assert.deepEqual(fake.setBoundsCalls.at(-1), primaryWorkArea);

  hsWindowRaw = undefined;
  fake.bounds = { x: 1, y: 1, width: 10, height: 10 };
  mainWindows.applyOverlayGeometry();
  assert.deepEqual(fake.setBoundsCalls.at(-1), primaryWorkArea, '侧车关闭同样回落');
});

test('O1：overlayShouldShow 接上侧车前台 / 最小化，并尊重设置与主播模式', () => {
  hsWindowRaw = rawWindow({ foreground: true });
  assert.equal(mainWindows.overlayShouldShow(), true);

  hsWindowRaw = rawWindow({ foreground: false });
  assert.equal(mainWindows.overlayShouldShow(), false, '切后台隐藏');
  companionForeground = true;
  assert.equal(mainWindows.overlayShouldShow(), true, '本应用在前台时保持显示');
  assert.equal(mainWindows.hsWindowVM()?.companionForeground, true);
  companionForeground = false;

  settings = { ...SETTINGS, overlayHideWhenUnfocused: false };
  assert.equal(mainWindows.overlayShouldShow(), true, '设置关掉即不隐藏');

  settings = { ...SETTINGS, streamerMode: true };
  assert.equal(mainWindows.overlayShouldShow(), true, '主播遮罩常驻');

  settings = { ...SETTINGS };
  hsWindowRaw = rawWindow({ minimized: true });
  assert.equal(mainWindows.overlayShouldShow(), false, '最小化隐藏');

  hsWindowRaw = undefined;
  assert.equal(mainWindows.overlayShouldShow(), true, '侧车不可用时按旧逻辑（fail-open）');
});

test('updateOverlayVisibility：要显示时先贴窗再 showInactive', () => {
  const fake = installFakeOverlay();
  fake.visible = false;
  fake.bounds = { ...primaryWorkArea };
  hsWindowRaw = rawWindow();
  mainWindows.updateOverlayVisibility();
  assert.deepEqual(fake.setBoundsCalls.at(-1), { x: 100, y: 50, width: 1600, height: 900 });
  assert.equal(fake.visible, true);

  hsWindowRaw = rawWindow({ foreground: false });
  mainWindows.updateOverlayVisibility();
  assert.equal(fake.visible, false, '切后台后隐藏');
});
