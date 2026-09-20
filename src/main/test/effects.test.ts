import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { isHsSecretCard, isHsSecretZoneQuest } from '../trackerModel';
import { Tracker } from '../tracker';
import {
  fullEntity,
  gameHeader,
  mulliganToTurn1,
  P,
  rankedGameInfo,
  secretEntity,
} from './fixtures/powerLog';

/** 开局到 MAIN_READY + TURN=1 + 我方当前玩家 */
function fixtureHeader(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(50, 'CS2_106', 'HAND', 1, 'WEAPON'),
    ...fullEntity(51, 'UNG_028', 'HAND', 1, 'SPELL'),
    ...fullEntity(52, 'REV_290', 'HAND', 1, 'LOCATION'),
    ...fullEntity(53, 'SW_450', 'HAND', 1, 'SPELL'),
    ...fullEntity(54, 'SW_450t2', 'HAND', 1, 'SPELL'),
    ...fullEntity(55, 'EX1_287', 'HAND', 1, 'SPELL'),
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
    // 任务线本体：带 QUESTLINE
    {
      id: 'SW_450',
      dbfId: 3004,
      name: '寻求指引',
      cost: 1,
      type: 'SPELL',
      mechanics: ['QUESTLINE'],
    },
    // 任务线的后续阶段：**没有任何机制标记** —— 正是它让「排除任务机制」那版漏网
    { id: 'SW_450t2', dbfId: 3005, name: '寻求指引（第二阶段）', cost: 1, type: 'SPELL' },
    // 真机 HSJSON：风暴城牧师任务线不标 QUESTLINE；第二阶段只有 DISCOVER
    {
      id: 'SW_433',
      dbfId: 64349,
      name: '寻求指引',
      cost: 1,
      type: 'SPELL',
      rarity: 'LEGENDARY',
    },
    {
      id: 'SW_433t',
      dbfId: 64350,
      name: '发现虚空碎片',
      cost: 1,
      type: 'SPELL',
      rarity: 'LEGENDARY',
      mechanics: ['DISCOVER'],
    },
    // 真·奥秘：SPELL + SECRET
    {
      id: 'EX1_287',
      dbfId: 3006,
      name: '法术反制',
      cost: 3,
      type: 'SPELL',
      mechanics: ['SECRET'],
    },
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

/** 把一张手牌打进 SECRET 区（任务 / 任务线 / 奥秘在炉石里都是这么走的） */
function playToSecret(id: number, name: string, cardId: string): string[] {
  return [
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] tag=ZONE value=SECRET `,
    ),
    P('BLOCK_END'),
    // SHOW_ENTITY 补揭示也是一条登记路径（偷取 / 身份迟到），一并覆盖
    P(
      `SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN id=${id} zone=SECRET zonePos=0 cardId= player=1] CardID=${cardId}`,
    ),
  ];
}

test('SECRET 区住着任务与奥秘两类牌：只有真·奥秘能进「我方奥秘」', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...playToSecret(53, '寻求指引', 'SW_450'),
      ...playToSecret(54, '寻求指引（第二阶段）', 'SW_450t2'),
      ...playToSecret(55, '法术反制', 'EX1_287'),
    ],
    false,
  );
  const ids = [...tracker.debugSessions().cs.mySecretCards.values()].sort();

  // 真·奥秘必须还在 —— 这条防的是「把功能修没了」
  assert.deepEqual(
    ids,
    ['EX1_287'],
    `我方奥秘应当只有法术反制，实际：${ids.join(', ') || '（空）'}`,
  );

  // 任务线本体带 QUESTLINE 标记
  assert.ok(!ids.includes('SW_450'), '任务线本体被登记成了我方奥秘');
  // 任务线的后续阶段**没有任何机制标记**：先前「排除任务机制」的反向写法在这里漏网，
  // 所以判定必须是正向的（SPELL + SECRET），而不是「不是任务就算奥秘」
  assert.ok(!ids.includes('SW_450t2'), '无机制标记的任务线阶段被登记成了我方奥秘');
});

test('卡牌库查不到的 SECRET 区牌不得再按奥秘收下', () => {
  // 旧口径「缺一张就收下」会把未收录的任务线阶段收成「我方奥秘」；真机发现虚空碎片就是这样冒出来的。
  const tracker = makeTracker();
  tracker.feedPower([...fixtureHeader(), ...playToSecret(60, '未收录的牌', 'NEW_999')], false);
  const ids = [...tracker.debugSessions().cs.mySecretCards.values()];
  assert.ok(!ids.includes('NEW_999'), '查不到的牌不该再进我方奥秘');
});

test('HSJSON 不标 QUESTLINE 的风暴城任务线：不当奥秘，进 effects 任务', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(61, 'SW_433t', 'HAND', 1, 'SPELL'),
      ...playToSecret(61, '发现虚空碎片', 'SW_433t'),
      P(
        'TAG_CHANGE Entity=[entityName=发现虚空碎片 id=61 zone=SECRET zonePos=0 cardId=SW_433t player=1] tag=QUEST_PROGRESS_TOTAL value=2 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=发现虚空碎片 id=61 zone=SECRET zonePos=0 cardId=SW_433t player=1] tag=QUEST_PROGRESS value=1 ',
      ),
    ],
    false,
  );
  const secretIds = [...tracker.debugSessions().cs.mySecretCards.values()];
  assert.ok(!secretIds.includes('SW_433t'), '发现虚空碎片被登记成了我方奥秘');
  const quest = tracker.effectsVM()?.mine.find((e) => e.kind === 'quest' && e.cardId === 'SW_433t');
  assert.ok(quest, '发现虚空碎片应记为任务');
  assert.equal(quest!.progress, 1);
  assert.equal(quest!.total, 2);
});

/** 真机：寻求指引在手牌/牌库 SHOW 就会带 QUEST_PROGRESS_TOTAL，霍格开局再复制一张同名。 */
function revealSeekGuidance(id: number, zone: 'HAND' | 'DECK'): string[] {
  return [
    P(
      `SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=${id} zone=${zone} zonePos=0 cardId= player=1] CardID=SW_433`,
    ),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=SPELL'),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=ENTITY_ID value=${id}`),
    P('    tag=RARITY value=LEGENDARY'),
    P('    tag=QUEST_PROGRESS_TOTAL value=3'),
    P('    tag=QUESTLINE value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
}

test('寻求指引：手牌/牌库揭示不得进场上，霍格复制也不算第二枚任务', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(62, 'SW_433', 'HAND', 1, 'SPELL'),
      ...fullEntity(95, '', 'DECK', 1, 'SPELL'),
      ...revealSeekGuidance(62, 'HAND'),
      ...revealSeekGuidance(95, 'DECK'),
    ],
    false,
  );
  const before = (tracker.effectsVM()?.mine ?? []).filter((e) => e.kind === 'quest');
  assert.equal(before.length, 0, `揭示未打出就进了场上：${before.map((e) => e.cardId).join(', ')}`);

  tracker.feedPower([...playToSecret(62, '寻求指引', 'SW_433')], false);
  const after = (tracker.effectsVM()?.mine ?? []).filter((e) => e.kind === 'quest');
  assert.equal(after.length, 1, `打出后场上任务数应为 1，实际 ${after.length}`);
  assert.equal(after[0]!.cardId, 'SW_433');
  assert.equal(after[0]!.total, 3, '牌库揭示缓存的 QUEST_PROGRESS_TOTAL 打出后应带上');
  assert.equal(after[0]!.progress, 0);
});

test('isHsSecretCard / isHsSecretZoneQuest：查不到不当奥秘，风暴城任务线当任务', () => {
  assert.equal(isHsSecretCard(undefined), false);
  assert.equal(isHsSecretCard({ type: 'SPELL', mechanics: ['SECRET'] }), true);
  assert.equal(isHsSecretCard({ type: 'SPELL', mechanics: ['QUESTLINE', 'SECRET'] }), false);
  assert.equal(isHsSecretZoneQuest({ type: 'SPELL', mechanics: ['QUEST'] }), true);
  assert.equal(
    isHsSecretZoneQuest({ type: 'SPELL', rarity: 'LEGENDARY', mechanics: ['DISCOVER'] }),
    true,
  );
  assert.equal(
    isHsSecretZoneQuest({ type: 'SPELL', rarity: 'LEGENDARY', mechanics: ['SECRET'] }),
    false,
  );
  assert.equal(isHsSecretZoneQuest({ type: 'SPELL', mechanics: ['DISCOVER'] }), false);
});

test('QUEST_PROGRESS 不得无条件建任务或抹掉对手奥秘', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...secretEntity(90, 2),
      // FULL_ENTITY 块要等下一条非缩进行才 closePending，否则 zone 事件发不出去
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const secrets = tracker.debugSessions().cs.activeSecrets;
  assert.ok(secrets.has(90), '对手隐藏奥秘应先登记');
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=90 zone=SECRET zonePos=0 cardId= player=2] tag=QUEST_PROGRESS value=1 ',
      ),
    ],
    false,
  );
  assert.ok(secrets.has(90), '无关 QUEST_PROGRESS 不得抹掉对手奥秘');
  const blank = tracker
    .effectsVM()
    ?.opp.find((e) => e.kind === 'quest' && (!e.cardId || e.name === ''));
  assert.equal(blank, undefined, '空 cardId 不得建无名任务行');
});

test('悬浮层不得再渲染我方奥秘区块', () => {
  const root = path.resolve(__dirname, '../../..');
  const deck = fs.readFileSync(
    path.join(root, 'src/renderer/src/overlayConstructed/deck.ts'),
    'utf8',
  );
  const hud = fs.readFileSync(path.join(root, 'src/renderer/src/overlayHud.ts'), 'utf8');
  const overlay = fs.readFileSync(path.join(root, 'src/renderer/src/overlay.ts'), 'utf8');
  assert.doesNotMatch(deck, /mySecretsSection/, '卡组面板又挂上了我方奥秘');
  assert.doesNotMatch(hud, /function mySecretsSection/, 'HUD 又实现了我方奥秘区块');
  assert.doesNotMatch(overlay, /mySecretsSection/, 'overlay 宿主又暴露了我方奥秘');
});
