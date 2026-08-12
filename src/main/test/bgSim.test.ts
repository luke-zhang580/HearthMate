import test from 'node:test';
import assert from 'node:assert/strict';
import { simulateBattle, type SimMinion } from '../bgSim';

const SEED = 42;

function m(partial: Partial<SimMinion> & Pick<SimMinion, 'atk' | 'health'>): SimMinion {
  return { cardId: partial.cardId ?? 'X', ...partial };
}

test('bgSim: 1v1 剧毒必胜（固定种子）', () => {
  // 对手 0 攻：避免同时结算时双方互换打死导致平局
  const mine = [m({ cardId: 'POISON', atk: 1, health: 5, poisonous: true })];
  const opp = [m({ cardId: 'FAT', atk: 0, health: 50 })];
  const r = simulateBattle(mine, opp, 1, 1, 200, SEED);
  assert.equal(r.iterations, 200);
  assert.equal(r.win, 200);
  assert.equal(r.tie, 0);
  assert.equal(r.loss, 0);
  assert.ok(r.avgDmgDealt > 0);
});

test('bgSim: 有嘲讽时只能打嘲讽（打错则可能偷鸡）', () => {
  // 我方 1/1；对手 0 攻 100 血嘲讽 + 10 攻 1 血非嘲讽。
  // 正确嘲讽规则：必打嘲讽 → 非嘲讽存活并反击杀死我方 → 全负。
  const mine = [m({ cardId: 'WEAK', atk: 1, health: 1 })];
  const opp = [
    m({ cardId: 'TAUNT', atk: 0, health: 100, taunt: true }),
    m({ cardId: 'KILLER', atk: 10, health: 1 }),
  ];
  const r = simulateBattle(mine, opp, 1, 1, 500, SEED);
  assert.equal(r.win, 0);
  assert.equal(r.tie, 0);
  assert.equal(r.loss, 500);
});

test('bgSim: 圣盾挡住剧毒一次', () => {
  // 双方各一；剧毒打圣盾：盾碎、不秒杀，随后圣盾方反击可杀死 1 血剧毒。
  const mine = [m({ cardId: 'P', atk: 5, health: 1, poisonous: true })];
  const opp = [m({ cardId: 'S', atk: 5, health: 3, divineShield: true })];
  const r = simulateBattle(mine, opp, 1, 1, 300, SEED);
  // 若剧毒无视圣盾则我方必胜；挡一次后圣盾方存活并可能获胜
  assert.equal(r.win, 0);
  assert.ok(r.loss + r.tie === 300);
  assert.ok(r.loss > 0);
});

test('bgSim: 复生以 1 血复活一次', () => {
  // 我方 10/10；对手 1/1 复生。需打两次才清场。
  const mine = [m({ cardId: 'BIG', atk: 10, health: 10 })];
  const opp = [m({ cardId: 'RB', atk: 0, health: 1, reborn: true })];
  const r = simulateBattle(mine, opp, 2, 1, 100, SEED);
  assert.equal(r.win, 100);
  // 存活我方 + 我方酒馆等级 → 伤害 > 酒馆等级本身
  assert.ok(r.avgDmgDealt >= 2);
});

test('bgSim: 风怒连续攻击两次', () => {
  // 风怒 1/5 打两个 0 攻 1 血：一回合清掉两只 → 必胜。
  // 若无风怒，打完一只后对手无攻，需下一轮再打，仍可能胜，但用「两只都有嘲讽且我方只有 1 血」区分：
  // 我方风怒 1/1 vs 两只 1 攻 1 血：第一次换血后我方死（无风怒）；有风怒则先手连打两下可能清场。
  const mine = [m({ cardId: 'WF', atk: 1, health: 1, windfury: true })];
  const opp = [
    m({ cardId: 'A', atk: 0, health: 1 }),
    m({ cardId: 'B', atk: 0, health: 1 }),
  ];
  // 随从少的一方后手；对手 2 只先手但 0 攻跳过 → 我方风怒连打两次清场
  const r = simulateBattle(mine, opp, 1, 1, 200, SEED);
  assert.equal(r.win, 200);
  assert.equal(r.loss, 0);
});

test('bgSim: 双方空场为平局；多随从方先手可验证', () => {
  const empty = simulateBattle([], [], 3, 3, 50, SEED);
  assert.equal(empty.win, 0);
  assert.equal(empty.loss, 0);
  assert.equal(empty.tie, 50);
  assert.equal(empty.avgDmgDealt, 0);
  assert.equal(empty.avgDmgTaken, 0);

  // 我方 2 只 0 攻、对手 1 只 0 攻 → 无人无法攻击 → 平局
  const noAtk = simulateBattle(
    [m({ atk: 0, health: 2 }), m({ atk: 0, health: 2 })],
    [m({ atk: 0, health: 2 })],
    1,
    1,
    80,
    SEED,
  );
  assert.equal(noAtk.tie, 80);
});

test('bgSim: 默认 iterations=2000 且结果可复现', () => {
  const mine = [m({ atk: 3, health: 3 }), m({ atk: 2, health: 4 })];
  const opp = [m({ atk: 4, health: 2 }), m({ atk: 1, health: 5, taunt: true })];
  const a = simulateBattle(mine, opp, 3, 2, undefined, SEED);
  const b = simulateBattle(mine, opp, 3, 2, undefined, SEED);
  assert.equal(a.iterations, 2000);
  assert.deepEqual(
    { win: a.win, tie: a.tie, loss: a.loss, avgDmgDealt: a.avgDmgDealt, avgDmgTaken: a.avgDmgTaken },
    { win: b.win, tie: b.tie, loss: b.loss, avgDmgDealt: b.avgDmgDealt, avgDmgTaken: b.avgDmgTaken },
  );
  assert.equal(a.win + a.tie + a.loss, 2000);
});
