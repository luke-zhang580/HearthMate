import test from 'node:test';
import assert from 'node:assert/strict';
import { MemoCell, dayKeyOf, memoKey } from '../mainState';

test('MemoCell：key 不变复用同一引用；key 变才重算；compute 抛错不污染缓存', () => {
  const cell = new MemoCell<{ n: number }>();
  let calls = 0;
  const a = cell.get('k1', () => ({ n: ++calls }));
  assert.equal(
    cell.get('k1', () => ({ n: ++calls })),
    a,
    '同 key 返回同一对象',
  );
  assert.equal(calls, 1);
  const b = cell.get('k2', () => ({ n: ++calls }));
  assert.notEqual(b, a);
  assert.equal(calls, 2);
  assert.equal(cell.currentKey, 'k2');
  assert.throws(() =>
    cell.get('k3', () => {
      throw new Error('boom');
    }),
  );
  assert.equal(cell.currentKey, 'k2', '抛错后仍指向上次成功的 key');
  assert.equal(
    cell.get('k2', () => ({ n: ++calls })),
    b,
  );
  cell.clear();
  assert.equal(cell.currentKey, undefined);
});

test('memoKey / dayKeyOf：\\0 分隔防拼接撞车；日历日 key 跨午夜变化', () => {
  assert.notEqual(memoKey(1, 12), memoKey(11, 2));
  assert.equal(memoKey(undefined, null, 'x'), '\0\0x');
  const noon = new Date(2026, 8, 9, 12, 0, 0).getTime();
  assert.equal(dayKeyOf(noon), '2026-9-9');
  assert.equal(dayKeyOf(noon + 11 * 3600_000), '2026-9-9');
  assert.equal(dayKeyOf(noon + 13 * 3600_000), '2026-9-10');
});
