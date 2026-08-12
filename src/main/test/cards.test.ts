import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'AAA_001', dbfId: 1, name: '母卡', cost: 3 },
    { id: 'AAA_001t', dbfId: 2, name: '前缀衍生物', cost: 1, type: 'MINION' },
    { id: 'BBB_002', dbfId: 3, name: '官方衍生物', cost: 2, type: 'MINION' },
    { id: 'CCC_003', dbfId: 4, name: '某魔法效果', cost: 0, type: 'ENCHANTMENT' },
  ]);
  return db;
}

test('relatedOf: 官方 childIds + token 前缀合并，排除魔法效果', () => {
  const db = makeDb();
  const f = path.join(os.tmpdir(), `hm-rel-${Date.now()}.json`);
  fs.writeFileSync(f, JSON.stringify({ children: { '1': [3, 4] }, parents: { '2': 1, '3': 1 } }));
  db.loadRelated([f]);

  const rel = db.relatedOf('AAA_001').map((c) => c.id);
  // 官方 childIds 给出 BBB_002（CCC_003 是 ENCHANTMENT 被排除），前缀规则给出 AAA_001t
  assert.deepEqual([...rel].sort(), ['AAA_001t', 'BBB_002']);

  // 衍生物反查母卡，且母卡排在最前
  const relToken = db.relatedOf('BBB_002').map((c) => c.id);
  assert.equal(relToken[0], 'AAA_001');
  fs.rmSync(f, { force: true });
});

test('relatedOf: 无关系数据时仅前缀规则兜底', () => {
  const db = makeDb();
  const rel = db.relatedOf('AAA_001').map((c) => c.id);
  assert.deepEqual(rel, ['AAA_001t']);
});
