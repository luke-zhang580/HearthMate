/**
 * r7-ui-b · 竞技场页（模块级用例，不起主窗入口）：
 *   · IR2-G-24：模式未定是「自动（首局后确定）」，不是警告；已选张数不复述下拉里的统计口径；
 *     参考榜按回落口径显示并注明「首局后自动校正」；
 *   · IR2-E-39：参考榜「拉取中」不同时给「重试」、持续 20 s 仍没表才补（r8）；只跳设置行的按钮写「去设置」；
 *   · IR2-E-40：已结束的轮次默认折叠成一行摘要，点「选牌 N 张」才铺开卡图行。
 *
 * 文案字典按键名回显（断言直接比键）。appArena 是模块级单例：每条用例换一个轮次 id，
 * maybeRefetchArena 每次都自增修订号，指纹必变、必重画。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { flush } from './fixtures/entry';

type Doc = DomContext['document'];

interface ArenaModule {
  initAppArena(host: Record<string, unknown>): void;
  maybeRefetchArena(force?: boolean): Promise<void>;
}

interface CardRowModule {
  buildCardRow(
    style: { rowClass: string; premiumNameTitle: (n: string, q: string) => string },
    opts: Record<string, unknown>,
  ): HTMLElement;
}

/** 键名即文案 */
const KEYS = new Proxy({} as Record<string, string>, {
  get: (_t, key: string) => (key === 'cloud.wr' ? '{n}%' : key),
});

const REF_CARD = {
  cardId: 'EX1_002',
  name: '火球术',
  cost: 4,
  klass: 'MAGE',
  wr: 54,
  wrKind: 'deck' as const,
  n: 2400,
  offeredN: 9800,
  pickRate: 48,
};

const PICKS = [
  { cardId: 'CS2_029', name: '火球术', cost: 4, wr: 55.2, wrKind: 'deck', n: 1234 },
  { cardId: 'CS2_023', name: '奥术智慧', cost: 3, wr: 51.0, wrKind: 'deck', n: 999 },
];

function run(patch: Record<string, unknown>): Record<string, unknown> {
  return {
    id: 'r1',
    done: false,
    wins: 3,
    losses: 1,
    picks: [],
    deck: [],
    heroCardId: 'HERO_08',
    startTs: Date.UTC(2026, 0, 1),
    ...patch,
  };
}

function arenaState(patch: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    lang: 'zh-CN',
    i18n: KEYS,
    settings: { memoryReaderEnabled: true, cloudStatsEnabled: true },
    game: { inGame: false },
    hs: {},
    cloud: {},
    ...patch,
  };
}

async function setupArena(
  doc: Doc,
  state: Record<string, unknown>,
  runs: Record<string, unknown>[],
): Promise<ArenaModule> {
  const ctx = await importRenderer<{ initSharedState(g: () => unknown): void }>(
    'shared/context.js',
  );
  ctx.initSharedState(() => state);
  const cardRow = await importRenderer<CardRowModule>('shared/cardRow.js');
  const arena = await importRenderer<ArenaModule>('appArena.js');
  arena.initAppArena({
    $: (sel: string) => doc.querySelector(sel),
    api: { getArenaRuns: () => Promise.resolve(runs) },
    mkDeckRow: (opts: Record<string, unknown>) =>
      cardRow.buildCardRow({ rowClass: 'deck-row', premiumNameTitle: (n: string) => n }, opts),
    reconcileMainCardPop: () => {},
  });
  return arena;
}

const text = (el: Element | null | undefined): string => (el?.textContent ?? '').trim();

test('IR2-G-24：模式未定显示「自动（首局后确定）」且无警告；已选张数不复述口径；参考榜注明回落口径', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, arenaState(), [
      run({
        id: 'g24',
        mode: undefined,
        statsMode: 'underground',
        picks: PICKS,
        refCards: [REF_CARD],
      }),
    ]);
    await arena.maybeRefetchArena(true);
    const card = doc.querySelector('[data-run-id="g24"]') as HTMLElement | null;
    assert.ok(card, '进行中的轮次没画出来');
    const wrap = card.querySelector('.arena-mode-wrap') as HTMLElement | null;
    assert.ok(wrap);
    assert.equal(wrap.classList.contains('warn'), false, '会自己确定的状态被画成警告');
    assert.equal(wrap.querySelector('use[href="#i-warn-f"]'), null);
    assert.equal(text(wrap.querySelector('.arena-mode-label')), 'arena.mode.label');
    const select = wrap.querySelector('.arena-mode-select') as unknown as {
      value: string;
      options: ArrayLike<{ textContent: string | null; value: string; selected: boolean }>;
    };
    assert.equal(select.options[0]!.value, '');
    assert.equal(select.options[0]!.textContent, 'arena.mode.auto');
    // 门禁第 2 轮红在这里：占位项是在两个真实选项之后才 prepend 的——插入第一个真实选项时 <select>
    // 还没有选中项，按 HTML selectedness 算法自动选中了「普通」，再插入预选的占位项就成了两个选中项、
    // 留后一个，下拉显示「普通」。占位项改为最先插入（appArena.mkArenaDraftMeta）
    assert.equal(select.options[0]!.selected, true, '「自动」占位项没被选中');
    assert.equal(select.value, '', '下拉当前值不是「自动」');
    assert.equal(
      text(card.querySelector('.arena-picked')),
      'arena.picked',
      '已选张数又复述了统计口径',
    );
    const notes = [...card.querySelectorAll('.arena-ref-body .note')].map(text);
    assert.ok(
      notes.includes('arena.ref.autoModeNote'),
      `参考榜没注明回落口径：${notes.join(' | ')}`,
    );
    assert.ok(card.querySelector('.arena-ref-list .hm-cardrow'), '回落口径下参考榜照常显示');
  });
});

test('IR2-E-39：参考榜「拉取中」不给「重试」；云统计关着时按钮写「去设置」', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, arenaState(), [run({ id: 'e39a', mode: 'normal' })]);
    await arena.maybeRefetchArena(true);
    const note = doc.querySelector(
      '[data-run-id="e39a"] .arena-ref-body .note',
    ) as HTMLElement | null;
    assert.ok(note);
    assert.equal(text(note.querySelector('span')), 'arena.refEmpty.loading');
    assert.equal(note.querySelector('button'), null, '拉取中同时给「重试」');
  });
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(
      doc,
      arenaState({ settings: { memoryReaderEnabled: true, cloudStatsEnabled: false } }),
      [run({ id: 'e39b', mode: 'normal' })],
    );
    await arena.maybeRefetchArena(true);
    const btn = doc.querySelector('[data-run-id="e39b"] .arena-ref-body .note button');
    assert.equal(text(btn), 'act.goSettings', '只跳设置行的按钮写成了「重新启用」');
  });
});

test('IR2-E-40：已结束的轮次默认折叠成一行摘要，点「选牌 N 张」展开 / 收起；进行中的照常展开', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, arenaState(), [
      run({ id: 'e40-live', mode: 'normal', picks: PICKS }),
      run({ id: 'e40-done', done: true, mode: 'normal', wins: 5, losses: 3, picks: PICKS }),
    ]);
    await arena.maybeRefetchArena(true);
    const rows = (id: string): number =>
      doc.querySelectorAll(`[data-run-id="${id}"] .arena-picks .hm-cardrow`).length;
    assert.equal(rows('e40-live'), PICKS.length, '进行中的轮次也被折叠了');
    assert.equal(rows('e40-done'), 0, '已结束的轮次仍整段展开');
    const toggle = (): HTMLElement =>
      doc.querySelector('[data-run-id="e40-done"] .arena-picks-toggle') as HTMLElement;
    assert.ok(toggle(), '缺「选牌 N 张」开关');
    assert.equal(toggle().getAttribute('aria-expanded'), 'false');
    assert.ok(
      doc.querySelector('[data-run-id="e40-done"] .arena-run-record .pill'),
      '摘要行缺战绩',
    );
    toggle().click();
    assert.equal(rows('e40-done'), PICKS.length, '点开后选牌没铺开');
    assert.equal(toggle().getAttribute('aria-expanded'), 'true');
    toggle().click();
    assert.equal(rows('e40-done'), 0, '再点一次没收起');
  });
});

test('NEW-ui-css-03（r8-ui）：选牌行悬停看全名可靠——卡名截断才出全名 tip，整行键值表以全名为标题并带胜率 / 评分（窄宽下胜率数字收进这里）', async () => {
  const longPicks = [
    {
      cardId: 'R8_PICK_1',
      name: 'Frostbitten Freebooter',
      cost: 4,
      wr: 55.2,
      wrKind: 'deck',
      n: 1234,
      rankScore: 51.5,
    },
    { cardId: 'R8_PICK_2', name: 'Cathedral of Atonement', cost: 3, rankScore: 48 },
  ];
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, arenaState(), [
      run({ id: 'r8-css03', mode: 'normal', picks: longPicks }),
    ]);
    await arena.maybeRefetchArena(true);
    const rows = [
      ...doc.querySelectorAll(
        '[data-run-id="r8-css03"] .arena-picks:not(.arena-ref-list) .hm-cardrow',
      ),
    ] as unknown as HTMLElement[];
    assert.equal(rows.length, longPicks.length, '选牌行没画全');
    rows.forEach((row, i) => {
      const pick = longPicks[i]!;
      const name = row.querySelector('.name') as HTMLElement | null;
      assert.ok(name, '选牌行缺 .name');
      assert.equal(name.getAttribute('data-tip'), pick.name, '卡名 tip 不是全名');
      assert.ok(name.hasAttribute('data-tip-overflow'), '卡名 tip 应只在截断时出（D2-28）');
      // 悬停卡名以外的地方（宝石 / 评分 / 胜率形状）：整行键值表，标题就是全名
      assert.equal(row.getAttribute('data-tip-title'), pick.name, '整行悬停标题不是全名');
      const kv = JSON.parse(row.getAttribute('data-tip-kv') ?? '[]') as [string, string][];
      const score = pick.rankScore.toFixed(1);
      assert.ok(
        kv.some(([k, v]) => k === 'arena.scoreLabel' && v === score),
        `键值表缺评分：${JSON.stringify(kv)}`,
      );
      const wr = pick.wr;
      if (wr != null) {
        // 内容区 ≤949 时胜率格只留形状（main.css），数字要在悬停里拿得到
        const pct = `${Math.round(wr)}%`;
        assert.ok(
          kv.some(([k, v]) => k === 'arena.refDeckWr' && v === pct),
          `键值表缺胜率：${JSON.stringify(kv)}`,
        );
        assert.equal(
          text(row.querySelector('.pct')),
          pct,
          '胜率数字不该从 DOM 里拿掉（读屏仍要读）',
        );
      }
    });
  });
});

test('IR2-E-39（r8）：参考榜「拉取中」持续 20 s 仍没表才补「重试」；点了从头计时；拿到表后清掉', async () => {
  // appArena.ARENA_REF_RETRY_AFTER_MS = 20 s；用 Date.now 偏移模拟时间流逝，任一次重画都按新时刻判
  const realNow = Date.now;
  let offset = 0;
  Date.now = () => realNow() + offset;
  try {
    await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
      const runs = [run({ id: 'e39-stall', mode: 'normal' })];
      const arena = await setupArena(doc, arenaState(), runs);
      const note = (): HTMLElement | null =>
        doc.querySelector('[data-run-id="e39-stall"] .arena-ref-body .note') as HTMLElement | null;
      await arena.maybeRefetchArena(true);
      assert.equal(text(note()?.querySelector('span')), 'arena.refEmpty.loading');
      assert.equal(note()?.querySelector('button') ?? null, null, '刚进入「拉取中」就给了重试');
      // 19 s：仍不给
      offset = 19_000;
      await arena.maybeRefetchArena(true);
      assert.equal(note()?.querySelector('button') ?? null, null, '未到 20 s 就给了重试');
      // 21 s：拉取卡住、宿主又没置降级——补「重试」（修前永远不给）
      offset = 21_000;
      await arena.maybeRefetchArena(true);
      const btn = note()?.querySelector('button') as HTMLElement | null | undefined;
      assert.equal(text(btn), 'act.retry', '拉取中超过 20 s 仍没有手动重试的出口');
      assert.equal(
        text(note()?.querySelector('span')),
        'arena.refEmpty.loading',
        '文案应仍是拉取中',
      );
      // 点「重试」：重新拉取并从头计时（刚点完不该又挂着「重试」）
      btn!.click();
      await flush();
      assert.equal(note()?.querySelector('button') ?? null, null, '点重试后没有重新计时');
      // 表到了：参考榜铺开，超时记录清掉；之后表又没了也从头计时
      runs[0] = run({ id: 'e39-stall', mode: 'normal', refCards: [REF_CARD] });
      await arena.maybeRefetchArena(true);
      assert.ok(doc.querySelector('[data-run-id="e39-stall"] .arena-ref-list .hm-cardrow'));
      offset = 60_000;
      runs[0] = run({ id: 'e39-stall', mode: 'normal' });
      await arena.maybeRefetchArena(true);
      assert.equal(note()?.querySelector('button') ?? null, null, '拿到过表之后仍沿用旧的超时起点');
    });
  } finally {
    Date.now = realNow;
  }
});
