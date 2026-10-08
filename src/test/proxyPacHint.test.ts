/**
 * IR2-D-02（用户裁决：实现 WinHTTP 解析 PAC / WPAD）：代理「跟随系统」在 Windows 上按系统代理设置逐个请求
 * 地址取代理——自动检测（WPAD）→ 设置脚本（PAC）→ 固定代理（ProxyServer + ProxyOverride）→ 直连，
 * 进程设了 HTTP(S)_PROXY 时以环境变量为准（Rust：`hm_data::net::system_proxy` 纯逻辑 +
 * `hm-app` `system_proxy`（WinHTTP FFI / 逐地址缓存））。
 *
 * r7-integ 当时只做了「如实写明不认 PAC」的必做两项，本文件原先锁的就是那个口径；实现落地后改锁新口径：
 * 设置页提示与「更多说明」、契约注释、README 都写「认 PAC / 自动检测」，不得再写「不支持自动配置脚本」；
 * 行内提示 ≤60 字（IR2-G-20），细节进 `settings.proxyHintMore`。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import type { SettingRowSchema } from '../shared/contract/index.js';

/**
 * 设置页行表：r15 起唯一来源是宿主 `settings_ui_schema().rows`（TS `settingsMeta.SETTING_ROWS` 随主窗删除），
 * 经 ts_contract 生成的对拍向量读（宿主改行表不 bless 即红）。
 */
const SETTING_ROWS = (CONTRACT_VECTORS as unknown as { settingsUiRows: SettingRowSchema[] })
  .settingsUiRows;

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const dictOf = (file: string): Record<string, string> =>
  JSON.parse(read(file)) as Record<string, string>;
/** 按码点计字数（中文一个字算一个） */
const chars = (s: string): number => [...s].length;

test('IR2-D-02 / IR2-G-20：代理行内提示 ≤60 字，写明「跟随系统」认 PAC / 自动检测并指向「手动指定」', () => {
  for (const file of ['locales/zh-CN.json', 'locales/en-US.json']) {
    const dict = dictOf(file);
    const hint = dict['settings.proxyHint'] ?? '';
    const system = dict['settings.proxyMode.system'] ?? '';
    const manual = dict['settings.proxyMode.manual'] ?? '';
    assert.ok(hint.includes('PAC'), `${file}：proxyHint 要写明认 PAC：${hint}`);
    assert.ok(system !== '' && hint.includes(system), `${file}：proxyHint 要点名「${system}」`);
    assert.ok(manual !== '' && hint.includes(manual), `${file}：proxyHint 要指向「${manual}」`);
    assert.doesNotMatch(
      hint,
      /不支持自动配置脚本|not supported|只认/,
      `${file}：旧口径残留：${hint}`,
    );
  }
  const zh = dictOf('locales/zh-CN.json')['settings.proxyHint'] ?? '';
  assert.ok(chars(zh) <= 60, `zh-CN proxyHint ${chars(zh)} 字 > 60：${zh}`);
  assert.ok(zh.includes('自动检测'), zh);
});

test('IR2-D-02：「更多说明」两语种都在，写清 WPAD → PAC → 固定代理 → 直连与环境变量优先', () => {
  const row = SETTING_ROWS.find((r) => r.key === 'proxyMode');
  assert.equal(row?.hintKey, 'settings.proxyHint');
  assert.equal(row?.hintTipKey, 'settings.proxyHintMore', '代理行要挂「更多说明」');
  for (const [file, fallback] of [
    ['locales/zh-CN.json', '固定代理'],
    ['locales/en-US.json', 'falls back'],
  ] as const) {
    const dict = dictOf(file);
    const more = dict['settings.proxyHintMore'] ?? '';
    const manual = dict['settings.proxyMode.manual'] ?? '';
    assert.ok(more !== '', `${file} 缺 settings.proxyHintMore`);
    const wpad = more.indexOf('WPAD');
    const pac = more.indexOf('PAC');
    assert.ok(wpad >= 0 && pac > wpad, `${file}：先写自动检测（WPAD）再写设置脚本（PAC）：${more}`);
    assert.ok(more.includes(fallback), `${file}：要写明回落固定代理：${more}`);
    assert.ok(more.includes('HTTP_PROXY'), `${file}：要写明环境变量优先：${more}`);
    assert.ok(manual !== '' && more.includes(manual), `${file}：要指向「${manual}」`);
    assert.doesNotMatch(more, /不支持自动配置脚本|scripts? (?:are|is) not supported/, file);
  }
});

test('IR2-D-02：契约注释与 README 写新口径（认 PAC / WPAD），不再说「不支持自动配置脚本」或「企业策略 / PAC」', () => {
  for (const rel of ['crates/hm-contract/src/types.rs', 'src/shared/contract/settings.ts']) {
    const src = read(rel);
    assert.doesNotMatch(src, /企业策略 \/ PAC|走 Chromium 网络栈才认这些/, rel);
    assert.doesNotMatch(src, /不支持自动配置脚本|不认 PAC/, rel);
    assert.match(src, /自动检测（WPAD）→\s*(?:\/\/\/|\*)\s*设置脚本（PAC）→ 固定代理/, rel);
  }
  const readme = read('README.md');
  assert.doesNotMatch(readme, /不认 PAC/);
  assert.match(readme, /认 PAC 自动配置脚本与「自动检测设置」/);
  assert.match(readme, /proxyRoute/);
});

test('IR2-D-02：宿主真的接了 WinHTTP——跟随系统时取数客户端挂逐地址代理回调，签名含「自动检测设置」', () => {
  const winhttp = read('crates/hm-app/src/system_proxy/winhttp.rs');
  for (const api of [
    'WinHttpGetIEProxyConfigForCurrentUser',
    'WinHttpGetProxyForUrl',
    'fAutoLogonIfChallenged = 1',
    'GlobalFree',
  ])
    assert.ok(winhttp.includes(api), `winhttp.rs 缺 ${api}`);
  const stores = read('crates/hm-app/src/stores.rs');
  assert.match(
    stores,
    /system_proxy::system_mode_proxy\(\)/,
    'build_http_client_from 未接跟随系统代理',
  );
  assert.match(stores, /\|auto=\{auto\}/, '系统代理签名缺「自动检测设置」');
  assert.match(
    read('crates/hm-app/Cargo.toml'),
    /"Win32_Networking_WinHttp"/,
    'windows-sys 缺 WinHttp 特性',
  );
  assert.match(read('crates/hm-app/src/diagnostics.rs'), /"proxyRoute"/, '诊断包缺 proxyRoute 行');
});
