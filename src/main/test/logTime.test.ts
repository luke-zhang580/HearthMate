/**
 * L7：统一时间锚模块。四份 RE_LOG_LINE 合一、Power 路径与 Arena 一样能跨多日前向推进。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import {
  anchoredLogTimeMs,
  LogDayCursor,
  lineTimeOfDayMs,
  logTimeOfDayMs,
  logTimeTicks,
  RE_LOG_LINE,
  sessionDayStartMs,
} from '../hs/logTime';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import type { MatchRecord } from '../types';

const CARDS = [
  { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
];

test('L7 RE_LOG_LINE：四个日志文件共用一份行前缀正则，级别与时间段都能剥出', () => {
  for (const level of ['D', 'I', 'W', 'E']) {
    const m = RE_LOG_LINE.exec(
      `${level} 21:04:05.1234567 GameState.DebugPrintPower() - CREATE_GAME`,
    );
    assert.ok(m, `级别 ${level} 必须被识别`);
    assert.equal(m[1], '21:04:05.1234567');
    assert.equal(m[2], 'GameState.DebugPrintPower() - CREATE_GAME');
  }
  assert.equal(RE_LOG_LINE.exec('没有级别前缀的行'), null);
});

test('L7 logTimeOfDayMs / logTimeTicks：时分秒与 100ns ticks 同源解析', () => {
  assert.equal(logTimeOfDayMs('01:02:03.5000000'), ((1 * 60 + 2) * 60 + 3) * 1000 + 500);
  assert.equal(logTimeOfDayMs('1:02:03'), ((1 * 60 + 2) * 60 + 3) * 1000);
  assert.equal(logTimeOfDayMs('坏时间'), null);
  assert.equal(logTimeOfDayMs(undefined), null);
  assert.equal(logTimeTicks('D 00:00:01.0000000 x'), 10_000_000);
  assert.equal(logTimeTicks('D 00:00:01.5 x'), 15_000_000, '小数秒位数不足按右补零');
  assert.equal(logTimeTicks('没有时间'), null);
  assert.equal(lineTimeOfDayMs('D 00:00:02.0000000 x'), 2000);
});

test('L7 sessionDayStartMs / anchoredLogTimeMs：目录名取日期，锚点过午夜回卷一天', () => {
  const day = sessionDayStartMs('Hearthstone_2026_09_17_20_00_00');
  assert.equal(day, new Date(2026, 8, 17).getTime());
  assert.equal(sessionDayStartMs('Hearthstone_no_date'), 0);
  // 锚点是 09-18 00:30，日志行 23:50 属于前一天
  const anchor = new Date(2026, 8, 18, 0, 30).getTime();
  const folded = anchoredLogTimeMs(logTimeOfDayMs('23:50:00')!, anchor);
  assert.equal(folded, new Date(2026, 8, 17, 23, 50).getTime());
  assert.equal(anchoredLogTimeMs(0, 0), null, '无锚点不猜日期');
});

test('L7 LogDayCursor：时刻回退超阈值即跨日前进，可累计多日且不越过上界', () => {
  const cursor = new LogDayCursor();
  const day1 = new Date(2026, 8, 15).getTime();
  const limit = new Date(2026, 8, 17, 23, 59).getTime();
  cursor.reset(day1);
  assert.equal(cursor.active, true);
  const t1 = cursor.resolve(logTimeOfDayMs('20:00:00')!, limit);
  assert.equal(t1, new Date(2026, 8, 15, 20, 0).getTime());
  // 回退到 09:00：跨到第二天
  const t2 = cursor.resolve(logTimeOfDayMs('09:00:00')!, limit);
  assert.equal(t2, new Date(2026, 8, 16, 9, 0).getTime());
  // 再回退：跨到第三天（多日累计，不是只回卷一次）
  const t3 = cursor.resolve(logTimeOfDayMs('06:00:00')!, limit);
  assert.equal(t3, new Date(2026, 8, 17, 6, 0).getTime());
  // 小幅乱序（回退不足一小时）不算跨日，且单调水位不让事件回退
  const t4 = cursor.resolve(logTimeOfDayMs('05:30:00')!, limit);
  assert.equal(t4, t3, '乱序几十分钟只被水位钳住，不得推进一天');
  cursor.reset(0);
  assert.equal(cursor.active, false);
});

test('L7 LogDayCursor：推进会越过上界时拒绝推进（回退是乱序而非跨日）', () => {
  const cursor = new LogDayCursor();
  const day1 = new Date(2026, 8, 15).getTime();
  const limit = new Date(2026, 8, 15, 22, 0).getTime();
  cursor.reset(day1);
  cursor.resolve(logTimeOfDayMs('20:00:00')!, limit);
  const back = cursor.resolve(logTimeOfDayMs('06:00:00')!, limit);
  assert.equal(
    back,
    new Date(2026, 8, 15, 20, 0).getTime(),
    '推进后会落到上界之后：拒绝推进，只被水位钳住',
  );
});

/* ---------------- 跨多日会话追赶的战绩日期 ---------------- */

const P = (time: string, s: string): string => `D ${time} GameState.DebugPrintPower() - ${s}`;
const G = (time: string, s: string): string => `D ${time} GameState.DebugPrintGame() - ${s}`;

function game(time: string, winner: 1 | 2): string[] {
  return [
    P(time, 'CREATE_GAME'),
    P(time, '    GameEntity EntityID=1'),
    P(time, '        tag=CARDTYPE value=GAME'),
    P(time, '    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P(time, '        tag=CONTROLLER value=1'),
    P(time, '        tag=CARDTYPE value=PLAYER'),
    P(time, '    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P(time, '        tag=CONTROLLER value=2'),
    P(time, '        tag=CARDTYPE value=PLAYER'),
    G(time, 'GameType=GT_RANKED'),
    G(time, 'PlayerID=1, PlayerName=Me#123'),
    G(time, 'PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P(time, 'TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    P(time, `TAG_CHANGE Entity=${winner === 1 ? 3 : 2} tag=PLAYSTATE value=LOST`),
    P(time, `TAG_CHANGE Entity=${winner === 1 ? 2 : 3} tag=PLAYSTATE value=WON`),
    P(time, 'TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

test('L7：跨多日会话追赶，第二天的对局不再挤到同一天', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const records: MatchRecord[] = [];
  tracker.onMatch = (m) => records.push(m);
  // 会话 2026-09-17 20:00 开始，一路打到第二天早上
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_17_20_00_00');
  tracker.feedPower([...game('20:10:00.0000000', 1)], true, false);
  tracker.feedPower([...game('01:30:00.0000000', 2)], true, false);
  tracker.feedPower([...game('09:15:00.0000000', 1)], true, true);

  assert.equal(records.length, 3);
  const days = records.map((r) => new Date(r.ts).getDate());
  assert.deepEqual(days, [17, 18, 18], '午夜后的两局属于 09-18，而不是全挤到某一天');
  assert.equal(
    records[0].ts < records[1].ts && records[1].ts < records[2].ts,
    true,
    '对局时刻必须严格递增',
  );
});
