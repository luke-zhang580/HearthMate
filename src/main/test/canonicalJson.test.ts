/**
 * P0-B：金标 canonical JSON 序列化的口径锁（docs/rust/00-架构与阶段.md §2.3）。
 * 这套断言就是 Rust 侧 hm-golden 必须复现的字节级契约。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  CanonicalJsonError,
  canonicalJson,
  canonicalJsonFile,
  canonicalJsonLines,
} from '../tools/canonicalJson';

test('canonicalJson：对象键按码元序输出，与插入序无关', () => {
  const a = { b: 1, a: 2, C: 3, '': 4, á: 5, 'a-b': 6 };
  const b = { á: 5, 'a-b': 6, '': 4, C: 3, a: 2, b: 1 };
  assert.equal(canonicalJson(a), canonicalJson(b));
  assert.equal(canonicalJson(a), '{"":4,"C":3,"a":2,"a-b":6,"b":1,"á":5}');
});

test('canonicalJson：数字键也按码元序（不按数值序），与 Record<number,T> 的 JS 默认序不同', () => {
  const counts: Record<number, number> = {};
  counts[10] = 1;
  counts[2] = 2;
  counts[1] = 3;
  // JSON.stringify 会给出 {"1":3,"2":2,"10":1}（整数键的 JS 固有序）
  assert.equal(JSON.stringify(counts), '{"1":3,"2":2,"10":1}');
  assert.equal(canonicalJson(counts), '{"1":3,"10":1,"2":2}');
});

test('canonicalJson：-0 归一为 0，非有限数写 null', () => {
  assert.equal(canonicalJson(-0), '0');
  assert.equal(canonicalJson([0, -0, 1, -1]), '[0,0,1,-1]');
  assert.equal(canonicalJson({ x: -0 }), '{"x":0}');
  assert.equal(canonicalJson([NaN, Infinity, -Infinity]), '[null,null,null]');
  assert.equal(canonicalJson(1.5), '1.5');
  assert.equal(canonicalJson(1e21), '1e+21');
});

test('canonicalJson：无任何多余空白', () => {
  assert.equal(canonicalJson({ a: [1, { b: 'c' }], d: true }), '{"a":[1,{"b":"c"}],"d":true}');
  assert.equal(canonicalJson([]), '[]');
  assert.equal(canonicalJson({}), '{}');
});

test('canonicalJson：undefined / 函数 / Symbol —— 对象省键、数组写 null、根值抛错', () => {
  assert.equal(canonicalJson({ a: undefined, b: 1, c: () => 0 }), '{"b":1}');
  assert.equal(canonicalJson([undefined, 1, Symbol('s')]), '[null,1,null]');
  assert.throws(() => canonicalJson(undefined), CanonicalJsonError);
  assert.throws(() => canonicalJson(() => 0), CanonicalJsonError);
  assert.equal(canonicalJson(null), 'null');
});

test('canonicalJson：toJSON 优先（Date 与自定义），键名作为参数传入', () => {
  assert.equal(canonicalJson(new Date(Date.UTC(2026, 8, 19, 12))), '"2026-09-19T12:00:00.000Z"');
  const seenKeys: string[] = [];
  const probe = {
    toJSON(key: string) {
      seenKeys.push(key);
      return { z: 1, a: 2 };
    },
  };
  assert.equal(canonicalJson({ outer: probe }), '{"outer":{"a":2,"z":1}}');
  assert.deepEqual(seenKeys, ['outer']);
});

test('canonicalJson：Map / Set / BigInt / 环状引用一律抛错而非静默写成 {}', () => {
  assert.equal(JSON.stringify(new Map([['a', 1]])), '{}', '这正是不能放任 Map 的原因');
  assert.throws(() => canonicalJson(new Map([['a', 1]])), CanonicalJsonError);
  assert.throws(() => canonicalJson(new Set([1])), CanonicalJsonError);
  assert.throws(() => canonicalJson({ n: 1n }), CanonicalJsonError);
  const cyclic: Record<string, unknown> = { a: 1 };
  cyclic.self = cyclic;
  assert.throws(() => canonicalJson(cyclic), CanonicalJsonError);
  // 同一对象出现两次（非环）必须正常输出
  const shared = { x: 1 };
  assert.equal(canonicalJson([shared, shared]), '[{"x":1},{"x":1}]');
});

test('canonicalJson：字符串转义与 JSON.stringify 同口径（含孤立代理与控制字符）', () => {
  for (const s of ['a"b\\c', '\u0000\u001f', '\ud800', 'ab😀', '换行\n制表\t']) {
    assert.equal(canonicalJson(s), JSON.stringify(s));
  }
});

test('canonicalJson：幂等——重新解析再序列化字节相同', () => {
  const value = {
    z: [1, -0, { b: 'x', a: null }],
    a: { nested: { k: [true, false] } },
    '': 'empty key',
  };
  const once = canonicalJson(value);
  assert.equal(canonicalJson(JSON.parse(once)), once);
  assert.deepEqual(JSON.parse(once), JSON.parse(JSON.stringify(value)));
});

test('canonicalJsonFile / canonicalJsonLines：末尾换行与逐行输出', () => {
  assert.equal(canonicalJsonFile({ a: 1 }), '{"a":1}\n');
  assert.equal(canonicalJsonLines([{ b: 1 }, { a: 2 }]), '{"b":1}\n{"a":2}\n');
  assert.equal(canonicalJsonLines([]), '');
});
