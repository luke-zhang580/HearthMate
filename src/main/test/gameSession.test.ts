import test from 'node:test';
import assert from 'node:assert/strict';
import { applySessionReset, emptyBgSession, emptyConstructedSession } from '../gameSession';

test('emptyConstructedSession：每次换新 Map，且含 pendingOverflowed', () => {
  const a = emptyConstructedSession();
  const b = emptyConstructedSession();
  assert.notEqual(a.pending, b.pending);
  assert.notEqual(a.created, b.created);
  assert.equal(a.pendingOverflowed, false);
  assert.equal(a.game.inGame, false);
  assert.equal(a.discover, null);
  assert.ok(a.overloadOwed instanceof Map);
  assert.ok(a.forgedEntities instanceof Set);
  assert.ok(a.enchParent instanceof Map);
  assert.ok(a.enchCards instanceof Map);
  assert.ok(a.oppHandBuffs instanceof Map);
  assert.ok(a.playerNames instanceof Map);
  assert.ok(a.secretCreators instanceof Map);
  assert.ok(a.heroPowerUsed instanceof Map);
  assert.ok(a.jadeGolem instanceof Map);
  assert.ok(a.invokeCount instanceof Map);
  assert.ok(a.cthunAtkBuff instanceof Map);
  assert.ok(a.scriptDataNum1 instanceof Map);
  assert.ok(a.imbue instanceof Map);
  assert.ok(a.starshipDiscount instanceof Map);
  // T-23：随从池计数已迁到 BgSession，构筑会话不再背它
  assert.equal('bgPoolSeen' in a, false);
  assert.equal('bgPoolCounted' in a, false);
  assert.ok(a.heroVitals instanceof Map);
  assert.ok(a.heroEntityId instanceof Map);
  // 场面战斗状态已按实体聚合（审阅 §1.3-3）：不再是 14 个并列集合
  assert.ok(a.board instanceof Map);
  assert.equal('playHp' in a, false);
  assert.equal('playTaunt' in a, false);
  assert.equal('playStealth' in a, false);
  assert.ok(a.mana instanceof Map);
  assert.ok(a.manaUsed instanceof Map);
  assert.ok(a.heroAtk instanceof Map);
  assert.ok(a.spellPower instanceof Map);
  assert.ok(a.weaponAtk instanceof Map);
  assert.ok(a.entityCost instanceof Map);
  assert.ok(a.mySecretCards instanceof Map);
  assert.ok(a.reconnectOppHandReplay instanceof Map);
  assert.ok(a.oppKnownSecrets instanceof Map);
  assert.equal(a.myMinionsDiedThisTurn, 0);
  assert.equal(a.oppCardsDrawnThisTurn, 0);
});

test('emptyBgSession：不重置 bgSimProSeq 字段（令牌在 factory 外）', () => {
  const s = emptyBgSession();
  assert.equal(s.bgMode, false);
  assert.equal(s.bgSimResult, null);
  assert.equal('bgSimProSeq' in s, false);
  assert.ok(s.bgGold instanceof Map);
  assert.ok(s.bgGoldNext instanceof Map);
  assert.ok(s.bgShop instanceof Map);
  assert.ok(s.bgAvailableRaces instanceof Set);
  // T-23：随从池计数挂在战棋会话，且每次换新集合
  assert.ok(s.bgPoolSeen instanceof Map);
  assert.ok(s.bgPoolCounted instanceof Set);
  assert.notEqual(s.bgPoolSeen, emptyBgSession().bgPoolSeen);
  assert.deepEqual(s.bgHpCurve, []);
});

test('applySessionReset：整份覆盖目标字段', () => {
  const target = { myPlayerId: 7, pendingOverflowed: true };
  applySessionReset(target, emptyConstructedSession());
  assert.equal(target.myPlayerId, 0);
  assert.equal(target.pendingOverflowed, false);
});
