/**
 * r5 修复的模块级用例（不起入口）：
 * IR-H2-11（卡库下载字节可读）、IR-G1c-05（race.* 覆盖构筑 / 竞技场种族）、IR-E-04（计数器 tone 表与
 * 悬浮层同表）、IR-H2-10（带计数的键补 `.one`）。
 *
 * r15（删 TS 主窗）：主窗竞技场页 / 战绩页的五条（IR-H2-09 参考榜空态、IR-H2-10 英文单数、IR-E-14 ③ 轮次
 * 模式改写失败、IR-E-10 / IR-E-10-r1 段位折线）与上面几条里读 TS 主窗的那一半随主窗删除。落点：hm-ui
 * `pages::arena::tests`（r7UiBArena / IR-H2-09 平移的空态与拉取中用例）、`pages::matches::trend::tests`（段位
 * 折线，w2-ui-matches-b 平移）、宿主 `hm_app::status_page` 卡库行进度文案。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { EN, ZH } from './fixtures/entry';
import { formatByteCount } from '../shared/format.js';
import { COUNTER_TONES, SPECIAL_COUNTER_IDS, SPECIAL_COUNTER_TONE } from '../shared/counters.js';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');

/* ───────────────────────── IR-H2-11 ───────────────────────── */

test('IR-H2-11：卡库下载进度按 KB / MB / GB 自动换单位、保留 1 位小数，不再「12,345,678 B」', () => {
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
  // 状态页「卡库下载中」整句（原 ui/cardsStatus.cardsDownloadingText）随 TS 主窗在 r15 删除：宿主
  // hm_app::status_page 的卡库行下发进度文案（cards_row_actions_tip_and_download_progress）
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
  // 「五个小节在 index.html 里都有宿主」随 TS 主窗在 r15 删除：Rust 落点 crates/hm-ui/src/pages/settings/counters.rs:228/301
  // （行按 counter_section 挂 data-counter-tone、CountersSection 按小节铺；小节表与宿主同源见 hm_contract::counters_ui）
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
  // 调用点的源码锁原读 TS 主窗 appSettings.ts / appArena.ts，r15 随 TS 主窗删除；hm-ui 侧按 `.one` 取复数
  // （pages/settings/skin、pages/arena 的 plural 调用），由 hm-ui 原生用例与 D2 承接
});
