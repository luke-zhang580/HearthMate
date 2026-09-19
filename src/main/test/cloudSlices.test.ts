import test from 'node:test';
import assert from 'node:assert/strict';
import {
  ARENA_TIME_SLICES,
  arenaOverlayTimeSlice,
  defaultCloudSlice,
  parseArenaMetaPatch,
  parseConstructedMetaPatch,
  parseArenaTimeSlice,
  parseBgMmrSlice,
  parseBgTimeSlice,
  parseConstructedRank,
  parseConstructedTime,
  constructedSliceFlags,
  constructedSliceSuffixText,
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
  assert.equal(constructedSliceSuffixText(['先手', '对 法师']), ' · 先手 · 对 法师');
  assert.equal(constructedSliceSuffixText([]), '');
});

test('arena 时间窗白名单：钉死 Firestone 18.13.9 实测集合', () => {
  // 实测 static.zerotoheroes.com：last-patch / current-season / past-3 / past-7 / past-20 = 200
  // past-seven / past-three（构筑拼写）= 403。集合变化必须重新探测。
  assert.deepEqual(
    [...ARENA_TIME_SLICES],
    ['last-patch', 'current-season', 'past-3', 'past-7', 'past-20'],
  );
  assert.equal(parseArenaTimeSlice('current-season'), 'current-season');
  assert.equal(parseArenaTimeSlice('last-patch'), 'last-patch');
  assert.equal(parseArenaTimeSlice('past-seven'), undefined, '构筑拼写，白名单不得放行');
  assert.equal(parseArenaTimeSlice('past-three'), undefined);
  assert.equal(defaultCloudSlice().arenaTimeSlice, 'last-patch');
});

test('arenaOverlayTimeSlice：默认 last-patch 且补丁不足 3 天 → past-3', () => {
  const now = Date.parse('2026-08-18T00:00:00Z');
  assert.equal(
    arenaOverlayTimeSlice({ userSlice: 'last-patch', patchDate: '2026-08-16T12:00:00Z', now }),
    'past-3',
  );
  assert.equal(
    arenaOverlayTimeSlice({ userSlice: 'last-patch', patchDate: '2026-08-10T00:00:00Z', now }),
    'last-patch',
  );
  assert.equal(
    arenaOverlayTimeSlice({ userSlice: 'current-season', patchDate: '2026-08-16T12:00:00Z', now }),
    'current-season',
  );
  assert.equal(
    arenaOverlayTimeSlice({ userSlice: 'last-patch', patchDate: null, now }),
    'last-patch',
  );
  assert.equal(
    parseArenaMetaPatch({
      currentArenaMetaPatch: 42,
      patches: [
        { number: 41, date: '2026-01-01' },
        { number: 42, date: '2026-08-16' },
      ],
    })?.date,
    '2026-08-16',
  );
  assert.equal(parseArenaMetaPatch({ currentArenaMetaPatch: 42, patches: [] }), undefined);
});

test('parseConstructedMetaPatch：读构筑补丁并带出 version；老缓存无 version 时不编造', () => {
  const json = {
    currentArenaMetaPatch: 251952,
    currentConstructedMetaPatch: 251332,
    patches: [
      { number: 251332, version: '36.4.2', date: '2026-09-03T19:00:00+01:00' },
      { number: 251952, version: '36.6', date: '2026-09-15T19:00:00+01:00' },
    ],
  };
  assert.deepEqual(parseConstructedMetaPatch(json), {
    number: 251332,
    date: '2026-09-03T19:00:00+01:00',
    version: '36.4.2',
  });
  assert.equal(parseArenaMetaPatch(json)?.version, '36.6');
  assert.deepEqual(
    parseConstructedMetaPatch({
      currentConstructedMetaPatch: 1,
      patches: [{ number: 1, date: '2026-01-01' }],
    }),
    { number: 1, date: '2026-01-01' },
  );
  assert.equal(parseConstructedMetaPatch({ currentArenaMetaPatch: 1, patches: [] }), undefined);
});

test('sanitizeSettingsPatch: 非法云切片丢弃，合法覆盖', () => {
  assert.deepEqual(sanitizeSettingsPatch({ constructedRank: 'gold' }), {});
  assert.deepEqual(sanitizeSettingsPatch({ constructedRank: 'legend' }), {
    constructedRank: 'legend',
  });
  assert.deepEqual(sanitizeSettingsPatch({ constructedTime: 'yesterday' }), {});
  assert.deepEqual(sanitizeSettingsPatch({ bgTimeSlice: 'past-seven' }), {
    bgTimeSlice: 'past-seven',
  });
  const stored = sanitizeStoredSettings({ constructedRank: 'platinum', bgMmrSlice: 'mmr-100' });
  assert.equal(stored.constructedRank, undefined);
  assert.equal(stored.bgMmrSlice, 'mmr-100');
});
