/**
 * C1-11：渲染层复刻的展示口径函数与 Rust 口径源逐条对拍。
 *
 * 口径源是 Rust（`hm_data::matches::record`、`hm_core::card_id`、`hm_core::game_type`、
 * `hm_data::arena::season`）；期望值由 `cargo test -p hm-app --test ts_contract` 用 Rust 实现算好、
 * 生成到 `src/shared/contract/vectors.ts`（没重新生成那边就红）。这里用同一组输入跑 TS 复刻：
 * 任一侧改了口径、另一侧没跟，总有一边红。此前两边只靠「TS 注释写着单源、Rust 注释写着照抄 TS」
 * 维持一致（审阅 C1-11），计数器 id 表则靠 Rust 用正则读 TS 源码。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import {
  isBattlegroundsType,
  matchDurationBucket,
  matchMonthKey,
  matchOppNameHits,
  matchRateFromWl,
  matchWlOf,
} from '../shared/matches.js';
import { cardIdLookupKeys, isTheCoin, stripSetPrefix } from '../shared/cardId.js';
import { arenaHighWinsThreshold, arenaRunFormat, type ArenaFormat } from '../shared/arena.js';
import { cardArtCacheKey, cardArtUpstreamUrls, normalizeCardArt } from '../shared/cardArt.js';
import { manaCurveBucket } from '../shared/curve.js';
import { hsPathShapeValid } from '../shared/settingsMeta.js';

/** 生成物是 JSON 字面量，推断出的类型是宽泛的联合数组；这里给出逐项的元组视图。 */
interface Vectors {
  matchRateFromWl: [number, number, number][];
  matchWlOf: {
    results: string[];
    out: { w: number; l: number; tied: number; decided: number; total: number; rate: number };
  }[];
  matchDurationBucket: [number, string][];
  matchMonthKey: [number, string][];
  matchOppNameHits: [string | null, string, boolean][];
  isBattlegroundsType: [string | null, boolean][];
  stripSetPrefix: [string, string][];
  cardIdLookupKeys: [string, string[]][];
  isTheCoin: [string, boolean][];
  arenaRunFormat: [ArenaFormat | null, number, number, ArenaFormat][];
  arenaHighWinsThreshold: [ArenaFormat, number][];
  /** [cardId, kind, premium, locale, size, Rust card_art_upstream_urls 的回源链] */
  cardArtUpstreamUrls: [
    string,
    'tile' | 'render',
    number | null,
    string | null,
    number | null,
    string[],
  ][];
  /** 同一组输入的缓存键；cardId 不过白名单为 null（IR-G3-02） */
  cardArtCacheKey: [
    string,
    'tile' | 'render',
    number | null,
    string | null,
    number | null,
    string | null,
  ][];
  hsPathShapeValid: [string, boolean][];
  manaCurveBucket: [number, number][];
}
const V = CONTRACT_VECTORS as unknown as Vectors;

test('C1-11：对拍向量本身非空（扫描面塌了不算通过）', () => {
  for (const [name, rows] of Object.entries(V)) {
    assert.ok(Array.isArray(rows) && rows.length > 0, `${name} 没有向量`);
  }
});

test('C1-11：matches.ts 的胜率 / W-L / 时长桶 / 月份键 / 对手名筛选与 Rust 逐条一致', () => {
  for (const [w, l, rate] of V.matchRateFromWl) {
    assert.equal(matchRateFromWl(w, l), rate, `matchRateFromWl(${w}, ${l})`);
  }
  for (const { results, out } of V.matchWlOf) {
    assert.deepEqual(
      matchWlOf(results.map((result) => ({ result }))),
      out,
      `matchWlOf(${results.join(',')})`,
    );
  }
  for (const [sec, bucket] of V.matchDurationBucket) {
    assert.equal(matchDurationBucket(sec), bucket, `matchDurationBucket(${sec})`);
  }
  // 向量取各月 15 日 12:00 UTC：本地时区算出的自然月与 Rust 的 UTC 口径一致
  for (const [ts, month] of V.matchMonthKey) {
    assert.equal(matchMonthKey(ts), month, `matchMonthKey(${ts})`);
  }
  for (const [name, query, hit] of V.matchOppNameHits) {
    assert.equal(
      matchOppNameHits(name ?? undefined, query),
      hit,
      `matchOppNameHits(${name}, ${query})`,
    );
  }
  for (const [gameType, bg] of V.isBattlegroundsType) {
    assert.equal(
      isBattlegroundsType(gameType ?? undefined),
      bg,
      `isBattlegroundsType(${gameType})`,
    );
  }
});

test('C1-11：cardId.ts 的前缀归一 / 互查键 / 幸运币判定与 Rust hm_core::card_id 逐条一致', () => {
  for (const [id, stripped] of V.stripSetPrefix) {
    assert.equal(stripSetPrefix(id), stripped, `stripSetPrefix(${id})`);
  }
  for (const [id, keys] of V.cardIdLookupKeys) {
    assert.deepEqual(cardIdLookupKeys(id), keys, `cardIdLookupKeys(${id})`);
  }
  for (const [id, coin] of V.isTheCoin) {
    assert.equal(isTheCoin(id), coin, `isTheCoin(${id})`);
  }
});

test('C1-11：arena.ts 的赛制推断与高胜门槛与 Rust hm_data::arena::season 逐条一致', () => {
  for (const [mode, wins, losses, format] of V.arenaRunFormat) {
    assert.equal(
      arenaRunFormat({ mode: mode ?? undefined, wins, losses }),
      format,
      `arenaRunFormat(${mode}, ${wins}, ${losses})`,
    );
  }
  for (const [format, threshold] of V.arenaHighWinsThreshold) {
    assert.equal(arenaHighWinsThreshold(format), threshold, `arenaHighWinsThreshold(${format})`);
  }
});

test('IR-G3-10：cardArt.ts 的卡图回源链与 Rust hm_data::art::url::card_art_upstream_urls 逐条一致', () => {
  for (const [cardId, kind, premium, locale, size, urls] of V.cardArtUpstreamUrls) {
    const art = normalizeCardArt({
      cardId,
      kind,
      premium: premium ?? undefined,
      locale: locale ?? undefined,
      size: size ?? undefined,
    });
    if (urls.length === 0) {
      assert.equal(art, undefined, `Rust 拒掉的 cardId「${cardId}」TS 也要拒`);
      continue;
    }
    assert.ok(art, `normalizeCardArt(${cardId}) 不该拒掉合法 id`);
    assert.deepEqual(
      cardArtUpstreamUrls(art),
      urls,
      `cardArtUpstreamUrls(${cardId}, ${kind}, ${premium}, ${locale}, ${size})`,
    );
  }
});

test('IR-G3-02：cardArt.ts 的归一与缓存键与 Rust card_art_cache_key 逐条一致（协议路径 = 磁盘键）', () => {
  assert.ok(V.cardArtCacheKey.length >= 8, '缓存键向量塌了');
  for (const [cardId, kind, premium, locale, size, key] of V.cardArtCacheKey) {
    const art = normalizeCardArt({
      cardId,
      kind,
      premium: premium ?? undefined,
      locale: locale ?? undefined,
      size: size ?? undefined,
    });
    assert.equal(
      art ? cardArtCacheKey(art) : null,
      key,
      `cardArtCacheKey(${cardId}, ${kind}, ${premium}, ${locale}, ${size})`,
    );
  }
});

test('IR-G3-02：settingsMeta.hsPathShapeValid 与宿主 settings::hs_path_shape_valid 逐条一致', () => {
  assert.ok(V.hsPathShapeValid.some(([, ok]) => ok) && V.hsPathShapeValid.some(([, ok]) => !ok));
  for (const [input, ok] of V.hsPathShapeValid) {
    assert.equal(hsPathShapeValid(input), ok, `hsPathShapeValid(${JSON.stringify(input)})`);
  }
});

test('IR-G3-02：curve.manaCurveBucket 与 Rust cards::analysis::mana_curve_bucket 逐条一致', () => {
  for (const [cost, bucket] of V.manaCurveBucket) {
    assert.equal(manaCurveBucket(cost), bucket, `manaCurveBucket(${cost})`);
  }
});
