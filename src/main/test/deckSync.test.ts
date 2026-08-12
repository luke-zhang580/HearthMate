import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const SAMPLE = 'AAEBAZ8FAvYC7Z8EDqECtAKcnwTrnwTJoATWoASe1AS6xwW8jwa0nga1ngalswbt5gaa/AcAAA==';

const D = (s: string) => `I 12:00:00.0000000 ${s}`;
const P = (s: string) => `D 10:00:00.0000000 GameState.DebugPrintPower() - ${s}`;
const G = (s: string) => `D 10:00:00.0000000 GameState.DebugPrintGame() - ${s}`;
const LS = (prev: string, cur: string) =>
  `D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=${prev} currMode=${cur}`;

function makeTracker(): Tracker {
  return new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
}

function minimalGameHeader(): string[] {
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
  ];
}

test('收藏界面保存卡组（Finished Editing Deck）后立即同步为当前卡组', () => {
  const tracker = makeTracker();
  tracker.feedDecks([D('Finished Editing Deck:'), D('### 自定义 牧师'), D('# Deck ID: 123'), D(SAMPLE)]);
  const deck = tracker.deckVM();
  assert.ok(deck);
  assert.equal(deck!.name, '自定义 牧师');
  assert.equal(deck!.source, 'auto');
  assert.equal(deck!.cards.reduce((s, c) => s + c.initial, 0), 30);
});

test('登录时的卡组列表（Deck Contents Received）不改变当前卡组', () => {
  const tracker = makeTracker();
  tracker.feedDecks([D('Deck Contents Received:'), D('### 某卡组'), D('# Deck ID: 1'), D(SAMPLE)]);
  assert.equal(tracker.deckVM(), null);
});

test('对局中不切换卡组；结束离开战斗场景后清空对局状态并恢复满编', () => {
  const tracker = makeTracker();
  tracker.feedDecks([D('Finding Game With Deck:'), D('### 对局卡组'), D('# Deck ID: 2'), D(SAMPLE)]);
  tracker.feedLoading([LS('TOURNAMENT', 'GAMEPLAY')]);
  tracker.feedPower(minimalGameHeader(), false);
  assert.equal(tracker.gameVM().inGame, true);
  assert.equal(tracker.deckVM()!.name, '对局卡组');

  // 对局中出现的编辑保存不切换当前卡组
  tracker.feedDecks([D('Finished Editing Deck:'), D('### 编辑中卡组'), D('# Deck ID: 3'), D(SAMPLE)]);
  assert.equal(tracker.deckVM()!.name, '对局卡组');

  // 结束对局
  tracker.feedPower(
    [P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '), P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE')],
    false,
  );
  assert.equal(tracker.gameVM().result, 'WON');

  // 离开战斗场景 → 状态清空，切到最近交互的卡组（刚编辑保存的）
  tracker.feedLoading([LS('GAMEPLAY', 'COLLECTIONMANAGER')]);
  const game = tracker.gameVM();
  assert.equal(game.inGame, false);
  assert.equal(game.result, undefined);
  assert.equal(game.turn, 0);
  assert.equal(tracker.oppVM().played.length, 0);
  const deck = tracker.deckVM();
  assert.ok(deck);
  assert.equal(deck!.name, '编辑中卡组');
  assert.equal(deck!.totalRemaining, 30);
  assert.equal(deck!.handSize, 0);
});
