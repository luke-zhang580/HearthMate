/**
 * 渲染层牌表指纹（src/shared/deckFingerprint.ts）与 Rust `deck_list_fingerprint` 对拍，
 * 以及悬浮层「当前卡组是库里哪一套」改用指纹后的行为（A3-07）。
 *
 * 金标来自 `fixtures/golden/deckstring/`（Rust bless 的产物）：
 *   · vectors.json 直接带 Rust 指纹 → 逐字符相等；
 *   · random-valid.json 带 Rust 解码结果 → 按同一公式拼出期望指纹；
 *   · invalid.json 是 Rust 拒绝的码 → 这边也必须解不出（否则两个坏码会被当成同一套）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  decodeDeckList,
  deckListFingerprint,
  extractDeckCode,
  sameDeckList,
} from '../shared/deckFingerprint.js';
import { deckIndexOf } from '../shared/overlay.js';

const ROOT = path.resolve(__dirname, '../..');
const golden = <T>(name: string): T =>
  JSON.parse(fs.readFileSync(path.join(ROOT, 'fixtures/golden/deckstring', name), 'utf8')) as T;

interface Decoded {
  format: number;
  heroes: number[];
  cards: [number, number][];
  sideboards: { card: number; owner: number; count: number }[];
}

/** Rust `deck_list_fingerprint` 的公式（heroes / cards 升序，备牌按 owner, card, count） */
function rustFormula(d: Decoded): string {
  return JSON.stringify([
    d.format,
    [...d.heroes].sort((a, b) => a - b),
    [...d.cards].sort((a, b) => a[0] - b[0] || a[1] - b[1]),
    [...d.sideboards]
      .sort((a, b) => a.owner - b.owner || a.card - b.card || a.count - b.count)
      .map((s) => ({ card: s.card, owner: s.owner, count: s.count })),
  ]);
}

/** 按任意条目顺序写码（用来造「同一牌表、不同文本」的两份码） */
function encode(
  format: number,
  heroes: number[],
  cards: [number, number][],
  sideboards: [card: number, owner: number, count: number][] | null,
): string {
  const bytes: number[] = [0];
  const v = (n: number): void => {
    let x = n;
    for (;;) {
      const chunk = x & 0x7f;
      x = Math.floor(x / 0x80);
      if (x) bytes.push(chunk | 0x80);
      else {
        bytes.push(chunk);
        return;
      }
    }
  };
  v(1);
  v(format);
  v(heroes.length);
  heroes.forEach(v);
  const by = (n: number): [number, number][] => cards.filter((c) => c[1] === n);
  const ones = by(1);
  const twos = by(2);
  const rest = cards.filter((c) => c[1] > 2);
  v(ones.length);
  ones.forEach((c) => v(c[0]));
  v(twos.length);
  twos.forEach((c) => v(c[0]));
  v(rest.length);
  rest.forEach((c) => {
    v(c[0]);
    v(c[1]);
  });
  if (sideboards) {
    v(1);
    const s1 = sideboards.filter((s) => s[2] === 1);
    const s2 = sideboards.filter((s) => s[2] === 2);
    v(s1.length);
    s1.forEach((s) => {
      v(s[0]);
      v(s[1]);
    });
    v(s2.length);
    s2.forEach((s) => {
      v(s[0]);
      v(s[1]);
    });
    v(0);
  }
  return Buffer.from(bytes).toString('base64');
}

test('vectors.json：与 Rust 产出的指纹逐字符相同', () => {
  const { vectors } = golden<{ vectors: { label: string; code: string; fingerprint: string }[] }>(
    'vectors.json',
  );
  assert.ok(vectors.length >= 5, `只有 ${vectors.length} 个向量，扫描不作数`);
  for (const vec of vectors) {
    assert.equal(deckListFingerprint(vec.code), vec.fingerprint, vec.label);
  }
});

test('random-valid.json：200 个随机码按 Rust 解码结果拼出的指纹全部一致', () => {
  const { cases } = golden<{ cases: { code: string; decoded: Decoded; index: number }[] }>(
    'random-valid.json',
  );
  assert.ok(cases.length >= 100, `只有 ${cases.length} 个用例，扫描不作数`);
  const withSideboards = cases.filter((c) => c.decoded.sideboards.length > 0).length;
  assert.ok(withSideboards > 0, '金标里没有备牌用例，覆盖面不够');
  for (const c of cases) {
    assert.equal(deckListFingerprint(c.code), rustFormula(c.decoded), `case ${c.index}`);
    assert.deepEqual(decodeDeckList(c.code)?.heroes, c.decoded.heroes, `case ${c.index} heroes`);
  }
});

test('invalid.json：Rust 拒绝的码这边也解不出（占位的超长码跳过）', () => {
  const cases = golden<{ code: string; label: string; codeSha: string | null }[]>('invalid.json');
  const real = cases.filter((c) => c.codeSha === null);
  assert.ok(real.length >= 10, `只有 ${real.length} 条可复现的坏码`);
  for (const c of real) assert.equal(deckListFingerprint(c.code), null, c.label);
  // 超长：不必真的造 12 000 字符的合法前缀，长度闸门先挡住
  assert.equal(decodeDeckList('A'.repeat(20_000)), null);
});

test('textVectors：分享文本抽码与 Rust extract_deckstring 一致', () => {
  const { textVectors } = golden<{
    textVectors: { label: string; extracted: string | null }[];
  }>('vectors.json');
  const input: Record<string, string> = {
    'share-text': `### 测试\n# 职业：圣骑士\n#\n${textVectors[0]!.extracted}\n# 用炉石复制`,
    'bare-code': textVectors[2]!.extracted!,
    'no-deck': 'no deck here',
  };
  for (const vec of textVectors) {
    if (!(vec.label in input)) continue;
    assert.equal(extractDeckCode(input[vec.label]!), vec.extracted, vec.label);
  }
});

test('同一牌表的不同编码：多 owner 备牌区换序 / 有无尾部 0x00 → 同一指纹', () => {
  // 狂野 E.T.C. + 千变机甲同卡组（A3-07 场景）：两个 owner 各带备牌
  const cards: [number, number][] = [
    [90749, 1],
    [102983, 1],
    [69623, 2],
    [1004, 2],
  ];
  const etcOwner = 90749;
  const zilliaxOwner = 102983;
  const sbHearthSim: [number, number, number][] = [
    // HearthSim / 游戏客户端：按 (owner, card) 排
    [110000, etcOwner, 1],
    [69623, etcOwner, 1],
    [102985, zilliaxOwner, 1],
    [102986, zilliaxOwner, 1],
  ];
  const sbOurs: [number, number, number][] = [
    // 本仓编码器：按 (card, owner) 排
    [69623, etcOwner, 1],
    [102985, zilliaxOwner, 1],
    [102986, zilliaxOwner, 1],
    [110000, etcOwner, 1],
  ];
  const a = encode(1, [930], cards, sbHearthSim);
  const b = encode(1, [930], cards, sbOurs);
  assert.notEqual(a, b, '造出来的两份码文本应不同，否则测不到东西');
  assert.ok(deckListFingerprint(a));
  assert.equal(deckListFingerprint(a), deckListFingerprint(b));
  assert.ok(sameDeckList(a, b));

  // 旧码没有尾部备牌标志字节：与带 varint(0) 的新码同一套
  const noTail = encode(1, [7], [[1004, 2]], null);
  const withTail = encode(1, [7], [[1004, 2]], []);
  assert.notEqual(noTail, withTail);
  assert.ok(sameDeckList(noTail, withTail));

  // 不同牌表 / 坏码：不相等；两个坏码也不能因为「都解不出」而相等
  assert.ok(!sameDeckList(a, encode(1, [930], cards.slice(1), sbOurs)));
  assert.ok(!sameDeckList('garbage-1', 'garbage-2'));
  assert.ok(sameDeckList('garbage-1', 'garbage-1'), '文本相同仍直接算同一套');
  assert.ok(!sameDeckList(a, null));
});

test('悬浮层切换卡组弹层：当前卡组以另一种编码存在库里也认得出（A3-07）', () => {
  const cards: [number, number][] = [
    [90749, 1],
    [1004, 2],
  ];
  const sbA: [number, number, number][] = [
    [110000, 90749, 1],
    [69623, 90749, 1],
  ];
  const sbB: [number, number, number][] = [
    [69623, 90749, 1],
    [110000, 90749, 1],
  ];
  const lib = [
    { code: encode(1, [930], cards, sbB) }, // 组卡器存下的那份（本仓排序）
    { code: encode(2, [7], [[1004, 2]], []) },
    { code: encode(2, [274], [[1004, 1]], []) },
  ];
  const current = encode(1, [930], cards, sbA); // 游戏客户端导出的那份
  assert.notEqual(current, lib[0]!.code);
  // 切换卡组弹层给当前那套标 .on：按牌表指纹认（旧实现按文本比较，认不出）。
  // 「下一套」的定位已只在宿主（IR2-C-06：hm-app policy::next_deck_code，热键与工具条同走），
  // 同一组「另一种编码」输入在 policy::tests::next_deck_code_matches_by_deck_list_not_text 里锁
  assert.equal(deckIndexOf(lib, current), 0);
  assert.equal(deckIndexOf(lib, lib[2]!.code), 2);
  assert.equal(deckIndexOf(lib, encode(3, [7], [[1004, 2]], [])), -1, '不同格式不是同一套');
  assert.equal(deckIndexOf(lib, null), -1);
});
