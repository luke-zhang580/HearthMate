/**
 * r5 主窗修复的模块级用例（不起主窗入口）：
 * IR-H2-11（卡库下载字节可读）、IR-G1c-05（race.* 覆盖构筑 / 竞技场种族）、IR-E-04（计数器 tone 表与
 * 悬浮层同表）、IR-H2-10（带计数的键补 `.one` 并走复数）、IR-H2-09（竞技场参考榜空态按原因分文案）、
 * IR-E-14 ③（竞技场轮次模式改写失败有提示）、IR-E-10（段位折线不混画标准 / 狂野）、
 * IR-E-10-r1（最近一局所在赛制点数不足时改画上一个点数够的赛制并写明）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { EN, ZH } from './fixtures/entry';
import { formatByteCount } from '../shared/format.js';
import { COUNTER_TONES, SPECIAL_COUNTER_IDS, SPECIAL_COUNTER_TONE } from '../shared/counters.js';

type Doc = DomContext['document'];

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

/* ───────────────────────── IR-H2-11 ───────────────────────── */

test('IR-H2-11：卡库下载进度按 KB / MB / GB 自动换单位、保留 1 位小数，不再「12,345,678 B」', async () => {
  assert.equal(formatByteCount(0, 'en-US'), '0 B');
  assert.equal(formatByteCount(512, 'en-US'), '512 B');
  assert.equal(formatByteCount(1536, 'en-US'), '1.5 KB');
  assert.equal(formatByteCount(12_345_678, 'en-US'), '11.8 MB');
  assert.equal(formatByteCount(41_943_040, 'en-US'), '40.0 MB');
  assert.equal(formatByteCount(1_610_612_736, 'en-US'), '1.5 GB');
  // 进位按保留 1 位之后判：1023.96 KB 写 1.0 MB
  assert.equal(formatByteCount(1_048_535, 'en-US'), '1.0 MB');
  // 坏值不抛
  assert.equal(formatByteCount(Number.NaN, 'en-US'), '0 B');
  assert.equal(formatByteCount(-5, 'en-US'), '0 B');

  const status = await importRenderer<{
    cardsDownloadingText(
      db: Record<string, unknown>,
      lang: string,
      t: (key: string) => string,
      fmt: (key: string, vars: Record<string, string | number>) => string,
    ): string;
  }>('ui/cardsStatus.js');
  const text = status.cardsDownloadingText(
    {
      status: 'downloading',
      locale: 'zhCN',
      count: 0,
      downloadedBytes: 12_345_678,
      totalBytes: 41_943_040,
    },
    'zh-CN',
    (k) => ZH[k] ?? k,
    (k, vars) => fill(ZH[k] ?? k, vars),
  );
  assert.equal(
    text,
    fill(ZH['cards.downloadingProgress']!, { received: '11.8 MB', total: '40.0 MB', percent: 29 }),
  );
  assert.doesNotMatch(text, /\d{1,3}(,\d{3})+ B/, `仍按字节原数显示：${text}`);
});

/* ───────────────────────── IR-G1c-05 ───────────────────────── */

test('IR-G1c-05：race.* 覆盖卡库里可收集卡用到的全部种族（含构筑 / 竞技场的图腾），两种语言成对', () => {
  const snap = JSON.parse(
    zlib
      .gunzipSync(fs.readFileSync(path.join(ROOT, 'data/cards-snapshot-enUS.json.gz')))
      .toString('utf8'),
  ) as { cards: { collectible?: boolean; races?: string[]; race?: string }[] };
  const races = new Set<string>();
  for (const c of snap.cards) {
    if (!c.collectible) continue;
    for (const r of c.races ?? (c.race ? [c.race] : [])) races.add(r);
  }
  assert.ok(races.size >= 10, `只收集到 ${races.size} 个种族，扫描不作数`);
  assert.ok(races.has('TOTEM'), '前提：卡库里有可收集的图腾随从');
  for (const [lang, dict] of [
    ['zh-CN', ZH],
    ['en-US', EN],
  ] as const) {
    const missing = [...races].filter((r) => !(`race.${r}` in dict));
    assert.deepEqual(missing, [], `${lang} 缺 race.* 键（竞技场协同 / 计数器会露出原始枚举）`);
  }
  assert.equal(ZH['race.TOTEM'], '图腾');
  assert.equal(EN['race.TOTEM'], 'Totem');
});

/* ───────────────────────── IR-E-04 ───────────────────────── */

test('IR-E-04：设置页计数器五小节的分类表与悬浮层 COUNTER_SPECS 的 tone 逐项一致', () => {
  const hud = read('src/renderer/src/overlayHud.ts');
  const start = hud.indexOf('const COUNTER_SPECS');
  assert.ok(start > 0, '找不到 COUNTER_SPECS');
  const body = hud.slice(start);
  const re =
    /\{\s*id:\s*'(\w+)',[\s\S]*?tone:\s*'(\w+)'|(?:cardCounter|synergyCounter)\(\s*'(\w+)',\s*'(\w+)'/g;
  const fromHud = new Map<string, string>();
  for (const m of body.matchAll(re)) {
    const id = m[1] ?? m[3]!;
    const tone = m[2] ?? m[4]!;
    if (!fromHud.has(id)) fromHud.set(id, tone === 'game' ? 'match' : tone);
  }
  assert.equal(fromHud.size, SPECIAL_COUNTER_IDS.length, `悬浮层表只解析出 ${fromHud.size} 项`);
  for (const id of SPECIAL_COUNTER_IDS)
    assert.equal(SPECIAL_COUNTER_TONE[id], fromHud.get(id), `${id} 的小节与悬浮层 tone 不一致`);
  for (const tone of COUNTER_TONES)
    assert.ok(
      SPECIAL_COUNTER_IDS.some((id) => SPECIAL_COUNTER_TONE[id] === tone),
      `${tone} 小节是空的`,
    );
  // 五个小节在 index.html 里都有宿主
  const html = read('src/renderer/index.html');
  for (const tone of COUNTER_TONES)
    assert.match(html, new RegExp(`class="counter-tone-rows" data-tone="${tone}"`));
});

/* ───────────────────────── IR-H2-10 ───────────────────────── */

test('IR-H2-10：arena.highWinList / arena.seasonAvgWins / skin.msg.ok 补 .one，调用点走 fmtPlural', () => {
  for (const key of ['arena.highWinList', 'arena.seasonAvgWins', 'skin.msg.ok']) {
    assert.ok(EN[`${key}.one`], `en-US 缺 ${key}.one`);
    assert.ok(ZH[`${key}.one`], `zh-CN 缺 ${key}.one（两种语言键集要一致）`);
  }
  assert.doesNotMatch(EN['arena.highWinList.one']!, /\bruns\b/);
  assert.doesNotMatch(EN['arena.seasonAvgWins.one']!, /\bwins\b/);
  assert.doesNotMatch(EN['skin.msg.ok.one']!, /\btokens\b/);
  assert.match(read('src/renderer/src/appSettings.ts'), /fmtPlural\('skin\.msg\.ok'/);
  const arena = read('src/renderer/src/appArena.ts');
  assert.match(arena, /fmtPlural\('arena\.highWinList'/);
  assert.match(arena, /fmtPlural\('arena\.seasonAvgWins'/);
});

/* ───────────────────────── 竞技场（IR-H2-09 / IR-H2-10 / IR-E-14 ③） ───────────────────────── */

interface ArenaModule {
  initAppArena(host: Record<string, unknown>): void;
  renderArena(): void;
  maybeRefetchArena(force?: boolean): Promise<void>;
}

interface CardRowModule {
  buildCardRow(
    style: { rowClass: string; premiumNameTitle: (n: string, q: string) => string },
    opts: Record<string, unknown>,
  ): HTMLElement;
}

/** 键名即文案：断言直接比键 */
const KEYS = new Proxy({} as Record<string, string>, {
  get: (_t, key: string) => (key === 'cloud.wr' ? '{n}%' : key),
});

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

function arenaState(
  patch: Record<string, unknown>,
  i18n = KEYS,
  lang = 'zh-CN',
): Record<string, unknown> {
  return {
    lang,
    i18n,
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
  api: Record<string, unknown> = {},
): Promise<{ arena: ArenaModule; calls: { getArenaRuns: number } }> {
  const ctx = await importRenderer<{ initSharedState(g: () => unknown): void }>(
    'shared/context.js',
  );
  ctx.initSharedState(() => state);
  const cardRow = await importRenderer<CardRowModule>('shared/cardRow.js');
  const arena = await importRenderer<ArenaModule>('appArena.js');
  const calls = { getArenaRuns: 0 };
  arena.initAppArena({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      getArenaRuns: () => {
        calls.getArenaRuns += 1;
        return Promise.resolve(runs);
      },
      ...api,
    },
    mkDeckRow: (opts: Record<string, unknown>) =>
      cardRow.buildCardRow({ rowClass: 'deck-row', premiumNameTitle: (n: string) => n }, opts),
    reconcileMainCardPop: () => {},
  });
  return { arena, calls };
}

/** 参考榜空态：`.arena-ref-body` 里那条 `.note` 的文案与动作 */
function refNote(doc: Doc): { tone: string; text: string; act: string } {
  const note = doc.querySelector('.arena-ref-body .note') as HTMLElement | null;
  assert.ok(note, '参考榜空态没画出来');
  return {
    tone: [...note.classList].find((c) => c !== 'note') ?? '',
    text: (note.querySelector('span')?.textContent ?? '').trim(),
    act: (note.querySelector('button')?.textContent ?? '').trim(),
  };
}

test('IR-H2-09：参考榜为空按原因分文案 —— 云统计关 / 拉取失败 / 该职业无数据 / 未选模式 / 拉取中', async () => {
  const cases: [string, Record<string, unknown>, Record<string, unknown>, string, string][] = [
    [
      // IR2-E-39：按钮只是跳到设置行，文案写「去设置」而不是「重新启用」
      '云统计关着 → 去设置',
      { settings: { cloudStatsEnabled: false } },
      {},
      'arena.refEmpty.cloudOff',
      'act.goSettings',
    ],
    [
      '云端降级 → 失败 + 重试',
      { cloud: { degraded: true } },
      { mode: 'normal' },
      'arena.refEmpty.fetchFailed',
      'act.retry',
    ],
    [
      '宿主给了空表 → 该职业无数据',
      {},
      { mode: 'normal', refCards: [] },
      'arena.refEmpty.noClassData',
      '',
    ],
    // IR2-G-24：模式未定是「首局后自动确定」，不是待处理的警告
    ['没选模式 → 首局后自动确定', {}, {}, 'arena.refEmpty.autoMode', ''],
    [
      // IR2-E-39：拉取中不再同时给「重试」（真失败走云端降级那一支）
      '已开云统计、已选模式、表还没到 → 拉取中',
      {},
      { mode: 'underground' },
      'arena.refEmpty.loading',
      '',
    ],
  ];
  for (const [name, statePatch, runPatch, text, act] of cases) {
    await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
      const { arena, calls } = await setupArena(doc, arenaState(statePatch), [run(runPatch)]);
      await arena.maybeRefetchArena(true);
      const note = refNote(doc);
      assert.equal(note.text, text, `${name}：${note.text}`);
      assert.equal(note.act, act, `${name}：动作是「${note.act}」`);
      assert.notEqual(note.text, 'arena.refEmpty', `${name}：仍是一刀切的旧文案`);
      if (act === 'act.retry') {
        const before = calls.getArenaRuns;
        (doc.querySelector('.arena-ref-body .note button') as unknown as HTMLElement).click();
        await new Promise((r) => setTimeout(r, 0));
        assert.equal(calls.getArenaRuns, before + 1, `${name}：「重试」没有重拉`);
      }
    });
  }
});

test('IR-H2-10：英文竞技场页 1 套高胜 / 场均 1 胜读单数', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const state = arenaState(
      {
        hs: { arenaSeason: { games: 1, wins: 1, losses: 3, avgWins: 1, highWins: 0, startTs: 0 } },
      },
      EN,
      'en-US',
    );
    const { arena } = await setupArena(doc, state, [
      run({ id: 'r-high', done: true, format: 'normal', mode: 'normal', wins: 5, losses: 1 }),
    ]);
    await arena.maybeRefetchArena(true);
    const high = (doc.querySelector('.arena-high-wins .arena-season')?.textContent ?? '').trim();
    assert.equal(high, fill(EN['arena.highWinList.one']!, { n: 1 }), `高胜列表标题：${high}`);
    const tips = [...doc.querySelectorAll('[data-tip]')].map((el) => el.getAttribute('data-tip'));
    assert.ok(
      tips.includes(fill(EN['arena.seasonAvgWins.one']!, { n: 1 })),
      `场均胜场提示没读单数：${tips.join(' | ')}`,
    );
  });
});

test('IR-E-14：竞技场轮次模式改写失败（轮次不存在 / 宿主拒绝）回退并提示，不再静默', async () => {
  for (const [reply, key] of [
    [() => Promise.resolve('notfound'), 'arena.mode.notFound'],
    [() => Promise.reject(new Error('host panicked')), 'arena.mode.saveFailed'],
  ] as const) {
    await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
      const { arena } = await setupArena(doc, arenaState({}), [run({ mode: 'normal' })], {
        setArenaMode: reply,
      });
      await arena.maybeRefetchArena(true);
      const sel = doc.querySelector('.arena-mode-select') as unknown as HTMLElement & {
        value: string;
      };
      assert.ok(sel, '模式下拉没画出来');
      sel.value = 'underground';
      const Ev = (doc.defaultView as unknown as { Event: new (t: string) => unknown }).Event;
      sel.dispatchEvent(new Ev('change') as never);
      await new Promise((r) => setTimeout(r, 0));
      assert.equal(sel.value, 'normal', '失败后应回退到原模式');
      const toast = (doc.querySelector('#toast-host .toast:last-child')?.textContent ?? '').trim();
      assert.ok(toast.includes(key), `没有失败提示：「${toast}」`);
    });
  }
});

/* ───────────────────────── IR-E-10 ───────────────────────── */

test('IR-E-10：段位折线只画最近一局所在赛制，标准 / 狂野不交错成锯齿，其余局数写在下面', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<{ initSharedState(g: () => unknown): void }>(
      'shared/context.js',
    );
    ctx.initSharedState(() => ({
      lang: 'zh-CN',
      i18n: {
        'matches.rankTrend': '段位走势',
        'matches.rankTrendAria': '段位走势：{n} 个点，最近 {last}',
        'matches.rankTrendOtherFormats': '只画{format}；另有 {n} 局',
        'ft.FT_STANDARD': '标准',
        'ft.FT_WILD': '狂野',
      },
      settings: {},
    }));
    const state = await importRenderer<{ setHost(h: Record<string, unknown>): void }>(
      'appMatches/state.js',
    );
    state.setHost({ $: (sel: string) => doc.querySelector(sel) });
    const charts = await importRenderer<{ renderMatchCharts(recs: unknown[]): void }>(
      'appMatches/charts.js',
    );
    const base = {
      result: 'WON',
      myClass: 'MAGE',
      oppClass: 'HUNTER',
      turns: 5,
      gameType: 'GT_RANKED',
    };
    const std = { ...base, formatType: 'FT_STANDARD' };
    const wild = { ...base, formatType: 'FT_WILD' };
    charts.renderMatchCharts([
      { ...std, ts: 1_750_000_000_000, rank: { league: 3, stars: 2 } },
      { ...wild, ts: 1_750_000_100_000, rank: { legend: 1000 } },
      { ...std, ts: 1_750_000_200_000, rank: { league: 3, stars: 1 } },
      { ...wild, ts: 1_750_000_300_000, rank: { legend: 900 } },
      { ...std, ts: 1_750_000_400_000, rank: { league: 2, stars: 5 } },
    ]);
    const poly = doc.querySelector('#matches-rank-chart svg.rank-spark polyline');
    assert.ok(poly, '折线没画出来');
    const points = (poly.getAttribute('points') ?? '').trim().split(/\s+/);
    assert.equal(points.length, 3, `标准 / 狂野混画成 ${points.length} 个点`);
    const note = (
      doc.querySelector('#matches-rank-chart .rank-spark-note')?.textContent ?? ''
    ).trim();
    assert.equal(note, '只画标准；另有 2 局');
    // 只有一种赛制时不加说明
    charts.renderMatchCharts([
      { ...std, ts: 1_750_000_000_000, rank: { league: 3, stars: 2 } },
      { ...std, ts: 1_750_000_200_000, rank: { league: 3, stars: 1 } },
    ]);
    assert.equal(doc.querySelector('#matches-rank-chart .rank-spark-note'), null);
  });
});

test('IR-E-10-r1：最近一局所在赛制不足 2 个段位点时改画上一个点数够的赛制并写明，不再整块消失', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<{ initSharedState(g: () => unknown): void }>(
      'shared/context.js',
    );
    ctx.initSharedState(() => ({
      lang: 'zh-CN',
      i18n: {
        'matches.rankTrend': '段位走势',
        'matches.rankTrendAria': '段位走势：{n} 个点，最近 {last}',
        'matches.rankTrendOtherFormats': '只画{format}；另有 {n} 局',
        'matches.rankTrendFallback': '改画{format}：最近一局的{latest}不足 2 点；另有 {n} 局',
        'ft.FT_STANDARD': '标准',
        'ft.FT_WILD': '狂野',
        'ft.FT_CLASSIC': '经典',
      },
      settings: {},
    }));
    const state = await importRenderer<{ setHost(h: Record<string, unknown>): void }>(
      'appMatches/state.js',
    );
    state.setHost({ $: (sel: string) => doc.querySelector(sel) });
    const charts = await importRenderer<{ renderMatchCharts(recs: unknown[]): void }>(
      'appMatches/charts.js',
    );
    const base = {
      result: 'WON',
      myClass: 'MAGE',
      oppClass: 'HUNTER',
      turns: 5,
      gameType: 'GT_RANKED',
    };
    const at = (i: number): number => 1_750_000_000_000 + i * 100_000;
    const chart = doc.querySelector('#matches-rank-chart');
    assert.ok(chart, 'index.html 缺 #matches-rank-chart');
    const pointCount = (): number => {
      const poly = doc.querySelector('#matches-rank-chart svg.rank-spark polyline');
      return poly ? (poly.getAttribute('points') ?? '').trim().split(/\s+/).length : 0;
    };
    const noteText = (): string =>
      (doc.querySelector('#matches-rank-chart .rank-spark-note')?.textContent ?? '').trim();

    // 验收复现：23 局标准 + 最近 1 局狂野——修前 points.length<2 早退，整块隐藏、也没有说明
    const recs: Record<string, unknown>[] = [];
    for (let i = 0; i < 23; i += 1)
      recs.push({
        ...base,
        formatType: 'FT_STANDARD',
        ts: at(i),
        // 新口径的 StarLevel 带量程标记（IR2-C-01：无标记的 stars == 10 按旧记录「不可靠」处理、不进折线）
        rank: { league: 3, stars: (i % 10) + 1, starScale: 50 },
      });
    recs.push({ ...base, formatType: 'FT_WILD', ts: at(23), rank: { legend: 500 } });
    charts.renderMatchCharts(recs);
    assert.ok(!chart.classList.contains('hidden'), '最近一局所在赛制只有 1 点时段位走势整块消失了');
    assert.equal(pointCount(), 23, '应改画标准的 23 个点');
    assert.equal(noteText(), '改画标准：最近一局的狂野不足 2 点；另有 1 局');

    // 多个赛制都够 2 点：取「自己最近一局」最晚的那个（狂野 3 点），不是点数最多的（标准 10 点）
    const mixed: Record<string, unknown>[] = [];
    for (let i = 0; i < 10; i += 1)
      mixed.push({ ...base, formatType: 'FT_STANDARD', ts: at(i), rank: { league: 4, stars: 2 } });
    for (let i = 10; i < 13; i += 1)
      mixed.push({ ...base, formatType: 'FT_WILD', ts: at(i), rank: { league: 2, stars: 3 } });
    mixed.push({ ...base, formatType: 'FT_CLASSIC', ts: at(13), rank: { league: 5, stars: 1 } });
    charts.renderMatchCharts(mixed);
    assert.equal(pointCount(), 3, '应改画「上一个点数够的赛制」狂野的 3 个点');
    assert.equal(noteText(), '改画狂野：最近一局的经典不足 2 点；另有 11 局');

    // 最近一局所在赛制本身够 2 点：维持 IR-E-10 的原样（只画它 + 原说明）
    charts.renderMatchCharts([
      ...mixed,
      { ...base, formatType: 'FT_CLASSIC', ts: at(14), rank: { league: 5, stars: 2 } },
    ]);
    assert.equal(pointCount(), 2);
    assert.equal(noteText(), '只画经典；另有 13 局');

    // 所有赛制都不足 2 点：确实没有线可画，照旧隐藏
    charts.renderMatchCharts([
      { ...base, formatType: 'FT_STANDARD', ts: at(0), rank: { league: 3, stars: 2 } },
      { ...base, formatType: 'FT_WILD', ts: at(1), rank: { legend: 900 } },
    ]);
    assert.ok(chart.classList.contains('hidden'), '两种赛制各 1 点时不该硬画一条线');
  });
});
