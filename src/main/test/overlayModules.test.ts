/**
 * `src/shared/overlay.ts` 拆分后的结构锁（docs/12 §1.3-1 / §7.2-10）。
 *
 * 拆分前这里是 1805 行 172 个导出的杂物间，主进程与 36 个渲染文件都 import 它。
 * 拆完之后 overlay.ts 只剩再导出桶，实现分在 overlay/{geometry,counters,bg,pop,fp,panel}.ts。
 * 这份用例不做正则匹配，而是**真的把模块 import 进来比对导出名集合**：
 *   · 桶必须把每个子模块的导出一个不落地透出来——少一个，调用方就是编译期报错；
 *   · 桶不许自带实现——否则「杂物间」会顺着这个口子长回来；
 *   · 子模块之间不许出现同名导出——`export *` 遇到重名会静默丢掉那个名字。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as barrelNs from '../../shared/overlay.js';
import * as geometry from '../../shared/overlay/geometry.js';
import * as counters from '../../shared/overlay/counters.js';
import * as bg from '../../shared/overlay/bg.js';
import * as pop from '../../shared/overlay/pop.js';
import * as fp from '../../shared/overlay/fp.js';
import * as panel from '../../shared/overlay/panel.js';
import * as prob from '../../shared/overlay/prob.js';

const ROOT = path.resolve(__dirname, '../../..');

/** 与 overlay.ts 的 `export *` 列表一致；新增模块时两处一起改 */
const MODULES: readonly (readonly [string, Record<string, unknown>])[] = [
  ['geometry', geometry],
  ['counters', counters],
  ['bg', bg],
  ['pop', pop],
  ['fp', fp],
  ['panel', panel],
  ['prob', prob],
];

/** 取一个模块命名空间的导出名 */
function exportsOf(ns: Record<string, unknown>): string[] {
  return Object.keys(ns)
    .filter((k) => k !== 'default' && k !== '__esModule')
    .sort();
}

test('overlay 桶把每个子模块的导出都透出来了，且自己不带实现', () => {
  const barrel = exportsOf(barrelNs as unknown as Record<string, unknown>);
  assert.ok(barrel.length > 150, `桶只导出 ${barrel.length} 个名字，扫描不作数`);

  const seen = new Map<string, string>();
  for (const [mod, ns] of MODULES) {
    const names = exportsOf(ns);
    assert.ok(names.length > 0, `overlay/${mod}.ts 一个导出都没有`);
    for (const name of names) {
      const prev = seen.get(name);
      // `export *` 遇到重名会把那个名字整个丢掉，调用方拿到 undefined 却不报错
      assert.equal(prev, undefined, `${name} 在 overlay/${mod}.ts 与 overlay/${prev}.ts 里重名`);
      seen.set(name, mod);
      assert.ok(barrel.includes(name), `桶漏了 overlay/${mod}.ts 的 ${name}`);
    }
  }

  // 桶里只允许出现子模块的导出，外加从 cardMarkers 直接透出的那一个历史出口
  const extras = barrel.filter((n) => !seen.has(n));
  assert.deepEqual(extras, ['showPossibleCount'], '桶里出现了不属于任何子模块的导出');
});

test('overlay.ts 只写再导出，不写实现 —— 杂物间不许长回来', () => {
  const src = fs
    .readFileSync(path.join(ROOT, 'src/shared/overlay.ts'), 'utf8')
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/^\s*\/\/.*$/gm, '');
  const stmts = src
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean);
  assert.ok(stmts.length >= MODULES.length, `overlay.ts 只有 ${stmts.length} 行语句，扫描不作数`);
  const bad = stmts.filter((l) => !l.startsWith('export * from') && !l.startsWith('export {'));
  assert.deepEqual(bad, [], 'overlay.ts 出现了再导出以外的语句：');
});

test('拆出来的模块都在，且没人再往 overlay.ts 里塞实现', () => {
  for (const [mod] of MODULES) {
    const file = path.join(ROOT, 'src/shared/overlay', `${mod}.ts`);
    assert.ok(fs.existsSync(file), `缺 src/shared/overlay/${mod}.ts`);
    const text = fs.readFileSync(file, 'utf8');
    assert.ok(text.length > 200, `overlay/${mod}.ts 只有 ${text.length} 字节，扫描不作数`);
    // 子模块之间只允许单向借用（bg 用 panel 的 gameRound），不许回头 import 桶造成环
    assert.doesNotMatch(
      text,
      /from '\.\.\/overlay\.js'/,
      `overlay/${mod}.ts 不该反过来 import 桶（会成环）`,
    );
  }
});
