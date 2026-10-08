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
import { errorText } from '../shared/format.js';
import { OVERLAY_IGNORE_CLOSEST_SEL, hsArtTileCss, ingestAlertKeys } from '../shared/overlay.js';
import { makeScopedSlot } from '../shared/scopedSlot.js';
import { arenaHighWinRuns } from '../shared/arena.js';

/*
 * r15（删 TS 主窗）：主窗专用共享模块的用例随模块删除——cache.setBounded（1 例）、deckBuilder（5 例，口径由
 * hm_contract::deck_rules::tests 与 hm-core collate 整理序用例锁）、fpSlices（3 例，主窗面板指纹；hm-ui 按信号
 * 细粒度重算，无指纹切片）、deckLibReload（1 例，hm-ui pages::decklib::model 的 memory_reload_* 用例）。
 */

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

test('L-23：本地玩家未解析在悬浮层与主窗状态区各有一行告警（源码锁 + i18n 键存在）', () => {
  const SRC = path.resolve(__dirname, '../../src');
  const deck = fs.readFileSync(path.join(SRC, 'renderer/src/overlayConstructed/deck.ts'), 'utf8');
  // 主窗状态区那一行（原锁 app.ts 的 state.game.localUnresolved 与 index.html 的 #st-local-unresolved-row）
  // r15 随 TS 主窗删除：宿主 hm_app::status_page 出这一行，hm-ui 状态页按宿主行表铺（status_page::tests::
  // row_table_matches_host_slots）；这里只留悬浮层一侧与两份文案键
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
