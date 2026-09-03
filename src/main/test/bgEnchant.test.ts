import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { collectEnchantCardIds, MAX_BG_ENCHANT_IDS } from '../trackerBg';
import { bgGameHeader, fullEntity, G, P } from './fixtures/powerLog';

test('collectEnchantCardIds：按宿主收集、上限 8、无则 undefined', () => {
  const enchParent = new Map<number, number>([
    [80, 20],
    [81, 20],
    [82, 21],
    [83, 20],
  ]);
  const enchCards = new Map<number, string>([
    [80, 'BG21_000e'],
    [81, 'BG31_176e'],
    [83, ''],
  ]);
  assert.deepEqual(collectEnchantCardIds(enchParent, enchCards, 20), ['BG21_000e', 'BG31_176e']);
  assert.equal(
    collectEnchantCardIds(enchParent, enchCards, 21),
    undefined,
    '有关系无 cardId 不产出',
  );
  assert.equal(collectEnchantCardIds(enchParent, enchCards, 99), undefined);
  const manyParent = new Map<number, number>();
  const manyCards = new Map<number, string>();
  for (let i = 0; i < 12; i++) {
    manyParent.set(100 + i, 1);
    manyCards.set(100 + i, `E${i}`);
  }
  assert.equal(collectEnchantCardIds(manyParent, manyCards, 1)?.length, MAX_BG_ENCHANT_IDS);
});

test('tracker: 战棋 ATTACHED 进入快照 enchantCardIds（enchParent 在战棋局照常填充）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'BG_MY_A', dbfId: 1, name: '我方随从', cost: 1, type: 'MINION', techLevel: 2 },
    { id: 'BG21_000e', dbfId: 2, name: '跳蛙附魔', cost: 0, type: 'ENCHANTMENT' },
    { id: 'TB_BaconShop_HERO_01', dbfId: 3, name: '我方英雄', cost: 0, type: 'HERO' },
    { id: 'TB_BaconShop_HERO_02', dbfId: 4, name: '对手英雄', cost: 0, type: 'HERO' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgGameHeader(),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=RivalA#1'),
      P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4 }),
      ...fullEntity(80, 'BG21_000e', 'PLAY', 1, 'ENCHANTMENT', { ATTACHED: 20 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  const mine = tracker.bgVM()?.myCombatBoard?.cards ?? [];
  const card = mine.find((c) => c.cardId === 'BG_MY_A');
  assert.ok(card, '战斗快照应含我方随从');
  assert.deepEqual(card!.enchantCardIds, ['BG21_000e'], 'ATTACHED 必须进入快照而非静默丢弃');
});
