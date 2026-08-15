import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { loadReplayCardsDb } from '../tools/replayCards';

test('loadReplayCardsDb: 标准 v6 缓存优先', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-replay-v6-'));
  const v6 = [
    { id: 'V6_CARD', dbfId: 1, name: 'V6卡', cost: 2, attack: 3 },
  ];
  const legacy = [
    { id: 'OLD_CARD', dbfId: 2, name: '旧卡', cost: 1 },
  ];
  fs.writeFileSync(path.join(dir, 'cards-zhCN-v6.json'), JSON.stringify(v6));
  fs.writeFileSync(path.join(dir, 'cards-zhCN.json'), JSON.stringify(legacy));

  const db = new CardsDb(dir);
  const mode = await loadReplayCardsDb(db, dir, 'zhCN');
  assert.equal(mode, 'v5');
  assert.equal(db.count, 1);
  assert.equal(db.nameOf('V6_CARD'), 'V6卡');
  assert.equal(db.get('V6_CARD')?.attack, 3);
});

test('loadReplayCardsDb: 无当前缓存时回退任意 cards-*.json（loadFromArray）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-replay-legacy-'));
  // 模拟仓库 .cache/cards-zhCN.json 旧文件名
  fs.writeFileSync(
    path.join(dir, 'cards-zhCN.json'),
    JSON.stringify([{ id: 'LEGACY_X', dbfId: 9, name: '遗留假卡', cost: 3 }]),
  );

  const db = new CardsDb(dir);
  assert.equal(db.hasCache('zhCN'), false);
  const mode = await loadReplayCardsDb(db, dir, 'zhCN');
  assert.equal(mode, 'legacy');
  assert.equal(db.count, 1);
  assert.equal(db.nameOf('LEGACY_X'), '遗留假卡');
});

test('loadReplayCardsDb: 空目录或未指定目录返回 none', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-replay-empty-'));
  const db = new CardsDb(dir);
  assert.equal(await loadReplayCardsDb(db, undefined, 'zhCN'), 'none');
  assert.equal(await loadReplayCardsDb(db, dir, 'zhCN'), 'none');
  assert.equal(db.count, 0);
});
