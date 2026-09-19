import test from 'node:test';
import assert from 'node:assert/strict';
import { permute, searchBestBgLineup, searchBestBgLineupAsync } from '../bgBestPos';
import type { SimMinion } from '../bgSim';

test('searchBestBgLineup：空盘不下结论', () => {
  assert.equal(
    searchBestBgLineup([], [{ cardId: 'A', atk: 1, health: 1 }], () => ({
      win: 50,
      tie: 0,
      loss: 50,
    })),
    null,
  );
});

test('searchBestBgLineup：小盘选胜率更高的排列', () => {
  const mine: SimMinion[] = [
    { cardId: 'A', atk: 1, health: 1 },
    { cardId: 'B', atk: 2, health: 2 },
  ];
  const opp: SimMinion[] = [{ cardId: 'X', atk: 1, health: 1 }];
  const r = searchBestBgLineup(mine, opp, (board) => {
    const first = board[0]?.cardId;
    return first === 'B' ? { win: 80, tie: 0, loss: 20 } : { win: 20, tie: 0, loss: 80 };
  });
  assert.ok(r);
  assert.equal(r!.mine[0]?.cardId, 'B');
  assert.equal(r!.win, 80);
  assert.ok(r!.tries >= 2);
});

test('searchBestBgLineup：大盘爬山能把最优放到首位', () => {
  const mine: SimMinion[] = [
    { cardId: 'A', atk: 1, health: 1 },
    { cardId: 'B', atk: 1, health: 1 },
    { cardId: 'C', atk: 1, health: 1 },
    { cardId: 'D', atk: 1, health: 1 },
    { cardId: 'E', atk: 1, health: 1 },
    { cardId: 'F', atk: 1, health: 1 },
  ];
  const opp: SimMinion[] = [{ cardId: 'X', atk: 1, health: 1 }];
  const r = searchBestBgLineup(mine, opp, (board) =>
    board[0]?.cardId === 'F' ? { win: 90, tie: 0, loss: 10 } : { win: 10, tie: 0, loss: 90 },
  );
  assert.ok(r);
  assert.equal(r!.mine[0]?.cardId, 'F');
});

test('B-09：候选榜按分数降序、互不重复、含最佳；B-21 结果不与入参共享对象', () => {
  const mine: SimMinion[] = [
    { cardId: 'A', atk: 1, health: 1 },
    { cardId: 'B', atk: 2, health: 2 },
    { cardId: 'C', atk: 3, health: 3 },
  ];
  const opp: SimMinion[] = [{ cardId: 'X', atk: 1, health: 1 }];
  const score = (board: SimMinion[]) => {
    const first = board[0]?.cardId;
    return first === 'C' ? 90 : first === 'B' ? 60 : 30;
  };
  const r = searchBestBgLineup(mine, opp, (board) => ({ win: score(board), tie: 0, loss: 0 }), {
    topK: 3,
  });
  assert.ok(r);
  assert.equal(r!.candidates.length, 3);
  assert.equal(r!.candidates[0]![0]!.cardId, 'C', '榜首 = 最佳');
  assert.equal(r!.candidates[1]![0]!.cardId, 'C', '次优仍是 C 开头的另一排列（分数并列）');
  const keys = r!.candidates.map((c) => c.map((m) => m.cardId).join(''));
  assert.equal(new Set(keys).size, keys.length, '候选互不重复');
  assert.ok(
    r!.candidates.every((c) => c.every((m) => !mine.includes(m))),
    '候选不与入参共享对象',
  );
  assert.ok(
    r!.mine.every((m) => !mine.includes(m)),
    '最佳站位不与入参共享对象（全排列分支）',
  );
  const big = searchBestBgLineup(
    [
      ...mine,
      { cardId: 'D', atk: 1, health: 1 },
      { cardId: 'E', atk: 1, health: 1 },
      { cardId: 'F', atk: 1, health: 1 },
    ],
    opp,
    (board) => ({ win: board[0]?.cardId === 'F' ? 90 : 10, tie: 0, loss: 0 }),
  );
  assert.ok(big!.candidates.length >= 1 && big!.candidates.length <= 3, '爬山分支同样给候选');
});

test('R04：同卡同身材不同圣盾不得被候选榜合并', () => {
  const mine: SimMinion[] = [
    { cardId: 'A', atk: 3, health: 3 },
    { cardId: 'A', atk: 3, health: 3, divineShield: true },
  ];
  const opp: SimMinion[] = [{ cardId: 'X', atk: 1, health: 1 }];
  const r = searchBestBgLineup(
    mine,
    opp,
    (board) =>
      board[0]?.divineShield ? { win: 100, tie: 0, loss: 0 } : { win: 0, tie: 0, loss: 0 },
    { topK: 3 },
  );
  assert.ok(r);
  assert.equal(r!.mine[0]?.divineShield, true);
  assert.equal(r!.candidates[0]![0]!.divineShield, true, '榜首必须是圣盾在前的真实盘面');
  const keys = r!.candidates.map((c) =>
    c.map((m) => `${m.cardId}:${m.divineShield ? 1 : 0}`).join('|'),
  );
  assert.equal(new Set(keys).size, keys.length, '不同圣盾排列不得合并');
});

test('B-16：permute 按需生成 120 个互异排列；异步驱动与同步结果一致且让出事件循环', async () => {
  const items = ['a', 'b', 'c', 'd', 'e'];
  const gen = permute(items);
  const first = gen.next();
  assert.deepEqual(first.value, items, '首个即原序，尚未物化其余排列');
  const all = [items.slice(), ...gen].map((p) => p.join(''));
  assert.equal(all.length, 120);
  assert.equal(new Set(all).size, 120);
  const mine: SimMinion[] = items.map((id) => ({ cardId: id, atk: 1, health: 1 }));
  const opp: SimMinion[] = [{ cardId: 'X', atk: 1, health: 1 }];
  const sim = (board: SimMinion[]) => ({
    win: board[0]?.cardId === 'e' ? 80 : 20,
    tie: 0,
    loss: 0,
  });
  let ticks = 0;
  const counter = setInterval(() => ticks++, 0);
  const sync = searchBestBgLineup(mine, opp, sim);
  const async = await searchBestBgLineupAsync(mine, opp, sim, { yieldEvery: 4 });
  clearInterval(counter);
  assert.deepEqual(async, sync);
  assert.equal(async!.tries, 121);
  assert.ok(ticks > 0, '异步驱动期间事件循环得到调度');
});
