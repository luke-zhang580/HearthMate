/**
 * r8-ui（第六波）主窗样式的层叠断言与纯文案口径：按宿主真实加载的三张样式表做层叠（fixtures/cssCascade），
 * 在 index.html 真 body（设置行由真生成器铺出）上求「谁赢了 / 解析成什么字面值」。尺寸与像素位置交给
 * scripts/cascade-smoke 与 D2 截图，这里只锁层叠结论，每条都能在修复回退时变红。
 *
 * 覆盖：NEW-ui-css-01（依赖未开启行的「更多说明 ⓘ」可悬停）、NEW-ui-css-04（主窗未知牌「?」对比度）、
 * NEW-ui-css-02（英文时间列放不下笔记标记）、NEW-ui-css-03（出厂 1000 宽英文选牌截名）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import {
  hostSheets,
  inheritedValue,
  loadRules,
  usedValue,
  winning,
  type CascadeEnv,
} from './fixtures/cssCascade';
import {
  contrast,
  deriveSimple,
  parseColor,
  presetBgColor,
  PRESET_IDS,
  skinToCssVars,
  SKIN_SETTING_DEFAULTS,
} from '../shared/skin.js';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 1000, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface RowsModule {
  fillAllSettingRows(root?: unknown): void;
}

async function fillRows(): Promise<void> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: {}, settings: {} }));
  const rows = await importRenderer<RowsModule>('settingsRows.js');
  rows.fillAllSettingRows();
}

const rowOf = (doc: { getElementById(id: string): unknown }, id: string): Element => {
  const ctl = doc.getElementById(id) as Element | null;
  assert.ok(ctl, `index.html 里没有 #${id}，扫描不作数`);
  const row = ctl.closest('.setting-row');
  assert.ok(row, `#${id} 不在设置行里`);
  return row;
};

test('NEW-ui-css-01：依赖未开启的行整行停用，但行里的「更多说明 ⓘ」恢复指针事件（悬停 / 点开拿得到启用前须知）', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), async ({ document }) => {
    await fillRows();
    const env: CascadeEnv = { rules, containerWidth: 1084 };
    // 四行依赖行都带 ⓘ：OBS 地址（wss 反代说明）、OBS 允许远程、Twitch OAuth（令牌到哪取）、独立面板窗
    for (const id of [
      'set-obs-url',
      'set-obs-allow-remote',
      'set-twitch-oauth',
      'set-extra-windows',
    ]) {
      const row = rowOf(document, id);
      assert.match(row.className, /\bdep\b/, `${id} 前提：是依赖行`);
      row.classList.add('off');
      assert.equal(
        inheritedValue(row, 'pointer-events', env),
        'none',
        `${id} 前提：依赖未开启的行整行停用`,
      );
      const more = row.querySelector('.hnt-more');
      assert.ok(more, `${id} 缺「更多说明 ⓘ」，扫描不作数`);
      // 修前：ⓘ 自己没有声明，继承整行的 none——悬停无 tip、点不开（与 E-04「开关前读得清」相悖）
      assert.equal(
        inheritedValue(more, 'pointer-events', env),
        'auto',
        `${id} 的 ⓘ 被整行 pointer-events:none 一起封死`,
      );
      // 行里的真控件仍停用（ⓘ 的例外不外溢到输入框 / 开关）
      const control = row.querySelector(`[id="${id}"]`)!;
      assert.equal(inheritedValue(control, 'pointer-events', env), 'none', `${id} 控件被一并放开`);
    }
  });
});

interface CardRowModule {
  buildUnknownRow(rowClass: string, count: number): HTMLElement;
}

test('NEW-ui-css-04：主窗未知牌「?」宝石用正文色——深色各预设下对深灰渐变两端 ≥4.5（修前二级字压上端 4.45）', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), async ({ document }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: {}, settings: {} }));
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    // 主窗卡组页的未知牌行（appDeck.ts：buildUnknownRow('deck-row', …)）——锁真实行结构上的层叠胜者
    const host = document.createElement('div');
    host.className = 'deck-list';
    document.body.append(host);
    host.append(rows.buildUnknownRow('deck-row', 2));
    const gem = host.querySelector('.deck-row.unknown > .gem.r-unknown');
    assert.ok(gem, '主窗未知牌行没有 .gem.r-unknown，结构变了');
    const env: CascadeEnv = { rules, containerWidth: 1084 };
    const won = winning(gem, 'color', env);
    assert.equal(
      won?.value,
      'var(--hm-text)',
      `主窗「?」字色仍是 ${won?.value}（${won?.rule.selector}）`,
    );
  });
  const tokens = read('src/renderer/styles/tokens.css');
  const stops = [
    .../--hm-gem-unknown: linear-gradient\(180deg, (#[0-9a-f]{6}), (#[0-9a-f]{6})\)/i
      .exec(tokens)!
      .slice(1),
  ].map((c) => parseColor(c)!);
  assert.equal(stops.length, 2, '取不到 --hm-gem-unknown 的两端色标');
  // 皮肤不改宝石底：深色基底的每个预设，正文色对两端色标都要 ≥4.5（浅色基底另有白字规则，lightTileRowStates 锁）
  let checked = 0;
  for (const preset of PRESET_IDS) {
    const skin = deriveSimple({
      ...SKIN_SETTING_DEFAULTS,
      skinPreset: preset,
      skinBase: 'dark',
      skinBgColor: presetBgColor(preset, 'dark'),
    });
    if (skin.base !== 'dark') continue;
    const fg = parseColor(skinToCssVars(skin, 'main', {})['--hm-text']);
    assert.ok(fg, `${preset}：取不到 --hm-text`);
    for (const stop of stops) {
      checked += 1;
      const ratio = contrast(fg, stop);
      assert.ok(
        ratio >= 4.5,
        `${preset}：「?」压 ${JSON.stringify(stop)} 只有 ${ratio.toFixed(2)}:1`,
      );
    }
  }
  assert.ok(checked >= 10, `只核算了 ${checked} 组，扫描不作数`);
  // 反证：旧口径（tokens.css 深色二级字）合成到上端色标确实不到 4.5——算术锁不是空转
  const text2 = /--hm-text-2: (rgba\([^)]+\))/.exec(tokens)?.[1];
  const t2 = parseColor(text2);
  assert.ok(t2 && t2.a < 1, `tokens.css 深色二级字不再是半透明：${text2}`);
  assert.ok(contrast(t2, stops[0]!) < 4.5, '反证不成立：二级字压上端已 ≥4.5');
});

test('NEW-ui-css-02：英文时间列放宽到 144px（中文维持 132px）；时间格内时间可收缩出省略号、笔记标记不收缩', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), ({ document }) => {
    // 与 appMatches.buildMatchRow 同构的时间格（结构本身由 rendererMatches 的整表用例锁）
    const body = document.getElementById('matches-body')!;
    body.innerHTML =
      '<tr class="match-row"><td><span class="match-time-cell"><span class="match-time">12/23, 09:05 PM</span>' +
      '<span class="match-note-mark"><svg class="ic sm"></svg></span></span></td>' +
      '<td>x</td>'.repeat(6) +
      '</tr>';
    const env: CascadeEnv = { rules, containerWidth: 794 };
    const ths = [...document.querySelectorAll('#matches-table thead th')];
    assert.equal(ths.length, 7);
    const widths = (): string[] => ths.map((th) => usedValue(th, 'width', env) ?? 'auto');
    // 中文「12/23 21:05」约 75px + 标记 18px，132px 列（内容 112px）放得下：定宽与 E-24 相同
    document.documentElement.setAttribute('lang', 'zh-CN');
    assert.deepEqual(widths(), ['132px', '156px', 'auto', 'auto', '96px', '56px', '72px']);
    // 英文 12 小时制 10–12 月「12/23, 09:05 PM」约 95px（Segoe UI；DejaVu 约 106px）+ 标记 18px：
    // 修前 132px 列内容 112px 放不下（D2 实测 scrollWidth 135 > clientWidth 132），标记被省略号吞掉
    document.documentElement.setAttribute('lang', 'en-US');
    assert.deepEqual(widths(), ['144px', '156px', 'auto', 'auto', '96px', '56px', '72px']);
    const cell = body.querySelector('.match-time-cell')!;
    assert.equal(usedValue(cell, 'display', env), 'flex', '时间格不是弹性容器，标记仍在省略流里');
    assert.equal(usedValue(cell, 'min-width', env), '0');
    const time = body.querySelector('.match-time')!;
    assert.equal(usedValue(time, 'min-width', env), '0', '时间文字不能收缩');
    assert.equal(usedValue(time, 'overflow-x', env), 'hidden');
    assert.equal(usedValue(time, 'text-overflow', env), 'ellipsis');
    assert.equal(inheritedValue(time, 'white-space', env), 'nowrap', '时间文字会折行');
    const mark = body.querySelector('.match-note-mark')!;
    assert.equal(usedValue(mark, 'flex', env), 'none', '笔记标记会被压缩 / 挤掉');
    // 标记占宽 = 4 + 14：144px 列内容 124px ≥ 95 + 18（Segoe）/ 106 + 18（DejaVu）
    assert.equal(usedValue(mark, 'margin-left', env), '4px');
  });
});

test('NEW-ui-css-03：内容区 ≤949（出厂 1000 宽）选牌行胜率格只留形状、让宽给卡名；1280 宽与参考榜不变', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), ({ document }) => {
    const list = document.getElementById('arena-list')!;
    const row = (id: string): string =>
      `<div class="deck-row hm-cardrow" id="${id}"><div class="shade"></div><div class="gem">4</div>` +
      '<div class="name"><span>Frostbitten Freebooter</span></div><div class="cnt">48.0</div>' +
      '<div class="pct wr-high shape good">55%</div></div>';
    list.innerHTML =
      `<div class="deck-list arena-picks">${row('pick')}</div>` +
      `<div class="deck-list arena-picks arena-ref-list">${row('ref')}</div>`;
    const pct = (id: string): Element => document.querySelector(`#${id} .pct`)!;
    const at = (w: number): CascadeEnv => ({ rules, containerWidth: w });
    // 出厂 1000 宽（≈794）：胜率格 12px、数字字号 0（形状由 .shape::after 画：主窗是 8px 宽的 CSS 图形，UI10）
    for (const w of [794, 614]) {
      assert.equal(usedValue(pct('pick'), 'width', at(w)), '12px', `@${w}：选牌胜率格没收窄`);
      assert.equal(usedValue(pct('pick'), 'font-size', at(w)), '0', `@${w}：百分比数字仍占宽`);
      assert.equal(usedValue(pct('pick'), 'margin', at(w)), '0 2px');
      // 字号 0 的数字仍是零宽弹性项：间距不归零时 8px 形状会被挤出 12px 格（内距 2 + 2）
      assert.equal(usedValue(pct('pick'), 'gap', at(w)), '0');
      // 评分照旧可见：收的只是胜率数字。happy-dom 的 `:empty` 把只有文本子节点的元素也判为空（真浏览器不会），
      // `.deck-row .cnt:empty { display: none }` 在这里会误中；所以只核「没有别的规则按容器宽度把评分收起」
      const cntWin = winning(document.querySelector('#pick .cnt')!, 'display', at(w));
      assert.ok(
        !cntWin || cntWin.value !== 'none' || /:empty\b/.test(cntWin.rule.selector),
        `@${w}：评分被 ${cntWin?.rule.selector ?? '?'} 收起`,
      );
      // 参考榜没有评分列，胜率是唯一的数字：不收
      assert.equal(usedValue(pct('ref'), 'width', at(w)), '40px', `@${w}：参考榜胜率格被误收`);
      // 夹具的 <html> 没有 lang：--hm-fs-min-zh 取 :root 缺省 0px，即原 11px（UI10 只在中文主窗兜底）
      assert.equal(usedValue(pct('ref'), 'font-size', at(w)), 'max(11px, 0px)');
    }
    // 1280 宽（≈1084）与 ≥1100：E-32 口径不变
    for (const w of [1084, 1500]) {
      assert.equal(usedValue(pct('pick'), 'width', at(w)), '40px', `@${w}：1280 口径被改了`);
      assert.equal(usedValue(pct('pick'), 'font-size', at(w)), 'max(11px, 0px)');
    }
    // UI10 方案 2：中文主窗把 <12px 的字号兜底到 12px；收窄档的字号 0（只留形状）不受兜底影响
    document.documentElement.setAttribute('lang', 'zh-CN');
    assert.equal(usedValue(pct('ref'), 'font-size', at(1500)), 'max(11px, 12px)');
    assert.equal(
      usedValue(pct('pick'), 'font-size', at(794)),
      '0',
      '中文下收窄档的百分比数字又占宽了',
    );
  });
});
