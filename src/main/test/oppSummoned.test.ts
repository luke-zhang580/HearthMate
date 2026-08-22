import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);
const CLOSE = P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION');

function fullEntity(
  id: number,
  cardId: string,
  zone: string,
  controller: number,
  cardType: string,
  extraTags: string[] = [],
): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
    ...extraTags.map((t) => P(`    ${t}`)),
  ];
}

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'TOK1', dbfId: 901, name: '衍生淤泥', cost: 2, type: 'MINION' },
    { id: 'TOK2', dbfId: 902, name: '衍生鱼人', cost: 1, type: 'MINION' },
    { id: 'SRC1', dbfId: 903, name: '兽群呼唤', cost: 8, type: 'SPELL' },
    { id: 'HP1', dbfId: 904, name: '英雄技能', cost: 2, type: 'HERO_POWER' },
    { id: 'MIN1', dbfId: 905, name: '手牌随从', cost: 3, type: 'MINION' },
  ]);
  return db;
}

function header(): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

test('对手衍生/召唤进场：token 计数、创建者标注、手牌打出不混入', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      // 场上有一张来源牌（供 CREATOR 引用）
      ...fullEntity(40, 'SRC1', 'PLAY', 2, 'SPELL'),
      // 对手衍生两只 TOK1（带 CREATOR 指向 40）+ 一只 TOK2
      ...fullEntity(50, 'TOK1', 'PLAY', 2, 'MINION', ['tag=CREATOR value=40']),
      ...fullEntity(51, 'TOK1', 'PLAY', 2, 'MINION', ['tag=CREATOR value=40']),
      ...fullEntity(52, 'TOK2', 'PLAY', 2, 'MINION'),
      // 对手英雄技能实体进场：不应计入
      ...fullEntity(53, 'HP1', 'PLAY', 2, 'HERO_POWER'),
      // 对手从手牌正常打出随从：计入 played 而非 summoned
      ...fullEntity(60, '', 'HAND', 2, 'INVALID'),
      CLOSE,
    ],
    false,
  );
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=60 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=60 zone=HAND zonePos=0 cardId= player=2] CardID=MIN1',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );

  const opp = tracker.oppVM();
  assert.equal(opp.summoned.length, 2);
  const tok1 = opp.summoned.find((s) => s.cardId === 'TOK1');
  assert.equal(tok1?.count, 2);
  assert.equal(tok1?.creatorName, '兽群呼唤');
  assert.equal(opp.summoned.find((s) => s.cardId === 'TOK2')?.count, 1);
  // 英雄技能与手牌打出的不在衍生列表
  assert.ok(!opp.summoned.some((s) => s.cardId === 'HP1'));
  assert.ok(!opp.summoned.some((s) => s.cardId === 'MIN1'));
  assert.ok(opp.played.some((p) => p.cardId === 'MIN1'));
});

test('对手衍生物无 CREATOR 时仍给出兄弟可能牌', () => {
  const db = makeDb();
  db.loadFirestonePack({
    version: '1',
    extractedAt: 1,
    related: { SRC1: ['TOK1', 'TOK2'] },
    groups: {},
  });
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(52, 'TOK2', 'PLAY', 2, 'MINION'), CLOSE], false);
  const tok2 = tracker.oppVM().summoned.find((s) => s.cardId === 'TOK2');
  assert.ok(tok2);
  assert.equal(tok2!.creatorCardId, undefined);
  assert.ok(tok2!.possibleCards?.some((c) => c.cardId === 'TOK1'));
});

test('对手手牌衍生标记：CREATOR 后补更新与揭示补录', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(40, 'SRC1', 'PLAY', 2, 'SPELL'),
      // 隐藏牌生成进对手手牌，创建时没有 CREATOR 标签
      ...fullEntity(80, '', 'HAND', 2, 'INVALID'),
      CLOSE,
    ],
    false,
  );
  let rec = tracker.oppVM().hand.find((h) => h.turn >= 0);
  assert.ok(rec);
  assert.equal(rec!.creatorCardId, undefined);

  // 独立 TAG_CHANGE 后补 CREATOR → 标记更新
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=80 zone=HAND zonePos=1 cardId= player=2] tag=CREATOR value=40 ',
      ),
    ],
    false,
  );
  rec = tracker.oppVM().hand[0];
  assert.equal(rec.creatorCardId, 'SRC1');
  assert.equal(rec.creatorName, '兽群呼唤');

  // 另一张隐藏手牌：SHOW 揭示时带 CREATOR_DBID → 补录创建者
  tracker.feedPower(
    [
      ...fullEntity(81, '', 'HAND', 2, 'INVALID'),
      CLOSE,
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=81 zone=HAND zonePos=2 cardId= player=2] CardID=TOK2',
      ),
      P('    tag=CREATOR_DBID value=903'),
      CLOSE,
    ],
    false,
  );
  const rec2 = tracker.oppVM().hand.find((h) => h.cardId === 'TOK2');
  assert.ok(rec2);
  assert.equal(rec2!.creatorCardId, 'SRC1');
});

test('对局结束后延迟自动清空残留（不等场景切换）', async () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.postGameClearMs = 20; // 测试压缩延迟
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(50, 'TOK1', 'PLAY', 2, 'MINION'),
      CLOSE,
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  // 刚结束：结果在、残留在
  assert.equal(tracker.gameVM().result, 'WON');
  assert.equal(tracker.oppVM().summoned.length, 1);

  await new Promise((r) => setTimeout(r, 80));
  // 延迟后：残留清空、结果复位
  assert.equal(tracker.gameVM().result, undefined);
  assert.equal(tracker.oppVM().summoned.length, 0);
});

test('dispose 取消 postGame 清场定时器（退出路径），且可重入', async () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.postGameClearMs = 20;
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(50, 'TOK1', 'PLAY', 2, 'MINION'),
      CLOSE,
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().result, 'WON');

  tracker.dispose();
  tracker.dispose(); // 可重入不抛

  await new Promise((r) => setTimeout(r, 80));
  // 对照上面的用例：未 dispose 时 80ms 后残留已被清空；dispose 后定时器取消，状态保持
  assert.equal(tracker.gameVM().result, 'WON');
  assert.equal(tracker.oppVM().summoned.length, 1);
});

test('对手手牌按 ZONE_POSITION 实际顺序排列', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      // 三张手牌，入手顺序 80→81→82，但实际位置 3→1→2
      ...fullEntity(80, '', 'HAND', 2, 'INVALID', ['tag=ZONE_POSITION value=3']),
      ...fullEntity(81, '', 'HAND', 2, 'INVALID', ['tag=ZONE_POSITION value=1']),
      ...fullEntity(82, '', 'HAND', 2, 'INVALID', ['tag=ZONE_POSITION value=2']),
      CLOSE,
    ],
    false,
  );
  let hand = tracker.oppVM().hand;
  assert.deepEqual(
    hand.map((h) => h.pos),
    [1, 2, 3],
  );

  // 手牌重排（独立 TAG_CHANGE）：80 移到位置 1，81 移到 3
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=80 tag=ZONE_POSITION value=1 '),
      P('TAG_CHANGE Entity=81 tag=ZONE_POSITION value=3 '),
    ],
    false,
  );
  hand = tracker.oppVM().hand;
  assert.deepEqual(
    hand.map((h) => h.pos),
    [1, 2, 3],
  );
});

test('对手衍生：复活（GRAVEYARD→PLAY）计入，新对局清空', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(70, 'TOK1', 'GRAVEYARD', 2, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=衍生淤泥 id=70 zone=GRAVEYARD zonePos=0 cardId=TOK1 player=2] tag=ZONE value=PLAY ',
      ),
    ],
    false,
  );
  assert.equal(tracker.oppVM().summoned.find((s) => s.cardId === 'TOK1')?.count, 1);

  tracker.feedPower([P('CREATE_GAME')], false);
  assert.equal(tracker.oppVM().summoned.length, 0);
});
