import test from 'node:test';
import assert from 'node:assert/strict';
import {
  parseBgMmrSlice,
  parseBgTimeSlice,
  parseConstructedRank,
  parseConstructedTime,
  constructedSliceFlags,
} from '../cloudSlices';
import { sanitizeSettingsPatch, sanitizeStoredSettings } from '../settingsSchema';

test('cloud slice 白名单：只放行核实路径', () => {
  assert.equal(parseConstructedRank('legend'), 'legend');
  assert.equal(parseConstructedRank('legend-diamond'), 'legend-diamond');
  assert.equal(parseConstructedRank('gold'), undefined);
  assert.equal(parseConstructedTime('past-seven'), 'past-seven');
  assert.equal(parseConstructedTime('all-time'), undefined);
  assert.equal(parseBgMmrSlice('mmr-100'), 'mmr-100');
  assert.equal(parseBgMmrSlice('mmr-top'), undefined);
  assert.equal(parseBgTimeSlice('past-three'), 'past-three');
  assert.deepEqual(constructedSliceFlags({ coinPlay: 'play', opponentClass: 'mage!' }), {
    play: true,
    coin: false,
    vsClass: 'MAGE',
  });
  assert.deepEqual(constructedSliceFlags({}), { play: false, coin: false });
});

test('sanitizeSettingsPatch: 非法云切片丢弃，合法覆盖', () => {
  assert.deepEqual(sanitizeSettingsPatch({ constructedRank: 'gold' }), {});
  assert.deepEqual(sanitizeSettingsPatch({ constructedRank: 'legend' }), { constructedRank: 'legend' });
  assert.deepEqual(sanitizeSettingsPatch({ constructedTime: 'yesterday' }), {});
  assert.deepEqual(sanitizeSettingsPatch({ bgTimeSlice: 'past-seven' }), { bgTimeSlice: 'past-seven' });
  const stored = sanitizeStoredSettings({ constructedRank: 'platinum', bgMmrSlice: 'mmr-100' });
  assert.equal(stored.constructedRank, undefined);
  assert.equal(stored.bgMmrSlice, 'mmr-100');
});
