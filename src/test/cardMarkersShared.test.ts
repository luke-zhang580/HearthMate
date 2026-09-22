import test from 'node:test';
import assert from 'node:assert/strict';
import {
  MARKER_I18N,
  TRACKED_MECHANICS,
  isTrackedMechanic,
  showPossibleCount,
} from '../shared/cardMarkers.js';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { showPossibleCount as overlayShowPossibleCount } from '../shared/overlay.js';

const SRC = path.resolve(__dirname, '../../src');

test('T-11：MARKER_I18N 覆盖全部 TRACKED_MECHANICS，键形状固定为 marker.<机制>', () => {
  for (const m of TRACKED_MECHANICS) {
    assert.equal(MARKER_I18N[m], `marker.${m}`);
    assert.equal(isTrackedMechanic(m), true);
  }
  assert.equal(Object.keys(MARKER_I18N).length, TRACKED_MECHANICS.length);
  assert.equal(isTrackedMechanic('BATTLECRY'), false);
  assert.equal(isTrackedMechanic('taunt'), false, '大小写敏感：全库统一大写');
});

test('T-11 / O-03：shared/overlay 的 showPossibleCount 就是 cardMarkers 的那一个（re-export，非副本）', () => {
  // 同一函数引用：不再是两份「同口径」实现
  assert.equal(overlayShowPossibleCount, showPossibleCount);
  const oc = fs.readFileSync(path.join(SRC, 'shared/overlay.ts'), 'utf8');
  assert.match(oc, /export \{ showPossibleCount \} from '\.\/cardMarkers\.js'/);
  assert.doesNotMatch(oc, /function showPossibleCount/);
  assert.equal(showPossibleCount(undefined, 3), true);
  assert.equal(showPossibleCount('A1', 3), false);
  assert.equal(showPossibleCount(undefined, 0), false);
});

test('T-11：渲染层机制标记文案查 MARKER_I18N，不再手拼 `marker.${m}`（源码锁）', () => {
  for (const rel of ['renderer/src/overlayConstructed/opp.ts']) {
    const src = fs.readFileSync(path.join(SRC, rel), 'utf8');
    assert.match(src, /from '\.\.\/\.\.\/\.\.\/shared\/cardMarkers\.js'/, rel);
    assert.doesNotMatch(src, /`marker\.\$\{/, `${rel} 仍在手拼 marker.<机制>`);
    assert.match(src, /MARKER_I18N\[m\]/, rel);
  }
});
