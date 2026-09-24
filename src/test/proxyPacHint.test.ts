/**
 * IR2-D-02：「跟随系统」代理只认系统设置 / 环境变量里的固定代理服务器（reqwest `system-proxy`：
 * Windows 读 `Internet Settings` 的 `ProxyEnable` / `ProxyServer` / `ProxyOverride`），不认 PAC / WPAD
 * （归档前 Electron `net.fetch` 走 Chromium 网络栈才认）。设置页提示与契约注释必须如实写明并指向
 * 「手动指定」，不得再声称「企业策略 / PAC」。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');

test('IR2-D-02：设置页代理提示写明「跟随系统」不支持 PAC，并指向「手动指定」', () => {
  for (const [file, pac] of [
    ['locales/zh-CN.json', '不支持自动配置脚本（PAC'],
    ['locales/en-US.json', 'automatic configuration scripts (PAC'],
  ] as const) {
    const dict = JSON.parse(read(file)) as Record<string, string>;
    const hint = dict['settings.proxyHint'] ?? '';
    const manual = dict['settings.proxyMode.manual'] ?? '';
    assert.ok(hint.includes(pac), `${file}：proxyHint 要写明不支持 PAC：${hint}`);
    assert.ok(manual !== '' && hint.includes(manual), `${file}：proxyHint 要指向「${manual}」`);
  }
});

test('IR2-D-02：契约注释与 README 不再声称「跟随系统」认 PAC / 企业策略', () => {
  for (const rel of [
    'crates/hm-contract/src/types.rs',
    'src/shared/contract/settings.ts',
    'README.md',
  ]) {
    assert.doesNotMatch(read(rel), /企业策略 \/ PAC|走 Chromium 网络栈才认这些/, rel);
  }
  assert.match(read('README.md'), /不认 PAC/);
});
