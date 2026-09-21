import test from 'node:test';
import assert from 'node:assert/strict';
import {
  formatMaskOpponentN,
  exportMatchRecords,
  battleTagNick,
  looksLikeBattleTag,
  maskMatchOpponentNames,
  maskOpponentNames,
  STREAMER_MASK_SHOW_MS,
  streamerMaskBgVisible,
  streamerMaskGameStartAction,
  streamerMaskMainVisible,
  streamerMaskTimerDelay,
  streamerMaskWithinWindow,
  streamerShouldMaskState,
  visibleMatchRecords,
  type MaskableState,
} from '../streamerMode';

const LABELS = {
  opponent: '对手',
  opponentN: (n: number) => `对手 ${n}`,
};

test('maskOpponentNames: 构筑对手名替换为脱敏文案，入参不被修改', () => {
  const state: MaskableState & { opp: { name?: string; handSize: number } } = {
    opp: { name: 'Rival#31337', handSize: 4 },
    bg: null,
  };
  const out = maskOpponentNames(state, LABELS);
  assert.equal(out.opp.name, '对手');
  // 其余字段原样保留
  assert.equal(out.opp.handSize, 4);
  // 纯函数：入参（底层数据的下发副本）不被就地修改
  assert.equal(state.opp.name, 'Rival#31337');
  assert.equal(out.bg, null);
  assert.equal(streamerShouldMaskState(true), true);
  assert.equal(streamerShouldMaskState(false), false);
});

test('maskOpponentNames: 对手名缺省时不动 opp 分支', () => {
  const state: MaskableState = { opp: {}, bg: null };
  const out = maskOpponentNames(state, LABELS);
  assert.equal(out.opp, state.opp);
});

test('maskOpponentNames: 战棋多玩家 BattleTag 依次脱敏，保留自己与英雄卡名', () => {
  const state: MaskableState = {
    opp: {},
    bg: {
      heroes: [
        { name: 'Me#1001' }, // 我自己：保留
        { name: 'Sniper#2002' }, // 对手玩家名：→ 对手 1
        { name: '拉格纳罗斯' }, // 英雄卡名：保留（规格「直接用英雄名」档）
        { name: 'Stalker#3003' }, // 对手玩家名：→ 对手 2
      ],
    },
  };
  const out = maskOpponentNames(state, { ...LABELS, myName: 'Me#1001' });
  assert.deepEqual(
    out.bg!.heroes.map((h) => h.name),
    ['Me#1001', '对手 1', '拉格纳罗斯', '对手 2'],
  );
  // 入参不被修改
  assert.deepEqual(
    state.bg!.heroes.map((h) => h.name),
    ['Me#1001', 'Sniper#2002', '拉格纳罗斯', 'Stalker#3003'],
  );
});

test('maskOpponentNames: 战网名与官方榜 MMR 在主播模式剥掉', () => {
  const state: MaskableState = {
    opp: {},
    bg: {
      heroes: [
        { name: '尤格-萨隆', playerName: 'Me#1001' },
        { name: '拉格纳罗斯', playerName: 'Sniper#2002' },
      ],
      oppMmr: [{ name: 'Sniper#2002', rating: 9000, rank: 12 }],
    },
  };
  const out = maskOpponentNames(state, { ...LABELS, myName: 'Me#1001' });
  assert.equal(out.bg!.heroes[0]?.playerName, undefined);
  assert.equal(out.bg!.heroes[1]?.playerName, undefined);
  assert.equal(out.bg!.oppMmr, undefined);
  assert.equal(state.bg!.heroes[1]?.playerName, 'Sniper#2002');
  assert.equal(state.bg!.oppMmr?.[0]?.rating, 9000);
});

test('maskOpponentNames: 全部为英雄卡名时 bg 分支原样返回（不做无谓拷贝）', () => {
  const state: MaskableState = {
    opp: {},
    bg: { heroes: [{ name: '尤格-萨隆' }, { name: '阿莱克丝塔萨' }] },
  };
  const out = maskOpponentNames(state, LABELS);
  assert.equal(out.bg, state.bg);
});

test('maskMatchOpponentNames: 每条 oppName 脱敏，myName 与其余字段保留', () => {
  const list = [
    { ts: 1, oppName: 'Foe#1234', myName: 'Me#1001', result: 'WON' },
    { ts: 2, myName: 'Me#1001', result: 'LOST' }, // 旧记录可能缺 oppName
    { ts: 3, oppName: 'Foe2#5678', myName: 'Me#1001', result: 'WON' },
  ];
  const out = maskMatchOpponentNames(list, '对手');
  assert.equal(out[0].oppName, '对手');
  assert.equal(out[0].myName, 'Me#1001');
  assert.equal(out[0].result, 'WON');
  assert.equal(out[1].oppName, undefined);
  assert.equal(out[2].oppName, '对手');
  // 底层列表不被修改
  assert.equal(list[0].oppName, 'Foe#1234');
});

test('visibleMatchRecords：关主播模式原样返回', () => {
  const list = [{ oppName: 'Foe#1' }];
  assert.equal(visibleMatchRecords(list, false, '对手'), list);
  assert.equal(visibleMatchRecords(list, true, '对手')[0].oppName, '对手');
});

test('exportMatchRecords：主播模式默认脱敏，只有显式保留才输出真名', () => {
  const records = [{ oppName: 'Foe#1' }];
  assert.equal(exportMatchRecords(records, true, false, '对手')[0]?.oppName, '对手');
  assert.equal(exportMatchRecords(records, true, true, '对手'), records);
  assert.equal(exportMatchRecords(records, false, false, '对手'), records);
});

test('looksLikeBattleTag: BattleTag 形态识别', () => {
  assert.equal(looksLikeBattleTag('Player#1234'), true);
  assert.equal(looksLikeBattleTag('玩家#5678'), true);
  assert.equal(looksLikeBattleTag('拉格纳罗斯'), false);
  assert.equal(looksLikeBattleTag('The Innkeeper'), false);
  assert.equal(battleTagNick('Player#1234'), 'Player');
  assert.equal(battleTagNick('拉格纳罗斯'), '拉格纳罗斯');
});

test('formatMaskOpponentN：替换全部 {n} 占位', () => {
  assert.equal(formatMaskOpponentN('对手 {n}', 2), '对手 2');
  assert.equal(formatMaskOpponentN('Opp {n} ({n})', 3), 'Opp 3 (3)');
  assert.equal(STREAMER_MASK_SHOW_MS, 20_000);
  assert.equal(streamerMaskGameStartAction(false, true, true, true), 'clear');
  assert.equal(streamerMaskGameStartAction(true, false, false, null), 'set');
  assert.equal(streamerMaskGameStartAction(true, true, true, false), 'reset');
  assert.equal(streamerMaskGameStartAction(true, true, true, true), 'keep');
  assert.equal(streamerMaskWithinWindow(1000, 20_999), true);
  assert.equal(streamerMaskWithinWindow(1000, 21_000), false);
  assert.equal(streamerMaskWithinWindow(0, 1000), false);
  assert.equal(
    streamerMaskMainVisible({
      enabled: true,
      preview: true,
      inGame: false,
      always: false,
      withinWindow: false,
    }),
    true,
  );
  assert.equal(
    streamerMaskMainVisible({
      enabled: true,
      preview: false,
      inGame: true,
      always: false,
      withinWindow: false,
    }),
    false,
  );
  assert.equal(
    streamerMaskMainVisible({
      enabled: true,
      preview: false,
      inGame: true,
      always: true,
      withinWindow: false,
    }),
    true,
  );
  assert.equal(
    streamerMaskBgVisible({ enabled: true, preview: false, inGame: true, hasBg: true }),
    true,
  );
  assert.equal(
    streamerMaskBgVisible({ enabled: true, preview: false, inGame: true, hasBg: false }),
    false,
  );
  assert.equal(streamerMaskTimerDelay(1000, 20_800), 450);
  assert.equal(streamerMaskTimerDelay(1000, 21_000), 250);
});
