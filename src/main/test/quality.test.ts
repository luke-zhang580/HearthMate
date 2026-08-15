import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { MAX_QUALITY_DECKS, QualityStore } from '../quality';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const P = (s: string) => `D 10:00:00.0000000 GameState.DebugPrintPower() - ${s}`;
const G = (s: string) => `D 10:00:00.0000000 GameState.DebugPrintGame() - ${s}`;

/** 手工构造只有一张 dbf=1001 单卡的卡组码（varint 编码） */
function tinyDeckCode(): string {
  // [0x00, version=1, format=1, heroes=1, hero=7, x1=1, dbf1001(0xE9,0x07), x2=0, xn=0]
  return Buffer.from([0x00, 0x01, 0x01, 0x01, 0x07, 0x01, 0xe9, 0x07, 0x00, 0x00]).toString('base64');
}

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'CS2_029', dbfId: 1001, name: '火球术', cost: 4, type: 'SPELL' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  ]);
  return db;
}

function gameHeader(): string[] {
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

test('对局中从 PREMIUM 标签学习品质并持久化，重启后仍生效', () => {
  const db = makeDb();
  const file = path.join(os.tmpdir(), `hm-quality-${Date.now()}.json`);
  const code = tinyDeckCode();

  // 第一局：抽到金色火球术
  const t1 = new Tracker(db, () => defaultSettings('zh-CN'), new QualityStore(file));
  assert.equal(t1.importDeck(code), null);
  t1.feedPower(
    [
      ...gameHeader(),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
      ),
      P('    tag=PREMIUM value=1'),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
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

test('品质只升不降（金色不会被普通覆盖）', () => {
  const store = new QualityStore();
  assert.equal(store.set('code:x', 1001, 3), true);
  assert.equal(store.set('code:x', 1001, 1), false);
  assert.equal(store.get('code:x')!['1001'], 3);
  assert.equal(store.set('', 1001, 1), false);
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

test('QualityStore: 热路径变更先合并，flush 时一次落盘', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-quality-debounce-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'quality.json');
  const store = new QualityStore(file, { persistDebounceMs: 60_000 });
  store.set('deck:a', 1, 1);
  store.set('deck:a', 2, 2);
  assert.equal(fs.existsSync(file), false);
  store.flush();
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), {
    'deck:a': { '1': 1, '2': 2 },
  });
});

test('QualityStore: 超过 MAX_QUALITY_DECKS 时淘汰最旧 deckKey', () => {
  const store = new QualityStore();
  for (let i = 0; i < MAX_QUALITY_DECKS + 1; i++) {
    assert.equal(store.set(`deck:${i}`, 1, 1), true);
  }
  assert.equal(store.get('deck:0'), undefined);
  assert.ok(store.get(`deck:${MAX_QUALITY_DECKS}`));
});
