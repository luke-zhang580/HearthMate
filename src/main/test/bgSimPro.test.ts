import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  buildBattleInfo,
  ensureBgSimProCards,
  setBgSimProCacheDir,
  setBgSimProEnabled,
  shutdownBgSimPro,
  simMinionToBoardEntity,
  simulateBattlePro,
} from '../bgSimPro';
import type { SimMinion } from '../bgSim';

function m(partial: Partial<SimMinion> & Pick<SimMinion, 'atk' | 'health' | 'cardId'>): SimMinion {
  return { ...partial };
}

test('bgSimPro: SimMinion → BoardEntity 字段对齐', () => {
  const entity = simMinionToBoardEntity(
    m({
      cardId: 'BGS_014',
      atk: 3,
      health: 5,
      taunt: true,
      divineShield: true,
      poisonous: true,
      windfury: true,
      reborn: true,
      cost: 2,
    }),
    42,
    true,
  );
  assert.equal(entity.entityId, 42);
  assert.equal(entity.cardId, 'BGS_014');
  assert.equal(entity.attack, 3);
  assert.equal(entity.health, 5);
  assert.equal(entity.maxHealth, 5);
  assert.equal(entity.friendly, true);
  assert.equal(entity.taunt, true);
  assert.equal(entity.divineShield, true);
  assert.equal(entity.poisonous, true);
  assert.equal(entity.venomous, true, 'poisonous 快照同时置 venomous');
  assert.equal(entity.windfury, true);
  assert.equal(entity.reborn, true);
  assert.deepEqual(entity.enchantments, []);
  assert.equal(entity.tavernTier, 2);
  assert.equal(entity.definitelyDead, false);
});

test('bgSimPro: buildBattleInfo 双方盘面与 options', () => {
  const info = buildBattleInfo(
    [m({ cardId: 'A', atk: 1, health: 1, poisonous: true })],
    [m({ cardId: 'B', atk: 10, health: 10 })],
    { myHero: 'TB_BaconShop_HERO_01', oppHero: 'TB_BaconShop_HERO_02', myTier: 3, oppTier: 4 },
    200,
  );
  assert.equal(info.playerBoard.board.length, 1);
  assert.equal(info.opponentBoard.board.length, 1);
  assert.equal(info.playerBoard.player.cardId, 'TB_BaconShop_HERO_01');
  assert.equal(info.opponentBoard.player.cardId, 'TB_BaconShop_HERO_02');
  assert.equal(info.playerBoard.player.tavernTier, 3);
  assert.equal(info.opponentBoard.player.tavernTier, 4);
  assert.equal(info.playerBoard.board[0].friendly, true);
  assert.equal(info.opponentBoard.board[0].friendly, false);
  assert.equal(info.options.numberOfSimulations, 200);
  assert.equal(info.options.skipInfoLogs, true);
  assert.deepEqual(info.playerBoard.board[0].enchantments, []);
});

test('bgSimPro: 2v2 剧毒 vs 大体格（需卡数据）', async (t) => {
  const cache = path.join(os.tmpdir(), `hm-bgsimpro-test-${process.pid}`);
  setBgSimProCacheDir(cache);
  setBgSimProEnabled(true);
  const ready = await ensureBgSimProCards();
  if (!ready) {
    t.skip('Firestone 卡牌数据不可用（需网络或本地缓存），跳过引擎集成测试');
    return;
  }
  try {
    // 2v2：双剧毒 1/1 vs 双大体格 → 剧毒换掉大体格，胜率应明显偏我方
    const mine: SimMinion[] = [
      m({ cardId: 'BGS_014', atk: 1, health: 1, poisonous: true }),
      m({ cardId: 'BGS_014', atk: 1, health: 1, poisonous: true }),
    ];
    const opp: SimMinion[] = [
      m({ cardId: 'BGS_018', atk: 10, health: 10 }),
      m({ cardId: 'BGS_018', atk: 10, health: 10 }),
    ];
    const r = await simulateBattlePro(mine, opp, { myTier: 2, oppTier: 2 }, 200);
    assert.ok(r, '引擎应返回结果');
    const sum = r!.win + r!.tie + r!.loss;
    assert.ok(sum >= 190 && sum <= 210, `win+tie+loss≈200, got ${sum}`);
    // 百分比视角亦应≈100
    const pctSum = Math.round((r!.win / sum) * 100) + Math.round((r!.tie / sum) * 100) + Math.round((r!.loss / sum) * 100);
    assert.ok(pctSum >= 99 && pctSum <= 101, `百分比合计≈100, got ${pctSum}`);
    assert.ok(r!.win > r!.loss, `剧毒方向应偏胜: W${r!.win} T${r!.tie} L${r!.loss}`);
  } finally {
    await shutdownBgSimPro();
  }
});
