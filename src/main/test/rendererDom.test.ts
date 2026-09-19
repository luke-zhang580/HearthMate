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

/* ───────────────────────── appMatches/charts.ts ───────────────────────── */

/** `.test-dist/renderer/js/appMatches/charts.js` 的消费面 */
interface ChartsModule {
  renderBarSummary(
    container: HTMLElement,
    groups: Record<string, { w: number; l: number; tied: number; total: number }>,
    labelOf: (key: string) => string,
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
  assert.deepEqual(slice.memReader, { attached: true, error: undefined, offsetsSuspect: false });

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
