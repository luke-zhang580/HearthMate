/**
 * IR-H2-04（用户拍板：战棋从总胜负里拆出来）——战绩页 / 趋势图 / 连胜 / 分享图。
 *
 * 旧口径：战棋局 `result` 是「前四记 WON」，与构筑局一起进总胜负、场次、月份趋势与连胜——
 * 2 局构筑（1 胜 1 负）+ 3 局战棋（第 6 / 3 / 1 名，最新两局前四）会显示成「3-2 · 60% · 5 场 · 连胜 2」。
 * 新口径：总胜负 / 场次 / 月份 / 连胜只算非战棋（1-1 · 50% · 2 场 · 连败 1），战棋单独给场均名次 +
 * 前四率（样本局数一起给出）；只有战棋局时胜负格走空态并说明「战棋按名次统计」。
 *
 * 摘要（宿主 `get-match-summary`，Rust 已按新口径汇总）是唯一数据源（IR2-A-01）：摘要未到时指标卡写
 * 「—」带加载态，不再在已加载页上现算一套本地回退。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const ZH = JSON.parse(fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8')) as Record<
  string,
  string
>;

type Doc = DomContext['document'];

const fill = (key: string, vars: Record<string, string | number>): string =>
  ZH[key]!.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  st: Record<string, unknown> & {
    expandedMatchKeys: Set<string>;
    matchReplayStep: Map<string, number>;
  };
}
interface MatchesModule {
  initAppMatches(host: Record<string, unknown>): void;
  renderMatches(): void;
}
interface FiltersModule {
  matchFilterKey(): string;
}

const T0 = Date.UTC(2026, 8, 1, 12);

const ranked = (i: number, result: 'WON' | 'LOST') => ({
  ts: T0 + i * 60_000,
  sourceKey: `r-${i}`,
  gameType: 'GT_RANKED',
  formatType: 'FT_STANDARD',
  myClass: 'MAGE',
  oppClass: 'DRUID',
  result,
  turns: 9,
  durationSec: 400,
});
const bg = (i: number, place: number) => ({
  ts: T0 + i * 60_000,
  sourceKey: `bg-${i}`,
  gameType: 'GT_BATTLEGROUNDS',
  result: place <= 4 ? 'WON' : 'LOST',
  turns: 12,
  durationSec: 1200,
  bgPlace: place,
  bgHeroCardId: 'TB_BaconShop_HERO_56',
  bgHeroName: '英雄甲',
});

/** 2 局构筑（胜、负）+ 3 局战棋（第 6 / 3 / 1 名，最新两局前四），时间升序 */
const MIXED = [ranked(1, 'WON'), ranked(2, 'LOST'), bg(3, 6), bg(4, 3), bg(5, 1)];
const BG_ONLY = [bg(3, 6), bg(4, 3), bg(5, 1)];

const BG_BUCKET = {
  games: 3,
  placeN: 3,
  placeSum: 10,
  top4: 2,
  top1: 1,
  places: [1, 0, 1, 0, 0, 1, 0, 0],
  heroes: {
    TB_BaconShop_HERO_56: { name: '英雄甲', games: 3, placeN: 3, placeSum: 10, top4: 2, top1: 1 },
  },
};
const month = '2026-09';
const FACETS = {
  gameTypes: ['GT_BATTLEGROUNDS', 'GT_RANKED'],
  myClasses: ['MAGE'],
  formatTypes: ['FT_STANDARD'],
  months: [month],
  oppClasses: ['DRUID'],
};
/** 宿主按新口径汇总的摘要：顶层 / 月份 / 连胜只含两局构筑，战棋只在 bg 桶 */
const MIXED_SUMMARY = {
  w: 1,
  l: 1,
  tied: 0,
  total: 2,
  byClass: { MAGE: { w: 1, l: 1, tied: 0, total: 2 } },
  vsClass: { DRUID: { w: 1, l: 1, tied: 0, total: 2 } },
  months: { [month]: { w: 1, l: 1, tied: 0, total: 2 } },
  byCoin: {},
  byDuration: { mid: { w: 1, l: 1, tied: 0, total: 2 } },
  facets: FACETS,
  firstTs: MIXED[0]!.ts,
  lastTs: MIXED[4]!.ts,
  streak: { result: 'LOST', count: 1 },
  bg: BG_BUCKET,
  scope: 'active',
};
const BG_ONLY_SUMMARY = {
  ...MIXED_SUMMARY,
  w: 0,
  l: 0,
  total: 0,
  byClass: {},
  vsClass: {},
  months: {},
  byDuration: {},
  firstTs: BG_ONLY[0]!.ts,
  streak: undefined,
};

async function setup(doc: Doc): Promise<{
  state: StateModule;
  matches: MatchesModule;
  filters: FiltersModule;
}> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    lang: 'zh-CN',
    i18n: ZH,
    settings: { streamerMode: false },
    hs: {},
    game: {},
  }));
  const state = await importRenderer<StateModule>('appMatches/state.js');
  const matches = await importRenderer<MatchesModule>('appMatches.js');
  const filters = await importRenderer<FiltersModule>('appMatches/filters.js');
  matches.initAppMatches({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      getMatchSummary: () => new Promise(() => {}),
      getMatchPage: () => new Promise(() => {}),
    },
    syncActionButtons: () => {},
    reconcileMainCardPop: () => {},
    renderDeckLibIfLoaded: () => {},
    scheduleRender: () => {},
  });
  return { state, matches, filters };
}

/** 换一份缓存 / 摘要后整页重画（指纹清掉，免得早退） */
function show(
  h: Awaited<ReturnType<typeof setup>>,
  cache: unknown[],
  summary: unknown,
  rev: number,
): void {
  Object.assign(h.state.st, {
    matchesCache: cache,
    matchesTotal: cache.length,
    matchesDisplayLimit: 50,
    matchesRev: rev,
    matchesSummary: summary,
    matchesSummaryKey: summary ? h.filters.matchFilterKey() : '',
    lastMatchesFp: '',
    lastMatchesBaseFp: '',
  });
  h.state.st.expandedMatchKeys.clear();
  h.state.st.matchReplayStep.clear();
  h.matches.renderMatches();
}

const text = (doc: Doc, sel: string): string =>
  ((doc.querySelector(sel) as HTMLElement | null)?.textContent ?? '').trim();
const el = (doc: Doc, sel: string): HTMLElement => doc.querySelector(sel) as unknown as HTMLElement;

/** 摘要未到（IR2-A-01）：指标卡四格都是「—」带加载态，战棋统计卡收起；表格照常列出已加载的局 */
function assertPending(doc: Doc, rows: number): void {
  for (const sel of ['#winrate', '#matches-games', '#matches-streak-n', '#matches-bg-avg']) {
    assert.equal(text(doc, sel), '—', `${sel}：摘要未到不现算`);
    assert.ok(el(doc, sel).classList.contains('loading'), `${sel}：带加载态`);
  }
  assert.equal(text(doc, '#matches-games-sub'), ZH['matches.summaryLoading']);
  assert.equal(el(doc, '#matches-bg-stats').classList.contains('hidden'), true);
  // IR2-E-23：只有战棋局时的战棋四格也只认摘要——摘要未到不出，构筑四格照常出「—」骨架
  assert.equal(el(doc, '#matches-bg-metrics').classList.contains('hidden'), true);
  assert.equal(el(doc, '#matches-metrics').classList.contains('hidden'), false);
  assert.equal(doc.querySelectorAll('#matches-body tr.match-row').length, rows);
}

test('IR-H2-04：战绩页总胜负 / 场次 / 趋势 / 连胜只算非战棋，战棋局另计并在指标卡④ 给场均名次 + 前四率', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h = await setup(doc);
    // IR2-A-01：摘要未到时是骨架，不再有「本地回退」一条路
    show(h, MIXED, null, 2);
    assertPending(doc, 5);
    for (const [label, summary] of [['摘要', MIXED_SUMMARY]] as const) {
      show(h, MIXED, summary, 1);
      assert.equal(text(doc, '#winrate'), '50.0%', `${label}：胜率只算两局构筑（旧 60%）`);
      assert.match(text(doc, '#winrate-sub'), /^1-1/, `${label}：战绩 1-1（旧 3-2）`);
      assert.equal(text(doc, '#matches-games'), '2', `${label}：场次只数构筑（旧 5）`);
      assert.equal(
        text(doc, '#matches-games-sub'),
        fill('matches.gamesExclBg', { n: 3 }),
        `${label}：场次副行说明另有 3 局战棋不计入胜负`,
      );
      // 连胜只看构筑：最新一局构筑是负（旧实现把最新两局战棋前四算成连胜 2）
      assert.equal(text(doc, '#matches-streak-n'), '1', `${label}：连败 1`);
      assert.ok(el(doc, '#matches-streak').classList.contains('err'), `${label}：连败胶囊`);
      // 趋势柱：这个月的胜负构成是 1 胜 1 负（旧 3 胜 2 负）；flex 简写读回是「1 1 0%」，比 flexGrow
      assert.equal(el(doc, '#matches-trend-chart .trend-fill.win').style.flexGrow, '1', label);
      assert.equal(el(doc, '#matches-trend-chart .trend-fill.loss').style.flexGrow, '1', label);
      assert.match(
        el(doc, '#matches-trend-chart').getAttribute('aria-label') ?? '',
        /2场/,
        `${label}：趋势按月场次只数构筑`,
      );
      // 战棋单独：场均名次 (6+3+1)/3 = 3.3，前四率 2/3 = 67%，样本 3 局
      assert.equal(text(doc, '#matches-bg-avg'), '3.3', label);
      assert.equal(
        text(doc, '#matches-bg-avg-sub'),
        fill('matches.bgAvgSub', { rate: 67, n: 3 }),
        `${label}：指标卡④ 副行写前四率 · 样本局数`,
      );
      assert.equal(el(doc, '#matches-bg-stats').classList.contains('hidden'), false, label);
      // 表格照常列出全部五局（结果列战棋写名次）
      assert.equal(doc.querySelectorAll('#matches-body tr.match-row').length, 5, label);
      // IR2-D-14：战棋局「我方」格带英雄 id（悬停出英雄大图，与战棋英雄表同一出口），构筑局不带
      assert.deepEqual(
        [...doc.querySelectorAll('#matches-body tr.match-row > td:nth-child(3)')].map(
          (td) => (td as unknown as HTMLElement).dataset.cardId ?? '',
        ),
        ['TB_BaconShop_HERO_56', 'TB_BaconShop_HERO_56', 'TB_BaconShop_HERO_56', '', ''],
        `${label}：新→旧三局战棋、两局构筑`,
      );
    }
  });
});

test('IR-H2-04：只有战棋局——胜率格空态并说明战棋按名次统计，场次「—」，趋势 / 分项隐藏，战棋指标照常', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h = await setup(doc);
    show(h, BG_ONLY, null, 4);
    assertPending(doc, 3);
    assert.equal(
      (doc.querySelector('.matches-trend') as HTMLElement | null)?.style.display,
      'none',
      '摘要未到且没有非战棋局：趋势卡收起',
    );
    for (const [label, summary] of [['摘要', BG_ONLY_SUMMARY]] as const) {
      show(h, BG_ONLY, summary, 3);
      const wr = el(doc, '#winrate');
      assert.equal(wr.textContent, '—', `${label}：胜率空态（旧 67%）`);
      assert.ok(wr.classList.contains('empty'), label);
      assert.equal(
        text(doc, '#winrate-sub'),
        ZH['matches.bgNoWinrate'],
        `${label}：胜负格空态说明「战棋按名次统计」，不是「没有对局」`,
      );
      assert.equal(text(doc, '#matches-games'), '—', `${label}：场次只数非战棋`);
      assert.equal(text(doc, '#matches-games-sub'), fill('matches.gamesExclBg', { n: 3 }), label);
      assert.equal(text(doc, '#matches-streak-n'), '—', `${label}：战棋前四不算连胜`);
      assert.equal(
        (doc.querySelector('.matches-trend') as HTMLElement | null)?.style.display,
        'none',
        `${label}：没有胜负可画，趋势卡隐藏`,
      );
      assert.equal(
        (doc.querySelector('.stats-grid') as HTMLElement | null)?.style.display,
        'none',
        label,
      );
      assert.equal(text(doc, '#matches-bg-avg'), '3.3', `${label}：战棋场均照常`);
      assert.equal(text(doc, '#matches-bg-avg-sub'), fill('matches.bgAvgSub', { rate: 67, n: 3 }));
      assert.equal(el(doc, '#matches-bg-stats').classList.contains('hidden'), false, label);
      // IR2-E-23（用户裁决）：上面那组构筑格此时恒「—」，整行收起；同一位置换成战棋四格
      assert.equal(el(doc, '#matches-metrics').classList.contains('hidden'), true, label);
      assert.equal(el(doc, '#matches-bg-metrics').classList.contains('hidden'), false, label);
      assert.equal(text(doc, '#matches-bgm-games-label'), ZH['matches.metric.bgGames']);
      assert.equal(text(doc, '#matches-bgm-games'), '3', `${label}：战棋局数`);
      assert.equal(text(doc, '#matches-bgm-avg'), '3.3', `${label}：平均名次 (6+3+1)/3`);
      assert.equal(text(doc, '#matches-bgm-rate-label'), ZH['matches.bgTop4']);
      assert.equal(text(doc, '#matches-bgm-rate'), '67%', `${label}：前四率 2/3`);
      assert.equal(text(doc, '#matches-bgm-best'), '1', `${label}：最佳名次（名次墙第一个非零档）`);
    }
    // 回到混合范围：战棋四格收起、构筑四格回来（二选一）
    show(h, MIXED, MIXED_SUMMARY, 5);
    assert.equal(el(doc, '#matches-bg-metrics').classList.contains('hidden'), true);
    assert.equal(el(doc, '#matches-metrics').classList.contains('hidden'), false);
    // IR2-D-14：英雄皮肤 id 归到基础英雄（口径同 Rust bg_hero_base_id / 摘要的英雄聚合）
    show(
      h,
      [{ ...BG_ONLY[0]!, sourceKey: 'bg-skin', bgHeroCardId: 'TB_BaconShop_HERO_49_SKIN_A' }],
      BG_ONLY_SUMMARY,
      6,
    );
    assert.equal(
      el(doc, '#matches-body tr.match-row > td:nth-child(3)').dataset.cardId,
      'TB_BaconShop_HERO_49',
    );
  });
});

/* ───────────────────────── 分享图 ───────────────────────── */

interface ShareModule {
  buildShareImageDataUrl(summary: unknown): string;
}
interface Op {
  op: string;
  args: unknown[];
  font: unknown;
}

/** 记录型 2D context（同 rendererShare.test.ts）：只关心 fillText 的文案与字号 */
function fakeContext(ops: Op[]): Record<string, unknown> {
  const state: Record<string, unknown> = { fillStyle: '', font: '', strokeStyle: '', lineWidth: 1 };
  return new Proxy(state, {
    get(target, key: string) {
      if (key in target) return target[key];
      if (key === 'measureText') return (s: string) => ({ width: s.length * 10 });
      return (...args: unknown[]) => {
        ops.push({ op: key, args, font: target.font });
      };
    },
    set(target, key: string, value) {
      target[key] = value;
      return true;
    },
  });
}

async function shareTexts(
  win: DomContext['window'],
  summary: unknown,
): Promise<{ text: string; font: string }[]> {
  const share = await importRenderer<ShareModule>('appMatches/share.js');
  const ops: Op[] = [];
  const proto = win.HTMLCanvasElement.prototype as unknown as Record<string, unknown>;
  const orig = { getContext: proto.getContext, toDataURL: proto.toDataURL };
  proto.getContext = () => fakeContext(ops);
  proto.toDataURL = () => 'data:image/png;base64,';
  try {
    share.buildShareImageDataUrl(summary);
  } finally {
    Object.assign(proto, orig);
  }
  return ops
    .filter((o) => o.op === 'fillText')
    .map((o) => ({ text: String(o.args[0]), font: String(o.font) }));
}

test('IR-H2-04：分享图的场次 / 胜率 / 月度趋势只算非战棋，另起一块写战棋场均名次 + 前四率', async () => {
  await withDom('<div></div>', async ({ window: win }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: ZH }));
    // IR2-A-01：分享图只画摘要（摘要就绪前按钮禁用），不再有本地回退一条路
    for (const [label, summary] of [['摘要', MIXED_SUMMARY]] as const) {
      const texts = await shareTexts(win, summary);
      const big = texts.filter((x) => /^600 40px /.test(x.font)).map((x) => x.text);
      assert.deepEqual(
        big,
        ['2', '50%', '3.3'],
        `${label}：场次 2 / 胜率 50%（旧 5 / 60%）/ 战棋场均 3.3`,
      );
      const all = texts.map((x) => x.text);
      assert.ok(all.includes('1-1'), `${label}：战绩 1-1`);
      assert.ok(all.includes(ZH['share.gamesExclBg']!), `${label}：有战棋时场次标签写「不含战棋」`);
      assert.ok(all.includes(ZH['share.bg']!), `${label}：战棋块标签`);
      assert.ok(
        all.includes(fill('matches.bgAvgSub', { rate: 67, n: 3 })),
        `${label}：前四率 · 样本`,
      );
    }

    // 只有战棋：胜负两块写「—」，不画战绩；战棋块照常
    const bgOnly = await shareTexts(win, BG_ONLY_SUMMARY);
    const big = bgOnly.filter((x) => /^600 40px /.test(x.font)).map((x) => x.text);
    assert.deepEqual(big, ['—', '—', '3.3']);
    assert.ok(!bgOnly.some((x) => /^\d+-\d+/.test(x.text)), '只有战棋时不画「0-0」战绩');
    // IR2-E-22：下半幅换成战棋内容——英雄前四率 + 名次墙，图上不再出现「暂无对局数据」
    const bgTexts = bgOnly.map((x) => x.text);
    assert.ok(!bgTexts.includes(ZH['share.noData']!), '只有战棋时下半幅不该写「暂无对局数据」');
    assert.ok(!bgTexts.includes(ZH['share.byClass']!), '只有战棋时不画「分职业胜率」');
    assert.ok(!bgTexts.includes(ZH['share.trend']!), '只有战棋时不画「月度趋势」');
    assert.ok(bgTexts.includes(ZH['share.bgHeroes']!), '英雄前四率块');
    assert.ok(bgTexts.includes('英雄甲'), '英雄名');
    assert.ok(
      bgTexts.includes(fill('share.bgHeroLine', { avg: '3.3', rate: 67 })),
      '场均 · 前四率',
    );
    assert.ok(bgTexts.includes(ZH['matches.bgPlaceWall']!), '名次墙块');
    for (const place of ['1', '2', '3', '4', '5', '6', '7', '8'])
      assert.ok(bgTexts.includes(place), `名次墙缺第 ${place} 档标签`);

    // 没有战棋局：不画战棋块，场次标签仍是「总场次」
    const noBg = await shareTexts(win, {
      ...MIXED_SUMMARY,
      bg: { ...BG_BUCKET, games: 0, placeN: 0, placeSum: 0, top4: 0, top1: 0, heroes: {} },
    });
    const labels = noBg.map((x) => x.text);
    assert.ok(labels.includes(ZH['share.games']!));
    assert.ok(!labels.includes(ZH['share.bg']!), '没有战棋局不画战棋块');
  });
});
