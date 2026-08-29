import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);

function fullEntity(
  id: number,
  cardId: string,
  zone: string,
  controller: number,
  cardType: string,
): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
}

function fixtureHeader(): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=ZONE value=PLAY'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=HERO_ENTITY value=10'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=HERO_ENTITY value=11'),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function loadFakeCards(db: CardsDb): void {
  db.loadFromArray([
    { id: 'MIN_LO', dbfId: 101, name: 'Low Cost Minion', cost: 1, type: 'MINION' },
    { id: 'MIN_HI', dbfId: 102, name: 'High Cost Minion', cost: 4, type: 'MINION' },
    { id: 'SPELL_X', dbfId: 103, name: 'Discard Spell', cost: 2, type: 'SPELL' },
    { id: 'MIN_MILL', dbfId: 104, name: 'Milled Creature', cost: 3, type: 'MINION' },
    { id: 'SPELL_PLAY', dbfId: 105, name: 'Played Spell', cost: 1, type: 'SPELL' },
  ]);
}

test('tracker: graveyard died / discarded / milled + sort + reset', () => {
  const db = new CardsDb(os.tmpdir());
  loadFakeCards(db);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  tracker.feedPower(fixtureHeader(), false);
  assert.equal(tracker.graveVM(), null);

  // 我方两只随从入场后阵亡（费用不同，用于排序：died 内按费用）
  tracker.feedPower(
    [
      ...fullEntity(40, 'MIN_HI', 'PLAY', 1, 'MINION'),
      ...fullEntity(41, 'MIN_LO', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=High Cost Minion id=40 zone=PLAY zonePos=1 cardId=MIN_HI player=1] tag=ZONE value=GRAVEYARD ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Low Cost Minion id=41 zone=PLAY zonePos=2 cardId=MIN_LO player=1] tag=ZONE value=GRAVEYARD ',
      ),
      // 同一只再死一次 → count 累加（再造一只同 id 卡）
      ...fullEntity(42, 'MIN_LO', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Low Cost Minion id=42 zone=PLAY zonePos=1 cardId=MIN_LO player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  // 对手弃牌：HAND→GRAVEYARD，不包 PLAY block
  tracker.feedPower(
    [
      ...fullEntity(50, 'SPELL_X', 'HAND', 2, 'SPELL'),
      P(
        'TAG_CHANGE Entity=[entityName=Discard Spell id=50 zone=HAND zonePos=1 cardId=SPELL_X player=2] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  // 我方被磨：DECK→GRAVEYARD
  tracker.feedPower(
    [
      ...fullEntity(60, 'MIN_MILL', 'DECK', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Milled Creature id=60 zone=DECK zonePos=0 cardId=MIN_MILL player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  // 法术结算进墓地：不应收集（from PLAY 但非 MINION）
  tracker.feedPower(
    [
      ...fullEntity(70, 'SPELL_PLAY', 'PLAY', 1, 'SPELL'),
      P(
        'TAG_CHANGE Entity=[entityName=Played Spell id=70 zone=PLAY zonePos=0 cardId=SPELL_PLAY player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  const grave = tracker.graveVM();
  assert.ok(grave);

  // 我方：2 died（MIN_LO×2, MIN_HI×1）+ 1 milled；排序 died 在前，同 kind 按费用
  assert.equal(grave!.mine.length, 3);
  assert.deepEqual(
    grave!.mine.map((c) => [c.cardId, c.kind, c.count, c.cost]),
    [
      ['MIN_LO', 'died', 2, 1],
      ['MIN_HI', 'died', 1, 4],
      ['MIN_MILL', 'milled', 1, 3],
    ],
  );
  assert.equal(grave!.mine[0].name, 'Low Cost Minion');
  assert.equal(grave!.mine[2].name, 'Milled Creature');

  // 对手：1 discarded
  assert.equal(grave!.opp.length, 1);
  assert.equal(grave!.opp[0].cardId, 'SPELL_X');
  assert.equal(grave!.opp[0].kind, 'discarded');
  assert.equal(grave!.opp[0].count, 1);
  assert.equal(grave!.opp[0].name, 'Discard Spell');

  // gameStart 清空
  tracker.feedPower([P('CREATE_GAME')], false);
  assert.equal(tracker.graveVM(), null);
});
