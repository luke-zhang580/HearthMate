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
