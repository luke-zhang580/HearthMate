/**
 * 渲染层 DOM 用例的示范之一（docs/12 §5.2 Q3）：shared/dom.ts 与 ui/toast.ts 的真行为断言。
 *
 * 与既有「渲染层测试」的区别：这里 import 的是 tsconfig.renderer.test.json 编译出的可执行产物
 * `.test-dist/renderer/js/**`（路径解析见 fixtures/dom.importRenderer），在 happy-dom 的文档里
 * 调用真函数、读真 DOM，而不是对 src/renderer/src 的源码文本做正则匹配。
 *
 * 新增同类用例照此写：withDom(html, …) 起环境，importRenderer('<产物相对路径>') 取模块。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type {
  Event as DomEvent,
  EventTarget as DomEventTarget,
  HTMLButtonElement,
  HTMLElement,
  HTMLImageElement,
  HTMLInputElement,
  HTMLSelectElement,
} from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';

const REPO = path.resolve(__dirname, '../..');

interface TileLazyLoader {
  prepare(row: HTMLElement, cardId: string): void;
  reset(): void;
}

/** `.test-dist/renderer/js/shared/dom.js` 的消费面 */
interface DomModule {
  btnLabel(el: HTMLElement): HTMLElement;
  bindImgSrcFallback(img: HTMLImageElement, urls: string[], onExhausted: () => void): void;
  preserveScrollTop(el: HTMLElement | null, rebuild: () => void): void;
  fillSelect(
    sel: HTMLSelectElement,
    options: { value: string; label: string }[],
    keep: string,
  ): void;
  makeTileLazyLoader(rootMargin?: string): TileLazyLoader;
  onAsync(
    el: DomEventTarget | null | undefined,
    type: string,
    handler: (ev: DomEvent) => Promise<void>,
  ): void;
}

/** `.test-dist/renderer/js/ui/toast.js` 的消费面 */
interface ToastModule {
  toast(
    kind: 'ok' | 'warn' | 'err' | 'info' | 'sample' | 'unknown',
    text: string,
    opts?: {
      action?: { label: string; onClick: () => void };
      sticky?: boolean;
      durationMs?: number;
    },
  ): () => void;
  setButtonLoading(btn: HTMLButtonElement, on: boolean): void;
}

const loadDom = (): Promise<DomModule> => importRenderer<DomModule>('shared/dom.js');
const loadToast = (): Promise<ToastModule> => importRenderer<ToastModule>('ui/toast.js');

/** `.test-dist/renderer/js/shared/i18n.js` 的消费面 */
interface I18nModule {
  applyI18nAttrs(root?: unknown): void;
}

/** `.test-dist/renderer/js/shared/context.js` 的消费面 */
interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

interface CardPopController {
  show(cardId: string, anchor: HTMLElement): Promise<void>;
  hide(): void;
  activeCardId(): string | null;
  isPinned(): boolean;
  bindHoverContainer(container: HTMLElement): void;
}

interface CardPopModule {
  createCardPop(config: {
    pop: HTMLElement;
    popSelector: string;
    position(anchor: HTMLElement): void;
    findAnchor(cardId: string): HTMLElement | null;
    getCardDetails(cardId: string): Promise<unknown>;
    hideWhenDetailAnchorLost: boolean;
    mouseCtrlPin: boolean;
    genPoolSearch?: boolean;
    clickToPin?: boolean;
    onHide?(): void;
  }): CardPopController;
  showTextPop(title: string, body: string, anchor?: HTMLElement | null): void;
  showKvPop(
    title: string,
    rows: readonly (readonly [string, string])[],
    anchor?: HTMLElement | null,
  ): void;
  showLegendPop(
    title: string,
    rows: readonly (readonly [string, string])[],
    anchor?: HTMLElement | null,
  ): void;
  hideTextPop(): void;
}

/* ───────────────────────── shared/i18n.ts ───────────────────────── */

test('applyI18nAttrs：四种标记各写各的属性，切语言后重跑会覆盖旧值', async () => {
  await withDom(
    '<button id="b" data-i18n-aria="a11y.langSwitch" data-i18n-tip="a11y.langSwitch"></button>' +
      '<span id="s" data-i18n="nav.status"></span>' +
      '<input id="i" data-i18n-placeholder="settings.searchPh" />',
    async ({ byId }) => {
      // 不能用 fresh：fresh 出来的 i18n 仍会 import 缓存里的 context，注入就落不到同一个模块上
      const ctx = await importRenderer<ContextModule>('shared/context.js');
      const { applyI18nAttrs } = await importRenderer<I18nModule>('shared/i18n.js');
      let dict: Record<string, string> = {
        'a11y.langSwitch': '切换语言',
        'nav.status': '状态',
        'settings.searchPh': '过滤设置项',
      };
      ctx.initSharedState(() => ({ i18n: dict }));

      applyI18nAttrs();
      const btn = byId('b');
      assert.equal(btn.getAttribute('aria-label'), '切换语言');
      assert.equal(btn.getAttribute('data-tip'), '切换语言');
      assert.equal(byId('s').textContent, '状态');
      assert.equal(byId<HTMLInputElement>('i').placeholder, '过滤设置项');

      dict = {
        'a11y.langSwitch': 'Switch language',
        'nav.status': 'Status',
        'settings.searchPh': 'Filter settings',
      };
      applyI18nAttrs();
      assert.equal(
        btn.getAttribute('aria-label'),
        'Switch language',
        '切语言后 aria-label 必须跟着变',
      );
      assert.equal(btn.getAttribute('data-tip'), 'Switch language');
      assert.equal(byId('s').textContent, 'Status');
      assert.equal(byId<HTMLInputElement>('i').placeholder, 'Filter settings');
    },
  );
});

test('applyI18nAttrs：可只作用于子树，树外节点不动', async () => {
  await withDom(
    '<div id="in"><span id="a" data-i18n="nav.status"></span></div>' +
      '<span id="b" data-i18n="nav.status">原样</span>',
    async ({ byId }) => {
      // 不能用 fresh：fresh 出来的 i18n 仍会 import 缓存里的 context，注入就落不到同一个模块上
      const ctx = await importRenderer<ContextModule>('shared/context.js');
      const { applyI18nAttrs } = await importRenderer<I18nModule>('shared/i18n.js');
      ctx.initSharedState(() => ({ i18n: { 'nav.status': '状态' } }));
      applyI18nAttrs(byId('in'));
      assert.equal(byId('a').textContent, '状态');
      assert.equal(byId('b').textContent, '原样');
    },
  );
});

/* ───────────────────────── shared/dom.ts ───────────────────────── */

test('btnLabel：有内层 <span> 取 span，没有则退回按钮本体', async () => {
  await withDom(
    '<button id="a" class="btn"><svg class="ic"></svg><span>导入</span></button>' +
      '<button id="b" class="btn">裸文案</button>',
    async ({ byId }) => {
      const { btnLabel } = await loadDom();
      const withSpan = byId('a');
      const bare = byId('b');
      assert.equal(btnLabel(withSpan).tagName, 'SPAN');
      assert.equal(btnLabel(withSpan).textContent, '导入');
      assert.equal(btnLabel(bare), bare);
    },
  );
});

test('fillSelect：重建选项并保留原值；原值已不在新选项里则不强留', async () => {
  await withDom('<select id="s"></select>', async ({ byId }) => {
    const { fillSelect } = await loadDom();
    const sel = byId<HTMLSelectElement>('s');

    fillSelect(
      sel,
      [
        { value: 'a', label: '甲' },
        { value: 'b', label: '乙' },
      ],
      '',
    );
    assert.deepEqual(
      [...sel.options].map((o) => [o.value, o.textContent]),
      [
        ['a', '甲'],
        ['b', '乙'],
      ],
    );

    sel.value = 'b';
    fillSelect(
      sel,
      [
        { value: 'a', label: '甲' },
        { value: 'b', label: '乙' },
        { value: 'c', label: '丙' },
      ],
      '',
    );
    assert.equal(sel.options.length, 3, '重建后不得留下旧选项');
    assert.equal(sel.value, 'b', 'keep 为空时按当前值保留');

    fillSelect(sel, [{ value: 'x', label: '戊' }], '');
    assert.equal(sel.value, 'x', '旧值不在新选项里时落到第一项');
  });
});

test('preserveScrollTop：重建塌缩掉的 scrollTop 会被回写', async () => {
  await withDom('<div id="list" style="height:100px;overflow:auto"></div>', async ({ byId }) => {
    const { preserveScrollTop } = await loadDom();
    const list = byId('list');
    list.innerHTML = '<p>1</p><p>2</p><p>3</p>';
    list.scrollTop = 120;

    preserveScrollTop(list, () => {
      // 真实浏览器里 innerHTML 清空会把 scrollTop 钳到 0；happy-dom 不做布局，这里显式复现
      list.innerHTML = '';
      list.scrollTop = 0;
      list.innerHTML = '<p>1</p><p>2</p><p>3</p>';
    });
    assert.equal(list.scrollTop, 120);

    // 目标为 null 时只跑重建，不抛
    let rebuilt = 0;
    preserveScrollTop(null, () => {
      rebuilt += 1;
    });
    assert.equal(rebuilt, 1);
  });
});

test('bindImgSrcFallback：按序换 src，全部失败才调 onExhausted', async () => {
  await withDom('<img id="art" />', async ({ byId, window }) => {
    const { bindImgSrcFallback } = await loadDom();
    const img = byId<HTMLImageElement>('art');
    const urls = [
      'https://cdn.example/1.png',
      'https://cdn.example/2.png',
      'https://cdn.example/3.png',
    ];
    let exhausted = 0;
    bindImgSrcFallback(img, urls, () => {
      exhausted += 1;
    });
    assert.equal(img.src, urls[0]);

    for (const next of [urls[1]!, urls[2]!]) {
      img.dispatchEvent(new window.Event('error'));
      assert.equal(img.src, next);
    }
    assert.equal(exhausted, 0);

    img.dispatchEvent(new window.Event('error'));
    assert.equal(exhausted, 1, '候选用尽才回调');
    assert.equal(img.src, urls[2], '用尽后不再改 src');
  });
});

test('bindImgSrcFallback：候选全空直接 onExhausted，不碰 src', async () => {
  await withDom('<img id="art" />', async ({ byId }) => {
    const { bindImgSrcFallback } = await loadDom();
    const img = byId<HTMLImageElement>('art');
    let exhausted = 0;
    bindImgSrcFallback(img, ['', ''], () => {
      exhausted += 1;
    });
    assert.equal(exhausted, 1);
    assert.equal(img.getAttribute('src'), null);
  });
});

test('makeTileLazyLoader：prepare 清掉同步背景并挂观察目标，reset 断开不抛', async () => {
  await withDom('<div id="row" class="card-row"></div>', async ({ byId }) => {
    const { makeTileLazyLoader } = await loadDom();
    const row = byId('row');
    row.style.backgroundImage = 'url(stale.png)';

    const loader = makeTileLazyLoader();
    loader.prepare(row, 'AT_001');
    assert.equal(row.style.backgroundImage, '', '进视口前不得留着旧背景');
    assert.equal(row.getAttribute('data-tile-src'), 'AT_001');

    loader.reset();
  });
});

test('makeTileLazyLoader（IR2-H-14）：回填过的卡图在面板整建后的新行上直接写背景，不再先清空闪一下', async () => {
  await withDom('<div id="a"></div><div id="b"></div><div id="c"></div>', async ({ byId }) => {
    const { makeTileLazyLoader } = await loadDom();
    // 可控的观察器替身：记下回调，由用例决定何时「进入视口」
    type Entry = { isIntersecting: boolean; target: unknown };
    const hook: { fire?: (entries: Entry[]) => void } = {};
    class FakeIO {
      constructor(cb: (entries: Entry[]) => void) {
        hook.fire = cb;
      }
      observe(): void {}
      unobserve(): void {}
      disconnect(): void {}
    }
    const g = globalThis as unknown as { IntersectionObserver: unknown };
    const saved = g.IntersectionObserver;
    g.IntersectionObserver = FakeIO;
    try {
      const loader = makeTileLazyLoader();
      const first = byId('a');
      loader.prepare(first, 'CS2_029');
      assert.equal(first.style.backgroundImage, '', '首次：进视口前不写背景');
      assert.ok(hook.fire, '观察器没建起来');
      hook.fire([{ isIntersecting: true, target: first }]);
      assert.ok(first.style.backgroundImage.includes('CS2_029'), '进视口后应回填');
      // 面板整建：旧节点作废、同一张牌换成新节点——已经加载过，直接写，不经空串
      loader.reset();
      const rebuilt = byId('b');
      loader.prepare(rebuilt, 'CS2_029');
      assert.ok(
        rebuilt.style.backgroundImage.includes('CS2_029'),
        `整建后的同卡新行仍先清空背景：「${rebuilt.style.backgroundImage}」`,
      );
      assert.equal(rebuilt.getAttribute('data-tile-src'), null);
      // 没加载过的牌照旧懒加载
      const fresh = byId('c');
      loader.prepare(fresh, 'CS2_033');
      assert.equal(fresh.style.backgroundImage, '');
      assert.equal(fresh.getAttribute('data-tile-src'), 'CS2_033');
    } finally {
      g.IntersectionObserver = saved;
    }
  });
});

test('onAsync：异步处理器被真事件驱动；目标为 null 时不注册也不抛', async () => {
  await withDom('<button id="go"></button>', async ({ byId }) => {
    const { onAsync } = await loadDom();
    const btn = byId<HTMLButtonElement>('go');
    const seen: string[] = [];
    onAsync(btn, 'click', async (ev) => {
      await Promise.resolve();
      seen.push(ev.type);
    });
    onAsync(null, 'click', async () => {
      seen.push('never');
    });

    btn.click();
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(seen, ['click']);
  });
});

/* ───────────────────────── ui/toast.ts ───────────────────────── */

test('toast：进 #toast-host、带状态图标与 aria-live，dismiss 后消失', async () => {
  await withDom('<div id="toast-host" aria-live="polite"></div>', async ({ byId }) => {
    const { toast } = await loadToast();
    const dismiss = toast('ok', '已保存');

    const host = byId('toast-host');
    assert.equal(host.children.length, 1);
    const el = host.firstElementChild!;
    assert.equal(el.className, 'toast ok');
    assert.equal(el.getAttribute('aria-live'), 'polite');
    assert.equal(el.querySelector('.txt')!.textContent, '已保存');
    assert.equal(el.querySelector('use')!.getAttribute('href'), '#i-ok-f');

    dismiss();
    assert.equal(host.children.length, 0);
    dismiss(); // 幂等
    assert.equal(host.children.length, 0);
  });
});

test('toast：最多叠 3 条，第 4 条挤掉最旧的一条', async () => {
  await withDom('<div id="toast-host"></div>', async ({ byId }) => {
    const { toast } = await loadToast();
    for (const text of ['一', '二', '三', '四']) toast('info', text);

    const host = byId('toast-host');
    assert.deepEqual(
      [...host.children].map((c) => c.querySelector('.txt')!.textContent),
      ['二', '三', '四'],
    );
  });
});

test('IR2-G-09：叠满时只挤可自动消失、无动作的条，常驻错误与「撤销」不被随后的「已保存」挤掉', async () => {
  await withDom('<div id="toast-host"></div>', async ({ byId }) => {
    const { toast } = await loadToast();
    const host = byId('toast-host');
    const texts = (): string[] =>
      [...host.children].map((c) => c.querySelector('.txt')!.textContent ?? '');

    // 审阅复现：toast('err','E') 之后连着三条 ok —— 修前 #toast-host 里已经没有 E
    toast('err', 'E');
    toast('ok', 'a');
    toast('ok', 'b');
    toast('ok', 'c');
    assert.ok(texts().includes('E'), `常驻错误被挤掉了：${texts().join(' / ')}`);
    assert.deepEqual(texts(), ['E', 'b', 'c'], '挤掉的应是最旧的那条 ok');

    // 带动作的条（清除战绩后的「撤销」）同样受保护
    host.replaceChildren();
    toast('ok', '已清除', { action: { label: '撤销', onClick: () => {} }, durationMs: 15000 });
    for (const text of ['一', '二', '三', '四']) toast('ok', text);
    assert.ok(texts().includes('已清除'), `「撤销」被挤掉了：${texts().join(' / ')}`);
    assert.ok(host.querySelector('.toast button.action'), '撤销按钮不在了');
    assert.equal(host.children.length, 3);

    // 全是受保护的条：允许暂时超过 3 条，但有硬上限，不会无限刷屏
    host.replaceChildren();
    for (let i = 0; i < 8; i += 1) toast('err', `E${i}`);
    assert.ok(host.children.length > 3, '全是常驻错误时不该互相挤掉到只剩 3 条');
    assert.ok(host.children.length <= 5, `受保护的条叠到了 ${host.children.length} 条`);
    assert.equal(texts().at(-1), 'E7', '最新的一条总要显示出来');
  });
});

test('toast：err 常驻并带关闭键，点关闭才收起；action 点完自动收起', async () => {
  await withDom('<div id="toast-host"></div>', async ({ byId, query }) => {
    const { toast } = await loadToast();
    toast('err', '导入失败');
    const host = byId('toast-host');
    assert.equal(host.firstElementChild!.getAttribute('aria-live'), 'assertive');
    query<HTMLButtonElement>('.toast.err button.close').click();
    assert.equal(host.children.length, 0, 'err 常驻条只能由关闭键收起');

    let acted = 0;
    toast('warn', '有冲突', {
      action: {
        label: '查看',
        onClick: () => {
          acted += 1;
        },
      },
    });
    const action = query<HTMLButtonElement>('.toast.warn button.action');
    assert.equal(action.textContent, '查看');
    action.click();
    assert.equal(acted, 1);
    assert.equal(host.children.length, 0, '动作执行后这条 toast 自行收起');
  });
});

test('setButtonLoading：切 loading 态时禁用按钮并锁宽，恢复时清干净', async () => {
  await withDom('<button id="save" class="btn primary">保存</button>', async ({ byId }) => {
    const { setButtonLoading } = await loadToast();
    const btn = byId<HTMLButtonElement>('save');

    setButtonLoading(btn, true);
    assert.ok(btn.classList.contains('is-loading'));
    assert.equal(btn.disabled, true);
    assert.notEqual(btn.style.minWidth, '', 'loading 期间必须锁住宽度');
    assert.equal(btn.textContent, '保存', 'loading 不改文案（§4.3）');

    setButtonLoading(btn, false);
    assert.equal(btn.classList.contains('is-loading'), false);
    assert.equal(btn.disabled, false);
    assert.equal(btn.style.minWidth, '');
  });
});

/* ───────────────────────── shared/cardPop.ts ───────────────────────── */

test('cardPop：文字/卡牌共用唯一宿主与 hide 生命周期，生成池按配置隐藏搜索框', async () => {
  await withDom(
    '<button id="anchor" data-card-id="A" data-card-name="甲" data-card-cost="1"></button>' +
      '<div id="card-pop" class="hidden"></div>',
    async ({ byId, document: doc }) => {
      const ctx = await importRenderer<ContextModule>('shared/context.js');
      ctx.initSharedState(() => ({
        lang: 'zh-CN',
        i18n: {
          'pop.genPool': '生成池',
          'pop.genPoolAll': '全部',
          'pop.genPoolEmpty': '无可生成卡牌',
        },
      }));
      const cardPop = await importRenderer<CardPopModule>('shared/cardPop.js');
      const pop = byId('card-pop');
      const anchor = byId('anchor');
      let positioned = 0;
      let hidden = 0;
      const controller = cardPop.createCardPop({
        pop,
        popSelector: '#card-pop',
        position: (next) => {
          assert.equal(next, anchor);
          positioned += 1;
        },
        findAnchor: () => anchor,
        getCardDetails: async () => ({
          card: { name: '甲', cost: 1 },
          parents: [],
          related: [],
          dynamic: {
            kind: 'genpool',
            poolSource: 'generated',
            cards: [{ cardId: 'B', name: '乙', cost: 2 }],
          },
        }),
        hideWhenDetailAnchorLost: true,
        mouseCtrlPin: false,
        genPoolSearch: false,
        onHide: () => {
          hidden += 1;
        },
      });

      cardPop.showTextPop('标题', '正文', anchor);
      assert.equal(doc.querySelectorAll('#card-pop').length, 1, '不得创建第二个弹层宿主');
      assert.equal(pop.querySelector('.pop-text .t')?.textContent, '标题');
      assert.equal(pop.querySelector('.pop-text .b')?.textContent, '正文');
      assert.ok(pop.classList.contains('text-mode'));

      cardPop.showKvPop('详情', [['键', '值']], anchor);
      assert.deepEqual(
        [...pop.querySelectorAll('.kv-tbl span')].map((el) => el.textContent),
        ['键', '值'],
      );
      cardPop.showLegendPop('图例', [['i-pin', '固定']], anchor);
      assert.equal(pop.querySelector('.legend-row span')?.textContent, '固定');
      assert.ok(pop.querySelector('.legend-row svg use'));

      await controller.show('A', anchor);
      assert.equal(controller.activeCardId(), 'A');
      assert.equal(pop.querySelector('.pop-text'), null, '卡牌模式必须接管同一个宿主');
      assert.ok(pop.querySelector('.pop-main .pop-art'));
      assert.ok(pop.querySelector('.pop-genpool'));
      assert.equal(pop.querySelector('.pop-gen-search'), null, '不可聚焦宿主不渲染搜索框');
      assert.equal(pop.querySelector('.pop-rel-card')?.getAttribute('data-card-id'), 'B');

      cardPop.hideTextPop();
      assert.ok(pop.classList.contains('hidden'));
      assert.equal(pop.childElementCount, 0);
      assert.equal(hidden, 1, '文字模式 hide 必须委托同一个控制器');
      assert.ok(positioned >= 4, '每次展示都应沿用控制器定位函数');
    },
  );
});

test('cardPop：相关卡使用可点击画廊，clickToPin 再点同卡收起', async () => {
  await withDom(
    '<div id="rows"><button id="anchor" data-card-id="A" data-card-name="甲" data-card-cost="1"></button></div>' +
      '<div id="card-pop" class="hidden"></div>',
    async ({ byId }) => {
      const ctx = await importRenderer<ContextModule>('shared/context.js');
      ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: { 'pop.related': '相关卡' } }));
      const cardPop = await importRenderer<CardPopModule>('shared/cardPop.js');
      const pop = byId('card-pop');
      const anchor = byId('anchor');
      const details = (cardId: string) => ({
        card: { name: cardId, cost: 1 },
        parents: [],
        related: cardId === 'A' ? [{ cardId: 'B', name: '乙', cost: 2 }] : [],
      });
      const controller = cardPop.createCardPop({
        pop,
        popSelector: '#card-pop',
        position: () => undefined,
        findAnchor: () => anchor,
        getCardDetails: async (cardId) => details(cardId),
        hideWhenDetailAnchorLost: true,
        mouseCtrlPin: false,
        clickToPin: true,
      });
      const rows = byId('rows');
      controller.hide();
      controller.bindHoverContainer(rows);

      anchor.click();
      await Promise.resolve();
      await Promise.resolve();
      assert.ok(pop.querySelector('.pop-rel-grid.gallery'));
      const related = pop.querySelector('.pop-rel-card') as unknown as HTMLElement;
      assert.equal(related.dataset.cardId, 'B');
      related.click();
      await Promise.resolve();
      await Promise.resolve();
      assert.equal(controller.activeCardId(), 'B');
      assert.equal(controller.isPinned(), true);

      controller.hide();
      anchor.click();
      await Promise.resolve();
      await Promise.resolve();
      assert.equal(controller.isPinned(), true);
      anchor.click();
      assert.ok(pop.classList.contains('hidden'), '已固定时再点同卡必须收起');
    },
  );
});

test('cardPop：键盘 Tab 到卡牌行出大图，焦点离开且未固定即收起；鼠标按下引发的 focusin 不接管（UI-17）', async () => {
  await withDom(
    '<div id="rows"><button id="a" data-card-id="A" data-card-name="甲" data-card-cost="1"></button>' +
      '<button id="b"></button></div><div id="card-pop" class="hidden"></div>',
    async ({ byId, window: win }) => {
      const ctx = await importRenderer<ContextModule>('shared/context.js');
      ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: {} }));
      const cardPop = await importRenderer<CardPopModule>('shared/cardPop.js');
      const pop = byId('card-pop');
      const anchor = byId('a');
      const asked: string[] = [];
      const controller = cardPop.createCardPop({
        pop,
        popSelector: '#card-pop',
        position: () => undefined,
        findAnchor: () => anchor,
        getCardDetails: async (cardId) => {
          asked.push(cardId);
          return { card: { name: cardId, cost: 1 }, parents: [], related: [] };
        },
        hideWhenDetailAnchorLost: true,
        mouseCtrlPin: false,
      });
      controller.hide();
      controller.bindHoverContainer(byId('rows'));

      anchor.focus();
      await Promise.resolve();
      await Promise.resolve();
      assert.equal(controller.activeCardId(), 'A', '键盘聚焦没有出大图');
      assert.equal(pop.classList.contains('hidden'), false);

      byId('b').focus();
      assert.ok(pop.classList.contains('hidden'), '焦点离开后大图没收起');

      // 鼠标按下紧跟的 focusin：不接管（悬停 / 点击固定各有自己的路）
      asked.length = 0;
      anchor.dispatchEvent(new win.PointerEvent('pointerdown', { bubbles: true }));
      anchor.focus();
      await Promise.resolve();
      assert.deepEqual(asked, [], '鼠标按下引发的 focusin 也去拉了卡牌详情');
    },
  );
});

/* ───────────────────────── appMatches/charts.ts ───────────────────────── */

/** `.test-dist/renderer/js/appMatches/charts.js` 的消费面 */
interface ChartsModule {
  renderBarSummary(
    container: HTMLElement,
    groups: Record<string, { w: number; l: number; tied: number; total: number }>,
    labelOf: (key: string) => string,
    klassOf?: (key: string) => string | undefined,
  ): void;
}

test('renderBarSummary：桶直出横条榜，按样本量降序，胜率按 w/(w+l)（U6）', async () => {
  await withDom('<div id="bars"></div>', async ({ byId }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ i18n: {} }));
    const { renderBarSummary } = await importRenderer<ChartsModule>('appMatches/charts.js');
    const host = byId('bars');

    renderBarSummary(
      host,
      {
        MAGE: { w: 3, l: 1, tied: 0, total: 4 },
        DRUID: { w: 5, l: 5, tied: 2, total: 12 },
        _: { w: 0, l: 0, tied: 1, total: 1 },
      },
      (k) => k,
      (k) => (k === '_' ? undefined : k),
    );
    const rows = [...host.querySelectorAll('.bar-row')];
    assert.deepEqual(
      rows.map((r) => r.querySelector('.bar-label')?.textContent),
      ['DRUID', 'MAGE', '_'],
      '按 total 降序',
    );
    // 平局不进分母：DRUID 12 局里 2 平，胜率仍是 5/10 = 50%
    assert.equal(
      (rows[0]!.querySelector('.bar-fill') as unknown as HTMLElement).style.width,
      '50%',
    );
    assert.equal(
      (rows[1]!.querySelector('.bar-fill') as unknown as HTMLElement).style.width,
      '75%',
    );
    // 全平：分母为 0 时按 0% 而不是 NaN
    assert.equal((rows[2]!.querySelector('.bar-fill') as unknown as HTMLElement).style.width, '0%');
    assert.equal(
      (rows[0]!.querySelector('.klass-tile') as unknown as HTMLElement).dataset.klass,
      'DRUID',
    );
    assert.equal(
      (rows[1]!.querySelector('.klass-tile') as unknown as HTMLElement).dataset.klass,
      'MAGE',
    );
    assert.equal(rows[2]!.querySelector('.klass-tile'), null, '未知/非职业桶不得补职业 tile');
  });
});

test('renderBarSummary：空分组给出「无统计」占位而不是空容器', async () => {
  await withDom('<div id="bars"><span>旧内容</span></div>', async ({ byId }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ i18n: {} }));
    const { renderBarSummary } = await importRenderer<ChartsModule>('appMatches/charts.js');
    const host = byId('bars');
    renderBarSummary(host, {}, (k) => k);
    assert.equal(host.querySelectorAll('.bar-row').length, 0);
    assert.ok(host.textContent?.trim(), '空态也要有文案');
  });
});

test('战绩战棋总览：四格使用 .metric.mini 结构', async () => {
  await withDom(
    '<select id="match-filter-mode"><option value=""></option></select>' +
      '<div id="matches-bg-stats"><div id="matches-bg-overview"></div>' +
      '<table id="matches-bg-heroes"><thead><tr><th></th></tr></thead>' +
      '<tbody id="matches-bg-heroes-body"></tbody></table></div>',
    async ({ document: doc }) => {
      const ctx = await importRenderer<ContextModule>('shared/context.js');
      ctx.initSharedState(() => ({ i18n: {} }));
      const state = await importRenderer<{
        setHost(host: Record<string, unknown>): void;
      }>('appMatches/state.js');
      state.setHost({ $: (sel: string) => doc.querySelector(sel) });
      const charts = await importRenderer<{
        renderMatchCharts(records: Record<string, unknown>[], summary?: unknown): void;
      }>('appMatches/charts.js');
      // IR2-A-01：战棋总览只读摘要（摘要未到时整卡收起）
      charts.renderMatchCharts(
        [
          {
            sourceKey: 'bg-1',
            ts: 1,
            result: 'WON',
            gameType: 'GT_BATTLEGROUNDS',
            bgPlace: 2,
            bgHeroCardId: 'TB_BaconShop_HERO_01',
            bgHeroName: '英雄',
          },
        ],
        {
          w: 0,
          l: 0,
          tied: 0,
          total: 0,
          byClass: {},
          vsClass: {},
          months: {},
          byCoin: {},
          byDuration: {},
          bg: {
            games: 1,
            placeN: 1,
            placeSum: 2,
            top4: 1,
            top1: 0,
            places: [0, 1, 0, 0, 0, 0, 0, 0],
            heroes: {
              TB_BaconShop_HERO_01: {
                name: '英雄',
                games: 1,
                placeN: 1,
                placeSum: 2,
                top4: 1,
                top1: 0,
              },
            },
          },
        },
      );
      assert.equal(doc.querySelectorAll('#matches-bg-overview > .metric.mini').length, 4);
      assert.equal(doc.querySelectorAll('#matches-bg-overview .metric > .label').length, 4);
      assert.equal(doc.querySelectorAll('#matches-bg-overview .metric > .value').length, 4);
      assert.equal(doc.querySelectorAll('#matches-bg-overview .bg-stat').length, 0);
    },
  );
});

test('回放控件：按钮保持 svg + span，动态播放文案只更新 span', async () => {
  await withDom('<table><tbody id="rows"></tbody></table>', async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      i18n: {
        'matches.replay': '回放',
        'matches.replayAll': '全部',
        'matches.replayPrev': '上一步',
        'matches.replayNext': '下一步',
        'matches.replayPlay': '自动',
        'matches.replayPause': '暂停',
        'matches.replayStep': '{n} / {total}',
      },
    }));
    const state = await importRenderer<{
      st: {
        matchesCache: Record<string, unknown>[];
        matchReplayStep: Map<string, number>;
        matchReplayPlayKey: string;
        matchReplayPlayTimer: number | null;
      };
    }>('appMatches/state.js');
    const replay = await importRenderer<{
      renderMatchTimeline(events: Record<string, unknown>[], key: string): HTMLElement;
      applyMatchReplayDom(key: string): boolean;
    }>('appMatches/replay.js');
    const events = [
      { turn: 1, side: 'me', cardId: 'A', name: '甲' },
      { turn: 2, side: 'opp', cardId: 'B', name: '乙' },
    ];
    state.st.matchesCache = [{ recordKey: 'r1', ts: 1, timeline: events }];
    state.st.matchReplayStep.set('r1', 0);
    const timeline = replay.renderMatchTimeline(events, 'r1');
    const row = doc.createElement('tr');
    row.className = 'match-detail-row';
    row.dataset.matchKey = 'r1';
    const cell = doc.createElement('td');
    cell.className = 'match-detail';
    cell.append(timeline);
    row.append(cell);
    doc.getElementById('rows')!.append(row);

    const buttons = [...timeline.querySelectorAll('button')];
    assert.ok(buttons.length >= 4);
    for (const button of buttons) {
      assert.ok(button.querySelector('svg use'), '回放按钮缺 svg 图标');
      assert.ok(button.querySelector('span'), '回放按钮缺文案 span');
    }

    state.st.matchReplayPlayKey = 'r1';
    state.st.matchReplayPlayTimer = 1;
    assert.equal(replay.applyMatchReplayDom('r1'), true);
    const play = timeline.querySelector('[data-replay="play"]')!;
    assert.equal(play.querySelector('span')!.textContent, '暂停');
    assert.ok(play.querySelector('svg use[href="#i-timer"]'), '更新文案时图标被 textContent 抹掉');
    // 自动回放是开关键（§5.5 / D1-20）：读屏要听到「已按下」
    assert.equal(play.getAttribute('aria-pressed'), 'true');
    state.st.matchReplayPlayTimer = null;
    state.st.matchReplayPlayKey = '';
    assert.equal(replay.applyMatchReplayDom('r1'), true);
    assert.equal(play.getAttribute('aria-pressed'), 'false');
    state.st.matchReplayStep.clear();
  });
});

/* ───────────────────────── shared/statusFp.ts ───────────────────────── */

/** `.test-dist/renderer/js/shared/statusFp.js` 的消费面 */
interface StatusFpModule {
  sidebarStatusHsSlice(hs: Record<string, unknown>): Record<string, unknown>;
}

test('sidebarStatusHsSlice：抖动字段被切掉，结论字段一个不少（U6）', async () => {
  const { sidebarStatusHsSlice } = await importRenderer<StatusFpModule>('shared/statusFp.js');
  const hs = {
    hsPath: 'C:/HS',
    logsDir: 'C:/HS/Logs',
    processRunning: true,
    logConfigChanged: false,
    obsConnected: true,
    storeIssues: [],
    updateAvailable: '0.9.2',
    scene: 'HUB',
    memReader: {
      attached: true,
      error: undefined,
      offsetsSuspect: false,
      scene: 12,
      rank: '传说 300',
      bgRating: 8123,
      arenaDeckFrameStats: { 'run/nonEmpty/scene10': { frames: 120 } },
    },
  };
  const slice = sidebarStatusHsSlice(hs) as Record<string, unknown>;

  // 结论字段原样保留
  for (const key of [
    'hsPath',
    'logsDir',
    'processRunning',
    'logConfigChanged',
    'obsConnected',
    'storeIssues',
    'updateAvailable',
  ]) {
    assert.deepEqual(slice[key], (hs as Record<string, unknown>)[key], `${key} 不该被切掉`);
  }
  assert.equal('scene' in slice, false, '场景只写正文，不进侧栏口径');
  // accessDenied / arenaMiss（F2-10）同样决定 `#st-mem` 的 warn；arenaMiss 只留有无（诊断串会变）
  assert.deepEqual(slice.memReader, {
    attached: true,
    error: undefined,
    offsetsSuspect: false,
    accessDenied: undefined,
    arenaMiss: false,
  });

  // 只有抖动字段变化时，切片必须一模一样（这是 U6 想省掉的那一类重建）
  const jittered = {
    ...hs,
    scene: 'GAMEPLAY',
    memReader: {
      ...hs.memReader,
      scene: 13,
      bgRating: 8140,
      arenaDeckFrameStats: { 'run/nonEmpty/scene10': { frames: 180 } },
    },
  };
  assert.equal(JSON.stringify(sidebarStatusHsSlice(jittered)), JSON.stringify(slice));

  // 结论变了就必须体现出来
  const suspect = { ...hs, memReader: { ...hs.memReader, offsetsSuspect: true } };
  assert.notEqual(JSON.stringify(sidebarStatusHsSlice(suspect)), JSON.stringify(slice));
  const detached = { ...hs, hsPath: undefined };
  assert.notEqual(JSON.stringify(sidebarStatusHsSlice(detached)), JSON.stringify(slice));
  assert.deepEqual(sidebarStatusHsSlice({ ...hs, memReader: undefined }).memReader, null);
});

test('UI-19：悬浮层图标构造与 shared/dom.svgIcon 是同一个函数，四窗口不再各抄一份', async () => {
  await withDom('<div></div>', async () => {
    const dom = await importRenderer<{ svgIcon: unknown }>('shared/dom.js');
    const ui = await importRenderer<{ icon: unknown }>('overlayConstructed/ui.js');
    const matchesUi = await importRenderer<{ icon: unknown }>('appMatches/ui.js');
    const deckLib = await importRenderer<{ mkIcon: unknown }>('appDeckLib.js');
    assert.equal(typeof dom.svgIcon, 'function');
    assert.equal(ui.icon, dom.svgIcon, 'overlayConstructed/ui 又长出了自己的图标实现');
    assert.equal(matchesUi.icon, dom.svgIcon);
    assert.equal(deckLib.mkIcon, dom.svgIcon);
  });
});

test('UI-19：Tauri 命中矩形白名单与 webview 穿透白名单是同一张表', async () => {
  await withDom('<div></div>', async () => {
    const api = await importRenderer<{ OVERLAY_RECT_SEL: string }>('tauri/api.js');
    const { OVERLAY_IGNORE_CLOSEST_SEL } = await import('../shared/overlay/geometry.js');
    assert.ok(OVERLAY_IGNORE_CLOSEST_SEL.includes('.panel'), '扫描面为空，断言不作数');
    assert.equal(api.OVERLAY_RECT_SEL, OVERLAY_IGNORE_CLOSEST_SEL);
  });
});

test('UI-19：折叠箭头直出图标——标题文字里不再先拼 ▸ / ▾ 字符', async () => {
  await withDom(
    '<div id="h" class="sep"><span class="sep-label">奥秘 ×2</span></div>',
    async ({ byId }) => {
      const ui = await importRenderer<{ chevronize(h: HTMLElement, collapsed: boolean): void }>(
        'overlayConstructed/ui.js',
      );
      const head = byId('h');
      ui.chevronize(head, true);
      assert.equal(head.querySelector('.chev use')?.getAttribute('href'), '#i-chevron-right');
      ui.chevronize(head, false);
      assert.equal(head.querySelectorAll('.chev').length, 1, '重复调用要幂等');
      assert.equal(head.querySelector('.chev use')?.getAttribute('href'), '#i-chevron-down');
      assert.equal(head.textContent, '奥秘 ×2');
    },
  );
});

/* ───────────────────────── appMatches/filters.ts ───────────────────────── */

/** `.test-dist/renderer/js/appMatches/filters.js` 的消费面 */
interface FiltersModule {
  wlOf: unknown;
  matchRecordKey: unknown;
  monthKey: unknown;
}

test('战绩口径不再双写：wlOf / matchRecordKey / monthKey 就是 shared/matches 的那三个函数', async () => {
  const filters = await importRenderer<FiltersModule>('appMatches/filters.js');
  const shared = (await importRenderer<Record<string, unknown>>(
    '../../shared/matches.js',
  )) as unknown as {
    matchWlOf: unknown;
    matchUiRecordKey: unknown;
    matchMonthKey: unknown;
  };
  // 断言同一个函数对象：值相等只说明「两份写法碰巧一致」，改一侧就会静默漂移
  assert.equal(filters.wlOf, shared.matchWlOf);
  assert.equal(filters.matchRecordKey, shared.matchUiRecordKey);
  assert.equal(filters.monthKey, shared.matchMonthKey);
});

test('图标 helper 只剩一份：两窗共用的 cardRow 从 shared/dom 取 svgIcon', async () => {
  await withDom('<div id="host"></div>', async ({ byId }) => {
    const dom = await importRenderer<{ svgIcon(name: string, cls?: string): HTMLElement }>(
      'shared/dom.js',
    );
    const cardRow = await importRenderer<Record<string, unknown>>('shared/cardRow.js');
    // 收编后 cardRow 不再自带一份实现：悬浮层侧的三个模块都改从 shared/dom 取
    assert.equal(cardRow.svgIcon, undefined, 'cardRow 里又出现了一份 svgIcon 副本');

    // 收编后行为不变：真 <svg class><use href> 结构，不是 innerHTML 拼串
    const rows = await importRenderer<{
      buildCardRow(style: unknown, opts: Record<string, unknown>): HTMLElement;
    }>('shared/cardRow.js');
    const row = rows.buildCardRow(
      { rowClass: 'row', premiumNameTitle: (n: string) => n },
      { cardId: 'CS2_029', name: '火球术', cost: 4, marks: [{ id: 'i-note', label: '备注' }] },
    );
    byId('host').append(row);
    const icon = row.querySelector('.marks svg use');
    assert.ok(icon, '卡行的 marks 槽没画出图标');
    assert.equal(icon.getAttribute('href'), '#i-note');
    assert.equal(dom.svgIcon('i-note').tagName.toLowerCase(), 'svg');
  });
});

test('C2-17：卡行拼小写稀有度类，传说宝石的右上角星标（tokens.css .gem.r-legendary::after）真的命中', async () => {
  await withDom('<div id="host"></div>', async ({ byId }) => {
    const rows = await importRenderer<{
      buildCardRow(style: unknown, opts: Record<string, unknown>): HTMLElement;
    }>('shared/cardRow.js');
    const style = { rowClass: 'row', premiumNameTitle: (n: string) => n };
    const classes: Record<string, string> = {};
    for (const rarity of ['FREE', 'COMMON', 'RARE', 'EPIC', 'LEGENDARY', 'BOGUS']) {
      const row = rows.buildCardRow(style, { cardId: 'EX1_001', name: 'x', cost: 1, rarity });
      byId('host').append(row);
      classes[rarity] = row.querySelector('.gem')!.className;
    }
    assert.match(classes.LEGENDARY!, /(^|\s)r-legendary(\s|$)/, classes.LEGENDARY);
    assert.doesNotMatch(classes.BOGUS!, /r-/, '白名单外的稀有度不拼类');
    const css = [
      'tokens.css',
      'main.css',
      'overlay.css',
      'components-main.css',
      'components-overlay.css',
    ]
      .map((f) => fs.readFileSync(path.join(REPO, 'src/renderer/styles', f), 'utf8'))
      .join('\n');
    for (const [rarity, cls] of Object.entries(classes)) {
      const m = /r-([a-z]+)/.exec(cls);
      if (!m) continue;
      assert.ok(css.includes(`.gem.r-${m[1]}`), `${rarity} 拼出的 r-${m[1]} 在 CSS 里没有规则`);
    }
    assert.match(css, /\.gem\.r-legendary::after\s*\{/, '星标规则不见了');
    assert.doesNotMatch(css, /\.r-(FREE|COMMON|RARE|EPIC|LEGENDARY)\b/, '大写别名块应已删除');
  });
});
