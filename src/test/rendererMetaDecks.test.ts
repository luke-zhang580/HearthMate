/**
 * 卡组库「环境卡组」区（WP-4E / PR-09，`appMetaDecks.ts`）的 DOM 行为。
 *
 * D-11 自用口径的两条硬约束在这里锁死：
 *   · 云统计关着：只显示说明，不渲染加载按钮，**一次 IPC 都不发**；
 *   · 导入卡组库时备注如实写来源（metaDecks.note 模板带段位 / 时间窗 / 场次 / 胜率）。
 * 另锁：打开页面不自动加载、点「加载」才请求、按职业筛、导入走 deck-lib-save 并触发卡组库重载、
 * 失败态 role=alert。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';

interface MetaDecksModule {
  initMetaDecks(host: Record<string, unknown>): void;
  renderMetaDecks(): void;
  filterMetaDecks(decks: unknown[], klass: string): unknown[];
  metaDeckImportNote(deck: unknown, data: unknown): string;
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

const TEMPLATES: Record<string, string> = {
  'metaDecks.note':
    '来源：Firestone（{rank} · {window}），{games} 场，胜率 {wr}%；未获授权、仅供个人使用',
  'metaDecks.stats': '{games} 场 · 胜率 {wr}%',
  'slice.legend-diamond': '传说–钻石',
  'slice.last-patch': '本补丁',
  'class.WARRIOR': '战士',
  'class.DRUID': '德鲁伊',
};
const I18N = new Proxy({} as Record<string, string>, {
  get: (_t, k: string) => TEMPLATES[k] ?? k,
});

const DATA = {
  decks: [
    {
      deckCode: 'AAECAQcAAA==',
      klass: 'WARRIOR',
      archetypeId: 984,
      archetypeName: 'dragon-warrior',
      winrate: 59.56,
      games: 17123,
    },
    {
      deckCode: 'AAECAZICAAA=',
      klass: 'DRUID',
      archetypeId: 42204,
      archetypeName: '',
      winrate: 58.01,
      games: 14817,
    },
  ],
  format: 'standard',
  rank: 'legend-diamond',
  time: 'last-patch',
  updatedAt: 1_789_819_200_000,
  fetchedAt: 1_789_819_200_000,
  stale: false,
  source: 'firestone',
};

interface Harness {
  enabled: boolean;
  metaCalls: string[];
  saves: Record<string, unknown>[];
  imported: number;
  fail: boolean;
}

async function setup(h: Harness): Promise<MetaDecksModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    i18n: I18N,
    lang: 'zh-CN',
    settings: { cloudStatsEnabled: h.enabled },
    hs: {},
    game: {},
  }));
  const mod = await importRenderer<MetaDecksModule>('appMetaDecks.js', { fresh: true });
  mod.initMetaDecks({
    api: {
      getMetaDecks: (format: string) => {
        h.metaCalls.push(format);
        return Promise.resolve(
          h.fail ? { ok: false, error: 'unavailable' } : { ok: true, error: null, data: DATA },
        );
      },
      deckLibSave: (payload: Record<string, unknown>) => {
        h.saves.push(payload);
        return Promise.resolve({ ok: true, error: null });
      },
    },
    onImported: () => {
      h.imported += 1;
    },
  });
  return mod;
}

const tick = async (n = 6): Promise<void> => {
  for (let i = 0; i < n; i += 1) await Promise.resolve();
};

const harness = (patch: Partial<Harness> = {}): Harness => ({
  enabled: true,
  metaCalls: [],
  saves: [],
  imported: 0,
  fail: false,
  ...patch,
});

test('环境卡组：云统计关着只显示说明、不渲染加载按钮、一次 IPC 都不发（D-11）', async () => {
  await withDom('<div id="meta-decks-body"></div>', async ({ document: doc }) => {
    const h = harness({ enabled: false });
    const mod = await setup(h);
    mod.renderMetaDecks();
    const body = doc.getElementById('meta-decks-body')!;
    assert.equal(body.textContent, 'metaDecks.disabled');
    assert.equal(body.querySelector('[data-meta-decks="load"]'), null);
    assert.deepEqual(h.metaCalls, []);
  });
});

test('环境卡组：打开不自动加载；点加载才请求，按职业筛，导入写来源备注并重载卡组库', async () => {
  await withDom('<div id="meta-decks-body"></div>', async ({ document: doc }) => {
    const h = harness();
    const mod = await setup(h);
    mod.renderMetaDecks();
    assert.deepEqual(h.metaCalls, [], '渲染本身不出网');
    const body = doc.getElementById('meta-decks-body')!;
    assert.match(body.textContent ?? '', /metaDecks\.idle/);
    (body.querySelector('[data-meta-decks="load"]') as unknown as HTMLElement).click();
    await tick();
    assert.deepEqual(h.metaCalls, ['standard'], '默认标准');
    const rows = () => [...body.querySelectorAll('.meta-deck-row')];
    assert.equal(rows().length, 2);
    assert.equal(rows()[0]!.querySelector('.meta-deck-name')?.textContent, '战士 · dragon-warrior');
    assert.equal(
      rows()[1]!.querySelector('.meta-deck-name')?.textContent,
      '德鲁伊 · 德鲁伊',
      '原型名缺省时用职业名',
    );
    assert.equal(
      rows()[0]!.querySelector('.meta-deck-stats')?.textContent,
      '17123 场 · 胜率 59.6%',
    );

    // 按职业筛（只筛本地，不再出网）
    const cls = body.querySelector('select[data-meta-decks="class"]') as unknown as {
      value: string;
      dispatchEvent(e: unknown): boolean;
    };
    cls.value = 'DRUID';
    cls.dispatchEvent(
      new (globalThis as unknown as { Event: new (t: string) => unknown }).Event('change'),
    );
    assert.equal(rows().length, 1);
    assert.deepEqual(h.metaCalls, ['standard']);

    // 导入：走 deck-lib-save，备注写来源，成功后通知卡组库重载
    (rows()[0]!.querySelector('[data-meta-decks="import"]') as unknown as HTMLElement).click();
    await tick();
    assert.equal(h.saves.length, 1);
    assert.equal(h.saves[0]!.code, 'AAECAZICAAA=');
    assert.equal(h.saves[0]!.name, '德鲁伊');
    assert.deepEqual(h.saves[0]!.tags, ['metaDecks.tag']);
    assert.equal(
      h.saves[0]!.notes,
      '来源：Firestone（传说–钻石 · 本补丁），14817 场，胜率 58.0%；未获授权、仅供个人使用',
    );
    assert.equal(h.imported, 1);
  });
});

test('环境卡组：取不到数据走 role=alert 的失败文案；换格式按新格式重拉', async () => {
  await withDom('<div id="meta-decks-body"></div>', async ({ document: doc }) => {
    const h = harness({ fail: true });
    const mod = await setup(h);
    mod.renderMetaDecks();
    const body = doc.getElementById('meta-decks-body')!;
    (body.querySelector('[data-meta-decks="load"]') as unknown as HTMLElement).click();
    await tick();
    assert.equal(body.querySelector('[role="alert"]')?.textContent, 'metaDecks.failed');
    const fmtSel = body.querySelector('select[data-meta-decks="format"]') as unknown as {
      value: string;
      dispatchEvent(e: unknown): boolean;
    };
    fmtSel.value = 'wild';
    fmtSel.dispatchEvent(
      new (globalThis as unknown as { Event: new (t: string) => unknown }).Event('change'),
    );
    await tick();
    assert.deepEqual(h.metaCalls, ['standard', 'wild']);
  });
});

test('环境卡组：筛选与备注是纯函数', async () => {
  await withDom('<div></div>', async () => {
    const mod = await setup(harness());
    assert.equal(mod.filterMetaDecks(DATA.decks, '').length, 2);
    assert.equal(mod.filterMetaDecks(DATA.decks, 'WARRIOR').length, 1);
    assert.equal(mod.filterMetaDecks(DATA.decks, 'MAGE').length, 0);
    assert.match(mod.metaDeckImportNote(DATA.decks[0], DATA), /17123 场，胜率 59\.6%/);
  });
});
