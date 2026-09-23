/**
 * WP-4C（F1-05）：战棋随从 / 种族置顶与商店高亮。
 *
 * - 判定是纯函数（根 id 归一：金卡 `_G` / `CORE_` 前缀；部落归一：`MECHANICAL` = `MECH`；
 *   全部落随从 `ALL` 命中任一置顶种族）；
 * - 置顶缺省只在本局有效（渲染层内存），打开「记住置顶」后写设置跨局保留；
 * - 随从池点图钉置顶 → 池顶「已置顶」分组 + 商店 chip 描边。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom, type DomContext } from './fixtures/dom';
import {
  BG_PINS_EMPTY,
  bgMinionPinned,
  bgPinsEffective,
  bgPinsFp,
  bgPinsToggle,
  bgPoolPinnedMinions,
  bgPoolRaceIndex,
  bgPoolRacesOf,
  bgRacePinned,
  bgShopPinMark,
} from '../shared/overlay.js';

/* ───────────────────────── 纯函数 ───────────────────────── */

test('F1-05 纯函数：置顶按根 id / 部落口径翻转，记住时用设置里的那份', () => {
  let pins = bgPinsToggle(BG_PINS_EMPTY, 'minion', 'BG_A_G');
  assert.deepEqual(pins.minions, ['BG_A'], '金卡按根 id 记');
  assert.ok(bgMinionPinned('CORE_BG_A', pins), 'CORE_ 前缀同一张');
  pins = bgPinsToggle(pins, 'minion', 'CORE_BG_A');
  assert.deepEqual(pins.minions, [], '再点一次取消');

  pins = bgPinsToggle(BG_PINS_EMPTY, 'race', 'MECHANICAL');
  assert.deepEqual(pins.races, ['MECH'], '卡库的 MECHANICAL 记成部落口径 MECH');
  assert.ok(bgRacePinned('mech', pins));
  assert.ok(!bgRacePinned('MURLOC', pins));
  assert.equal(bgPinsToggle(pins, 'race', ' ').races.length, 1, '空 id 不动');

  const session = { minions: ['BG_S'], races: [] };
  assert.equal(bgPinsEffective(undefined, session), session);
  assert.equal(
    bgPinsEffective({ bgPinsRemember: false, bgPinnedMinions: ['X'] }, session),
    session,
  );
  assert.deepEqual(
    bgPinsEffective(
      { bgPinsRemember: true, bgPinnedMinions: ['BG_R'], bgPinnedRaces: ['BEAST'] },
      session,
    ),
    { minions: ['BG_R'], races: ['BEAST'] },
  );
  assert.notEqual(bgPinsFp(session, false), bgPinsFp(session, true), '「记住」开关进指纹');
});

test('F1-05 纯函数：商店高亮判定——随从本身 > 种族（ALL 命中任一）> 无', () => {
  const pins = { minions: ['BG_A'], races: ['MURLOC'] };
  assert.equal(bgShopPinMark('BG_A_G', ['BEAST'], pins), 'minion');
  assert.equal(bgShopPinMark('BG_B', ['MURLOC', 'BEAST'], pins), 'race');
  assert.equal(bgShopPinMark('BG_C', ['ALL'], pins), 'race', '全部落随从算任一种族');
  assert.equal(bgShopPinMark('BG_D', ['BEAST'], pins), null);
  assert.equal(bgShopPinMark('BG_E', undefined, pins), null, '查不到种族只看随从本身');
  assert.equal(bgShopPinMark('', ['MURLOC'], pins), null);
  assert.equal(
    bgShopPinMark('BG_M', ['MECHANICAL'], { minions: [], races: ['MECH'] }),
    'race',
    '部落口径归一',
  );
});

test('F1-05 纯函数：池的种族索引按根 id 查；置顶分组按置顶顺序、池里没有的跳过', () => {
  const tiers = [
    { tier: 1, minions: [{ cardId: 'BG_A', races: ['MURLOC'] }] },
    { tier: 3, minions: [{ cardId: 'BG_B', races: ['BEAST'] }] },
  ];
  const index = bgPoolRaceIndex(tiers);
  assert.deepEqual(bgPoolRacesOf(index, 'TB_X'), undefined);
  assert.deepEqual(bgPoolRacesOf(index, 'BG_A_G'), ['MURLOC'], '商店里的金卡也查得到');
  const pinned = bgPoolPinnedMinions(tiers, { minions: ['BG_B', 'BG_GONE', 'BG_A'], races: [] });
  assert.deepEqual(
    pinned.map((p) => [p.tier, p.minion.cardId]),
    [
      [3, 'BG_B'],
      [1, 'BG_A'],
    ],
  );
});

/* ───────────────────────── DOM ───────────────────────── */

const SHELL = `
<div id="bg-panel">
  <div id="bg-title"></div>
  <div id="bg-sub"></div>
  <div id="bg-body">
    <div id="bg-main"></div>
    <div id="bg-pool-host"></div>
  </div>
</div>`;

const I18N: Record<string, string> = {
  'overlay.bgTitle': '酒馆战棋',
  'overlay.bgPool': '随从池',
  'overlay.bgPoolBasis': '我方占用口径',
  'overlay.bgPoolLeft': '余 {n}',
  'race.ALL': '全部',
  'bg.tier': '{n} 本',
  'bg.shop': '商店',
  'bg.shopTriple': '可三连',
  'bg.pin.pin': '置顶',
  'bg.pin.unpin': '取消置顶',
  'bg.pin.pinned': '已置顶',
  'bg.pin.raceOn': '置顶{race}',
  'bg.pin.raceOff': '取消置顶{race}',
  'bg.pin.remember': '记住置顶',
  'bg.pin.rememberHint': '关：本局；开：跨局',
  'bg.pin.shopMinion': '已置顶的随从',
  'bg.pin.shopRace': '已置顶的种族',
};

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  setHost(host: unknown): void;
  lastBgFp: { bg: string; bgValues: string; bgPool: string };
}
interface PoolModule {
  renderBgPoolIfChanged(): boolean;
}
interface MainModule {
  renderBgMain(bg: unknown): void;
}
interface PinsModule {
  syncBgPinsSession(hasBg: boolean, matchStartedAt: number | undefined): void;
  currentBgPins(): { minions: readonly string[]; races: readonly string[] };
}

const POOL = {
  tiers: [
    {
      tier: 1,
      minions: [
        { cardId: 'BG_MURLOC', name: '鱼人', races: ['MURLOC'], remaining: 15 },
        { cardId: 'BG_MECH', name: '机械', races: ['MECHANICAL'], remaining: 15 },
      ],
    },
  ],
};

const BG = {
  heroes: [{ heroCardId: 'H', name: '英雄', health: 30, armor: 0 }],
  shop: [
    { cardId: 'BG_MURLOC', name: '鱼人', cost: 3 },
    { cardId: 'BG_MECH_G', name: '机械（金）', cost: 3 },
  ],
};

interface Harness {
  pool: PoolModule;
  main: MainModule;
  pins: PinsModule;
  writes: Record<string, unknown>[];
  setSettings(next: Record<string, unknown>): void;
}

async function setup(ctx: DomContext, settings: Record<string, unknown>): Promise<Harness> {
  const context = await importRenderer<ContextModule>('shared/context.js');
  const state = await importRenderer<StateModule>('overlayBg/state.js');
  const pool = await importRenderer<PoolModule>('overlayBg/pool.js');
  const main = await importRenderer<MainModule>('overlayBg/main.js');
  const pins = await importRenderer<PinsModule>('overlayBg/pins.js');
  let current: Record<string, unknown> = {
    lang: 'zh-CN',
    i18n: I18N,
    settings: { showBgPanel: true, ...settings },
    game: { inGame: true, matchStartedAt: 1000 },
    bg: BG,
    bgPool: POOL,
  };
  context.initSharedState(() => current);
  const writes: Record<string, unknown>[] = [];
  state.setHost({
    soloPanel: null,
    bgPanel: ctx.byId('bg-panel'),
    $: (sel: string) => ctx.document.querySelector(sel),
    mkRow: (opts: { name: string; cardId?: string }) => {
      const row = ctx.document.createElement('div');
      row.className = 'row';
      if (opts.cardId) row.dataset.cardId = opts.cardId;
      const name = ctx.document.createElement('div');
      name.className = 'name';
      name.textContent = opts.name;
      row.append(name);
      return row;
    },
    render: () => undefined,
    makeKeyboardClickable: () => undefined,
    tEnum: (_prefix: string, raw?: string) => raw ?? '',
    api: {
      setSetting: (patch: Record<string, unknown>) => {
        writes.push(patch);
        return Promise.resolve({ ok: true, error: null });
      },
    },
  });
  // 每个用例从空的本局置顶开始；渲染指纹清零，保证新文档里一定重建（模块状态跨用例共享）
  pins.syncBgPinsSession(false, undefined);
  state.lastBgFp.bg = '';
  state.lastBgFp.bgPool = '';
  return {
    pool,
    main,
    pins,
    writes,
    setSettings: (next) => {
      current = { ...current, settings: { showBgPanel: true, ...next } };
    },
  };
}

function click(el: unknown): void {
  (el as HTMLElement).click();
}

const poolRows = (ctx: DomContext): HTMLElement[] =>
  [...ctx.document.querySelectorAll('.bg-pool-block .row')] as unknown as HTMLElement[];

/** 展开随从池、回到「全部」、展开 1 本档，返回各随从行（折叠 / 筛选状态是模块级、跨用例保留） */
function openPool(ctx: DomContext, h: Harness): HTMLElement[] {
  h.pool.renderBgPoolIfChanged();
  if (!ctx.document.querySelector('.bg-pool-chips')) {
    click(ctx.query('.bg-pool-head'));
    h.pool.renderBgPoolIfChanged();
  }
  const all = [...ctx.document.querySelectorAll('.bg-pool-chip')].find(
    (c) => c.textContent === '全部',
  );
  if (all && !all.className.includes('active')) {
    click(all);
    h.pool.renderBgPoolIfChanged();
  }
  if (poolRows(ctx).length === 0) {
    click(ctx.query('.bg-pool-tier'));
    h.pool.renderBgPoolIfChanged();
  }
  return poolRows(ctx);
}

function shopChips(ctx: DomContext, h: Harness): HTMLElement[] {
  h.main.renderBgMain(BG);
  return [...ctx.byId('bg-main').querySelectorAll('.bg-env-trinket')] as unknown as HTMLElement[];
}

test('F1-05：随从池点图钉置顶 → 池顶「已置顶」分组 + 商店里这张描边；再点取消', async () => {
  await withDom(SHELL, async (ctx) => {
    const h = await setup(ctx, { bgPinsRemember: false });
    const rows = openPool(ctx, h);
    assert.equal(rows.length, 2, '前置：1 本档两张随从');
    const mechRow = rows.find((r) => r.dataset.cardId === 'BG_MECH')!;
    click(mechRow.querySelector('.bg-pin'));
    h.pool.renderBgPoolIfChanged();

    const head = ctx.document.querySelector('.bg-pool-pinned-head');
    assert.ok(head, '池顶出现「已置顶」分组');
    assert.match(head!.textContent ?? '', /已置顶 ×1/);
    const pinnedRows = [...ctx.document.querySelectorAll('.bg-pool-block .row.pinned')];
    assert.ok(pinnedRows.length >= 1, '置顶的行挂 .pinned');
    assert.equal(h.writes.length, 0, '没开「记住」：只在本局内存里，不写设置');
    assert.deepEqual([...h.pins.currentBgPins().minions], ['BG_MECH']);

    const chips = shopChips(ctx, h);
    const mech = chips.find((c) => c.dataset.cardId === 'BG_MECH_G')!;
    assert.ok(mech.className.includes('pinned'), '商店里的金卡按根 id 命中置顶');
    assert.equal(mech.getAttribute('data-tip'), '已置顶的随从');
    assert.ok(!chips.find((c) => c.dataset.cardId === 'BG_MURLOC')!.className.includes('pinned'));

    // 取消置顶
    const again = [...ctx.document.querySelectorAll('.bg-pool-block .row.pinned .bg-pin')][0];
    click(again);
    h.pool.renderBgPoolIfChanged();
    assert.equal(ctx.document.querySelector('.bg-pool-pinned-head'), null);
    assert.ok(!shopChips(ctx, h).some((c) => c.className.includes('pinned')));
  });
});

test('F1-05：选中种族后「置顶该种族」→ 同种族的商店随从描边；换局本局置顶清空', async () => {
  await withDom(SHELL, async (ctx) => {
    const h = await setup(ctx, { bgPinsRemember: false });
    openPool(ctx, h);
    const murlocChip = [...ctx.document.querySelectorAll('.bg-pool-chip')].find(
      (c) => c.textContent === 'MURLOC',
    );
    click(murlocChip);
    h.pool.renderBgPoolIfChanged();
    const raceBtn = ctx.document.querySelector('.bg-pin-race');
    assert.ok(raceBtn, '选中种族才出「置顶该种族」');
    assert.match(raceBtn!.textContent ?? '', /置顶MURLOC/);
    click(raceBtn);
    h.pool.renderBgPoolIfChanged();
    assert.ok(
      [...ctx.document.querySelectorAll('.bg-pool-chip')]
        .find((c) => c.textContent === 'MURLOC')!
        .className.includes('pinned'),
      '种族 chip 挂 .pinned（文字不变）',
    );
    const chips = shopChips(ctx, h);
    const murloc = chips.find((c) => c.dataset.cardId === 'BG_MURLOC')!;
    assert.ok(murloc.className.includes('pinned'));
    assert.equal(murloc.getAttribute('data-tip'), '已置顶的种族');

    // 换了一局（matchStartedAt 变了）：本局置顶作废
    h.pins.syncBgPinsSession(true, 1000);
    h.pins.syncBgPinsSession(true, 2000);
    assert.deepEqual([...h.pins.currentBgPins().races], []);
  });
});

test('F1-05：「记住置顶」打开时置顶写进设置（跨局），生效的是设置里那份', async () => {
  await withDom(SHELL, async (ctx) => {
    const h = await setup(ctx, { bgPinsRemember: false });
    openPool(ctx, h);
    // 本局先置顶一张，再打开「记住」：当前这份带进设置
    click(ctx.document.querySelector('.bg-pool-block .row .bg-pin'));
    h.pool.renderBgPoolIfChanged();
    click(ctx.document.querySelector('.bg-pin-remember'));
    assert.deepEqual(h.writes.at(-1), {
      bgPinsRemember: true,
      bgPinnedMinions: ['BG_MURLOC'],
      bgPinnedRaces: [],
    });

    // 设置回写后生效的是设置里的那份；再点图钉改写设置
    h.setSettings({
      bgPinsRemember: true,
      bgPinnedMinions: ['BG_MURLOC'],
      bgPinnedRaces: ['MECH'],
    });
    h.pool.renderBgPoolIfChanged();
    const remember = ctx.document.querySelector('.bg-pin-remember')!;
    assert.equal(remember.getAttribute('aria-pressed'), 'true');
    const chips = shopChips(ctx, h);
    assert.ok(
      chips.every((c) => c.className.includes('pinned')),
      '随从 + 种族（MECHANICAL=MECH）都命中',
    );
    const mechRow = poolRows(ctx).find((r) => r.dataset.cardId === 'BG_MECH');
    click(mechRow!.querySelector('.bg-pin'));
    assert.deepEqual(h.writes.at(-1), { bgPinnedMinions: ['BG_MURLOC', 'BG_MECH'] });

    // 关掉「记住」：设置清空，当前这份留在本局
    h.pool.renderBgPoolIfChanged();
    click(ctx.document.querySelector('.bg-pin-remember'));
    assert.deepEqual(h.writes.at(-1), {
      bgPinsRemember: false,
      bgPinnedMinions: [],
      bgPinnedRaces: [],
    });
    h.setSettings({ bgPinsRemember: false, bgPinnedMinions: [], bgPinnedRaces: [] });
    assert.deepEqual([...h.pins.currentBgPins().minions], ['BG_MURLOC']);
    assert.deepEqual([...h.pins.currentBgPins().races], ['MECH']);
  });
});
