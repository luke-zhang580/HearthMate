/**
 * IR-G3-02：`src/shared` 的直接断言（归档 `src/main/test` 时一起被带走的那部分）。
 *
 * 独立审阅在 a36fd7c 统计：34 个 shared 导出曾被归档测试直接点名、归档后在 src/test 里一次都没出现，
 * 其中 23 个在渲染层生产路径上；三道跨模块锁没有替代——对手侧不可得 / 单例计数器表、
 * 「每个计数器 id 在悬浮层都登记了徽章」、皮肤出厂值 TS ↔ Rust。到 0ff825c，cardId 三个与
 * matches 三个（matchOppNameHits / isBattlegroundsType / matchRateFromWl）已由 contractVectors.test
 * 补上，bgView.BG_SIM_ITERS 随战斗模拟删除；本文件补其余 27 个（生产路径上的 17 个优先）。
 * 需要与 Rust 对拍的（cardArtCacheKey / cardArtUpstreamUrls）走 contractVectors.test 的 Rust 生成向量。
 *
 * r15（删 TS 主窗）：主窗专用模块 `curve.ts`（manaCurveBucket / picksToCurve）与 `settingsMeta.ts`
 * （SECRET_PLACEHOLDER / hsPathShapeValid）随主窗删除，两条用例随之删掉：分桶口径由
 * `hm_contract::deck_rules::tests::mana_curve_buckets_and_draft_curve` 锁；安装目录形状由宿主
 * `hm_app::settings::tests::hs_path_shape_and_normalize` 与 hm-ui `pages::settings::actions::tests::hs_path_shape` 锁；
 * 密钥占位符只剩宿主一份（`hm_app::settings::SECRET_PLACEHOLDER`，hm-ui 不自带副本，回写的占位值由宿主识别）。
 *
 * 每组写明「回退时哪条会红」，便于抽查。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { arenaOfferWrTone } from '../shared/arena.js';
import {
  CARD_ART_SCHEME,
  artScheme,
  cardArtCacheKey,
  cardArtCss,
  cardArtUrl,
  normalizeCardArt,
  setArtScheme,
} from '../shared/cardArt.js';
import {
  OPP_UNAVAILABLE_COUNTER_IDS,
  SINGLETON_COUNTER_IDS,
  SPECIAL_COUNTER_IDS,
  counterSideAvailable,
  counterVisSelectValue,
  shouldShowCounter,
} from '../shared/counters.js';
import { countPlaysByCard, playsThroughStep } from '../shared/matches.js';
import { SKIN_SETTING_DEFAULTS } from '../shared/skin.js';

const REPO = path.resolve(__dirname, '../..');
const read = (rel: string): string =>
  fs.readFileSync(path.join(REPO, rel), 'utf8').replace(/\r\n/g, '\n');

/* ───────────────────── 计数器：三道跨模块锁里的前两道 ───────────────────── */

test('IR-G3-02：shouldShowCounter 三态（never 压过一切、always 显示 0、auto 交给协同判定）', () => {
  // 回退：never 不再压过 auto=true、或 undefined 不再按 auto 处理，这张表就红
  for (const [mode, auto, shown] of [
    ['never', true, false],
    ['never', false, false],
    ['always', false, true],
    ['always', true, true],
    ['auto', true, true],
    ['auto', false, false],
    [undefined, true, true],
    [undefined, false, false],
  ] as const) {
    assert.equal(shouldShowCounter(mode, auto), shown, `${mode} / auto=${auto}`);
  }
  // 设置页下拉：只认 always / never，其余（含大小写不符、空串）一律 auto
  for (const [value, vis] of [
    ['always', 'always'],
    ['never', 'never'],
    ['auto', 'auto'],
    ['', 'auto'],
    ['ALWAYS', 'auto'],
    ['hidden', 'auto'],
  ] as const) {
    assert.equal(counterVisSelectValue(value), vis, JSON.stringify(value));
  }
});

test('IR-G3-02 ①：对手侧不可得 / 单例计数器表——两集合都是 SPECIAL_COUNTER_IDS 的子集，设置页与悬浮层同表', () => {
  const all = new Set<string>(SPECIAL_COUNTER_IDS);
  assert.ok(SINGLETON_COUNTER_IDS.size > 0 && OPP_UNAVAILABLE_COUNTER_IDS.size > 0);
  for (const id of [...SINGLETON_COUNTER_IDS, ...OPP_UNAVAILABLE_COUNTER_IDS]) {
    assert.ok(all.has(id), `${id} 不在 SPECIAL_COUNTER_IDS 里（设置页不会渲染这一行）`);
  }
  for (const id of SINGLETON_COUNTER_IDS) {
    assert.ok(!OPP_UNAVAILABLE_COUNTER_IDS.has(id), `${id} 同时登记在两张表里`);
  }
  // 现行口径逐项钉死：改动任一集合都要同时看悬浮层与设置页（C-22 之前是三份手抄）
  assert.deepEqual([...SINGLETON_COUNTER_IDS].sort(), ['ceaseless']);
  assert.deepEqual([...OPP_UNAVAILABLE_COUNTER_IDS].sort(), ['discovers', 'dragonsInHand']);
  // 对手抽牌张数可得（oppCardsDrawn）：设置页此前把 drawn 也禁掉，是第三份手抄独有的过度限制
  assert.equal(counterSideAvailable('drawn', 'opp'), true);

  // 表驱动：我方恒可用；对手侧 = 不在两张表里
  let oppAvailable = 0;
  for (const id of SPECIAL_COUNTER_IDS) {
    assert.equal(counterSideAvailable(id, 'mine'), true, `${id} 我方侧`);
    const expected = !SINGLETON_COUNTER_IDS.has(id) && !OPP_UNAVAILABLE_COUNTER_IDS.has(id);
    assert.equal(counterSideAvailable(id, 'opp'), expected, `${id} 对手侧`);
    if (expected) oppAvailable++;
  }
  assert.equal(
    oppAvailable,
    SPECIAL_COUNTER_IDS.length - SINGLETON_COUNTER_IDS.size - OPP_UNAVAILABLE_COUNTER_IDS.size,
  );

  // r15：两个消费方都已删除——悬浮层一侧（overlayHud.ts 按侧跳过徽章）随 TS 悬浮层、设置页一侧（settingsCounters.ts
  // 禁用对手侧下拉）随 TS 主窗；宿主表与 hm-core 的对拍见 hm_core::counters::tests::counter_side_available_matches_the_shared_tables，
  // hm-ui 设置页读宿主 counters_ui 的「对手侧可设置」列。这里只剩共享表本身的口径。
});

// r15-del-ovl-ts：「IR-G3-02 ②：每个 SPECIAL_COUNTER_IDS 在悬浮层 COUNTER_SPECS 里恰好登记一次徽章」扫的是已删的
// overlayHud.ts → `crates/hm-core/src/counters/badges.rs` every_counter_id_has_exactly_one_badge_under_always（ledger §4.3 sharedModules 122）。

/* ───────────────────── 皮肤出厂值：TS 常量 ↔ 出厂设置夹具 ↔ Rust ───────────────────── */

test('IR-G3-02 ③：SKIN_SETTING_DEFAULTS 与出厂设置夹具的 12 个 skin* 键逐值相等（与 settings_compat 闭环）', () => {
  // 夹具 crates/hm-app/tests/fixtures/ts-default-settings.json 是 Rust AppSettings::default 的对拍面
  // （hm-app settings_compat 逐键比对）；这里把 TS 常量也钉到同一个夹具上，三者闭环。
  // 回退：只改 SKIN_SETTING_DEFAULTS.skinAccent（或 Rust 那边），「恢复默认外观」与全新安装
  // 拿到两种强调色——这条先红。
  const fixture = JSON.parse(
    read('crates/hm-app/tests/fixtures/ts-default-settings.json'),
  ) as Record<string, unknown>;
  const skinKeys = Object.keys(fixture)
    .filter((k) => k.startsWith('skin'))
    .sort();
  assert.equal(skinKeys.length, 12, `夹具里的 skin* 键是 ${skinKeys.join(', ')}`);
  assert.deepEqual(Object.keys(SKIN_SETTING_DEFAULTS).sort(), skinKeys);
  for (const key of skinKeys) {
    assert.deepEqual(
      (SKIN_SETTING_DEFAULTS as unknown as Record<string, unknown>)[key],
      fixture[key],
      `${key} 的出厂值 TS 与夹具（= Rust 默认）不一致`,
    );
  }
  // 「恢复默认外观吃的就是这份常量」原锁 TS 主窗 appSettings.ts（r15 删除）；hm-ui 设置页的「恢复默认外观」取
  // hm_contract::skin::SkinSettings::default()（pages/settings/skin/gallery.rs）
});

/* ───────────────────── 卡图地址（渲染层 card-art 协议） ───────────────────── */

test('IR-G3-02：卡图协议前缀可注入 / 复位，cardArtUrl / cardArtCss 只由归一后的请求决定', () => {
  assert.equal(CARD_ART_SCHEME, 'card-art');
  assert.equal(artScheme(), 'card-art://localhost/', '未注入时是 Linux / macOS 形态');
  try {
    // Windows / Android：WebView2 不支持自定义 scheme，Tauri 降级成 .localhost 子域
    setArtScheme('http://card-art.localhost/');
    assert.equal(artScheme(), 'http://card-art.localhost/');
    assert.equal(
      cardArtUrl({ cardId: 'CS2_029', kind: 'tile' }),
      'http://card-art.localhost/tile/CS2_029.png',
    );
  } finally {
    setArtScheme('');
  }
  assert.equal(artScheme(), 'card-art://localhost/', '传空串复位为默认');

  // 同一张图的等价请求只产生一个键（tile 没有语言 / 品质 / 尺寸维度；render 夹到白名单）
  const tile = normalizeCardArt({
    cardId: ' CS2_029 ',
    kind: 'tile',
    premium: 3,
    locale: 'enUS',
    size: 512,
  });
  assert.deepEqual(tile, {
    cardId: 'CS2_029',
    kind: 'tile',
    premium: 0,
    locale: 'zhCN',
    size: 256,
  });
  const render = normalizeCardArt({ cardId: 'EX1_145', kind: 'render', premium: 7, size: 1024 });
  assert.deepEqual(render, {
    cardId: 'EX1_145',
    kind: 'render',
    premium: 0,
    locale: 'zhCN',
    size: 256,
  });
  assert.equal(cardArtCacheKey(tile!), 'tile/CS2_029');
  assert.equal(
    cardArtCacheKey(
      normalizeCardArt({
        cardId: 'EX1_145',
        kind: 'render',
        premium: 2,
        locale: 'enUS',
        size: 512,
      })!,
    ),
    'render/enUS/512/EX1_145_diamond',
  );
  // cardId 白名单：[A-Za-z0-9_]{1,64}；拼不出合法键就给空串，调用方据此跳过而不是拼半截 URL
  for (const bad of ['', 'a b', '../x', 'X'.repeat(65), 'a)b', '火球术']) {
    assert.equal(normalizeCardArt({ cardId: bad, kind: 'tile' }), undefined, bad);
    assert.equal(cardArtUrl({ cardId: bad, kind: 'render' }), '', bad);
    assert.equal(cardArtCss({ cardId: bad, kind: 'tile' }), '', bad);
  }
  assert.ok(normalizeCardArt({ cardId: 'X'.repeat(64), kind: 'tile' }), '64 位是上限，不是越界');
  // CSS 值用双引号包裹（R-24）
  assert.equal(
    cardArtCss({ cardId: 'EX1_145', kind: 'render', premium: 1, locale: 'enUS', size: 512 }),
    'url("card-art://localhost/render/enUS/512/EX1_145_golden.png")',
  );
});

/* ───────────────────── 主播模式遮罩（对手名） ───────────────────── */

// r15-del-ovl-ts：「IR-G3-02：主播遮罩的起点动作、窗口期、显隐与定时器口径」测的是已删的 src/shared/streamer.ts（悬浮层专用）→
// 宿主 `crates/hm-core/src/overlay_stage.rs` streamer_mask_start_reset_clear_keep、hm-ui `overlay/streamer.rs`
// mask_timer_rekeys_on_game_or_deadline_change（ledger §4.3 sharedModules 241）。

/* ───────────────────── 其余口径函数 ───────────────────── */

// r15：「IR-G3-02：法力曲线八档与已选牌汇总」（shared/curve.ts，随 TS 主窗删除）与「IR-G3-02：原型统计三级回退」
// （shared/lookup.ts，悬浮层专用，随 TS 悬浮层删除）两条随模块删除，落点见 docs/rust/ts-test-ledger.md。

test('IR-G3-02：对局回放「截至第 N 步」的出牌切片与按卡计数', () => {
  const events = [
    { side: 'me', cardId: 'A', name: 'a' },
    { side: 'opp', cardId: 'B', name: 'b' },
    { side: 'me', cardId: 'A', name: 'a2' },
    { side: 'me', cardId: 'C', name: 'c' },
  ];
  assert.deepEqual(
    playsThroughStep(events, -1, 'me'),
    [events[0], events[2], events[3]],
    '负步 = 全程',
  );
  assert.deepEqual(playsThroughStep(events, 0, 'me'), [events[0]], '含第 0 步');
  assert.deepEqual(playsThroughStep(events, 1, 'opp'), [events[1]]);
  assert.deepEqual(playsThroughStep(events, 99, 'opp'), [events[1]], '越界按全程');
  assert.deepEqual(playsThroughStep(events, 2, 'nobody'), []);
  // 按首次出现的顺序汇总，名字取第一次出现时的
  assert.deepEqual(countPlaysByCard(events.filter((e) => e.side === 'me')), [
    { cardId: 'A', name: 'a', count: 2 },
    { cardId: 'C', name: 'c', count: 1 },
  ]);
  assert.deepEqual(countPlaysByCard([]), []);
});

test('IR-G3-02：竞技场选牌胜率色阶（≥56 高 / ≥45 中 / 其余低）', () => {
  for (const [wr, tone] of [
    [70, 'wr-high'],
    [56, 'wr-high'],
    [55.9, 'wr-mid'],
    [45, 'wr-mid'],
    [44.99, 'wr-low'],
    [0, 'wr-low'],
    [Number.NaN, 'wr-low'],
  ] as const) {
    assert.equal(arenaOfferWrTone(wr), tone, String(wr));
  }
});
