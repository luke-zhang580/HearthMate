/**
 * r14-p3-misc（work-aa 验收 NEW-r11-size-split-04）：hm-ui 引导脚本 `crates/hm-ui/boot.js` 的选包规则与 Rust
 * `Params::parse`（`crates/hm-ui/src/boot.rs`）对拍。
 *
 * - 共享向量 `crates/hm-ui/boot-vectors.json`：Rust 原生单测 `boot::tests::page_rules_match_the_shared_boot_vectors`
 *   读同一份，断言解析出的页；这里断言 boot.js 选不选悬浮层包（⇔ Rust 解析出的页不是主窗）。
 * - boot.js 是浏览器模块脚本（加载即执行、顶层 await），这里只截取 `// <boot-rules>` 与 `// </boot-rules>` 两行标记
 *   之间的三个纯函数（`pageParam` / `windowLabel` / `wantsOverlay`），放进 node:vm 沙箱跑：`location.search` 与
 *   `window`（Tauri 全局）由用例给出。窗口 label 两条来路（`__TAURI__.webviewWindow` API 与
 *   `__TAURI_INTERNALS__.metadata`）都喂一遍——「label ≠ main → 改载悬浮层包」这条路径此前从没真正执行过。
 * - Rust 一侧取 label 的 `bridge::current_window_label` 只能在 wasm 里跑；它与 `windowLabel` 的先后 / 回落 / 空串口径
 *   在下面「来路」用例里按 JS 侧锁住（两侧代码逐行对照见 bridge.rs 注释）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as vm from 'node:vm';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string) => fs.readFileSync(path.join(ROOT, rel), 'utf8');

interface BootVector {
  search: string;
  label: string | null;
  page: 'main' | 'overlay' | 'status';
  overlay: boolean;
  note: string;
}

interface BootRules {
  pageParam(): string | null;
  windowLabel(): string | null;
  wantsOverlay(): boolean;
}

const BEGIN = '// <boot-rules>';
const END = '// </boot-rules>';

/** boot.js 里两行标记之间的源码（只含三个函数声明）。 */
function rulesSource(): string {
  const text = read('crates/hm-ui/boot.js');
  const begin = text.indexOf(BEGIN);
  const end = text.indexOf(END);
  assert.ok(begin >= 0 && end > begin, `boot.js 里要有 ${BEGIN} … ${END} 两行标记`);
  return text.slice(begin, end);
}

const RULES = rulesSource();

/** 在沙箱里载入三个函数：`location.search` 与 `window` 由调用方给。 */
function load(search: string, win: object): BootRules {
  const sandbox = vm.createContext({ location: { search }, window: win });
  return vm.runInContext(
    `${RULES}\n({ pageParam, windowLabel, wantsOverlay });`,
    sandbox,
  ) as BootRules;
}

/** 只经 `__TAURI_INTERNALS__.metadata.currentWebview.label` 给出 label 的窗口。 */
const viaInternals = (label: unknown): object => ({
  __TAURI_INTERNALS__: { metadata: { currentWebview: { label } } },
});

/** 只经 `__TAURI__.webviewWindow.getCurrentWebviewWindow().label` 给出 label 的窗口。 */
const viaApi = (label: unknown): object => ({
  __TAURI__: { webviewWindow: { getCurrentWebviewWindow: () => ({ label }) } },
});

const VECTORS = JSON.parse(read('crates/hm-ui/boot-vectors.json')) as BootVector[];

test('boot-vectors.json 形状自洽：overlay ⇔ 页不是主窗', () => {
  assert.ok(VECTORS.length >= 20, `向量太少：${VECTORS.length}`);
  for (const v of VECTORS) {
    assert.ok(['main', 'overlay', 'status'].includes(v.page), JSON.stringify(v));
    assert.equal(v.overlay, v.page !== 'main', JSON.stringify(v));
    assert.ok(v.label === null || typeof v.label === 'string', JSON.stringify(v));
  }
});

test('boot.js 选包规则与 Rust Params::parse 对拍（共享向量，label 两条来路各一遍）', () => {
  for (const v of VECTORS) {
    const windows: [string, object][] =
      v.label === null
        ? [['无 Tauri 全局', {}]]
        : [
            ['__TAURI_INTERNALS__', viaInternals(v.label)],
            ['webviewWindow API', viaApi(v.label)],
          ];
    for (const [via, win] of windows) {
      const rules = load(v.search, win);
      assert.equal(rules.wantsOverlay(), v.overlay, `${JSON.stringify(v)}（label 经 ${via}）`);
    }
  }
});

test('windowLabel 的来路：API 优先、抛错或非字符串时回落 metadata、空串视为没有（同 bridge.rs current_window_label）', () => {
  const internals = viaInternals('overlay');
  const throwing = {
    ...internals,
    __TAURI__: {
      webviewWindow: {
        getCurrentWebviewWindow: () => {
          throw new Error('no webview');
        },
      },
    },
  };
  assert.equal(load('', throwing).windowLabel(), 'overlay', 'API 抛错 → 回落 metadata');
  assert.equal(
    load('', { ...internals, ...viaApi(5) }).windowLabel(),
    'overlay',
    'API 给非字符串 → 回落 metadata',
  );
  assert.equal(
    load('', { ...internals, ...viaApi('main') }).windowLabel(),
    'main',
    'API 给了字符串就不看 metadata',
  );
  const blankApi = load('', { ...internals, ...viaApi('') });
  assert.equal(blankApi.windowLabel(), null, 'API 给空串：不回落、视为没有');
  assert.equal(blankApi.wantsOverlay(), false);
  assert.equal(load('', viaInternals(7)).windowLabel(), null, 'metadata 非字符串');
  assert.equal(load('', {}).windowLabel(), null, '无 Tauri 全局');
});

test('pageParam 取最后一个 page、无「=」为空串、没有 page 为 null', () => {
  assert.equal(load('?page=overlay&page=status', {}).pageParam(), 'status');
  assert.equal(load('?page', {}).pageParam(), '');
  assert.equal(load('?mode=json', {}).pageParam(), null);
  assert.equal(load('', {}).pageParam(), null);
});
