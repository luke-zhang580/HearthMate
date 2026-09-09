/**
 * E-08 / E-14：共享形状单源的编译期契约。这些用例的价值主要在 tsc（赋值可行性），运行期断言只是让
 * node:test 有东西可跑；若把 RankMedal / BgMinionTraits / CardLiteVM 改得与消费方不兼容，npm test 会在构建阶段失败。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type {
  BgBoardCardVM,
  BgMinionTraits,
  CardLiteVM,
  DeckVM,
  ExtraWinBounds,
  MatchBgCombatMinion,
  MatchRecord,
  OppVM,
  OverlayPos,
  OverlaySize,
  RankDetail,
  RankMedal,
  SimMinion,
} from '../../shared/types.js';
import { matchRankScore } from '../../shared/matches.js';
import { rankDetailFromLine, rankForFormat } from '../memoryReader';

test('E-08：rank 形状单源——memoryReader / MatchRecord / matchRankScore 共用 RankMedal', () => {
  const medal: RankMedal = { league: 5, stars: 3 };
  const detail: RankDetail = { standard: medal, wild: { legend: 120 } };
  const fromLine = rankDetailFromLine({
    standard: { league: 5, stars: 3, legend: null },
    wild: { legend: 120 },
  });
  assert.deepEqual(fromLine, detail);
  const forWild: RankMedal | undefined = rankForFormat(fromLine, 'FT_WILD');
  assert.deepEqual(forWild, { legend: 120 });
  const record: Pick<MatchRecord, 'rank'> = { rank: rankForFormat(detail, 'FT_STANDARD') };
  assert.equal(matchRankScore(record.rank), 5 * 10 - 3);
  assert.equal(matchRankScore(detail.wild), 10_000 - 120);
});

test('E-14：三份战棋随从形状都可赋给 BgMinionTraits；SimMinion 与 MatchBgCombatMinion 互相兼容', () => {
  const sim: SimMinion = { cardId: 'BG_X', atk: 1, health: 2, taunt: true, techLevel: 3 };
  const combat: MatchBgCombatMinion = { ...sim, name: 'x' };
  const board: BgBoardCardVM = {
    cardId: 'BG_X',
    name: 'x',
    cost: 3,
    atk: 1,
    health: 2,
    cleave: true,
  };
  const traits: BgMinionTraits[] = [sim, combat, board];
  assert.equal(traits.length, 3);
  const backToSim: SimMinion = combat;
  assert.deepEqual(backToSim, {
    cardId: 'BG_X',
    atk: 1,
    health: 2,
    taunt: true,
    techLevel: 3,
    name: 'x',
  });
});

test('E-14：{cardId,name,cost} 内联形状已归 CardLiteVM；ExtraWinBounds = OverlayPos & OverlaySize', () => {
  const lite: CardLiteVM = { cardId: 'CS2_029', name: '火球术', cost: 4 };
  const deck: Pick<DeckVM, 'mulliganHand' | 'secrets'> = { mulliganHand: [lite], secrets: [lite] };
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
