import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { execFileSync } from 'node:child_process';
import {
  MATCH_CACHE_MAX,
  MATCH_PAGE_SIZE,
  acceptMatchSummaryReq,
  beginMatchSummaryReq,
  dropReplayCursor,
  facetOptions,
  invalidateMatchSummaryReq,
  matchDurationBucket,
  matchesCanLoadOlder,
  matchesTotalFromPage,
  replayArrowTarget,
  settleMatchSummaryReq,
  mergeRefreshedMatchPage,
  matchRankScore,
  rankMedalParts,
  rankMedalUnreliable,
} from '../shared/matches.js';
import { setBounded } from '../shared/cache.js';
import {
  BUILDER_FORMAT_STANDARD,
  BUILDER_FORMAT_WILD,
  DECK_MAX_SIZE,
  DECK_STANDARD_SIZE,
  builderCanAdd,
  builderCanEncode,
  builderCapFor,
  builderDraftProblems,
  builderEncodeProblem,
  builderIsLegalDeck,
  builderMaxCopies,
  builderStandardSetsStaleVisible,
  builderTotal,
  compareBuilderDraftCards,
} from '../shared/deckBuilder.js';
import {
  deckLibReloadIsCurrent,
  deckLibReloadReusesInflight,
  newDeckLibReloadCtl,
  runDeckLibReload,
} from '../shared/deckLibReload.js';
import { errorText } from '../shared/format.js';
import {
  arenaPanelSlice,
  deckPanelStructureSlice,
  deckPanelValueSlice,
  type ArenaPanelInput,
  type DeckPanelStructureInput,
} from '../shared/fpSlices.js';
import { OVERLAY_IGNORE_CLOSEST_SEL, hsArtTileCss, ingestAlertKeys } from '../shared/overlay.js';
import { makeScopedSlot } from '../shared/scopedSlot.js';
import { arenaHighWinRuns } from '../shared/arena.js';
import type { DeckVM } from '../shared/contract/index.js';

/* ---------- R-14：时长分桶单源 ---------- */

test('matchDurationBucket：分桶边界（0 / 299 / 300 / 900 / 901）', () => {
  assert.equal(matchDurationBucket(0), 'short');
  assert.equal(matchDurationBucket(300), 'mid');
  assert.equal(matchDurationBucket(900), 'mid');
  assert.equal(matchDurationBucket(901), 'long');
});

/* ---------- R-25 / R-26 / D-10：分页常量、total 兜底、缓存上限 ---------- */

test('matchesTotalFromPage：total 为 0 / 非数时不低于本地已知条数；否则取较大者', () => {
  assert.equal(matchesTotalFromPage(0, 37), 37);
  assert.equal(matchesTotalFromPage(undefined, 5), 5);
  assert.equal(matchesTotalFromPage(Number.NaN, 5), 5);
  assert.equal(matchesTotalFromPage(500, 200), 500);
  assert.equal(matchesTotalFromPage(100, 200), 200);
});

test('matchesCanLoadOlder：服务端还有更早且缓存未达上限才允许翻页', () => {
  assert.equal(matchesCanLoadOlder(200, 500), true);
  assert.equal(matchesCanLoadOlder(500, 500), false);
  assert.equal(matchesCanLoadOlder(MATCH_CACHE_MAX, MATCH_CACHE_MAX + 1), false);
  assert.equal(matchesCanLoadOlder(MATCH_CACHE_MAX - 1, MATCH_CACHE_MAX + 1), true);
  assert.equal(matchesCanLoadOlder(10, 100, 10), false);
  assert.ok(MATCH_CACHE_MAX >= MATCH_PAGE_SIZE * 2, '上限至少容纳两页');
});

/* ---------- R-05：筛选下拉保留当前选中值 ---------- */

test('facetOptions：服务端 facet 优先；缺失时回退本地去重排序；当前值永远保留', () => {
  assert.deepEqual(facetOptions(['GT_RANKED', 'GT_ARENA'], ['GT_CASUAL'], ''), [
    'GT_RANKED',
    'GT_ARENA',
  ]);
  assert.deepEqual(facetOptions(undefined, ['GT_RANKED', undefined, 'GT_ARENA', 'GT_RANKED'], ''), [
    'GT_ARENA',
    'GT_RANKED',
  ]);
  // 摘要失败 + 缓存刚被清空：选中值不能塌缩掉
  assert.deepEqual(facetOptions(undefined, [], 'MAGE'), ['MAGE']);
  // facet 里没有当前值（旧摘要）也补进去
  assert.deepEqual(facetOptions(['DRUID'], [], 'MAGE'), ['DRUID', 'MAGE']);
  assert.deepEqual(facetOptions(['MAGE'], [], 'MAGE'), ['MAGE']);
});

/* ---------- R-09 / R-10：回放方向键目标与折叠删游标 ---------- */

test('replayArrowTarget：焦点优先；否则最近一个仍展开的步进行；已折叠行不被驱动', () => {
  const expanded = new Set(['a', 'c']);
  assert.equal(replayArrowTarget('a', ['a', 'b', 'c'], expanded), 'a');
  // 焦点行已折叠 → 退到最近展开的步进行
  assert.equal(replayArrowTarget('b', ['a', 'b', 'c'], expanded), 'c');
  assert.equal(replayArrowTarget('', ['a', 'b'], expanded), 'a');
  assert.equal(replayArrowTarget('', ['b'], expanded), null);
  assert.equal(replayArrowTarget('zzz', [], expanded), null);
});

test('dropReplayCursor：折叠即删该行游标', () => {
  const steps = new Map([
    ['a', 3],
    ['b', 1],
  ]);
  assert.equal(dropReplayCursor(steps, 'a'), true);
  assert.equal(dropReplayCursor(steps, 'a'), false);
  assert.deepEqual([...steps.keys()], ['b']);
});

/* ---------- R-10：有界缓存 ---------- */

test('setBounded：超过上限按插入顺序淘汰，重写已有键视为最新', () => {
  const m = new Map<string, number>();
  setBounded(m, 'a', 1, 2);
  setBounded(m, 'b', 2, 2);
  setBounded(m, 'a', 11, 2); // a 变最新
  setBounded(m, 'c', 3, 2); // 淘汰 b
  assert.deepEqual(
    [...m.entries()],
    [
      ['a', 11],
      ['c', 3],
    ],
  );
  setBounded(m, 'd', 4, 0); // max ≤ 0 视为 1
  assert.deepEqual([...m.keys()], ['d']);
});

/* ---------- R-11：组卡器总量上限，与卡组码的卡种 / 张数口径一致 ---------- */

test('builderCanAdd / builderCapFor：单卡份数与 40 张硬上限', () => {
  assert.equal(builderMaxCopies('LEGENDARY'), 1);
  assert.equal(builderMaxCopies('epic'), 2);
  assert.equal(builderMaxCopies(undefined), 2);
  const cards = [
    { dbfId: 1, count: 2 },
    { dbfId: 2, count: 1 },
  ];
  assert.equal(builderCanAdd(cards, 1, 'COMMON'), 'copies');
  assert.equal(builderCanAdd(cards, 2, 'LEGENDARY'), 'copies');
  assert.equal(builderCanAdd(cards, 2, 'COMMON'), 'ok');
  assert.equal(builderCanAdd(cards, 3, undefined), 'ok');
  const full = Array.from({ length: DECK_MAX_SIZE / 2 }, (_, i) => ({ dbfId: i + 1, count: 2 }));
  assert.equal(builderTotal(full), DECK_MAX_SIZE);
  assert.equal(builderCanAdd(full, 999, undefined), 'full');
  assert.equal(builderCapFor(0), DECK_STANDARD_SIZE);
  assert.equal(builderCapFor(30), DECK_STANDARD_SIZE);
  assert.equal(builderCapFor(31), DECK_MAX_SIZE);
});

test('builderEncodeProblem：拒绝条件与总量上限（空 / 张数 / 卡种 / 总量）', () => {
  assert.equal(builderEncodeProblem([]), 'empty');
  const ok = Array.from({ length: 15 }, (_, i) => ({ dbfId: i + 1, count: 2 }));
  assert.equal(builderEncodeProblem(ok), null);
  // 41 张（21 种 ×2 − 1）：卡组码本身可编码，组卡器按总量上限拒绝
  const over = Array.from({ length: 21 }, (_, i) => ({ dbfId: i + 1, count: i === 20 ? 1 : 2 }));
  assert.equal(builderTotal(over), 41);
  assert.equal(builderEncodeProblem(over), 'tooMany');
  // 卡组码层面非法的形状，本地预检同样拒绝
  const badCount = [{ dbfId: 1, count: 0 }];
  assert.equal(builderEncodeProblem(badCount), 'badCount');
  const tooManyCopies = [{ dbfId: 1, count: 41 }];
  assert.equal(builderEncodeProblem(tooManyCopies), 'badCount');
  const badId = [{ dbfId: 0, count: 1 }];
  assert.equal(builderEncodeProblem(badId), 'badCount');
  const kinds = Array.from({ length: 121 }, (_, i) => ({ dbfId: i + 1, count: 1 }));
  assert.equal(builderEncodeProblem(kinds), 'tooManyKinds');
});

test('builderDraftProblems：职业冲突与未完成草稿可编码但不是合法卡组', () => {
  const draft = [{ dbfId: 1, count: 2, cardClass: 'MAGE' }];
  const problems = builderDraftProblems(draft, 'WARRIOR');
  assert.ok(problems.includes('classConflict'));
  assert.ok(problems.includes('incomplete'));
  assert.equal(builderCanEncode(problems), true);
  assert.equal(builderIsLegalDeck(problems), false);
  assert.deepEqual(new Set(builderDraftProblems([], '')), new Set(['empty', 'noClass']));
  assert.equal(builderCanEncode(['empty', 'noClass']), false);
});

/**
 * IR2-A-12：组卡器草稿按「费用 → 卡名」排，卡名口径 = Rust `hm_core::collate::compare_card_name`
 *（ICU zh-Hans-CN：汉字按拼音、汉字在拉丁字母之前）。期望顺序逐条取自 Rust 同一组输入的用例：
 * `collate::tests::card_names_sort_by_pinyin_not_codepoint`（拔线机 < 爆裂飓风 < 催眠机器人，码点序是
 * 催 < 拔 < 爆）、`golden_pool_tier1_prefix_order`（夺金健将 < 厄运先知 < 愤怒编织者）与
 * `card_names_follow_pinyin_not_code_points`（亡灵随从 < Stonehill Defender：汉字先于拉丁字母）。
 */
test('IR2-A-12：compareBuilderDraftCards 与 Rust 卡名整理序同口径（先费用，同费按拼音、汉字先于拉丁字母）', () => {
  const card = (name: string, cost: number) => ({ name, cost });
  const names = (xs: { name: string }[]) => xs.map((x) => x.name);
  const sameCost = [
    card('Stonehill Defender', 3),
    card('催眠机器人', 3),
    card('爆裂飓风', 3),
    card('亡灵随从', 3),
    card('拔线机', 3),
  ];
  assert.deepEqual(names([...sameCost].sort(compareBuilderDraftCards)), [
    '拔线机',
    '爆裂飓风',
    '催眠机器人',
    '亡灵随从',
    'Stonehill Defender',
  ]);
  // 费用仍是第一键：1 费拉丁名排在 2 费汉字名前
  assert.deepEqual(
    names(
      [card('厄运先知', 2), card('Zap', 1), card('夺金健将', 2), card('愤怒编织者', 2)].sort(
        compareBuilderDraftCards,
      ),
    ),
    ['Zap', '夺金健将', '厄运先知', '愤怒编织者'],
  );
  // 反证：码点序与拼音序不同，这组输入确实能区分两种口径
  assert.notDeepEqual(
    names([...sameCost].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))),
    names([...sameCost].sort(compareBuilderDraftCards)),
  );
});

/* ---------- R-02：致命提示文案 ---------- */

test('errorText：Error / 字符串 / 对象 / 循环引用 都压成一行并截断', () => {
  assert.equal(errorText(new Error('boom')), 'boom');
  assert.equal(errorText(new TypeError('')), 'TypeError');
  assert.equal(errorText('  multi\n line  '), 'multi line');
  assert.equal(errorText({ message: 'msg' }), 'msg');
  assert.equal(errorText({ code: 7 }), '{"code":7}');
  const cyc: Record<string, unknown> = {};
  cyc.self = cyc;
  assert.equal(errorText(cyc), '[object Object]');
  assert.equal(errorText(undefined), 'Unknown error');
  const long = errorText('x'.repeat(500), 20);
  assert.equal(long.length, 20);
  assert.ok(long.endsWith('…'));
});

/* ---------- R-15 / R-20 / §5 ①：指纹切片「改字段 → 指纹必变」 ---------- */

function baseDeck(): DeckVM {
  return {
    name: 'Deck',
    source: 'manual',
    code: 'AAEB',
    totalRemaining: 20,
    handSize: 4,
    cards: [
      { cardId: 'A', name: 'a', cost: 1, remaining: 2, initial: 2, rarity: 'COMMON' },
      { cardId: 'B', name: 'b', cost: 2, remaining: 1, initial: 1, premium: 1 },
    ] as DeckVM['cards'],
    createdCards: [],
    unknownCount: 0,
    sideboards: [],
    topKnown: [],
    bottomKnown: [],
  };
}

function deckInput(): DeckPanelStructureInput {
  return {
    lang: 'zh-CN',
    deck: baseDeck(),
    game: { inGame: false, result: null, gameType: null },
    analysis: 'pending',
    matchesRev: 0,
    summaryKey: '',
    deckStatsRev: 0,
  };
}

const fp = (v: unknown) => JSON.stringify(v);

test('deckPanelStructureSlice：render 读到的每个字段变化都必须改变指纹（表驱动）', () => {
  const before = fp(deckPanelStructureSlice(deckInput()));
  const mutations: [string, (i: DeckPanelStructureInput) => void][] = [
    ['lang', (i) => (i.lang = 'en-US')],
    ['deck.name', (i) => (i.deck!.name = 'X')],
    ['deck.source', (i) => (i.deck!.source = 'auto')],
    ['deck.code', (i) => (i.deck!.code = 'BBBB')],
    ['deck.unknownCount', (i) => (i.deck!.unknownCount = 1)],
    ['deck.runes', (i) => (i.deck!.runes = { blood: 1, frost: 0, unholy: 0 })],
    [
      'deck.sideboards',
      (i) => (i.deck!.sideboards = [{ ownerCardId: 'E', ownerName: 'ETC', cards: [] }]),
    ],
    [
      'deck.createdCards',
      (i) => (i.deck!.createdCards = [{ cardId: 'C', name: 'c', cost: 1, count: 1 }]),
    ],
    ['deck.mulliganHand', (i) => (i.deck!.mulliganHand = [{ cardId: 'A', name: 'a', cost: 1 }])],
    ['deck.record', (i) => (i.deck!.record = { w: 1, l: 0, rate: 100 })],
    ['card.cardId', (i) => (i.deck!.cards[0]!.cardId = 'Z')],
    ['card.name', (i) => (i.deck!.cards[0]!.name = 'z')],
    ['card.cost', (i) => (i.deck!.cards[0]!.cost = 9)],
    ['card.rarity', (i) => (i.deck!.cards[0]!.rarity = 'EPIC')],
    ['card.premium', (i) => (i.deck!.cards[1]!.premium = 2)],
    ['card.initial', (i) => (i.deck!.cards[0]!.initial = 1)],
    ['card order', (i) => i.deck!.cards.reverse()],
    ['game.inGame', (i) => (i.game.inGame = true)],
    ['game.result', (i) => (i.game.result = 'WON')],
    ['game.gameType', (i) => (i.game.gameType = 'GT_ARENA')],
    ['analysis', (i) => (i.analysis = 'failed')],
    ['matchesRev', (i) => (i.matchesRev = 1)],
    ['summaryKey', (i) => (i.summaryKey = 'k')],
    ['deckStatsRev', (i) => (i.deckStatsRev = 1)],
    ['deck → null', (i) => (i.deck = null)],
  ];
  for (const [label, mutate] of mutations) {
    const input = deckInput();
    mutate(input);
    assert.notEqual(fp(deckPanelStructureSlice(input)), before, `字段 ${label} 变化必须改变指纹`);
  }
  // 数值级字段不进结构指纹（走原位 patch）
  const valueOnly = deckInput();
  valueOnly.deck!.cards[0]!.remaining = 0;
  valueOnly.deck!.totalRemaining = 1;
  valueOnly.deck!.handSize = 9;
  assert.equal(fp(deckPanelStructureSlice(valueOnly)), before);
});

test('deckPanelValueSlice：remaining / totalRemaining / handSize 变化改变数值指纹', () => {
  const before = fp(deckPanelValueSlice(baseDeck()));
  const a = baseDeck();
  a.cards[0]!.remaining = 0;
  const b = baseDeck();
  b.totalRemaining = 3;
  const c = baseDeck();
  c.handSize = 7;
  for (const d of [a, b, c]) assert.notEqual(fp(deckPanelValueSlice(d)), before);
  assert.equal(fp(deckPanelValueSlice(null)), 'null');
});

function arenaInput(): ArenaPanelInput {
  return {
    lang: 'zh-CN',
    rev: 1,
    showAll: false,
    refCollapsed: false,
    offer: undefined,
    memoryReaderEnabled: false,
    cloudStatsEnabled: false,
    classLadder: undefined,
    season: { games: 3, wins: 10, losses: 5, highWins: 0, startTs: 1000 },
    loadError: false,
  };
}

test('arenaPanelSlice：赛季摘要每个字段（不只 startTs）与失败态都进指纹（R-20 / R-06）', () => {
  const before = fp(arenaPanelSlice(arenaInput()));
  const mutations: [string, (i: ArenaPanelInput) => void][] = [
    ['lang', (i) => (i.lang = 'en-US')],
    ['rev', (i) => (i.rev = 2)],
    ['showAll', (i) => (i.showAll = true)],
    ['refCollapsed', (i) => (i.refCollapsed = true)],
    ['offer', (i) => (i.offer = { cards: [] } as unknown as ArenaPanelInput['offer'])],
    ['mem', (i) => (i.memoryReaderEnabled = true)],
    ['cloud', (i) => (i.cloudStatsEnabled = true)],
    ['classLadder', (i) => (i.classLadder = { normal: [], underground: [] })],
    ['season.games', (i) => (i.season!.games = 4)],
    ['season.wins', (i) => (i.season!.wins = 11)],
    ['season.losses', (i) => (i.season!.losses = 6)],
    ['season.highWins', (i) => (i.season!.highWins = 1)],
    ['season.avgWins', (i) => (i.season!.avgWins = 5.5)],
    ['season.avgScore', (i) => (i.season!.avgScore = 55)],
    ['season.startTs', (i) => (i.season!.startTs = 2000)],
    ['season → undefined', (i) => (i.season = undefined)],
    ['loadError', (i) => (i.loadError = true)],
    // WP-4D（F1-06 b）：重抽参考整份进指纹
    [
      'redraft',
      (i) =>
        (i.redraft = {
          runId: 'r1',
          replaceN: 5,
          cards: [{ cardId: 'A', name: 'A', cost: 1, count: 1, score: 40, replaceCount: 1 }],
        }),
    ],
  ];
  for (const [label, mutate] of mutations) {
    const input = arenaInput();
    mutate(input);
    assert.notEqual(fp(arenaPanelSlice(input)), before, `字段 ${label} 变化必须改变指纹`);
  }
});

/* ---------- O-10：悬浮层穿透白名单含固定态提示条 ---------- */

test('OVERLAY_IGNORE_CLOSEST_SEL：固定态提示条 .pop-pin-hint 可点击', () => {
  assert.ok(OVERLAY_IGNORE_CLOSEST_SEL.split(',').some((s) => s.trim() === '.pop-pin-hint'));
});

test('OVERLAY_IGNORE_CLOSEST_SEL：衍生牌完整卡面 .pop-rel-card 可点击', () => {
  assert.ok(OVERLAY_IGNORE_CLOSEST_SEL.split(',').some((s) => s.trim() === '.pop-rel-card'));
});

/* ---------- R-08 / O-11：懒加载器作用域槽位 ---------- */

test('makeScopedSlot：嵌套按层恢复，body 抛出也不泄漏槽位', () => {
  const slot = makeScopedSlot<string>();
  assert.equal(slot.get(), null);
  const seen: (string | null)[] = [];
  slot.withValue('outer', () => {
    seen.push(slot.get());
    slot.withValue('inner', () => seen.push(slot.get()));
    seen.push(slot.get());
    // 内层显式传 null：懒加载列表里插入同步写背景的小列表
    slot.withValue(null, () => seen.push(slot.get()));
    seen.push(slot.get());
  });
  assert.deepEqual(seen, ['outer', 'inner', 'outer', null, 'outer']);
  assert.equal(slot.get(), null);

  // 构建中途抛异常（旧实现在此把槽位泄漏给下一次构建 → 懒加载器串台）
  assert.throws(() =>
    slot.withValue('boom', () => {
      throw new Error('build failed');
    }),
  );
  assert.equal(slot.get(), null);

  // 外层仍在作用域内时，内层异常只回到外层值
  slot.withValue('outer', () => {
    assert.throws(() =>
      slot.withValue('inner', () => {
        throw new Error('inner failed');
      }),
    );
    assert.equal(slot.get(), 'outer');
  });
  assert.equal(
    slot.withValue('ret', () => 42),
    42,
  );
});

/* ---------- R-27 / C1-11：高胜场次与赛季摘要同一门槛（摘要侧在 Rust hm-data::arena） ---------- */

test('arenaHighWinRuns：按赛制门槛筛（普通满 5 胜、地下 10 胜以上），与 hs.arenaSeason.highWins 同口径', () => {
  const runs = [
    { id: 'normal-5', wins: 5, losses: 1, format: 'normal' as const },
    { id: 'normal-4', wins: 4, losses: 2, format: 'normal' as const },
    { id: 'ug-10', wins: 10, losses: 3, format: 'underground' as const },
    { id: 'ug-9', wins: 9, losses: 3, mode: 'underground' as const },
    // 旧宿主没给 format / mode：超过 5 胜只可能是 12 胜 3 负的赛制
    { id: 'legacy-11', wins: 11, losses: 2 },
  ];
  assert.deepEqual(
    arenaHighWinRuns(runs).map((r) => r.id),
    ['normal-5', 'ug-10', 'legacy-11'],
    '此前一律按 ≥10 胜筛：普通竞技场满 5 胜进了摘要的 highWins，却不在高胜列表里',
  );
});

/* ---------- R-24：卡图 URL 进 CSS url() 必须被引号包裹 ---------- */

test('hsArtTileCss：url() 值加引号，含 ) 的 cardId 不会截断 CSS 声明', () => {
  assert.equal(
    hsArtTileCss('CS2_029'),
    'url("https://art.hearthstonejson.com/v1/tiles/CS2_029.png")',
  );
  // encodeURIComponent 不转义 ( ) ' ! * ~：裸 url(...) 会被一个 ) 截断，引号包裹后无害
  const evil = hsArtTileCss('a)b;background:red;url(x');
  assert.ok(evil.startsWith('url("') && evil.endsWith('")'));
  const inner = evil.slice(5, -2);
  // 引号内不得出现能提前闭合字符串 / 换行的字符
  for (const ch of ['"', '\\', '\n', ' ']) assert.ok(!inner.includes(ch), `裸 ${ch} 未转义`);
  // 只有开头与结尾两个引号：整个值是单个字符串 token，逃不出去
  assert.equal(evil.indexOf('"'), 4);
  assert.equal(evil.lastIndexOf('"'), evil.length - 2);
});

/* ---------- O-03 / Q5(a)：src/shared/overlay.ts 单源化门禁 ---------- */

test('O-03：src/shared/overlay.ts 的每个导出都有生产消费者（不是只被测试引用）', () => {
  const out = execFileSync(
    process.execPath,
    [path.resolve(__dirname, '../../scripts/unused-exports.mjs'), '--json'],
    { cwd: path.resolve(__dirname, '../..'), encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 },
  );
  const report = JSON.parse(out) as {
    zero: { file: string; name: string; classification: string; reason: string }[];
    testOnly: { file: string; name: string; classification: string; reason: string }[];
    classificationCounts: Record<string, number>;
    skipDirs: string[];
  };
  const dead = [...report.zero, ...report.testOnly]
    .filter((e) => e.file === 'src/shared/overlay.ts')
    .map((e) => e.name);
  assert.deepEqual(
    dead,
    [],
    `shared/overlay.ts 有无生产消费者的导出：${dead.join(', ')}（要么让渲染层 import，要么删掉）`,
  );
  // 扫描面必须与 eslint / prettier 一致：src/shared/generated 是旧的 cargo 对照件目录（不入版本库、
  // 本机可能残留），算进来会让这份报告「跑没跑过 cargo」两个数（实测 58 vs 220）。
  // D-1 入库的生成物在 src/shared/contract/，照常参与扫描（它是契约出口，经 index.ts 汇总）。
  // 只断言报告里没有它是不够的——那个目录在没跑过 cargo 的机器上压根不存在，断言会空转；
  // 所以直接断言脚本的排除清单本身。
  assert.ok(
    report.skipDirs.includes('src/shared/generated'),
    `unused-exports 的排除清单漏了生成物目录：${report.skipDirs.join(', ')}`,
  );
  const generated = [...report.zero, ...report.testOnly].filter((e) =>
    e.file.startsWith('src/shared/generated/'),
  );
  assert.deepEqual(generated, [], 'unused-exports 不该扫 src/shared/generated');
  assert.ok(report.classificationCounts['unreferenced-export'] > 0);
  assert.ok(report.classificationCounts['unreferenced-type-contract'] > 0);
  assert.ok(report.classificationCounts['test-seam'] > 0);
  assert.deepEqual(
    [...report.zero, ...report.testOnly].filter((item) => !item.classification || !item.reason),
    [],
    '每个低消费导出都必须带可解释分类，不能把零 import 机械等同于可删除',
  );
});

test('O-03：悬浮层不再持有 shared/overlay 的「同口径」手抄副本（源码锁）', () => {
  const SRC = path.resolve(__dirname, '../../src');
  const owned = [
    'renderer/src/overlay.ts',
    'renderer/src/overlayHud.ts',
    'renderer/src/overlayFrame.ts',
    'renderer/src/overlayMath.ts',
    'renderer/src/overlayBg.ts',
    'renderer/src/overlayBg/main.ts',
    'renderer/src/overlayBg/pool.ts',
    'renderer/src/overlayBg/combat.ts',
    'renderer/src/overlayConstructed/deck.ts',
    'renderer/src/overlayConstructed/opp.ts',
    'renderer/src/shared/format.ts',
    'renderer/src/shared/i18n.ts',
  ];
  for (const rel of owned) {
    const src = fs.readFileSync(path.join(SRC, rel), 'utf8');
    // 「与 overlayCounters.X 同口径」这句话本身就是手抄的自述：单源化后一处不应剩
    assert.doesNotMatch(src, /overlayCounters\./, `${rel} 仍有 overlayCounters.* 同口径注释/副本`);
  }
  // opp.ts 的「renderer 不能 import main」是过时说法（overlayMath 一直在 import shared）
  const opp = fs.readFileSync(path.join(SRC, 'renderer/src/overlayConstructed/opp.ts'), 'utf8');
  assert.doesNotMatch(opp, /renderer 不能 import main/);
  assert.doesNotMatch(opp, /HAND_ARC_LEFT_RAW/, '扇形偏移表必须只留 shared 一份');
});

test('X-06：deckLibReload 默认复用在途；force 推进序号，旧请求晚回被忽略', async () => {
  const ctl = newDeckLibReloadCtl();
  assert.equal(deckLibReloadReusesInflight(ctl), false);
  assert.equal(deckLibReloadReusesInflight(ctl, { force: true }), false);

  let resolveA!: (v: string[]) => void;
  const a = new Promise<string[]>((r) => {
    resolveA = r;
  });
  const calls: string[] = [];
  const first = runDeckLibReload(ctl, {
    fetch: () => a,
    onStart: () => calls.push('start-1'),
    onList: (list) => calls.push(`list-1:${list.join(',')}`),
    onError: () => calls.push('err-1'),
    onSettle: () => calls.push('settle-1'),
  });
  assert.equal(deckLibReloadReusesInflight(ctl), true);
  assert.equal(deckLibReloadReusesInflight(ctl, { force: true }), false);

  let resolveB!: (v: string[]) => void;
  const b = new Promise<string[]>((r) => {
    resolveB = r;
  });
  const reused = runDeckLibReload(ctl, {
    fetch: () => Promise.resolve(['should-not-run']),
    onStart: () => calls.push('start-reuse'),
    onList: () => calls.push('list-reuse'),
    onError: () => calls.push('err-reuse'),
    onSettle: () => calls.push('settle-reuse'),
  });
  assert.equal(reused, first);

  const second = runDeckLibReload(
    ctl,
    {
      fetch: () => b,
      onStart: () => calls.push('start-2'),
      onList: (list) => calls.push(`list-2:${list.join(',')}`),
      onError: () => calls.push('err-2'),
      onSettle: () => calls.push('settle-2'),
    },
    { force: true },
  );
  assert.notEqual(second, first);
  assert.equal(deckLibReloadIsCurrent(ctl, 1), false);
  assert.equal(deckLibReloadIsCurrent(ctl, 2), true);

  resolveA(['old']);
  await first;
  resolveB(['new']);
  await second;
  assert.deepEqual(calls, ['start-1', 'start-2', 'settle-1', 'list-2:new', 'settle-2']);
});

test('X-07：builderStandardSetsStaleVisible 只在标准 + 哨兵 degraded 时为真', () => {
  assert.equal(builderStandardSetsStaleVisible(BUILDER_FORMAT_STANDARD, true), true);
  assert.equal(builderStandardSetsStaleVisible(BUILDER_FORMAT_STANDARD, false), false);
  assert.equal(builderStandardSetsStaleVisible(BUILDER_FORMAT_STANDARD, undefined), false);
  assert.equal(builderStandardSetsStaleVisible(BUILDER_FORMAT_WILD, true), false);
  assert.equal(builderStandardSetsStaleVisible(2, true), true);
});

test('L-23：本地玩家未解析在悬浮层与主窗状态区各有一行告警（源码锁 + i18n 键存在）', () => {
  const SRC = path.resolve(__dirname, '../../src');
  const deck = fs.readFileSync(path.join(SRC, 'renderer/src/overlayConstructed/deck.ts'), 'utf8');
  const app = fs.readFileSync(path.join(SRC, 'renderer/src/app.ts'), 'utf8');
  const html = fs.readFileSync(path.join(SRC, 'renderer/index.html'), 'utf8');
  // 主列表口径带上「已抽走灰显」开关（overlayShowDrawn）：两个指纹与两条渲染路径共用
  assert.match(deck, /deckTrackerVisibleCards\(\s*deck\.cards,/);
  assert.match(deck, /game\.localUnresolved/);
  // IR-F-07 把三条整局告警的文案键收进 shared/overlay/panel.ingestAlertKeys 单源（战棋面板、
  // 独立对手窗同用），deck.ts 不再直写键名：锁「卡组面板把 localUnresolved 喂给单源」+
  // 「单源真的出 overlay.localUnresolved 这一行（err 档），不置位时不出」
  assert.match(deck, /ingestAlertKeys\(\{[^}]*localUnresolved: game\.localUnresolved/);
  assert.deepEqual(
    ingestAlertKeys({ inGame: true, localUnresolved: true }).filter(
      (a) => a.key === 'overlay.localUnresolved',
    ),
    [{ state: 'err', key: 'overlay.localUnresolved' }],
  );
  assert.ok(
    !ingestAlertKeys({ inGame: true, localUnresolved: false }).some(
      (a) => a.key === 'overlay.localUnresolved',
    ),
    '未置位时不该出本地玩家未解析告警',
  );
  // 告警显隐必须进卡组面板结构指纹，否则整局不重建就永远看不到
  assert.match(deck, /localUnresolved: !!s\.game\.localUnresolved/);
  assert.match(app, /state\.game\.localUnresolved/);
  assert.match(html, /id="st-local-unresolved-row"/);
  for (const locale of ['zh-CN', 'en-US']) {
    const dict = JSON.parse(
      fs.readFileSync(path.resolve(__dirname, `../../locales/${locale}.json`), 'utf8'),
    ) as Record<string, string>;
    assert.ok(dict['overlay.localUnresolved'], `${locale} 缺 overlay.localUnresolved`);
    assert.ok(dict['status.localUnresolved'], `${locale} 缺 status.localUnresolved`);
  }
});

test('R06：同键失效后释放在途所有权；旧回包不能清新请求的标记', async () => {
  const ctl = { matchesSummarySeq: 0, matchesSummaryInFlightKey: null as string | null };
  let resolveA!: (v: string) => void;
  const a = new Promise<string>((r) => {
    resolveA = r;
  });
  const key = 'K';
  const seqA = beginMatchSummaryReq(ctl, key);
  assert.equal(seqA, 1);
  assert.equal(ctl.matchesSummaryInFlightKey, key);
  invalidateMatchSummaryReq(ctl);
  assert.equal(ctl.matchesSummaryInFlightKey, null, '失效必须释放在途键');
  const seqBSkipped = beginMatchSummaryReq(ctl, key);
  assert.ok(seqBSkipped != null, '同键在失效后必须能再发');
  settleMatchSummaryReq(ctl, seqA!);
  assert.equal(ctl.matchesSummaryInFlightKey, key, '过期 A 不得清掉 B 的在途键');
  resolveA('stale');
  await a;
  assert.equal(acceptMatchSummaryReq(ctl, seqA!, key, key), false);
  assert.equal(acceptMatchSummaryReq(ctl, seqBSkipped!, key, key), true);
  settleMatchSummaryReq(ctl, seqBSkipped!);
  assert.equal(ctl.matchesSummaryInFlightKey, null);

  const other = { matchesSummarySeq: 0, matchesSummaryInFlightKey: null as string | null };
  const seqOld = beginMatchSummaryReq(other, 'old');
  invalidateMatchSummaryReq(other);
  const seqNew = beginMatchSummaryReq(other, 'new');
  settleMatchSummaryReq(other, seqOld!);
  assert.equal(other.matchesSummaryInFlightKey, 'new', '旧请求不得清理新请求标记');
  settleMatchSummaryReq(other, seqNew!);
  assert.equal(other.matchesSummaryInFlightKey, null);
});

test('mergeRefreshedMatchPage：同范围刷新保留更早段；新页不满 / 无交集 / 总数变少都整换（D1-17）', () => {
  const k = (n: number): string => `k${n}`;
  const range = (a: number, b: number): number[] => Array.from({ length: b - a }, (_v, i) => a + i);
  const prev = range(0, 6);
  // 页大小 3：新页 [4,5,6]，旧缓存里 4 之前的 0..3 保留
  assert.deepEqual(mergeRefreshedMatchPage(prev, 6, [4, 5, 6], 7, 3, k), range(0, 7));
  assert.equal(mergeRefreshedMatchPage(prev, 6, [5, 6], 7, 3, k), null, '新页不满一页 = 全集');
  assert.equal(mergeRefreshedMatchPage(prev, 6, [7, 8, 9], 10, 3, k), null, '无交集会错位');
  assert.equal(
    mergeRefreshedMatchPage(prev, 6, [3, 4, 5], 5, 3, k),
    null,
    '总数变少（清除 / 归档）',
  );
  assert.equal(mergeRefreshedMatchPage([], 0, [1, 2, 3], 3, 3, k), null);
});

test('rankMedalParts：StarLevel 1–50 → 青铜 10 … 钻石 1，传说名次优先；缺值 / 越界不编段位（D1-20 / D2-10）', () => {
  assert.deepEqual(rankMedalParts({ stars: 1 }), { tier: 'bronze', n: 10 });
  assert.deepEqual(rankMedalParts({ league: 5, stars: 3 }), { tier: 'bronze', n: 8 });
  // stars == 10 要带量程标记才算青铜 1（旧记录无标记时不可靠，见下一条用例）
  assert.deepEqual(rankMedalParts({ stars: 10, starScale: 50 }), { tier: 'bronze', n: 1 });
  assert.deepEqual(rankMedalParts({ stars: 11 }), { tier: 'silver', n: 10 });
  assert.deepEqual(rankMedalParts({ stars: 46 }), { tier: 'diamond', n: 5 });
  assert.deepEqual(rankMedalParts({ stars: 50 }), { tier: 'diamond', n: 1 });
  assert.deepEqual(rankMedalParts({ stars: 51, legend: 1234 }), { legend: 1234 });
  assert.equal(rankMedalParts({ stars: 51 }), null, '传说却没有名次：不编');
  assert.equal(rankMedalParts({ stars: 0 }), null);
  assert.equal(rankMedalParts({ league: 5 }), null);
  assert.equal(rankMedalParts(undefined), null);
});

test('IR2-C-01：段位按 StarLevel 1–50 显示与打分；league 是联赛 id 不参与；旧记录 stars==10 无量程标记不可靠', () => {
  // StarLevel 25 = 黄金 6、45 = 钻石 6（新口径带量程标记）
  assert.deepEqual(rankMedalParts({ league: 5, stars: 25, starScale: 50 }), {
    tier: 'gold',
    n: 6,
  });
  assert.deepEqual(rankMedalParts({ league: 5, stars: 45, starScale: 50 }), {
    tier: 'diamond',
    n: 6,
  });
  // 折线分数按 StarLevel 单调：钻石 6 高于黄金 6；青铜 9 高于青铜 10（旧实现 league×10−stars 两处都反）
  const s25 = matchRankScore({ league: 5, stars: 25, starScale: 50 })!;
  const s45 = matchRankScore({ league: 5, stars: 45, starScale: 50 })!;
  assert.ok(s45 > s25, `钻石 6（${s45}）应高于黄金 6（${s25}）`);
  assert.ok(matchRankScore({ league: 5, stars: 2 })! > matchRankScore({ league: 5, stars: 1 })!);
  // league 不参与：同一 StarLevel、不同联赛 id 同分；没有 league 也能打分
  assert.equal(matchRankScore({ league: 1, stars: 25 }), matchRankScore({ league: 9, stars: 25 }));
  assert.equal(matchRankScore({ stars: 25 }), 25);
  // 非传奇分域 1–50，传奇恒高于钻石 1
  assert.ok(matchRankScore({ legend: 20_000 })! > matchRankScore({ stars: 50 })!);
  assert.equal(matchRankScore({ stars: 51 }), undefined, '传说却没有名次：不进折线');
  assert.equal(matchRankScore({ league: 5 }), undefined, '只有联赛 id：读不出段位');

  // 旧记录（落库夹到 0–10、无量程标记）：stars == 10 分不清青铜 1 与被夹过的更高段位 → 不编段位、不进折线
  const legacyClamped = { league: 5, stars: 10 };
  assert.equal(rankMedalUnreliable(legacyClamped), true);
  assert.equal(rankMedalParts(legacyClamped), null);
  assert.equal(matchRankScore(legacyClamped), undefined);
  // 新口径的真青铜 1、旧记录的 1–9（没被夹过）、传说：都可信
  assert.equal(rankMedalUnreliable({ league: 5, stars: 10, starScale: 50 }), false);
  assert.equal(matchRankScore({ league: 5, stars: 10, starScale: 50 }), 10);
  assert.equal(rankMedalUnreliable({ league: 5, stars: 9 }), false);
  assert.deepEqual(rankMedalParts({ league: 5, stars: 9 }), { tier: 'bronze', n: 2 });
  assert.equal(rankMedalUnreliable({ league: 5, stars: 10, legend: 321 }), false);
  assert.deepEqual(rankMedalParts({ league: 5, stars: 10, legend: 321 }), { legend: 321 });
  assert.equal(rankMedalUnreliable(undefined), false);
});
