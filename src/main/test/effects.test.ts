import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { fullEntity, gameHeader, mulliganToTurn1, P, rankedGameInfo } from './fixtures/powerLog';

/** 开局到 MAIN_READY + TURN=1 + 我方当前玩家 */
function fixtureHeader(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(50, 'CS2_106', 'HAND', 1, 'WEAPON'),
    ...fullEntity(51, 'UNG_028', 'HAND', 1, 'SPELL'),
    ...fullEntity(52, 'REV_290', 'HAND', 1, 'LOCATION'),
    ...rankedGameInfo(),
    ...mulliganToTurn1(),
  ];
}

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'CS2_106', dbfId: 3001, name: '炽炎战斧', cost: 3, type: 'WEAPON' },
    {
      id: 'UNG_028',
      dbfId: 3002,
      name: '打开时空之门',
      cost: 1,
      type: 'SPELL',
      mechanics: ['QUEST'],
    },
    { id: 'REV_290', dbfId: 3003, name: '墓地', cost: 3, type: 'LOCATION' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  ]);
  return new Tracker(db, () => defaultSettings('zh-CN'));
}

test('effects: equip weapon → appears in effectsVM', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=炽炎战斧 id=50 zone=HAND zonePos=1 cardId=CS2_106 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=炽炎战斧 id=50 zone=HAND zonePos=1 cardId=CS2_106 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  const fx = tracker.effectsVM();
  assert.ok(fx);
  assert.equal(fx!.mine.length, 1);
  assert.equal(fx!.mine[0].kind, 'weapon');
  assert.equal(fx!.mine[0].cardId, 'CS2_106');
  assert.equal(fx!.mine[0].name, '炽炎战斧');
  assert.equal(fx!.opp.length, 0);
});

test('effects: 武器耐久与地标冷却进入 VM', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=炽炎战斧 id=50 zone=HAND zonePos=1 cardId=CS2_106 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=炽炎战斧 id=50 zone=HAND zonePos=1 cardId=CS2_106 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      P(
        'TAG_CHANGE Entity=[entityName=炽炎战斧 id=50 zone=PLAY zonePos=0 cardId=CS2_106 player=1] tag=ATK value=3 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=炽炎战斧 id=50 zone=PLAY zonePos=0 cardId=CS2_106 player=1] tag=DURABILITY value=2 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=炽炎战斧 id=50 zone=PLAY zonePos=0 cardId=CS2_106 player=1] tag=DAMAGE value=1 ',
      ),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=墓地 id=52 zone=HAND zonePos=1 cardId=REV_290 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=墓地 id=52 zone=HAND zonePos=1 cardId=REV_290 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      P(
        'TAG_CHANGE Entity=[entityName=墓地 id=52 zone=PLAY zonePos=0 cardId=REV_290 player=1] tag=LOCATION_ACTION_COOLDOWN value=2 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=墓地 id=52 zone=PLAY zonePos=0 cardId=REV_290 player=1] tag=TAG_SCRIPT_DATA_NUM_1 value=3 ',
      ),
    ],
    false,
  );
  const fx = tracker.effectsVM();
  const weapon = fx!.mine.find((e) => e.kind === 'weapon');
  const loc = fx!.mine.find((e) => e.kind === 'location');
  assert.equal(weapon?.atk, 3);
  assert.equal(weapon?.durability, 2);
  assert.equal(weapon?.damage, 1);
  assert.equal(loc?.cooldown, 2);
  assert.equal(loc?.uses, 3);
});

test('effects: quest HAND→SECRET + QUEST_PROGRESS updates progress', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=打开时空之门 id=51 zone=HAND zonePos=1 cardId=UNG_028 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=打开时空之门 id=51 zone=HAND zonePos=1 cardId=UNG_028 player=1] tag=ZONE value=SECRET ',
      ),
      P('BLOCK_END'),
      P(
        'TAG_CHANGE Entity=[entityName=打开时空之门 id=51 zone=SECRET zonePos=0 cardId=UNG_028 player=1] tag=QUEST_PROGRESS_TOTAL value=6 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=打开时空之门 id=51 zone=SECRET zonePos=0 cardId=UNG_028 player=1] tag=QUEST_PROGRESS value=2 ',
      ),
    ],
    false,
  );
  const fx = tracker.effectsVM();
  assert.ok(fx);
  const quest = fx!.mine.find((e) => e.kind === 'quest');
  assert.ok(quest);
  assert.equal(quest!.cardId, 'UNG_028');
  assert.equal(quest!.progress, 2);
  assert.equal(quest!.total, 6);
});

test('effects: weapon PLAY→GRAVEYARD removes from effectsVM', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'TAG_CHANGE Entity=[entityName=炽炎战斧 id=50 zone=HAND zonePos=1 cardId=CS2_106 player=1] tag=ZONE value=PLAY ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=炽炎战斧 id=50 zone=PLAY zonePos=0 cardId=CS2_106 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.equal(tracker.effectsVM(), null);
});

test('effects: location PLAY appears as location kind', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'TAG_CHANGE Entity=[entityName=墓地 id=52 zone=HAND zonePos=1 cardId=REV_290 player=1] tag=ZONE value=PLAY ',
      ),
    ],
    false,
  );
  const fx = tracker.effectsVM();
  assert.ok(fx);
  assert.equal(fx!.mine.length, 1);
  assert.equal(fx!.mine[0].kind, 'location');
  assert.equal(fx!.mine[0].cardId, 'REV_290');
});

test('任务住在 SECRET 区，但不得被登记成「我方奥秘」（真机：传说任务被识别成奥秘）', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=打开时空之门 id=51 zone=HAND zonePos=1 cardId=UNG_028 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=打开时空之门 id=51 zone=HAND zonePos=1 cardId=UNG_028 player=1] tag=ZONE value=SECRET ',
      ),
      P('BLOCK_END'),
      // SHOW_ENTITY 补揭示也是一条登记路径（偷取 / 迟到的身份），同样不能收任务
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN id=51 zone=SECRET zonePos=0 cardId= player=1] CardID=UNG_028',
      ),
    ],
    false,
  );
  // 它仍然是个任务（effects 那边照常）
  assert.ok(
    tracker.effectsVM()?.mine.some((e) => e.kind === 'quest' && e.cardId === 'UNG_028'),
    '任务本身必须仍在 effectsVM 里',
  );
  // 但不该出现在「我方奥秘」
  const secrets = tracker.deckVM()?.secrets ?? [];
  assert.deepEqual(
    secrets.filter((s) => s.cardId === 'UNG_028'),
    [],
    '任务被登记成了我方奥秘：SECRET 区住着任务 / 任务线 / 支线任务，登记时必须按机制排掉',
  );
});
