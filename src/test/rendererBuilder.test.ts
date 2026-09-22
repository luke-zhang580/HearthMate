/**
 * 组卡器「载入卡组码」的行为测试（docs/12 §3 U7）。
 *
 * 用 index.html 的真 body 片段起环境、import 真模块，断言草稿栏、职业 / 格式下拉与提示
 * 三处的实际结果。decodeDeck 由假 api 提供（解码本身在 deckstring.test.ts 里锁住），
 * 这里锁的是渲染层这一侧：卡库缺明细时的降级、备选卡的告知、失败不清空草稿。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { MouseEvent } from 'happy-dom';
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

async function setupBuilder(doc: Doc, harness: Harness): Promise<void> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    i18n: I18N,
    lang: 'zh-CN',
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
        return Promise.resolve([]);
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
    assert.deepEqual(draftNames(doc), ['12345 ×2']);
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
