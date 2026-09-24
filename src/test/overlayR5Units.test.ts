/**
 * 第三波（r5）悬浮层包的模块级用例：不起悬浮层入口，直接调渲染层叶子模块 / 读样式与文案源。
 * 入口接线类的用例在 overlayR5Dom.test.ts（入口是页级单例，一个入口一个文件）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const locale = (lang: 'zh-CN' | 'en-US'): Record<string, string> =>
  JSON.parse(read(`locales/${lang}.json`)) as Record<string, string>;

/** 取样式表里某条规则的规则体（选择器须写全，按首次出现取） */
function ruleBody(css: string, head: string): string {
  const src = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const at = src.indexOf(head);
  assert.ok(at >= 0, `样式里没有 ${head}`);
  const open = src.indexOf('{', at);
  return src.slice(open + 1, src.indexOf('}', open));
}

interface UiModule {
  renderAlertLine(
    line: HTMLElement | null,
    alerts: readonly { state: string; text: string }[],
    setTipFn?: (el: unknown, text: string) => void,
  ): boolean;
}

const ALERT_LINE = `<div class="alert-line hidden" id="line">
  <svg class="ic" aria-hidden="true"></svg><span class="txt"></span><span class="more"></span>
</div>`;

test('IR-F-12：告警行正文不再按 12 个 UTF-16 单元硬截，截断交给 CSS 按宽度省略', async () => {
  await withDom(ALERT_LINE, async ({ byId }) => {
    const ui = await importRenderer<UiModule>('overlayConstructed/ui.js');
    const line = byId('line');
    const en = locale('en-US');
    const tips: string[] = [];
    // 英文五条告警里最长的几条：旧实现只剩「Log issue · …」「Local player…」
    for (const key of [
      'overlay.logIngest',
      'overlay.localUnresolved',
      'overlay.deckModelTainted',
    ]) {
      const text = en[key]!;
      assert.ok(text.length > 12, `${key} 本身不超过 12 个字符，用例不作数`);
      ui.renderAlertLine(line, [{ state: 'err', text }], (_el, tip) => tips.push(tip));
      assert.equal(line.querySelector('.txt')?.textContent, text, `${key} 被 JS 截断了`);
    }
    // 中文同理：完整一句进 .txt（放不下时由 CSS ellipsis 在行尾出省略号），完整文案仍在 tip
    const zh = locale('zh-CN')['overlay.localUnresolved']!;
    ui.renderAlertLine(line, [
      { state: 'warn', text: '追赶丢了事件' },
      { state: 'err', text: zh },
    ]);
    assert.equal(line.querySelector('.txt')?.textContent, zh);
    assert.equal(line.querySelector('.more')?.textContent, '+1');
    assert.equal(tips.at(-1), en['overlay.deckModelTainted']);
  });
  // 宽度截断的前提：行 nowrap + overflow:hidden，正文可收缩（min-width:0）且带省略号
  const css = read('src/renderer/styles/components-overlay.css');
  const lineRule = ruleBody(css, '.alert-line {');
  assert.match(lineRule, /white-space: nowrap;/);
  assert.match(lineRule, /overflow: hidden;/);
  const txt = ruleBody(css, '.alert-line .txt {');
  assert.match(txt, /text-overflow: ellipsis;/);
  assert.match(txt, /overflow: hidden;/);
  assert.match(txt, /min-width: 0;/, '.txt 缺 min-width:0：flex 子项不收缩，省略号出不来');
});

interface CardRowModule {
  buildCardRow(
    style: { rowClass: string; premiumNameTitle: (n: string, q: string) => string },
    opts: Record<string, unknown>,
  ): HTMLElement;
}
interface MarksUiModule {
  addMarks(row: HTMLElement | null, iconIds: readonly string[]): void;
}

test('IR-H2-06：标记槽超过两枚时只放 1 枚图标 +「+n」，不再溢出 32px 槽压到右侧计数胶囊', async () => {
  await withDom('<div id="host"></div>', async ({ byId, document }) => {
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    const ui = await importRenderer<MarksUiModule>('overlayConstructed/ui.js');
    const style = { rowClass: 'row', premiumNameTitle: (n: string) => n };
    const host = byId('host');
    const icons = (row: HTMLElement): string[] =>
      [...row.querySelectorAll('.marks svg use')].map((u) => u.getAttribute('href') ?? '');
    const more = (row: HTMLElement): string => row.querySelector('.marks .more')?.textContent ?? '';

    // 三枚标记（生成 + 已预备 + 增益）：14 + 2 + 14 = 30px 已占满 32px 槽，「+1」越界压到「回合 1」胶囊
    const three = rows.buildCardRow(style, {
      cost: 1,
      name: '血法师萨尔诺斯',
      right: '回合 1',
      cardId: 'EX1_012',
      marks: [
        { id: 'i-sparkle', label: '生成' },
        { id: 'i-bolt', label: '已预备' },
        { id: 'i-buff', label: '增益 ×1' },
      ],
    });
    host.append(three);
    assert.deepEqual(icons(three), ['#i-sparkle'], '溢出时只留优先级最高的一枚图标');
    assert.equal(more(three), '+2');
    assert.equal(
      three.querySelector('.marks .more')?.getAttribute('data-tip') ?? '',
      '已预备 · 增益 ×1',
      '收进「+n」的标记要在说明里列全',
    );
    // 两枚：原样两枚，不出「+n」
    const two = rows.buildCardRow(style, {
      cost: 1,
      name: '镜像',
      right: '×1',
      cardId: 'CS2_027',
      marks: [
        { id: 'i-sparkle', label: '生成' },
        { id: 'i-gift', label: '礼物' },
      ],
    });
    assert.deepEqual(icons(two), ['#i-sparkle', '#i-gift']);
    assert.equal(two.querySelector('.marks .more'), null);
    // 事后补标记（overlayConstructed/ui.addMarks）同口径
    const late = document.createElement('div') as unknown as HTMLElement;
    late.className = 'row';
    late.innerHTML = '<div class="gem">1</div><div class="name"></div><div class="cnt">×1</div>';
    ui.addMarks(late, ['i-ok-f', 'i-gift', 'i-buff']);
    assert.deepEqual(icons(late), ['#i-ok-f']);
    assert.equal(more(late), '+2');
    ui.addMarks(null, ['i-gift']);
  });
  // 槽宽仍是规范的 0–32px：「1 枚 14px + gap 2 +「+n」」在槽内（字号 .77em 的「+2」约 12px）
  const tokens = read('src/renderer/styles/tokens.css');
  assert.match(
    ruleBody(tokens, '.deck-row .marks,\n.row .marks,\n.hm-cardrow .marks {\n  display: flex;'),
    /max-width: 32px;/,
  );
});
