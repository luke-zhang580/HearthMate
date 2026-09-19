/**
 * `.seg[role=radiogroup]` 的键盘交互与选中态（docs/12 §3 U1）。
 *
 * 旧实现只绑 click 且用 roving tabindex：键盘进不去也换不了档。这里用 happy-dom
 * 跑真模块，锁住「方向键 / Home / End 会同时移焦与选中」「每项都留在 Tab 序里」
 * 「aria-labelledby 指向设置行标签」三条。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { KeyboardEvent, MouseEvent } from 'happy-dom';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';

interface SegModule {
  segItems(seg: HTMLElement): HTMLElement[];
  bindSeg(
    seg: HTMLElement | null,
    binding: {
      value?: (item: HTMLElement) => string;
      select: (value: string, item: HTMLElement) => void;
    },
  ): void;
  syncSeg(seg: HTMLElement | null, value: string, valueOf?: (item: HTMLElement) => string): void;
  labelSeg(seg: HTMLElement | null, labelSel?: string): void;
}

const loadSeg = (): Promise<SegModule> => importRenderer<SegModule>('ui/seg.js');

/** 三档分段的最小宿主，形态与 index.html 的设置行一致 */
const SEG_HTML = `
<div class="setting-row row">
  <span class="lbl">显示内容</span>
  <span class="ctl">
    <span class="seg" id="s" role="radiogroup">
      <button type="button" class="seg-item" role="radio" data-value="lean"><span>简洁</span></button>
      <button type="button" class="seg-item" role="radio" data-value="standard"><span>标准</span></button>
      <button type="button" class="seg-item" role="radio" data-value="full"><span>完整</span></button>
    </span>
  </span>
</div>`;

/** 派发一次可冒泡的 keydown；返回 false 表示被 preventDefault */
function press(target: HTMLElement, key: string): boolean {
  return target.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
  );
}

test('segItems：只取直接子项，禁用项被排除', async () => {
  await withDom(
    SEG_HTML.replace('data-value="full"', 'data-value="full" disabled'),
    async ({ byId }) => {
      const { segItems } = await loadSeg();
      const items = segItems(byId('s'));
      assert.deepEqual(
        items.map((el) => el.dataset.value),
        ['lean', 'standard'],
      );
    },
  );
});

test('bindSeg：点击内层 <span> 也能命中所属分段项', async () => {
  await withDom(SEG_HTML, async ({ byId, query }) => {
    const { bindSeg } = await loadSeg();
    const picked: string[] = [];
    bindSeg(byId('s'), { select: (v) => picked.push(v) });
    query('[data-value="standard"] span').dispatchEvent(new MouseEvent('click', { bubbles: true }));
    assert.deepEqual(picked, ['standard']);
  });
});

test('bindSeg：方向键移焦并选中，两端回环；上下与左右等价', async () => {
  await withDom(SEG_HTML, async ({ byId, document }) => {
    const { bindSeg, segItems } = await loadSeg();
    const seg = byId('s');
    const picked: string[] = [];
    bindSeg(seg, { select: (v) => picked.push(v) });
    const items = segItems(seg);

    items[0]!.focus();
    assert.equal(press(items[0]!, 'ArrowRight'), false, '方向键必须 preventDefault');
    assert.equal(document.activeElement, items[1]!, '焦点跟着走');
    press(items[1]!, 'ArrowDown');
    assert.equal(document.activeElement, items[2]!);
    press(items[2]!, 'ArrowRight');
    assert.equal(document.activeElement, items[0]!, '末项再往右回到首项');
    press(items[0]!, 'ArrowLeft');
    assert.equal(document.activeElement, items[2]!, '首项再往左回到末项');
    press(items[2]!, 'ArrowUp');
    assert.equal(document.activeElement, items[1]!);

    assert.deepEqual(picked, ['standard', 'full', 'lean', 'full', 'standard']);
  });
});

test('bindSeg：Home / End 直接定位两端', async () => {
  await withDom(SEG_HTML, async ({ byId, document }) => {
    const { bindSeg, segItems } = await loadSeg();
    const seg = byId('s');
    const picked: string[] = [];
    bindSeg(seg, { select: (v) => picked.push(v) });
    const items = segItems(seg);

    items[1]!.focus();
    press(items[1]!, 'End');
    assert.equal(document.activeElement, items[2]!);
    press(items[2]!, 'Home');
    assert.equal(document.activeElement, items[0]!);
    assert.deepEqual(picked, ['full', 'lean']);
  });
});

test('bindSeg：无关按键不拦截，重复绑定只生效一次', async () => {
  await withDom(SEG_HTML, async ({ byId }) => {
    const { bindSeg, segItems } = await loadSeg();
    const seg = byId('s');
    const picked: string[] = [];
    bindSeg(seg, { select: (v) => picked.push(v) });
    bindSeg(seg, { select: (v) => picked.push(`dup:${v}`) });
    const items = segItems(seg);

    assert.equal(press(items[0]!, 'Tab'), true, 'Tab 不能被吞掉');
    press(items[0]!, 'ArrowRight');
    assert.deepEqual(picked, ['standard'], '第二次 bindSeg 不得再挂一份处理器');
  });
});

test('syncSeg：写 aria-checked / .on，且每项都留在 Tab 序（值落在档位之外也一样）', async () => {
  await withDom(SEG_HTML, async ({ byId }) => {
    const { syncSeg, segItems } = await loadSeg();
    const seg = byId('s');

    syncSeg(seg, 'standard');
    const items = segItems(seg);
    assert.deepEqual(
      items.map((el) => el.getAttribute('aria-checked')),
      ['false', 'true', 'false'],
    );
    assert.equal(items[1]!.classList.contains('on'), true);
    assert.deepEqual(
      items.map((el) => el.tabIndex),
      [0, 0, 0],
      '全项可 Tab',
    );

    // 自定义组合：三档都不匹配，整组仍必须可达
    syncSeg(seg, '');
    assert.deepEqual(
      segItems(seg).map((el) => [el.getAttribute('aria-checked'), el.tabIndex]),
      [
        ['false', 0],
        ['false', 0],
        ['false', 0],
      ],
    );
  });
});

test('syncSeg：取值口径可替换（引导档位读 data-level）', async () => {
  await withDom(
    '<div class="step"><span class="title">档位</span>' +
      '<div class="seg" id="s" role="radiogroup">' +
      '<button class="seg-item" role="radio" data-level="normal"></button>' +
      '<button class="seg-item" role="radio" data-level="expert"></button>' +
      '</div></div>',
    async ({ byId }) => {
      const { syncSeg, segItems, labelSeg } = await loadSeg();
      const seg = byId('s');
      syncSeg(seg, 'expert', (el) => el.dataset.level ?? '');
      assert.deepEqual(
        segItems(seg).map((el) => el.getAttribute('aria-checked')),
        ['false', 'true'],
      );

      labelSeg(seg, '.title');
      const labelId = seg.getAttribute('aria-labelledby');
      assert.ok(labelId, 'aria-labelledby 必须补上');
      assert.equal(byId(labelId!).textContent, '档位');
    },
  );
});

test('labelSeg：接到设置行的 .lbl；已有 aria-labelledby 时不覆盖', async () => {
  await withDom(SEG_HTML, async ({ byId }) => {
    const { labelSeg } = await loadSeg();
    const seg = byId('s');
    labelSeg(seg);
    const id = seg.getAttribute('aria-labelledby');
    assert.equal(byId(id!).textContent, '显示内容');

    labelSeg(seg);
    assert.equal(seg.getAttribute('aria-labelledby'), id, '重复调用不得改写既有关联');
  });
});
