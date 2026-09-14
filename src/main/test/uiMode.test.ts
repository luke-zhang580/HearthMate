/**
 * 「普通 / 专家模式」的回归锁。
 *
 * 和 tokens.test.ts 同样是**源码锁**：渲染层进不了 .test-dist、Electron 在 CI 里起不来，
 * 只能断言「那条判定确实按这个形态存在」。所以每条扫描都先断言扫描面非空
 * （文件读到了、命中数 > 0），再断言内容——grep 型断言零匹配会静默全绿。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { defaultSettings } from '../settings';
import { SETTING_SCHEMA, SETTING_ENUM_VALUES } from '../settingsSchema';
import { migrateV2toV3, CURRENT_SETTINGS_VERSION } from '../settingsMigrate';

const ROOT = path.resolve(__dirname, '../../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 200, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};
const walk = (dir: string, out: string[] = []): string[] => {
  for (const name of fs.readdirSync(path.join(ROOT, dir))) {
    const rel = `${dir}/${name}`;
    if (fs.statSync(path.join(ROOT, rel)).isDirectory()) walk(rel, out);
    else if (rel.endsWith('.ts')) out.push(rel);
  }
  return out;
};

/* ───────────────── 设置键本身 ───────────────── */

test('uiMode：全新安装默认 normal，老用户迁移落 expert', () => {
  assert.equal(defaultSettings('zh-CN').uiMode, 'normal');
  // 升级不得把老用户习惯的完整界面悄悄砍简（沿用 v1→v2「不得被改现状」口径）
  assert.equal(migrateV2toV3({}).uiMode, 'expert');
  assert.equal(CURRENT_SETTINGS_VERSION, 3);
});

test('uiMode：schema 只认两个值', () => {
  assert.equal(SETTING_SCHEMA.uiMode, 'enum');
  assert.deepEqual([...SETTING_ENUM_VALUES.uiMode], ['normal', 'expert']);
});

test('helpLevel 已彻底删除（留着会和模式开关重复调同一个复杂度）', () => {
  const files = [...walk('src/main'), ...walk('src/shared'), ...walk('src/renderer/src')].filter(
    (f) => !f.endsWith('uiMode.test.ts'),
  );
  assert.ok(files.length > 100, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
  // 遍历时不能用 read() 的体积守卫：src/main/types.ts 只是个 110 字节的再导出桩，
  // 合法地小。这里该守的是「文件数」（上面已断言 > 100），不是每个文件的大小。
  const hits = files.filter((f) => /helpLevel/i.test(fs.readFileSync(path.join(ROOT, f), 'utf8')));
  assert.deepEqual(hits, [], `仍引用 helpLevel：${hits.join(', ')}`);
  for (const rel of ['locales/zh-CN.json', 'locales/en-US.json', 'src/renderer/index.html']) {
    assert.doesNotMatch(read(rel), /helpLevel/i, `${rel} 仍含 helpLevel`);
  }
});

/* ───────────────── 判定口径 ───────────────── */

test('模式判定一律写 !== expert —— 缺 state 时必须安全地落到普通', () => {
  const files = walk('src/renderer/src');
  let checked = 0;
  const bad: string[] = [];
  for (const rel of files) {
    const src = read(rel);
    for (const m of src.matchAll(/uiMode\s*(===|!==)\s*'(normal|expert)'/g)) {
      checked++;
      // 允许 `=== 'expert'`（判专家）与 `!== 'expert'`（判普通）；
      // `=== 'normal'` 会在 uiMode 缺值时判成专家，等于把全套复杂界面塞给新用户
      if (m[2] === 'normal') bad.push(`${rel}: ${m[0]}`);
    }
  }
  assert.ok(checked >= 5, `只扫到 ${checked} 处 uiMode 判定，扫描不作数`);
  assert.deepEqual(bad, [], `这些判定在缺值时会倒向专家：\n${bad.join('\n')}`);
});

/* ───────────────── 关键牌五分类 ───────────────── */

test('关键牌五类各有自己的图标，且都能在 sprite 里解析到（形状是主通道）', () => {
  const board = read('src/renderer/src/overlayBoard.ts');
  const map = board.slice(board.indexOf('GC_REASON_ICON'));
  const pairs = [
    ...map.matchAll(/(quest|location|legendary|titan|objective):\s*'(i-[a-z0-9-]+)'/g),
  ];
  assert.equal(pairs.length, 5, `五类映射只找到 ${pairs.length} 条`);
  const icons = pairs.map((p) => p[2]!);
  assert.equal(new Set(icons).size, 5, `五类图标有重复：${icons.join(', ')}——颜色可以重，形状不行`);
  const syms = new Set(
    [...read('src/renderer/icons.svg').matchAll(/<symbol id="(i-[a-z0-9-]+)"/g)].map((m) => m[1]),
  );
  assert.ok(syms.size > 80, `sprite 只解析到 ${syms.size} 枚，扫描不作数`);
  for (const ic of icons) assert.ok(syms.has(ic), `icons.svg 缺 ${ic}`);
});

test('普通模式下关键牌不进面板，改由战场竖条呈现', () => {
  const hud = read('src/renderer/src/overlayHud.ts');
  const at = hud.indexOf('export function gameChangersSection');
  assert.ok(at > 0, '找不到 gameChangersSection');
  // 闸必须在取 list 之前，否则普通模式仍会白算一遍
  const head = hud.slice(at, at + 700);
  assert.match(head, /uiMode !== 'expert'\)\s*return null;/, 'gameChangersSection 缺普通模式早退');
  const board = read('src/renderer/src/overlayBoard.ts');
  for (const fn of ['renderKeyCards', 'renderSecretCandidates'])
    assert.match(board, new RegExp(`export function ${fn}\\(`), `overlayBoard 缺导出 ${fn}`);
});

/* ───────────────── 战场宿主节点 ───────────────── */

test('战场部件的宿主节点都在，且初始 hidden（TS 侧一律「缺节点就跳过」）', () => {
  const html = read('src/renderer/overlay.html');
  for (const id of ['gc-mine', 'gc-opp', 'secret-cands']) {
    const re = new RegExp(`id="${id}"[^>]*class="[^"]*hidden`);
    assert.match(html, re, `overlay.html 缺 #${id}，或它没带 hidden`);
  }
  // 这三个节点不该带 data-i18n：内容全由 TS 渲染，applyI18n 会把子节点抹掉
  for (const id of ['gc-mine', 'gc-opp', 'secret-cands']) {
    const tag = html.slice(html.indexOf(`id="${id}"`) - 200, html.indexOf(`id="${id}"`) + 200);
    assert.doesNotMatch(tag, new RegExp(`id="${id}"[^>]*data-i18n`), `#${id} 不该带 data-i18n`);
  }
});

test('战场部件不吃鼠标 —— 否则会吞掉屏幕中央的游戏点击', () => {
  const css = read('src/renderer/styles/overlay.css');
  const at = css.indexOf('.gc-strip');
  assert.ok(at > 0, 'overlay.css 缺 .gc-strip');
  const block = css.slice(at, at + 2600);
  assert.match(block, /pointer-events:\s*none/, '.gc-strip 必须 pointer-events: none');
});
