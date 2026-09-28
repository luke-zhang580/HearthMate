/**
 * 竞技场行内统计（docs/12 §3 U9）。
 *
 * 旧形态：候选行只有 ▲●▼ 与几个百分比，样本量与协同全压在 tooltip 的键值表里；
 * 参考榜更极端，页面上只有一个胜率数字——鼠标不悬停就判断不了这个胜率可不可信。
 * 这里锁住「上行内」的结果：样本跟着胜率走、协同以 chip 出现在卡名后、
 * 参考榜按两行行给出带标签的 mini stat；tooltip 里仍保留全量键值表作为详情。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

type Doc = DomContext['document'];

interface ArenaModule {
  initAppArena(host: Record<string, unknown>): void;
  renderArena(): void;
  maybeRefetchArena(force?: boolean): Promise<void>;
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

interface CardRowModule {
  buildCardRow(
    style: { rowClass: string; premiumNameTitle: (n: string, q: string) => string },
    opts: Record<string, unknown>,
  ): HTMLElement;
}

/** 与 app.ts 的 DECK_ROW_STYLE 同形（主窗卡牌行） */
const ROW_STYLE = { rowClass: 'deck-row', premiumNameTitle: (n: string) => n };

/** 一份进行中的轮次；refCards / offer 由各用例填 */
function run(patch: Record<string, unknown>): Record<string, unknown> {
  return {
    id: 'r1',
    done: false,
    wins: 3,
    losses: 1,
    picks: [],
    deck: [],
    heroClass: 'MAGE',
    startTs: Date.UTC(2026, 0, 1),
    startedAt: Date.UTC(2026, 0, 1),
    ...patch,
  };
}

const I18N = new Proxy({} as Record<string, string>, {
  get: (_t, key: string) =>
    key === 'cloud.wr' ? '{n}%' : key === 'meta.sampleN' ? '样本 {n}' : key,
});

const OFFER_CARD = {
  cardId: 'EX1_001',
  name: '寒冰箭',
  cost: 2,
  wr: 56.4,
  wrKind: 'deck' as const,
  n: 12345,
  pickRate: 62,
  pickRateHighWins: 71,
  deckImpact: 1.25,
  synergies: ['beast', 'spell'],
};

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
  wrLowerBound: 52,
};

async function setupArena(
  doc: Doc,
  state: Record<string, unknown>,
  runs: Record<string, unknown>[],
): Promise<ArenaModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => state);
  const cardRow = await importRenderer<CardRowModule>('shared/cardRow.js');
  const arena = await importRenderer<ArenaModule>('appArena.js');
  arena.initAppArena({
    $: (sel: string) => doc.querySelector(sel),
    api: { getArenaRuns: () => Promise.resolve(runs) },
    mkDeckRow: (opts: Record<string, unknown>) => cardRow.buildCardRow(ROW_STYLE, opts),
    reconcileMainCardPop: () => {},
  });
  return arena;
}

function baseState(patch: Record<string, unknown>): Record<string, unknown> {
  return {
    lang: 'zh-CN',
    i18n: I18N,
    settings: { memoryReaderEnabled: true, cloudStatsEnabled: true },
    game: { inGame: false },
    hs: {},
    cloud: {},
    ...patch,
  };
}

const statTexts = (root: HTMLElement): string[] =>
  [...root.querySelectorAll('.arena-offer-stat')].map((el) =>
    (el as HTMLElement).textContent!.replace(/\s+/g, ' ').trim(),
  );

test('候选行：样本量作为胜率的尾注上行内，协同以 chip 跟在卡名后（U9）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(
      doc,
      baseState({ hs: { arenaOffer: { cards: [OFFER_CARD], runId: 'r1' } } }),
      [run({})],
    );
    await arena.maybeRefetchArena(true);

    const row = doc.querySelector('.arena-offer-list .hm-cardrow') as HTMLElement | null;
    assert.ok(row, '候选行没画出来');
    const stats = statTexts(row);
    // 四格 mini stat 仍在，且胜率那格多了样本尾注（12345 → 12.3k）
    assert.ok(
      stats.some((s) => s.includes('arena.refDeckWr') && s.includes('12.3k')),
      `样本量没上行内：${stats.join(' | ')}`,
    );
    assert.ok(
      stats.some((s) => s.includes('arena.offerPickRateLabel')),
      '选取率缺席',
    );
    assert.ok(
      stats.some((s) => s.includes('arena.offerPickRateHighLabel')),
      '6+ 胜选取率缺席',
    );
    // 协同 chip 在卡名那一行，不在 tooltip 里
    const synergy = row.querySelector('.arena-offer-synergy') as HTMLElement | null;
    assert.ok(synergy, '协同没上行内');
    assert.match(synergy.textContent ?? '', /\+1$/, '多个协同折成 +N');
    // 详情仍留在 tooltip（行内只给摘要）
    assert.ok(row.getAttribute('data-tip-kv'), 'tooltip 键值表不该被删掉');
  });
});

test('候选行：没有样本量时不凭空画尾注', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(
      doc,
      baseState({
        hs: {
          arenaOffer: { cards: [{ ...OFFER_CARD, n: undefined, synergies: [] }], runId: 'r1' },
        },
      }),
      [run({})],
    );
    await arena.maybeRefetchArena(true);
    const row = doc.querySelector('.arena-offer-list .hm-cardrow') as HTMLElement;
    assert.equal(row.querySelectorAll('.arena-stat-n').length, 0);
    assert.equal(row.querySelectorAll('.arena-offer-synergy').length, 0);
  });
});

test('参考榜：样本 / 选取率 / 提供样本改为带标签的行内 mini stat（U9）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, baseState({}), [run({ refCards: [REF_CARD] })]);
    await arena.maybeRefetchArena(true);

    const row = doc.querySelector('.arena-ref-list .hm-cardrow') as HTMLElement | null;
    assert.ok(row, '参考榜没画出来');
    assert.ok(row.classList.contains('two-line'), '参考榜行改为两行形态');
    const stats = statTexts(row);
    assert.ok(
      stats.some((s) => s.startsWith('arena.sampleLabel') && s.includes('2.4k')),
      `样本没上行内：${stats.join(' | ')}`,
    );
    assert.ok(
      stats.some((s) => s.startsWith('arena.refPickRate') && s.includes('48%')),
      `选取率没上行内：${stats.join(' | ')}`,
    );
    assert.ok(
      stats.some((s) => s.startsWith('arena.offeredLabel') && s.includes('9.8k')),
      `提供样本没上行内：${stats.join(' | ')}`,
    );
    // 胜率仍在第一行的 .pct 槽
    assert.match(row.querySelector('.pct')!.textContent ?? '', /54%/);
  });
});

test('竞技场 run header：英雄使用 32px tile，缺图或加载失败保留安全占位', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, window }) => {
    const arena = await setupArena(doc, baseState({}), [
      run({ id: 'with-art', heroCardId: 'HERO_08', heroName: '吉安娜' }),
      run({ id: 'without-art', heroCardId: undefined, heroName: '未知英雄' }),
    ]);
    await arena.maybeRefetchArena(true);

    const withArt = doc.querySelector(
      '[data-run-id="with-art"] .arena-run-hero-tile',
    ) as HTMLElement;
    const withoutArt = doc.querySelector(
      '[data-run-id="without-art"] .arena-run-hero-tile',
    ) as HTMLElement;
    assert.ok(withArt.querySelector('use[href="#i-arena"]'), 'tile 缺安全占位图标');
    assert.ok(withArt.querySelector('img'), '有 heroCardId 时应尝试卡图');
    assert.equal(withoutArt.querySelector('img'), null, '无卡图 id 时不得生成坏 src');
    assert.ok(withoutArt.querySelector('use[href="#i-arena"]'));

    for (let i = 0; i < 3 && withArt.querySelector('img'); i += 1) {
      withArt.querySelector('img')!.dispatchEvent(new window.Event('error'));
    }
    assert.equal(withArt.querySelector('img'), null, '回退链耗尽后应移除坏图');
    assert.ok(withArt.querySelector('use[href="#i-arena"]'), '坏图后占位图标不得被移除');
  });
});

test('历史轮次每一抓：tooltip 的样本行读宿主产出的 n（C2-07，旧实现读从不产出的 wrN）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, baseState({}), [
      run({
        id: 'done-run',
        done: true,
        picks: [{ cardId: 'CS2_029', name: '火球术', cost: 4, wr: 55.2, wrKind: 'deck', n: 1234 }],
      }),
    ]);
    await arena.maybeRefetchArena(true);
    // IR2-E-40：已结束的轮次默认折叠，先点「选牌 N 张」展开
    (doc.querySelector('[data-run-id="done-run"] .arena-picks-toggle') as HTMLElement).click();
    const row = doc.querySelector(
      '[data-run-id="done-run"] .arena-picks .hm-cardrow',
    ) as HTMLElement | null;
    assert.ok(row, '历史轮次的选牌行没画出来');
    const kv = JSON.parse(row.getAttribute('data-tip-kv') ?? '[]') as [string, string][];
    assert.deepEqual(
      kv.find(([k]) => k === 'arena.sampleLabel'),
      ['arena.sampleLabel', '1234'],
      `样本行缺席：${JSON.stringify(kv)}`,
    );
  });
});

test('轮次 W-L 胶囊按赛制判色：普通满 5 胜 ok、3-2 不标红；地下 ≥7 ok、结束且 ≤3 标红（B3-14 / D-15）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, baseState({}), [
      run({ id: 'n-5-0', done: true, format: 'normal', wins: 5, losses: 0 }),
      run({ id: 'n-3-2', done: true, format: 'normal', wins: 3, losses: 2 }),
      run({ id: 'n-1-2', done: true, format: 'normal', wins: 1, losses: 2 }),
      run({ id: 'u-7-3', done: true, format: 'underground', wins: 7, losses: 3 }),
      run({ id: 'u-3-3', done: true, format: 'underground', wins: 3, losses: 3 }),
      // 旧宿主没给 format：mode 缺省时按战绩推断（>5 胜或 >2 负只可能是 12 胜赛制）
      run({ id: 'legacy-9-3', done: true, wins: 9, losses: 3 }),
    ]);
    await arena.maybeRefetchArena(true);
    const pill = (id: string) =>
      (doc.querySelector(`[data-run-id="${id}"] .arena-run-record .pill`) as HTMLElement).className;
    assert.match(pill('n-5-0'), /\bok\b/, '普通竞技场满 5 胜要标 ok');
    assert.doesNotMatch(pill('n-3-2'), /\berr\b/, '普通 3-2 不是差成绩');
    assert.match(pill('n-1-2'), /\berr\b/);
    assert.match(pill('u-7-3'), /\bok\b/);
    assert.match(pill('u-3-3'), /\berr\b/);
    assert.match(pill('legacy-9-3'), /\bok\b/);
  });
});

test('赛季摘要按普通 / 地下分列（B3-14 / D-15）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const season = {
      games: 5,
      wins: 20,
      losses: 11,
      highWins: 1,
      startTs: 0,
      normal: { games: 3, wins: 8, losses: 5, avgWins: 2.7, highWins: 1 },
      underground: { games: 2, wins: 12, losses: 6, avgWins: 6, highWins: 1 },
    };
    const arena = await setupArena(doc, baseState({ hs: { arenaSeason: season } }), [
      run({ id: 'r1', done: true, format: 'normal', wins: 5, losses: 0 }),
    ]);
    await arena.maybeRefetchArena(true);
    const host = doc.getElementById('arena-season-host') as HTMLElement;
    const rows = host.querySelectorAll('.arena-season.metric-row');
    assert.equal(rows.length, 2, '两种赛制各一行');
    const text = host.textContent ?? '';
    assert.ok(text.includes('arena.seasonMode.normal'), text);
    assert.ok(text.includes('arena.seasonMode.underground'), text);
    // 普通那一行的「高胜」是满 5 胜，不是只有地下才够得着的 10+
    assert.ok(
      (rows[0] as HTMLElement).textContent!.includes('arena.seasonPerfectLabel'),
      (rows[0] as HTMLElement).textContent!,
    );
    assert.ok((rows[1] as HTMLElement).textContent!.includes('arena.seasonHighWinsLabel'));
  });
});

/* ───────── WP-4D（F1-06）：传说组整组分 / 地下竞技场重抽参考 ───────── */

test('传说组父卡：整组分以 chip 跟在卡名后，只有部分组员有数据时写明 m/n；键值表列出均分 / 最低（F1-06 a）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const parent = {
      ...OFFER_CARD,
      cardId: 'LEG_B',
      synergies: [],
      packageAvg: 57,
      packageMin: 56,
      packageSize: 3,
      packageScored: 2,
    };
    const child = { ...OFFER_CARD, cardId: 'B_1', synergies: [], isPackageCard: true };
    const arena = await setupArena(
      doc,
      baseState({ hs: { arenaOffer: { cards: [parent, child], runId: 'r1' } } }),
      [run({})],
    );
    await arena.maybeRefetchArena(true);
    const rows = [...doc.querySelectorAll('.arena-offer-list .hm-cardrow')] as HTMLElement[];
    assert.equal(rows.length, 2);
    const chip = rows[0]!.querySelector('.arena-offer-group') as HTMLElement | null;
    assert.ok(chip, '父卡缺整组分 chip');
    assert.equal(chip.textContent, 'arena.packageScore · 2/3');
    assert.equal(chip.getAttribute('data-tip'), 'arena.packageTip');
    assert.equal(rows[1]!.querySelector('.arena-offer-group'), null, '子卡不挂整组分');
    const kv = JSON.parse(rows[0]!.getAttribute('data-tip-kv') ?? '[]') as [string, string][];
    assert.deepEqual(
      kv.find(([k]) => k === 'arena.packageAvgLabel'),
      ['arena.packageAvgLabel', '57.0'],
    );
    assert.deepEqual(
      kv.find(([k]) => k === 'arena.packageMinLabel'),
      ['arena.packageMinLabel', '56.0'],
    );
  });
});

test('重抽参考：进行中轮次重抽时按分从低到高列出整副，最低的几张挂「可考虑替换」徽章（F1-06 b）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arenaRedraft = {
      runId: 'r1',
      replaceN: 5,
      statsMode: 'underground',
      statsContext: 'global',
      cards: [
        {
          cardId: 'W1',
          name: '弱卡一',
          cost: 2,
          count: 2,
          score: 41,
          wr: 41,
          n: 5000,
          replaceCount: 2,
        },
        {
          cardId: 'W2',
          name: '弱卡二',
          cost: 3,
          count: 2,
          score: 42,
          wr: 42,
          n: 5000,
          replaceCount: 1,
        },
        { cardId: 'S1', name: '强卡', cost: 4, count: 1, score: 60, wr: 60, n: 5000 },
        { cardId: 'ND', name: '无数据', cost: 1, count: 1 },
      ],
    };
    const arena = await setupArena(doc, baseState({ hs: { arenaRedraft } }), [
      run({ id: 'r1', redrafting: true }),
      run({ id: 'other' }),
    ]);
    await arena.maybeRefetchArena(true);

    const panel = doc.querySelector('[data-run-id="r1"] .arena-redraft') as HTMLElement | null;
    assert.ok(panel, '重抽中的轮次缺重抽参考');
    assert.equal(
      doc.querySelector('[data-run-id="other"] .arena-redraft'),
      null,
      '只挂在所属轮次上',
    );
    assert.ok((panel.textContent ?? '').includes('arena.redraftSub'), '缺「仅供参考」注记');
    const rows = [...panel.querySelectorAll('.hm-cardrow[data-redraft-card]')] as HTMLElement[];
    assert.deepEqual(
      rows.map((r) => r.querySelector('.name')?.textContent),
      ['弱卡一', '弱卡二', '强卡', '无数据'],
      '保持宿主给的从低到高顺序',
    );
    const badge = (r: HTMLElement): string =>
      (r.querySelector('.badge.warn') as HTMLElement | null)?.textContent ?? '';
    // 两份都标：只说「可考虑替换 N 张」；两份只标一份同样写张数；单张写「可考虑替换」
    assert.equal(badge(rows[0]!), 'arena.redraftReplaceN');
    assert.equal(badge(rows[1]!), 'arena.redraftReplaceN');
    assert.equal(badge(rows[2]!), '', '没标的牌不挂徽章');
    assert.ok(rows[0]!.classList.contains('arena-redraft-replace'));
    assert.ok(!rows[2]!.classList.contains('arena-redraft-replace'));
    // 无数据：评分格写「无数据」，不下伪分
    assert.ok(
      statTexts(rows[3]!).some((t) => t.includes('arena.redraftNoScore')),
      statTexts(rows[3]!).join(' | '),
    );
    const kv = JSON.parse(rows[0]!.getAttribute('data-tip-kv') ?? '[]') as [string, string][];
    assert.deepEqual(
      kv.find(([k]) => k === 'arena.redraftReplace'),
      ['arena.redraftReplace', 'arena.redraftTip'],
      '提示里写明只按云端胜率、由玩家自行判断',
    );
  });
});

test('D1-07：「选牌参考」折叠头与轮次模式下拉在整块重建后仍持有焦点', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, baseState({}), [run({ id: 'r1', refCards: [REF_CARD] })]);
    await arena.maybeRefetchArena(true);
    const head = (): HTMLElement =>
      doc.querySelector('[data-focus-key="arena:ref"]') as unknown as HTMLElement;
    assert.ok(head(), '折叠头要带 data-focus-key');
    const old = head();
    old.focus();
    old.click();
    assert.notEqual(head(), old, '用例前提：折叠会整块重建');
    assert.equal(doc.activeElement, head(), '折叠后焦点掉回 <body>');

    const mode = (): HTMLElement =>
      doc.querySelector('[data-focus-key="arena:mode:r1"]') as unknown as HTMLElement;
    assert.ok(mode(), '模式下拉要带 data-focus-key');
    const oldMode = mode();
    oldMode.focus();
    await arena.maybeRefetchArena(true);
    assert.notEqual(mode(), oldMode, '用例前提：改值后的回刷会整块重建');
    assert.equal(doc.activeElement, mode());
  });
});

test('IR2-I-08：并入牌库类按份数并进牌表（只写一行出处说明、不重复列卡），其余备牌区按主人分组列在牌表下方', async () => {
  // 宿主口径（用户裁决）：贝阿特丽克丝的 10 张并入随从已按份数并进 `picks`；`sideboards` 里的并入类条目
  // 只供写出处说明。旧口径把并入类也画成一组卡行（与牌表重复），且门禁红在已结束轮次默认折叠
  //（IR2-E-40）之后备牌区根本没画出来——这里先点开「选牌 N 张」
  const mini = { cardId: 'M1', name: '小随从', cost: 2 };
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, baseState({}), [
      run({
        id: 'sb-run',
        done: true,
        deck: [
          { cardId: 'ETC_080', count: 1 },
          { cardId: 'JAIL_397', count: 1 },
        ],
        picks: [
          { cardId: 'ETC_080', name: '乐队经理', cost: 3 },
          { cardId: 'JAIL_397', name: '贝阿特丽克丝', cost: 5 },
          ...Array.from({ length: 10 }, () => ({ ...mini })),
        ],
        sideboards: [
          {
            ownerCardId: 'ETC_080',
            ownerName: '乐队经理',
            cardId: 'B1',
            name: '鼓手',
            cost: 2,
            count: 1,
          },
          {
            ownerCardId: 'ETC_080',
            ownerName: '乐队经理',
            cardId: 'B2',
            name: '吉他手',
            cost: 3,
            count: 1,
          },
          {
            ownerCardId: 'ETC_080',
            ownerName: '乐队经理',
            cardId: 'B3',
            name: '主唱',
            cost: 4,
            count: 1,
          },
          {
            ownerCardId: 'JAIL_397',
            ownerName: '贝阿特丽克丝',
            cardId: 'M1',
            name: '小随从',
            cost: 2,
            count: 1,
            mergeCopies: 10,
          },
        ],
      }),
    ]);
    await arena.maybeRefetchArena(true);
    const card = (): HTMLElement => doc.querySelector('[data-run-id="sb-run"]') as HTMLElement;
    const toggle = card().querySelector('.arena-picks-toggle') as HTMLElement | null;
    assert.ok(toggle, '已结束的轮次默认折叠，得有「选牌 N 张」开关');
    toggle.click();
    const pickRows = [...card().querySelectorAll('.arena-picks:not(.arena-sideboard) .hm-cardrow')];
    assert.equal(pickRows.length, 12, '牌表 = 两张主人 + 并入的 10 张');
    assert.equal(
      pickRows.filter((r) => /小随从/.test(r.textContent ?? '')).length,
      10,
      '并入的 10 张在牌表里',
    );
    const groups = [...card().querySelectorAll('.arena-sideboard')];
    assert.equal(groups.length, 1, '只有不进牌库的 E.T.C. 乐队单列一组；并入类不再重复列卡');
    assert.equal(card().querySelectorAll('.arena-sideboard-title').length, 1);
    assert.equal(groups[0]!.querySelectorAll('.hm-cardrow').length, 3, 'E.T.C. 的乐队三张都在');
    assert.doesNotMatch(groups[0]!.textContent ?? '', /小随从/, '并入随从不出现在备牌区分组里');
    const notes = [...card().querySelectorAll('.arena-sideboard-merge')];
    assert.equal(notes.length, 1, '并入类只写一行出处说明');
    assert.match(notes[0]!.textContent ?? '', /arena\.sideboardMerge/);
  });
});

test('IR2-E-19：选牌行与三选一候选的宝石按宿主 rarity 着色（传说 r-legendary），缺省时不拼 r- 类', async () => {
  // 修前宿主 ArenaOfferCard 没有 rarity，渲染层也不读：26 张选牌与三张候选的宝石一律普通卡灰底，传说无星标
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(
      doc,
      baseState({
        hs: {
          arenaOffer: {
            cards: [
              { ...OFFER_CARD, cardId: 'E19_OFFER_LEG', rarity: 'LEGENDARY' },
              { ...OFFER_CARD, cardId: 'E19_OFFER_EPIC', rarity: 'EPIC' },
              { ...OFFER_CARD, cardId: 'E19_OFFER_NONE' },
            ],
            source: 'memory',
          },
        },
      }),
      [
        run({ id: 'e19-live' }),
        run({
          id: 'e19-done',
          done: true,
          startTs: Date.UTC(2025, 11, 1),
          picks: [
            { cardId: 'E19_PICK_LEG', name: '传说', cost: 8, rarity: 'LEGENDARY' },
            { cardId: 'E19_PICK_RARE', name: '稀有', cost: 3, rarity: 'RARE' },
            { cardId: 'E19_PICK_NONE', name: '未知', cost: 2 },
          ],
        }),
      ],
    );
    await arena.maybeRefetchArena(true);
    const gemClasses = (cardId: string): string[] => {
      const gem = doc.querySelector(`[data-card-id="${cardId}"] .gem`) as HTMLElement | null;
      assert.ok(gem, `${cardId} 的宝石没画出来`);
      return [...gem.classList];
    };
    const rarityOf = (cardId: string): string[] =>
      gemClasses(cardId).filter((c) => c.startsWith('r-'));

    assert.deepEqual(rarityOf('E19_OFFER_LEG'), ['r-legendary'], '三选一候选：传说');
    assert.deepEqual(rarityOf('E19_OFFER_EPIC'), ['r-epic'], '三选一候选：史诗');
    assert.deepEqual(rarityOf('E19_OFFER_NONE'), [], '缺省稀有度不拼 r- 类');

    // 已结束的轮次默认折叠（IR2-E-40），先展开
    (doc.querySelector('[data-run-id="e19-done"] .arena-picks-toggle') as HTMLElement).click();
    assert.deepEqual(rarityOf('E19_PICK_LEG'), ['r-legendary'], '选牌行：传说');
    assert.deepEqual(rarityOf('E19_PICK_RARE'), ['r-rare'], '选牌行：稀有');
    assert.deepEqual(rarityOf('E19_PICK_NONE'), []);
  });
});

test('NEW-core-data-03：贝阿特丽克丝轮次的「选牌（N）」/「已选 N 张」取牌表行数（含并入的 10 张），与牌表、曲线同口径', async () => {
  // 宿主口径（IR2-I-08）：`deck` 是并入前的主牌区（这里 2 张），`picks` 已按份数并入 10 张（12 行）。
  // 旧实现标题取 `deck` 合计：写 2（真实轮次 30），下方牌表与法力曲线却是 12（40）
  const i18n = new Proxy({} as Record<string, string>, {
    get: (_t, key: string) =>
      key === 'arena.picks' ? 'P{n}' : key === 'arena.picked' ? 'K{n}' : key,
  });
  const mini = { cardId: 'M1', name: '小随从', cost: 2 };
  const beatrix = (patch: Record<string, unknown>): Record<string, unknown> =>
    run({
      deck: [
        { cardId: 'JAIL_397', count: 1 },
        { cardId: 'CS2_029', count: 1 },
      ],
      picks: [
        { cardId: 'JAIL_397', name: '贝阿特丽克丝', cost: 5 },
        { cardId: 'CS2_029', name: '火球术', cost: 4 },
        ...Array.from({ length: 10 }, () => ({ ...mini })),
      ],
      sideboards: [
        {
          ownerCardId: 'JAIL_397',
          ownerName: '贝阿特丽克丝',
          cardId: 'M1',
          name: '小随从',
          cost: 2,
          count: 1,
          mergeCopies: 10,
        },
      ],
      ...patch,
    });
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const arena = await setupArena(doc, baseState({ i18n }), [
      beatrix({ id: 'bx-live' }),
      beatrix({ id: 'bx-done', done: true, startTs: Date.UTC(2025, 11, 1) }),
    ]);
    await arena.maybeRefetchArena(true);
    const live = doc.querySelector('[data-run-id="bx-live"]') as HTMLElement;
    assert.equal(
      live.querySelector('.arena-picked')?.textContent,
      'K12',
      '已选张数 = 牌表行数（旧口径取 deck 合计）',
    );
    assert.equal(live.querySelector('.arena-picks-title')?.textContent?.trim(), 'P12');
    assert.equal(
      live.querySelectorAll('.arena-picks:not(.arena-sideboard) .hm-cardrow').length,
      12,
      '前提：牌表 12 行',
    );
    const done = doc.querySelector('[data-run-id="bx-done"]') as HTMLElement;
    assert.match(
      done.querySelector('.arena-picks-toggle')?.textContent ?? '',
      /P12/,
      '已结束轮次的折叠开关同口径',
    );
  });
});
