import test from 'node:test';
import assert from 'node:assert/strict';
import { PowerLogParser } from '../hs/powerLog';
import { discoverIsGeneral, discoverShouldShow } from '../hs/discover';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import * as os from 'node:os';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);

test('discover helpers：只展示 GENERAL 且有候选', () => {
  assert.equal(discoverIsGeneral('GENERAL'), true);
  assert.equal(discoverIsGeneral('MULLIGAN'), false);
  assert.equal(discoverShouldShow(null, true), false);
  assert.equal(
    discoverShouldShow(
      { id: 1, choiceType: 'GENERAL', cards: [{ entityId: 1, cardId: 'X' }] },
      true,
    ),
    true,
  );
  assert.equal(
    discoverShouldShow(
      { id: 1, choiceType: 'GENERAL', cards: [{ entityId: 1, cardId: 'X' }] },
      false,
    ),
    false,
  );
});

test('powerLog：EntityChoices 发出 discover，EntitiesChosen 结束', () => {
  const p = new PowerLogParser();
  const evs: { type: string }[] = [];
  p.onEvent = (e) => evs.push(e);
  p.handleLine(P('CREATE_GAME'));
  p.handleLine(P('    GameEntity EntityID=1'));
  p.handleLine(P('        tag=CARDTYPE value=GAME'));
  p.handleLine(P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'));
  p.handleLine(P('        tag=CONTROLLER value=1'));
  p.handleLine(P('        tag=CARDTYPE value=PLAYER'));
  p.handleLine(
    L(
      'GameState.DebugPrintEntityChoices() - id=3 Player=Me TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1',
    ),
  );
  p.handleLine(
    L(
      'GameState.DebugPrintEntityChoices() -   Source=[entityName=Tracking id=50 zone=PLAY zonePos=0 cardId=DS1_184 player=1]',
    ),
  );
  p.handleLine(
    L(
      'GameState.DebugPrintEntityChoices() -   Entities[0]=[entityName=Fireball id=51 zone=SETASIDE zonePos=0 cardId=CS2_029 player=1]',
    ),
  );
  p.handleLine(L('GameState.DebugPrintEntitiesChosen() - id=3 Player=Me EntitiesCount=1'));
  const disc = evs.filter((e) => e.type === 'discover') as Array<{
    type: 'discover';
    sourceCardId?: string;
    cards: { cardId: string }[];
  }>;
  const end = evs.filter((e) => e.type === 'discoverEnd');
  assert.ok(disc.length >= 1);
  assert.equal(disc[0]?.sourceCardId, 'DS1_184');
  assert.equal(disc[0]?.cards[0]?.cardId, 'CS2_029');
  assert.equal(end.length, 1);
});

test('tracker：discoverVM 只在我方 GENERAL 选择时出现', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'DS1_184', dbfId: 1, name: '追踪术', cost: 1, type: 'SPELL' },
    { id: 'CS2_029', dbfId: 2, name: '火球术', cost: 4, type: 'SPELL' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=10'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=11'),
      P('FULL_ENTITY - Creating ID=10 CardID=HERO_08'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=HERO'),
      P('FULL_ENTITY - Creating ID=11 CardID=HERO_01'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=HERO'),
      L('GameState.DebugPrintGame() - PlayerID=1, PlayerName=Me#123'),
      L('GameState.DebugPrintGame() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      L(
        'GameState.DebugPrintEntityChoices() - id=3 Player=Me#123 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1',
      ),
      L(
        'GameState.DebugPrintEntityChoices() -   Source=[entityName=Tracking id=50 zone=PLAY zonePos=0 cardId=DS1_184 player=1]',
      ),
      L(
        'GameState.DebugPrintEntityChoices() -   Entities[0]=[entityName=Fireball id=51 zone=SETASIDE zonePos=0 cardId=CS2_029 player=1]',
      ),
    ],
    false,
  );
  const vm = tracker.discoverVM();
  assert.ok(vm);
  assert.equal(vm!.sourceCardId, 'DS1_184');
  assert.equal(vm!.cards[0]?.name, '火球术');
});

test('竞技场发现池：VAN_/CORE_ 与池内基础 id 对上', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'DS1_184', dbfId: 1, name: '追踪术', cost: 1, type: 'SPELL' },
    { id: 'CS2_029', dbfId: 2, name: '火球术', cost: 4, type: 'SPELL' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=10'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=11'),
      P('FULL_ENTITY - Creating ID=10 CardID=HERO_08'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=HERO'),
      P('FULL_ENTITY - Creating ID=11 CardID=HERO_01'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=HERO'),
      L('GameState.DebugPrintGame() - GameType=GT_ARENA'),
      L('GameState.DebugPrintGame() - PlayerID=1, PlayerName=Me#123'),
      L('GameState.DebugPrintGame() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      L(
        'GameState.DebugPrintEntityChoices() - id=3 Player=Me#123 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1',
      ),
      L(
        'GameState.DebugPrintEntityChoices() -   Source=[entityName=Tracking id=50 zone=PLAY zonePos=0 cardId=DS1_184 player=1]',
      ),
      L(
        'GameState.DebugPrintEntityChoices() -   Entities[0]=[entityName=Fireball id=51 zone=SETASIDE zonePos=0 cardId=VAN_CS2_029 player=1]',
      ),
    ],
    false,
  );
  tracker.setArenaDiscoverIds(['CORE_CS2_029']);
  const vm = tracker.discoverVM();
  assert.ok(vm);
  assert.equal(vm!.cards[0]?.inArenaPool, true);
});
