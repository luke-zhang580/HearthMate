import test from 'node:test';
import assert from 'node:assert/strict';
import { matchesToCsv } from '../stats';
import type { MatchRecord } from '../types';

test('matchesToCsv: 空数组只有表头且以 BOM 开头', () => {
  const csv = matchesToCsv([]);
  assert.ok(csv.startsWith('\ufeff'));
  const body = csv.slice(1);
  assert.equal(
    body.trim(),
    'time,gameType,formatType,myClass,oppClass,oppName,result,turns,durationSec,deckName,deckCode',
  );
});

test('matchesToCsv: 逗号/引号/中文正确转义', () => {
  const rec: MatchRecord = {
    ts: Date.UTC(2024, 0, 15, 12, 0, 0),
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    myClass: 'MAGE',
    oppClass: 'WARRIOR',
    oppName: '对手,名"字"',
    result: 'WON',
    turns: 8,
    durationSec: 600,
    deckName: '中文卡组,测试',
    deckCode: 'AAEB"xx"',
  };
  const csv = matchesToCsv([rec]);
  assert.ok(csv.startsWith('\ufeff'));
  assert.ok(csv.includes('"对手,名""字"""'));
  assert.ok(csv.includes('"中文卡组,测试"'));
  assert.ok(csv.includes('"AAEB""xx"""'));
  assert.ok(csv.includes('2024-01-15T12:00:00.000Z'));
});
