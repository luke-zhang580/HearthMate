import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  ARENA_RUN_MAX_DECK_CODES,
  ArenaStore,
  groupArenaMatchesByRun,
  sortArenaRunsChronologically,
} from '../arenaStore';
import { deckListFingerprint, encodeDeckstring } from '../deckstring';
import { feedDecksLogFile } from '../arenaRepair';

function tmpFile(prefix: string): string {
  return path.join(fs.mkdtempSync(path.join(os.tmpdir(), prefix)), 'arena.json');
}

/** 造两套真正能解码、牌表不同的卡组码 */
function deckCode(seed: number): string {
  return encodeDeckstring({
    format: 1,
    heroes: [7],
    cards: [
      [1000 + seed, 2],
      [2000 + seed, 1],
    ],
    sideboards: [],
  });
}

const CODE_A = deckCode(1);
const CODE_B = deckCode(2);
const HOUR = 3_600_000;
const T0 = Date.UTC(2026, 8, 1, 10);

test('D3：对局按开局码指纹钉到轮次，时间窗算错也能纠正', () => {
  // 两轮：第二轮是在应用没开着的时候开的，startTs 晚于它自己的对局
  const runs = sortArenaRunsChronologically([
    { id: 'r1', startTs: T0, picks: [], deckCodes: [CODE_A] },
    { id: 'r2', startTs: T0 + 10 * HOUR, picks: [], deckCodes: [CODE_B] },
  ]);
  const matches = [
    { ts: T0 + HOUR, deckCode: CODE_A, result: 'WON' },
    { ts: T0 + 2 * HOUR, deckCode: CODE_B, result: 'WON' },
    { ts: T0 + 3 * HOUR, deckCode: CODE_B, result: 'LOST' },
    { ts: T0 + 11 * HOUR, deckCode: CODE_B, result: 'WON' },
  ];

  const byWindow = groupArenaMatchesByRun(runs, matches);
  assert.equal(byWindow[0]!.length, 3, '纯时间窗：第二轮的两局被记进第一轮');
  assert.equal(byWindow[1]!.length, 1);

  const bound = groupArenaMatchesByRun(runs, matches, { fingerprintOf: deckListFingerprint });
  assert.deepEqual(
    bound[0]!.map((m) => m.ts),
    [T0 + HOUR],
  );
  assert.deepEqual(
    bound[1]!.map((m) => m.ts),
    [T0 + 2 * HOUR, T0 + 3 * HOUR, T0 + 11 * HOUR],
  );
});

test('D3：无开局码 / 指纹不认识的对局仍按时间窗兜底', () => {
  const runs = [
    { id: 'r1', startTs: T0, picks: [], deckCodes: [CODE_A] },
    { id: 'r2', startTs: T0 + 5 * HOUR, picks: [] },
  ];
  const matches = [
    { ts: T0 + HOUR, result: 'WON' },
    { ts: T0 + 6 * HOUR, result: 'LOST' },
    { ts: T0 + 7 * HOUR, deckCode: 'NOT_A_DECKSTRING', result: 'WON' },
  ];
  const bound = groupArenaMatchesByRun(runs, matches, { fingerprintOf: deckListFingerprint });
  assert.deepEqual(
    bound[0]!.map((m) => m.ts),
    [T0 + HOUR],
  );
  assert.deepEqual(
    bound[1]!.map((m) => m.ts),
    [T0 + 6 * HOUR, T0 + 7 * HOUR],
  );
});

test('D3：同一套牌打过多轮时，指纹多命中回落到最近一次开始的轮次', () => {
  const runs = [
    { id: 'r1', startTs: T0, picks: [], deckCodes: [CODE_A] },
    { id: 'r2', startTs: T0 + 5 * HOUR, picks: [], deckCodes: [CODE_A] },
  ];
  const bound = groupArenaMatchesByRun(
    runs,
    [
      { ts: T0 + HOUR, result: 'WON' as const, deckCode: CODE_A },
      { ts: T0 + 6 * HOUR, result: 'WON' as const, deckCode: CODE_A },
    ],
    { fingerprintOf: deckListFingerprint },
  );
  assert.deepEqual(
    bound[0]!.map((m) => m.ts),
    [T0 + HOUR],
  );
  assert.deepEqual(
    bound[1]!.map((m) => m.ts),
    [T0 + 6 * HOUR],
  );
});

test('D3：noteQueuedArenaDeckCode 落到 draft:<id> 轮次，未建轮时挂起后冲刷', () => {
  const file = tmpFile('hm-arena-code-');
  const store = new ArenaStore(file);
  // 轮次还没出现：先挂起
  assert.equal(store.noteQueuedArenaDeckCode('4242', CODE_A), false);
  const run = store.beginRun('draft:4242', T0);
  assert.deepEqual(run.deckCodes, [CODE_A], 'beginRun 后必须冲刷到对应轮');

  // 重抽换了开局码：两条都留着
  assert.equal(store.noteQueuedArenaDeckCode('4242', CODE_B), true);
  assert.deepEqual(store.list()[0]!.deckCodes, [CODE_A, CODE_B]);
  // 同一条码不重复追加
  assert.equal(store.noteQueuedArenaDeckCode('4242', CODE_B), false);
  assert.equal(store.list()[0]!.deckCodes?.length, 2);

  // 上限：超出丢最旧
  for (let i = 0; i < ARENA_RUN_MAX_DECK_CODES + 3; i++) {
    store.noteQueuedArenaDeckCode('4242', deckCode(100 + i));
  }
  assert.equal(store.list()[0]!.deckCodes?.length, ARENA_RUN_MAX_DECK_CODES);

  // 落盘后重开：deckCodes 必须被 sanitizeArenaRun 放行
  store.flush();
  const reopened = new ArenaStore(file);
  assert.equal(reopened.list()[0]!.deckCodes?.length, ARENA_RUN_MAX_DECK_CODES);
});

test('D3 一次性重绑：Decks.log 的竞技场排队块把历史轮补上开局码', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-rebind-'));
  const decksLog = path.join(dir, 'Decks.log');
  fs.writeFileSync(
    decksLog,
    [
      'D 10:00:00.0000000 Starting Arena Game With Deck: ',
      'D 10:00:00.0000000 ### Arena Deck',
      'D 10:00:00.0000000 # Deck ID: 4242',
      `D 10:00:00.0000000 ${CODE_A}`,
      'D 11:00:00.0000000 Finding Game With Deck: ',
      'D 11:00:00.0000000 ### Ladder Deck',
      'D 11:00:00.0000000 # Deck ID: 7',
      `D 11:00:00.0000000 ${CODE_B}`,
      '',
    ].join('\n'),
  );
  const store = new ArenaStore(tmpFile('hm-arena-rebind-store-'));
  store.beginRun('draft:4242', T0);
  assert.equal(feedDecksLogFile(store, decksLog), true);
  assert.deepEqual(store.list()[0]!.deckCodes, [CODE_A]);
  assert.equal(
    store.list().some((r) => r.deckCodes?.includes(CODE_B)),
    false,
    '构筑排队块不得混进竞技场轮次',
  );
});
