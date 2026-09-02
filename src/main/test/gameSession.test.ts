import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { applySessionReset, emptyBgSession, emptyConstructedSession } from '../gameSession';

test('emptyConstructedSession：每次换新 Map，且含 pendingOverflowed', () => {
  const a = emptyConstructedSession();
  const b = emptyConstructedSession();
  assert.notEqual(a.pending, b.pending);
  assert.notEqual(a.created, b.created);
  assert.equal(a.pendingOverflowed, false);
  assert.equal(a.brawlCountsAbnormal, false);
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
  assert.ok(a.playSilenced instanceof Set);
  assert.ok(a.bgPoolSeen instanceof Map);
  assert.ok(a.heroVitals instanceof Map);
  assert.ok(a.playHp instanceof Map);
  assert.ok(a.playTaunt instanceof Set);
  assert.ok(a.playStealth instanceof Set);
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
  assert.deepEqual(s.bgHpCurve, []);
});

test('applySessionReset：整份覆盖目标字段', () => {
  const target = { myPlayerId: 7, pendingOverflowed: true };
  applySessionReset(target, emptyConstructedSession());
  assert.equal(target.myPlayerId, 0);
  assert.equal(target.pendingOverflowed, false);
});

test('tracker resetAfterGame / resetBg 走会话工厂（源码锁）', () => {
  const src = fs.readFileSync(path.resolve(__dirname, '../../../src/main/tracker.ts'), 'utf8');
  assert.match(src, /this\.cs = emptyConstructedSession\(\)/);
  assert.match(src, /this\.bg = emptyBgSession\(\)/);
  assert.match(src, /cs = emptyConstructedSession\(\)/);
  assert.match(src, /bg = emptyBgSession\(\)/);
  assert.match(src, /new BgOps\(this\)/);
});
