import test from 'node:test';
import assert from 'node:assert/strict';
import {
  decodeDeckstring,
  encodeDeckstring,
  extractDeckstring,
  clipboardDeckIfChanged,
  clipboardDeckShouldNotify,
  preferredDeckstring,
  deckListFingerprint,
  matchesShareDeckList,
  BASIC_HERO_CARD_ID,
  heroDbfForClass,
  playedToDeckCards,
} from '../deckstring';

const SAMPLE = 'AAEBAZ8FAvYC7Z8EDqECtAKcnwTrnwTJoATWoASe1AS6xwW8jwa0nga1ngalswbt5gaa/AcAAA==';

test('decode real constructed deckstring', () => {
  const def = decodeDeckstring(SAMPLE);
  assert.equal(def.heroes.length, 1);
  assert.ok(def.format >= 1 && def.format <= 4);
  const total = def.cards.reduce((s, [, c]) => s + c, 0);
  assert.equal(total, 30);
  for (const [dbf, count] of def.cards) {
    assert.ok(dbf > 0);
    assert.ok(count >= 1 && count <= 2);
  }
});

test('encodeDeckstring 与 decode 对偶且稳定', () => {
  const def = decodeDeckstring(SAMPLE);
  const again = encodeDeckstring(def);
  const round = decodeDeckstring(again);
  assert.deepEqual(round.heroes, def.heroes);
  assert.equal(round.format, def.format);
  const sum = (cards: [number, number][]) => [...cards].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  assert.deepEqual(sum(round.cards), sum(def.cards));
  assert.equal(encodeDeckstring(round), again);
});

test('reject garbage input', () => {
  assert.throws(() => decodeDeckstring('hello world!!'));
});

test('deckListFingerprint：同牌表不同码文本仍相等；垃圾码 undefined', () => {
  const def = decodeDeckstring(SAMPLE);
  const again = encodeDeckstring(def);
  assert.equal(deckListFingerprint(SAMPLE), deckListFingerprint(again));
  assert.equal(matchesShareDeckList(SAMPLE, again), true);
  assert.equal(deckListFingerprint('nope'), undefined);
  assert.equal(matchesShareDeckList(SAMPLE, 'nope'), false);
});

test('extract deckstring from share text', () => {
  const text = [
    '### 学徒圣骑士',
    '# 职业: 圣骑士',
    '# 模式: 标准',
    '#',
    SAMPLE,
    '#',
    '# 想使用这套牌吗？',
  ].join('\n');
  assert.equal(extractDeckstring(text), SAMPLE);
  assert.equal(extractDeckstring('no deck here'), null);
});

/** varint 编码（LE 7-bit，测试构造畸形输入用） */
function varint(n: number): number[] {
  const out: number[] = [];
  let v = n >>> 0;
  for (;;) {
    const b = v & 0x7f;
    v >>>= 7;
    if (v) out.push(b | 0x80);
    else {
      out.push(b);
      break;
    }
  }
  return out;
}

function b64(bytes: number[]): string {
  return Buffer.from(bytes).toString('base64');
}

test('reject: 解码后字节数超上限', () => {
  // 9000 字节全零的 base64：首字节 0x00 合法，但超过 8192 字节上限应直接拒绝
  assert.throws(() => decodeDeckstring(Buffer.alloc(9000).toString('base64')), /too long/);
});

test('reject: 英雄数超上限（边界 4 可解析）', () => {
  // [header, version, format, heroCount, heroes..., x1=0, x2=0, xn=0]
  const five = b64([0x00, 1, 1, 5, 1, 1, 1, 1, 1, 0, 0, 0]);
  assert.throws(() => decodeDeckstring(five));
  const four = b64([0x00, 1, 1, 4, 1, 1, 1, 1, 0, 0, 0]);
  assert.equal(decodeDeckstring(four).heroes.length, 4);
});

test('reject: 畸形列表计数立即抛错而非空转', () => {
  // x1 声称 100 万条并跟 2000 字节填充：应在读到计数时抛错，不构建超大数组
  const bytes = [0x00, 1, 1, 1, 7, ...varint(1_000_000), ...new Array(2000).fill(1)];
  assert.throws(() => decodeDeckstring(b64(bytes)));
});

test('reject: 总张数超 60（边界 60 可解析）', () => {
  const deck61 = [0x00, 1, 1, 1, 7, ...varint(61), ...new Array(61).fill(1), 0, 0];
  assert.throws(() => decodeDeckstring(b64(deck61)), /too many cards/);
  const deck60 = [0x00, 1, 1, 1, 7, ...varint(60), ...new Array(60).fill(1), 0, 0];
  const def = decodeDeckstring(b64(deck60));
  assert.equal(
    def.cards.reduce((s, [, c]) => s + c, 0),
    60,
  );
});

test('reject: 单卡 count 巨大导致总张数越界', () => {
  // xn 列表 1 条：dbf=9、count=10 亿
  const bytes = [0x00, 1, 1, 1, 7, 0, 0, 1, ...varint(9), ...varint(1_000_000_000)];
  assert.throws(() => decodeDeckstring(b64(bytes)), /too many cards/);
});

test('reject: 备牌区超限不得返回只有主卡组的部分结果', () => {
  // 主卡组 1 张 dbf=1001，备牌区标志=1 后 s1 声称 100 万条
  const bytes = [
    0x00,
    1,
    1,
    1,
    7,
    1,
    ...varint(1001),
    0,
    0,
    1,
    ...varint(1_000_000),
    ...new Array(1000).fill(1),
  ];
  assert.throws(() => decodeDeckstring(b64(bytes)), /list too long/);
});

test('reject: 未知 deckstring 版本', () => {
  assert.throws(() => decodeDeckstring(b64([0x00, 2, 1, 1, 7, 0, 0, 0])), /unsupported version 2/);
});

test('reject: varint 超过 uint32 或使用非法过长编码', () => {
  // version varint 第 5 字节 payload=16，数值超过 0xffffffff。
  assert.throws(
    () => decodeDeckstring(b64([0x00, 0x80, 0x80, 0x80, 0x80, 0x10, 1, 1, 7, 0, 0, 0])),
    /varint overflow/,
  );
  assert.throws(
    () => decodeDeckstring(b64([0x00, 0x81, 0x00, 1, 1, 7, 0, 0, 0])),
    /non-canonical varint/,
  );
});

test('reject: 截断主列表或部分 sideboard', () => {
  assert.throws(() => decodeDeckstring(b64([0x00, 1, 1, 1, 7, 1])), /unexpected end/);
  // marker=1, s1=1，只提供 card，缺 owner。
  assert.throws(
    () => decodeDeckstring(b64([0x00, 1, 1, 1, 7, 1, 9, 0, 0, 1, 1, 10])),
    /unexpected end/,
  );
});

test('reject: 未知尾段或显式结束标志后的额外字节', () => {
  assert.throws(
    () => decodeDeckstring(b64([0x00, 1, 1, 1, 7, 0, 0, 0, 2])),
    /unsupported trailing section/,
  );
  assert.throws(() => decodeDeckstring(b64([0x00, 1, 1, 1, 7, 0, 0, 0, 0, 99])), /trailing data/);
});

test('输入长度在 Buffer.from / split 前受限', () => {
  assert.throws(() => decodeDeckstring('A'.repeat(20_000)), /too long/);
  assert.equal(extractDeckstring(`${'x'.repeat(300_000)}\n${SAMPLE}`), null);
});

test('clipboardDeckIfChanged：文本未变不解码；抽出码与当前卡组相同不通知', () => {
  assert.deepEqual(clipboardDeckIfChanged('same', 'same', SAMPLE), { lastText: 'same' });
  assert.deepEqual(clipboardDeckIfChanged('not a deck', 'prev', SAMPLE), {
    lastText: 'not a deck',
  });
  const share = `### deck\n${SAMPLE}`;
  assert.deepEqual(clipboardDeckIfChanged(share, 'prev', SAMPLE), { lastText: share });
  assert.deepEqual(clipboardDeckIfChanged(SAMPLE, '', SAMPLE), { lastText: SAMPLE });
  assert.equal(clipboardDeckShouldNotify('AAE'), true);
  assert.equal(clipboardDeckShouldNotify(undefined), false);
});

test('clipboardDeckIfChanged：新卡组码才通知，当前码也可从分享文本抽出', () => {
  const shareCurrent = `# Paladin\n${SAMPLE}`;
  assert.deepEqual(clipboardDeckIfChanged(SAMPLE, 'old', undefined), {
    lastText: SAMPLE,
    notify: SAMPLE,
  });
  assert.deepEqual(clipboardDeckIfChanged(SAMPLE, 'old', shareCurrent), { lastText: SAMPLE });
});

test('count=3 备牌 encode→decode 往返按 (count, card, owner)', () => {
  const def = {
    format: 2,
    heroes: [7],
    cards: [[1001, 1] as [number, number]],
    sideboards: [{ card: 2002, owner: 3003, count: 3 }],
  };
  const encoded = encodeDeckstring(def);
  const round = decodeDeckstring(encoded);
  assert.deepEqual(round.sideboards, [{ card: 2002, owner: 3003, count: 3 }]);
  assert.equal(encodeDeckstring(round), encoded);

  // 权威序 (count, card, owner)：手写 varint 流应能解出同一备牌。
  const bytes = [
    0x00,
    1,
    2,
    1,
    7,
    1,
    ...varint(1001),
    0,
    0,
    1,
    0,
    0,
    1,
    ...varint(3),
    ...varint(2002),
    ...varint(3003),
  ];
  const fromBlizzard = decodeDeckstring(b64(bytes));
  assert.deepEqual(fromBlizzard.sideboards, [{ card: 2002, owner: 3003, count: 3 }]);
});

test('preferredDeckstring：抽出码优先，否则 trim', () => {
  assert.equal(preferredDeckstring(`### deck\n${SAMPLE}`), SAMPLE);
  assert.equal(preferredDeckstring('  not-a-code  '), 'not-a-code');
  assert.equal(preferredDeckstring('   '), '');
});

test('heroDbfForClass / playedToDeckCards', () => {
  assert.equal(BASIC_HERO_CARD_ID.MAGE, 'HERO_08');
  assert.equal(
    heroDbfForClass('MAGE', (id) => (id === 'HERO_08' ? { dbfId: 637 } : undefined)),
    637,
  );
  assert.equal(
    heroDbfForClass('PRIEST', () => undefined),
    undefined,
  );
  assert.deepEqual(
    playedToDeckCards(
      [
        { cardId: 'A', count: 5 },
        { cardId: 'B', count: 1 },
        { cardId: 'missing', count: 1 },
      ],
      (id) => (id === 'A' ? { dbfId: 10 } : id === 'B' ? { dbfId: 11 } : undefined),
    ),
    [
      [10, 2],
      [11, 1],
    ],
  );
});

test('writeVarint: 超出 32 位 / 非整数一律抛错，不再静默截断（D-11）', () => {
  const base = decodeDeckstring(SAMPLE);
  const bad = (dbfId: number) => ({ ...base, cards: [[dbfId, 1]] as [number, number][] });
  // 4294967301 >>> 0 === 5：此前会产出「等价于 5 号卡」的合法卡组码
  assert.throws(() => encodeDeckstring(bad(4_294_967_301)), /varint out of range/);
  assert.throws(() => encodeDeckstring(bad(2.5)), /varint out of range/);
  assert.throws(() => encodeDeckstring(bad(Number.NaN)), /varint out of range/);
  assert.throws(
    () => encodeDeckstring({ ...base, heroes: [4_294_967_301] }),
    /varint out of range/,
  );
  // 边界内仍可编码
  assert.ok(encodeDeckstring({ ...base, cards: [[0xffffffff, 1]] }).length > 0);
});

test('decodeDeckstring: 同 dbfId 跨列表出现时合并张数（D-12）', () => {
  const base = decodeDeckstring(SAMPLE);
  const dbf = base.cards[0][0];
  // 手工构造「同一张卡既在 x1 列表又在 x2 列表」的卡组码
  const crafted = encodeDeckstring({ ...base, cards: [[dbf, 1]] });
  const decoded = decodeDeckstring(crafted);
  assert.deepEqual(decoded.cards, [[dbf, 1]]);

  const twoLists = decodeDeckstring(
    encodeDeckstring({
      ...base,
      cards: [
        [dbf, 1],
        [dbf + 1, 2],
      ],
    }),
  );
  assert.equal(twoLists.cards.filter(([id]) => id === dbf).length, 1);

  // 同一副牌的两种编码必须算成同一套（deckListFingerprint）
  const a = encodeDeckstring({
    ...base,
    cards: [
      [dbf, 1],
      [dbf, 1],
    ],
  });
  const b = encodeDeckstring({ ...base, cards: [[dbf, 2]] });
  assert.equal(deckListFingerprint(a), deckListFingerprint(b));
  assert.equal(matchesShareDeckList(a, b), true);
});
