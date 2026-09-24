/**
 * E-08 / E-14 / D-1：共享形状单源的编译期契约。这些用例的价值主要在 tsc（赋值可行性），运行期断言只是让
 * node:test 有东西可跑；D-1 起契约类型由 Rust 经 ts-rs 生成（src/shared/contract/），若生成物改得与消费方
 * 不兼容，npm test 会在构建阶段失败。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type {
  BgBoardCardVM,
  CardLiteVM,
  DeckKnownCardVM,
  DeckVM,
  ExtraWinBounds,
  MatchBgCombatMinion,
  MatchRecord,
  OppVM,
  OverlayPixelPos,
  OverlayPos,
  OverlayRatioPos,
  OverlaySize,
  RankDetail,
  RankMedal,
} from '../shared/contract/index.js';
import { MATCH_RANK_LEGEND_BASE, matchRankScore } from '../shared/matches.js';

test('E-08：rank 形状单源——RankDetail / MatchRecord / matchRankScore 共用 RankMedal', () => {
  const medal: RankMedal = { league: 5, stars: 3 };
  const detail: RankDetail = { standard: medal, wild: { legend: 120 } };
  const record: Pick<MatchRecord, 'rank'> = { rank: detail.standard };
  // IR2-C-01：非传说按 StarLevel 打分（league 是联赛 id，不参与）
  assert.equal(matchRankScore(record.rank), 3);
  assert.equal(matchRankScore(detail.wild), MATCH_RANK_LEGEND_BASE - 120);
});

test('D-1：生成物是扁平形状——旧稿的 extends 关系靠结构兼容保留，品牌字段（O-12）仍互斥', () => {
  // 战绩快照与悬浮层阵容共享身份 / 身材字段（C2-09 之后阵容行线上只剩这几项）
  const board: BgBoardCardVM = { cardId: 'BG_X', name: 'x', cost: 3, atk: 1, health: 2 };
  const combat: MatchBgCombatMinion = {
    cardId: board.cardId,
    name: board.name,
    cost: board.cost,
    atk: board.atk ?? 0,
    health: board.health ?? 0,
    taunt: true,
    techLevel: 3,
  };
  assert.equal(combat.cardId, board.cardId);
  // DeckKnownCardVM 旧稿 extends CardLiteVM：生成物平铺后仍可当 CardLiteVM 用
  const known: DeckKnownCardVM = { cardId: 'CS2_029', name: '火球术', cost: 4, source: 'reveal' };
  const asLite: CardLiteVM = known;
  assert.equal(asLite.cost, 4);
  // 像素位与比例位：结构相同，品牌字段让两者互不可赋（Rust 侧 ts(type) 覆写带过来的）
  const px: OverlayPixelPos = { x: 10, y: 20 };
  const ratio: OverlayRatioPos = { x: 0.5, y: 0.5 };
  // @ts-expect-error 比例位不能当像素位用
  const wrongPx: OverlayPixelPos = ratio;
  // @ts-expect-error 像素位不能当比例位用
  const wrongRatio: OverlayRatioPos = px;
  assert.deepEqual([wrongPx.x, wrongRatio.x], [0.5, 10]);
});

test('E-14：{cardId,name,cost} 内联形状已归 CardLiteVM；ExtraWinBounds = OverlayPos & OverlaySize', () => {
  const lite: CardLiteVM = { cardId: 'CS2_029', name: '火球术', cost: 4 };
  const deck: Pick<DeckVM, 'mulliganHand'> = { mulliganHand: [lite] };
  const opp: Pick<OppVM, 'guess'> = { guess: [{ ...lite, seen: true }] };
  assert.equal(deck.mulliganHand?.[0]?.name, '火球术');
  assert.equal(opp.guess?.[0]?.seen, true);
  const pos: OverlayPos = { x: -1, y: -1 };
  const size: OverlaySize = { w: 320, h: 480 };
  const bounds: ExtraWinBounds = { ...pos, ...size };
  const asPos: OverlayPos = bounds;
  const asSize: OverlaySize = bounds;
  assert.deepEqual([asPos.x, asSize.h], [-1, 480]);
});

test('P2-31：传奇分数必须严格高于任何非传奇分数，且名次越小分越高', () => {
  // 非传奇分域是 StarLevel 1–50（IR2-C-01）：钻石 1 最高、青铜 10 最低
  const leagueMax = matchRankScore({ league: 5, stars: 50 })!;
  const leagueMin = matchRankScore({ league: 5, stars: 1 })!;
  const legendWorst = matchRankScore({ legend: 20_000 })!;
  const legendBad = matchRankScore({ legend: 12_000 })!;
  const legendMid = matchRankScore({ legend: 9961 })!;
  const legendBest = matchRankScore({ legend: 1 })!;
  assert.ok(legendWorst > leagueMax, '最差的传奇也高于最高的非传奇');
  assert.ok(legendBad > leagueMax);
  assert.ok(legendMid > leagueMax);
  assert.ok(legendWorst > leagueMin);
  assert.ok(legendBest > legendMid && legendMid > legendBad && legendBad > legendWorst);
  // sanitize 上限之外的脏值也不得掉出传奇域
  assert.ok(matchRankScore({ legend: 99_999 })! > leagueMax);
});
