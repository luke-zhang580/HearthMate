/**
 * 组卡器「载入卡组码」的行为测试（docs/12 §3 U7）。
 *
 * 用 index.html 的真 body 片段起环境、import 真模块，断言草稿栏、职业 / 格式下拉与提示
 * 三处的实际结果。decodeDeck 由假 api 提供（解码本身在 deckstring.test.ts 里锁住），
 * 这里锁的是渲染层这一侧：卡库缺明细时的降级、备选卡的告知、失败不清空草稿。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { Event, MouseEvent } from 'happy-dom';
import type { HTMLElement, HTMLInputElement, HTMLSelectElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

interface DecodeResult {
  ok: boolean;
  format?: number;
  heroes?: number[];
  heroClass?: string;
  cards?: {
    dbfId: number;
    count: number;
    cardId: string;
    name: string;
    cost: number;
    rarity?: string;
    cardClass?: string;
  }[];
  sideboards?: { card: number; owner: number; count: number }[];
  error?: string | null;
}

interface BuilderModule {
  initAppBuilder(host: { $(sel: string): unknown; api: unknown; scheduleRender(): void }): void;
  bindBuilderEvents(): void;
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

/** 组卡器用到的文案键；值直接用键名，断言只看结构不看措辞 */
const I18N = new Proxy({} as Record<string, string>, {
  get: (_t, key: string) => key,
  has: () => true,
});

interface Harness {
  decode: DecodeResult;
  decodeCalls: string[];
  searchCalls: number;
}

type Doc = DomContext['document'];

async function setupBuilder(doc: Doc, harness: Harness, lang = 'zh-CN'): Promise<void> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    i18n: I18N,
    lang,
    game: { myClass: '' },
    hs: {},
    settings: {},
  }));
  const builder = await importRenderer<BuilderModule>('appBuilder.js');
  builder.initAppBuilder({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      decodeDeck: (text: string) => {
        harness.decodeCalls.push(text);
        return Promise.resolve(harness.decode);
      },
      searchCards: () => {
        harness.searchCalls += 1;
        return Promise.resolve({ cards: [], truncated: false });
      },
    },
    scheduleRender: () => {},
  });
  builder.bindBuilderEvents();
}

const CARDS = [
  { dbfId: 2, count: 2, cardId: 'EX1_002', name: '雪崩', cost: 3 },
  { dbfId: 1, count: 1, cardId: 'EX1_001', name: '寒冰箭', cost: 1, rarity: 'COMMON' },
];

function draftNames(doc: Doc): string[] {
  return [...doc.querySelectorAll('#builder-list .card-row .name')].map(
    (el) => (el as HTMLElement).textContent ?? '',
  );
}

function msgOf(doc: Doc): HTMLElement {
  return doc.getElementById('builder-msg') as HTMLElement;
}

function valueOf(doc: Doc, id: string): string {
  return (doc.getElementById(id) as unknown as HTMLInputElement | HTMLSelectElement).value;
}

function clickLoad(doc: Doc, code: string): void {
  (doc.getElementById('builder-load-code') as unknown as HTMLInputElement).value = code;
  doc.getElementById('btn-builder-load')!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
}

/** 事件处理器是 async 的；让出两轮微任务足够 decodeDeck 的 Promise 链跑完 */
const settle = async (): Promise<void> => {
  await Promise.resolve();
  await Promise.resolve();
  await Promise.resolve();
};

test('载入卡组码：草稿按费用排序，职业与格式跟着卡组码走', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const harness: Harness = {
      decode: { ok: true, format: 1, heroClass: 'MAGE', heroes: [637], cards: CARDS },
      decodeCalls: [],
      searchCalls: 0,
    };
    await setupBuilder(doc, harness);

    clickLoad(doc, '  AAECAf0E  ');
    await settle();

    assert.deepEqual(harness.decodeCalls, ['AAECAf0E'], '入参先 trim 再送主进程');
    assert.deepEqual(draftNames(doc), ['寒冰箭 ×1', '雪崩 ×2'], '按费用升序');
    assert.equal(valueOf(doc, 'builder-hero'), 'MAGE');
    assert.equal(valueOf(doc, 'builder-format'), '1');
    assert.match(msgOf(doc).textContent ?? '', /builder\.loaded/);
    assert.equal(valueOf(doc, 'builder-load-code'), '', '载入成功后清空输入框');
    // 载入会让旧卡组码作废，否则复制按钮会把上一份码给出去
    assert.equal(valueOf(doc, 'builder-code'), '');
  });
});

/**
 * IR2-A-12：同费卡的顺序与卡组页 / 悬浮层（Rust VM 按 `hm_core::collate::compare_card_name` 排）一致——
 * ICU zh-Hans-CN 整理序：汉字按拼音、汉字先于拉丁字母，且不随界面语言变（Rust 侧恒用这一口径）。
 * 期望顺序取自 Rust `collate::tests` 同一组卡名的断言（拔线机 < 爆裂飓风 < 催眠机器人；亡灵随从 <
 * Stonehill Defender）。旧实现是无参 `localeCompare`：随 WebView2 的默认区域（Windows 显示语言）漂。
 */
test('IR2-A-12：载入卡组码后同费卡按 Rust 卡名整理序排（拼音、汉字先于拉丁字母），中英界面同一顺序', async () => {
  const sameCost = [
    { dbfId: 5, count: 1, cardId: 'X_005', name: 'Stonehill Defender', cost: 3 },
    { dbfId: 1, count: 1, cardId: 'X_001', name: '催眠机器人', cost: 3 },
    { dbfId: 2, count: 1, cardId: 'X_002', name: '爆裂飓风', cost: 3 },
    { dbfId: 3, count: 1, cardId: 'X_003', name: '亡灵随从', cost: 3 },
    { dbfId: 4, count: 1, cardId: 'X_004', name: '拔线机', cost: 3 },
  ];
  for (const lang of ['zh-CN', 'en-US']) {
    await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
      const harness: Harness = {
        decode: { ok: true, format: 2, heroClass: 'MAGE', heroes: [637], cards: sameCost },
        decodeCalls: [],
        searchCalls: 0,
      };
      await setupBuilder(doc, harness, lang);
      clickLoad(doc, 'AAECAf0E');
      await settle();
      assert.deepEqual(
        draftNames(doc),
        ['拔线机 ×1', '爆裂飓风 ×1', '催眠机器人 ×1', '亡灵随从 ×1', 'Stonehill Defender ×1'],
        `${lang}：草稿同费卡顺序应与 Rust 卡组 VM 行一致`,
      );
    });
  }
});

test('载入卡组码：卡库没明细时按 dbfId 降级建行，而不是整个拒绝', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const harness: Harness = {
      decode: {
        ok: true,
        format: 2,
        cards: [{ dbfId: 12345, count: 2, cardId: '', name: '', cost: 0 }],
      },
      decodeCalls: [],
      searchCalls: 0,
    };
    await setupBuilder(doc, harness);
    clickLoad(doc, 'AAEC');
    await settle();
    // NEW-core-data-04：回退名与 Rust 卡组 VM（tracker/deck.rs `deck_vm` 的 `#{dbfId}`）同口径；
    // 旧断言锁的是组卡器自己的裸数字写法，两边排序键 / 显示不一致
    assert.deepEqual(draftNames(doc), ['#12345 ×2']);
  });
});

test('载入卡组码：带备选卡时按 warn 告知未载入，不静默丢弃', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const harness: Harness = {
      decode: {
        ok: true,
        format: 2,
        cards: CARDS,
        sideboards: [{ card: 9, owner: 1, count: 1 }],
      },
      decodeCalls: [],
      searchCalls: 0,
    };
    await setupBuilder(doc, harness);
    clickLoad(doc, 'AAEC');
    await settle();
    assert.match(msgOf(doc).textContent ?? '', /builder\.loadedWithSideboard/);
    assert.ok(msgOf(doc).className.includes('warn'));
  });
});

test('载入卡组码：空输入与解码失败都给错误提示，且不动既有草稿', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const harness: Harness = {
      decode: { ok: true, format: 2, cards: CARDS },
      decodeCalls: [],
      searchCalls: 0,
    };
    await setupBuilder(doc, harness);
    clickLoad(doc, 'AAEC');
    await settle();
    assert.equal(draftNames(doc).length, 2);

    clickLoad(doc, '   ');
    await settle();
    assert.match(msgOf(doc).textContent ?? '', /builder\.loadEmpty/);
    assert.deepEqual(harness.decodeCalls, ['AAEC'], '空输入不发 IPC');
    assert.equal(draftNames(doc).length, 2, '既有草稿不得被清掉');

    harness.decode = { ok: false, error: 'deckstring: invalid base64' };
    clickLoad(doc, '!!!!');
    await settle();
    assert.match(msgOf(doc).textContent ?? '', /builder\.loadFail/);
    assert.equal(draftNames(doc).length, 2);
  });
});

/* ───────────────────────── 搜索提示与加载态（UI-11） ───────────────────────── */

type SearchHit = {
  dbfId: number;
  cardId: string;
  name: string;
  cost: number;
  cardClass?: string;
  rarity?: string;
};
type SearchReply = { cards: SearchHit[]; truncated: boolean };
const hits = (cards: SearchHit[], truncated = false): SearchReply => ({ cards, truncated });

test('组卡器搜索：在途出骨架 + aria-busy；新回包先清掉上一次的「无结果 / 已截断」；乱序旧回包作废', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      i18n: I18N,
      lang: 'zh-CN',
      game: { myClass: '' },
      hs: {},
      settings: {},
    }));
    const builder = await importRenderer<BuilderModule & { BUILDER_SEARCH_LIMIT?: number }>(
      'appBuilder.js',
      { fresh: true },
    );
    assert.equal(builder.BUILDER_SEARCH_LIMIT, undefined, '渲染层不该再保存一份搜索上限');
    const pending: ((reply: SearchReply) => void)[] = [];
    builder.initAppBuilder({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        searchCards: () => new Promise<SearchReply>((r) => pending.push(r)),
        decodeDeck: () => Promise.resolve({ ok: false }),
      },
      scheduleRender: () => {},
    });
    builder.bindBuilderEvents();
    const results = doc.getElementById('builder-results') as HTMLElement;
    const search = doc.getElementById('builder-search') as unknown as HTMLInputElement;
    const fire = (q: string): void => {
      search.value = q;
      // change 路径不走 200 ms 防抖
      doc.getElementById('builder-type')!.dispatchEvent(new Event('change'));
    };

    /* ① 第一次搜索：在途骨架；回包为空 → 「无结果」 */
    fire('火球');
    assert.equal(results.getAttribute('aria-busy'), 'true');
    assert.equal(results.querySelectorAll('.skel-row').length, 3, '在途应有骨架行');
    pending.shift()!(hits([]));
    await settle();
    assert.equal(results.hasAttribute('aria-busy'), false);
    assert.equal(msgOf(doc).textContent, 'builder.searchEmpty');

    /* ② 第二次搜索回包有结果：过时的「无结果」必须清掉 */
    fire('寒冰');
    pending.shift()!(hits([{ dbfId: 1, cardId: 'CS2_024', name: '寒冰箭', cost: 2 }]));
    await settle();
    assert.equal(msgOf(doc).textContent, '', '上一轮的「无结果」残留了');
    assert.equal(results.querySelectorAll('.card-row').length, 1);

    /* ③ 主进程标了 truncated → 截断提示；再搜一次没截断 → 截断提示清掉 */
    const many = Array.from({ length: 80 }, (_, i) => ({
      dbfId: i + 1,
      cardId: `C${i}`,
      name: `卡${i}`,
      cost: 1,
    }));
    fire('随从');
    pending.shift()!(hits(many.slice(0, 3), true));
    await settle();
    assert.equal(msgOf(doc).textContent, 'builder.searchTruncated', '只认 truncated，不按条数猜');
    fire('随从甲');
    pending.shift()!(hits([{ dbfId: 9, cardId: 'X', name: '甲', cost: 1 }]));
    await settle();
    assert.equal(msgOf(doc).textContent, '', '过时的「已截断」残留了');
    // 条数正好 80 但主进程说没截断 → 不提示（以前按条数猜会误报）
    fire('随从乙');
    pending.shift()!(hits(many));
    await settle();
    assert.equal(msgOf(doc).textContent, '', '没截断却提示了「已截断」');

    /* ④ 乱序：先发的 A 后回包，不得覆盖 B 的结果与提示 */
    fire('甲甲');
    fire('乙乙');
    const [ra, rb] = [pending.shift()!, pending.shift()!];
    rb(hits([{ dbfId: 2, cardId: 'B', name: '乙', cost: 1 }]));
    await settle();
    ra(hits([]));
    await settle();
    assert.equal(results.querySelectorAll('.card-row').length, 1);
    assert.equal(msgOf(doc).textContent, '', '乱序旧回包写进了「无结果」');

    /* ⑤ 新搜索一开跑就撤掉上一轮的搜索提示：骨架旁边不该还挂着「无结果」 */
    fire('随从');
    pending.shift()!(hits([]));
    await settle();
    assert.equal(msgOf(doc).textContent, 'builder.searchEmpty');
    fire('随从丙');
    assert.equal(results.getAttribute('aria-busy'), 'true');
    assert.equal(msgOf(doc).textContent, '', '在途期间还挂着上一轮的「无结果」');
    pending.shift()!(hits([]));
    await settle();
  });
});

test('组卡器搜索结果：职业后缀拆成独立的 .t-3 小字，不与卡名糊成一个文本节点（IR-H2-01）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      i18n: I18N,
      lang: 'zh-CN',
      game: { myClass: '' },
      hs: {},
      settings: {},
    }));
    const builder = await importRenderer<BuilderModule>('appBuilder.js', { fresh: true });
    builder.initAppBuilder({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        searchCards: () =>
          Promise.resolve(
            hits([
              { dbfId: 9, cardId: 'EX1_009', name: '地精炸弹', cost: 2, cardClass: 'NEUTRAL' },
            ]),
          ),
        decodeDeck: () => Promise.resolve({ ok: false }),
      },
      scheduleRender: () => {},
    });
    builder.bindBuilderEvents();
    (doc.getElementById('builder-search') as unknown as HTMLInputElement).value = '炸弹';
    doc.getElementById('builder-type')!.dispatchEvent(new Event('change'));
    await settle();

    const row = doc.querySelector('#builder-results .card-row') as HTMLElement;
    assert.ok(row, '应有一条搜索结果');
    const nameEl = row.querySelector('.name') as HTMLElement;
    assert.ok(nameEl, '结果行缺 .name');
    const suffixEl = nameEl.querySelector('span.t-3');
    assert.ok(
      suffixEl,
      '职业后缀必须是独立的 .t-3 子节点（走 --hm-text-3 色阶），不能和卡名糊成一个文本节点',
    );
    assert.equal(suffixEl!.textContent, 'class.NEUTRAL');
    assert.equal(
      nameEl.firstChild?.textContent,
      '地精炸弹',
      '卡名本身仍是 .name 的首个（未着色）文本节点',
    );
    // dataset 兜底与悬停提示只认卡名本身，不受后缀拆分影响
    assert.equal(row.dataset.cardName, '地精炸弹');
  });
});

test('组卡器搜索：草稿类提示（如载入结果）不归搜索管，有结果的搜索回包不清它', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      i18n: I18N,
      lang: 'zh-CN',
      game: { myClass: '' },
      hs: {},
      settings: {},
    }));
    const builder = await importRenderer<BuilderModule>('appBuilder.js', { fresh: true });
    builder.initAppBuilder({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        searchCards: () =>
          Promise.resolve({
            cards: [{ dbfId: 1, cardId: 'A', name: '甲', cost: 1 }],
            truncated: false,
          }),
        decodeDeck: () => Promise.resolve({ ok: true, format: 2, heroClass: 'MAGE', cards: CARDS }),
      },
      scheduleRender: () => {},
    });
    builder.bindBuilderEvents();
    clickLoad(doc, 'AAECAQ==');
    await settle();
    const before = msgOf(doc).textContent;
    assert.ok(before, '用例前提：载入后有一条非搜索提示');
    (doc.getElementById('builder-search') as unknown as HTMLInputElement).value = '寒冰';
    doc.getElementById('builder-type')!.dispatchEvent(new Event('change'));
    await settle();
    assert.equal(doc.querySelectorAll('#builder-results .card-row').length, 1);
    assert.equal(msgOf(doc).textContent, before, '搜索把不归它管的提示清掉了');
  });
});

test('D1-07：草稿行「−」按下后整表重建，焦点留在同一张牌的「−」上；那张减没了落到剩下的行', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const harness: Harness = {
      decode: { ok: true, format: 1, heroClass: 'MAGE', heroes: [637], cards: CARDS },
      decodeCalls: [],
      searchCalls: 0,
    };
    await setupBuilder(doc, harness);
    clickLoad(doc, 'AAECAf0E');
    await settle();
    const minus = (dbf: number): HTMLElement =>
      doc.querySelector(`[data-focus-key="builder:minus:${dbf}"]`) as unknown as HTMLElement;
    const old = minus(2);
    assert.ok(old, '草稿行的「−」要带 data-focus-key');
    assert.equal(
      old.getAttribute('aria-label'),
      'builder.removeOne',
      '读作「移除一张」而不是「删除」',
    );
    old.focus();
    old.click();
    assert.deepEqual(draftNames(doc), ['寒冰箭 ×1', '雪崩 ×1']);
    assert.notEqual(minus(2), old, '用例前提：整表确实重建了');
    assert.equal(doc.activeElement, minus(2), '连减多张不该每次从页首重新 Tab');
    minus(2).click();
    assert.deepEqual(draftNames(doc), ['寒冰箭 ×1']);
    assert.equal(doc.activeElement, minus(1), '减没的那张之后焦点落到剩下那行');
  });
});

test('D2-21：组卡器首屏就渲染「0 / 30」计数，首次进入视口按已选职业查卡池；职业方块与下拉同一行', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    // 进入视口即触发：替换成一个 observe 就回调的观察器
    const fired: unknown[] = [];
    (globalThis as unknown as { IntersectionObserver: unknown }).IntersectionObserver = class {
      constructor(private cb: (entries: { isIntersecting: boolean }[]) => void) {}
      observe(el: unknown): void {
        fired.push(el);
        this.cb([{ isIntersecting: true }]);
      }
      disconnect(): void {}
      unobserve(): void {}
    };
    const harness: Harness = { decode: { ok: false }, decodeCalls: [], searchCalls: 0 };
    await setupBuilder(doc, harness);
    await settle();

    const meta = doc.getElementById('builder-meta') as HTMLElement;
    assert.ok(meta.querySelector('.hint'), '首屏草稿计数没渲染，只剩一个空环像加载中');
    const ring = doc.querySelector(
      '.builder-ring .fg, .builder-ring circle:last-child',
    ) as HTMLElement | null;
    if (ring) assert.ok(ring.getAttribute('stroke-dasharray'), '空环也要按 0 / 30 写 dasharray');
    assert.equal(fired.length, 1, '卡池区要登记进入视口的观察');
    assert.equal(harness.searchCalls, 1, '已选中职业却不出卡池');

    const sel = doc.getElementById('builder-hero') as HTMLElement;
    const tile = sel.parentElement!.querySelector(':scope > .klass-tile');
    assert.ok(tile, '职业方块要和下拉放在同一个行内容器里');
    assert.ok(sel.parentElement!.classList.contains('builder-hero-pick'));
  });
});

test('IR2-E-19：组卡器搜索结果与草稿行的法力宝石按稀有度上色（传说带星标的 r-legendary），不再全是灰色普通宝石', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      i18n: I18N,
      lang: 'zh-CN',
      game: { myClass: '' },
      hs: {},
      settings: {},
    }));
    const builder = await importRenderer<BuilderModule>('appBuilder.js', { fresh: true });
    builder.initAppBuilder({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        searchCards: () =>
          Promise.resolve(
            hits([
              {
                dbfId: 21,
                cardId: 'EX1_021',
                name: '传说甲',
                cost: 5,
                cardClass: 'NEUTRAL',
                rarity: 'LEGENDARY',
              },
              { dbfId: 22, cardId: 'EX1_022', name: '普通乙', cost: 1, rarity: 'COMMON' },
              { dbfId: 23, cardId: 'EX1_023', name: '无稀有度', cost: 2 },
            ]),
          ),
        decodeDeck: () => Promise.resolve({ ok: false }),
      },
      scheduleRender: () => {},
    });
    builder.bindBuilderEvents();
    (doc.getElementById('builder-search') as unknown as HTMLInputElement).value = '甲';
    doc.getElementById('builder-type')!.dispatchEvent(new Event('change'));
    await settle();

    const gems = [...doc.querySelectorAll('#builder-results .card-row .gem')].map(
      (g) => g.className,
    );
    assert.deepEqual(gems, ['gem r-legendary', 'gem r-common', 'gem'], '搜索结果宝石按稀有度上色');

    // 加进草稿后，草稿行的宝石同样带稀有度
    (doc.querySelector('#builder-results .card-row') as unknown as HTMLElement).click();
    await settle();
    const draftGem = doc.querySelector('#builder-list .card-row .gem');
    assert.equal(draftGem?.className, 'gem r-legendary', '草稿行宝石按稀有度上色');
  });
});
