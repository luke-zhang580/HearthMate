/**
 * 出网口径（M4）的行为测试：可注入的默认 fetch + 代理设置解析。
 *
 * 此前默认实现硬编码 Node 全局 fetch（undici），不认系统代理 / PAC / 企业策略，
 * 大陆玩家的云统计与卡库刷新静默失败，且没有任何代理设置项。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  PROXY_BYPASS_RULES,
  PROXY_MODES,
  defaultFetch,
  fetchJsonLimited,
  proxyConfigSummary,
  resolveProxyConfig,
  sanitizeProxyUrl,
  setDefaultFetch,
} from '../fetchSafe';
import {
  SETTING_ENUM_VALUES,
  SETTINGS_PROXY_SYNC_KEYS,
  sanitizeSettingsPatch,
} from '../settingsSchema';
import { defaultSettings } from '../settings';

test('setDefaultFetch：未注入时是全局 fetch；注入后 fetchSafe 全链路都走新实现', async () => {
  const original = defaultFetch();
  assert.equal(typeof original, 'function');

  const calls: string[] = [];
  setDefaultFetch((url) => {
    calls.push(url);
    return Promise.resolve(
      new Response(JSON.stringify({ ok: 1 }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    );
  });
  try {
    const body = await fetchJsonLimited('https://example.test/a.json', {
      maxBytes: 1024,
      timeoutMs: 500,
    });
    assert.deepEqual(body, { ok: 1 });
    assert.deepEqual(calls, ['https://example.test/a.json'], '默认实现必须被真的用上');
  } finally {
    setDefaultFetch(undefined);
  }
  // 复位后回到全局 fetch（传 undefined 即恢复默认）
  assert.equal(typeof defaultFetch(), 'function');
});

test('setDefaultFetch：显式传入的 fetchFn 仍然优先于默认实现（测试注入不被夺走）', async () => {
  const seen: string[] = [];
  setDefaultFetch(() => {
    throw new Error('默认实现不该被调用');
  });
  try {
    const body = await fetchJsonLimited('https://example.test/b.json', {
      maxBytes: 1024,
      timeoutMs: 500,
      fetchFn: (url: string) => {
        seen.push(url);
        return Promise.resolve(
          new Response('{"v":2}', {
            status: 200,
            headers: { 'content-type': 'application/json' },
          }),
        );
      },
    });
    assert.deepEqual(body, { v: 2 });
    assert.deepEqual(seen, ['https://example.test/b.json']);
  } finally {
    setDefaultFetch(undefined);
  }
});

test('sanitizeProxyUrl：补默认 scheme、剥凭据、拒非代理协议', () => {
  assert.equal(sanitizeProxyUrl('http://127.0.0.1:7890'), 'http://127.0.0.1:7890');
  assert.equal(sanitizeProxyUrl('127.0.0.1:7890'), 'http://127.0.0.1:7890', '裸 host:port 补 http');
  assert.equal(sanitizeProxyUrl('socks5://127.0.0.1:1080'), 'socks5://127.0.0.1:1080');
  assert.equal(sanitizeProxyUrl('  https://proxy.corp:3128  '), 'https://proxy.corp:3128');
  assert.equal(
    sanitizeProxyUrl('http://user:pass@proxy.corp:3128'),
    'http://proxy.corp:3128',
    '凭据必须剥掉——带凭据的规则会被 Chromium 整条忽略',
  );
  assert.equal(sanitizeProxyUrl('ftp://proxy:21'), '', '非代理协议');
  assert.equal(sanitizeProxyUrl('file:///etc/passwd'), '');
  assert.equal(sanitizeProxyUrl(''), '');
  assert.equal(sanitizeProxyUrl('   '), '');
  assert.equal(sanitizeProxyUrl(123), '');
  assert.equal(sanitizeProxyUrl(`http://${'a'.repeat(600)}`), '', '超长拒收');
});

test('resolveProxyConfig：三档语义；manual 地址非法时退回系统代理而不是掐断出网', () => {
  assert.deepEqual(resolveProxyConfig('system', ''), { mode: 'system' });
  assert.deepEqual(resolveProxyConfig(undefined, ''), { mode: 'system' }, '缺省跟随系统');
  assert.deepEqual(resolveProxyConfig('direct', 'http://x:1'), { mode: 'direct' });
  assert.deepEqual(resolveProxyConfig('manual', 'http://127.0.0.1:7890'), {
    proxyRules: 'http://127.0.0.1:7890',
    proxyBypassRules: PROXY_BYPASS_RULES,
  });
  assert.deepEqual(
    resolveProxyConfig('manual', 'nonsense://x'),
    { mode: 'system' },
    'manual 但地址非法 → 退回系统，不得变成「无代理且无系统代理」',
  );
  // 本机地址（OBS / 自建 http overlay）必须绕过代理
  assert.match(PROXY_BYPASS_RULES, /127\.0\.0\.1/);
  assert.match(PROXY_BYPASS_RULES, /localhost/);

  assert.equal(proxyConfigSummary({ mode: 'system' }), 'system');
  assert.equal(proxyConfigSummary({ mode: 'direct' }), 'direct');
  assert.equal(proxyConfigSummary({ proxyRules: 'socks5://h:1' }), 'socks5://h:1');
});

test('代理设置项：默认跟随系统、枚举与 PROXY_MODES 一致、IPC 补丁可写', () => {
  const defaults = defaultSettings('zh-CN');
  assert.equal(defaults.proxyMode, 'system');
  assert.equal(defaults.proxyUrl, '');
  assert.deepEqual(SETTING_ENUM_VALUES.proxyMode, [...PROXY_MODES]);
  assert.deepEqual([...SETTINGS_PROXY_SYNC_KEYS], ['proxyMode', 'proxyUrl']);

  const patch = sanitizeSettingsPatch({ proxyMode: 'manual', proxyUrl: 'http://127.0.0.1:7890' });
  assert.equal(patch.proxyMode, 'manual');
  assert.equal(patch.proxyUrl, 'http://127.0.0.1:7890');
  assert.equal(
    sanitizeSettingsPatch({ proxyMode: 'tor' }).proxyMode,
    undefined,
    '未知档位一律丢弃',
  );
});
