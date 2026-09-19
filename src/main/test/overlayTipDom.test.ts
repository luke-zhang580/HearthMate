/**
 * 悬浮层自绘 tooltip 的行为测试（happy-dom）。
 *
 * docs/12 §4.3：`overlay.html` 原先没有 `#hm-tip`，全靠原生 `title`；而锁定穿透之后
 * 窗口 `setIgnoreMouseEvents(true, { forward: true })`，Electron 只转发 mousemove——
 * hover 事件委托整条失效，计数器解释 / 奥秘触发说明 / 云端样本量一个都看不见。
 *
 * 这里锁两件事：
 *   ① 宿主节点在，且 installTips 幂等；
 *   ② showTipAtPoint 按坐标命中 data-tip / data-tip-kv 并**立即**显示（不等 350ms），
 *      未命中时顺手收起——这正是 overlayFrame 在「锁定 + 按住 Alt」时走的那条路。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../../..');

interface TipModule {
  installTips(): void;
  hideTip(): void;
  showTipAtPoint(x: number, y: number): boolean;
  setTip(el: Element | null, text: string): void;
  setTipKv(el: Element | null, rows: [string, string][], title?: string): void;
}

test('overlay.html 自带 #hm-tip 宿主，且 overlay.ts 真的装了事件委托', () => {
  const html = fs.readFileSync(path.join(ROOT, 'src/renderer/overlay.html'), 'utf8');
  assert.match(html, /id="hm-tip"[^>]*class="tip"/, 'overlay.html 缺 #hm-tip 宿主');
  const overlay = fs.readFileSync(path.join(ROOT, 'src/renderer/src/overlay.ts'), 'utf8');
  assert.match(overlay, /\binstallTips\(\);/, 'overlay.ts 没调用 installTips');
  // 锁定穿透那条路：转发的 mousemove 上读 altKey
  const frame = fs.readFileSync(path.join(ROOT, 'src/renderer/src/overlayFrame.ts'), 'utf8');
  assert.match(frame, /updateAltTip\(e\.altKey, e\.clientX, e\.clientY\)/);
  assert.match(frame, /clickThroughLocked/, 'Alt tip 必须只在锁定穿透时接管');
});

test('showTipAtPoint：按坐标立即显示，未命中收起（锁定穿透下的唯一通道）', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document, window }) => {
    const tip = await importRenderer<TipModule>('ui/tip.js', { fresh: true });
    tip.installTips();
    tip.installTips(); // 幂等：重复装不应重复绑

    const host = document.querySelector('#hm-tip') as unknown as HTMLElement;
    assert.ok(host, '文档里没有 #hm-tip');
    assert.equal(host.hidden, true, '初始应收起');

    const target = document.querySelector('#deck-body') as unknown as HTMLElement;
    tip.setTipKv(target as unknown as Element, [
      ['样本量', '1,204 局'],
      ['来源', '云端'],
    ]);

    // happy-dom 不做真实布局，elementFromPoint 需要编排命中结果
    const win = window as unknown as {
      document: { elementFromPoint: (x: number, y: number) => unknown };
    };
    let hitAt: HTMLElement | null = target;
    win.document.elementFromPoint = (): unknown => hitAt;

    assert.equal(tip.showTipAtPoint(120, 200), true, '应命中带 data-tip-kv 的节点');
    assert.equal(host.hidden, false, '命中后必须**立即**显示（按住 Alt 就是「我现在就要看」）');
    assert.ok(host.classList.contains('show'));
    assert.ok((host.textContent ?? '').includes('1,204 局'), `tip 内容不对：${host.textContent}`);

    // 同一个锚点重复调用不重建（返回 true 但内容不变）
    assert.equal(tip.showTipAtPoint(121, 201), true);
    assert.equal(host.hidden, false);

    // 移到没有说明的地方：顺手收起，不留一块浮着的面板
    hitAt = null;
    assert.equal(tip.showTipAtPoint(900, 900), false);
    assert.equal(host.hidden, true);
    assert.ok(!host.classList.contains('show'));
  });
});
