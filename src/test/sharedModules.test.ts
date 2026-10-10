/**
 * IR-G3-02：`src/shared` 的直接断言（归档 `src/main/test` 时一起被带走的那部分）。
 *
 * 独立审阅在 a36fd7c 统计：34 个 shared 导出曾被归档测试直接点名、归档后在 src/test 里一次都没出现，
 * 其中 23 个在渲染层生产路径上；三道跨模块锁没有替代——对手侧不可得 / 单例计数器表、
 * 「每个计数器 id 在悬浮层都登记了徽章」、皮肤出厂值 TS ↔ Rust。到 0ff825c，cardId 三个与
 * matches 三个（matchOppNameHits / isBattlegroundsType / matchRateFromWl）已由 contractVectors.test
 * 补上，bgView.BG_SIM_ITERS 随战斗模拟删除；本文件补其余 27 个（生产路径上的 17 个优先）。
 * 需要与 Rust 对拍的（cardArtCacheKey / cardArtUpstreamUrls / hsPathShapeValid / manaCurveBucket）
 * 走 contractVectors.test 的 Rust 生成向量；SECRET_PLACEHOLDER 读 Rust 源文本。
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
import { manaCurveBucket, picksToCurve } from '../shared/curve.js';
import { lookupArchetypeStat, lookupOppArchetypeStat } from '../shared/lookup.js';
import { countPlaysByCard, playsThroughStep } from '../shared/matches.js';
import { SECRET_PLACEHOLDER, hsPathShapeValid } from '../shared/settingsMeta.js';
import { SKIN_SETTING_DEFAULTS } from '../shared/skin.js';
import {
  STREAMER_MASK_SHOW_MS,
  streamerMaskBgVisible,
  streamerMaskGameStartAction,
  streamerMaskMainVisible,
  streamerMaskTimerDelay,
  streamerMaskWithinWindow,
} from '../shared/streamer.js';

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

  // 两个消费方都真的查这一张表（悬浮层按侧跳过徽章、设置页禁用对手侧下拉），不是各写一份
  const hud = read('src/renderer/src/overlayHud.ts');
  assert.match(hud, /if \(!counterSideAvailable\(spec\.id, side\)\) continue;/);
  const settings = read('src/renderer/src/settingsCounters.ts');
  assert.match(settings, /if \(!counterSideAvailable\(id, 'opp'\)\) oppSel\.disabled = true;/);
  for (const src of [hud, settings]) {
    assert.doesNotMatch(src, /'discovers',\s*'dragonsInHand'|'dragonsInHand',\s*'discovers'/);
  }
});

test('IR-G3-02 ②：每个 SPECIAL_COUNTER_IDS 在悬浮层 COUNTER_SPECS 里恰好登记一次徽章', () => {
  // 类型只保证 spec.id 合法、不保证齐全：从 COUNTER_SPECS 删掉一项（如 rafaam）类型照过，
  // 设置页多出一行可选、悬浮层永远不显示。这里按源码扫描：对象字面量 `id: 'x'` 或
  // cardCounter / synergyCounter 工厂的首参。rendererR5Units「IR-E-04」核 tone，这里核齐全与唯一。
  const hud = read('src/renderer/src/overlayHud.ts');
  const start = hud.indexOf('const COUNTER_SPECS: readonly CounterSpec[] = [');
  assert.ok(start > 0, '找不到 COUNTER_SPECS');
  const end = hud.indexOf('\n];\n', start);
  assert.ok(end > start, 'COUNTER_SPECS 没有按 `];` 收尾');
  const body = hud.slice(start, end);
  const counts = new Map<string, number>();
  for (const m of body.matchAll(/\bid:\s*'(\w+)'|\b(?:cardCounter|synergyCounter)\(\s*'(\w+)'/g)) {
    const id = m[1] ?? m[2]!;
    counts.set(id, (counts.get(id) ?? 0) + 1);
  }
  assert.ok(counts.size >= 50, `只扫描到 ${counts.size} 个计数器 id，扫描面塌了`);
  const known = new Set<string>(SPECIAL_COUNTER_IDS);
  for (const id of counts.keys()) assert.ok(known.has(id), `COUNTER_SPECS 里有未登记的 id ${id}`);
  for (const id of SPECIAL_COUNTER_IDS) {
    assert.equal(counts.get(id), 1, `${id} 在 COUNTER_SPECS 里登记了 ${counts.get(id) ?? 0} 次`);
  }
});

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
  // 渲染层「恢复默认外观」吃的就是这份常量（不是另抄一份）
  assert.match(
    read('src/renderer/src/appSettings.ts'),
    /const SKIN_DEFAULTS: [^=]+= SKIN_SETTING_DEFAULTS;/,
  );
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

test('IR-G3-02：主播遮罩的起点动作、窗口期、显隐与定时器口径', () => {
  // 离局即清、无起点则记、中途开开关则重置、其余保持
  assert.equal(streamerMaskGameStartAction(false, true, true, false), 'clear');
  assert.equal(streamerMaskGameStartAction(true, false, false, null), 'set');
  assert.equal(streamerMaskGameStartAction(true, true, true, false), 'reset');
  assert.equal(streamerMaskGameStartAction(true, true, true, true), 'keep');
  assert.equal(streamerMaskGameStartAction(true, true, true, null), 'keep', '首帧不算「中途打开」');
  assert.equal(streamerMaskGameStartAction(true, true, false, true), 'keep', '关掉开关不重置起点');

  assert.equal(STREAMER_MASK_SHOW_MS, 20_000, '默认档覆盖 VS 加载画面约 20 秒');
  assert.equal(streamerMaskWithinWindow(0, 5_000), false, '没有起点不算窗口内');
  assert.equal(streamerMaskWithinWindow(1_000, 1_000), true);
  assert.equal(streamerMaskWithinWindow(1_000, 1_000 + STREAMER_MASK_SHOW_MS - 1), true);
  assert.equal(streamerMaskWithinWindow(1_000, 1_000 + STREAMER_MASK_SHOW_MS), false, '右开区间');
  assert.equal(streamerMaskWithinWindow(1_000, 5_000, 3_000), false, '自定义窗口');

  const main = (patch: Partial<Parameters<typeof streamerMaskMainVisible>[0]>) =>
    streamerMaskMainVisible({
      enabled: true,
      preview: false,
      inGame: true,
      always: false,
      withinWindow: false,
      ...patch,
    });
  assert.equal(main({ enabled: false, preview: true, always: true }), false, '总开关压过一切');
  assert.equal(main({ inGame: false, preview: true }), true, '预览时局外也显示');
  assert.equal(main({ inGame: false, always: true, withinWindow: true }), false, '局外不显示');
  assert.equal(main({ always: true }), true);
  assert.equal(main({ withinWindow: true }), true);
  assert.equal(main({}), false, '局内但窗口已过且非常驻');

  const bg = (patch: Partial<Parameters<typeof streamerMaskBgVisible>[0]>) =>
    streamerMaskBgVisible({ enabled: true, preview: false, inGame: true, hasBg: true, ...patch });
  assert.equal(bg({}), true);
  assert.equal(bg({ hasBg: false }), false);
  assert.equal(bg({ inGame: false, hasBg: true }), false);
  assert.equal(bg({ inGame: false, preview: true, hasBg: false }), true);
  assert.equal(bg({ enabled: false, preview: true }), false);

  // 到期再补一次刷新：startTs + 窗口 − now + pad，最少 pad
  assert.equal(streamerMaskTimerDelay(1_000, 1_000), STREAMER_MASK_SHOW_MS + 250);
  assert.equal(streamerMaskTimerDelay(1_000, 11_000), STREAMER_MASK_SHOW_MS - 10_000 + 250);
  assert.equal(streamerMaskTimerDelay(1_000, 99_000), 250, '已过期也至少等 pad');
  assert.equal(streamerMaskTimerDelay(0, 0, 1_000, 10), 1_010);
});

/* ───────────────────── 其余口径函数 ───────────────────── */

test('IR-G3-02：法力曲线八档与已选牌汇总（与 contractVectors 的 Rust 对拍同一分桶）', () => {
  assert.equal(manaCurveBucket(Number.NaN), 0, '非法费用按 0');
  assert.equal(manaCurveBucket(Number.POSITIVE_INFINITY), 0);
  assert.equal(manaCurveBucket(-3), 0);
  assert.equal(manaCurveBucket(7.5), 7);
  assert.deepEqual(
    picksToCurve([
      { cost: 0 },
      { cost: 1 },
      { cost: 1 },
      { cost: 6 },
      { cost: 7 },
      { cost: 25 },
      { cost: -1 },
    ]),
    [2, 2, 0, 0, 0, 0, 1, 2],
  );
  assert.deepEqual(picksToCurve([]), [0, 0, 0, 0, 0, 0, 0, 0]);
});

test('IR-G3-02：原型统计三级回退（精确 → 小写 → 连字符 slug），假值不穿透、原型链键不命中', () => {
  const map: Record<string, number> = { 'Aggro Druid': 1, 'big-shaman': 2, zero: 0 };
  assert.equal(lookupArchetypeStat('Aggro Druid', map), 1);
  assert.equal(lookupArchetypeStat('BIG-SHAMAN', map), 2, '小写');
  assert.equal(lookupArchetypeStat('Big Shaman', map), 2, '空白改连字符');
  assert.equal(lookupArchetypeStat('zero', map), 0, '0 不当「没有」');
  assert.equal(lookupArchetypeStat('big_shaman', map), undefined, '不反向猜 slug');
  assert.equal(lookupArchetypeStat('constructor', map), undefined);
  assert.equal(lookupArchetypeStat('__proto__', map), undefined);
  assert.equal(lookupArchetypeStat('', map), undefined);
  assert.equal(lookupArchetypeStat('Aggro Druid', null), undefined);
  // IR-G3-01：宿主给了云端键就只按键查（中文显示名按名字永远查不到 slug）
  const cloud: Record<string, number> = { 'treant-druid': 55 };
  assert.equal(
    lookupOppArchetypeStat({ name: '攻击德（树人德）', cloudKey: 'treant-druid' }, cloud),
    55,
  );
  assert.equal(
    lookupOppArchetypeStat({ name: 'Treant Druid', cloudKey: 'other' }, cloud),
    undefined,
  );
  assert.equal(lookupOppArchetypeStat({ name: 'Treant Druid' }, cloud), 55, '旧宿主退回按名字');
  assert.equal(lookupOppArchetypeStat(null, cloud), undefined);
});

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

test('IR-G3-02：密钥占位符 TS ↔ Rust 同值，安装目录形状校验拒 UNC / 设备路径 / 盘符相对路径', () => {
  // 回退：两边占位符不一致时，渲染层回写的占位值会被宿主当成新密码存下（丢真密钥）
  assert.equal(SECRET_PLACEHOLDER, '\u2022'.repeat(6));
  const rust = read('crates/hm-domain/src/settings_rules.rs');
  const m = /pub const SECRET_PLACEHOLDER: &str = "([^"]*)";/.exec(rust);
  assert.ok(m, 'settings_rules.rs 里找不到 SECRET_PLACEHOLDER');
  assert.equal(m[1], SECRET_PLACEHOLDER, 'Rust 占位符与 TS 不一致');

  // 逐条与 Rust 对拍在 contractVectors「hsPathShapeValid」；这里补 JS 侧才有的输入形状
  assert.equal(hsPathShapeValid('C:\\Program Files (x86)\\Hearthstone'), true);
  assert.equal(hsPathShapeValid('\t D:/Games \n'), true, '首尾空白先去掉');
  assert.equal(hsPathShapeValid('\\\\.\\C:\\Hearthstone'), false, 'device 路径');
  assert.equal(hsPathShapeValid('Z:'), false, '只有盘符');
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
