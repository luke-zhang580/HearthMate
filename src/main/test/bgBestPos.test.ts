import test from 'node:test';
import assert from 'node:assert/strict';
import { searchBestBgLineup } from '../bgBestPos';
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
