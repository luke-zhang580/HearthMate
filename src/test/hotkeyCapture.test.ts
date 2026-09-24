/**
 * IR2-C-02：设置页热键捕获（`appSettings.ts` 的 `mainKeyOf` / `accelFromEvent`）产出的加速键，
 * 必须是 Rust `global-hotkey 0.8`（Tauri 全局热键插件的解析器）认的写法。
 *
 * 旧捕获器按 Electron 语法把 Enter 记成 `Return`，global-hotkey 的 `parse_key` 只收 `ENTER`：
 * 含回车的热键永远注册失败，还被状态页误报成「可能被其它程序占用」。
 * Rust 侧 `hotkeys::tests::CAPTURE_MAIN_KEYS` 逐项断言可解析；这里断言捕获器的每个产出都在那张表里
 * （反向也查：表里没有捕获器产不出的死项），两边的键名表因此不会各自漂移。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { importRenderer, withDom } from './fixtures/dom';

const REPO = path.resolve(__dirname, '../..');

type Mods = Partial<Record<'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey', boolean>>;
interface KeyLike {
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
  code: string;
}
interface CaptureModule {
  mainKeyOf(e: { code: string }): string;
  accelFromEvent(e: KeyLike): string;
  HOTKEY_NAMED_KEYS: Readonly<Record<string, string>>;
}

const ev = (code: string, mods: Mods = {}): KeyLike => ({
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  code,
  ...mods,
});

/** Rust `hotkeys::tests::CAPTURE_MAIN_KEYS` 的条目（Rust 字符串字面量去转义）。 */
function rustCaptureKeys(): Set<string> {
  const src = fs.readFileSync(path.join(REPO, 'crates/hm-app/src/hotkeys.rs'), 'utf8');
  const start = src.indexOf('const CAPTURE_MAIN_KEYS: &[&str] = &[');
  assert.ok(start >= 0, 'hotkeys.rs 里找不到 CAPTURE_MAIN_KEYS');
  const body = src.slice(start, src.indexOf('];', start));
  return new Set(
    [...body.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]!.replace(/\\(.)/g, '$1')),
  );
}

test('IR2-C-02：回车记成 Enter，不再是 global-hotkey 不认的 Electron 写法 Return', async () => {
  await withDom('', async () => {
    const mod = await importRenderer<CaptureModule>('appSettings.js');
    assert.equal(mod.mainKeyOf({ code: 'Enter' }), 'Enter');
    assert.equal(mod.accelFromEvent(ev('Enter', { ctrlKey: true })), 'Ctrl+Enter');
    assert.equal(
      mod.accelFromEvent(ev('Enter', { altKey: true, shiftKey: true })),
      'Alt+Shift+Enter',
    );
    // 裸回车（无修饰键）不成热键，与其它非 F 键同口径
    assert.equal(mod.accelFromEvent(ev('Enter')), '');
  });
});

test('IR2-C-02：捕获器能产出的每个主键名都在 Rust 逐项可解析的 CAPTURE_MAIN_KEYS 里（双向）', async () => {
  const rust = rustCaptureKeys();
  assert.ok(rust.size >= 90, `CAPTURE_MAIN_KEYS 只解析出 ${rust.size} 项，解析口径可能坏了`);
  assert.ok(rust.has('Enter') && !rust.has('Return'));
  await withDom('', async () => {
    const mod = await importRenderer<CaptureModule>('appSettings.js');
    const codes = [
      ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map((c) => `Key${c}`),
      ...'0123456789'.split('').map((d) => `Digit${d}`),
      ...'0123456789'.split('').map((d) => `Numpad${d}`),
      ...Array.from({ length: 24 }, (_, i) => `F${i + 1}`),
      ...Object.keys(mod.HOTKEY_NAMED_KEYS),
    ];
    const produced = new Set<string>();
    for (const code of codes) {
      const accel = mod.accelFromEvent(ev(code, { ctrlKey: true }));
      assert.ok(accel.startsWith('Ctrl+'), `${code} → 「${accel}」`);
      produced.add(accel.slice('Ctrl+'.length));
    }
    for (const key of produced) {
      assert.ok(
        rust.has(key),
        `捕获器会产出 ${key}，但 Rust CAPTURE_MAIN_KEYS 没有它（global-hotkey 可能不认）`,
      );
    }
    for (const key of rust) {
      assert.ok(produced.has(key), `CAPTURE_MAIN_KEYS 里的 ${key} 捕获器产不出（死项）`);
    }
  });
});
