import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import {
  MAX_QUALITY_ENTRIES,
  QUALITY_FILE_VERSION,
  QUALITY_PERSIST_MAX_RETRIES,
  QualityStore,
} from '../quality';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { G, minimalGameHeader, P } from './fixtures/powerLog';
import { cardsDb } from './fixtures/cards';

/** 手工构造只有一张 dbf=1001 单卡的卡组码（varint 编码） */
function tinyDeckCode(): string {
  // [0x00, version=1, format=1, heroes=1, hero=7, x1=1, dbf1001(0xE9,0x07), x2=0, xn=0]
  return Buffer.from([0x00, 0x01, 0x01, 0x01, 0x07, 0x01, 0xe9, 0x07, 0x00, 0x00]).toString(
    'base64',
  );
}

/** 两张单卡（dbf=1001、1002）的卡组码：与 tinyDeckCode 相差一张卡 = 不同 deckKey */
function twoCardDeckCode(): string {
  // [0x00, version=1, format=1, heroes=1, hero=7, x1=2, dbf1001, dbf1002(0xEA,0x07), x2=0, xn=0]
  return Buffer.from([
    0x00, 0x01, 0x01, 0x01, 0x07, 0x02, 0xe9, 0x07, 0xea, 0x07, 0x00, 0x00,
  ]).toString('base64');
}

function makeDb(): CardsDb {
  return cardsDb([
    { id: 'CS2_029', dbfId: 1001, name: '火球术', cost: 4, type: 'SPELL' },
    { id: 'CS2_032', dbfId: 1002, name: '烈焰风暴', cost: 7, type: 'SPELL' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  ]);
}

function minimalHeaderWithNames(): string[] {
  return [
    ...minimalGameHeader(),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
  ];
}

/** 抽到金色火球术（dbf=1001 PREMIUM=1）的对局片段 */
function goldenFireballLines(): string[] {
  return [
    ...minimalHeaderWithNames(),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=PREMIUM value=1'),
    P('    tag=ZONE value=HAND'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
  ];
}

test('对局中从 PREMIUM 标签学习品质并持久化，重启后仍生效', () => {
  const db = makeDb();
  const file = path.join(os.tmpdir(), `hm-quality-${Date.now()}.json`);
  const code = tinyDeckCode();

  // 第一局：抽到金色火球术
  const t1 = new Tracker(db, () => defaultSettings('zh-CN'), new QualityStore(file));
  assert.equal(t1.importDeck(code), null);
  t1.feedPower(goldenFireballLines(), false);
  const deck1 = t1.deckVM();
  assert.ok(deck1);
  assert.equal(deck1!.cards[0].cardId, 'CS2_029');
  assert.equal(deck1!.cards[0].premium, 1);
  t1.dispose();

  // 模拟重启：同一个档案文件，新 Tracker，同一套卡组 → 静态展示也带品质
  const t2 = new Tracker(db, () => defaultSettings('zh-CN'), new QualityStore(file));
  assert.equal(t2.importDeck(code), null);
  const deck2 = t2.deckVM();
  assert.ok(deck2);
  assert.equal(deck2!.cards[0].premium, 1);

  t2.dispose();
  fs.rmSync(file, { force: true });
});

test('改一张卡（新 deckKey）后品质不重学：全局档案投影到新卡组', () => {
  const db = makeDb();
  const file = path.join(os.tmpdir(), `hm-quality-cross-${Date.now()}.json`);

  // 旧卡组里学到金色火球术
  const t1 = new Tracker(db, () => defaultSettings('zh-CN'), new QualityStore(file));
  assert.equal(t1.importDeck(tinyDeckCode()), null);
  t1.feedPower(goldenFireballLines(), false);
  t1.dispose();

  // 换成多一张卡的新卡组（新 deckKey）：火球术品质直接生效，其余卡不受影响
  const t2 = new Tracker(db, () => defaultSettings('zh-CN'), new QualityStore(file));
  assert.equal(t2.importDeck(twoCardDeckCode()), null);
  const deck = t2.deckVM();
  assert.ok(deck);
  const fireball = deck!.cards.find((c) => c.cardId === 'CS2_029');
  assert.equal(fireball?.premium, 1);
  const flamestrike = deck!.cards.find((c) => c.cardId === 'CS2_032');
  assert.ok(flamestrike);
  assert.equal(flamestrike!.premium, undefined);

  t2.dispose();
  fs.rmSync(file, { force: true });
});

test('品质只升不降（金色不会被普通覆盖），且跨 deckKey 全局共享', () => {
  const store = new QualityStore();
  assert.equal(store.set('code:x', 1001, 3), true);
  assert.equal(store.set('code:x', 1001, 1), false);
  assert.equal(store.get('code:x')!['1001'], 3);
  // 全局档案：另一套卡组的视图立即可见，低品质也压不下去
  assert.equal(store.get('code:y')!['1001'], 3);
  assert.equal(store.set('code:y', 1001, 2), false);
  // 空 deckKey（无活跃卡组）不学习也无视图
  assert.equal(store.set('', 1001, 1), false);
  assert.equal(store.get(''), undefined);
});

test('QualityStore: 损坏档案（根为 null）回退空对象且可继续记录', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-'));
  const file = path.join(dir, 'quality.json');
  fs.writeFileSync(file, 'null', 'utf8');

  const store = new QualityStore(file);
  assert.equal(store.get('any'), undefined);
  assert.equal(store.set('deck:a', 1001, 1), true);
  store.flush();

  const again = new QualityStore(file);
  assert.equal(again.get('deck:a')!['1001'], 1);
});

test('QualityStore: 热路径变更先合并，flush 时一次落盘（v2 版本化格式）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-debounce-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'quality.json');
  const store = new QualityStore(file, { persistDebounceMs: 60_000 });
  store.set('deck:a', 1, 1);
  store.set('deck:a', 2, 2);
  assert.equal(fs.existsSync(file), false);
  store.flush();
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), {
    version: QUALITY_FILE_VERSION,
    global: { '1': 1, '2': 2 },
  });
});

test('QualityStore: 旧 per-deck 格式迁移为全局档案，同卡冲突取最高品质', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-migrate-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'quality.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      'code:deckA': { '1001': 1, '2044': 2 },
      'id:42': { '1001': 3 },
      'code:bad-value': 'not-an-object',
      'code:junk-entries': { 'not-a-dbf': 3, '999': 99 },
    }),
    'utf8',
  );

  const store = new QualityStore(file);
  // 任意（含从未见过的）deckKey 都拿到合并视图：这正是"改一张卡不再重学"的语义
  const view = store.get('code:brand-new-deck');
  assert.ok(view);
  assert.equal(view!['1001'], 3, '同 dbf 冲突宁可保守取最高');
  assert.equal(view!['2044'], 2);
  assert.equal(view!['not-a-dbf'], undefined, '非法 dbf 键在迁移时丢弃');
  assert.equal(view!['999'], undefined, '越界 premium 在迁移时丢弃');

  // 迁移即标脏：flush 后磁盘为 v2 版本化格式，重启走 v2 读取路径
  store.flush();
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), {
    version: QUALITY_FILE_VERSION,
    global: { '1001': 3, '2044': 2 },
  });
  const again = new QualityStore(file);
  assert.equal(again.get('id:whatever')!['2044'], 2);
});

test('QualityStore: 未知更高版本从空档案开始，且学习后也不覆盖原文件', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-future-'));
  const file = path.join(dir, 'quality.json');
  const futureJson = JSON.stringify({ version: 99, global: { '1001': 3 }, extra: true });
  fs.writeFileSync(file, futureJson, 'utf8');

  const store = new QualityStore(file, { persistDebounceMs: 0 });
  assert.equal(store.get('code:any'), undefined);
  assert.equal(store.flush(), true, '未标脏：flush 成功且不得覆盖未来格式');
  assert.equal(fs.readFileSync(file, 'utf8'), futureJson);
  // 学到品质会标脏，但 futureVersion 生命周期内禁止写盘
  assert.equal(store.set('code:any', 2044, 2), true);
  assert.equal(store.get('code:any')!['2044'], 2);
  assert.equal(store.flush(), false, '有脏数据却 persistBlocked 时备份必须中止');
  store.dispose();
  assert.equal(fs.readFileSync(file, 'utf8'), futureJson);
});

test('QualityStore: 写失败保留 dirty 并有限退避重试，最终 warn 一次', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-writefail-'));
  const file = path.join(dir, 'quality.json');
  const store = new QualityStore(file, { persistDebounceMs: 0 });
  const mutableFs = fsDefault as unknown as { writeFileSync: typeof fs.writeFileSync };
  const originalWrite = mutableFs.writeFileSync;
  let writeAttempts = 0;
  mutableFs.writeFileSync = ((target: fs.PathLike, ...args: unknown[]) => {
    if (String(target).startsWith(dir)) {
      writeAttempts += 1;
      const err = new Error('EACCES') as NodeJS.ErrnoException;
      err.code = 'EACCES';
      throw err;
    }
    return (originalWrite as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.writeFileSync;
  const warns: unknown[][] = [];
  const originalWarn = console.warn;
  console.warn = (...args: unknown[]) => {
    warns.push(args);
  };
  try {
    assert.equal(QUALITY_PERSIST_MAX_RETRIES, 3);
    assert.equal(store.set('deck:a', 1, 1), true);
    assert.equal(store.get('deck:a')!['1'], 1);
    assert.equal(fs.existsSync(file), false);
    assert.equal(writeAttempts, QUALITY_PERSIST_MAX_RETRIES);
    assert.equal(warns.length, 1);
    assert.match(String(warns[0][0]), /\[quality\] persist failed/);
    assert.equal(store.flush(), false, '写失败且仍脏时 flush 必须失败');
    store.dispose();
    assert.equal(warns.length, 1, '最终失败只 warn 一次');
    assert.equal(fs.existsSync(file), false);
  } finally {
    console.warn = originalWarn;
    mutableFs.writeFileSync = originalWrite;
  }
});

test('QualityStore: 超过 MAX_QUALITY_ENTRIES 全局条目时淘汰最旧 dbfId', () => {
  const store = new QualityStore();
  for (let i = 1; i <= MAX_QUALITY_ENTRIES + 1; i++) {
    assert.equal(store.set('deck:x', i, 1), true);
  }
  const view = store.get('deck:x')!;
  assert.equal(view['1'], undefined, '最旧条目被滚动淘汰');
  assert.equal(view['2'], 1);
  assert.equal(view[String(MAX_QUALITY_ENTRIES + 1)], 1);
});

test('QualityStore: 瞬时读失败后仍可内存学习，但 flush/dispose 不覆盖原档案', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-loadfail-'));
  const file = path.join(dir, 'quality.json');
  const original = JSON.stringify({ version: QUALITY_FILE_VERSION, global: { '1001': 3 } });
  fs.writeFileSync(file, original, 'utf8');
  const mutableFs = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const originalRead = mutableFs.readFileSync;
  mutableFs.readFileSync = ((target: fs.PathLike, ...args: unknown[]) => {
    if (String(target) === file) {
      const err = new Error('busy') as NodeJS.ErrnoException;
      err.code = 'EBUSY';
      throw err;
    }
    return (originalRead as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  let store: QualityStore;
  try {
    store = new QualityStore(file, { persistDebounceMs: 0 });
  } finally {
    mutableFs.readFileSync = originalRead;
  }
  assert.equal(store.get('deck:a'), undefined);
  assert.equal(store.set('deck:a', 2044, 2), true);
  assert.equal(store.get('deck:a')!['2044'], 2);
  store.flush();
  store.dispose();
  assert.equal(fs.readFileSync(file, 'utf8'), original);
});

test('P2-17：global 字段损坏（null）算损坏——先备份再允许覆盖，并向状态页透出', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-global-null-'));
  const file = path.join(dir, 'quality.json');
  fs.writeFileSync(file, JSON.stringify({ version: QUALITY_FILE_VERSION, global: null }), 'utf8');

  const store = new QualityStore(file, { persistDebounceMs: 0 });
  assert.ok(
    store.issues().some((issue) => issue.kind === 'corrupt'),
    'global 损坏必须进 issues()',
  );
  assert.ok(
    fs.readdirSync(dir).some((name) => name.includes('.corrupt-')),
    '覆盖前必须留下 .corrupt- 备份',
  );
  store.set('deck:a', 1001, 1);
  store.flush();
  const after = JSON.parse(fs.readFileSync(file, 'utf8')) as { global: Record<string, number> };
  assert.equal(after.global['1001'], 1);
});

test('P2-17：global 损坏且备份失败时绝不用空档案覆盖用户积累', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-global-nobak-'));
  const file = path.join(dir, 'quality.json');
  const body = JSON.stringify({ version: QUALITY_FILE_VERSION, global: null });
  fs.writeFileSync(file, body, 'utf8');
  const mutableFs = fsDefault as unknown as { copyFileSync: typeof fs.copyFileSync };
  const originalCopy = mutableFs.copyFileSync;
  mutableFs.copyFileSync = (() => {
    throw new Error('backup denied');
  }) as typeof fs.copyFileSync;
  let store: QualityStore;
  try {
    store = new QualityStore(file, { persistDebounceMs: 0 });
  } finally {
    mutableFs.copyFileSync = originalCopy;
  }
  store.set('deck:a', 1001, 1);
  store.flush();
  assert.equal(fs.readFileSync(file, 'utf8'), body, '备份失败即拒写，原档原样保留');
  assert.ok(store.issues().some((issue) => issue.kind === 'corrupt'));
});

test('P2-17：global 里的非法条目被丢弃属元素级损坏——备份 + dropped/total 透出', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-global-drop-'));
  const file = path.join(dir, 'quality.json');
  fs.writeFileSync(
    file,
    JSON.stringify({ version: QUALITY_FILE_VERSION, global: { 111: 3, 222: 'x', 333: 2 } }),
    'utf8',
  );
  const store = new QualityStore(file, { persistDebounceMs: 0 });
  const corrupt = store.issues().find((issue) => issue.kind === 'corrupt');
  assert.ok(corrupt, '丢条目必须透出');
  assert.equal(corrupt.dropped, 1);
  assert.equal(corrupt.total, 3);
  assert.ok(fs.readdirSync(dir).some((name) => name.includes('.corrupt-')));
});
