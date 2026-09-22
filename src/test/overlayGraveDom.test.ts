/**
 * 墓地区块的行为测试（happy-dom）：在真 overlay.html 的 `<body>` 里跑真 graveSection，
 * 断言真 DOM（参照 overlayOppDom.test.ts / overlayBoardDom.test.ts 的宿主注入方式）。
 *
 * 锁的是 2026-09-22 审阅的 WP-1：旧实现在展开态先按 `pools.{resurrect,deathrattle,murloc}`
 * 三个池各铺一遍子列表、再铺一遍 `died`。`resurrect` 池 = 全部阵亡随从，于是每只随从
 * 至少出现两次、带亡语的鱼人出现四次——用户读到的是「墓地里的死亡随从被重复计数」。
 * VM 没错（Rust 侧 grave_vm_from 与日志逐实体核对过），错在渲染。
 *
 * 目标口径（Firestone）：一只随从只列一次，池归属退化成区头徽章 + 行内标记。
 *
 * graveSection 不走 sections.ts 的常驻宿主（那层只管指纹与 append），
 * 这里直接 initOverlayHud 注入最小宿主后调 graveSection(side)，把返回的子树挂进文档再断言。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import type { AppState, GravePoolsVM, GraveCardVM } from '../shared/types';

const ROOT = path.resolve(__dirname, '../..');
const ZH: Record<string, string> = JSON.parse(
  fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8'),
) as Record<string, string>;

interface ContextModule {
  initSharedState(getter: () => AppState | null): void;
}
interface HudModule {
  initOverlayHud(host: Record<string, unknown>): void;
  graveSection(side: 'mine' | 'opp'): HTMLElement | null;
  setGraveCollapsed(side: 'mine' | 'opp', collapsed: boolean): void;
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: unknown): HTMLElement;
}

/** 亡语随从 A 死两次、鱼人 B 死一次、C 被弃一张 */
const MINE: GraveCardVM[] = [
  { cardId: 'A', name: '火炮手', cost: 3, count: 2, kind: 'died' },
  { cardId: 'B', name: '晦鳞巢母', cost: 5, count: 1, kind: 'died' },
  { cardId: 'C', name: '奥术飞弹', cost: 1, count: 1, kind: 'discarded' },
];
const OPP: GraveCardVM[] = [
  { cardId: 'D', name: '铸龙师', cost: 4, count: 1, kind: 'died' },
  { cardId: 'E', name: 'depths 鱼人', cost: 2, count: 2, kind: 'died' },
];
/** 对手墓地机制池（契约 2 `grave.oppPools`）：铸龙师带亡语、E 是鱼人 */
const OPP_POOLS: GravePoolsVM = {
  resurrect: {
    count: 3,
    names: ['铸龙师', 'depths 鱼人'],
    cards: [
      { cardId: 'D', name: '铸龙师', cost: 4, count: 1 },
      { cardId: 'E', name: 'depths 鱼人', cost: 2, count: 2 },
    ],
  },
  deathrattle: {
    count: 1,
    names: ['铸龙师'],
    cards: [{ cardId: 'D', name: '铸龙师', cost: 4, count: 1 }],
  },
  murloc: {
    count: 2,
    names: ['depths 鱼人'],
    cards: [{ cardId: 'E', name: 'depths 鱼人', cost: 2, count: 2 }],
  },
};
/** resurrect 池 = 全部阵亡随从（A×2 + B×1），正是旧实现重复铺列表的来源 */
const POOLS: GravePoolsVM = {
  resurrect: {
    count: 3,
    names: ['火炮手', '晦鳞巢母'],
    cards: [
      { cardId: 'A', name: '火炮手', cost: 3, count: 2 },
      { cardId: 'B', name: '晦鳞巢母', cost: 5, count: 1 },
    ],
  },
  deathrattle: {
    count: 2,
    names: ['火炮手'],
    cards: [{ cardId: 'A', name: '火炮手', cost: 3, count: 2 }],
  },
  murloc: {
    count: 1,
    names: ['晦鳞巢母'],
    cards: [{ cardId: 'B', name: '晦鳞巢母', cost: 5, count: 1 }],
  },
};

/** `oppPools` 缺省 = 对手三池皆 0（契约 2）；给了就与我方走同一套渲染 */
function makeState(oppPools?: GravePoolsVM): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: { uiMode: 'normal', showGrave: true },
    game: { inGame: true, gameType: 'GT_RANKED' },
    grave: { mine: MINE, opp: OPP, pools: POOLS, ...(oppPools ? { oppPools } : {}) },
  } as unknown as AppState;
}

/** 一行的 [cardId, 卡名, 右端计数, marks 槽里的图标 id 列表] */
function rowInfo(row: HTMLElement): [string, string, string, string[]] {
  const marks = [...(row.querySelectorAll('.marks use') as unknown as HTMLElement[])].map(
    (u) => u.getAttribute('href') ?? '',
  );
  return [
    row.getAttribute('data-card-id') ?? '',
    row.querySelector('.name')?.textContent ?? '',
    row.querySelector('.cnt')?.textContent ?? '',
    marks,
  ];
}

test('墓地展开态：阵亡随从只列一次，池归属改走徽章 + 行内标记', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { initOverlayHud, graveSection, setGraveCollapsed } =
      await importRenderer<HudModule>('overlayHud.js');

    let state = makeState();
    initSharedState(() => state);
    initOverlayHud({
      soloPanel: null,
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      render: () => {},
      scheduleRender: () => {},
      makeKeyboardClickable: () => {},
      bindOverlayFold: () => {},
      overlayFoldMark: () => '',
      overlayFold: {},
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      streamerMask: null,
      streamerMaskBg: null,
    });

    /** 把 graveSection 的返回值挂进文档，返回可查询的根 */
    const mount = (side: 'mine' | 'opp'): HTMLElement => {
      const holder = document.querySelector('#deck-body') ?? document.body;
      holder.replaceChildren();
      const sec = graveSection(side);
      assert.ok(sec, `${side} 侧应有墓地区块`);
      holder.append(sec);
      return sec;
    };

    setGraveCollapsed('mine', false);
    setGraveCollapsed('opp', false);

    /* ① 展开态恰好三行：A / B / C 各一次，顺序即 VM 顺序（kind → cost → 卡名） */
    const wrap = mount('mine');
    const rows = [...(wrap.querySelectorAll('.row[data-card-id]') as unknown as HTMLElement[])];
    assert.equal(rows.length, 3, '阵亡随从必须只列一次（旧实现按三个池各铺一遍，A 会出现 4 行）');
    const info = rows.map(rowInfo);
    assert.deepEqual(
      info.map((r) => r[0]),
      ['A', 'B', 'C'],
    );
    assert.deepEqual(
      info.map((r) => r[1]),
      ['火炮手', '晦鳞巢母', '奥术飞弹'],
    );

    /* ② 行内标记：A 亡语 i-skull、B 鱼人 i-tribe；被弃的 C 不挂池标记 */
    assert.equal(info[0]![2], '×2', 'A 行右端应是阵亡次数 ×2');
    assert.deepEqual(info[0]![3], ['#i-skull'], 'A 属于 deathrattle 池，该有亡语标记');
    assert.deepEqual(info[1]![3], ['#i-tribe'], 'B 属于 murloc 池，该有鱼人标记');
    assert.deepEqual(info[2]![3], [], '被弃行不属于任何机制池');
    assert.equal(
      wrap.querySelector('.row[data-card-id="A"] .marks use')?.parentElement?.getAttribute('title'),
      ZH['grave.mark.deathrattle'],
      '亡语标记要带不含数量的文案（grave.mark.deathrattle）',
    );

    /* ③ 区头计数仍是 died + discarded + milled 的 count 之和 = 4 */
    const head = wrap.querySelector('.grave-head');
    assert.ok(head, '缺区头');
    assert.match(head!.textContent ?? '', /4/, `区头应含总数 4，实际「${head!.textContent}」`);

    /* ④ 三枚徽章仍在，文案各含 3 / 2 / 1（池数量的唯一出口） */
    const badges = [
      ...(wrap.querySelectorAll('.grave-pool-badge') as unknown as HTMLElement[]),
    ].map((b) => b.textContent ?? '');
    assert.equal(badges.length, 3, '可复活 / 亡语 / 鱼人三枚徽章');
    assert.deepEqual(
      badges,
      [
        ZH['grave.pool.resurrect']!.replace('{n}', '3'),
        ZH['grave.pool.deathrattle']!.replace('{n}', '2'),
        ZH['grave.pool.murloc']!.replace('{n}', '1'),
      ],
      '徽章文案 = grave.pool.* + 池数量',
    );

    /* ⑤ 机制池子列表已删干净：只剩「被弃」那一条分隔（被磨一条都没有） */
    const subs = [...(wrap.querySelectorAll('.grave-sub') as unknown as HTMLElement[])].map(
      (s) => s.textContent ?? '',
    );
    assert.deepEqual(subs, [ZH['grave.discarded']!], '机制池不得再铺 .grave-sub 子列表');

    /* ⑥ 折叠态：一行都不铺，徽章仍在 */
    setGraveCollapsed('mine', true);
    const folded = mount('mine');
    assert.equal(
      [...(folded.querySelectorAll('.row[data-card-id]') as unknown as HTMLElement[])].length,
      0,
      '折叠态不该有卡条',
    );
    assert.equal(
      [...(folded.querySelectorAll('.grave-pool-badge') as unknown as HTMLElement[])].length,
      3,
      '折叠态徽章照常显示',
    );
    setGraveCollapsed('mine', false);

    /* ⑦ 对手侧无 oppPools（三池皆 0）：既无徽章，也不得挂我方池的标记 */
    const opp = mount('opp');
    const oppRows = [...(opp.querySelectorAll('.row[data-card-id]') as unknown as HTMLElement[])];
    assert.equal(oppRows.length, 2);
    assert.deepEqual(rowInfo(oppRows[0]!)[3], [], '对手行不该挂我方池的标记');
    assert.equal(
      [...(opp.querySelectorAll('.grave-pool-badge') as unknown as HTMLElement[])].length,
      0,
      '没有 oppPools 时不该出机制池徽章',
    );

    /* ⑧ WP-4b #8：给了 grave.oppPools（契约 2）之后，对手侧与我方走同一套徽章 + 行内标记。
       「对面墓地里还有几只能被复活的随从」与我方一样是要当场算的牌，没有理由只给一侧。 */
    state = makeState(OPP_POOLS);
    const oppWithPools = mount('opp');
    const oppBadges = [
      ...(oppWithPools.querySelectorAll('.grave-pool-badge') as unknown as HTMLElement[]),
    ].map((b) => b.textContent ?? '');
    assert.deepEqual(
      oppBadges,
      [
        ZH['grave.pool.resurrect']!.replace('{n}', '3'),
        ZH['grave.pool.deathrattle']!.replace('{n}', '1'),
        ZH['grave.pool.murloc']!.replace('{n}', '2'),
      ],
      '对手徽章 = grave.pool.* + oppPools 各池数量',
    );
    const oppInfo = [
      ...(oppWithPools.querySelectorAll('.row[data-card-id]') as unknown as HTMLElement[]),
    ].map(rowInfo);
    assert.equal(oppInfo.length, 2, '阵亡随从仍然只列一次（对手侧同样不铺池子子列表）');
    assert.deepEqual(oppInfo[0]![3], ['#i-skull'], 'D 属于对手 deathrattle 池');
    assert.deepEqual(oppInfo[1]![3], ['#i-tribe'], 'E 属于对手 murloc 池');
    assert.deepEqual(
      [...(oppWithPools.querySelectorAll('.grave-sub') as unknown as HTMLElement[])].map(
        (x) => x.textContent ?? '',
      ),
      [],
      '对手墓地没有被弃 / 被磨，不该凭空多出分隔行',
    );

    /* ⑨ 我方那一侧不受 oppPools 影响：仍读 grave.pools（两侧各读各的） */
    const mineAgain = mount('mine');
    assert.deepEqual(
      [...(mineAgain.querySelectorAll('.grave-pool-badge') as unknown as HTMLElement[])].map(
        (b) => b.textContent ?? '',
      ),
      [
        ZH['grave.pool.resurrect']!.replace('{n}', '3'),
        ZH['grave.pool.deathrattle']!.replace('{n}', '2'),
        ZH['grave.pool.murloc']!.replace('{n}', '1'),
      ],
      '我方徽章必须仍然读 grave.pools，不能被 oppPools 串了',
    );
  });
});

test('墓地区头：aria-expanded 跟折叠态；回车折叠后整块重建，键盘焦点落到新区头（UI-10 / UI-17）', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { initOverlayHud, graveSection, setGraveCollapsed } =
      await importRenderer<HudModule>('overlayHud.js');
    const state = makeState();
    initSharedState(() => state);
    const holder = (document.querySelector('#deck-body') ?? document.body) as HTMLElement;
    /** 同 render：整块换掉区块节点 */
    const mount = (): void => {
      holder.replaceChildren();
      const sec = graveSection('mine');
      assert.ok(sec);
      holder.append(sec);
    };
    initOverlayHud({
      soloPanel: null,
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      render: mount,
      scheduleRender: () => {},
      makeKeyboardClickable: (el: HTMLElement) => {
        el.tabIndex = 0;
      },
      bindOverlayFold: () => {},
      overlayFoldMark: () => '',
      overlayFold: {},
      tEnum: (_p: string, raw?: string) => raw ?? '',
      streamerMask: null,
      streamerMaskBg: null,
    });
    setGraveCollapsed('mine', false);
    mount();
    const head = holder.querySelector<HTMLElement>('.grave-head')!;
    assert.equal(head.getAttribute('aria-expanded'), 'true');
    head.focus();
    head.click();
    const next = holder.querySelector<HTMLElement>('.grave-head')!;
    assert.notEqual(next, head, '用例前提：区头节点确实被换掉了');
    assert.equal(next.getAttribute('aria-expanded'), 'false');
    assert.equal(document.activeElement, next, '折叠后焦点掉出了区头');
  });
});
