import test from 'node:test';
import assert from 'node:assert/strict';
import {
  BG_BOARD_EXPORT_VERSION,
  MAX_BG_BOARD_JSON_CHARS,
  parseBgBoardExport,
  parseBgBoardExportDetailed,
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

test('B-10：导出 v2 携带附魔 / 生命 / 异常 / 部落，v1 文本仍可读', () => {
  const bg: BgVM = {
    heroes: [
      { heroCardId: 'H1', name: 'Me', health: 30, armor: 5, isMine: true, techLevel: 3 },
      {
        heroCardId: 'H2',
        name: 'Opp',
        health: 20,
        armor: 0,
        isNextOpponent: true,
        techLevel: 4,
        lastBoard: [
          { cardId: 'O1', name: 'o', cost: 1, atk: 2, health: 2, enchantCardIds: ['E_OPP'] },
        ],
      },
    ],
    myCombatBoard: {
      turn: 5,
      cards: [
        { cardId: 'M1', name: 'm', cost: 1, atk: 3, health: 3, enchantCardIds: ['E_A', 'E_B'] },
      ],
    },
    anomaly: { cardId: 'BG27_Anomaly_802', name: 'x' },
    availableRaces: ['BEAST', 'MURLOC'],
  };
  const snap = snapshotBgBoardExport(bg)!;
  assert.equal(snap.v, BG_BOARD_EXPORT_VERSION);
  assert.equal(BG_BOARD_EXPORT_VERSION, 2);
  assert.deepEqual(snap.mine[0]?.enchantCardIds, ['E_A', 'E_B']);
  assert.deepEqual(snap.opp[0]?.enchantCardIds, ['E_OPP']);
  assert.equal(snap.myHealth, 35, '生命 + 护甲');
  assert.equal(snap.oppHealth, 20);
  assert.equal(snap.anomaly, 'BG27_Anomaly_802');
  assert.deepEqual(snap.availableRaces, ['BEAST', 'MURLOC']);
  const round = parseBgBoardExport(serializeBgBoardExport(snap))!;
  assert.deepEqual(round.mine[0]?.enchantCardIds, ['E_A', 'E_B'], '往返保留附魔');
  assert.equal(round.myHealth, 35);
  assert.equal(round.anomaly, 'BG27_Anomaly_802');
  assert.deepEqual(round.availableRaces, ['BEAST', 'MURLOC']);
  assert.deepEqual(exportMinionsToBoardCards(round.mine)[0]?.enchantCardIds, ['E_A', 'E_B']);
  // v1 文本：无新字段照常读取
  const v1 = parseBgBoardExport(
    JSON.stringify({ v: 1, mine: [{ cardId: 'A', atk: 1, health: 1 }], opp: [] }),
  )!;
  assert.equal(v1.mine[0]?.enchantCardIds, undefined);
  assert.equal(v1.myHealth, undefined);
  // 名单外异常 / 非法部落不入库
  const bad = parseBgBoardExport({
    mine: [{ cardId: 'A', atk: 1, health: 1 }],
    opp: [],
    anomaly: 'BG27_Anomaly_000',
    availableRaces: ['BEAST', 'ORC', 7],
  })!;
  assert.equal(bad.anomaly, undefined);
  assert.deepEqual(bad.availableRaces, ['BEAST']);
});

test('B-24：parseBgBoardExportDetailed 区分超长 / 非 JSON / 形状 / 空盘，超长不再先截断', () => {
  // 超长的是 JSON 内容本身（首尾空白会被 trim 掉，不算长度）
  const huge = JSON.stringify({
    pad: 'x'.repeat(MAX_BG_BOARD_JSON_CHARS),
    mine: [{ cardId: 'A', atk: 1, health: 1 }],
    opp: [],
  });
  assert.ok(huge.length > MAX_BG_BOARD_JSON_CHARS);
  assert.deepEqual(parseBgBoardExportDetailed(huge), { ok: false, reason: 'too-long' });
  assert.deepEqual(
    parseBgBoardExportDetailed(`  ${huge}  `),
    { ok: false, reason: 'too-long' },
    '首尾空白不计入长度，但内容仍超限',
  );
  assert.deepEqual(parseBgBoardExportDetailed(''), { ok: false, reason: 'empty' });
  assert.deepEqual(parseBgBoardExportDetailed('not json'), { ok: false, reason: 'not-json' });
  assert.deepEqual(parseBgBoardExportDetailed('{oops'), { ok: false, reason: 'not-json' });
  assert.deepEqual(parseBgBoardExportDetailed([]), { ok: false, reason: 'shape' });
  assert.deepEqual(parseBgBoardExportDetailed({ v: 2 }), { ok: false, reason: 'no-minions' });
  const ok = parseBgBoardExportDetailed({ mine: [{ cardId: 'A', atk: 1, health: 1 }], opp: [] });
  assert.equal(ok.ok, true);
  assert.equal(parseBgBoardExport(huge), null, '超长文本整体拒绝，不再先截断再假装解析失败');
  // 恰好等于上限的合法文本仍照常解析
  const tight = JSON.stringify({ mine: [{ cardId: 'A', atk: 1, health: 1 }], opp: [] });
  assert.ok(tight.length <= MAX_BG_BOARD_JSON_CHARS);
  assert.equal(parseBgBoardExportDetailed(tight).ok, true);
});
