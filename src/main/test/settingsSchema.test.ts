import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  CURRENT_SETTINGS_VERSION,
  defaultSettings,
  ENCRYPTED_SECRET_PREFIX,
  SETTINGS_LOAD_FAILED,
  SettingsStore,
  wrapEncryptedSecret,
  unwrapEncryptedSecret,
  secretDecryptReady,
  secretEncryptAvailable,
  type SettingsSecretCodec,
} from '../settings';
import {
  CURRENT_SETTINGS_VERSION as MIGRATE_CURRENT,
  LEGACY_SETTINGS_VERSION,
  SETTINGS_MIGRATIONS,
  collectUnknownSettings,
  migrateStoredSettings,
  migrateV1toV2,
  readSettingsVersion,
} from '../settingsMigrate';
import { maskedHttpOverlayUrl } from '../httpOverlay';
import {
  SECRET_PLACEHOLDER as META_SECRET_PLACEHOLDER,
  SETTING_ROWS,
  hsPathShapeValid,
  maskedHttpOverlayUrl as metaMaskedHttpOverlayUrl,
} from '../../shared/settingsMeta';
import { SKIN_SETTING_DEFAULTS } from '../../shared/skin';
import {
  SETTING_ENUM_VALUES,
  clampSettingNum,
  MAX_SETTING_NUM,
  MAX_SETTING_STR_LEN,
  overlaySettingKeyWritable,
  redactSettings,
  restrictSettingsPatchToOverlayKeys,
  sanitizeHsPath,
  sanitizeRatioPos,
  sanitizeSettingsPatch,
  sanitizeStoredSettings,
  SECRET_PLACEHOLDER,
  SETTING_NUM_RANGES,
  SETTING_SCHEMA,
  autoLaunchLoginSettings,
  settingsPatchHasAny,
  settingsPatchHasKey,
  settingsPatchHotkeyChanged,
  settingsPatchShouldScheduleUpdates,
  settingsPatchEmpty,
  settingsPatchStreamerFlush,
  SETTINGS_OBS_SYNC_KEYS,
  SETTINGS_TWITCH_SYNC_KEYS,
  SETTINGS_HTTP_OVERLAY_SYNC_KEYS,
  SETTINGS_CLOUD_SYNC_KEYS,
} from '../settingsSchema';
import { obsClientConfigFromSettings } from '../obs';

test('SECRET_PLACEHOLDER: 六个 U+2022（与旧 "***" 不碰撞）', () => {
  assert.equal(SECRET_PLACEHOLDER, '\u2022'.repeat(6));
  assert.notEqual(SECRET_PLACEHOLDER, '***');
});

test('redactSettings：有密钥换成占位符，空密钥保持空串，其余字段原样', () => {
  const base = defaultSettings('zh-CN');
  const redacted = redactSettings({ ...base, obsPassword: 'secret', twitchOauth: '' });
  assert.equal(redacted.obsPassword, SECRET_PLACEHOLDER);
  assert.equal(redacted.twitchOauth, '');
  assert.equal(redacted.overlayEnabled, base.overlayEnabled);
  assert.notEqual(redacted.obsPassword, 'secret');
  const empty = redactSettings({ ...base, obsPassword: '', twitchOauth: '' });
  assert.equal(empty.obsPassword, '');
  assert.equal(empty.twitchOauth, '');
});

test('sanitizeSettingsPatch: 非对象输入返回空补丁', () => {
  assert.deepEqual(sanitizeSettingsPatch(null), {});
  assert.deepEqual(sanitizeSettingsPatch(undefined), {});
  assert.deepEqual(sanitizeSettingsPatch('overlayEnabled'), {});
  assert.deepEqual(sanitizeSettingsPatch(42), {});
  assert.deepEqual(sanitizeSettingsPatch([{ overlayEnabled: true }]), {});
});

test('sanitizeSettingsPatch: 未知键丢弃（含原型链键名）', () => {
  const out = sanitizeSettingsPatch({
    overlayEnabled: true,
    nosuchkey: true,
    toString: true, // 原型链上的名字必须靠 hasOwnProperty 挡掉
    constructor: { evil: 1 },
  });
  assert.deepEqual(out, { overlayEnabled: true });
});

test('sanitizeSettingsPatch: 类型不符 / 非有限数 / 超大数丢弃', () => {
  const out = sanitizeSettingsPatch({
    lang: 'fr-FR', // 语言白名单外
    overlayEnabled: 'yes', // bool 收到字符串
    overlayScale: '1.2', // num 收到字符串（语义 clamp 只救有限数，不救类型错误）
    overlayOpacity: Number.NaN,
    overlayFontScale: Number.POSITIVE_INFINITY,
    overlayPosDeck: { x: MAX_SETTING_NUM * 10, y: 0 }, // pos 分量超大数（无语义范围键仍走 1e9 上限）
    hsPath: 123, // str 收到数字
    recordFriendlyMatches: 1, // bool 收到数字
  });
  assert.deepEqual(out, {});

  const ok = sanitizeSettingsPatch({
    lang: 'zh-CN',
    overlayEnabled: false,
    overlayScale: 1.2,
    recordFriendlyMatches: false,
  });
  assert.deepEqual(ok, {
    lang: 'zh-CN',
    overlayEnabled: false,
    overlayScale: 1.2,
    recordFriendlyMatches: false,
  });
});

test('sanitizeSettingsPatch: 数值语义范围 clamp 而非拒绝（P3-27，与 index.html input 对齐）', () => {
  // 越界有限数：clamp 进范围（拒绝会静默回退默认值、丢掉用户/磁盘意图）
  assert.deepEqual(sanitizeSettingsPatch({ overlayScale: 99 }), { overlayScale: 1.6 });
  assert.deepEqual(sanitizeSettingsPatch({ overlayScale: 0 }), { overlayScale: 0.7 });
  assert.deepEqual(sanitizeSettingsPatch({ overlayOpacity: -3 }), { overlayOpacity: 0.4 });
  assert.deepEqual(sanitizeSettingsPatch({ overlayOpacity: 40 }), { overlayOpacity: 1 });
  assert.deepEqual(sanitizeSettingsPatch({ overlayFontScale: 2 }), { overlayFontScale: 1.3 });
  assert.deepEqual(sanitizeSettingsPatch({ turnSoundVolume: MAX_SETTING_NUM * 10 }), {
    turnSoundVolume: 1,
  });
  // 端口整数键：clamp 后取整；1024 以下（特权端口）拍到下限
  assert.deepEqual(sanitizeSettingsPatch({ httpOverlayPort: 80 }), { httpOverlayPort: 1024 });
  assert.deepEqual(sanitizeSettingsPatch({ httpOverlayPort: 70000 }), { httpOverlayPort: 65535 });
  assert.deepEqual(sanitizeSettingsPatch({ httpOverlayPort: 9666.7 }), { httpOverlayPort: 9667 });
  // 界内值原样保留（含边界）
  assert.deepEqual(sanitizeSettingsPatch({ overlayScale: 0.7 }), { overlayScale: 0.7 });
  assert.deepEqual(sanitizeSettingsPatch({ turnSoundVolume: 0.55 }), { turnSoundVolume: 0.55 });
  // 磁盘入盘同口径（越界入盘值被 clamp 修复，而非回退默认）
  assert.deepEqual(sanitizeStoredSettings({ overlayOpacity: 0.01 }), { overlayOpacity: 0.4 });
  assert.deepEqual(sanitizeStoredSettings({ httpOverlayPort: 1 }), { httpOverlayPort: 1024 });
  // 类型错误 / 非有限数仍整体丢弃
  assert.equal(clampSettingNum('overlayScale', Number.NaN), undefined);
  assert.equal(clampSettingNum('overlayScale', '1.2'), undefined);
  assert.equal(clampSettingNum('httpOverlayPort', Number.NEGATIVE_INFINITY), undefined);
  // 防新增 num 键漏登记范围：SETTING_SCHEMA 里每个 'num' 键都必须有语义范围
  for (const [key, kind] of Object.entries(SETTING_SCHEMA)) {
    if (kind === 'num') {
      assert.ok(key in SETTING_NUM_RANGES, `num 键 ${key} 缺 SETTING_NUM_RANGES 登记`);
    }
  }
  for (const [key, range] of Object.entries(SETTING_NUM_RANGES)) {
    assert.ok(range.min < range.max, key);
    assert.equal((SETTING_SCHEMA as Record<string, string>)[key], 'num', key);
  }
});

test('restrictSettingsPatchToOverlayKeys：非主窗角色只能写 overlayPos*/overlaySize*（main 侧纵深）', () => {
  assert.deepEqual(restrictSettingsPatchToOverlayKeys(null), {});
  assert.deepEqual(restrictSettingsPatchToOverlayKeys('overlayPosDeck'), {});
  assert.deepEqual(restrictSettingsPatchToOverlayKeys([{ overlayPosDeck: { x: 1, y: 2 } }]), {});
  // 敏感键（密钥 / 集成开关 / 侧车开关）从悬浮层补丁里剥掉，位置尺寸键放行
  assert.deepEqual(
    restrictSettingsPatchToOverlayKeys({
      overlayPosDeck: { x: 1, y: 2 },
      overlaySizeOpp: { w: 280, h: -1 },
      overlayPosStreamerMask: { x: 0.4, y: 0.1 },
      obsPassword: 'steal',
      twitchOauth: 'steal',
      memoryReaderEnabled: true,
      httpOverlayEnabled: true,
      hsPath: 'C:\\evil',
      lang: 'en-US',
    }),
    {
      overlayPosDeck: { x: 1, y: 2 },
      overlaySizeOpp: { w: 280, h: -1 },
      overlayPosStreamerMask: { x: 0.4, y: 0.1 },
    },
  );
  assert.equal(overlaySettingKeyWritable('overlayPosBg'), true);
  assert.equal(overlaySettingKeyWritable('overlaySizeDeck'), true);
  // overlayScale/overlayEnabled 属主窗设置页管辖，悬浮层不可写（overlayPos/overlaySize 前缀均不命中）
  assert.equal(overlaySettingKeyWritable('overlayScale'), false);
  assert.equal(overlaySettingKeyWritable('overlayEnabled'), false);
  assert.equal(overlaySettingKeyWritable('obsPassword'), false);
});

test('sanitizeSettingsPatch: 密钥占位符不回写 obsPassword/twitchOauth', () => {
  // 设置页回显占位符原样提交 → 丢弃，不得覆盖主进程持有的真实密钥
  assert.deepEqual(
    sanitizeSettingsPatch({ obsPassword: SECRET_PLACEHOLDER, twitchOauth: SECRET_PLACEHOLDER }),
    {},
  );
  // 真实新值与"清空"（空串）正常放行
  assert.deepEqual(sanitizeSettingsPatch({ obsPassword: 'real-pass', twitchOauth: '' }), {
    obsPassword: 'real-pass',
    twitchOauth: '',
  });
  // 占位符写到非密钥字符串键不受拦截（只是普通字符串）
  assert.deepEqual(sanitizeSettingsPatch({ hotkeyToggleOverlay: SECRET_PLACEHOLDER }), {
    hotkeyToggleOverlay: SECRET_PLACEHOLDER,
  });
});

test('sanitizeHsPath: 仅允许本地盘符绝对目录，拒绝 UNC/device/相对路径', () => {
  assert.equal(sanitizeHsPath('D:/Games/Hearthstone'), 'D:\\Games\\Hearthstone');
  assert.equal(sanitizeHsPath(' C:\\Games\\Hearthstone\\..\\HS '), 'C:\\Games\\HS');
  assert.equal(sanitizeHsPath(''), '');
  for (const bad of [
    '\\\\attacker\\share',
    '\\\\?\\C:\\Hearthstone',
    '\\\\.\\PIPE\\name',
    'C:Hearthstone',
    '.\\Hearthstone',
    '\\Hearthstone',
  ]) {
    assert.equal(sanitizeHsPath(bad), undefined, bad);
  }
  assert.deepEqual(sanitizeSettingsPatch({ hsPath: '\\\\attacker\\share' }), {});
});

test('sanitizeStoredSettings / SettingsStore: 磁盘错误类型逐字段回退默认值', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-schema-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      overlayEnabled: 'yes',
      hotkeyToggleOverlay: {},
      overlayScale: Number.NaN,
      hsPath: '\\\\attacker\\share',
      lang: 'en-US',
      turnSoundVolume: 0.25,
      unknown: true,
    }),
  );
  assert.deepEqual(sanitizeStoredSettings({ lang: 'en-US', overlayEnabled: 'yes' }), {
    lang: 'en-US',
  });
  const defaults = defaultSettings('zh-CN');
  const store = new SettingsStore(file, defaults);
  assert.equal(store.all.lang, 'en-US');
  assert.equal(store.all.turnSoundVolume, 0.25);
  assert.equal(store.all.overlayEnabled, defaults.overlayEnabled);
  assert.equal(store.all.hotkeyToggleOverlay, defaults.hotkeyToggleOverlay);
  assert.equal(store.all.hsPath, defaults.hsPath);
});

test('SettingsStore: 旧明文密钥迁移为加密封装且可重新加载', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-secret-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  fs.writeFileSync(file, JSON.stringify({ obsPassword: 'obs-secret', twitchOauth: 'oauth:token' }));
  const codec: SettingsSecretCodec = {
    encrypt: (value) => `${ENCRYPTED_SECRET_PREFIX}${Buffer.from(value).toString('base64')}`,
    decrypt: (value) => {
      try {
        return Buffer.from(value.slice(ENCRYPTED_SECRET_PREFIX.length), 'base64').toString();
      } catch {
        return undefined;
      }
    },
  };
  const first = new SettingsStore(file, defaultSettings('zh-CN'), codec);
  assert.equal(first.all.obsPassword, 'obs-secret');
  assert.equal(first.all.twitchOauth, 'oauth:token');
  const disk = JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>;
  assert.notEqual(disk.obsPassword, 'obs-secret');
  assert.ok(String(disk.obsPassword).startsWith(ENCRYPTED_SECRET_PREFIX));

  const second = new SettingsStore(file, defaultSettings('zh-CN'), codec);
  assert.equal(second.all.obsPassword, 'obs-secret');
  assert.equal(second.all.twitchOauth, 'oauth:token');
});

test('SettingsStore: safeStorage 暂不可用时保留磁盘密钥，只有显式清空才删除', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-secret-unavailable-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  const encrypted = `${ENCRYPTED_SECRET_PREFIX}opaque-ciphertext`;
  fs.writeFileSync(
    file,
    JSON.stringify({ obsPassword: encrypted, twitchOauth: 'legacy-plaintext' }),
  );
  const unavailable: SettingsSecretCodec = {
    encrypt: () => undefined,
    decrypt: () => undefined,
  };
  const store = new SettingsStore(file, defaultSettings('zh-CN'), unavailable);
  assert.equal(store.all.obsPassword, '', '不可解密时运行态禁用密钥');
  assert.equal(store.all.twitchOauth, 'legacy-plaintext');

  store.set({ overlayOpacity: 0.8 });
  let disk = JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>;
  assert.equal(disk.obsPassword, encrypted, '无关设置保存不得擦除原密文');
  assert.equal(disk.twitchOauth, 'legacy-plaintext', '迁移失败保留旧明文而非清空');

  store.set({ obsPassword: '' });
  disk = JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>;
  assert.equal(disk.obsPassword, '', '用户显式清空仍须生效');
});

test('SettingsStore: safeStorage 不可用时拒绝新密钥并保持内存/磁盘一致', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-secret-reject-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  const encrypted = `${ENCRYPTED_SECRET_PREFIX}old`;
  fs.writeFileSync(file, JSON.stringify({ obsPassword: encrypted }));
  const unavailable: SettingsSecretCodec = {
    encrypt: () => undefined,
    decrypt: () => undefined,
  };
  const store = new SettingsStore(file, defaultSettings('zh-CN'), unavailable);
  assert.throws(() => store.set({ obsPassword: 'new-secret' }), /encryption unavailable/);
  assert.equal(store.all.obsPassword, '');
  assert.equal(
    (JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>).obsPassword,
    encrypted,
  );
});

test('sanitizeSettingsPatch: streamer 四键注册且 0-1 小数 pos 原样保留', () => {
  const patch = {
    streamerMode: true,
    streamerMaskAlways: true,
    overlayPosStreamerMask: { x: 0.42, y: 0.087 },
    overlayPosStreamerMaskBg: { x: 0, y: 1 },
  };
  assert.deepEqual(sanitizeSettingsPatch(patch), patch);
  // 遮罩位置为屏幕比例（0-1 小数），不得被取整或丢精度
  const out = sanitizeSettingsPatch({ overlayPosStreamerMask: { x: 0.123456, y: 0.999 } });
  assert.deepEqual(out.overlayPosStreamerMask, { x: 0.123456, y: 0.999 });
});

test('SETTING_SCHEMA / sanitizeRatioPos: 像素位置与比例位置两种 kind；比例越界拒收而非透传（O-12）', () => {
  for (const k of [
    'overlayPosDeck',
    'overlayPosOpp',
    'overlayPosBg',
    'overlayPosArena',
    'overlayPosMulligan',
  ]) {
    assert.equal(SETTING_SCHEMA[k as keyof typeof SETTING_SCHEMA], 'posPx', k);
  }
  assert.equal(SETTING_SCHEMA.overlayPosStreamerMask, 'posRatio');
  assert.equal(SETTING_SCHEMA.overlayPosStreamerMaskBg, 'posRatio');
  // 像素坐标：任意有限数（多屏负坐标、超出 1 的像素值都合法）
  assert.deepEqual(sanitizeSettingsPatch({ overlayPosDeck: { x: 1280, y: -40 } }), {
    overlayPosDeck: { x: 1280, y: -40 },
  });
  // 比例：0–1 闭区间与哨兵 (-1,-1) 放行
  assert.deepEqual(sanitizeRatioPos({ x: 0, y: 0 }), { x: 0, y: 0 });
  assert.deepEqual(sanitizeRatioPos({ x: 1, y: 1 }), { x: 1, y: 1 });
  assert.deepEqual(sanitizeRatioPos({ x: -1, y: -1 }), { x: -1, y: -1 });
  // 越界 / 像素误写 / 单边哨兵 / 非数：拒收
  assert.equal(sanitizeRatioPos({ x: 1.01, y: 0.5 }), undefined);
  assert.equal(sanitizeRatioPos({ x: 0.5, y: -0.01 }), undefined);
  assert.equal(sanitizeRatioPos({ x: 640, y: 360 }), undefined);
  assert.equal(sanitizeRatioPos({ x: -1, y: 0.5 }), undefined);
  assert.equal(sanitizeRatioPos({ x: 0.5, y: -1 }), undefined);
  assert.equal(sanitizeRatioPos({ x: Number.NaN, y: 0.5 }), undefined);
  assert.equal(sanitizeRatioPos(null), undefined);
  assert.deepEqual(sanitizeSettingsPatch({ overlayPosStreamerMask: { x: 640, y: 360 } }), {});
  assert.deepEqual(sanitizeSettingsPatch({ overlayPosStreamerMaskBg: { x: 2, y: 0.5 } }), {});
  // 磁盘读入同样拒收越界比例（回退默认值由 SettingsStore 合并）
  assert.equal(
    sanitizeStoredSettings({ overlayPosStreamerMask: { x: 5, y: 5 } }).overlayPosStreamerMask,
    undefined,
  );
});

test('sanitizeSettingsPatch: pos/size/bounds 字段重建（多余属性剥离、缺字段整体丢弃）', () => {
  // bounds：只保留 x/y/w/h，注入的多余属性不落盘
  const out = sanitizeSettingsPatch({
    extraWinDeckBounds: { x: 10, y: 20, w: 300, h: 600, evil: 'inject', __proto__x: 1 },
  });
  assert.deepEqual(out, { extraWinDeckBounds: { x: 10, y: 20, w: 300, h: 600 } });

  // 缺任一分量 / 非有限数 → 整体丢弃
  assert.deepEqual(sanitizeSettingsPatch({ extraWinOppBounds: { x: 1, y: 2, w: 3 } }), {});
  assert.deepEqual(
    sanitizeSettingsPatch({ extraWinOppBounds: { x: 1, y: 2, w: 3, h: Number.NaN } }),
    {},
  );
  assert.deepEqual(sanitizeSettingsPatch({ extraWinOppBounds: 'x' }), {});

  // pos / size 同规则
  assert.deepEqual(sanitizeSettingsPatch({ overlayPosDeck: { x: 5, y: 6, junk: true } }), {
    overlayPosDeck: { x: 5, y: 6 },
  });
  assert.deepEqual(sanitizeSettingsPatch({ overlaySizeDeck: { w: 280, h: -1, junk: 1 } }), {
    overlaySizeDeck: { w: 280, h: -1 },
  });
  assert.deepEqual(sanitizeSettingsPatch({ overlaySizeOpp: { w: 280 } }), {});
});

test('sanitizeSettingsPatch: 超长字符串拒绝（边界恰好放行）', () => {
  assert.deepEqual(sanitizeSettingsPatch({ twitchNick: 'x'.repeat(MAX_SETTING_STR_LEN + 1) }), {});
  const atLimit = 'x'.repeat(MAX_SETTING_STR_LEN);
  assert.deepEqual(sanitizeSettingsPatch({ twitchNick: atLimit }), { twitchNick: atLimit });
});

test('SETTING_SCHEMA: twitchNick 注册为 str', () => {
  assert.equal(SETTING_SCHEMA.twitchNick, 'str');
});

test('SETTING_SCHEMA: recordFriendlyMatches 注册为 bool', () => {
  assert.equal(SETTING_SCHEMA.recordFriendlyMatches, 'bool');
});

test('SETTING_SCHEMA: settingsVersion 注册为 version；IPC 补丁不可写', () => {
  assert.equal(SETTING_SCHEMA.settingsVersion, 'version');
  assert.deepEqual(sanitizeSettingsPatch({ settingsVersion: 2, overlayEnabled: true }), {
    overlayEnabled: true,
  });
  assert.deepEqual(sanitizeStoredSettings({ settingsVersion: 2 }), { settingsVersion: 2 });
  assert.deepEqual(sanitizeStoredSettings({ settingsVersion: 0 }), {});
  assert.deepEqual(sanitizeStoredSettings({ settingsVersion: 1.5 }), {});
});

test('defaultSettings：云统计与内存侧车默认开启，并带当前 settingsVersion', () => {
  const zh = defaultSettings('zh-CN');
  assert.equal(zh.cloudStatsEnabled, true);
  assert.equal(zh.memoryReaderEnabled, true);
  // 2026-09-19 用户裁决：关窗最小化到托盘缺省开启；启动即最小化仍保持关闭
  assert.equal(zh.minimizeToTray, true);
  assert.equal(zh.startMinimized, false);
  assert.equal(zh.settingsVersion, CURRENT_SETTINGS_VERSION);
  assert.equal(CURRENT_SETTINGS_VERSION, MIGRATE_CURRENT);
  assert.equal(CURRENT_SETTINGS_VERSION, 3);
  assert.equal(LEGACY_SETTINGS_VERSION, 1);
});

test('sanitizeSettingsPatch: counterModes 只保留已知 id 与 auto/always/never', () => {
  const out = sanitizeSettingsPatch({
    counterModes: {
      corpses: { mine: 'always', opp: 'never' },
      nosuch: { mine: 'always', opp: 'always' },
      played: { mine: 'nope', opp: 'auto' },
    },
  });
  assert.equal(out.counterModes?.corpses.mine, 'always');
  assert.equal(out.counterModes?.corpses.opp, 'never');
  assert.equal(out.counterModes?.played.mine, 'auto');
  assert.equal(out.counterModes?.fatigue.mine, 'auto');
  assert.ok(!('nosuch' in (out.counterModes ?? {})));
});

test('autoLaunchLoginSettings：Portable 才带 path，空白可执行文件不登记', () => {
  assert.deepEqual(autoLaunchLoginSettings(false, undefined), { openAtLogin: false });
  assert.deepEqual(autoLaunchLoginSettings(true, undefined), { openAtLogin: true });
  assert.deepEqual(autoLaunchLoginSettings(true, ''), { openAtLogin: true });
  assert.deepEqual(autoLaunchLoginSettings(true, '  '), { openAtLogin: true });
  assert.deepEqual(autoLaunchLoginSettings(true, 'D:\\HearthMate.exe'), {
    openAtLogin: true,
    path: 'D:\\HearthMate.exe',
  });
  assert.deepEqual(autoLaunchLoginSettings(false, 'D:\\HearthMate.exe'), {
    openAtLogin: false,
    path: 'D:\\HearthMate.exe',
  });
});

test('wrapEncryptedSecret / unwrapEncryptedSecret：前缀往返', () => {
  assert.equal(wrapEncryptedSecret('abc'), `${ENCRYPTED_SECRET_PREFIX}abc`);
  assert.equal(unwrapEncryptedSecret(wrapEncryptedSecret('abc')), 'abc');
  assert.equal(unwrapEncryptedSecret('plain'), undefined);
  assert.equal(unwrapEncryptedSecret(''), undefined);
  assert.equal(secretDecryptReady(true, 'abc'), true);
  assert.equal(secretDecryptReady(false, 'abc'), false);
  assert.equal(secretDecryptReady(true, undefined), false);
  assert.equal(secretEncryptAvailable(true), true);
  assert.equal(secretEncryptAvailable(false), false);
});

test('settingsPatchHasAny / settingsPatchStreamerFlush：按键触发同步；仅 true 立刻刷新', () => {
  assert.equal(settingsPatchHasAny({ obsUrl: 'ws://127.0.0.1' }, SETTINGS_OBS_SYNC_KEYS), true);
  assert.equal(settingsPatchHasAny({ overlayEnabled: true }, SETTINGS_OBS_SYNC_KEYS), false);
  assert.equal(settingsPatchHasAny({ twitchNick: 'a' }, SETTINGS_TWITCH_SYNC_KEYS), true);
  assert.equal(
    settingsPatchHasAny({ httpOverlayPort: 9666 }, SETTINGS_HTTP_OVERLAY_SYNC_KEYS),
    true,
  );
  assert.equal(settingsPatchHasAny({ bgTimeSlice: 'last-patch' }, SETTINGS_CLOUD_SYNC_KEYS), true);
  assert.equal(settingsPatchStreamerFlush({ streamerMode: true }), true);
  assert.equal(settingsPatchStreamerFlush({ streamerMode: false }), false);
  assert.equal(settingsPatchStreamerFlush({}), false);
  assert.equal(settingsPatchHasKey({ minimizeToTray: true }, 'minimizeToTray'), true);
  assert.equal(settingsPatchHasKey({ overlayEnabled: true }, 'minimizeToTray'), false);
  assert.equal(settingsPatchHotkeyChanged({ hotkeyToggleOverlay: 'Alt+H' }, 'Ctrl+H'), true);
  assert.equal(settingsPatchHotkeyChanged({ hotkeyToggleOverlay: 'Alt+H' }, 'Alt+H'), false);
  assert.equal(settingsPatchHotkeyChanged({}, 'Alt+H'), false);
  assert.equal(settingsPatchShouldScheduleUpdates({ checkUpdates: true }), true);
  assert.equal(settingsPatchShouldScheduleUpdates({ checkUpdates: false }), false);
  assert.equal(settingsPatchShouldScheduleUpdates({}), false);
});

test('settingsPatchEmpty：无键才算空补丁', () => {
  assert.equal(settingsPatchEmpty({}), true);
  assert.equal(settingsPatchEmpty({ overlayEnabled: true }), false);
});

test('settings 迁移表：v1 / v2 有实现、到 CURRENT 无缺口（v3 空位待升 v4）', () => {
  assert.equal(typeof SETTINGS_MIGRATIONS[1], 'function');
  assert.equal(typeof SETTINGS_MIGRATIONS[2], 'function');
  assert.equal(SETTINGS_MIGRATIONS[3], undefined);
  for (let v = LEGACY_SETTINGS_VERSION; v < CURRENT_SETTINGS_VERSION; v++) {
    assert.equal(typeof SETTINGS_MIGRATIONS[v], 'function', `缺 v${v} → v${v + 1}`);
  }
  // 全新安装（空对象）没有历史可迁：当前版本，不跑 v1→v2 翻转（M-25）
  assert.equal(readSettingsVersion({}), MIGRATE_CURRENT);
  // 有内容但无版本键才是历史 v1 文件
  assert.equal(readSettingsVersion({ lang: 'zh-CN' }), LEGACY_SETTINGS_VERSION);
  assert.equal(readSettingsVersion({ settingsVersion: 2 }), 2);
  // 键存在但非法（手改/损坏）：按当前版本处理，不重跑 v1→v2 的开关翻转
  assert.equal(readSettingsVersion({ settingsVersion: '2' }), MIGRATE_CURRENT);
  assert.equal(readSettingsVersion({ settingsVersion: 2.5 }), MIGRATE_CURRENT);
  assert.equal(readSettingsVersion({ settingsVersion: -1 }), MIGRATE_CURRENT);
  assert.equal(readSettingsVersion({ settingsVersion: null }), MIGRATE_CURRENT);
  assert.deepEqual(migrateV1toV2({ cloudStatsEnabled: false, memoryReaderEnabled: false }), {
    cloudStatsEnabled: true,
    memoryReaderEnabled: true,
  });
});

test('SettingsStore: 无版本旧文件升级到 v2，云/侧车重置为 true，密钥不丢', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-migrate-v1-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      lang: 'en-US',
      cloudStatsEnabled: false,
      memoryReaderEnabled: false,
      obsPassword: 'obs-keep',
      twitchOauth: 'oauth:keep',
    }),
  );
  const codec: SettingsSecretCodec = {
    encrypt: (value) => `${ENCRYPTED_SECRET_PREFIX}${Buffer.from(value).toString('base64')}`,
    decrypt: (value) => {
      try {
        return Buffer.from(value.slice(ENCRYPTED_SECRET_PREFIX.length), 'base64').toString();
      } catch {
        return undefined;
      }
    },
  };
  const store = new SettingsStore(file, defaultSettings('zh-CN'), codec);
  assert.equal(store.all.settingsVersion, 3);
  assert.equal(store.all.cloudStatsEnabled, true);
  assert.equal(store.all.memoryReaderEnabled, true);
  assert.equal(store.all.lang, 'en-US');
  assert.equal(store.all.obsPassword, 'obs-keep');
  assert.equal(store.all.twitchOauth, 'oauth:keep');
  const disk = JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>;
  assert.equal(disk.settingsVersion, 3);
  assert.equal(disk.cloudStatsEnabled, true);
  assert.equal(disk.memoryReaderEnabled, true);
  assert.ok(String(disk.obsPassword).startsWith(ENCRYPTED_SECRET_PREFIX));
  assert.ok(String(disk.twitchOauth).startsWith(ENCRYPTED_SECRET_PREFIX));
});

test('SettingsStore: 缺省翻到 true 之后，盘上已有的 minimizeToTray: false 原样保留', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-tray-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  // 老用户的盘面：全量落盘，minimizeToTray 显式写着 false
  fs.writeFileSync(file, JSON.stringify({ settingsVersion: 3, minimizeToTray: false }));
  const store = new SettingsStore(file, defaultSettings('zh-CN'));
  assert.equal(store.all.minimizeToTray, false, '缺省变化不得改写老用户已保存的值');
  // 迁移表里也不能出现翻转这个键的步骤（v3→v4 至今是空位）
  assert.equal(SETTINGS_MIGRATIONS[3], undefined);
  // 反面：盘上没有这个键时才吃新缺省
  const fresh = path.join(dir, 'fresh.json');
  fs.writeFileSync(fresh, JSON.stringify({ settingsVersion: 3 }));
  assert.equal(new SettingsStore(fresh, defaultSettings('zh-CN')).all.minimizeToTray, true);
});

test('SettingsStore: 已是 v2 的 false 不再被迁移翻转（用户升级后的主动关闭），并补跑 v2→v3', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-v2-keep-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      settingsVersion: 2,
      cloudStatsEnabled: false,
      memoryReaderEnabled: false,
    }),
  );
  const store = new SettingsStore(file, defaultSettings('zh-CN'));
  assert.equal(store.all.settingsVersion, 3);
  assert.equal(store.all.cloudStatsEnabled, false);
  assert.equal(store.all.memoryReaderEnabled, false);
  // v2→v3：老用户升级不得被改现状 —— 引导直接算走完、界面留在 expert（FINAL-SPEC §5.2 / §11-10）
  assert.equal(store.all.onboardingDone, true);
  assert.equal(store.all.uiMode, 'expert');
});

test('SettingsStore: 未来版本不降级、未知键与密钥在保存后仍在', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-future-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  const encrypted = `${ENCRYPTED_SECRET_PREFIX}${Buffer.from('future-secret').toString('base64')}`;
  fs.writeFileSync(
    file,
    JSON.stringify({
      settingsVersion: 99,
      cloudStatsEnabled: false,
      memoryReaderEnabled: false,
      obsPassword: encrypted,
      futureOnlyKey: { nested: true },
      overlayOpacity: 0.7,
    }),
  );
  const codec: SettingsSecretCodec = {
    encrypt: (value) => `${ENCRYPTED_SECRET_PREFIX}${Buffer.from(value).toString('base64')}`,
    decrypt: (value) => {
      try {
        return Buffer.from(value.slice(ENCRYPTED_SECRET_PREFIX.length), 'base64').toString();
      } catch {
        return undefined;
      }
    },
  };
  const store = new SettingsStore(file, defaultSettings('zh-CN'), codec);
  assert.equal(store.all.settingsVersion, 99);
  assert.equal(store.all.cloudStatsEnabled, false, '未来版本不跑 v1→v2 重置');
  assert.equal(store.all.memoryReaderEnabled, false);
  assert.equal(store.all.obsPassword, 'future-secret');
  assert.equal(store.all.overlayOpacity, 0.7);
  store.set({ overlayOpacity: 0.8, settingsVersion: 2 });
  assert.equal(store.all.settingsVersion, 99, 'set 不得把未来版本降下来');
  const disk = JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>;
  assert.equal(disk.settingsVersion, 99);
  assert.deepEqual(disk.futureOnlyKey, { nested: true });
  assert.equal(disk.overlayOpacity, 0.8);
  assert.ok(String(disk.obsPassword).startsWith(ENCRYPTED_SECRET_PREFIX));
});

test('migrateStoredSettings：无版本一路走 v1→v2→v3；未来版本 fail-safe', () => {
  const upgraded = migrateStoredSettings({
    cloudStatsEnabled: false,
    memoryReaderEnabled: false,
    obsPassword: 'keep-me',
  });
  assert.equal(upgraded.migrated, true);
  assert.equal(upgraded.future, false);
  assert.equal(upgraded.version, 3);
  assert.equal(upgraded.data.cloudStatsEnabled, true);
  assert.equal(upgraded.data.memoryReaderEnabled, true);
  assert.equal(upgraded.data.obsPassword, 'keep-me');
  assert.equal(upgraded.data.onboardingDone, true);
  assert.equal(upgraded.data.uiMode, 'expert');
  assert.equal(upgraded.data.settingsVersion, 3);

  const future = migrateStoredSettings({
    settingsVersion: 7,
    cloudStatsEnabled: false,
    brandNewFlag: true,
  });
  assert.equal(future.migrated, false);
  assert.equal(future.future, true);
  assert.equal(future.version, 7);
  assert.equal(future.data.cloudStatsEnabled, false);
  assert.deepEqual(collectUnknownSettings({ settingsVersion: 7, brandNewFlag: true }), {
    brandNewFlag: true,
  });
});

test('SettingsStore: 文件存在但 I/O 读失败时禁止一切写盘（防默认值覆盖用户设置）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-readfail-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  // 旧版（无 settingsVersion）设置 + 明文密钥：正常读取会触发迁移与密钥加密双重落盘
  const original = JSON.stringify({
    lang: 'en-US',
    cloudStatsEnabled: false,
    twitchOauth: 'oauth:keep',
  });
  fs.writeFileSync(file, original, 'utf8');
  const mutableFs = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const originalRead = mutableFs.readFileSync;
  mutableFs.readFileSync = ((target: fs.PathLike, ...args: unknown[]) => {
    if (String(target) === file) {
      const err = new Error('denied') as NodeJS.ErrnoException;
      err.code = 'EACCES';
      throw err;
    }
    return (originalRead as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  let store: SettingsStore;
  try {
    store = new SettingsStore(file, defaultSettings('zh-CN'), {
      encrypt: (value) => wrapEncryptedSecret(Buffer.from(value).toString('base64')),
      decrypt: () => undefined,
    });
  } finally {
    mutableFs.readFileSync = originalRead;
  }
  assert.equal(fs.readFileSync(file, 'utf8'), original, '构造期间不得用默认值覆盖原文件');
  assert.equal(store.all.lang, 'zh-CN', '读失败会话按默认值运行');
  assert.throws(() => store.set({ overlayOpacity: 0.8 }), /settings load failed/);
  assert.equal(fs.readFileSync(file, 'utf8'), original, 'set 拒写后原文件仍原样');
});

test('SettingsStore: 首启空文件落盘新默认（云/侧车 true + version=3，引导未完成）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-firstrun-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  const store = new SettingsStore(file, defaultSettings('zh-CN'));
  assert.equal(store.all.cloudStatsEnabled, true);
  assert.equal(store.all.memoryReaderEnabled, true);
  assert.equal(store.all.settingsVersion, 3);
  // 全新安装不跑迁移（M-25）：引导仍是未完成态，且默认落在普通模式
  assert.equal(store.all.onboardingDone, false);
  assert.equal(store.all.uiMode, 'normal');
  const disk = JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>;
  assert.equal(disk.settingsVersion, 3);
  assert.equal(disk.cloudStatsEnabled, true);
  assert.equal(disk.memoryReaderEnabled, true);
});

test('migrateStoredSettings：迁移表缺步不抛，停在可达版本且不回写（M-25）', () => {
  const saved = { ...SETTINGS_MIGRATIONS };
  try {
    for (const k of Object.keys(SETTINGS_MIGRATIONS)) delete SETTINGS_MIGRATIONS[Number(k)];
    const r = migrateStoredSettings({ lang: 'en-US', cloudStatsEnabled: false });
    assert.equal(r.migrated, false);
    assert.equal(r.future, false);
    assert.equal(r.version, LEGACY_SETTINGS_VERSION);
    assert.match(r.error ?? '', /migration missing: v1/);
    assert.equal(r.data.cloudStatsEnabled, false, '缺步时不得半迁移');
    assert.equal(r.data.settingsVersion, LEGACY_SETTINGS_VERSION);
    // 空对象（全新安装）不需要迁移，缺步也无影响
    assert.equal(migrateStoredSettings({}).error, undefined);
  } finally {
    Object.assign(SETTINGS_MIGRATIONS, saved);
  }
});

test('A-18：obsAllowRemote 设置项（默认 false）接通 ObsClient 的远程 opt-in', () => {
  const base = defaultSettings('zh-CN');
  assert.equal(base.obsAllowRemote, false, '默认不允许连非本机 OBS');
  // 走 sanitizeSettingsPatch 的 bool 校验：非法值不落库
  assert.deepEqual(sanitizeSettingsPatch({ obsAllowRemote: true }), { obsAllowRemote: true });
  assert.deepEqual(sanitizeSettingsPatch({ obsAllowRemote: 'yes' }), {});
  // 悬浮层不得改（只有 overlayPos*/overlaySize* 可写）
  assert.equal(overlaySettingKeyWritable('obsAllowRemote'), false);
  // 改了要触发 syncObsClient，否则要重启才生效
  assert.equal(settingsPatchHasAny({ obsAllowRemote: true }, SETTINGS_OBS_SYNC_KEYS), true);
  // 设置 → configure 参数：默认拒远程，opt-in 后放行
  assert.equal(obsClientConfigFromSettings(base).allowRemote, false);
  assert.equal(obsClientConfigFromSettings({ ...base, obsAllowRemote: true }).allowRemote, true);
});

test('A-18：设置页有 obsAllowRemote 开关（登记在 SETTING_ROWS 里）与双语文案', () => {
  // 设置行不再手写在 index.html 里，改由 shared/settingsMeta.SETTING_ROWS 生成
  const row = SETTING_ROWS.find((r) => r.key === 'obsAllowRemote');
  assert.ok(row, 'SETTING_ROWS 里缺 obsAllowRemote 行');
  assert.equal(row.control.kind, 'switch');
  assert.equal(row.hintKey, 'settings.obsAllowRemoteHint');
  for (const locale of ['zh-CN', 'en-US']) {
    const dict = JSON.parse(
      fs.readFileSync(path.resolve(__dirname, `../../../locales/${locale}.json`), 'utf8'),
    ) as Record<string, string>;
    assert.ok(dict['settings.obsAllowRemote'], `${locale} 缺 settings.obsAllowRemote`);
    assert.ok(dict['settings.obsAllowRemoteHint'], `${locale} 缺 settings.obsAllowRemoteHint`);
  }
});

test('P2-18：构造期一次性回写失败不得把异常抛出构造函数（应用仍能启动）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-nowrite-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  // 目标目录位置放一个普通文件：mkdirSync/writeFileSync 必然 ENOTDIR
  const blocker = path.join(dir, 'blocked');
  fs.writeFileSync(blocker, 'not a directory');
  const file = path.join(blocker, 'settings.json');
  let store: SettingsStore | undefined;
  assert.doesNotThrow(() => {
    store = new SettingsStore(file, defaultSettings('zh-CN'));
  }, '首装/迁移落盘失败不应让应用起不来');
  assert.ok(store);
  assert.equal(store.all.lang, 'zh-CN', '内存里的设置仍然可用');
  assert.ok(store.persistError, '落盘失败必须留下可透出的原因，不能静默');
});

test('A06：构造期 persistError 在后续 set() 成功后清除；读失败进 issues 且拒写', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-a06-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  const mutableFs = fsDefault as unknown as { writeFileSync: typeof fs.writeFileSync };
  const originalWrite = mutableFs.writeFileSync;
  let failWrites = 1;
  mutableFs.writeFileSync = ((target: fs.PathLike, ...args: unknown[]) => {
    if (String(target).startsWith(dir) && failWrites > 0) {
      failWrites -= 1;
      throw new Error('mock ENOSPC');
    }
    return (originalWrite as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.writeFileSync;
  try {
    const store = new SettingsStore(file, defaultSettings('zh-CN'));
    assert.ok(store.persistError, '构造期回写失败必须留下 persistError');
    assert.ok(store.issues().some((issue) => issue.kind === 'persist-failed'));
    store.set({ lang: 'en-US' });
    assert.equal(store.persistError, undefined, '写成功后必须清掉旧 persistError');
    assert.deepEqual(store.issues(), []);
    assert.equal(store.all.lang, 'en-US');
  } finally {
    mutableFs.writeFileSync = originalWrite;
  }

  const locked = path.join(dir, 'locked.json');
  fs.writeFileSync(locked, JSON.stringify({ lang: 'en-US', settingsVersion: 2 }));
  const mutableRead = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const originalRead = mutableRead.readFileSync;
  mutableRead.readFileSync = ((target: fs.PathOrFileDescriptor, ...args: unknown[]) => {
    if (String(target) === locked) {
      throw new Error('persistent read denied');
    }
    return (originalRead as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  try {
    const store = new SettingsStore(locked, defaultSettings('zh-CN'));
    assert.equal(store.readFailed, true);
    assert.equal(store.issues().find((issue) => issue.kind === 'read-error')?.store, 'settings');
    assert.throws(() => store.set({ lang: 'en-US' }), new RegExp(SETTINGS_LOAD_FAILED));
    assert.equal(store.all.lang, 'zh-CN', '读失败会话不得用默认值覆盖内存后再假装可写');
  } finally {
    mutableRead.readFileSync = originalRead;
  }
  assert.match(fs.readFileSync(locked, 'utf8'), /en-US/, '原文件必须原样保留');
});

test('R02 SettingsStore：解析/根形状错误覆盖备份成功与失败四条路径', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-r02-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const parseOk = path.join(dir, 'parse-ok.json');
  fs.writeFileSync(parseOk, '{"lang":"en-US","settingsVersion":');
  const parseStore = new SettingsStore(parseOk, defaultSettings('zh-CN'));
  assert.equal(parseStore.readFailed, false);
  assert.ok(parseStore.issues().some((issue) => issue.kind === 'corrupt' && issue.backup));
  parseStore.set({ lang: 'zh-CN' });
  assert.equal(JSON.parse(fs.readFileSync(parseOk, 'utf8')).lang, 'zh-CN');

  const shapeOk = path.join(dir, 'shape-ok.json');
  fs.writeFileSync(shapeOk, '[]');
  const shapeStore = new SettingsStore(shapeOk, defaultSettings('zh-CN'));
  assert.equal(shapeStore.readFailed, false);
  assert.ok(shapeStore.issues().some((issue) => issue.kind === 'corrupt' && issue.backup));
  shapeStore.set({ lang: 'en-US' });
  assert.equal(JSON.parse(fs.readFileSync(shapeOk, 'utf8')).lang, 'en-US');

  const mutableRename = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const originalRename = mutableRename.renameSync;
  mutableRename.renameSync = ((from: fs.PathLike, to: fs.PathLike) => {
    if (String(to).includes('.corrupt-')) throw new Error('backup denied');
    return originalRename(from, to);
  }) as typeof fs.renameSync;
  try {
    const parseFail = path.join(dir, 'parse-fail.json');
    const parseBody = '{"lang":"en-US","twitchOauth":"oauth:keep"';
    fs.writeFileSync(parseFail, parseBody);
    const parseBlocked = new SettingsStore(parseFail, defaultSettings('zh-CN'));
    assert.equal(parseBlocked.readFailed, true);
    assert.ok(parseBlocked.issues().some((issue) => issue.kind === 'corrupt' && !issue.backup));
    assert.throws(() => parseBlocked.set({ lang: 'en-US' }), new RegExp(SETTINGS_LOAD_FAILED));
    assert.equal(fs.readFileSync(parseFail, 'utf8'), parseBody, '备份失败不得覆盖原坏档');

    const shapeFail = path.join(dir, 'shape-fail.json');
    const shapeBody = 'null';
    fs.writeFileSync(shapeFail, shapeBody);
    const shapeBlocked = new SettingsStore(shapeFail, defaultSettings('zh-CN'));
    assert.equal(shapeBlocked.readFailed, true);
    assert.throws(
      () => shapeBlocked.set({ overlayOpacity: 0.5 }),
      new RegExp(SETTINGS_LOAD_FAILED),
    );
    assert.equal(fs.readFileSync(shapeFail, 'utf8'), shapeBody);
  } finally {
    mutableRename.renameSync = originalRename;
  }
});

test('P2-18：显式 set() 落盘失败仍然抛错并回滚（用户动作必须可见）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-settings-setfail-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const blocker = path.join(dir, 'blocked');
  fs.writeFileSync(blocker, 'not a directory');
  const file = path.join(blocker, 'settings.json');
  const store = new SettingsStore(file, defaultSettings('zh-CN'));
  assert.throws(() => store.set({ lang: 'en-US' }));
  assert.equal(store.all.lang, 'zh-CN', '写盘失败必须回滚内存');
});

/* ───────────── 渲染层与主进程的口径单源（docs/12 §1.3 第 6 条「双份并存与双写」） ───────────── */

test('单源：SECRET_PLACEHOLDER / maskedHttpOverlayUrl / hsPath 形状都来自 shared/settingsMeta', () => {
  // 同一个函数对象，不是「两份写法碰巧一致」——后者会在任一侧改动时静默漂移
  assert.equal(SECRET_PLACEHOLDER, META_SECRET_PLACEHOLDER);
  assert.equal(maskedHttpOverlayUrl, metaMaskedHttpOverlayUrl);
});

test('maskedHttpOverlayUrl：token 只留末 6 位；非法地址整段占位；无 token 原样', () => {
  assert.equal(maskedHttpOverlayUrl('not-a-url'), SECRET_PLACEHOLDER);
  assert.equal(maskedHttpOverlayUrl(''), SECRET_PLACEHOLDER);
  const masked = maskedHttpOverlayUrl('http://127.0.0.1:9666/?token=abcdefghij');
  assert.equal(masked, `http://127.0.0.1:9666/?token=${SECRET_PLACEHOLDER}efghij`);
  assert.ok(!masked.includes('abcdefghij'));
  // 占位符按原字符显示，不得被百分号编码成 %E2%80%A2（旧的 new URL 实现会）
  assert.ok(!masked.includes('%E2%80%A2'));
  assert.equal(
    maskedHttpOverlayUrl('http://127.0.0.1:9666/deck'),
    'http://127.0.0.1:9666/deck',
    '没有 token 的地址原样返回',
  );
  // 其它 query 不受影响，token 在中间也认
  assert.equal(
    maskedHttpOverlayUrl('http://h/x?a=1&token=0123456789&b=2'),
    `http://h/x?a=1&token=${SECRET_PLACEHOLDER}456789&b=2`,
  );
});

test('hsPathShapeValid 与 sanitizeHsPath 同口径：空串合法，UNC / 相对路径不合法', () => {
  for (const ok of ['', '  ', 'C:\\Games\\Hearthstone', 'd:/games/hs']) {
    assert.equal(hsPathShapeValid(ok), true, ok);
  }
  for (const bad of ['\\\\server\\share', '//server/share', 'C:foo', 'Hearthstone', '/usr/local']) {
    assert.equal(hsPathShapeValid(bad), false, bad);
    assert.equal(sanitizeHsPath(bad), undefined, `sanitizeHsPath 必须一起拒 ${bad}`);
  }
  // 形状通过的也确实能过主进程那一层
  assert.equal(sanitizeHsPath('C:\\Games\\Hearthstone'), 'C:\\Games\\Hearthstone');
});

test('单源：defaultSettings 的 12 个 skin* 键就是 shared/skin.SKIN_SETTING_DEFAULTS', () => {
  const d = defaultSettings('zh-CN');
  const keys = Object.keys(SKIN_SETTING_DEFAULTS) as (keyof typeof SKIN_SETTING_DEFAULTS)[];
  assert.equal(keys.length, 12, '皮肤设置键数变了，两侧默认值表要一起改');
  for (const key of keys) {
    assert.equal(
      (d as unknown as Record<string, unknown>)[key],
      SKIN_SETTING_DEFAULTS[key],
      `defaultSettings.${key} 与 SKIN_SETTING_DEFAULTS 不一致`,
    );
  }
});

/* ───────────── SETTING_ROWS ↔ SETTING_SCHEMA 一致性（schema→UI 生成的地基） ───────────── */

test('SETTING_ROWS：每个键都在 SETTING_SCHEMA 里，控件形态与 kind 相称', () => {
  const schema = SETTING_SCHEMA as unknown as Record<string, string>;
  /** kind → 允许的控件形态 */
  const ALLOWED: Record<string, readonly string[]> = {
    bool: ['switch'],
    num: ['range', 'number'],
    str: ['text', 'secret', 'hotkey', 'select'],
    enum: ['select', 'seg'],
    color: ['color'],
    path: ['image'],
    json: ['text'],
  };
  let checked = 0;
  for (const row of SETTING_ROWS) {
    if (!row.key) continue; // 语言 / 底图按钮行不直接写某个键
    checked += 1;
    const kind = schema[row.key];
    assert.ok(kind, `SETTING_ROWS 里的 ${row.key} 不是 AppSettings 的键`);
    const allowed = ALLOWED[kind];
    assert.ok(allowed, `${row.key} 的 kind=${kind} 还没登记允许的控件形态`);
    assert.ok(
      allowed.includes(row.control.kind),
      `${row.key}（kind=${kind}）配了 ${row.control.kind} 控件`,
    );
  }
  assert.ok(checked > 40, `只校验了 ${checked} 行，扫描不作数`);
});

test('SETTING_ROWS：数值行的 min/max 不超出 SETTING_NUM_RANGES（否则拖到头会被主进程钳回去）', () => {
  let checked = 0;
  for (const row of SETTING_ROWS) {
    if (row.control.kind !== 'range' && row.control.kind !== 'number') continue;
    const range = SETTING_NUM_RANGES[row.key as keyof typeof SETTING_NUM_RANGES];
    assert.ok(range, `${row.key} 是数值控件但没有 SETTING_NUM_RANGES 条目`);
    checked += 1;
    assert.equal(row.control.min, range.min, `${row.key} 的 min 与主进程语义范围不一致`);
    assert.equal(row.control.max, range.max, `${row.key} 的 max 与主进程语义范围不一致`);
  }
  assert.equal(checked, Object.keys(SETTING_NUM_RANGES).length - 2, '数值行数量变了');
});

test('SETTING_ROWS：枚举行的选项就是 SETTING_ENUM_VALUES（少一个 = 用户选不到那一档）', () => {
  let checked = 0;
  for (const row of SETTING_ROWS) {
    if (row.control.kind !== 'select' && row.control.kind !== 'seg') continue;
    const values = SETTING_ENUM_VALUES[row.key as keyof typeof SETTING_ENUM_VALUES];
    if (!values) continue; // constructedRank 之类是 str kind，取值由 cloudSlices 校验
    checked += 1;
    assert.deepEqual(
      row.control.options.map((o) => o.value),
      [...values],
      `${row.key} 的选项与 SETTING_ENUM_VALUES 不一致`,
    );
  }
  assert.ok(checked >= 5, `只校验了 ${checked} 个枚举行，扫描不作数`);
});

test('SETTING_ROWS：同组的行必须连续（数组顺序就是页面顺序，生成器按组切片）', () => {
  const seen = new Set<string>();
  let prev = '';
  for (const row of SETTING_ROWS) {
    if (row.group !== prev) {
      assert.equal(seen.has(row.group), false, `${row.group} 组的行被别的组隔开了`);
      seen.add(row.group);
      prev = row.group;
    }
  }
  assert.ok(seen.size >= 5, `只扫到 ${seen.size} 个组，扫描不作数`);
});
