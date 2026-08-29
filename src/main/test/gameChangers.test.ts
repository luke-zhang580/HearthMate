import test from 'node:test';
import assert from 'node:assert/strict';
import { gameChangersFrom } from '../gameChangers';

const lookup = (id: string) =>
  ({
    UNG_028: { name: '打开通道', cost: 1, mechanics: ['QUEST'], type: 'SPELL' },
    LEG_MINION: { name: '传说随从', cost: 8, rarity: 'LEGENDARY', type: 'MINION' },
    TITAN_X: { name: '泰坦', cost: 7, mechanics: ['TITAN'], type: 'MINION' },
    CS2_120: { name: '河爪豺狼人', cost: 2, rarity: 'COMMON', type: 'MINION' },
    REV_290: { name: '地标', cost: 3, type: 'LOCATION' },
  })[id];

test('gameChangersFrom：任务/传说/泰坦收录；普通随从不进', () => {
  const vm = gameChangersFrom({
    effects: {
      mine: [
        { cardId: 'UNG_028', name: '打开通道', cost: 1, kind: 'quest', progress: 1, total: 6 },
      ],
      opp: [{ cardId: 'REV_290', name: '地标', cost: 3, kind: 'location' }],
    },
    board: {
      mine: [{ entityId: 10, cardId: 'LEG_MINION', name: '传说随从', cost: 8, playIndex: 1 }],
      opp: [
        { entityId: 11, cardId: 'TITAN_X', name: '泰坦', cost: 7, playIndex: 1 },
        { entityId: 12, cardId: 'CS2_120', name: '河爪豺狼人', cost: 2, playIndex: 2 },
      ],
    },
    lookup,
  });
  assert.ok(vm);
  assert.deepEqual(
    vm!.mine.map((c) => c.reason),
    ['quest', 'legendary'],
  );
  assert.deepEqual(vm!.opp.map((c) => c.reason).sort(), ['location', 'titan']);
  assert.equal(
    vm!.opp.some((c) => c.cardId === 'CS2_120'),
    false,
  );
});

test('gameChangersFrom：已打出的传说法术也进摘要', () => {
  const vm = gameChangersFrom({
    effects: null,
    board: { mine: [], opp: [] },
    playedMine: [{ cardId: 'LEG_SPELL', name: '传说法术' }],
    lookup: (id) =>
      id === 'LEG_SPELL'
        ? { name: '传说法术', cost: 8, rarity: 'LEGENDARY', type: 'SPELL' }
        : undefined,
  });
  assert.ok(vm);
  assert.equal(vm!.mine[0]?.reason, 'legendary');
  assert.equal(vm!.mine[0]?.cardId, 'LEG_SPELL');
});

test('gameChangersFrom：武器不进；空则 null', () => {
  assert.equal(
    gameChangersFrom({
      effects: {
        mine: [{ cardId: 'CS2_106', name: '斧', cost: 3, kind: 'weapon' }],
        opp: [],
      },
      board: { mine: [], opp: [] },
      lookup,
    }),
    null,
  );
  assert.equal(gameChangersFrom({ effects: null, board: null, lookup }), null);
});
