import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  defaultSettings,
  ENCRYPTED_SECRET_PREFIX,
  SettingsStore,
  wrapEncryptedSecret,
  unwrapEncryptedSecret,
  secretDecryptReady,
  secretEncryptAvailable,
  type SettingsSecretCodec,
} from '../settings';
import {
  MAX_SETTING_NUM,
  MAX_SETTING_STR_LEN,
  redactSettings,
  sanitizeHsPath,
  sanitizeSettingsPatch,
  sanitizeStoredSettings,
  SECRET_PLACEHOLDER,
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
    overlayScale: '1.2', // num 收到字符串
    overlayOpacity: Number.NaN,
    overlayFontScale: Number.POSITIVE_INFINITY,
    turnSoundVolume: MAX_SETTING_NUM * 10, // 超大数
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

test('sanitizeSettingsPatch: 密钥占位符不回写 obsPassword/twitchOauth', () => {
  // 设置页回显占位符原样提交 → 丢弃，不得覆盖主进程持有的真实密钥
  assert.deepEqual(
    sanitizeSettingsPatch({ obsPassword: SECRET_PLACEHOLDER, twitchOauth: SECRET_PLACEHOLDER }),
    {},
  );
  // 真实新值与"清空"（空串）正常放行
  assert.deepEqual(
    sanitizeSettingsPatch({ obsPassword: 'real-pass', twitchOauth: '' }),
    { obsPassword: 'real-pass', twitchOauth: '' },
  );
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
  assert.equal(settingsPatchHasAny({ httpOverlayPort: 9666 }, SETTINGS_HTTP_OVERLAY_SYNC_KEYS), true);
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
