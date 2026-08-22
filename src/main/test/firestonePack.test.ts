import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { extractFirestonePackFromSource } from '../firestoneExtract';
import {
  emptyFirestonePack,
  firestoneRelatedOf,
  isDarkGiftId,
  isValidFirestonePack,
  loadFirestonePack,
  poolLooksLikeDarkGifts,
  relatedSynergyHit,
  cardIdLookupKeys,
} from '../firestonePack';
import {
  clipPossibleCards,
  isTrackedMechanic,
  MARKER_I18N,
  mechanicMarkers,
  mechanicMarkersFromPool,
  possiblePoolWorthShowing,
  showPossibleCount,
} from '../cardMarkers';

const SAMPLE_JS = `
CardIds["Foo"] = "FOO_1";
CardIds["Bar"] = "FOO_1t";
CardIds["Gift"] = "EDR_100t";
CardIds["Src"] = "EDR_456";
const DARK_GIFTS = [card_ids_1.CardIds.Gift];
exports.RELATED_CARDS_DATA = {
  [card_ids_1.CardIds.Foo]: [card_ids_1.CardIds.Bar],
  [card_ids_1.CardIds.Src]: DARK_GIFTS,
};
`;

test('extractFirestonePackFromSource：CardIds + 具名组 + RELATED', () => {
  const pack = extractFirestonePackFromSource(SAMPLE_JS, { version: '18.13.9', now: 1 });
  assert.equal(pack.version, '18.13.9');
  assert.deepEqual(pack.related.FOO_1, ['FOO_1t']);
  assert.deepEqual(pack.related.EDR_456, ['EDR_100t']);
  assert.deepEqual(pack.groups.DARK_GIFTS, ['EDR_100t']);
});

test('extractFirestonePackFromSource：跳过函数值 related', () => {
  const src = `
CardIds["Foo"] = "FOO_1";
CardIds["Bar"] = "FOO_1t";
exports.RELATED_CARDS_DATA = {
  [card_ids_1.CardIds.Foo]: (allCards) => allCards.map(c => c.id),
  [card_ids_1.CardIds.Bar]: [card_ids_1.CardIds.Foo],
};
`;
  const pack = extractFirestonePackFromSource(src, { version: '1', now: 1 });
  assert.equal(pack.related.FOO_1, undefined);
  assert.deepEqual(pack.related.FOO_1t, ['FOO_1']);
});

test('isValidFirestonePack / loadFirestonePack：非法跳过，较新版本优先', () => {
  assert.equal(isValidFirestonePack(emptyFirestonePack()), true);
  assert.equal(isValidFirestonePack({ version: 'x', related: {}, groups: {} }), false);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-fs-pack-'));
  const oldF = path.join(dir, 'old.json');
  const newF = path.join(dir, 'new.json');
  const old = extractFirestonePackFromSource(SAMPLE_JS, { version: '18.12.4', now: 1 });
  const newer = extractFirestonePackFromSource(SAMPLE_JS, { version: '18.13.9', now: 2 });
  fs.writeFileSync(oldF, JSON.stringify(old));
  fs.writeFileSync(newF, JSON.stringify(newer));
  const loaded = loadFirestonePack([oldF, newF]);
  assert.equal(loaded.version, '18.13.9');
  assert.deepEqual(firestoneRelatedOf(loaded, 'FOO_1'), ['FOO_1t']);
  assert.equal(isDarkGiftId(loaded, 'EDR_100t'), true);
  assert.equal(poolLooksLikeDarkGifts(loaded, ['EDR_100t']), true);
});

test('cardIdLookupKeys：CORE_/VAN_ 与基础 id 互查', () => {
  assert.deepEqual(
    cardIdLookupKeys('EDR_456').sort(),
    ['CORE_EDR_456', 'EDR_456', 'VAN_EDR_456'].sort(),
  );
  assert.ok(cardIdLookupKeys('CORE_EDR_456').includes('EDR_456'));
  assert.ok(cardIdLookupKeys('CORE_EDR_456').includes('VAN_EDR_456'));
  assert.ok(cardIdLookupKeys('VAN_NEW1_034').includes('NEW1_034'));
  assert.ok(cardIdLookupKeys('VAN_NEW1_034').includes('CORE_NEW1_034'));
});

test('relatedSynergyHit：已选牌 related 命中候选', () => {
  const relatedOf = (id: string) => (id === 'FOO_1' ? ['FOO_1t'] : []);
  assert.equal(relatedSynergyHit('FOO_1t', ['FOO_1'], relatedOf), true);
  assert.equal(relatedSynergyHit('ZZZ', ['FOO_1'], relatedOf), false);
  assert.equal(relatedSynergyHit('FOO_1t', [], relatedOf), false);
});

test('mechanicMarkers / possiblePoolWorthShowing', () => {
  assert.deepEqual(mechanicMarkers(['Taunt', 'RUSH', 'FOO']), ['TAUNT', 'RUSH']);
  assert.deepEqual(mechanicMarkers(undefined), []);
  assert.equal(isTrackedMechanic('TAUNT'), true);
  assert.equal(isTrackedMechanic('FOO'), false);
  assert.equal(MARKER_I18N.TAUNT, 'marker.TAUNT');
  const pool = clipPossibleCards([
    { id: 'A', name: 'a', cost: 1 },
    { id: 'B', name: 'b', cost: 2, type: 'ENCHANTMENT' },
    { id: 'A', name: 'a', cost: 1 },
  ]);
  assert.deepEqual(
    pool.map((c) => c.cardId),
    ['A'],
  );
  assert.equal(possiblePoolWorthShowing(pool, 'A'), false);
  const reprints = clipPossibleCards([
    { id: 'VAN_NEW1_034', name: 'Huffer', cost: 3, type: 'MINION' },
    { id: 'CORE_NEW1_034', name: 'Huffer', cost: 3, type: 'MINION' },
    { id: 'NEW1_034', name: 'Huffer', cost: 3, type: 'MINION' },
    { id: 'HERO_08', name: 'Jaina', cost: 0, type: 'HERO' },
  ]);
  assert.deepEqual(
    reprints.map((c) => c.cardId),
    ['CORE_NEW1_034'],
  );
  assert.equal(possiblePoolWorthShowing(reprints, 'NEW1_034'), false);
  assert.equal(
    possiblePoolWorthShowing(
      [
        { cardId: 'A', name: 'a', cost: 1 },
        { cardId: 'B', name: 'b', cost: 2 },
      ],
      'A',
    ),
    true,
  );
  assert.deepEqual(mechanicMarkersFromPool([['Taunt'], ['RUSH', 'FOO'], undefined]), []);
  assert.deepEqual(mechanicMarkersFromPool([['Taunt', 'RUSH'], ['Taunt']]), ['TAUNT']);
  assert.deepEqual(mechanicMarkersFromPool([]), []);
  assert.equal(showPossibleCount(undefined, 3), true);
  assert.equal(showPossibleCount('TOK1', 3), false);
});

test('bundled data/firestone-pack.json 结构合法且含 DARK_GIFTS', () => {
  const file = path.resolve(__dirname, '../../../data/firestone-pack.json');
  if (!fs.existsSync(file)) return;
  const pack = loadFirestonePack([file]);
  assert.ok(isValidFirestonePack(pack));
  assert.ok(pack.groups.DARK_GIFTS?.includes('EDR_100t'));
  assert.ok((pack.related.NEW1_031 ?? []).includes('NEW1_034'));
});
