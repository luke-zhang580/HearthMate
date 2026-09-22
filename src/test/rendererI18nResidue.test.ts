/**
 * i18n 残留（改进计划 UI-16）：悬浮层英文写死的 aria-label、全角冒号拼接、`⚔` 字符当图标、
 * 复数未处理、英文副标题超预算。全部在 happy-dom 里跑真模块断言真输出。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const load = (lang: string): Record<string, string> =>
  JSON.parse(fs.readFileSync(path.join(ROOT, `locales/${lang}.json`), 'utf8')) as Record<
    string,
    string
  >;
const ZH = load('zh-CN');
const EN = load('en-US');

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface I18nModule {
  applyI18nAttrs(root?: unknown): void;
  fmtPlural(key: string, n: number, vars?: Record<string, string | number>): string;
}

test('fmtPlural：英文 n=1 取 .one、其余取基键；中文只有 other 一档', async () => {
  await withDom('<div></div>', async () => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const { fmtPlural } = await importRenderer<I18nModule>('shared/i18n.js');
    let st = { lang: 'en-US', i18n: EN };
    ctx.initSharedState(() => st);
    assert.equal(fmtPlural('deck.cards', 1), '1 card');
    assert.equal(fmtPlural('deck.cards', 2), '2 cards');
    assert.equal(fmtPlural('deck.cards', 0), '0 cards');
    assert.equal(fmtPlural('overlay.oppHandAged', 1), 'Held 1 turn');
    assert.equal(fmtPlural('status.hero.warn', 1), '1 item needs attention');
    st = { lang: 'zh-CN', i18n: ZH };
    assert.equal(fmtPlural('deck.cards', 1), ZH['deck.cards']!.replace('{n}', '1'));
    // 缺 .one 变体时退回基键，不显示键名
    st = { lang: 'en-US', i18n: { ...EN, 'deck.cards.one': undefined } as never };
    assert.equal(fmtPlural('deck.cards', 1), '1 cards');
  });
});

test('每个 .one 变体都有基键，且两种语言成对（复数变体不是孤儿键）', () => {
  const ones = Object.keys(EN).filter((k) => k.endsWith('.one'));
  assert.ok(ones.length >= 6, `只扫到 ${ones.length} 个 .one 变体，扫描不作数`);
  for (const k of ones) {
    const base = k.slice(0, -'.one'.length);
    assert.ok(base in EN && base in ZH, `${k} 没有基键 ${base}`);
    assert.ok(k in ZH, `zh-CN 缺 ${k}`);
  }
});

test('悬浮层：工具条按钮与三枚拖柄的 aria-label 全部来自 locale，切语言跟着变', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const { applyI18nAttrs } = await importRenderer<I18nModule>('shared/i18n.js');
    let st = { lang: 'zh-CN', i18n: ZH };
    ctx.initSharedState(() => st);
    const labelled = [...doc.querySelectorAll('[data-i18n-aria]')] as unknown as HTMLElement[];
    assert.ok(labelled.length >= 16, `只扫到 ${labelled.length} 个 data-i18n-aria，扫描不作数`);
    // HTML 里不再有写死的 aria-label（运行期由 TS 写的除外，那不在 HTML 源里）
    assert.equal(
      doc.querySelectorAll('[aria-label]').length,
      0,
      'overlay.html 仍有写死的 aria-label',
    );

    applyI18nAttrs(doc);
    const zhLabels = labelled.map((el) => el.getAttribute('aria-label'));
    for (const [i, el] of labelled.entries()) {
      const key = el.dataset.i18nAria!;
      assert.ok(key in ZH && key in EN, `${key} 不在 locale 里`);
      assert.equal(zhLabels[i], ZH[key]);
    }
    st = { lang: 'en-US', i18n: EN };
    applyI18nAttrs(doc);
    const enLabels = labelled.map((el) => el.getAttribute('aria-label'));
    assert.notDeepEqual(enLabels, zhLabels, '切到英文后读屏名没变');
    assert.equal(
      doc.getElementById('deck-tool-lock')!.getAttribute('aria-label'),
      EN['tools.lock'],
    );
  });
});

test('副标题 chip：图标走 <svg><use>，不再拿 ⚔ 之类字符当图标；locale 里也不留字符图标', async () => {
  await withDom('<div id="sub"></div>', async ({ byId }) => {
    const ui = await importRenderer<{
      renderSubChips(
        host: HTMLElement,
        chips: { text: string; prio: number; icon?: string }[],
      ): void;
    }>('overlayConstructed/ui.js');
    const host = byId('sub');
    ui.renderSubChips(host, [
      { text: '法师', prio: 1 },
      { text: '3W-2L', prio: 3, icon: 'i-sword' },
    ]);
    const chips = [...host.querySelectorAll('.sub-chip')] as unknown as HTMLElement[];
    assert.equal(chips.length, 2);
    assert.equal(chips[1]!.querySelector('use')?.getAttribute('href'), '#i-sword');
    assert.equal(chips[1]!.textContent, '3W-2L');
  });
  for (const [lang, dict] of [
    ['zh-CN', ZH],
    ['en-US', EN],
  ] as const) {
    const bad = Object.entries(dict).filter(([, v]) => /[⚔⚡★☆✓✔✎✋]/u.test(v));
    assert.deepEqual(bad, [], `${lang} 里还有字符图标`);
  }
  // 英文短版：chip 里的历史交手战绩不超过 8 个字符（「vs you 3W-2L」在 280px 面板放不下）
  assert.ok(EN['overlay.rematchShort']!.replace('{w}', '9').replace('{l}', '9').length <= 8);
});

test('战绩明细：「标签：值」走 locale 模板，英文是半角冒号 + 空格', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const st = { lang: 'en-US', i18n: EN, settings: {} };
    ctx.initSharedState(() => st);
    const state = await importRenderer<{ setHost(h: Record<string, unknown>): void }>(
      'appMatches/state.js',
    );
    state.setHost({ $: (sel: string) => doc.querySelector(sel) });
    const detail = await importRenderer<{ renderMatchDetailRow(m: unknown): HTMLElement }>(
      'appMatches/detail.js',
    );
    const row = detail.renderMatchDetailRow({
      ts: 1,
      result: 'WON',
      gameType: 'GT_RANKED',
      formatType: 'FT_STANDARD',
      coinPlay: 'coin',
      myClass: 'MAGE',
      oppClass: 'HUNTER',
      turns: 5,
    });
    const lines = [...row.querySelectorAll('.match-format-line')].map((el) => el.textContent);
    assert.equal(lines.length, 2);
    assert.equal(lines[0], `${EN['matches.format']}: ${EN['ft.FT_STANDARD']}`);
    assert.equal(lines[1], `${EN['matches.coinPlay']}: ${EN['matches.filter.coin']}`);
    assert.ok(!lines.some((l) => l?.includes('：')), '英文界面出现了全角冒号');
  });
});
