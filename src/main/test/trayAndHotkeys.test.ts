/**
 * 托盘真图标与热键组（O5）的行为测试。
 *
 * 托盘图标此前是一块 16×16 纯金方块（内联 dataURL），任务栏上认不出是什么；
 * 热键此前只有 Alt+H 切整层，锁定穿透后工具条整体隐藏、解锁只能回主窗。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import { inflateSync } from 'node:zlib';
import {
  TRAY_BAND,
  TRAY_BG,
  TRAY_CARD,
  crc32,
  drawTrayIconBitmap,
  encodePng,
  trayIconDataUrl,
} from '../trayIcon';
import {
  EXTRA_PANELS,
  OVERLAY_HOTKEY_BINDINGS,
  OVERLAY_HOTKEY_CHANNEL,
  nextDeckCode,
  parseOverlayHotkeyPayload,
} from '../overlayPolicy';
import { SETTINGS_HOTKEY_KEYS, SETTINGS_TRAY_MENU_KEYS } from '../settingsSchema';
import { defaultSettings } from '../settings';

/* ─────────────────────────── 托盘图标 ─────────────────────────── */

test('托盘图标：输出合法 PNG（签名 / IHDR / CRC 正确），且不是一块纯色方块', () => {
  const size = 32;
  const png = encodePng(size, size, drawTrayIconBitmap(size));
  assert.deepEqual([...png.subarray(0, 8)], [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  assert.equal(png.readUInt32BE(8), 13, 'IHDR 长度');
  assert.equal(png.subarray(12, 16).toString('ascii'), 'IHDR');
  assert.equal(png.readUInt32BE(16), size);
  assert.equal(png.readUInt32BE(20), size);
  assert.equal(png[24], 8, '8 位深');
  assert.equal(png[25], 6, 'RGBA');
  // IHDR 的 CRC 必须对得上，否则 nativeImage 会当成空图
  assert.equal(png.readUInt32BE(29), crc32(png.subarray(12, 29)));

  const bitmap = drawTrayIconBitmap(size);
  const colors = new Set<string>();
  for (let i = 0; i < bitmap.length; i += 4) {
    colors.add(`${bitmap[i]},${bitmap[i + 1]},${bitmap[i + 2]},${bitmap[i + 3]}`);
  }
  assert.ok(colors.size > 8, `应是有形状的图标而不是纯色块（实际 ${colors.size} 种颜色）`);
});

test('托盘图标：设计栅格落点正确——底板 / 卡面 / 顶部色带各就各位', () => {
  const size = 32;
  const bitmap = drawTrayIconBitmap(size);
  const at = (x: number, y: number): [number, number, number, number] => {
    const i = (y * size + x) * 4;
    return [bitmap[i], bitmap[i + 1], bitmap[i + 2], bitmap[i + 3]];
  };
  // 四角在圆角之外 → 透明
  assert.equal(at(0, 0)[3], 0, '左上角必须透明（圆角）');
  assert.equal(at(size - 1, size - 1)[3], 0);
  // 底板中下部（卡面之外、底板之内）
  const bg = at(3, 26);
  assert.equal(bg[3], 255);
  assert.deepEqual([bg[0], bg[1], bg[2]], [TRAY_BG.r, TRAY_BG.g, TRAY_BG.b]);
  // 顶部色带（设计栅格 y≈4/16 → 32px 下 y≈8）
  const band = at(16, 8);
  assert.deepEqual([band[0], band[1], band[2]], [TRAY_BAND.r, TRAY_BAND.g, TRAY_BAND.b]);
  // 卡面（色带之下、文本线之间）
  const card = at(16, 14);
  assert.deepEqual([card[0], card[1], card[2]], [TRAY_CARD.r, TRAY_CARD.g, TRAY_CARD.b]);
});

test('托盘图标：dataURL 可被 nativeImage 直接吃，且体积远小于随包图片', () => {
  const url = trayIconDataUrl(32);
  assert.match(url, /^data:image\/png;base64,[A-Za-z0-9+/=]+$/);
  const bytes = Buffer.from(url.slice('data:image/png;base64,'.length), 'base64');
  assert.ok(bytes.length < 4096, `托盘图标应 < 4KB（实际 ${bytes.length}）`);
  // IDAT 能被解开（证明 deflate 流没写坏）
  const idatStart = bytes.indexOf(Buffer.from('IDAT', 'ascii'));
  assert.ok(idatStart > 0);
  const idatLen = bytes.readUInt32BE(idatStart - 4);
  assert.doesNotThrow(() => inflateSync(bytes.subarray(idatStart + 4, idatStart + 4 + idatLen)));
  assert.equal(encodePng(2, 2, new Uint8Array(16)).length > 0, true);
  assert.throws(() => encodePng(2, 2, new Uint8Array(4)), /length mismatch/);
});

/* ─────────────────────────── 热键组 ─────────────────────────── */

test('热键组：六个绑定覆盖锁定 / 四个面板 / 下一套卡组，且都有对应设置键', () => {
  const defaults = defaultSettings('zh-CN');
  assert.equal(OVERLAY_HOTKEY_BINDINGS.length, 6);
  for (const binding of OVERLAY_HOTKEY_BINDINGS) {
    assert.equal(typeof defaults[binding.setting], 'string', binding.setting);
    assert.equal(defaults[binding.setting], '', '默认全空——全局热键要用户自己挑');
    assert.ok(SETTINGS_HOTKEY_KEYS.includes(binding.setting), `${binding.setting} 未进重注册键表`);
  }
  // 四个面板一个不少
  const panels = OVERLAY_HOTKEY_BINDINGS.filter((b) => b.payload.action === 'toggle-panel').map(
    (b) => b.payload.panel,
  );
  assert.deepEqual(panels.sort(), [...EXTRA_PANELS].sort());
  // 整层开关也在重注册键表里（改它同样要重来一遍）
  assert.ok(SETTINGS_HOTKEY_KEYS.includes('hotkeyToggleOverlay'));
  assert.deepEqual([...SETTINGS_TRAY_MENU_KEYS], ['overlayEnabled', 'clickThroughLocked', 'lang']);
});

test('热键载荷：三种动作各自形状；面板名必须在白名单内', () => {
  assert.deepEqual(parseOverlayHotkeyPayload({ action: 'toggle-lock' }), {
    action: 'toggle-lock',
  });
  assert.deepEqual(parseOverlayHotkeyPayload({ action: 'next-deck' }), { action: 'next-deck' });
  assert.deepEqual(parseOverlayHotkeyPayload({ action: 'toggle-panel', panel: 'opp' }), {
    action: 'toggle-panel',
    panel: 'opp',
  });
  assert.equal(parseOverlayHotkeyPayload({ action: 'toggle-panel' }), null, 'toggle-panel 缺面板');
  assert.equal(
    parseOverlayHotkeyPayload({ action: 'toggle-panel', panel: '#deck-panel, script' }),
    null,
    '面板名不得当选择器',
  );
  assert.equal(parseOverlayHotkeyPayload({ action: 'quit' }), null);
  assert.equal(parseOverlayHotkeyPayload(null), null);
  assert.equal(OVERLAY_HOTKEY_CHANNEL, 'overlay-hotkey');
});

test('切换下一套卡组：按库中顺序轮转；当前不在库里回到第一套；空库不动', () => {
  const decks = [{ code: 'A' }, { code: 'B' }, { code: 'C' }];
  assert.equal(nextDeckCode(decks, 'A'), 'B');
  assert.equal(nextDeckCode(decks, 'C'), 'A', '轮回第一套');
  assert.equal(nextDeckCode(decks, 'ZZZ'), 'A', '当前卡组不在库里');
  assert.equal(nextDeckCode(decks, undefined), 'A');
  assert.equal(nextDeckCode([], 'A'), undefined, '空库不得抛');
  assert.equal(nextDeckCode([{ code: 'A' }], 'A'), 'A', '只有一套时保持不变');
});

/* ────────────── 主进程 → 悬浮层推送（fake-electron） ────────────── */

const req = createRequire(__filename);
const ELECTRON_ENTRY = req.resolve('electron');
const sent: { channel: string; payload: unknown }[] = [];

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
      getPrimaryDisplay: () => ({ workArea: { x: 0, y: 0, width: 1920, height: 1040 } }),
      getDisplayMatching: () => ({ workArea: { x: 0, y: 0, width: 1920, height: 1040 } }),
    },
  },
} as unknown as NodeModule;

const mainWindows = req('../mainWindows') as typeof import('../mainWindows');

test('sendOverlayHotkey：推给全屏悬浮层与独立面板，主窗不收', () => {
  const fakeWin = (tag: string) => ({
    isDestroyed: () => false,
    webContents: {
      isDestroyed: () => false,
      send: (channel: string, payload: unknown) =>
        sent.push({ channel: `${tag}:${channel}`, payload }),
    },
  });
  const mod = mainWindows as unknown as Record<string, unknown>;
  mod.overlayWin = fakeWin('overlay');
  mod.extraDeckWin = fakeWin('extraDeck');
  mod.mainWin = fakeWin('main');

  sent.length = 0;
  mainWindows.sendOverlayHotkey({ action: 'toggle-panel', panel: 'bg' });
  assert.deepEqual(
    sent.map((s) => s.channel),
    ['overlay:overlay-hotkey', 'extraDeck:overlay-hotkey'],
    '主窗不该收到热键事件',
  );
  assert.deepEqual(sent[0].payload, { action: 'toggle-panel', panel: 'bg' });

  // 窗口已销毁时静默跳过，不得抛
  mod.overlayWin = { isDestroyed: () => true, webContents: { isDestroyed: () => true } };
  sent.length = 0;
  assert.doesNotThrow(() => mainWindows.sendOverlayHotkey({ action: 'toggle-lock' }));
  assert.deepEqual(
    sent.map((s) => s.channel),
    ['extraDeck:overlay-hotkey'],
  );
  mod.overlayWin = null;
  mod.extraDeckWin = null;
  mod.mainWin = null;
});
