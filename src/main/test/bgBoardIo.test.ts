import test from 'node:test';
import assert from 'node:assert/strict';
import {
  parseBgBoardExport,
  serializeBgBoardExport,
  snapshotBgBoardExport,
  exportMinionsToBoardCards,
} from '../bgBoardIo';
import type { BgVM } from '../types';

test('parseBgBoardExport：非法 / 空盘 fail-close', () => {
  assert.equal(parseBgBoardExport(''), null);
  assert.equal(parseBgBoardExport('not json'), null);
  assert.equal(parseBgBoardExport({ mine: [], opp: [] }), null);
  assert.equal(parseBgBoardExport({ v: 1 }), null);
});

test('parseBgBoardExport：截断超大盘并保留关键词', () => {
  const parsed = parseBgBoardExport({
    v: 1,
    mine: [
      {
        cardId: 'BG_A',
        name: '甲',
        atk: 4,
        health: 7,
        taunt: true,
        divineShield: true,
        poisonous: false,
      },
    ],
    opp: [{ cardId: 'BG_B', atk: 2, health: 2, reborn: true }],
    myHero: 'TB_BaconShop_HERO_01',
    myTier: 4,
  });
  assert.ok(parsed);
  assert.equal(parsed!.mine[0]?.cardId, 'BG_A');
  assert.equal(parsed!.mine[0]?.taunt, true);
  assert.equal(parsed!.mine[0]?.divineShield, true);
  assert.equal(parsed!.mine[0]?.name, '甲');
  assert.equal(parsed!.opp[0]?.reborn, true);
  assert.equal(parsed!.myHero, 'TB_BaconShop_HERO_01');
  assert.equal(parsed!.myTier, 4);
  const roundTrip = parseBgBoardExport(serializeBgBoardExport(parsed!));
  assert.equal(roundTrip?.mine[0]?.cardId, 'BG_A');
  assert.equal(exportMinionsToBoardCards(parsed!.mine)[0]?.name, '甲');
});

test('snapshotBgBoardExport：无盘面返回 null；有 myCombatBoard 则导出', () => {
  assert.equal(snapshotBgBoardExport({ heroes: [] }), null);
  const bg: BgVM = {
    heroes: [
      {
        heroCardId: 'H1',
        name: 'Me',
        health: 30,
        armor: 0,
        isMine: true,
        techLevel: 3,
      },
      {
        heroCardId: 'H2',
        name: 'Opp',
        health: 20,
        armor: 0,
        isLastCombatOpponent: true,
        lastBoard: [{ cardId: 'O1', name: '敌随从', cost: 1, atk: 2, health: 2 }],
      },
    ],
    myCombatBoard: {
      turn: 6,
      cards: [{ cardId: 'M1', name: '我随从', cost: 1, atk: 3, health: 4, taunt: true }],
    },
  };
  const snap = snapshotBgBoardExport(bg);
  assert.ok(snap);
  assert.equal(snap!.mine[0]?.cardId, 'M1');
  assert.equal(snap!.opp[0]?.cardId, 'O1');
  assert.equal(snap!.myHero, 'H1');
  assert.equal(snap!.oppHero, 'H2');
});
